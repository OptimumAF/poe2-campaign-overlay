use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Deserializer, Serialize, de};

use crate::{campaign_edition::Start, reward_log::Observations};

const SAVE_SCHEMA: u32 = 2;
const LEGACY_KEYS: &str = include_str!("../routes/poe2-early-access-v0.1.0-keys.json");

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct RouteIdentity {
    pub family: String,
    pub edition: String,
}

impl RouteIdentity {
    pub fn bundled() -> Self {
        Self {
            family: "poe2".into(),
            edition: "early-access".into(),
        }
    }

    pub fn full_release() -> Self {
        Self {
            family: "poe2".into(),
            edition: "full-release".into(),
        }
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct Progress {
    #[serde(default, deserialize_with = "read_schema")]
    schema: u32,
    #[serde(default)]
    pub tasks_locked: bool,
    #[serde(default, skip_serializing_if = "Observations::is_empty")]
    pub observed_rewards: Observations,
    #[serde(default)]
    pub routes: Vec<RouteProgress>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub unresolved: BTreeSet<Unresolved>,
    #[serde(flatten, skip_serializing)]
    legacy: RouteState,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct RouteProgress {
    pub route: RouteIdentity,
    #[serde(flatten)]
    pub state: RouteState,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct RouteState {
    #[serde(default)]
    pub area: String,
    #[serde(default = "follow_by_default")]
    pub follow: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub completed: BTreeMap<String, BTreeSet<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sessions: BTreeMap<String, SessionProgress>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub starts: BTreeMap<String, Start>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detour: Option<Detour>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cleanup_returns: BTreeMap<String, CleanupReturn>,
}

impl Default for RouteState {
    fn default() -> Self {
        Self {
            area: String::new(),
            follow: true,
            completed: BTreeMap::new(),
            sessions: BTreeMap::new(),
            starts: BTreeMap::new(),
            detour: None,
            cleanup_returns: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub struct CleanupReturn {
    pub area: String,
    pub follow: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detour: Option<Detour>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Detour {
    Pinned { area: String, follow: bool },
    Returning { area: String },
}

impl Detour {
    pub fn area(&self) -> &str {
        match self {
            Self::Pinned { area, .. } | Self::Returning { area } => area,
        }
    }

    pub fn move_to(&mut self, page: String) {
        match self {
            Self::Pinned { area, .. } | Self::Returning { area } => *area = page,
        }
    }
}

fn follow_by_default() -> bool {
    true
}

fn read_schema<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let schema = u32::deserialize(deserializer)?;
    if schema > SAVE_SCHEMA {
        return Err(de::Error::custom(format!(
            "Campaign progress format {schema} requires a newer overlay"
        )));
    }
    Ok(schema)
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct SessionProgress {
    #[serde(default)]
    pub area: String,
    #[serde(default)]
    pub recent: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_to: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SavedEntry {
    GuidePage,
    SessionPage,
    CheckedObjective,
    RecentObjective,
    DetourPage,
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Unresolved {
    pub route: Option<RouteIdentity>,
    pub character: Option<String>,
    pub kind: SavedEntry,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recent_index: Option<usize>,
}

#[derive(Deserialize)]
struct HistoricalPage {
    page: String,
    areas: Vec<String>,
    objectives: BTreeMap<String, String>,
}

impl Progress {
    pub fn current() -> Self {
        Self {
            schema: SAVE_SCHEMA,
            ..Self::default()
        }
    }

    pub fn upgrade(&mut self) -> bool {
        if self.schema == SAVE_SCHEMA {
            return false;
        }
        if std::mem::replace(&mut self.schema, SAVE_SCHEMA) != 0 {
            return true;
        }
        let legacy = std::mem::take(&mut self.legacy);
        let history: Vec<HistoricalPage> =
            serde_json::from_str(LEGACY_KEYS).expect("invalid bundled v0.1.0 key map");
        let areas = history
            .iter()
            .flat_map(|page| page.areas.iter().map(|area| (area.as_str(), &page.page)))
            .collect::<BTreeMap<_, _>>();
        // v0.1.0 always used the first alias as the objective's key prefix.
        let objectives = history
            .iter()
            .flat_map(|page| {
                page.objectives
                    .iter()
                    .map(|(text, id)| (format!("{}:{text}", page.areas[0]), id))
            })
            .collect::<BTreeMap<_, _>>();
        let unresolved = &mut self.unresolved;
        let mut resolve =
            |character: Option<&str>, kind: SavedEntry, value: String, recent_index| {
                if value.is_empty() {
                    return None;
                }
                let known = match kind {
                    SavedEntry::GuidePage | SavedEntry::SessionPage | SavedEntry::DetourPage => {
                        areas.get(value.to_ascii_lowercase().as_str())
                    }
                    SavedEntry::CheckedObjective | SavedEntry::RecentObjective => {
                        objectives.get(&value)
                    }
                };
                if let Some(id) = known {
                    return Some((*id).clone());
                }
                unresolved.insert(Unresolved {
                    route: None,
                    character: character.map(str::to_owned),
                    kind,
                    value,
                    recent_index,
                });
                None
            };
        let mut state = RouteState {
            area: resolve(None, SavedEntry::GuidePage, legacy.area, None).unwrap_or_default(),
            follow: legacy.follow,
            detour: legacy.detour.map(|mut detour| {
                if let Some(page) = areas.get(detour.area().to_ascii_lowercase().as_str()) {
                    detour.move_to((*page).clone());
                }
                detour
            }),
            ..RouteState::default()
        };
        for (character, checked) in legacy.completed {
            let checked = checked
                .into_iter()
                .filter_map(|key| {
                    resolve(Some(&character), SavedEntry::CheckedObjective, key, None)
                })
                .collect();
            state.completed.insert(character, checked);
        }
        for (character, session) in legacy.sessions {
            let area = resolve(
                Some(&character),
                SavedEntry::SessionPage,
                session.area,
                None,
            )
            .unwrap_or_default();
            let recent = session
                .recent
                .into_iter()
                .enumerate()
                .filter_map(|(index, key)| {
                    resolve(
                        Some(&character),
                        SavedEntry::RecentObjective,
                        key,
                        Some(index),
                    )
                })
                .collect();
            state.sessions.insert(
                character,
                SessionProgress {
                    area,
                    recent,
                    ..SessionProgress::default()
                },
            );
        }
        self.routes.push(RouteProgress {
            route: RouteIdentity::bundled(),
            state,
        });
        true
    }

    pub fn route_state(&self, identity: &RouteIdentity) -> Option<&RouteState> {
        self.routes
            .iter()
            .find(|route| &route.route == identity)
            .map(|route| &route.state)
    }

    pub fn route_state_mut(&mut self, identity: &RouteIdentity) -> &mut RouteState {
        let index = self
            .routes
            .iter()
            .position(|route| &route.route == identity)
            .unwrap_or_else(|| {
                self.routes.push(RouteProgress {
                    route: identity.clone(),
                    state: RouteState::default(),
                });
                self.routes.len() - 1
            });
        &mut self.routes[index].state
    }
}
