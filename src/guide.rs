use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs, io,
    path::Path,
};

use serde::{Deserialize, Serialize};

use crate::{
    boss_prep,
    campaign_browser::{
        Current as BrowserCurrent, Entry as BrowserEntry, Lookup, Snapshot as BrowserSnapshot,
    },
    campaign_edition::{Edition, Start},
    client_log::{Event, RewardSession, Update},
    guide_progress::{
        CleanupReturn, Detour, Progress, RouteIdentity, RouteProgress, RouteState, SavedEntry,
        SessionProgress, Unresolved,
    },
    landmarks::{Context as LandmarkContext, Landmark},
    reward_catalog,
    reward_cleanup::{Plans as CleanupPlans, Trip as CleanupTrip},
    reward_log::{
        BEIRA_EFFECT, ClaimSource, Confirmation as RewardConfirmation, ManualRewards, Observations,
    },
    route_preferences::{Category, Options as RouteOptions, Preset, Profiles as RouteProfiles},
    town_errands::{Confirmation, Errand, Visit},
};

pub const FULL_RELEASE_VERSION: &str = "1.0 route • Acts 1–6";
const DEFAULT_ROUTE: &str = include_str!("../routes/poe2-early-access.json");
const BEIRA_OBJECTIVE: &str = "beira-cold-resistance";

#[derive(Deserialize)]
pub struct Page {
    #[serde(default)]
    id: String,
    pub act: u8,
    pub areas: Vec<String>,
    pub title: String,
    pub steps: Vec<Step>,
    pub reward: Option<Step>,
    pub review_notice: Option<String>,
    category: Option<Category>,
    #[serde(default)]
    act_exit: bool,
    next: Option<String>,
    branch_plan: Option<BranchPlan>,
    route_gate: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub enum Step {
    Text(String),
    WithRules(Box<ObjectiveRules>),
}

#[derive(Default, Deserialize)]
pub struct ObjectiveRules {
    text: String,
    #[serde(default)]
    id: String,
    enter: Option<String>,
    after: Option<Prerequisites>,
    hide_after: Option<String>,
    destination: Option<String>,
    #[serde(default)]
    town_errand: bool,
    town_contact: Option<String>,
    reward_id: Option<String>,
    #[serde(default)]
    optional: bool,
    category: Option<Category>,
    league: Option<Box<LeagueEncounter>>,
    landmark: Option<Box<Landmark>>,
    boss_prep: Option<Box<boss_prep::Card>>,
    lookup: Option<Box<Lookup>>,
}

#[derive(Deserialize, Eq, PartialEq)]
struct LeagueEncounter {
    profile: String,
    version: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Prerequisites {
    One(String),
    All(Vec<String>),
}

impl ObjectiveRules {
    fn prerequisites(&self) -> &[String] {
        match &self.after {
            Some(Prerequisites::One(id)) => std::slice::from_ref(id),
            Some(Prerequisites::All(ids)) => ids,
            None => &[],
        }
    }

    fn pending(&self, checked: &impl Fn(&str) -> bool) -> bool {
        self.visible(checked) && !checked(&self.id)
    }

    fn visible(&self, checked: &impl Fn(&str) -> bool) -> bool {
        self.prerequisites().iter().all(|id| checked(id))
            && self.hide_after.as_deref().is_none_or(|id| !checked(id))
    }
}

#[derive(Deserialize)]
struct BranchPlan {
    after: String,
    before: String,
    choices: Vec<Branch>,
}

#[derive(Deserialize)]
struct Branch {
    start: String,
    objective: String,
}
impl Step {
    pub fn text(&self) -> &str {
        match self {
            Self::Text(text) => text,
            Self::WithRules(rules) => &rules.text,
        }
    }

    fn rules(&self) -> Option<&ObjectiveRules> {
        match self {
            Self::Text(_) => None,
            Self::WithRules(rules) => Some(rules),
        }
    }

    fn id(&self) -> &str {
        &self.rules().expect("route IDs are resolved during load").id
    }

    fn resolve_id(&mut self, area: &str, legacy: bool) -> io::Result<()> {
        if !legacy {
            return match self.rules() {
                Some(rules) if valid_id(&rules.id) => Ok(()),
                _ => Err(io::Error::other(format!(
                    "Missing or invalid objective ID in {area}"
                ))),
            };
        }
        let fallback = format!("{area}:{}", self.text());
        match self {
            Self::Text(text) => {
                *self = Self::WithRules(Box::new(ObjectiveRules {
                    text: std::mem::take(text),
                    id: fallback,
                    ..ObjectiveRules::default()
                }));
            }
            Self::WithRules(rules) if rules.id.is_empty() => rules.id = fallback,
            Self::WithRules(_) => {}
        }
        Ok(())
    }
}

impl Page {
    pub fn id(&self) -> &str {
        &self.id
    }

    fn town(&self) -> bool {
        self.areas
            .iter()
            .any(|area| area.to_ascii_lowercase().ends_with("_town"))
            || self
                .objectives()
                .filter_map(Step::rules)
                .any(|rules| rules.town_errand)
    }

    fn objectives(&self) -> impl Iterator<Item = &Step> {
        self.steps.iter().chain(&self.reward)
    }

    fn objective_category(&self, index: usize, rules: &ObjectiveRules) -> Category {
        rules.category.unwrap_or_else(|| {
            if rules.reward_id.is_some() {
                Category::Power
            } else if let Some(category) = self.category {
                category
            } else if index >= self.steps.len() || rules.optional {
                Category::Loot
            } else {
                Category::Story
            }
        })
    }

    fn objective(&self, index: usize) -> Option<&Step> {
        self.steps.get(index).or_else(|| {
            (index == self.steps.len())
                .then_some(self.reward.as_ref())
                .flatten()
        })
    }
}

#[derive(Deserialize)]
struct RouteFile {
    reward_catalog: Option<u32>,
    family: Option<String>,
    edition: Option<String>,
    version: String,
    coverage_notice: Option<String>,
    pages: Vec<Page>,
}

pub struct Guide {
    pub pages: Vec<Page>,
    pub coverage_notice: Option<String>,
    pub version: String,
    route: RouteIdentity,
    #[cfg(windows)]
    pub correction_revision: Option<u32>,
    #[cfg(windows)]
    corrected_objectives: BTreeSet<String>,
    index: HashMap<String, usize>,
    page_ids: HashMap<String, usize>,
    objective_ids: HashMap<String, (usize, usize)>,
    story_objectives: BTreeSet<String>,
}

impl Guide {
    pub fn load(path: Option<&Path>) -> Result<Self, Box<dyn std::error::Error>> {
        if let Some(path) = path {
            return Ok(Self::parse(&fs::read_to_string(path)?)?);
        }
        Ok(Self::bundled(Edition::EarlyAccess)?)
    }

    pub fn bundled(edition: Edition) -> io::Result<Self> {
        let mut route: RouteFile =
            serde_json::from_str(DEFAULT_ROUTE.trim_start_matches('\u{feff}'))?;
        if route.family.as_deref() != Some("poe2")
            || route.edition.as_deref() != Some("early-access")
        {
            return Err(io::Error::other("The bundled route has the wrong identity"));
        }
        if edition == Edition::FullRelease {
            // Validate links only after both editions' shared pages and the new exits are in place.
            let corrections: Vec<Page> =
                serde_json::from_str(include_str!("../routes/poe2-full-release-overrides.json"))?;
            let mut changed = BTreeSet::new();
            for page in corrections {
                if !changed.insert(page.id.clone()) {
                    return Err(io::Error::other(format!(
                        "Duplicate release page {}",
                        page.id
                    )));
                }
                if let Some(original) = route.pages.iter_mut().find(|old| old.id == page.id) {
                    *original = page;
                } else {
                    // Keep newly introduced zones within their act for manual paging.
                    let next = route
                        .pages
                        .partition_point(|earlier| earlier.act <= page.act);
                    route.pages.insert(next, page);
                }
            }
            let late: Vec<Page> =
                serde_json::from_str(include_str!("../routes/poe2-full-release-late.json"))?;
            route.pages.extend(late);
            route.edition = Some("full-release".into());
            route.version = FULL_RELEASE_VERSION.into();
            route.coverage_notice = None;
        }
        Self::from_route(route, DEFAULT_ROUTE)
    }

    #[cfg(windows)]
    pub fn replace_objective_text(&mut self, id: &str, text: &str) -> bool {
        let Some(&(page, objective)) = self.objective_ids.get(id) else {
            return false;
        };
        let page = &mut self.pages[page];
        let step = if objective < page.steps.len() {
            page.steps.get_mut(objective)
        } else {
            page.reward.as_mut()
        };
        let Some(Step::WithRules(step)) = step else {
            return false;
        };
        text.clone_into(&mut step.text);
        self.corrected_objectives.insert(id.to_owned());
        true
    }

    #[cfg(windows)]
    pub fn mark_provisional(&mut self, id: &str, note: &str) -> bool {
        let Some(&page) = self.page_ids.get(id) else {
            return false;
        };
        self.pages[page].review_notice = Some(note.to_owned());
        true
    }

    fn objective_corrected(&self, _id: &str) -> bool {
        #[cfg(windows)]
        return self.corrected_objectives.contains(_id);
        #[cfg(not(windows))]
        false
    }

    pub fn displayed_version(&self) -> String {
        #[cfg(windows)]
        if let Some(revision) = self.correction_revision {
            return format!("{} · correction r{revision}", self.version);
        }
        self.version.clone()
    }

    pub fn identity(&self) -> &RouteIdentity {
        &self.route
    }

    pub fn page_with_id(&self, id: &str) -> Option<&Page> {
        self.page_ids.get(id).map(|&index| &self.pages[index])
    }

    pub fn has_objective(&self, id: &str) -> bool {
        self.objective_ids.contains_key(id)
    }

    pub fn objective_text(&self, id: &str) -> Option<&str> {
        self.objective(id).map(Step::text)
    }

    pub fn is_reward_objective(&self, id: &str) -> bool {
        self.objective(id)
            .and_then(Step::rules)
            .is_some_and(|rules| rules.reward_id.is_some())
    }

    pub fn campaign_acts(&self) -> u8 {
        if self.full_release() { 6 } else { 4 }
    }

    pub fn full_release(&self) -> bool {
        self.route.family == "poe2" && self.route.edition == "full-release"
    }

    fn parse(source: &str) -> io::Result<Self> {
        let source = source.trim_start_matches('\u{feff}');
        let route: RouteFile = serde_json::from_str(source)?;
        Self::from_route(route, source)
    }

    fn from_route(route: RouteFile, source: &str) -> io::Result<Self> {
        let catalog_linked = route
            .pages
            .iter()
            .flat_map(Page::objectives)
            .any(|step| step.rules().is_some_and(|rules| rules.reward_id.is_some()));
        if route
            .reward_catalog
            .map_or(catalog_linked, |version| version != reward_catalog::VERSION)
        {
            return Err(io::Error::other(
                "Missing or unsupported campaign reward catalog version",
            ));
        }
        if route.version.trim().is_empty() || route.pages.is_empty() {
            return Err(io::Error::other(
                "Route requires a version and at least one page",
            ));
        }
        if route.coverage_notice.as_deref().is_some_and(invalid_notice) {
            return Err(io::Error::other("Invalid route coverage notice"));
        }
        let legacy = route.family.is_none() && route.edition.is_none();
        let route_identity = match (route.family, route.edition) {
            (None, None) => legacy_identity(source)?,
            (Some(family), Some(edition))
                if valid_id(&family) && valid_id(&edition) && family != "legacy-custom" =>
            {
                RouteIdentity { family, edition }
            }
            _ => {
                return Err(io::Error::other(
                    "Route requires a valid family and edition",
                ));
            }
        };
        let mut guide = Self {
            pages: route.pages,
            coverage_notice: route.coverage_notice,
            version: route.version,
            route: route_identity,
            #[cfg(windows)]
            correction_revision: None,
            #[cfg(windows)]
            corrected_objectives: BTreeSet::new(),
            index: HashMap::new(),
            page_ids: HashMap::new(),
            objective_ids: HashMap::new(),
            story_objectives: BTreeSet::new(),
        };
        guide.index_pages(legacy)?;
        guide.validate_links()?;
        guide.story_objectives = guide.route_objectives(
            &RouteOptions {
                preset: Preset::Story,
                ..RouteOptions::default()
            },
            "",
        );
        Ok(guide)
    }

    fn route_objectives(&self, options: &RouteOptions, league: &str) -> BTreeSet<String> {
        let mut selected = BTreeSet::new();
        let load = |id| self.objective(id).and_then(Step::rules);
        for page in &self.pages {
            let branch = page.branch_plan.as_ref().into_iter().flat_map(|plan| {
                [plan.after.as_str(), plan.before.as_str()]
                    .into_iter()
                    .chain(plan.choices.iter().map(|branch| branch.objective.as_str()))
            });
            let objectives = page.objectives().enumerate().filter_map(|(index, step)| {
                let rules = step.rules()?;
                page.objective_category(index, rules)
                    .in_preset(options.preset)
                    .then_some(rules.id.as_str())
            });
            for seed in objectives.chain(page.route_gate.as_deref()).chain(branch) {
                let mut found = BTreeSet::new();
                let mut remaining = vec![seed];
                let mut accepted = true;
                while let Some(id) = remaining.pop() {
                    if selected.contains(id) || !found.insert(id) {
                        continue;
                    }
                    let rules = load(id).expect("validated route reference");
                    let deferred =
                        options.deferred.contains(id) && !self.story_objectives.contains(id);
                    let inactive = rules.league.as_ref().is_some_and(|pack| {
                        self.full_release()
                            || pack.profile != league
                            || pack.version != self.version
                    });
                    if inactive || deferred {
                        accepted = false;
                        break;
                    }
                    remaining.extend(rules.prerequisites().iter().map(String::as_str));
                }
                if accepted {
                    selected.append(&mut found);
                }
            }
        }
        selected.into_iter().map(str::to_owned).collect()
    }

    fn index_pages(&mut self, legacy: bool) -> io::Result<()> {
        for (position, page) in self.pages.iter_mut().enumerate() {
            if page.act == 0
                || page.title.trim().is_empty()
                || page.areas.is_empty()
                || !(1..=4).contains(&page.steps.len())
                || page
                    .steps
                    .iter()
                    .any(|step| step.text().trim().is_empty() || step.text().chars().count() > 132)
                || page.reward.as_ref().is_some_and(|reward| {
                    reward.text().chars().count() > 101
                        || !legacy && reward.text().trim().is_empty()
                })
                || page.title.chars().count() > 38
                || page.review_notice.as_deref().is_some_and(invalid_notice)
            {
                return Err(io::Error::other(format!(
                    "Invalid route page {}",
                    position + 1
                )));
            }
            for area in &page.areas {
                let valid = !area.is_empty()
                    && area.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_');
                if !valid
                    || self
                        .index
                        .insert(area.to_ascii_lowercase(), position)
                        .is_some()
                {
                    return Err(io::Error::other(format!(
                        "Invalid or duplicate area ID: {area}"
                    )));
                }
            }
            let primary_area = page.areas[0].to_ascii_lowercase();
            if legacy {
                page.id.clone_from(&primary_area);
            }
            if !valid_id(&page.id) || self.page_ids.insert(page.id.clone(), position).is_some() {
                return Err(io::Error::other(format!(
                    "Missing, invalid or duplicate page ID on {}",
                    page.title
                )));
            }
            for (index, step) in page.steps.iter_mut().chain(&mut page.reward).enumerate() {
                step.resolve_id(&primary_area, legacy)?;
                if self
                    .objective_ids
                    .insert(step.id().to_owned(), (position, index))
                    .is_some()
                {
                    return Err(io::Error::other(format!(
                        "Duplicate objective ID {}",
                        step.id()
                    )));
                }
            }
        }
        for (id, &page) in &self.page_ids {
            if self
                .index
                .get(id)
                .is_some_and(|&alias_page| alias_page != page)
            {
                return Err(io::Error::other(format!(
                    "Page ID {id} conflicts with an area alias"
                )));
            }
        }
        Ok(())
    }

    fn validate_links(&self) -> io::Result<()> {
        let base_objective = |id| {
            self.objective(id)
                .and_then(Step::rules)
                .is_some_and(|rules| rules.league.is_none())
        };
        for (position, page) in self.pages.iter().enumerate() {
            if let Some(next) = &page.next
                && self.find_reference(next).is_none()
            {
                return Err(io::Error::other(format!(
                    "Invalid next area {next} on {}",
                    page.title
                )));
            }
            if let Some(gate) = &page.route_gate
                && (!base_objective(gate)
                    || self
                        .objective_ids
                        .get(gate)
                        .is_none_or(|&(at, _)| at == position))
            {
                return Err(io::Error::other(format!(
                    "Invalid route gate {gate} on {}",
                    page.title
                )));
            }
            if let Some(plan) = &page.branch_plan {
                let mut entries = BTreeSet::new();
                if plan.choices.is_empty()
                    || plan.after == plan.before
                    || !base_objective(&plan.after)
                    || !base_objective(&plan.before)
                    || plan.choices.iter().any(|branch| {
                        !base_objective(&branch.objective)
                            || !entries.insert(&branch.objective)
                            || self
                                .find_reference(&branch.start)
                                .is_none_or(|at| at == position)
                    })
                {
                    return Err(io::Error::other(format!(
                        "Invalid branch plan on {}",
                        page.title
                    )));
                }
            }
            if page.category == Some(Category::League) {
                return Err(io::Error::other(
                    "League encounters must be tagged on individual objectives",
                ));
            }
            for (index, rules) in page
                .objectives()
                .enumerate()
                .filter_map(|(index, step)| Some((index, step.rules()?)))
            {
                let category = page.objective_category(index, rules);
                if (category == Category::League) != rules.league.is_some()
                    || rules.league.as_ref().is_some_and(|pack| {
                        !valid_id(&pack.profile) || pack.version.trim().is_empty()
                    })
                    || rules.prerequisites().iter().any(|id| {
                        self.objective(id)
                            .and_then(Step::rules)
                            .and_then(|dependency| dependency.league.as_ref())
                            .is_some_and(|pack| rules.league.as_ref() != Some(pack))
                    })
                {
                    return Err(io::Error::other(format!(
                        "Invalid league encounter on {}",
                        page.title
                    )));
                }
                if let Some(id) = &rules.reward_id
                    && (reward_catalog::by_id(id).is_none()
                        || rules.enter.is_some()
                        || rules.town_errand)
                {
                    return Err(io::Error::other(format!(
                        "Reward {id} on {} needs a catalog ID and a separate claim step",
                        page.title
                    )));
                }
                if rules.town_errand && rules.enter.is_some() {
                    return Err(io::Error::other(format!(
                        "Town errand {} needs a manual check",
                        rules.id
                    )));
                }
                for destination in [&rules.destination, &rules.enter].into_iter().flatten() {
                    let target = self.find_reference(destination);
                    if target.is_none()
                        || rules.enter.as_ref() == Some(destination) && target == Some(position)
                    {
                        return Err(io::Error::other(format!(
                            "Invalid destination {destination} on {}",
                            page.title
                        )));
                    }
                }
                if let Some(lookup) = &rules.lookup
                    && (!lookup.valid()
                        || lookup.related.iter().any(|id| {
                            self.objective(id)
                                .and_then(Step::rules)
                                .is_none_or(|related| related.lookup.is_some())
                        }))
                {
                    return Err(io::Error::other(format!("Invalid lookup for {}", rules.id)));
                }
                if let Some(card) = &rules.boss_prep
                    && (!card.valid() || rules.enter.is_some() || rules.reward_id.is_some())
                {
                    return Err(io::Error::other(format!(
                        "Invalid boss preparation for {}",
                        rules.id
                    )));
                }
                if let Some(hint) = &rules.landmark {
                    let destination = self.page_ids.get(&hint.destination);
                    let mut exits = BTreeSet::new();
                    if !hint.valid()
                        || destination.is_none()
                        || rules
                            .enter
                            .as_deref()
                            .is_some_and(|id| self.find_reference(id).as_ref() != destination)
                        || hint.wrong_exits.iter().any(|id| {
                            !exits.insert(id)
                                || self.page_ids.get(id).is_none_or(|index| {
                                    *index == position || Some(index) == destination
                                })
                        })
                    {
                        return Err(io::Error::other(format!(
                            "Invalid landmark for {}",
                            rules.id
                        )));
                    }
                }
                if let Some(id) = &rules.hide_after
                    && (id == &rules.id || self.objective(id).is_none())
                {
                    return Err(io::Error::other(format!(
                        "Invalid objective dependency {id} on {}",
                        page.title
                    )));
                }
                let mut visiting = BTreeSet::new();
                let mut verified = BTreeSet::new();
                let mut stack = vec![(rules.id.as_str(), false)];
                while let Some((id, finished)) = stack.pop() {
                    if finished {
                        visiting.remove(id);
                        verified.insert(id);
                        continue;
                    }
                    if verified.contains(id) {
                        continue;
                    }
                    if !visiting.insert(id) || rules.hide_after.as_deref() == Some(id) {
                        return Err(io::Error::other(format!(
                            "Conflicting objective dependency {id} on {}",
                            page.title
                        )));
                    }
                    let Some(prerequisite) = self.objective(id).and_then(Step::rules) else {
                        return Err(io::Error::other(format!(
                            "Missing objective dependency {id} on {}",
                            page.title
                        )));
                    };
                    stack.push((id, true));
                    stack.extend(
                        prerequisite
                            .prerequisites()
                            .iter()
                            .map(|id| (id.as_str(), false)),
                    );
                }
            }
        }
        Ok(())
    }
    pub fn find(&self, area: &str) -> Option<usize> {
        self.index.get(&area.to_ascii_lowercase()).copied()
    }

    fn landmark_patch_matches(&self, hint: &Landmark) -> bool {
        self.early_access_patch_matches(&hint.patch)
    }

    fn early_access_patch_matches(&self, patch: &str) -> bool {
        !self.full_release() && self.version.split_whitespace().next() == Some(patch)
    }

    fn zone_page(&self, zone: Option<&str>, saved_page: &str) -> Option<usize> {
        zone.and_then(|zone| self.find(zone))
            .or_else(|| self.page_ids.get(saved_page).copied())
    }

    fn find_reference(&self, id: &str) -> Option<usize> {
        self.page_ids.get(id).copied().or_else(|| self.find(id))
    }

    fn objective(&self, id: &str) -> Option<&Step> {
        let &(page, objective) = self.objective_ids.get(id)?;
        self.pages[page].objective(objective)
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_'))
}

fn invalid_notice(notice: &str) -> bool {
    notice.trim().is_empty() || notice.chars().count() > 72 || notice.contains(['\n', '\r'])
}

fn legacy_identity(source: &str) -> io::Result<RouteIdentity> {
    // Older custom routes have no author-provided identity. Canonical JSON keeps
    // whitespace-only edits in the same scope. Other edits require explicit IDs.
    let canonical = serde_json::to_vec(&serde_json::from_str::<serde_json::Value>(source)?)?;
    let mut fingerprint = 0xcbf2_9ce4_8422_2325_u64;
    for byte in canonical {
        fingerprint = (fingerprint ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
    }
    Ok(RouteIdentity {
        family: "legacy-custom".into(),
        edition: format!("{fingerprint:016x}"),
    })
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Resume {
    pub character: String,
    pub last: Option<String>,
    pub next: Option<String>,
    pub errand: Option<String>,
}

pub struct VisibleObjective<'a> {
    pub index: usize,
    pub text: &'a str,
    pub checked: bool,
    pub optional: bool,
    pub impact: &'static str,
}

pub struct Tracker {
    pub guide: Guide,
    pub page: usize,
    pub follow: bool,
    pub tasks_locked: bool,
    pub zone: Option<String>,
    pub upgraded: bool,
    profile: String,
    profile_name: String,
    run_character: Option<String>,
    run_mismatch: bool,
    linked_character: String,
    transition_ready: bool,
    route_profiles: RouteProfiles,
    route_options: RouteOptions,
    route_objectives: BTreeSet<String>,
    league: String,
    completed: BTreeMap<String, BTreeSet<String>>,
    observed_rewards: Observations,
    manual_rewards: ManualRewards,
    cleanup: CleanupPlans,
    cleanup_owner: Option<String>,
    cleanup_returns: BTreeMap<String, CleanupReturn>,
    reward_session: RewardSession,
    sessions: BTreeMap<String, SessionProgress>,
    starts: BTreeMap<String, Start>,
    live_only: bool,
    other_routes: Vec<RouteProgress>,
    unresolved: BTreeSet<Unresolved>,
    selected_for_session: bool,
    resume: Option<Resume>,
    review_act: Option<u8>,
    detour: Option<Detour>,
    unavailable_page: Option<String>,
}

impl Tracker {
    pub fn new(guide: Guide, progress: Option<Progress>) -> Self {
        let (mut progress, upgraded) = match progress {
            Some(mut progress) => {
                let upgraded = progress.upgrade();
                (progress, upgraded)
            }
            None => (Progress::current(), false),
        };
        let state = progress
            .routes
            .iter()
            .position(|entry| entry.route == guide.route)
            .map(|index| progress.routes.remove(index).state)
            .unwrap_or_default();
        let page = guide.page_ids.get(&state.area).copied();
        let unavailable_page = (!state.area.is_empty() && page.is_none()).then_some(state.area);
        if let Some(id) = &unavailable_page {
            progress.unresolved.insert(Unresolved {
                route: Some(guide.route.clone()),
                character: None,
                kind: SavedEntry::GuidePage,
                value: id.clone(),
                recent_index: None,
            });
        }
        let route_objectives = guide.route_objectives(&RouteOptions::default(), "");
        Self {
            guide,
            page: page.unwrap_or(0),
            follow: state.follow,
            tasks_locked: progress.tasks_locked,
            zone: None,
            upgraded,
            profile: String::new(),
            profile_name: String::new(),
            run_character: None,
            run_mismatch: false,
            linked_character: String::new(),
            transition_ready: false,
            route_profiles: RouteProfiles::default(),
            route_options: RouteOptions::default(),
            route_objectives,
            league: String::new(),
            completed: state.completed,
            observed_rewards: progress.observed_rewards,
            manual_rewards: ManualRewards::default(),
            cleanup: CleanupPlans::default(),
            cleanup_owner: None,
            cleanup_returns: state.cleanup_returns,
            reward_session: RewardSession::default(),
            sessions: state.sessions,
            starts: state.starts,
            live_only: false,
            other_routes: progress.routes,
            unresolved: progress.unresolved,
            selected_for_session: false,
            resume: None,
            review_act: None,
            detour: state.detour,
            unavailable_page,
        }
    }

    pub fn bind_run(&mut self, character: &str) {
        if !character.is_empty() {
            self.run_character = Some(character.to_owned());
            self.select_profile(None);
        }
    }

    pub fn use_live_log(&mut self) {
        self.live_only = true;
    }

    pub fn live_log(&self) -> bool {
        self.live_only
    }

    pub fn set_league(&mut self, league: &str) {
        self.league = league.to_owned();
        self.route_objectives = self
            .guide
            .route_objectives(&self.route_options, &self.league);
    }

    #[cfg(windows)]
    pub fn timer_scope(&self) -> crate::campaign_timer::Scope {
        crate::campaign_timer::Scope::for_guide(
            &self.guide,
            self.league.clone(),
            self.route_options.clone(),
        )
    }

    pub fn route_options(&self) -> &RouteOptions {
        &self.route_options
    }

    pub fn spoiler_hint(&self, index: usize) -> &'static str {
        self.spoiler_hint_on(&self.guide.pages[self.page], index)
    }

    fn spoiler_hint_on(&self, page: &Page, index: usize) -> &'static str {
        let step = page.objective(index);
        if step
            .and_then(Step::rules)
            .is_some_and(|rules| rules.town_errand)
        {
            "Speak to the marked NPC in town."
        } else if step.is_some_and(|step| !self.guide.story_objectives.contains(step.id())) {
            "Look for the optional objective in this area."
        } else if self.destination_on(page, index).is_some() {
            "Follow the story marker toward the next area."
        } else {
            "Complete the marked story objective."
        }
    }

    pub fn sync_route_profiles(&mut self, profiles: RouteProfiles) -> bool {
        self.route_profiles = profiles;
        self.refresh_route_options()
    }

    fn refresh_route_options(&mut self) -> bool {
        let actor = self.session_character().unwrap_or_default();
        let mut options = self.route_profiles.options(actor);
        if actor.is_empty() && self.route_profiles.has_spoiler_light() {
            options.spoiler_light = true;
        }
        if options == self.route_options {
            return false;
        }
        self.route_options = options;
        self.route_objectives = self
            .guide
            .route_objectives(&self.route_options, &self.league);
        true
    }

    pub fn deferrable(&self, index: usize) -> Option<&str> {
        let step = self.guide.pages[self.page].objective(index)?;
        (self.step_visible(step)
            && !self.completed_key(step.id())
            && !self.guide.story_objectives.contains(step.id()))
        .then(|| step.id())
    }

    pub fn atlas(&self) -> bool {
        self.starts.get(self.route_profile()) == Some(&Start::Atlas)
    }

    fn at_story_handoff(&self) -> bool {
        self.guide.full_release()
            && self.guide.pages[self.page].id == "kingsmarch"
            && !self.completed_key("sail-to-oriath")
            && matches!(
                self.starts.get(self.route_profile()),
                Some(Start::Interludes | Start::NewStory)
            )
    }

    pub fn holding_edition_destination(&self) -> bool {
        self.atlas() || self.at_story_handoff()
    }

    pub fn campaign_notice(&self) -> Option<&'static str> {
        if self.run_mismatch {
            return Some("Different character detected · Choose your run in Campaign Profiles");
        }
        if self.run_character.is_some() && self.logged_character().is_none() {
            return Some(
                "Check the selected run · Log confirmations start when its character is detected",
            );
        }
        if self.atlas() {
            return Some("Atlas retained · Choose the new story in Campaign Edition");
        }
        if self.at_story_handoff() {
            return Some("Act 5 handoff · Sail from Kingsmarch to Oriath Harbour");
        }
        if self.guide.full_release() {
            if self
                .zone
                .as_deref()
                .is_some_and(|area| self.guide.find(area).is_none())
            {
                return Some("Unrecognized area · Open Campaign Guide to find your quest");
            }
            if self.starts.get(self.route_profile()) == Some(&Start::Campaign)
                && self
                    .sessions
                    .get(self.route_profile())
                    .is_some_and(|session| session.area.is_empty())
            {
                return Some("Saved area unavailable · Enter a zone or browse Acts 1–6");
            }
        }
        None
    }

    pub fn select_profile(&mut self, profile: Option<String>) -> bool {
        let name = self.run_character.clone().or(profile).unwrap_or_default();
        let profile = name.to_lowercase();
        if self.profile == profile && (self.selected_for_session || profile.is_empty()) {
            return false;
        }
        let before = self.session_character().map(str::to_owned);
        self.profile = profile;
        self.profile_name = name;
        self.selected_for_session = !self.profile.is_empty();
        self.refresh_route_options();
        if self.handle_character_change(before.as_deref()) {
            self.remember_zone();
        }
        true
    }

    pub fn set_linked_character(&mut self, character: &str) -> bool {
        let character = character.trim().to_lowercase();
        if self.linked_character == character {
            return false;
        }
        self.linked_character = character;
        true
    }

    pub fn apply_log(&mut self, update: Update) -> bool {
        let mut changed = false;
        let mut replay_zone = None;
        if update.replay {
            self.reward_session = RewardSession::default();
            self.run_mismatch = false;
            changed |= self.refresh_route_options();
            self.review_act = None;
            self.resume = None;
            self.zone = None;
        }
        for event in update.events {
            if let Some(expected) = self.run_character.as_deref() {
                let confirmed = self
                    .logged_character()
                    .is_some_and(|name| name.eq_ignore_ascii_case(expected));
                match &event {
                    Event::Login => {
                        changed |= self.run_mismatch;
                        self.run_mismatch = false;
                        self.transition_ready = false;
                    }
                    Event::Character(name, _) if !name.eq_ignore_ascii_case(expected) => {
                        changed |= !self.run_mismatch;
                        self.run_mismatch = true;
                        self.reward_session = RewardSession::default();
                        self.zone = None;
                        self.transition_ready = false;
                        continue;
                    }
                    Event::Character(..) => {
                        changed |= self.run_mismatch;
                        self.run_mismatch = false;
                        if !confirmed {
                            self.transition_ready = false;
                        }
                    }
                    Event::Area(_) if self.run_mismatch => continue,
                    Event::Area(_) if !confirmed => self.transition_ready = false,
                    Event::Reward { character, .. }
                        if !confirmed
                            || character
                                .as_deref()
                                .is_some_and(|name| !name.eq_ignore_ascii_case(expected)) =>
                    {
                        continue;
                    }
                    _ => {}
                }
            }
            if self.live_only
                && matches!(event, Event::Reward { .. })
                && (update.replay
                    || self.reward_session.area().is_none_or(|area| {
                        self.guide.full_release() && self.guide.find(area).is_none()
                    }))
            {
                continue;
            }
            let prior = matches!(&event, Event::Character(..))
                .then(|| self.session_character().map(str::to_owned))
                .flatten();
            changed |= self
                .reward_session
                .observe(&event, &mut self.observed_rewards);
            if matches!(event, Event::Character(..) | Event::Login) {
                changed |= self.refresh_route_options();
            }
            match event {
                Event::Reward {
                    character: None,
                    effect: BEIRA_EFFECT,
                } if !update.replay
                    && !self.live_only
                    && !self.reward_session.has_character()
                    && self.route_profile().is_empty()
                    && self.linked_character.is_empty() =>
                {
                    // Keep the existing guide behavior before the client identifies the character.
                    changed |= self
                        .observed_rewards
                        .record("", BEIRA_EFFECT, self.zone.as_deref());
                }
                Event::Reward {
                    character,
                    effect: BEIRA_EFFECT,
                } if !update.replay => {
                    if let Some(name) = self
                        .session_character()
                        .filter(|name| {
                            character
                                .as_deref()
                                .is_none_or(|recipient| recipient.eq_ignore_ascii_case(name))
                        })
                        .map(str::to_owned)
                        && self
                            .reward_confirmation(BEIRA_OBJECTIVE)
                            .is_some_and(|claim| claim.source == ClaimSource::Log)
                    {
                        changed |= self.remember_confirmed(&name, BEIRA_OBJECTIVE);
                    }
                }
                Event::Reward { .. } => {}
                Event::Character(..) if update.replay => {}
                Event::Character(..) => {
                    if self.handle_character_change(prior.as_deref()) {
                        changed |= self.remember_zone();
                    }
                }
                Event::Area(area) => {
                    if update.replay {
                        replay_zone = Some(Some(area.id));
                    } else {
                        changed |= self.on_zone(Some(area.id));
                    }
                }
                Event::Login => {
                    if !self.live_only {
                        self.selected_for_session = false;
                    }
                    changed |= self.refresh_route_options();
                    self.review_act = None;
                    self.resume = None;
                    if update.replay {
                        replay_zone = Some(None);
                    } else {
                        changed |= self.on_zone(None);
                    }
                }
            }
        }
        if update.replay && self.logged_character().is_some() {
            // A replay can contain multiple level notices for the final login.
            // Treat the final identified character as a new session once.
            self.handle_character_change(None);
        }
        if let Some(zone) = replay_zone {
            self.transition_ready = false;
            self.zone = None;
            changed |= self.on_zone(zone);
        }
        changed
    }

    pub fn merge_reward_history(&mut self, history: Observations) -> bool {
        self.observed_rewards.merge(history)
    }

    pub fn on_zone(&mut self, zone: Option<String>) -> bool {
        if self.atlas() || self.cleaning_up() {
            self.zone = zone;
            self.transition_ready = false;
            return false;
        }
        let previous = self.zone.as_deref().and_then(|area| self.guide.find(area));
        let next = zone.as_deref().and_then(|area| self.guide.find(area));
        let detour_page = self.detour_page();
        let on_detour = detour_page.is_some();
        let rejoined = on_detour
            && detour_page == next
            && matches!(self.detour, Some(Detour::Returning { .. }));
        let mut changed = rejoined;
        if rejoined {
            self.detour = None;
            self.follow = true;
        }
        if !on_detour && (previous != next || next.is_none() && self.zone != zone) {
            self.review_act = match (previous, next) {
                (Some(from), Some(to))
                    if self.guide.pages[from].act.checked_add(1)
                        == Some(self.guide.pages[to].act)
                        && (self.review_act == Some(self.guide.pages[from].act)
                            || self.guide.pages[..to]
                                .iter()
                                .all(|page| page.act != self.guide.pages[to].act)) =>
                {
                    Some(self.guide.pages[from].act)
                }
                (_, Some(to)) if self.guide.pages[to].act_exit => Some(self.guide.pages[to].act),
                (Some(from), None)
                    if self.guide.pages[from].act == 4
                        && !self.guide.full_release()
                        && zone.as_deref().is_some_and(|area| {
                            ["P1_", "P2_", "P3_"]
                                .iter()
                                .any(|prefix| area.starts_with(prefix))
                        }) =>
                {
                    Some(4)
                }
                _ => None,
            }
            .or_else(|| {
                let act = self.review_act?;
                // Keep the pre-exit reminder visible through the town hand-in.
                next.is_some_and(|index| self.guide.pages[index].act == act)
                    .then_some(act)
            });
        }
        if let Some((previous, entered)) = self
            .zone
            .as_deref()
            .zip(zone.as_deref())
            .filter(|_| self.transition_ready && !on_detour)
            && let Some(page) = self.guide.find(previous)
        {
            let page = &self.guide.pages[page];
            let matching = page
                .objectives()
                .filter(|step| self.step_visible(step))
                .filter_map(|step| {
                    let enter = step.rules()?.enter.as_deref()?;
                    (self.guide.find(entered) == self.guide.find_reference(enter))
                        .then(|| step.id().to_owned())
                })
                .collect::<Vec<_>>();
            for key in matching {
                let profile = self.route_profile();
                let inserted = self
                    .completed
                    .entry(profile.to_owned())
                    .or_default()
                    .insert(key.clone());
                changed |= inserted;
                if inserted && let Some(name) = self.session_character().map(str::to_owned) {
                    changed |= self.remember_confirmed(&name, &key);
                }
            }
        }
        // A returning profile can arrive at the harbour without the old
        // Act 4 boss check. Only its observed crossing ends the handoff.
        if self.at_story_handoff()
            && !on_detour
            && self.follow
            && next.is_some_and(|index| self.guide.pages[index].act >= 5)
        {
            changed |= self
                .completed
                .entry(self.route_profile().to_owned())
                .or_default()
                .insert("sail-to-oriath".into());
        }
        self.transition_ready = zone.is_some();
        self.zone = zone;
        if self.follow {
            self.sync_zone();
        }
        changed |= self.update_route_return(previous, next);
        changed |= self.remember_zone();
        changed
    }

    fn update_route_return(&mut self, previous: Option<usize>, next: Option<usize>) -> bool {
        if !self.follow || self.detour_page().is_some() || self.zone.is_none() {
            return false;
        }
        let target = next.and_then(|index| {
            let gate = self.guide.pages[index].route_gate.as_deref()?;
            if self.route_confirmed(gate) {
                return None;
            }
            self.guide
                .objective_ids
                .get(gate)
                .map(|&(source, _)| source)
        });
        let route = self.route_profile();
        let existing = self
            .sessions
            .get(route)
            .and_then(|session| session.return_to.as_deref());
        let wrong_exit = |source: &Page| {
            let Some(destination) = next else {
                return false;
            };
            self.pending_story_on(source)
                .and_then(|rules| rules.landmark.as_deref())
                .is_some_and(|hint| {
                    self.guide.landmark_patch_matches(hint)
                        && hint.wrong_exits.contains(&self.guide.pages[destination].id)
                })
        };
        let mut wanted = target
            .map(|index| self.guide.pages[index].id.as_str())
            .or_else(|| {
                previous
                    .map(|index| &self.guide.pages[index])
                    .filter(|page| wrong_exit(page))
                    .map(Page::id)
            })
            .or_else(|| existing.filter(|id| self.guide.page_with_id(id).is_some_and(wrong_exit)));
        let arrived = next.is_some_and(|index| Some(self.guide.pages[index].id()) == existing);
        let to_town = next.is_some_and(|index| self.guide.pages[index].town());
        if wanted.is_none() && !arrived && (to_town || next.is_none()) {
            wanted = existing.or_else(|| {
                let source = &self.guide.pages[previous?];
                // Arriving in the next act or the Atlas hub completes this
                // travel leg. A missed boss check still stays unchecked.
                if source.act_exit
                    && next.is_some_and(|index| {
                        self.guide.pages[index].act > source.act
                            || index + 1 == self.guide.pages.len()
                    })
                {
                    return None;
                }
                let pending = self.pending_story_on(source).is_some();
                (!source.town() && pending).then_some(source.id.as_str())
            });
        }
        if wanted == existing {
            return false;
        }
        let wanted = wanted.map(str::to_owned);
        self.sessions.entry(route.to_owned()).or_default().return_to = wanted;
        true
    }

    fn pending_story_on<'a>(&self, page: &'a Page) -> Option<&'a ObjectiveRules> {
        page.steps.iter().filter_map(Step::rules).find(|rules| {
            !rules.optional
                && self.route_objectives.contains(&rules.id)
                && rules.pending(&|id| self.completed_key(id))
        })
    }

    fn active_town(&self) -> Option<&Page> {
        let area = self.zone.as_deref()?;
        let page = &self.guide.pages[self.guide.find(area)?];
        (!self.holding_edition_destination() && page.town()).then_some(page)
    }

    pub fn town_visit(&self) -> Option<Visit> {
        let page = self.active_town()?;
        let mut eligible = page
            .objectives()
            .enumerate()
            .filter_map(|(index, step)| {
                let rules = step.rules()?;
                (rules.town_errand
                    && self.route_objectives.contains(&rules.id)
                    && rules.pending(&|id| self.completed_key(id)))
                .then_some((rules, index >= page.steps.len() || rules.optional))
            })
            .collect::<Vec<_>>();
        eligible.sort_by_key(|(_, optional)| *optional);
        let recorded_return = self
            .sessions
            .get(self.route_profile())
            .and_then(|session| session.return_to.as_deref());
        let next = eligible
            .iter()
            .filter(|(_, optional)| !optional)
            .find_map(|(rules, _)| rules.destination.as_deref().or(rules.enter.as_deref()))
            .and_then(|reference| self.guide.find_reference(reference))
            .map(|index| self.guide.pages[index].title.as_str())
            .or_else(|| {
                recorded_return
                    .and_then(|area| self.guide.page_with_id(area))
                    .map(|page| page.title.as_str())
            })
            .or_else(|| self.completed_destination_on(page));
        Some(Visit {
            area: page.id.clone(),
            title: page.title.clone(),
            act: page.act,
            character: self.session_character().map(str::to_owned),
            errands: eligible
                .into_iter()
                .map(|(rules, optional)| Errand {
                    id: rules.id.clone(),
                    action: rules.text.clone(),
                    contact: rules.town_contact.clone(),
                    optional,
                })
                .collect(),
            next: next.map(str::to_owned),
        })
    }

    pub fn confirm_town_errand(&mut self, confirmation: &Confirmation) -> bool {
        let Some(visit) = self.town_visit() else {
            return false;
        };
        if visit.area != confirmation.area
            || visit.character != confirmation.character
            || !visit
                .errands
                .iter()
                .any(|errand| errand.id == confirmation.objective)
        {
            return false;
        }
        self.set_objective_checked(&confirmation.objective, true);
        true
    }
    pub fn route_return(&self) -> Option<(&str, Option<&str>)> {
        let page = self.route_return_page()?;
        let objective = self.pending_story_on(page).map(|rules| rules.text.as_str());
        Some((&page.title, objective))
    }

    fn saved_return_page(&self) -> Option<&Page> {
        if !self.follow || self.detour_page().is_some() || self.holding_edition_destination() {
            return None;
        }
        let target = self
            .sessions
            .get(self.route_profile())?
            .return_to
            .as_deref()?;
        self.guide.page_with_id(target)
    }

    fn route_return_page(&self) -> Option<&Page> {
        let page = self.saved_return_page()?;
        let actionable_errand = self
            .zone
            .as_deref()
            .and_then(|area| self.guide.find(area))
            .is_some_and(|at| {
                self.guide.pages[at]
                    .objectives()
                    .filter_map(Step::rules)
                    .any(|rules| rules.town_errand && rules.pending(&|id| self.completed_key(id)))
            });
        if actionable_errand {
            return None;
        }
        Some(page)
    }
    pub fn follow_current_zone(&mut self) -> bool {
        if self.cleaning_up() {
            return false;
        }
        let route = self.route_profile().to_owned();
        if self
            .sessions
            .get_mut(&route)
            .and_then(|session| session.return_to.take())
            .is_none()
        {
            return false;
        }
        self.remember_zone();
        true
    }
    pub fn logged_character(&self) -> Option<&str> {
        self.reward_session.character()
    }

    pub fn logged_level(&self) -> Option<u8> {
        self.reward_session.character_level()
    }

    pub fn session_character(&self) -> Option<&str> {
        self.logged_character().or_else(|| {
            self.selected_for_session
                .then_some(self.profile_name.as_str())
        })
    }

    fn route_profile(&self) -> &str {
        self.reward_session.character_key().unwrap_or_else(|| {
            if self.selected_for_session {
                &self.profile
            } else {
                ""
            }
        })
    }

    pub fn review_act(&self) -> Option<(u8, &str)> {
        Some((self.review_act?, self.session_character()?))
    }

    pub fn detected_rewards(&self) -> &Observations {
        &self.observed_rewards
    }

    pub fn take_resume(&mut self) -> Option<Resume> {
        self.resume.take()
    }

    fn handle_character_change(&mut self, previous: Option<&str>) -> bool {
        let Some(name) = self.session_character().map(str::to_owned) else {
            return false;
        };
        if previous.is_some_and(|previous| previous.eq_ignore_ascii_case(&name)) {
            return false;
        }
        let key = name.to_lowercase();
        if (self.live_only || self.starts.contains_key(&key))
            && !self.cleaning_up()
            && let Some(&page) = self
                .sessions
                .get(&key)
                .and_then(|session| self.guide.page_ids.get(&session.area))
        {
            self.show_page(page);
        }
        self.resume = if self.atlas()
            || self.cleaning_up()
            || self.campaign_notice().is_some()
            || self.detour_page().is_some()
        {
            None
        } else {
            self.resume_for(&name)
        };
        self.transition_ready = false;
        if previous.is_some() {
            self.review_act = None;
        }
        true
    }

    fn remember_zone(&mut self) -> bool {
        if self.atlas()
            || self.cleaning_up()
            || self.detour_page().is_some()
            || self.route_return().is_some()
        {
            return false;
        }
        let Some((name, area)) = self.session_character().zip(self.zone.as_deref()) else {
            return false;
        };
        let Some(index) = self.guide.find(area) else {
            return false;
        };
        let area = &self.guide.pages[index].id;
        let character = name.to_lowercase();
        let session = self.sessions.entry(character.clone()).or_default();
        if session.area == *area {
            return false;
        }
        if !session.area.is_empty() && !self.guide.page_ids.contains_key(&session.area) {
            self.unresolved.insert(Unresolved {
                route: Some(self.guide.route.clone()),
                character: Some(character),
                kind: SavedEntry::SessionPage,
                value: session.area.clone(),
                recent_index: None,
            });
        }
        session.area.clone_from(area);
        true
    }

    fn remember_confirmed(&mut self, name: &str, key: &str) -> bool {
        let recent = &mut self.sessions.entry(name.to_lowercase()).or_default().recent;
        if recent.last().is_some_and(|last| last == key) {
            return false;
        }
        recent.retain(|prior| prior != key);
        recent.push(key.to_owned());
        true
    }

    fn resume_for(&self, name: &str) -> Option<Resume> {
        let key = name.to_lowercase();
        let session = self.sessions.get(&key)?;
        let page = self
            .guide
            .zone_page(self.zone.as_deref(), &session.area)
            .map(|index| &self.guide.pages[index]);
        let checked = |id: &str| {
            self.completed
                .get(&key)
                .is_some_and(|items| items.contains(id))
        };
        let pending = |rules: &ObjectiveRules| {
            self.route_objectives.contains(&rules.id) && rules.pending(&checked)
        };
        let town = self
            .guide
            .pages
            .iter()
            .filter(|candidate| page.is_some_and(|page| page.act == candidate.act))
            .find_map(|candidate| {
                candidate
                    .objectives()
                    .filter_map(Step::rules)
                    .find(|rules| rules.town_errand && pending(rules))
                    .map(|rules| (candidate, rules))
            });
        let next = if let Some(target) = session
            .return_to
            .as_deref()
            .and_then(|id| self.guide.page_with_id(id))
        {
            Some(target.title.clone())
        } else if let Some((town_page, _)) =
            town.filter(|(town, _)| page.is_none_or(|page| page.id != town.id))
        {
            Some(town_page.title.clone())
        } else {
            page.and_then(|page| {
                page.objectives()
                    .filter_map(Step::rules)
                    .filter(|rules| pending(rules))
                    .find_map(|rules| rules.destination.as_deref().or(rules.enter.as_deref()))
                    .or(page.next.as_deref())
            })
            .and_then(|area| self.guide.find_reference(area))
            .map(|index| self.guide.pages[index].title.clone())
        };
        Some(Resume {
            character: name.to_owned(),
            last: session
                .recent
                .iter()
                .rev()
                .filter(|id| self.route_objectives.contains(*id))
                .find_map(|id| self.guide.objective(id))
                .map(|step| step.text().to_owned()),
            next,
            errand: town.map(|(_, rules)| rules.text.clone()),
        })
    }

    fn step_visible(&self, step: &Step) -> bool {
        self.route_objectives.contains(step.id())
            && step.rules().is_none_or(|rules| {
                rules.visible(&|id| self.completed_key(id))
                    || (rules.reward_id.is_some() && self.completed_key(step.id()))
            })
    }
    pub fn sync_manual_rewards(&mut self, manual: ManualRewards) -> bool {
        if manual == self.manual_rewards {
            return false;
        }
        self.manual_rewards = manual;
        true
    }

    pub fn cleanup_stop(&self) -> Option<(&CleanupTrip, usize, &'static reward_catalog::Reward)> {
        let name = self.session_character()?;
        let trip = self.cleanup.get(name).filter(|trip| !trip.deferred)?;
        let key = self.route_profile();
        let (index, reward) = trip
            .pending(|id| {
                let legacy = reward_catalog::by_id(id)
                    .and_then(|reward| reward.legacy_objective)
                    .is_some_and(|objective| self.legacy_checked(objective));
                self.manual_rewards
                    .confirmation(&self.observed_rewards, key, id, legacy)
                    .is_some()
            })
            .next()?;
        Some((trip, index, reward))
    }

    fn cleaning_up(&self) -> bool {
        self.cleanup_stop().is_some()
            || self
                .cleanup_owner
                .as_deref()
                .zip(self.session_character())
                .is_some_and(|(owner, character)| owner.eq_ignore_ascii_case(character))
    }

    pub fn sync_cleanup(&mut self, plans: CleanupPlans) -> bool {
        if self.cleanup == plans {
            return self.refresh_cleanup();
        }
        self.cleanup = plans;
        self.refresh_cleanup();
        true
    }

    pub fn refresh_cleanup(&mut self) -> bool {
        let owner = self.session_character().map(str::to_lowercase);
        let next = self.cleanup_stop().and(owner.clone());
        let changed = self.cleanup_owner != next;
        if changed {
            self.cleanup_owner = next;
            self.transition_ready = false;
        }
        let Some(owner) = owner else {
            return changed;
        };
        if self.cleanup_owner.is_some() {
            if changed {
                if let Some(anchor) = self.cleanup_returns.get(&owner).cloned() {
                    self.restore_cleanup_page(&anchor);
                } else {
                    self.cleanup_returns.insert(
                        owner,
                        CleanupReturn {
                            area: self.guide.pages[self.page].id.clone(),
                            follow: self.follow,
                            detour: self.detour.clone(),
                        },
                    );
                }
                self.resume = None;
                self.review_act = None;
            }
            return changed;
        }
        if let Some(anchor) = self.cleanup_returns.remove(&owner) {
            if !self.atlas()
                && self.restore_cleanup_page(&anchor)
                && self.follow
                && self.zone.as_deref().and_then(|area| self.guide.find(area)) != Some(self.page)
            {
                self.detour
                    .get_or_insert(Detour::Returning { area: anchor.area });
                self.follow = false;
            }
            return true;
        }
        changed
    }

    fn restore_cleanup_page(&mut self, anchor: &CleanupReturn) -> bool {
        let Some(&page) = self.guide.page_ids.get(&anchor.area) else {
            self.unresolved.insert(Unresolved {
                route: Some(self.guide.route.clone()),
                character: self.session_character().map(str::to_lowercase),
                kind: SavedEntry::DetourPage,
                value: anchor.area.clone(),
                recent_index: None,
            });
            return false;
        };
        self.show_page(page);
        self.follow = anchor.follow;
        self.detour.clone_from(&anchor.detour);
        true
    }

    pub fn reward_at(&self, index: usize) -> Option<(&str, &str, bool)> {
        let step = self.guide.pages[self.page].objective(index)?;
        let reward = step.rules()?.reward_id.as_deref()?;
        if self.atlas() || !self.step_visible(step) {
            return None;
        }
        let profile = self.profile_for_objective(step.id());
        let character = self.session_character().unwrap_or(profile);
        (!character.is_empty()).then(|| (character, reward, self.completed_key(step.id())))
    }

    fn reward_id(&self, key: &str) -> Option<&str> {
        self.guide.objective(key)?.rules()?.reward_id.as_deref()
    }

    fn profile_for_objective(&self, key: &str) -> &str {
        let profile = self.route_profile();
        if profile.is_empty() && self.reward_id(key).is_some() {
            &self.linked_character
        } else {
            profile
        }
    }

    fn completed_key(&self, key: &str) -> bool {
        if self.reward_id(key).is_some() {
            return self.reward_confirmation(key).is_some();
        }
        self.legacy_checked(key)
    }

    fn legacy_checked(&self, key: &str) -> bool {
        self.completed
            .get(self.profile_for_objective(key))
            .is_some_and(|checked| checked.contains(key))
    }

    fn reward_confirmation(&self, key: &str) -> Option<RewardConfirmation<'_>> {
        self.manual_rewards.confirmation(
            &self.observed_rewards,
            self.profile_for_objective(key),
            self.reward_id(key)?,
            self.legacy_checked(key),
        )
    }
    pub fn objectives(&self) -> impl Iterator<Item = VisibleObjective<'_>> {
        self.objectives_on(&self.guide.pages[self.page])
    }

    fn objectives_on<'a>(&'a self, page: &'a Page) -> impl Iterator<Item = VisibleObjective<'a>> {
        page.objectives()
            .enumerate()
            .filter(move |(_, step)| !self.holding_edition_destination() && self.step_visible(step))
            .map(move |(index, step)| VisibleObjective {
                index,
                text: step.text(),
                checked: self.completed_key(step.id()),
                optional: index >= page.steps.len()
                    || step.rules().is_some_and(|rules| rules.optional),
                impact: if self.guide.story_objectives.contains(step.id()) {
                    Category::Story.impact()
                } else {
                    page.objective_category(index, step.rules().expect("indexed step"))
                        .impact()
                },
            })
    }

    pub fn next_objective(&self) -> Option<VisibleObjective<'_>> {
        self.next_objective_on(&self.guide.pages[self.page])
    }

    fn next_objective_on<'a>(&'a self, page: &'a Page) -> Option<VisibleObjective<'a>> {
        self.objectives_on(page)
            .filter(|objective| !objective.checked)
            .min_by_key(|objective| objective.optional)
    }

    pub fn campaign_snapshot(&self, live: bool) -> BrowserSnapshot {
        let character = self.session_character().map(str::to_owned);
        BrowserSnapshot {
            family: self.guide.identity().family.clone(),
            edition: self.guide.identity().edition.clone(),
            version: self.guide.displayed_version(),
            spoiler_light: self.route_options.spoiler_light,
            current: self.browser_current(live),
            resume: character.as_deref().and_then(|name| self.resume_for(name)),
            character,
            entries: self.browser_entries(),
        }
    }

    fn browser_current(&self, live: bool) -> BrowserCurrent {
        let route_page = self
            .sessions
            .get(self.route_profile())
            .and_then(|session| self.guide.page_with_id(&session.area));
        let live_page = live
            .then_some(self.zone.as_deref())
            .flatten()
            .and_then(|area| self.guide.find(area))
            .map(|index| &self.guide.pages[index]);
        let (page, mode) = if let Some(index) = self.detour_page() {
            (&self.guide.pages[index], "Pinned route")
        } else if let Some(page) = self.route_return_page() {
            (page, "Return to objective")
        } else if let Some(page) = live_page {
            (page, "Live objective")
        } else if let Some(page) = route_page {
            (page, "Saved objective")
        } else {
            (&self.guide.pages[self.page], "Guide page")
        };
        if let Some((_, _, reward)) = self.cleanup_stop() {
            let directions = crate::reward_cleanup::directions(reward.id);
            let area = directions
                .as_ref()
                .map_or(reward.source, |directions| directions.area);
            let task = directions
                .as_ref()
                .map_or(reward.effect, |directions| directions.claim);
            return BrowserCurrent {
                act: reward_catalog::groups(self.guide.full_release())
                    .iter()
                    .take(usize::from(self.guide.campaign_acts()))
                    .position(|(_, rewards)| {
                        rewards.iter().any(|candidate| candidate.id == reward.id)
                    })
                    .map_or(0, |index| (index + 1) as u8),
                area: area.to_owned(),
                mode: "Pinned reward cleanup".into(),
                target: None,
                area_id: None,
                task: task.to_owned(),
                masked_task: "Follow the saved reward cleanup trip.".into(),
                destination: directions.map(|directions| directions.waypoint.to_owned()),
            };
        }
        let next = self.next_objective_on(page);
        let destination = next
            .as_ref()
            .and_then(|step| self.destination_on(page, step.index))
            .or_else(|| {
                next.as_ref()
                    .is_none_or(|step| step.optional)
                    .then(|| self.completed_destination_on(page))
                    .flatten()
            });
        let pause = self
            .holding_edition_destination()
            .then(|| self.campaign_notice())
            .flatten();
        let task = pause
            .or_else(|| next.as_ref().map(|step| step.text))
            .unwrap_or_else(|| {
                if destination.is_some() {
                    "Continue to the next area."
                } else {
                    "No pending objectives on this page."
                }
            });
        let masked_task = if pause.is_some() {
            "Check the next story step in game."
        } else {
            next.as_ref()
                .map_or(task, |step| self.spoiler_hint_on(page, step.index))
        };
        BrowserCurrent {
            act: page.act,
            area: page.title.clone(),
            mode: mode.into(),
            target: next
                .as_ref()
                .filter(|_| pause.is_none())
                .and_then(|step| page.objective(step.index))
                .map(|step| step.id().to_owned()),
            area_id: live
                .then_some(self.zone.as_deref())
                .flatten()
                .filter(|area| {
                    self.guide
                        .find(area)
                        .is_some_and(|index| self.guide.pages[index].id == page.id)
                })
                .map(str::to_owned)
                .or_else(|| page.areas.first().cloned()),
            task: task.to_owned(),
            masked_task: masked_task.to_owned(),
            destination: destination.map(str::to_owned),
        }
    }

    fn browser_entries(&self) -> Vec<BrowserEntry> {
        let related: BTreeSet<&str> = self
            .guide
            .pages
            .iter()
            .flat_map(Page::objectives)
            .filter(|step| self.route_objectives.contains(step.id()))
            .filter_map(|step| step.rules()?.lookup.as_deref())
            .flat_map(|lookup| lookup.related.iter().map(String::as_str))
            .collect();
        let mut entries = Vec::new();
        for page in &self.guide.pages {
            let eligible: Vec<_> = page
                .objectives()
                .filter(|step| self.route_objectives.contains(step.id()))
                .collect();
            if eligible.is_empty()
                && page
                    .category
                    .is_some_and(|category| !category.in_preset(self.route_options.preset))
            {
                continue;
            }
            let mut page_details = eligible
                .iter()
                .map(|step| format!("{} · {}", self.browser_step_state(step), step.text()))
                .collect::<Vec<_>>();
            if let Some(note) = &page.review_notice {
                page_details.insert(0, format!("Provisional · {note}"));
            }
            entries.push(BrowserEntry {
                key: page.id.clone(),
                act: page.act,
                area: page.title.clone(),
                title: page.title.clone(),
                zone: true,
                area_id: page.areas.first().cloned().unwrap_or_default(),
                terms: page.areas.join(" "),
                detail: if page_details.is_empty() {
                    "No objectives for the current route preset.".into()
                } else {
                    page_details.join("\r\n\r\n")
                },
            });
            for step in eligible
                .into_iter()
                .filter(|step| !related.contains(step.id()))
            {
                let Some(rules) = step.rules() else { continue };
                let reward = rules.reward_id.as_deref().and_then(reward_catalog::by_id);
                let title = rules
                    .lookup
                    .as_deref()
                    .map(|lookup| lookup.quest.as_str())
                    .or_else(|| reward.map(|reward| reward.effect))
                    .unwrap_or_else(|| step.text());
                let contacts = rules.town_contact.as_deref().unwrap_or("");
                let mut terms = format!("{} {contacts}", step.text());
                let mut detail =
                    format!("{}\r\n\r\n{}", self.browser_step_state(step), step.text());
                if let Some(reward) = reward {
                    terms.push_str(&format!(" {} {}", reward.source, reward.effect));
                    if let Some(directions) = (self.guide.route.family == "poe2")
                        .then(|| crate::reward_cleanup::directions(reward.id))
                        .flatten()
                    {
                        terms.push_str(&format!(" {}", directions.claim));
                        detail = format!(
                            "{}\r\n\r\nClaim · {}\r\n\r\nReward · {}",
                            self.browser_step_state(step),
                            if self.guide.objective_corrected(step.id()) {
                                step.text()
                            } else {
                                directions.claim
                            },
                            reward.effect
                        );
                    }
                }
                if let Some(lookup) = &rules.lookup {
                    for term in &lookup.aliases {
                        terms.push(' ');
                        terms.push_str(term);
                    }
                    for related in &lookup.related {
                        if self.route_objectives.contains(related)
                            && let Some(related) = self.guide.objective(related)
                        {
                            terms.push(' ');
                            terms.push_str(related.text());
                        }
                    }
                }
                entries.push(BrowserEntry {
                    key: rules.id.clone(),
                    act: page.act,
                    area: page.title.clone(),
                    title: title.to_owned(),
                    zone: false,
                    area_id: page.areas.first().cloned().unwrap_or_default(),
                    terms,
                    detail,
                });
            }
        }
        entries
    }

    fn browser_step_state(&self, step: &Step) -> &'static str {
        if self.guide.objective_corrected(step.id()) {
            return match (self.completed_key(step.id()), self.step_visible(step)) {
                (true, _) => "Confirmed · Corrected guidance",
                (false, false) => "Earlier steps pending · Corrected guidance",
                _ => "To do · Corrected guidance",
            };
        }
        if self.completed_key(step.id()) {
            "Confirmed"
        } else if !self.step_visible(step) {
            "Earlier steps pending"
        } else {
            "To do"
        }
    }

    pub fn landmark(&self) -> Option<LandmarkContext<'_>> {
        if self.holding_edition_destination() || self.cleaning_up() {
            return None;
        }
        let returning = self.route_return_page();
        let rules = match returning {
            Some(page) => self.pending_story_on(page)?,
            None => self.next_objective_rules()?,
        };
        let cue = rules.landmark.as_deref()?;
        Some(LandmarkContext {
            id: &rules.id,
            cue,
            destination: &self.guide.page_with_id(&cue.destination)?.title,
            returning: returning.is_some(),
            patch_matches: self.guide.landmark_patch_matches(cue),
        })
    }

    fn next_objective_rules(&self) -> Option<&ObjectiveRules> {
        self.guide.pages[self.page]
            .objective(self.next_objective()?.index)?
            .rules()
    }

    #[cfg(windows)]
    pub fn reviewed_xp_area(&self, area: &str) -> bool {
        !self.holding_edition_destination()
            && self.guide.identity() == &RouteIdentity::bundled()
            && self.guide.early_access_patch_matches("0.5.5")
            && self.guide.find(area).is_some_and(|index| {
                let page = &self.guide.pages[index];
                !page.town() && !matches!(page.id(), "trial-of-the-sekhemas" | "temple-of-chaos")
            })
    }

    pub fn show_ascendancy_link(&self) -> bool {
        !self.atlas()
            && !self.cleaning_up()
            && !self.holding_edition_destination()
            && self.guide.early_access_patch_matches("0.5.5")
            && self.route_options.preset != Preset::Story
            && matches!(
                self.guide.pages[self.page].id(),
                "traitors-passage"
                    | "trial-of-the-sekhemas"
                    | "chimeral-wetlands"
                    | "temple-of-chaos"
            )
    }

    pub fn boss_prep(&self) -> Option<(&str, &boss_prep::Card)> {
        if self.atlas() || self.holding_edition_destination() || self.cleaning_up() {
            return None;
        }
        let from_town = self
            .active_town()
            .and_then(|_| self.saved_return_page())
            .and_then(|page| self.pending_story_on(page))
            .filter(|rules| rules.boss_prep.is_some());
        let rules = from_town.or_else(|| self.next_objective_rules())?;
        let card = rules.boss_prep.as_deref()?;
        self.guide
            .early_access_patch_matches(&card.patch)
            .then_some((&rules.id, card))
    }

    fn route_confirmed(&self, objective: &str) -> bool {
        let mut pending = vec![objective];
        let mut visited = BTreeSet::new();
        while let Some(id) = pending.pop() {
            if !visited.insert(id) {
                continue;
            }
            if !self.completed_key(id) {
                return false;
            }
            if let Some(rules) = self.guide.objective(id).and_then(Step::rules) {
                pending.extend(rules.prerequisites().iter().map(String::as_str));
            }
        }
        true
    }
    fn branch_destination(&self, page: &Page) -> Option<&str> {
        let plan = page.branch_plan.as_ref()?;
        if !self.route_confirmed(&plan.after) || self.route_confirmed(&plan.before) {
            return None;
        }
        let branch = plan
            .choices
            .iter()
            .find(|branch| !self.route_confirmed(&branch.objective))?;
        self.guide
            .find_reference(&branch.start)
            .map(|index| self.guide.pages[index].title.as_str())
    }

    pub fn objective_destination(&self, index: usize) -> Option<&str> {
        self.destination_on(&self.guide.pages[self.page], index)
    }

    fn destination_on(&self, page: &Page, index: usize) -> Option<&str> {
        let rules = page.objective(index)?.rules()?;
        if let Some(reference) = rules.destination.as_deref().or(rules.enter.as_deref()) {
            return self
                .guide
                .find_reference(reference)
                .map(|index| self.guide.pages[index].title.as_str());
        }
        page.branch_plan
            .as_ref()
            .filter(|plan| plan.before == rules.id)?;
        self.branch_destination(page)
    }

    pub fn completed_page_destination(&self) -> Option<&str> {
        self.completed_destination_on(&self.guide.pages[self.page])
    }

    fn completed_destination_on(&self, page: &Page) -> Option<&str> {
        self.branch_destination(page)
            .or_else(|| {
                // Completed optional hand-ins can lead back to a later waypoint
                // than the town's initial exit, even after consuming the reward.
                page.steps
                    .iter()
                    .rev()
                    .filter_map(Step::rules)
                    .filter(|rules| {
                        page.next.is_some()
                            && rules.town_errand
                            && rules.optional
                            && self.completed_key(&rules.id)
                    })
                    .find_map(|rules| rules.destination.as_deref())
                    .and_then(|area| self.guide.find_reference(area))
                    .map(|index| self.guide.pages[index].title.as_str())
            })
            .or_else(|| {
                page.next
                    .as_deref()
                    .and_then(|reference| self.guide.find_reference(reference))
                    .map(|index| self.guide.pages[index].title.as_str())
            })
            .or_else(|| {
                page.steps
                    .iter()
                    .enumerate()
                    .filter(|(_, step)| {
                        self.step_visible(step)
                            && self.completed_key(step.id())
                            && !step.rules().is_some_and(|rules| rules.optional)
                    })
                    .filter_map(|(index, _)| self.destination_on(page, index))
                    .next_back()
            })
    }
    pub fn objective_explanation(&self, index: usize) -> Option<String> {
        let objective = self
            .objectives()
            .find(|objective| objective.index == index)?;
        let page = &self.guide.pages[self.page];
        let step = page.objective(index)?;
        if let Some(reward) = step
            .rules()
            .and_then(|rules| rules.reward_id.as_deref())
            .and_then(reward_catalog::by_id)
        {
            if let Some(confirmed) = self.reward_confirmation(step.id()) {
                let source = match confirmed.source {
                    ClaimSource::Log => "The game log confirmed this reward.",
                    ClaimSource::Manual => "This reward was checked manually.",
                };
                if reward.choices.is_empty() {
                    return Some(format!("{source} {}.", reward.effect));
                }
                let benefit = confirmed
                    .benefit
                    .and_then(|id| reward.choices.iter().find(|choice| choice.id == id))
                    .map_or("Choice unknown", |choice| choice.title);
                let label = if confirmed.manual_choice {
                    "Recorded choice"
                } else {
                    "Choice"
                };
                return Some(format!(
                    "{source} {label} · {benefit}. Open Permanent Rewards to review it."
                ));
            }
            let path = if reward.effects.is_empty() && reward.choices.is_empty() {
                "Confirm this reward by hand after claiming it in the game."
            } else {
                "A recognized grant can confirm this reward. Check it by hand if you have already claimed it."
            };
            return Some(format!("{path} {}.", reward.effect));
        }
        let rules = step.rules();
        let prerequisites = rules.map_or(&[][..], ObjectiveRules::prerequisites);
        let mut explanation = if prerequisites.len() > 1 {
            format!(
                "Shown after all {} prerequisite steps were confirmed.",
                prerequisites.len()
            )
        } else {
            match rules
                .and_then(|rules| rules.prerequisites().first())
                .and_then(|id| self.guide.objective(id))
            {
                Some(prerequisite) => {
                    format!(
                        "Shown after this step was confirmed: {}",
                        prerequisite.text()
                    )
                }
                None if index >= page.steps.len() => {
                    format!("Optional campaign reward listed for {}.", page.title)
                }
                None if self.follow
                    && self.zone.as_deref().and_then(|area| self.guide.find(area))
                        == Some(self.page) =>
                {
                    format!("The game log placed you in {}.", page.title)
                }
                None => format!("This step belongs to the {} guide page.", page.title),
            }
        };
        if let Some(destination) = rules
            .and_then(|rules| rules.enter.as_deref())
            .and_then(|area| self.guide.find_reference(area))
        {
            explanation.push_str(&format!(
                " The guide can confirm travel to {}.",
                self.guide.pages[destination].title
            ));
        } else if objective.checked {
            explanation.push_str(" This step is checked.");
        }
        Some(explanation)
    }

    #[cfg(test)]
    fn checked(&self, index: usize) -> bool {
        self.objectives()
            .any(|objective| objective.index == index && objective.checked)
    }

    pub fn toggle_objective(&mut self, index: usize) -> bool {
        if self.holding_edition_destination() {
            return false;
        }
        let page = &self.guide.pages[self.page];
        let Some(step) = page.objective(index).filter(|step| self.step_visible(step)) else {
            return false;
        };
        let key = step.id().to_owned();
        if self
            .reward_confirmation(&key)
            .is_some_and(|claim| claim.source == ClaimSource::Log)
        {
            return false;
        }
        let checked = self.completed_key(&key);
        self.set_objective_checked(&key, !checked);
        true
    }

    fn set_objective_checked(&mut self, key: &str, checked: bool) {
        let profile = self.profile_for_objective(key).to_owned();
        let keys = self.completed.entry(profile.clone()).or_default();
        if checked {
            keys.insert(key.to_owned());
            if let Some(name) = self.session_character().map(str::to_owned) {
                self.remember_zone();
                self.remember_confirmed(&name, key);
            }
        } else {
            keys.remove(key);
            if let Some(session) = self.sessions.get_mut(&profile) {
                session.recent.retain(|prior| prior != key);
            }
        }
    }
    pub fn manual(&mut self, offset: isize) {
        if self.atlas() || self.cleaning_up() {
            return;
        }
        let mut new_page = self.page;
        let mut candidate = new_page;
        let mut remaining = offset.unsigned_abs();
        while remaining > 0
            && let Some(index) = candidate
                .checked_add_signed(offset.signum())
                .filter(|&index| index < self.guide.pages.len())
        {
            candidate = index;
            if self.guide.pages[index]
                .objectives()
                .any(|step| self.route_objectives.contains(step.id()))
            {
                new_page = index;
                remaining -= 1;
            }
        }
        if new_page != self.page {
            self.show_page(new_page);
            self.follow = false;
            if self.returning_to_detour() {
                self.detour = None;
            }
        }
    }

    pub fn toggle_follow(&mut self) {
        if self.cleaning_up() {
            return;
        }
        if self.returning_to_detour() {
            self.detour = None;
        }
        self.follow = !self.follow;
        if self.follow {
            self.follow_current_zone();
            self.sync_zone();
        }
    }

    fn detour_page(&self) -> Option<usize> {
        self.guide
            .page_ids
            .get(self.detour.as_ref()?.area())
            .copied()
    }

    fn returning_to_detour(&self) -> bool {
        matches!(self.detour, Some(Detour::Returning { .. })) && self.detour_page().is_some()
    }

    pub fn detour_status(&self) -> Option<(&str, bool)> {
        let page = &self.guide.pages[self.detour_page()?];
        Some((
            &page.title,
            matches!(self.detour, Some(Detour::Returning { .. })),
        ))
    }

    pub fn pin_step(&mut self) {
        if self.atlas() || self.cleaning_up() {
            return;
        }
        self.unavailable_page = None;
        self.detour = Some(Detour::Pinned {
            area: self.guide.pages[self.page].id.clone(),
            follow: self.follow || self.returning_to_detour(),
        });
        self.review_act = None;
        self.resume = None;
    }

    pub fn resume_route(&mut self) -> bool {
        if self.cleaning_up() {
            return false;
        }
        let Some(page) = self.detour_page() else {
            return false;
        };
        let Some(Detour::Pinned { area, follow }) = self
            .detour
            .take_if(|detour| matches!(detour, Detour::Pinned { .. }))
        else {
            return false;
        };
        self.show_page(page);
        let in_pinned_zone =
            self.zone.as_deref().and_then(|zone| self.guide.find(zone)) == Some(page);
        self.follow = follow && in_pinned_zone;
        if follow && !in_pinned_zone {
            self.detour = Some(Detour::Returning { area });
        }
        self.transition_ready = in_pinned_zone;
        true
    }

    fn sync_zone(&mut self) {
        if self.atlas() {
            return;
        }
        if let Some(page) = self.zone.as_deref().and_then(|zone| self.guide.find(zone)) {
            self.show_page(page);
        }
    }

    fn show_page(&mut self, page: usize) {
        self.page = page;
        self.unavailable_page = None;
    }

    pub fn progress(&self) -> Progress {
        let mut progress = Progress::current();
        progress.tasks_locked = self.tasks_locked;
        progress.observed_rewards.clone_from(&self.observed_rewards);
        progress.unresolved.clone_from(&self.unresolved);
        progress.routes.clone_from(&self.other_routes);
        progress.routes.push(RouteProgress {
            route: self.guide.route.clone(),
            state: RouteState {
                area: self
                    .unavailable_page
                    .clone()
                    .unwrap_or_else(|| self.guide.pages[self.page].id.clone()),
                follow: self.follow,
                completed: self.completed.clone(),
                sessions: self.sessions.clone(),
                starts: self.starts.clone(),
                detour: self.detour.clone(),
                cleanup_returns: self.cleanup_returns.clone(),
            },
        });
        progress
    }

    pub fn progress_review(&self) -> String {
        let mut entries = self.unresolved.clone();
        let mut missing = |character: Option<&str>, kind: SavedEntry, value: &str| {
            if !value.is_empty() && !self.entry_exists(kind, value) {
                entries.insert(Unresolved {
                    route: Some(self.guide.route.clone()),
                    character: character.map(str::to_owned),
                    kind,
                    value: value.to_owned(),
                    recent_index: None,
                });
            }
        };
        for (character, checked) in &self.completed {
            for id in checked {
                missing(Some(character), SavedEntry::CheckedObjective, id);
            }
        }
        for (character, session) in &self.sessions {
            missing(Some(character), SavedEntry::SessionPage, &session.area);
            for id in &session.recent {
                missing(Some(character), SavedEntry::RecentObjective, id);
            }
        }
        if let Some(detour) = &self.detour {
            missing(None, SavedEntry::DetourPage, detour.area());
        }
        let mut report = format!(
            "Active route: {} / {}",
            self.guide.route.family, self.guide.route.edition
        );
        let mut other_routes = self
            .other_routes
            .iter()
            .map(|entry| &entry.route)
            .collect::<Vec<_>>();
        other_routes.sort();
        for route in other_routes {
            report.push_str(&format!(
                "\r\nOther saved route: {} / {}",
                route.family, route.edition
            ));
        }
        let entries = entries
            .into_iter()
            .filter(|entry| {
                entry.route.as_ref() != Some(&self.guide.route)
                    || !self.entry_exists(entry.kind, &entry.value)
            })
            .collect::<Vec<_>>();
        if entries.is_empty() {
            report.push_str("\r\n\r\nNo unmatched campaign entries require review for this route.");
        } else {
            let count = entries.len();
            let noun = if count == 1 { "entry" } else { "entries" };
            report.push_str(&format!("\r\n\r\n{count} {noun} to review"));
        }
        for entry in entries {
            let route = entry.route.map_or_else(
                || "Unidentified legacy route".into(),
                |route| format!("{} / {}", route.family, route.edition),
            );
            let character = match entry.character.as_deref() {
                Some("") => "Shared progress",
                Some(character) => character,
                None => "Guide",
            };
            let kind = match entry.kind {
                SavedEntry::GuidePage => "Saved guide page",
                SavedEntry::SessionPage => "Last zone",
                SavedEntry::DetourPage => "Pinned detour",
                SavedEntry::CheckedObjective => "Checked objective",
                SavedEntry::RecentObjective => "Recent objective",
            };
            report.push_str(&format!(
                "\r\n\r\n{route} • {character} • {kind}\r\n{}",
                entry.value
            ));
        }
        report
    }

    fn entry_exists(&self, kind: SavedEntry, value: &str) -> bool {
        match kind {
            SavedEntry::GuidePage | SavedEntry::SessionPage | SavedEntry::DetourPage => {
                self.guide.page_ids.contains_key(value)
            }
            SavedEntry::CheckedObjective | SavedEntry::RecentObjective => {
                self.guide.objective_ids.contains_key(value)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const V010_SAVE: &str = r#"{
        "area": "g1_town",
        "follow": false,
        "tasks_locked": true,
        "completed": {
            "": ["g1_11:Defeat the Crowbell and use its Book of Specialisation."],
            "test_ranger": ["g1_5:Activate all three obelisks and collect the runes from their encounters."],
            "test_monk": ["g1_2:Find the Grelwood exit along the edge of Clearfell."]
        },
        "sessions": {
            "test_ranger": {
                "area": "g1_5",
                "recent": [
                    "g1_5:Activate all three obelisks and collect the runes from their encounters.",
                    "old_custom_zone:Unmatched recent objective."
                ]
            },
            "test_monk": {
                "area": "g1_2",
                "recent": ["g1_2:Find the Grelwood exit along the edge of Clearfell."]
            }
        }
    }"#;

    #[test]
    fn presets_preserve_prerequisites_and_gate_league_encounters_by_version() {
        let source = r#"{
          "family":"fixture", "edition":"early", "version":"v2",
          "pages":[
            { "id":"main", "act":1, "title":"Fixture area", "areas":["main_1"],
              "steps":[
                {"id":"advance","text":"Complete the marked quest.","after":"find-key"},
                {"id":"power","text":"Claim a permanent bonus.","category":"power"},
                {"id":"loot","text":"Open a loot chest.","category":"loot"},
                {"id":"event","text":"Complete the league event.","category":"league","league":{"profile":"example","version":"v2"}}
              ], "reward":{"id":"trial","text":"Attempt the trial.","category":"trial"}
            },
            { "id":"key-area", "act":1, "title":"Fixture key area", "areas":["main_2"],
              "steps":[{"id":"find-key","text":"Find the key.","category":"unlock"}] }
          ]
        }"#;
        let mut tracker = Tracker::new(Guide::parse(source).unwrap(), None);
        tracker.select_profile(Some("Test_Story".into()));
        let profiles = || {
            serde_json::from_value(json!({
                "test_story": {"preset":"story","spoiler_light":true},
                "test_power": {"preset":"power"},
                "test_full": {"preset":"full"},
                "test_deferred":{"preset":"full","deferred":["loot"]}
            }))
            .unwrap()
        };
        let visible = |tracker: &Tracker| {
            let page = &tracker.guide.pages[tracker.page];
            tracker
                .objectives()
                .map(|step| page.objective(step.index).unwrap().id().to_owned())
                .collect::<Vec<_>>()
        };
        tracker.sync_route_profiles(profiles());
        assert!(tracker.route_options().spoiler_light);
        assert!(visible(&tracker).is_empty());
        tracker.manual(1);
        assert_eq!(visible(&tracker), ["find-key"]);
        assert!(
            tracker.deferrable(0).is_none(),
            "story prerequisites cannot be deferred"
        );
        assert!(tracker.toggle_objective(0));
        tracker.manual(-1);
        assert_eq!(visible(&tracker), ["advance"]);

        tracker.select_profile(Some("Test_Power".into()));
        assert_eq!(visible(&tracker), ["power", "trial"]);
        assert!(!tracker.route_options().spoiler_light);
        tracker.manual(1);
        assert!(!tracker.objectives().next().unwrap().checked);
        assert!(tracker.toggle_objective(0));
        tracker.manual(-1);
        assert_eq!(visible(&tracker), ["advance", "power", "trial"]);

        tracker.select_profile(Some("Test_Full".into()));
        assert_eq!(visible(&tracker), ["power", "loot", "trial"]);
        tracker.set_league("example");
        assert_eq!(visible(&tracker), ["power", "loot", "event", "trial"]);
        tracker.guide.version = "v3".into();
        tracker.set_league("example");
        assert_eq!(visible(&tracker), ["power", "loot", "trial"]);
        assert!(
            Guide::parse(&source.replace("\"after\":\"find-key\"", "\"after\":\"event\"")).is_err()
        );

        tracker.select_profile(Some("Test_Deferred".into()));
        assert_eq!(visible(&tracker), ["power", "trial"]);
        tracker.sync_route_profiles(RouteProfiles::default());
        assert_eq!(visible(&tracker), ["power", "loot", "trial"]);
        assert!(!tracker.completed_key("loot"));
        tracker.sync_route_profiles(profiles());
        tracker.select_profile(Some("Test_Story".into()));
        assert_eq!(visible(&tracker), ["advance"]);
    }

    #[test]
    fn boss_prep_remains_available_after_leaving_and_reentering_without_confirming_the_fight() {
        for (id, encounter, arena, town) in [
            ("count-geonor", "Count Geonor", "G1_15", "G1_town"),
            (
                "cross-dreadnought",
                "Jamanra, the Abomination",
                "G2_12",
                "G2_town",
            ),
            (
                "defeat-doryani",
                "Doryani, Royal Thaumaturge",
                "G3_17",
                "G3_town",
            ),
        ] {
            let mut tracker = Tracker::new(Guide::load(None).unwrap(), None);
            tracker.select_profile(Some("Fixture_Ranger".into()));
            tracker.on_zone(Some(arena.into()));
            let (objective, prep) = tracker.boss_prep().unwrap();
            assert_eq!(objective, id);
            assert_eq!(prep.encounter, encounter);
            assert_eq!(prep.patch, "0.5.5");

            // A failed encounter can reload the same zone or put the player back in town.
            tracker.on_zone(Some(arena.into()));
            tracker.on_zone(Some(town.into()));
            assert_eq!(tracker.boss_prep().unwrap().0, id);
            assert!(!tracker.completed_key(id));
            assert!(!tracker.completed_key("ogham-manor-optional-reward"));
            assert!(!tracker.completed_key("claim-ancient-vows"));

            tracker.on_zone(Some(arena.into()));
            assert_eq!(tracker.boss_prep().unwrap().0, id);
            assert!(!tracker.completed_key(id));
            let next = tracker.next_objective().unwrap().index;
            assert!(tracker.toggle_objective(next));
            assert!(tracker.completed_key(id));
            assert!(tracker.boss_prep().is_none());
        }
    }

    #[test]
    fn boss_prep_requires_reviewed_patch_evidence_and_manual_objective() {
        let mut full = Tracker::new(Guide::bundled(Edition::FullRelease).unwrap(), None);
        full.on_zone(Some("G1_15".into()));
        assert!(full.boss_prep().is_none());
        let mut other_patch = Tracker::new(Guide::load(None).unwrap(), None);
        other_patch.guide.version = "0.6.0 custom route".into();
        other_patch.on_zone(Some("G1_15".into()));
        assert!(other_patch.boss_prep().is_none());

        for (pointer, value) in [
            ("/boss_prep/patch", json!("0..5")),
            ("/boss_prep/retry", json!("")),
            ("/boss_prep/source/url", json!("file:///example")),
        ] {
            let mut route: Value = serde_json::from_str(DEFAULT_ROUTE).unwrap();
            let manor = route["pages"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|page| page["id"] == "ogham-manor")
                .unwrap();
            *manor["steps"][0].pointer_mut(pointer).unwrap() = value;
            assert!(Guide::parse(&route.to_string()).is_err());
        }
        let mut route: Value = serde_json::from_str(DEFAULT_ROUTE).unwrap();
        let manor = route["pages"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|page| page["id"] == "ogham-manor")
            .unwrap();
        manor["steps"][0]["enter"] = json!("clearfell-encampment");
        assert!(Guide::parse(&route.to_string()).is_err());
    }

    #[test]
    fn landmark_pilot_follows_the_current_objective_and_recovers_from_wrong_exits() {
        let mut tracker = Tracker::new(Guide::bundled(Edition::EarlyAccess).unwrap(), None);
        tracker.select_profile(Some("Fixture_Ranger".into()));
        tracker.on_zone(Some("G1_4".into()));
        let hint = tracker.landmark().unwrap();
        assert_eq!(hint.id, "follow-roots-to-red-vale");
        let clue = hint.detail(false);
        assert_eq!(clue.destination, Some("The Red Vale"));
        assert!(clue.direction.contains("river upstream"));
        assert!(clue.scope.contains("Layouts vary"));
        // A layout that doesn't match the clue still has a waypoint-based recovery.
        let fallback = hint.detail(true);
        assert!(fallback.direction.contains("waypoint"));
        assert!(!fallback.direction.contains("upstream"));

        tracker.on_zone(Some("G1_6".into()));
        assert_eq!(tracker.route_return().unwrap().0, "The Grelwood");
        let hint = tracker.landmark().unwrap();
        assert!(hint.returning);
        assert!(
            hint.detail(false)
                .direction
                .contains("go back to the Grelwood")
        );
        assert!(!tracker.completed_key("follow-roots-to-red-vale"));

        tracker.on_zone(Some("G1_4".into()));
        assert!(tracker.route_return().is_none());
        assert!(!tracker.landmark().unwrap().returning);
        tracker.on_zone(Some("G1_5".into()));
        assert!(tracker.route_return().is_none());
        assert!(tracker.completed_key("follow-roots-to-red-vale"));
        let hint = tracker.landmark().unwrap();
        assert_eq!(hint.id, "red-vale-runes");
        assert!(hint.detail(false).direction.contains("Obelisks of Rust"));
        tracker.on_zone(Some("G1_4".into()));
        assert_eq!(tracker.route_return().unwrap().0, "The Red Vale");
        assert!(
            tracker
                .landmark()
                .unwrap()
                .detail(false)
                .direction
                .contains("Red Vale waypoint")
        );
        assert!(tracker.follow_current_zone());
        assert!(tracker.route_return().is_none());
        assert!(!tracker.completed_key("red-vale-runes"));

        tracker.on_zone(Some("G2_6".into()));
        let hint = tracker.landmark().unwrap();
        assert_eq!(hint.id, "enter-titan-grotto");
        assert_eq!(hint.detail(false).destination, Some("The Titan Grotto"));
        assert!(hint.detail(true).direction.contains("interior canyon"));

        tracker.on_zone(Some("G3_6_1".into()));
        let hint = tracker.landmark().unwrap();
        assert_eq!(hint.id, "open-machinarium-doors");
        assert_eq!(hint.detail(false).destination, Some("Jiquani's Sanctum"));
        assert!(hint.detail(false).direction.contains("Small Soul Core"));
        tracker.on_zone(Some("G3_5".into()));
        assert_eq!(tracker.route_return().unwrap().0, "Jiquani's Machinarium");
    }

    #[test]
    fn landmark_metadata_validates_links_and_falls_back_outside_the_reviewed_patch() {
        let mut tracker = Tracker::new(Guide::bundled(Edition::FullRelease).unwrap(), None);
        tracker.on_zone(Some("G1_4".into()));
        let hint = tracker.landmark().unwrap();
        assert!(!hint.patch_matches);
        let detail = hint.detail(false);
        assert!(detail.direction.contains("last waypoint or checkpoint"));
        assert!(!detail.direction.contains("river"));
        assert_eq!(detail.destination, None);
        assert!(detail.scope.contains("0.5.5 only"));
        tracker.on_zone(Some("G1_6".into()));
        assert!(tracker.route_return().is_none());

        for (field, value) in [
            ("destination", json!("missing")),
            ("destination", json!("clearfell")),
            ("wrong_exits", json!(["grim-tangle", "grim-tangle"])),
        ] {
            let mut route: Value = serde_json::from_str(DEFAULT_ROUTE).unwrap();
            let pages = route["pages"].as_array_mut().unwrap();
            let grelwood = pages
                .iter_mut()
                .find(|page| page["id"] == "grelwood")
                .unwrap();
            grelwood["steps"][0]["landmark"][field] = value;
            assert!(Guide::parse(&route.to_string()).is_err());
        }
    }

    #[test]
    fn bundled_story_route_skips_detours_and_keeps_the_jungle_exit_visible() {
        let mut tracker = Tracker::new(Guide::load(None).unwrap(), None);
        tracker
            .sync_route_profiles(serde_json::from_value(json!({"":{"preset":"story"}})).unwrap());
        tracker.on_zone(Some("G1_2".into()));
        assert_eq!(tracker.objectives().count(), 1);
        tracker.manual(1);
        assert_eq!(tracker.guide.pages[tracker.page].id(), "grelwood");
        tracker.toggle_follow();
        tracker.on_zone(Some("G3_3".into()));
        assert_eq!(tracker.objectives().count(), 1);
        assert!(
            tracker
                .next_objective()
                .unwrap()
                .text
                .contains("Infested Barrens")
        );
    }

    fn active_objective(tracker: &Tracker, id: &str) -> Option<(String, bool)> {
        tracker.objectives().find_map(|objective| {
            let page = &tracker.guide.pages[tracker.page];
            (page.objective(objective.index)?.id() == id)
                .then(|| (objective.text.to_owned(), objective.checked))
        })
    }

    #[test]
    fn replays_act_entrances_town_returns_and_boss_exits_through_client_log() -> io::Result<()> {
        use std::{
            io::Write,
            time::{SystemTime, UNIX_EPOCH},
        };

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let path = std::env::temp_dir().join(format!("campaign-route-replay-{stamp}.txt"));
        let mut log_file = fs::File::options()
            .create_new(true)
            .append(true)
            .open(&path)?;
        let mut log = crate::client_log::ClientLog::new(path.clone());
        let mut tracker = Tracker::new(Guide::load(None).unwrap(), None);
        tracker.select_profile(Some("Test_Wayfarer".into()));
        let mut visited = BTreeSet::new();
        let mut enter = |area: &str, page: &str, review: Option<u8>| -> io::Result<()> {
            writeln!(
                log_file,
                "2026/12/05 19:31:05 123 567 [DEBUG Client 42] Generating level 5 area \"{area}\""
            )?;
            tracker.apply_log(log.poll()?);
            assert_eq!(tracker.zone.as_deref(), Some(area));
            assert_eq!(tracker.guide.pages[tracker.page].id, page, "{area}");
            assert_eq!(tracker.review_act, review, "{area}");
            visited.insert(page.to_owned());
            Ok(())
        };

        // Town waypoints and optional detours are explicit so this exercises the
        // route's log inputs without assuming that every transition proves a quest.
        for (area, page) in [
            ("G1_1", "riverbank"),
            ("G1_town", "clearfell-encampment"),
            ("G1_2", "clearfell"),
            ("G1_3", "mud-burrow"),
            ("G1_2", "clearfell"),
            ("G1_town", "clearfell-encampment"),
            ("G1_4", "grelwood"),
            ("G1_5", "red-vale"),
            ("G1_town", "clearfell-encampment"),
            ("G1_4", "grelwood"),
            ("G1_6", "grim-tangle"),
            ("G1_7", "cemetery-of-the-eternals"),
            ("G1_8", "mausoleum-of-the-praetor"),
            ("G1_7", "cemetery-of-the-eternals"),
            ("G1_9", "tomb-of-the-consort"),
            ("G1_7", "cemetery-of-the-eternals"),
            ("G1_town", "clearfell-encampment"),
            ("G1_11", "hunting-grounds"),
            ("G1_12", "freythorn"),
            ("G1_11", "hunting-grounds"),
            ("G1_13_1", "ogham-farmlands"),
            ("G1_town", "clearfell-encampment"),
            ("G1_13_2", "ogham-village"),
            ("G1_14", "manor-ramparts"),
        ] {
            enter(area, page, None)?;
        }
        enter("G1_15", "ogham-manor", Some(1))?;
        enter("G1_town", "clearfell-encampment", Some(1))?;
        enter("G2_1", "vastiri-outskirts", Some(1))?;
        for (area, page) in [
            ("G2_town", "ardura-caravan"),
            ("G2_10_1", "mawdun-quarry"),
            ("G2_10_2", "mawdun-mine"),
            ("G2_town", "ardura-caravan"),
            ("G2_2", "traitors-passage"),
            ("G2_3", "halani-gates"),
            ("G2_town", "ardura-caravan"),
            ("G2_5_1", "mastodon-badlands"),
            ("G2_5_2", "bone-pits"),
            ("G2_town", "ardura-caravan"),
            ("G2_4_1", "keth"),
            ("G2_4_2", "lost-city"),
            ("G2_4_3", "buried-shrines"),
            ("G2_town", "ardura-caravan"),
            ("G2_6", "valley-of-the-titans"),
            ("G2_7", "titan-grotto"),
            ("G2_town", "ardura-caravan"),
            ("G2_3a", "halani-gates"),
            ("G2_town", "ardura-caravan"),
            ("G2_8", "deshar"),
            ("G2_9_1", "path-of-mourning"),
            ("G2_9_2", "spires-of-deshar"),
            ("G2_town", "ardura-caravan"),
            ("G2_13", "trial-of-the-sekhemas"),
            ("G2_town", "ardura-caravan"),
        ] {
            enter(area, page, None)?;
        }
        for alias in ["G2_12", "G2_12_1", "G2_12_2"] {
            enter(alias, "dreadnought", Some(2))?;
        }
        enter("G2_town", "ardura-caravan", Some(2))?;
        enter("G3_1", "sandswept-marsh", Some(2))?;
        for (area, page) in [
            ("G3_town", "ziggurat-encampment"),
            ("G3_3", "jungle-ruins"),
            ("G3_4", "venom-crypts"),
            ("G3_town", "ziggurat-encampment"),
            ("G3_3", "jungle-ruins"),
            ("G3_2_1", "infested-barrens"),
            ("G3_5", "chimeral-wetlands"),
            ("G3_10_airlock", "temple-of-chaos"),
            ("G3_5", "chimeral-wetlands"),
            ("G3_6_1", "jiquanis-machinarium"),
            ("G3_6_2", "jiquanis-sanctum"),
            ("G3_3", "jungle-ruins"),
            ("G3_2_2", "matlan-waterways"),
            ("G3_7", "azak-bog"),
            ("G3_town", "ziggurat-encampment"),
            ("G3_8", "drowned-city"),
            ("G3_9", "molten-vault"),
            ("G3_town", "ziggurat-encampment"),
            ("G3_8", "drowned-city"),
            ("G3_11", "apex-of-filth"),
            ("G3_town", "ziggurat-encampment"),
            ("G3_12", "temple-of-kopec"),
            ("G3_14", "utzaal"),
            ("G3_16", "aggorat"),
        ] {
            enter(area, page, None)?;
        }
        enter("G3_17", "black-chambers", Some(3))?;
        enter("G3_town", "ziggurat-encampment", Some(3))?;
        enter("G4_town", "kingsmarch", Some(3))?;
        for (area, page) in [
            ("G4_1_1", "isle-of-kin"),
            ("G4_1_2", "volcanic-warrens"),
            ("G4_town", "kingsmarch"),
            ("G4_2_1", "kedge-bay"),
            ("G4_2_2", "journeys-end"),
            ("G4_town", "kingsmarch"),
            ("G4_2_2", "journeys-end"),
            ("G4_town", "kingsmarch"),
            ("G4_3_1", "whakapanu-island"),
            ("G4_3_2", "singing-caverns"),
            ("G4_town", "kingsmarch"),
            ("G4_4_1", "eye-of-hinekora"),
            ("G4_4_2", "halls-of-the-dead"),
            ("G4_4_3", "trial-of-the-ancestors"),
            ("G4_town", "kingsmarch"),
            ("G4_5_1", "abandoned-prison"),
            ("G4_5_2", "solitary-confinement"),
            ("G4_town", "kingsmarch"),
            ("G4_7", "shrike-island"),
            ("G4_town", "kingsmarch"),
            ("G4_13", "plunders-point"),
            ("G4_town", "kingsmarch"),
            ("G4_8A", "arastas"),
            ("G4_8B", "arastas"),
            ("G4_10", "excavation"),
            ("G4_town", "kingsmarch"),
            ("G4_11_1A", "ngakanu"),
            ("G4_11_1B", "ngakanu"),
        ] {
            enter(area, page, None)?;
        }
        enter("G4_11_2", "heart-of-the-tribe", Some(4))?;
        enter("G4_town", "kingsmarch", Some(4))?;
        enter("P1_Town", "kingsmarch", Some(4))?;
        assert_eq!(visited.len(), tracker.guide.pages.len());
        assert!(!tracker.completed_key("cross-dreadnought"));
        assert!(!tracker.completed_key("queen-of-filth-idol"));
        assert!(!tracker.completed_key("defeat-doryani"));
        drop(log_file);
        fs::remove_file(path)
    }

    #[test]
    fn jungle_altar_steps_follow_core_collection_and_preserve_migrated_checkmarks() {
        let old = json!({
            "area": "g2_12_2",
            "follow": true,
            "completed": {"": [
                "g2_12:Cross the Dreadnought toward the Vanguard and defeat Jamanra.",
                "g3_2_1:Power the altar and enter the Matlan Waterways."
            ]}
        });
        let mut tracker = Tracker::new(
            Guide::load(None).unwrap(),
            serde_json::from_value(old).unwrap(),
        );
        let (hint, checked) = active_objective(&tracker, "cross-dreadnought").unwrap();
        assert!(hint.contains("Jamanra's throne") && checked);
        assert!(!hint.contains("Vanguard"));
        tracker.on_zone(Some("G3_3".into()));
        assert!(active_objective(&tracker, "enter-matlan-waterways").is_none());

        tracker.select_profile(Some("Test_Ranger".into()));
        tracker.on_zone(Some("G3_6_2".into()));
        assert!(
            tracker.toggle_objective(1),
            "manually confirm the Large Soul Core"
        );
        assert!(tracker.on_zone(Some("G3_3".into())));
        assert!(active_objective(&tracker, "enter-venom-crypts").is_none());
        assert!(!active_objective(&tracker, "find-stone-altar").unwrap().1);
        assert!(
            !active_objective(&tracker, "enter-matlan-waterways")
                .unwrap()
                .1
        );
        assert!(tracker.on_zone(Some("G3_2_2".into())));
        assert!(tracker.completed_key("enter-matlan-waterways"));
        assert!(!tracker.completed_key("find-stone-altar"));
        assert!(
            active_objective(&tracker, "drain-city")
                .unwrap()
                .0
                .contains("pressure pads")
        );

        tracker.select_profile(None);
        assert!(tracker.completed_key("enter-matlan-waterways"));
        assert!(!tracker.progress_review().contains("Power the altar"));
    }

    #[test]
    fn legacy_progress_survives_translated_copy_reordered_pages_and_replaced_aliases() {
        let mut route: Value = serde_json::from_str(DEFAULT_ROUTE).unwrap();
        let pages = route["pages"].as_array_mut().unwrap();
        pages.swap(0, 1);
        pages[0]["title"] = json!("Campement de Clairière");
        pages[0]["areas"] = json!(["town_new"]);
        pages[0]["steps"].as_array_mut().unwrap().swap(0, 1);
        pages[0]["steps"][0]["text"] = json!("Rapporter les runes à Renly.");
        pages[2]["title"] = json!("Clairière");
        pages[2]["areas"] = json!(["clearfell_new"]);
        pages[2]["steps"][0]["text"] = json!("Trouver la sortie vers les bois.");
        pages[5]["areas"] = json!(["red_vale_new"]);
        pages[5]["steps"][0]["text"] = json!("Ramasser les runes des trois obélisques.");
        pages[5]["steps"].as_array_mut().unwrap().swap(0, 1);
        pages[10]["reward"]["text"] = json!("Vaincre Clochecorbeau et lire son livre.");
        let updated = || Guide::parse(&route.to_string()).unwrap();

        let mut tracker = Tracker::new(updated(), serde_json::from_str(V010_SAVE).unwrap());
        assert!(tracker.upgraded);
        assert!(tracker.tasks_locked);
        assert!(!tracker.follow);
        assert_eq!(tracker.guide.pages[tracker.page].id, "clearfell-encampment");
        assert!(active_objective(&tracker, "hand-in-red-vale-runes").is_none());
        tracker.select_profile(Some("Test_Ranger".into()));
        assert_eq!(
            active_objective(&tracker, "hand-in-red-vale-runes"),
            Some(("Rapporter les runes à Renly.".into(), false))
        );
        assert!(
            tracker
                .objective_explanation(0)
                .unwrap()
                .contains("Ramasser les runes"),
            "prerequisites should resolve to the current translation"
        );
        let resume = tracker.take_resume().unwrap();
        assert_eq!(
            resume.last.as_deref(),
            Some("Ramasser les runes des trois obélisques.")
        );
        assert_eq!(resume.next.as_deref(), Some("Campement de Clairière"));
        assert_eq!(
            resume.errand.as_deref(),
            Some("Rapporter les runes à Renly.")
        );
        tracker.page = tracker.guide.find("red_vale_new").unwrap();
        assert_eq!(
            active_objective(&tracker, "red-vale-runes"),
            Some(("Ramasser les runes des trois obélisques.".into(), true))
        );
        tracker.select_profile(Some("Test_Monk".into()));
        assert_eq!(
            tracker.take_resume().unwrap().last.as_deref(),
            Some("Trouver la sortie vers les bois.")
        );
        assert!(!active_objective(&tracker, "red-vale-runes").unwrap().1);
        tracker.toggle_follow();
        tracker.on_zone(Some("clearfell_new".into()));
        assert!(active_objective(&tracker, "find-grelwood-exit").unwrap().1);
        assert!(
            !active_objective(&tracker, "beira-cold-resistance")
                .unwrap()
                .1
        );
        tracker.on_zone(Some("g1_11".into()));
        assert!(
            !active_objective(&tracker, "hunting-grounds-optional-reward")
                .unwrap()
                .1
        );
        tracker.select_profile(None);
        assert_eq!(
            active_objective(&tracker, "hunting-grounds-optional-reward"),
            Some(("Vaincre Clochecorbeau et lire son livre.".into(), true))
        );
        assert!(
            tracker
                .progress_review()
                .contains("Unmatched recent objective.")
        );

        let upgraded = serde_json::to_vec(&tracker.progress()).unwrap();
        let restored = Tracker::new(updated(), serde_json::from_slice(&upgraded).unwrap());
        assert!(!restored.upgraded);
        assert_eq!(serde_json::to_vec(&restored.progress()).unwrap(), upgraded);
        assert_eq!(restored.progress_review(), tracker.progress_review());
    }

    #[test]
    fn editions_and_custom_routes_keep_separate_saves_and_restore_retired_ids() {
        let bundled = || Guide::load(None).unwrap();
        let mut route: Value = serde_json::from_str(DEFAULT_ROUTE).unwrap();
        route["edition"] = json!("alternate");
        let mut alternate = Tracker::new(
            Guide::parse(&route.to_string()).unwrap(),
            serde_json::from_str(V010_SAVE).unwrap(),
        );
        assert_eq!(alternate.guide.pages[alternate.page].id, "riverbank");
        assert!(!alternate.checked(0));
        assert!(alternate.toggle_objective(0));
        let legacy = r#"{"version":"custom","pages":[{"act":1,"areas":["G1_1"],"title":"Test","steps":["Pick up a weapon."]}]}"#;
        let mut custom = Tracker::new(Guide::parse(legacy).unwrap(), Some(alternate.progress()));
        assert!(!custom.checked(0));
        assert!(custom.toggle_objective(0));
        let custom_edit = legacy.replace("a weapon", "the weapon");
        let edited = Tracker::new(Guide::parse(&custom_edit).unwrap(), Some(custom.progress()));
        assert!(!edited.checked(0));
        let custom = Tracker::new(Guide::parse(legacy).unwrap(), Some(edited.progress()));
        assert!(custom.checked(0));
        let alternate = Tracker::new(
            Guide::parse(&route.to_string()).unwrap(),
            Some(custom.progress()),
        );
        assert!(alternate.checked(0));

        let mut original = Tracker::new(bundled(), Some(alternate.progress()));
        assert_eq!(
            original.guide.pages[original.page].id,
            "clearfell-encampment"
        );
        original.page = original.guide.find("g1_11").unwrap();
        assert!(
            active_objective(&original, "hunting-grounds-optional-reward")
                .unwrap()
                .1
        );
        route["edition"] = json!("early-access");
        route["pages"][10].as_object_mut().unwrap().remove("reward");
        let removed = Tracker::new(
            Guide::parse(&route.to_string()).unwrap(),
            Some(original.progress()),
        );
        assert!(
            removed
                .progress_review()
                .contains("Shared progress • Checked objective")
        );
        assert!(
            removed
                .progress_review()
                .contains("hunting-grounds-optional-reward")
        );
        let restored = Tracker::new(bundled(), Some(removed.progress()));
        assert!(
            active_objective(&restored, "hunting-grounds-optional-reward")
                .unwrap()
                .1
        );
        assert!(
            !restored
                .progress_review()
                .contains("hunting-grounds-optional-reward")
        );
    }

    fn revision_with_retired_page(include_clearfell: bool) -> Guide {
        let mut route = json!({
            "family": "poe2",
            "edition": "early-access",
            "version": "Fixture revision",
            "pages": [{
                "act": 1,
                "id": "riverbank",
                "title": "Riverbank",
                "areas": ["fixture_riverbank"],
                "steps": [{"id": "pick-up-weapon", "text": "Pick up the weapon."}]
            }, {
                "act": 1,
                "id": "clearfell-encampment",
                "title": "Clearfell Encampment",
                "areas": ["fixture_encampment"],
                "steps": [{"id": "claim-renlys-gem", "text": "Claim Renly's gem."}]
            }]
        });
        if include_clearfell {
            route["pages"].as_array_mut().unwrap().push(json!({
                "act": 1,
                "id": "clearfell",
                "title": "Clairière",
                "areas": ["fixture_clairiere"],
                "steps": [{"id": "find-grelwood-exit", "text": "Trouver la sortie."}]
            }));
        } else {
            // A new area alias cannot take ownership of a retired stable page ID.
            route["pages"][0]["areas"] = json!(["fixture_riverbank", "clearfell"]);
        }
        Guide::parse(&route.to_string()).unwrap()
    }

    #[test]
    fn restores_a_retired_page_and_pin_after_an_intervening_save() {
        let mut original = Tracker::new(revision_with_retired_page(true), None);
        original.manual(2);
        original.pin_step();
        original.select_profile(Some("Fixture_Ranger".into()));
        assert!(original.toggle_objective(0));
        let mut retired =
            Tracker::new(revision_with_retired_page(false), Some(original.progress()));
        assert_eq!(retired.guide.pages[retired.page].id(), "riverbank");
        assert_eq!(retired.detour_status(), None);
        assert!(!retired.resume_route());
        assert!(
            retired
                .progress_review()
                .contains("Saved guide page\r\nclearfell")
        );
        assert!(
            retired
                .progress_review()
                .contains("Pinned detour\r\nclearfell")
        );
        let saved = serde_json::to_vec(&retired.progress()).unwrap();
        let mut restored = Tracker::new(
            revision_with_retired_page(true),
            serde_json::from_slice(&saved).unwrap(),
        );
        assert_eq!(restored.guide.pages[restored.page].id(), "clearfell");
        assert_eq!(restored.detour_status(), Some(("Clairière", false)));
        assert!(restored.resume_route());
        restored.select_profile(Some("Fixture_Ranger".into()));
        assert!(restored.checked(0));
        assert!(
            restored
                .progress_review()
                .contains("No unmatched campaign entries")
        );
    }

    #[test]
    fn an_unavailable_returning_pin_allows_manual_navigation_and_live_zone_tracking() {
        let saved = serde_json::from_value(json!({
            "schema": 2,
            "routes": [{
                "route": {"family": "poe2", "edition": "early-access"},
                "area": "clearfell",
                "follow": false,
                "detour": {"state": "returning", "area": "clearfell"}
            }]
        }))
        .unwrap();
        let mut retired = Tracker::new(revision_with_retired_page(false), Some(saved));
        retired.select_profile(Some("Fixture_Monk".into()));
        retired.toggle_follow();
        retired.on_zone(Some("fixture_encampment".into()));
        assert_eq!(
            retired.guide.pages[retired.page].id(),
            "clearfell-encampment"
        );
        assert_eq!(
            retired.sessions["fixture_monk"].area,
            "clearfell-encampment"
        );
        retired.manual(-1);
        let restored = Tracker::new(revision_with_retired_page(true), Some(retired.progress()));
        assert_eq!(restored.guide.pages[restored.page].id(), "riverbank");
        assert_eq!(restored.detour_status(), Some(("Clairière", true)));
    }

    #[test]
    fn maps_an_old_detour_alias_before_loading_a_revised_guide() {
        let saved = serde_json::from_value(json!({
            "area": "G1_2",
            "detour": {"state": "pinned", "area": "G1_2", "follow": true}
        }))
        .unwrap();
        let mut tracker = Tracker::new(revision_with_retired_page(true), Some(saved));
        assert_eq!(tracker.guide.pages[tracker.page].id(), "clearfell");
        assert_eq!(tracker.detour_status(), Some(("Clairière", false)));
        assert!(tracker.resume_route());
        assert_eq!(tracker.detour_status(), Some(("Clairière", true)));
    }
    #[test]
    fn route_validation_rejects_missing_ids_and_broken_references() {
        let route = json!({
            "family": "test-campaign",
            "edition": "test-edition",
            "version": "1",
            "pages": [{
                "act": 1, "id": "test-page", "areas": ["TEST_AREA"], "title": "Test",
                "steps": [{"id": "a", "text": "First"}, {"id": "b", "text": "Second", "after": "a"}],
                "reward": {"id": "c", "text": "Optional"}
            }]
        });
        assert!(Guide::parse(&route.to_string()).is_ok());
        for (field, invalid) in [
            ("/pages/0/id", json!("")),
            ("/pages/0/steps/0", json!("missing ID")),
            (
                "/pages/0/steps/0",
                json!({"id":"a","text":"First","after":"b"}),
            ),
            ("/pages/0/steps/1/after", json!("missing")),
            ("/pages/0/steps/1/after", json!(["a", "missing"])),
            ("/pages/0/steps/1/after", json!(["a", "b"])),
            ("/pages/0/steps/1/id", json!("a")),
            ("/pages/0/reward/id", json!("b")),
            (
                "/pages/0/reward",
                json!({"id":"c","text":"Optional","hide_after":"missing"}),
            ),
            (
                "/pages/0/reward",
                json!({"id":"c","text":"Optional","enter":"missing"}),
            ),
        ] {
            let mut broken = route.clone();
            *broken.pointer_mut(field).unwrap() = invalid;
            assert!(
                Guide::parse(&broken.to_string()).is_err(),
                "accepted {broken}"
            );
        }
        let mut duplicate = route.clone();
        let mut page = route["pages"][0].clone();
        page["areas"] = json!(["OTHER_AREA"]);
        duplicate["pages"].as_array_mut().unwrap().push(page);
        assert!(Guide::parse(&duplicate.to_string()).is_err());
    }

    #[test]
    fn pinned_detour_restores_the_exact_step_and_waits_for_the_saved_zone() {
        let guide = Guide::load(None).unwrap();
        let mut tracker = Tracker::new(guide, None);
        tracker.select_profile(Some("Fixture_Ranger".into()));
        tracker.on_zone(Some("G1_2".into()));
        let pinned = tracker.page;
        tracker.pin_step();
        tracker.on_zone(Some("G1_4".into()));
        tracker.on_zone(Some("G1_15".into()));
        assert_ne!(tracker.page, pinned);
        assert_eq!(tracker.review_act(), None);
        assert_eq!(tracker.detour_status(), Some(("Clearfell", false)));

        let stored = serde_json::to_vec(&tracker.progress()).unwrap();
        let mut tracker = Tracker::new(
            Guide::load(None).unwrap(),
            serde_json::from_slice(&stored).unwrap(),
        );
        tracker.select_profile(Some("Fixture_Ranger".into()));
        tracker.on_zone(Some("G2_town".into()));
        assert!(tracker.resume_route());
        assert_eq!(tracker.page, pinned);
        assert_eq!(tracker.detour_status(), Some(("Clearfell", true)));
        assert!(
            !tracker.checked(0),
            "detour travel must not complete the campaign objective"
        );
        tracker.on_zone(Some("G1_town".into()));
        assert_eq!(tracker.page, pinned);
        tracker.on_zone(Some("G1_2".into()));
        assert!(tracker.follow);
        assert!(tracker.detour_status().is_none());
        tracker.on_zone(Some("G1_4".into()));
        assert_eq!(tracker.guide.find("g1_4"), Some(tracker.page));
    }

    #[test]
    fn cleanup_trip_waits_for_the_right_receipts_and_restores_story_or_atlas() {
        use crate::{
            client_log::Area,
            reward_cleanup::{Trip, candidates},
        };

        let mut tracker = Tracker::new(Guide::load(None).unwrap(), None);
        tracker.select_profile(Some("Fixture_Ranger".into()));
        tracker.on_zone(Some("G1_4".into()));
        let story = tracker.page;
        let goal = tracker.next_objective().unwrap().text.to_owned();
        let close_stops = candidates(reward_catalog::GROUPS, Some(0), 0, |_| false)
            .into_iter()
            .find(|trip| trip.stops == ["crowbell", "gembloom"])
            .unwrap();
        let trip = Trip::from_candidate(&close_stops, true);
        let mut plans = CleanupPlans::default();
        plans.set("Fixture_Ranger", Some(trip.clone()));
        tracker.sync_cleanup(plans.clone());
        assert_eq!(tracker.cleanup_stop().unwrap().2.id, "crowbell");
        let zone = |id: &str| {
            Event::Area(Area {
                id: id.into(),
                level: 12,
            })
        };
        let grant = |name: &str, effect| Event::Reward {
            character: Some(name.into()),
            effect,
        };
        tracker.apply_log(Update {
            replay: false,
            events: vec![
                zone("G1_11"),
                grant("Fixture_Monk", "2 Weapon Set Passive Skill Points."),
            ],
        });
        assert_eq!(tracker.cleanup_stop().unwrap().2.id, "crowbell");
        assert_eq!(tracker.page, story);
        tracker.manual(1);
        assert_eq!(tracker.page, story);

        tracker.apply_log(Update {
            replay: false,
            events: vec![
                grant("Fixture_Ranger", "2 Weapon Set Passive Skill Points."),
                zone("G1_12"),
            ],
        });
        assert_eq!(tracker.cleanup_stop().unwrap().2.id, "gembloom");
        assert_eq!(tracker.page, story);

        tracker.select_profile(Some("Fixture_Monk".into()));
        tracker.refresh_cleanup();
        tracker.on_zone(Some("G2_town".into()));
        assert_ne!(tracker.page, story);
        assert!(tracker.cleanup_stop().is_none());
        let progress = serde_json::to_string(&tracker.progress()).unwrap();
        let mut tracker = Tracker::new(
            Guide::load(None).unwrap(),
            serde_json::from_str(&progress).unwrap(),
        );
        tracker.select_profile(Some("Fixture_Ranger".into()));
        tracker.sync_cleanup(plans.clone());
        tracker.apply_log(Update {
            replay: false,
            events: vec![zone("G1_12")],
        });
        assert_eq!(tracker.cleanup_stop().unwrap().2.id, "gembloom");
        assert_eq!(tracker.page, story);

        let mut deferred = trip.clone();
        deferred.deferred = true;
        plans.set("Fixture_Ranger", Some(deferred));
        tracker.sync_cleanup(plans.clone());
        assert!(tracker.cleanup_stop().is_none());
        assert_eq!(tracker.page, story);
        assert_eq!(tracker.next_objective().unwrap().text, goal);
        assert!(tracker.detour_status().unwrap().1);

        plans.set("Fixture_Ranger", Some(trip));
        tracker.sync_cleanup(plans.clone());
        tracker.apply_log(Update {
            replay: false,
            events: vec![grant("Fixture_Ranger", "+30 to [Spirit|Spirit].")],
        });
        tracker.refresh_cleanup();
        assert!(tracker.cleanup_stop().is_none());
        assert_eq!(tracker.page, story);
        assert!(
            tracker
                .detected_rewards()
                .get("fixture_ranger")
                .unwrap()
                .claimed
                .contains("gembloom")
        );
        tracker.on_zone(Some("G1_4".into()));
        assert!(tracker.follow && tracker.detour_status().is_none());

        tracker.select_profile(Some("Fixture_Atlas".into()));
        tracker.starts.insert("fixture_atlas".into(), Start::Atlas);
        let spirit = candidates(reward_catalog::GROUPS, Some(0), 1, |_| false)
            .pop()
            .unwrap();
        plans.set("Fixture_Atlas", Some(Trip::from_candidate(&spirit, false)));
        tracker.sync_cleanup(plans.clone());
        assert_eq!(tracker.cleanup_stop().unwrap().2.id, "gembloom");
        tracker.apply_log(Update {
            replay: false,
            events: vec![
                zone("G1_12"),
                grant("Fixture_Atlas", "+30 to [Spirit|Spirit]."),
            ],
        });
        tracker.refresh_cleanup();
        assert!(tracker.atlas() && tracker.cleanup_stop().is_none());
    }

    #[test]
    fn returning_to_a_manually_pinned_step_preserves_manual_browsing() {
        let mut tracker = Tracker::new(Guide::load(None).unwrap(), None);
        tracker.on_zone(Some("G1_2".into()));
        tracker.manual(2);
        let pinned = tracker.page;
        tracker.pin_step();
        tracker.manual(3);
        tracker.on_zone(Some("G4_town".into()));
        assert!(tracker.resume_route());
        assert_eq!(tracker.page, pinned);
        assert!(!tracker.follow);
        assert!(tracker.detour_status().is_none());
    }

    #[cfg(windows)]
    #[test]
    fn xp_model_is_scoped_to_reviewed_campaign_combat_areas() {
        let mut tracker = Tracker::new(Guide::bundled(Edition::EarlyAccess).unwrap(), None);
        assert!(tracker.reviewed_xp_area("G3_6_2"));
        assert!(!tracker.reviewed_xp_area("G2_town"));
        assert!(!tracker.reviewed_xp_area("G2_13"));
        assert!(!tracker.reviewed_xp_area("G3_10_airlock"));
        assert!(!tracker.reviewed_xp_area("Fixture_Unknown_Zone"));
        tracker.guide.version = "0.6.0 fixture".into();
        assert!(!tracker.reviewed_xp_area("G3_6_2"));

        let tracker = Tracker::new(Guide::bundled(Edition::FullRelease).unwrap(), None);
        assert!(!tracker.reviewed_xp_area("G3_6_2"));
    }

    #[test]
    fn campaign_search_preserves_the_live_route_and_reopens_session_summary() {
        let mut tracker = Tracker::new(Guide::load(None).unwrap(), None);
        tracker.apply_log(Update {
            replay: false,
            events: vec![
                Event::Character("Fixture_Ranger".into(), 25),
                Event::Area(crate::client_log::Area {
                    id: "G2_8".into(),
                    level: 26,
                }),
            ],
        });
        assert!(tracker.toggle_objective(0));
        tracker.pin_step();
        tracker.on_zone(Some("G2_town".into()));
        let page = tracker.page;
        let zone = tracker.zone.clone();
        let progress = serde_json::to_vec(&tracker.progress()).unwrap();

        let snapshot = tracker.campaign_snapshot(true);
        assert_eq!(snapshot.character.as_deref(), Some("Fixture_Ranger"));
        assert_eq!(snapshot.current.area, "Deshar");
        assert_eq!(snapshot.current.mode, "Pinned route");
        for query in [
            "Final Letter",
            "Shambr",
            "weapon set passive",
            "2 weapon set passive",
            "tradition’s toll",
        ] {
            let entry = snapshot
                .search(query, Some(2), false)
                .into_iter()
                .map(|index| &snapshot.entries[index])
                .find(|entry| entry.key == "use-shambrins-book")
                .unwrap();
            assert_eq!(entry.title, "Tradition's Toll");
            assert_eq!(entry.area, "Deshar");
            assert!(entry.detail.contains("Shambrin at the Ardura Caravan"));
            assert!(entry.detail.contains("Use the Book of Specialisation"));
        }
        assert!(snapshot.search("Final Letter", Some(1), false).is_empty());
        assert!(
            snapshot
                .search("the_unfindable_fixture_phrase", None, false)
                .is_empty()
        );
        assert!(
            snapshot
                .search("", Some(2), false)
                .iter()
                .all(|&i| snapshot.entries[i].zone)
        );
        assert_eq!(tracker.page, page);
        assert_eq!(tracker.zone, zone);
        assert_eq!(serde_json::to_vec(&tracker.progress()).unwrap(), progress);

        tracker.apply_log(Update {
            replay: false,
            events: vec![
                Event::Login,
                Event::Character("Fixture_Monk".into(), 20),
                Event::Login,
                Event::Character("Fixture_Ranger".into(), 25),
                Event::Area(crate::client_log::Area {
                    id: "G2_8".into(),
                    level: 26,
                }),
            ],
        });
        // The persistent view recomputes the same information after the HUD consumes its notice.
        tracker.take_resume();
        assert!(tracker.take_resume().is_none());
        let resume = tracker.campaign_snapshot(true).resume.unwrap();
        assert!(resume.last.unwrap().contains("collect the Final Letter"));
        assert_eq!(resume.next.as_deref(), Some("Ardura Caravan"));
        assert!(resume.errand.unwrap().contains("Shambrin"));
    }

    #[test]
    fn campaign_search_respects_the_route_preset_and_spoiler_scope() {
        let mut tracker = Tracker::new(Guide::bundled(Edition::FullRelease).unwrap(), None);
        tracker.select_profile(Some("Fixture_Ranger".into()));
        tracker.sync_route_profiles(
            serde_json::from_value(json!({
                "fixture_ranger": {"preset":"story", "spoiler_light":true}
            }))
            .unwrap(),
        );
        let story = tracker.campaign_snapshot(false);
        assert_eq!(story.edition, "full-release");
        assert!(story.search("Tavakai", None, false).is_empty());
        assert!(!story.search("Tavakai", None, true).is_empty());
        assert!(story.search("Final Letter", None, true).is_empty());

        tracker.sync_route_profiles(
            serde_json::from_value(json!({
                "fixture_ranger": {"preset":"power", "deferred":["use-shambrins-book"]}
            }))
            .unwrap(),
        );
        let deferred = tracker.campaign_snapshot(false);
        assert!(
            !deferred
                .entries
                .iter()
                .any(|entry| entry.key == "use-shambrins-book")
        );
    }

    #[test]
    fn resumes_the_returning_characters_checkpoint_and_pending_errand() {
        let mut tracker = Tracker::new(Guide::load(None).unwrap(), None);
        let apply = |tracker: &mut Tracker, events| {
            tracker.apply_log(Update {
                replay: false,
                events,
            })
        };
        apply(
            &mut tracker,
            vec![
                Event::Character("Ranger_One".into(), 24),
                Event::Area(crate::client_log::Area {
                    id: "G1_5".into(),
                    level: 4,
                }),
            ],
        );
        assert!(tracker.take_resume().is_none());
        assert!(tracker.toggle_objective(0));
        tracker.on_zone(Some("G1_town".into()));
        assert!(
            tracker
                .objective_explanation(1)
                .unwrap()
                .contains("collect the runes")
        );
        apply(
            &mut tracker,
            vec![
                Event::Login,
                Event::Area(crate::client_log::Area {
                    id: "G1_2".into(),
                    level: 4,
                }),
                Event::Character("Monk_Two".into(), 24),
            ],
        );
        assert!(tracker.take_resume().is_none());
        assert!(tracker.toggle_objective(0));

        let progress = serde_json::to_vec(&tracker.progress()).unwrap();
        let mut tracker = Tracker::new(
            Guide::load(None).unwrap(),
            serde_json::from_slice(&progress).unwrap(),
        );
        apply(
            &mut tracker,
            vec![
                Event::Login,
                Event::Area(crate::client_log::Area {
                    id: "G1_5".into(),
                    level: 4,
                }),
                Event::Character("Ranger_One".into(), 24),
            ],
        );
        let resume = tracker
            .take_resume()
            .expect("the returning Ranger has a checkpoint");
        assert_eq!(resume.character, "Ranger_One");
        assert!(resume.last.unwrap().contains("Clearfell Encampment"));
        assert_eq!(resume.next.as_deref(), Some("Clearfell Encampment"));
        assert!(resume.errand.unwrap().contains("Runed Spikes"));
        apply(
            &mut tracker,
            vec![Event::Character("Ranger_One".into(), 24)],
        );
        assert!(
            tracker.take_resume().is_none(),
            "level-ups must not repeat a resume"
        );
        apply(
            &mut tracker,
            vec![
                Event::Login,
                Event::Area(crate::client_log::Area {
                    id: "G1_2".into(),
                    level: 4,
                }),
                Event::Character("Monk_Two".into(), 24),
            ],
        );
        let monk = tracker.take_resume().unwrap();
        assert_eq!(monk.character, "Monk_Two");
        assert!(monk.last.unwrap().contains("Grelwood exit"));
        assert!(monk.errand.is_none());
    }

    #[test]
    fn flags_act_exits_and_forward_crossings_without_using_browsed_pages() {
        let mut tracker = Tracker::new(Guide::load(None).unwrap(), None);
        tracker.select_profile(Some("chosen".into()));
        tracker.on_zone(Some("G1_15".into()));
        assert_eq!(tracker.review_act(), Some((1, "chosen")));
        tracker.manual(30);
        tracker.on_zone(Some("G1_town".into()));
        assert_eq!(tracker.review_act(), Some((1, "chosen")));
        tracker.on_zone(Some("G2_1".into()));
        assert_eq!(tracker.review_act(), Some((1, "chosen")));
        tracker.on_zone(Some("G2_town".into()));
        assert_eq!(tracker.review_act(), None);
        tracker.on_zone(Some("G1_town".into()));
        assert_eq!(tracker.review_act(), None);
        tracker.apply_log(Update {
            replay: false,
            events: vec![
                Event::Login,
                Event::Area(crate::client_log::Area {
                    id: "G4_11_2".into(),
                    level: 4,
                }),
            ],
        });
        assert_eq!(
            tracker.review_act(),
            None,
            "after login the old selected identity is unverified"
        );
        assert!(
            tracker.select_profile(Some("chosen".into())),
            "explicit re-selection can identify the session"
        );
        assert_eq!(tracker.review_act(), Some((4, "chosen")));
        tracker.on_zone(Some("P1_Town".into()));
        assert_eq!(tracker.review_act(), Some((4, "chosen")));
    }

    #[test]
    fn follows_known_areas_and_preserves_manual_review() {
        let mut tracker = Tracker::new(Guide::load(None).unwrap(), None);
        tracker.on_zone(Some("G1_4".into()));
        assert_eq!(tracker.guide.pages[tracker.page].title, "The Grelwood");
        tracker.manual(-1);
        let manual_page = tracker.page;
        tracker.on_zone(Some("G1_5".into()));
        assert_eq!(tracker.page, manual_page);
        tracker.toggle_follow();
        assert_eq!(tracker.guide.pages[tracker.page].title, "The Red Vale");
        let known_page = tracker.page;
        tracker.on_zone(Some("G5_unknown".into()));
        assert_eq!(tracker.page, known_page);
    }

    #[test]
    fn resolves_aliases_and_rejects_duplicate_ids() {
        let guide = Guide::load(None).unwrap();
        assert_eq!(guide.find("g4_8a"), guide.find("G4_8b"));
        assert!(guide.find("G4_8b").is_some());
        let duplicate =
            r#"{"version":"x","pages":[{"act":1,"areas":["G1","g1"],"title":"x","steps":["x"]}]}"#;
        assert!(Guide::parse(duplicate).is_err());
    }

    #[test]
    fn only_observed_zone_steps_auto_complete_and_manual_checks_stay_with_the_profile() {
        let prior: Progress = serde_json::from_str(r#"{"area":"g1_1","follow":true}"#).unwrap();
        let mut tracker = Tracker::new(Guide::load(None).unwrap(), Some(prior));
        tracker.select_profile(Some("ranger".into()));
        tracker.on_zone(Some("G1_1".into()));
        assert!(!tracker.checked(0));
        assert!(tracker.toggle_objective(0));
        assert!(tracker.on_zone(Some("G1_town".into())));
        tracker.manual(-1);
        assert!(tracker.checked(0));
        assert!(!tracker.checked(1));
        assert!(tracker.checked(2));
        tracker.select_profile(Some("monk".into()));
        assert!(!tracker.checked(0));
        assert!(!tracker.checked(2));
        assert!(tracker.toggle_objective(1));
        let save = serde_json::to_vec(&tracker.progress()).unwrap();
        let restored = serde_json::from_slice(&save).unwrap();
        let mut tracker = Tracker::new(Guide::load(None).unwrap(), Some(restored));
        tracker.select_profile(Some("ranger".into()));
        assert!(tracker.checked(0) && tracker.checked(2));
        assert!(!tracker.checked(1));
        tracker.select_profile(Some("monk".into()));
        assert!(tracker.checked(1));
        assert!(!tracker.checked(0) && !tracker.checked(2));
    }

    #[test]
    fn beira_receipt_persists_for_the_named_character_only() {
        let mut tracker = Tracker::new(Guide::load(None).unwrap(), None);
        let events = || {
            vec![
                Event::Area(crate::client_log::Area {
                    id: "G1_2".into(),
                    level: 4,
                }),
                Event::Reward {
                    character: None,
                    effect: crate::reward_log::BEIRA_EFFECT,
                },
                Event::Reward {
                    character: Some("Ranger_One".into()),
                    effect: crate::reward_log::BEIRA_EFFECT,
                },
                Event::Login,
                Event::Area(crate::client_log::Area {
                    id: "G1_2".into(),
                    level: 4,
                }),
            ]
        };
        assert!(tracker.apply_log(Update {
            replay: true,
            events: events()
        }));
        assert!(!tracker.checked(1));
        tracker.select_profile(Some("party_member".into()));
        assert!(!tracker.checked(1));
        tracker.select_profile(Some("ranger_one".into()));
        assert!(tracker.checked(1));
        assert!(!tracker.apply_log(Update {
            replay: true,
            events: events()
        }));

        let progress = serde_json::to_vec(&tracker.progress()).unwrap();
        let mut resumed = Tracker::new(
            Guide::load(None).unwrap(),
            serde_json::from_slice(&progress).unwrap(),
        );
        resumed.select_profile(Some("ranger_one".into()));
        assert!(resumed.checked(1));
        resumed.select_profile(Some("party_member".into()));
        assert!(!resumed.checked(1));
    }

    #[test]
    fn linked_character_shows_a_previously_saved_receipt_with_shared_campaign_progress() {
        let mut tracker = Tracker::new(Guide::load(None).unwrap(), None);
        tracker.on_zone(Some("G1_2".into()));
        assert!(tracker.toggle_objective(0));
        assert!(tracker.apply_log(Update {
            replay: false,
            events: vec![
                Event::Area(crate::client_log::Area {
                    id: "G1_2".into(),
                    level: 4
                }),
                Event::Reward {
                    character: Some("Linked_Ranger".into()),
                    effect: BEIRA_EFFECT,
                },
            ],
        }));
        assert!(!tracker.checked(1));

        let saved = tracker.progress();
        let mut tracker = Tracker::new(Guide::load(None).unwrap(), Some(saved));
        assert!(tracker.set_linked_character("Linked_Ranger"));
        assert!(!tracker.set_linked_character("linked_ranger"));
        assert!(tracker.checked(0) && tracker.checked(1));
        assert!(!tracker.apply_log(Update {
            replay: true,
            events: vec![Event::Reward {
                character: Some("Linked_Ranger".into()),
                effect: crate::reward_log::BEIRA_EFFECT
            }],
        }));

        tracker.select_profile(Some("another_character".into()));
        assert!(!tracker.checked(1));
        tracker.select_profile(None);
        assert!(tracker.checked(0) && tracker.checked(1));
        tracker.set_linked_character("Different_Ranger");
        assert!(tracker.checked(0) && !tracker.checked(1));
        assert!(!tracker.apply_log(Update {
            replay: false,
            events: vec![Event::Reward {
                character: None,
                effect: crate::reward_log::BEIRA_EFFECT
            }],
        }));
        assert!(!tracker.checked(1));
        assert!(tracker.apply_log(Update {
            replay: false,
            events: vec![
                Event::Area(crate::client_log::Area {
                    id: "G1_2".into(),
                    level: 4,
                }),
                Event::Reward {
                    character: Some("Different_Ranger".into()),
                    effect: BEIRA_EFFECT,
                },
            ],
        }));
        assert!(tracker.checked(1));
    }

    #[test]
    fn live_first_person_beira_receipt_checks_the_visible_progress() {
        let mut tracker = Tracker::new(Guide::load(None).unwrap(), None);
        tracker.on_zone(Some("G1_2".into()));
        assert!(!tracker.checked(1));
        assert!(tracker.apply_log(Update {
            replay: false,
            events: vec![
                Event::Reward {
                    character: None,
                    effect: crate::reward_log::BEIRA_EFFECT
                },
                Event::Area(crate::client_log::Area {
                    id: "G1_4".into(),
                    level: 4
                })
            ],
        }));
        tracker.manual(-2);
        assert_eq!(tracker.guide.pages[tracker.page].title, "Clearfell");
        assert!(tracker.checked(0));
        assert!(tracker.checked(1));
        assert!(
            tracker
                .objective_explanation(1)
                .unwrap()
                .contains("game log confirmed")
        );
        assert!(tracker.detected_rewards().characters().next().is_none());
    }

    #[test]
    fn release_log_follows_every_bundled_area_without_claiming_manual_rewards() -> io::Result<()> {
        use std::io::Write;
        let path = std::env::temp_dir().join(format!("six-act-zones-{}.txt", std::process::id()));
        let mut file = fs::File::options()
            .create_new(true)
            .append(true)
            .open(&path)?;
        let mut log = crate::client_log::ClientLog::new(path.clone());
        let guide = Guide::bundled(Edition::FullRelease)?;
        let mut tracker = Tracker::new(guide, None);
        tracker.select_profile(Some("Fixture_Runner".into()));
        assert_eq!(tracker.guide.pages.len(), 98);
        assert_eq!(
            tracker
                .guide
                .pages
                .iter()
                .flat_map(Page::objectives)
                .count(),
            260
        );
        for index in 0..tracker.guide.pages.len() {
            let aliases = tracker.guide.pages[index].areas.clone();
            for alias in aliases {
                let area = alias.to_ascii_uppercase();
                writeln!(
                    file,
                    "2026/12/05 19:31:05 123 567 [DEBUG Client 42] Generating level 50 area \"{area}\""
                )?;
                tracker.apply_log(log.poll()?);
                assert_eq!(tracker.page, index, "{area}");
                assert!(tracker.campaign_notice().is_none(), "{area}");
            }
        }
        assert_eq!(tracker.guide.pages[tracker.page].id(), "ziggurat-refuge");
        assert!(tracker.detected_rewards().is_empty());
        assert!(tracker.saved_return_page().is_none());
        for step in tracker.guide.pages.iter().flat_map(Page::objectives) {
            if tracker.reward_id(step.id()).is_some() {
                assert!(!tracker.completed_key(step.id()), "{}", step.id());
            }
        }
        drop(file);
        drop(log);
        fs::remove_file(path)
    }

    #[test]
    fn six_act_route_tracks_the_release_client_and_preserves_manual_rewards() -> io::Result<()> {
        let guide = Guide::bundled(Edition::FullRelease)?;
        assert!(guide.full_release());
        assert_eq!(guide.version, FULL_RELEASE_VERSION);
        assert!(guide.pages.windows(2).all(|p| p[0].act <= p[1].act));
        for (area, page) in [
            ("g5_1", "oriath-harbour"),
            ("G6_6_2", "nexus-of-nightmare"),
            ("g_endgame_town", "ziggurat-refuge"),
        ] {
            assert_eq!(guide.pages[guide.find(area).unwrap()].id(), page);
        }
        for (area, position) in &guide.index {
            assert_eq!(guide.find(&area.to_uppercase()), Some(*position));
        }
        assert_eq!(
            guide
                .pages
                .iter()
                .map(|page| page.act)
                .collect::<BTreeSet<_>>(),
            (1..=6).collect()
        );
        let linked: BTreeSet<_> = guide
            .pages
            .iter()
            .flat_map(Page::objectives)
            .filter_map(|step| step.rules()?.reward_id.as_deref())
            .collect();
        let catalog: BTreeSet<_> = reward_catalog::groups(true)
            .iter()
            .flat_map(|(_, group)| group.iter().map(|reward| reward.id))
            .collect();
        assert_eq!(linked, catalog);
        for area in ["P1_town", "P2_1", "P3_2"] {
            assert!(guide.find(area).is_none());
        }
        let mut tracker = Tracker::new(guide, None);
        tracker.select_profile(Some("Fixture_Runner".into()));
        for (zone, act, previous) in [
            ("G1_1", 1, None),
            ("G2_1", 2, Some(1)),
            ("G3_1", 3, Some(2)),
            ("G4_town", 4, Some(3)),
            ("G5_1", 5, Some(4)),
            ("G5_16", 5, Some(5)),
            ("G6_town", 6, Some(5)),
            ("G6_6_2", 6, Some(6)),
            ("G_Endgame_Town", 6, Some(6)),
        ] {
            tracker.on_zone(Some(zone.into()));
            assert_eq!(tracker.guide.pages[tracker.page].act, act, "{zone}");
            assert_eq!(
                tracker.review_act().map(|(value, _)| value),
                previous,
                "{zone}"
            );
            assert!(tracker.campaign_notice().is_none());
            assert!(tracker.objectives().next().is_some(), "{zone}");
        }
        tracker.on_zone(Some("G5_town".into()));
        let key = tracker.route_profile().to_owned();
        tracker.completed.entry(key).or_default().extend(
            ["find-cisterns", "retrieve-veronica", "collect-arena-book"].map(str::to_owned),
        );
        assert_eq!(
            tracker.completed_page_destination(),
            Some("Plaza of Patrons")
        );
        tracker.on_zone(Some("G_Endgame_Town".into()));
        assert!(!tracker.completed_key("claim-refuge-book"));
        assert!(!tracker.completed_key("defeat-final-beast"));
        assert!(tracker.guide.page_with_id("ziggurat-refuge").is_some());
        let saved = tracker.progress();
        let restored = Tracker::new(Guide::bundled(Edition::FullRelease)?, Some(saved));
        assert_eq!(restored.guide.pages[restored.page].id(), "ziggurat-refuge");
        let ea = Guide::bundled(Edition::EarlyAccess)?;
        assert!(ea.find("G5_1").is_none());
        assert_eq!(ea.pages.len(), 70);
        assert_eq!(ea.version, "0.5.5 route • Acts 1–4");
        assert_eq!(ea.identity(), &RouteIdentity::bundled());
        Ok(())
    }

    #[test]
    fn bundled_acts_link_each_reward_and_validate_the_catalog_reference() {
        let guide = Guide::load(None).expect("bundled guide");
        let linked: BTreeSet<_> = guide
            .pages
            .iter()
            .flat_map(Page::objectives)
            .filter_map(|step| step.rules()?.reward_id.as_deref())
            .collect();
        let acts: BTreeSet<_> = reward_catalog::GROUPS[..4]
            .iter()
            .flat_map(|(_, group)| group.iter())
            .map(|reward| reward.id)
            .collect();
        assert_eq!(linked, acts);

        let mut route: Value = serde_json::from_str(DEFAULT_ROUTE).unwrap();
        route["reward_catalog"] = json!(2);
        assert!(
            Guide::parse(&route.to_string())
                .err()
                .unwrap()
                .to_string()
                .contains("catalog version")
        );
        assert!(
            Guide::parse(
                &DEFAULT_ROUTE.replace("\"reward_id\": \"beira\"", "\"reward_id\": \"unknown\"")
            )
            .err()
            .unwrap()
            .to_string()
            .contains("needs a catalog ID")
        );
    }

    #[test]
    fn checked_town_page_keeps_its_travel_destination_visible() {
        let mut tracker = Tracker::new(Guide::load(None).unwrap(), None);
        tracker.on_zone(Some("G1_town".into()));
        assert_eq!(
            tracker.next_objective().unwrap().text,
            "Claim Renly's skill gem when you first arrive, then take the exit to Clearfell."
        );
        tracker.on_zone(Some("G1_2".into()));
        tracker.on_zone(Some("G1_town".into()));
        assert!(!tracker.checked(0));
        assert!(tracker.toggle_objective(0));
        assert!(tracker.next_objective().is_none());
        assert_eq!(tracker.completed_page_destination(), Some("Clearfell"));
        tracker.on_zone(Some("G1_2".into()));
        tracker.on_zone(Some("G1_4".into()));
        tracker.on_zone(Some("G1_2".into()));
        assert!(tracker.next_objective().unwrap().optional);
        assert_eq!(tracker.completed_page_destination(), Some("The Grelwood"));
    }

    fn enter_area(tracker: &mut Tracker, area: &str) {
        tracker.on_zone(Some(area.into()));
    }

    fn check_step(tracker: &mut Tracker, id: &str) {
        let (page, index) = tracker.guide.objective_ids[id];
        assert_eq!(tracker.page, page, "expected the route page for {id}");
        assert!(!tracker.checked(index), "{id} is already confirmed");
        assert!(tracker.toggle_objective(index), "{id} must be available");
    }

    fn next_step(tracker: &Tracker) -> Option<&str> {
        let next = tracker.next_objective()?;
        tracker.guide.pages[tracker.page]
            .objective(next.index)
            .map(Step::id)
    }

    #[test]
    fn the_fourth_dream_requires_three_confirmed_rescues_in_any_order() {
        let dreams = [
            ("G6_2", "free-asala", "Asala's Dream"),
            ("G6_3", "free-doryani", "Doryani's Dream"),
            ("G6_4", "free-tavakai", "Tavakai's Dream"),
        ];
        for order in [[0, 1, 2], [2, 1, 0], [1, 0, 2]] {
            let mut tracker = Tracker::new(Guide::bundled(Edition::FullRelease).unwrap(), None);
            tracker.select_profile(Some("Test_Dreamer".into()));
            enter_area(&mut tracker, "G6_1");
            check_step(&mut tracker, "expanse-find-dreams");
            let mut remaining = BTreeSet::from([0, 1, 2]);
            for i in order {
                assert_eq!(
                    tracker.completed_page_destination(),
                    Some(dreams[*remaining.first().unwrap()].2)
                );
                remaining.remove(&i);
                assert_ne!(next_step(&tracker), Some("open-oriana-dream"));
                enter_area(&mut tracker, dreams[i].0);
                assert!(!tracker.completed_key(dreams[i].1));
                check_step(&mut tracker, dreams[i].1);
                enter_area(&mut tracker, "G6_1");
            }
            assert_eq!(next_step(&tracker), Some("open-oriana-dream"));
            check_step(&mut tracker, "open-oriana-dream");
            enter_area(&mut tracker, "G6_5");
            assert!(tracker.completed_key("enter-orianas-dream"));
            assert!(!tracker.completed_key("claim-oriana-book"));
        }
    }

    #[test]
    fn horn_branches_accept_either_order_and_gate_the_town_hand_in() {
        let branches = [
            ("G2_5_2", "mastodon-tusks", "Mastodon Badlands"),
            ("G2_4_3", "free-halani", "Keth"),
            ("G2_7", "zalmaraths-ruby", "Valley of the Titans"),
        ];
        for order in [[0, 1, 2], [2, 0, 1]] {
            let mut tracker = Tracker::new(Guide::load(None).unwrap(), None);
            tracker.select_profile(Some("Fixture_Ranger".into()));
            enter_area(&mut tracker, "G2_3");
            check_step(&mut tracker, "face-jamanra");
            enter_area(&mut tracker, "G2_town");
            assert_eq!(tracker.completed_page_destination(), Some(branches[0].2));
            let mut remaining = BTreeSet::from([0, 1, 2]);
            for branch in order {
                let (zone, goal, _) = branches[branch];
                enter_area(&mut tracker, zone);
                assert!(
                    !tracker.completed_key(goal),
                    "visiting a zone cannot claim {goal}"
                );
                if branch == 1 {
                    check_step(&mut tracker, "azarian");
                }
                check_step(&mut tracker, goal);
                enter_area(&mut tracker, "G2_town");
                remaining.remove(&branch);
                if let Some(&first) = remaining.first() {
                    assert_eq!(
                        tracker.completed_page_destination(),
                        Some(branches[first].2)
                    );
                    assert!(tracker.next_objective().is_none());
                }
            }
            assert_eq!(next_step(&tracker), Some("hand-in-horn-components"));
            check_step(&mut tracker, "hand-in-horn-components");
            assert_eq!(next_step(&tracker), Some("sound-horn"));
            check_step(&mut tracker, "sound-horn");
            assert_eq!(tracker.completed_page_destination(), Some("Deshar"));
            enter_area(&mut tracker, "G2_8");
            assert!(tracker.route_return().is_none());
            enter_area(&mut tracker, "G2_town");
            assert!(
                tracker.next_objective().is_none(),
                "do not repeat the horn hand-in"
            );
            let (_, index) = tracker.guide.objective_ids["hand-in-horn-components"];
            assert!(tracker.toggle_objective(index));
            assert_eq!(next_step(&tracker), Some("hand-in-horn-components"));
            enter_area(&mut tracker, "G2_8");
            assert_eq!(
                tracker.route_return().map(|(page, _)| page),
                Some("Ardura Caravan")
            );
        }
    }

    #[test]
    fn island_branches_accept_either_order_without_assuming_where_the_pieces_are() {
        let branches = [
            ("G4_3_2", "defeat-diamora", "Whakapanu Island"),
            ("G4_7", "shrike-island-map-piece", "Shrike Island"),
            ("G4_5_2", "defeat-prisoner", "The Abandoned Prison"),
            ("G4_1_2", "follow-lava-to-objective", "Isle of Kin"),
        ];
        for order in [[0, 1, 2], [3, 2, 0]] {
            let mut tracker = Tracker::new(Guide::load(None).unwrap(), None);
            enter_area(&mut tracker, "G4_town");
            check_step(&mut tracker, "makorus-boat-charter");
            let mut remaining = BTreeSet::from([0, 1, 2, 3]);
            for branch in order {
                let (zone, goal, _) = branches[branch];
                let next = tracker.next_objective().unwrap();
                assert_eq!(
                    tracker.objective_destination(next.index),
                    Some(branches[*remaining.first().unwrap()].2)
                );
                enter_area(&mut tracker, zone);
                assert!(!tracker.completed_key(goal));
                check_step(&mut tracker, goal);
                enter_area(&mut tracker, "G4_town");
                remaining.remove(&branch);
                assert_eq!(next_step(&tracker), Some("sail-for-third-edict"));
            }
            check_step(&mut tracker, "sail-for-third-edict");
            assert_eq!(next_step(&tracker), Some("hand-in-island-objectives"));
            check_step(&mut tracker, "hand-in-island-objectives");
            assert_eq!(tracker.completed_page_destination(), Some("Arastas"));
            enter_area(&mut tracker, "G4_8b");
            assert!(tracker.route_return().is_none());
            enter_area(&mut tracker, "G4_town");
            assert_ne!(next_step(&tracker), Some("hand-in-island-objectives"));
        }
    }

    #[test]
    fn town_and_unknown_area_keep_a_pending_story_step_across_restart() {
        let mut tracker = Tracker::new(Guide::load(None).unwrap(), None);
        tracker.select_profile(Some("Fixture_Ranger".into()));
        enter_area(&mut tracker, "G2_5_2");
        enter_area(&mut tracker, "G2_town");
        let expected = tracker
            .guide
            .objective_text("mastodon-tusks")
            .unwrap()
            .to_owned();
        assert_eq!(
            tracker.route_return(),
            Some(("The Bone Pits", Some(expected.as_str())))
        );
        enter_area(&mut tracker, "Fixture_Hideout");
        assert!(!tracker.completed_key("mastodon-tusks"));
        let saved = serde_json::to_vec(&tracker.progress()).unwrap();
        let mut restored = Tracker::new(
            Guide::load(None).unwrap(),
            serde_json::from_slice(&saved).unwrap(),
        );
        restored.select_profile(Some("Fixture_Monk".into()));
        assert!(restored.route_return().is_none());
        restored.select_profile(Some("Fixture_Ranger".into()));
        assert_eq!(
            restored.route_return(),
            Some(("The Bone Pits", Some(expected.as_str())))
        );
        assert_eq!(
            restored.take_resume().unwrap().next.as_deref(),
            Some("The Bone Pits")
        );
        enter_area(&mut restored, "G2_5_2");
        assert!(restored.route_return().is_none());
        assert_eq!(next_step(&restored), Some("mastodon-tusks"));
    }

    #[test]
    fn town_list_orders_ready_hand_ins_and_confirms_only_the_active_visit() {
        let mut tracker = Tracker::new(Guide::load(None).unwrap(), None);
        tracker.select_profile(Some("Fixture_Ranger".into()));
        enter_area(&mut tracker, "G2_town");
        assert!(tracker.town_visit().unwrap().errands.is_empty());
        let confirmation = Confirmation {
            area: "ardura-caravan".into(),
            character: Some("Fixture_Ranger".into()),
            objective: "hand-in-horn-components".into(),
        };
        assert!(!tracker.confirm_town_errand(&confirmation));
        for (area, goals) in [
            ("G2_5_2", &["mastodon-tusks"][..]),
            ("G2_4_3", &["azarian", "free-halani"][..]),
            ("G2_7", &["zalmaraths-ruby"][..]),
            ("G2_8", &["deshar-final-letter"][..]),
        ] {
            enter_area(&mut tracker, area);
            for goal in goals {
                check_step(&mut tracker, goal);
            }
        }
        assert!(!tracker.confirm_town_errand(&confirmation));
        enter_area(&mut tracker, "G2_town");
        let visit = tracker.town_visit().unwrap();
        assert_eq!(
            visit
                .errands
                .iter()
                .map(|errand| (
                    errand.id.as_str(),
                    errand.optional,
                    errand.contact.as_deref()
                ))
                .collect::<Vec<_>>(),
            [
                ("hand-in-horn-components", false, Some("Zarka")),
                ("hand-in-final-letter", true, Some("Shambrin")),
            ]
        );
        tracker.manual(-1);
        assert_eq!(tracker.town_visit().unwrap(), visit);
        assert!(tracker.confirm_town_errand(&confirmation));
        assert!(!tracker.confirm_town_errand(&confirmation));
        let visit = tracker.town_visit().unwrap();
        assert_eq!(visit.errands[0].id, "sound-horn");
        assert_eq!(visit.next.as_deref(), Some("Deshar"));
        let saved = serde_json::to_vec(&tracker.progress()).unwrap();
        let mut restored = Tracker::new(
            Guide::load(None).unwrap(),
            serde_json::from_slice(&saved).unwrap(),
        );
        restored.toggle_follow();
        restored.select_profile(Some("Fixture_Monk".into()));
        enter_area(&mut restored, "G2_town");
        assert!(restored.town_visit().unwrap().errands.is_empty());
        assert!(!restored.confirm_town_errand(&confirmation));
        restored.select_profile(Some("Fixture_Ranger".into()));
        enter_area(&mut restored, "G2_5_2");
        enter_area(&mut restored, "G2_town");
        let visit = restored.town_visit().unwrap();
        assert_eq!(visit.errands[0].id, "sound-horn");
        assert_eq!(visit.errands[1].id, "hand-in-final-letter");
        assert!(!restored.confirm_town_errand(&confirmation));
    }
    #[test]
    fn town_errand_takes_precedence_then_the_unrelated_return_reappears() {
        let mut tracker = Tracker::new(Guide::load(None).unwrap(), None);
        enter_area(&mut tracker, "G2_8");
        check_step(&mut tracker, "deshar-final-letter");
        assert!(tracker.follow_current_zone());
        enter_area(&mut tracker, "G2_5_2");
        enter_area(&mut tracker, "G2_town");
        assert!(tracker.route_return().is_none());
        check_step(&mut tracker, "hand-in-final-letter");
        assert_eq!(
            tracker.route_return().map(|(page, _)| page),
            Some("The Bone Pits")
        );
        assert!(!tracker.completed_key("mastodon-tusks"));
    }
    #[test]
    fn a_party_zone_visit_grants_no_boss_item_or_reward_credit() {
        let mut tracker = Tracker::new(Guide::load(None).unwrap(), None);
        tracker.select_profile(Some("Fixture_Local".into()));
        enter_area(&mut tracker, "G4_town");
        check_step(&mut tracker, "makorus-boat-charter");
        enter_area(&mut tracker, "G4_8b");
        assert_eq!(
            tracker.route_return().map(|(page, _)| page),
            Some("Kingsmarch")
        );
        enter_area(&mut tracker, "G4_town");
        assert!(tracker.route_return().is_none());
        enter_area(&mut tracker, "G4_8b");
        assert!(tracker.follow_current_zone());
        assert!(tracker.follow);
        assert!(tracker.route_return().is_none());
        enter_area(&mut tracker, "G4_10");
        assert!(!tracker.completed_key("defeat-torvian"));
        assert!(!tracker.completed_key("hand-in-island-objectives"));
        enter_area(&mut tracker, "G4_4_1");
        enter_area(&mut tracker, "G4_4_2");
        assert!(!tracker.completed_key("pay-respects"));
        enter_area(&mut tracker, "G1_2");
        tracker.apply_log(Update {
            replay: false,
            events: vec![
                Event::Area(crate::client_log::Area {
                    id: "G1_2".into(),
                    level: 4,
                }),
                Event::Reward {
                    character: Some("Fixture_Party".into()),
                    effect: BEIRA_EFFECT,
                },
            ],
        });
        assert!(!tracker.completed_key(BEIRA_OBJECTIVE));
        assert!(
            tracker
                .detected_rewards()
                .get("fixture_party")
                .unwrap()
                .claimed
                .contains("beira")
        );
        assert!(tracker.detected_rewards().get("fixture_local").is_none());
    }
    #[test]
    fn clearfell_only_offers_the_rune_hand_in_after_confirmed_collection() {
        fn indices(tracker: &Tracker) -> Vec<usize> {
            tracker
                .objectives()
                .map(|objective| objective.index)
                .collect()
        }
        let mut tracker = Tracker::new(Guide::load(None).unwrap(), None);
        tracker.on_zone(Some("G1_town".into()));
        assert_eq!(indices(&tracker), [0]);
        assert!(!tracker.toggle_objective(1));
        tracker.on_zone(Some("G1_2".into()));
        tracker.on_zone(Some("G1_4".into()));
        tracker.on_zone(Some("G1_5".into()));
        assert_eq!(indices(&tracker), [0]);
        tracker.on_zone(Some("G1_town".into()));
        assert_eq!(indices(&tracker), [0]);
        assert!(!tracker.checked(0));
        assert!(tracker.toggle_objective(0));

        tracker.on_zone(Some("G1_5".into()));
        assert!(tracker.toggle_objective(0));
        assert_eq!(indices(&tracker), [0, 1]);
        assert!(tracker.on_zone(Some("G1_town".into())));
        assert_eq!(indices(&tracker), [1]);
        assert!(!tracker.checked(1));
        assert!(tracker.toggle_objective(1));
        tracker.on_zone(Some("G1_4".into()));
        assert_eq!(indices(&tracker), [1]);
        assert!(tracker.toggle_objective(1));
        assert!(tracker.on_zone(Some("G1_town".into())));
        assert_eq!(indices(&tracker), [2]);

        let progress = tracker.progress();
        let mut resumed = Tracker::new(Guide::load(None).unwrap(), Some(progress));
        assert_eq!(indices(&resumed), [2]);
        resumed.on_zone(Some("G1_7".into()));
        assert_eq!(indices(&resumed), [0, 1]);
        assert!(resumed.toggle_objective(1));
        resumed.on_zone(Some("G1_town".into()));
        assert_eq!(indices(&resumed), [3]);

        resumed.select_profile(Some("other-character".into()));
        assert_eq!(indices(&resumed), [0]);
    }
}
