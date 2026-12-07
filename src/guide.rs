use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs, io,
    path::Path,
};

use serde::{Deserialize, Serialize};

use crate::{
    client_log::{Event, RewardSession, Update},
    reward_log::{BEIRA_EFFECT, Observations},
};

const DEFAULT_ROUTE: &str = include_str!("../routes/poe2-early-access.json");
const BEIRA_OBJECTIVE: &str = "beira-cold-resistance";

#[derive(Deserialize)]
pub struct Page {
    pub act: u8,
    pub areas: Vec<String>,
    pub title: String,
    pub steps: Vec<Step>,
    pub reward: Option<String>,
    #[serde(default)]
    act_exit: bool,
    next: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub enum Step {
    Text(String),
    WithRules(ObjectiveRules),
}

#[derive(Deserialize)]
pub struct ObjectiveRules {
    text: String,
    id: Option<String>,
    enter: Option<String>,
    after: Option<String>,
    hide_after: Option<String>,
    destination: Option<String>,
    #[serde(default)]
    town_errand: bool,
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
}

impl Page {
    pub fn objectives(&self) -> impl Iterator<Item = &str> {
        self.steps
            .iter()
            .map(Step::text)
            .chain(self.reward.as_deref())
    }
}

#[derive(Deserialize)]
struct RouteFile {
    version: String,
    pages: Vec<Page>,
}

pub struct Guide {
    pub pages: Vec<Page>,
    index: HashMap<String, usize>,
    objective_ids: HashMap<String, String>,
}

impl Guide {
    pub fn load(path: Option<&Path>) -> Result<Self, Box<dyn std::error::Error>> {
        let route;
        let source = match path {
            Some(path) => {
                route = fs::read_to_string(path)?;
                &route
            }
            None => DEFAULT_ROUTE,
        };
        Ok(Self::parse(source)?)
    }

    fn parse(source: &str) -> io::Result<Self> {
        let route: RouteFile = serde_json::from_str(source.trim_start_matches('\u{feff}'))?;
        if route.version.trim().is_empty() || route.pages.is_empty() {
            return Err(io::Error::other(
                "Route requires a version and at least one page",
            ));
        }
        let mut index = HashMap::new();
        for (position, page) in route.pages.iter().enumerate() {
            if page.act == 0
                || page.title.trim().is_empty()
                || page.areas.is_empty()
                || !(1..=4).contains(&page.steps.len())
                || page
                    .steps
                    .iter()
                    .any(|step| step.text().trim().is_empty() || step.text().chars().count() > 132)
                || page
                    .reward
                    .as_ref()
                    .is_some_and(|reward| reward.chars().count() > 101)
                || page.title.chars().count() > 38
            {
                return Err(io::Error::other(format!(
                    "Invalid route page {}",
                    position + 1
                )));
            }
            for area in &page.areas {
                let valid = !area.is_empty()
                    && area.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_');
                if !valid || index.insert(area.to_ascii_lowercase(), position).is_some() {
                    return Err(io::Error::other(format!(
                        "Invalid or duplicate area ID: {area}"
                    )));
                }
            }
        }
        let mut objective_ids = HashMap::new();
        for page in &route.pages {
            if let Some(next) = &page.next
                && !index.contains_key(&next.to_ascii_lowercase())
            {
                return Err(io::Error::other(format!(
                    "Invalid next area {next} on {}",
                    page.title
                )));
            }
            for rules in page.steps.iter().filter_map(Step::rules) {
                if let Some(id) = &rules.id
                    && (id.is_empty()
                        || objective_ids
                            .insert(id.clone(), objective_key(page, &rules.text))
                            .is_some())
                {
                    return Err(io::Error::other(format!(
                        "Invalid or duplicate objective ID {id}"
                    )));
                }
                if let Some(destination) = &rules.destination
                    && !index.contains_key(&destination.to_ascii_lowercase())
                {
                    return Err(io::Error::other(format!(
                        "Invalid destination {destination} on {}",
                        page.title
                    )));
                }
                if let Some(enter) = &rules.enter
                    && (!index.contains_key(&enter.to_ascii_lowercase())
                        || page
                            .areas
                            .iter()
                            .any(|area| area.eq_ignore_ascii_case(enter)))
                {
                    return Err(io::Error::other(format!(
                        "Invalid destination {enter} on {}",
                        page.title
                    )));
                }
            }
        }
        for page in &route.pages {
            for rules in page.steps.iter().filter_map(Step::rules) {
                for id in [&rules.after, &rules.hide_after].into_iter().flatten() {
                    if !objective_ids.contains_key(id) || rules.id.as_ref() == Some(id) {
                        return Err(io::Error::other(format!(
                            "Invalid objective dependency {id} on {}",
                            page.title
                        )));
                    }
                }
            }
        }
        Ok(Self {
            pages: route.pages,
            index,
            objective_ids,
        })
    }

    pub fn find(&self, area: &str) -> Option<usize> {
        self.index.get(&area.to_ascii_lowercase()).copied()
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Progress {
    area: String,
    follow: bool,
    #[serde(default)]
    tasks_locked: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    completed: BTreeMap<String, BTreeSet<String>>,
    #[serde(default, skip_serializing_if = "Observations::is_empty")]
    pub observed_rewards: Observations,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    sessions: BTreeMap<String, SessionProgress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    detour: Option<Detour>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Detour {
    Pinned { area: String, follow: bool },
    Returning { area: String },
}

impl Detour {
    fn area(&self) -> &str {
        match self {
            Self::Pinned { area, .. } | Self::Returning { area } => area,
        }
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct SessionProgress {
    area: String,
    recent: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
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
}

pub struct Tracker {
    pub guide: Guide,
    pub page: usize,
    pub follow: bool,
    pub tasks_locked: bool,
    pub zone: Option<String>,
    profile: String,
    profile_name: String,
    linked_character: String,
    transition_ready: bool,
    completed: BTreeMap<String, BTreeSet<String>>,
    observed_rewards: Observations,
    reward_session: RewardSession,
    sessions: BTreeMap<String, SessionProgress>,
    selected_for_session: bool,
    resume: Option<Resume>,
    review_act: Option<u8>,
    detour: Option<Detour>,
}

impl Tracker {
    pub fn new(guide: Guide, progress: Option<Progress>) -> Self {
        let page = progress
            .as_ref()
            .and_then(|record| guide.find(&record.area))
            .unwrap_or(0);
        let follow = progress.as_ref().is_none_or(|record| record.follow);
        let tasks_locked = progress.as_ref().is_some_and(|record| record.tasks_locked);
        let (completed, observed_rewards, sessions, detour) = progress
            .map(|record| {
                (
                    record.completed,
                    record.observed_rewards,
                    record.sessions,
                    record.detour,
                )
            })
            .unwrap_or_default();
        let detour = detour.filter(|detour| guide.find(detour.area()).is_some());
        Self {
            guide,
            page,
            follow,
            tasks_locked,
            zone: None,
            profile: String::new(),
            profile_name: String::new(),
            linked_character: String::new(),
            transition_ready: false,
            completed,
            observed_rewards,
            reward_session: RewardSession::default(),
            sessions,
            selected_for_session: false,
            resume: None,
            review_act: None,
            detour,
        }
    }

    pub fn select_profile(&mut self, profile: Option<String>) -> bool {
        let name = profile.unwrap_or_default();
        let profile = name.to_lowercase();
        if self.profile == profile && (self.selected_for_session || profile.is_empty()) {
            return false;
        }
        let before = self.session_character().map(str::to_owned);
        self.profile = profile;
        self.profile_name = name;
        self.selected_for_session = !self.profile.is_empty();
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
            self.review_act = None;
            self.resume = None;
            self.zone = None;
        }
        for event in update.events {
            let prior = matches!(&event, Event::Character(_))
                .then(|| self.session_character().map(str::to_owned))
                .flatten();
            changed |= self
                .reward_session
                .observe(&event, &mut self.observed_rewards);
            match event {
                Event::Reward {
                    character: None,
                    effect: BEIRA_EFFECT,
                } if !update.replay
                    && !self.reward_session.has_character()
                    && self
                        .zone
                        .as_deref()
                        .is_none_or(|area| !area.starts_with("C_")) =>
                {
                    // Keep the existing guide behavior before the client identifies the character.
                    changed |= self.complete_beira();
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
                        && let Some(key) = self.guide.objective_ids.get(BEIRA_OBJECTIVE).cloned()
                        && self.beira_observed(&key)
                    {
                        changed |= self.remember_confirmed(&name, &key);
                    }
                }
                Event::Reward { .. } => {}
                Event::Character(_) if update.replay => {}
                Event::Character(_) => {
                    if self.handle_character_change(prior.as_deref()) {
                        changed |= self.remember_zone();
                    }
                }
                Event::Area(area) => {
                    if update.replay {
                        replay_zone = Some(Some(area));
                    } else {
                        changed |= self.on_zone(Some(area));
                    }
                }
                Event::Login => {
                    self.selected_for_session = false;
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

    fn complete_beira(&mut self) -> bool {
        let Some(key) = self.guide.objective_ids.get(BEIRA_OBJECTIVE).cloned() else {
            return false;
        };
        let profile = self.profile_for_objective(&key).to_owned();
        let inserted = self
            .completed
            .entry(profile)
            .or_default()
            .insert(key.clone());
        if inserted && let Some(name) = self.session_character().map(str::to_owned) {
            self.remember_confirmed(&name, &key);
        }
        inserted
    }

    pub fn on_zone(&mut self, zone: Option<String>) -> bool {
        let previous = self.zone.as_deref().and_then(|area| self.guide.find(area));
        let next = zone.as_deref().and_then(|area| self.guide.find(area));
        let on_detour = self.detour.is_some();
        let rejoined = match &self.detour {
            Some(Detour::Returning { area }) => self.guide.find(area) == next,
            _ => false,
        };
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
                .steps
                .iter()
                .filter(|step| self.step_visible(step))
                .filter_map(|step| {
                    let enter = step.rules()?.enter.as_deref()?;
                    (self.guide.find(entered) == self.guide.find(enter))
                        .then(|| objective_key(page, step.text()))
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
        self.transition_ready = zone.is_some();
        self.zone = zone;
        if self.follow {
            self.sync_zone();
        }
        changed |= self.remember_zone();
        changed
    }

    pub fn logged_character(&self) -> Option<&str> {
        self.reward_session.character()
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
        let Some(name) = self.session_character() else {
            return false;
        };
        if previous.is_some_and(|previous| previous.eq_ignore_ascii_case(name)) {
            return false;
        }
        self.resume = if self.detour.is_none() {
            self.resume_for(name)
        } else {
            None
        };
        self.transition_ready = false;
        if previous.is_some() {
            self.review_act = None;
        }
        true
    }

    fn remember_zone(&mut self) -> bool {
        if self.detour.is_some() {
            return false;
        }
        let Some((name, area)) = self.session_character().zip(self.zone.as_deref()) else {
            return false;
        };
        let Some(index) = self.guide.find(area) else {
            return false;
        };
        let area = &self.guide.pages[index].areas[0];
        let session = self.sessions.entry(name.to_lowercase()).or_default();
        if session.area == *area {
            return false;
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
            .find(self.zone.as_deref().unwrap_or(&session.area))
            .or_else(|| self.guide.find(&session.area))
            .map(|index| &self.guide.pages[index]);
        let checked = |id: &str| {
            self.completed
                .get(&key)
                .is_some_and(|items| items.contains(id))
        };
        let id_checked = |id: &str| {
            self.guide
                .objective_ids
                .get(id)
                .is_some_and(|id| checked(id))
        };
        let pending = |page: &Page, rules: &ObjectiveRules| {
            rules.after.as_deref().is_none_or(id_checked)
                && !rules.hide_after.as_deref().is_some_and(id_checked)
                && !checked(&objective_key(page, &rules.text))
        };
        let town = self
            .guide
            .pages
            .iter()
            .filter(|candidate| page.is_some_and(|page| page.act == candidate.act))
            .find_map(|candidate| {
                candidate
                    .steps
                    .iter()
                    .filter_map(Step::rules)
                    .find(|rules| rules.town_errand && pending(candidate, rules))
                    .map(|rules| (candidate, rules))
            });
        let next = if let Some((town_page, _)) =
            town.filter(|(town, _)| page.is_none_or(|page| page.areas != town.areas))
        {
            Some(town_page.title.clone())
        } else {
            page.and_then(|page| {
                page.steps
                    .iter()
                    .filter_map(Step::rules)
                    .filter(|rules| pending(page, rules))
                    .find_map(|rules| rules.destination.as_deref().or(rules.enter.as_deref()))
                    .or(page.next.as_deref())
            })
            .and_then(|area| self.guide.find(area))
            .map(|index| self.guide.pages[index].title.clone())
        };
        Some(Resume {
            character: name.to_owned(),
            last: session
                .recent
                .last()
                .and_then(|key| key.split_once(':'))
                .map(|(_, text)| text.to_owned()),
            next,
            errand: town.map(|(_, rules)| rules.text.clone()),
        })
    }

    fn step_visible(&self, step: &Step) -> bool {
        step.rules().is_none_or(|rules| {
            rules
                .after
                .as_deref()
                .is_none_or(|id| self.completed_id(id))
                && !rules
                    .hide_after
                    .as_deref()
                    .is_some_and(|id| self.completed_id(id))
        })
    }

    fn completed_id(&self, id: &str) -> bool {
        self.guide
            .objective_ids
            .get(id)
            .is_some_and(|key| self.completed_key(key))
    }

    fn profile_for_objective(&self, key: &str) -> &str {
        let profile = self.route_profile();
        if profile.is_empty()
            && self
                .guide
                .objective_ids
                .get(BEIRA_OBJECTIVE)
                .is_some_and(|beira| beira == key)
        {
            &self.linked_character
        } else {
            profile
        }
    }

    fn completed_key(&self, key: &str) -> bool {
        self.beira_observed(key)
            || self
                .completed
                .get(self.profile_for_objective(key))
                .is_some_and(|checked| checked.contains(key))
    }

    fn beira_observed(&self, key: &str) -> bool {
        self.guide
            .objective_ids
            .get(BEIRA_OBJECTIVE)
            .is_some_and(|beira| beira == key)
            && self
                .observed_rewards
                .get(self.profile_for_objective(key))
                .is_some_and(|character| character.claimed.contains("beira"))
    }

    pub fn objectives(&self) -> impl Iterator<Item = VisibleObjective<'_>> {
        let page = &self.guide.pages[self.page];
        page.objectives()
            .enumerate()
            .filter(move |(index, _)| {
                page.steps
                    .get(*index)
                    .is_none_or(|step| self.step_visible(step))
            })
            .map(move |(index, text)| VisibleObjective {
                index,
                text,
                checked: self.completed_key(&objective_key(page, text)),
            })
    }

    pub fn objective_explanation(&self, index: usize) -> Option<String> {
        let objective = self
            .objectives()
            .find(|objective| objective.index == index)?;
        let page = &self.guide.pages[self.page];
        let key = objective_key(page, objective.text);
        if self.beira_observed(&key) {
            return Some(
                "The game log confirmed the +10% Cold Resistance grant for this character.".into(),
            );
        }
        let rules = page.steps.get(index).and_then(Step::rules);
        let mut explanation = match rules
            .and_then(|rules| rules.after.as_deref())
            .and_then(|id| self.guide.objective_ids.get(id))
            .and_then(|key| key.split_once(':'))
        {
            Some((_, prerequisite)) => {
                format!("Shown after this step was confirmed: {prerequisite}")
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
        };
        if let Some(destination) = rules
            .and_then(|rules| rules.enter.as_deref())
            .and_then(|area| self.guide.find(area))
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
        let page = &self.guide.pages[self.page];
        let Some(objective) = self.objectives().find(|objective| objective.index == index) else {
            return false;
        };
        let key = objective_key(page, objective.text);
        if self.beira_observed(&key) {
            return false;
        }
        let profile = self.profile_for_objective(&key).to_owned();
        let checked = self.completed.entry(profile.clone()).or_default();
        if !checked.remove(&key) {
            checked.insert(key.clone());
            if let Some(name) = self.session_character().map(str::to_owned) {
                self.remember_zone();
                self.remember_confirmed(&name, &key);
            }
        } else if let Some(session) = self.sessions.get_mut(&profile) {
            session.recent.retain(|prior| prior != &key);
        }
        true
    }

    pub fn manual(&mut self, offset: isize) {
        let new_page = self
            .page
            .saturating_add_signed(offset)
            .min(self.guide.pages.len() - 1);
        if new_page != self.page {
            self.page = new_page;
            self.follow = false;
            if matches!(self.detour, Some(Detour::Returning { .. })) {
                self.detour = None;
            }
        }
    }

    pub fn toggle_follow(&mut self) {
        if matches!(self.detour, Some(Detour::Returning { .. })) {
            self.detour = None;
        }
        self.follow = !self.follow;
        if self.follow {
            self.sync_zone();
        }
    }

    pub fn detour_status(&self) -> Option<(&str, bool)> {
        let detour = self.detour.as_ref()?;
        let page = &self.guide.pages[self.guide.find(detour.area())?];
        Some((&page.title, matches!(detour, Detour::Returning { .. })))
    }

    pub fn pin_step(&mut self) {
        self.detour = Some(Detour::Pinned {
            area: self.guide.pages[self.page].areas[0].clone(),
            follow: self.follow || matches!(self.detour, Some(Detour::Returning { .. })),
        });
        self.review_act = None;
        self.resume = None;
    }

    pub fn resume_route(&mut self) -> bool {
        let Some(Detour::Pinned { area, follow }) = self
            .detour
            .take_if(|detour| matches!(detour, Detour::Pinned { .. }))
        else {
            return false;
        };
        let Some(page) = self.guide.find(&area) else {
            return false;
        };
        self.page = page;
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
        if let Some(page) = self.zone.as_deref().and_then(|zone| self.guide.find(zone)) {
            self.page = page;
        }
    }

    pub fn progress(&self) -> Progress {
        Progress {
            area: self.guide.pages[self.page].areas[0].clone(),
            follow: self.follow,
            tasks_locked: self.tasks_locked,
            completed: self.completed.clone(),
            observed_rewards: self.observed_rewards.clone(),
            sessions: self.sessions.clone(),
            detour: self.detour.clone(),
        }
    }
}

fn objective_key(page: &Page, text: &str) -> String {
    format!("{}:{}", page.areas[0].to_ascii_lowercase(), text)
}

#[cfg(test)]
mod tests {
    use super::*;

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
                Event::Character("Ranger_One".into()),
                Event::Area("G1_5".into()),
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
                Event::Area("G1_2".into()),
                Event::Character("Monk_Two".into()),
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
                Event::Area("G1_5".into()),
                Event::Character("Ranger_One".into()),
            ],
        );
        let resume = tracker
            .take_resume()
            .expect("the returning Ranger has a checkpoint");
        assert_eq!(resume.character, "Ranger_One");
        assert!(resume.last.unwrap().contains("Clearfell Encampment"));
        assert_eq!(resume.next.as_deref(), Some("Clearfell Encampment"));
        assert!(resume.errand.unwrap().contains("Runed Spikes"));
        apply(&mut tracker, vec![Event::Character("Ranger_One".into())]);
        assert!(
            tracker.take_resume().is_none(),
            "level-ups must not repeat a resume"
        );
        apply(
            &mut tracker,
            vec![
                Event::Login,
                Event::Area("G1_2".into()),
                Event::Character("Monk_Two".into()),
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
            events: vec![Event::Login, Event::Area("G4_11_2".into())],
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
                Event::Area("G1_2".into()),
                Event::Reward {
                    character: None,
                    effect: crate::reward_log::BEIRA_EFFECT,
                },
                Event::Reward {
                    character: Some("Ranger_One".into()),
                    effect: crate::reward_log::BEIRA_EFFECT,
                },
                Event::Login,
                Event::Area("G1_2".into()),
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
                Event::Area("G1_2".into()),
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
        assert!(tracker.apply_log(Update {
            replay: false,
            events: vec![Event::Reward {
                character: None,
                effect: crate::reward_log::BEIRA_EFFECT
            }],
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
                Event::Area("G1_4".into())
            ],
        }));
        tracker.manual(-2);
        assert_eq!(tracker.guide.pages[tracker.page].title, "Clearfell");
        assert!(tracker.checked(0));
        assert!(tracker.checked(1));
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
        assert!(tracker.checked(0));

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
