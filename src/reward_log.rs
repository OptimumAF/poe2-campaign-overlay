use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

pub use crate::reward_catalog::BEIRA_EFFECT;
use crate::reward_catalog::{self, Reward};

pub fn effect(text: &str) -> Option<&'static str> {
    reward_catalog::all()
        .flat_map(Reward::receipts)
        .find(|effect| *effect == text)
}

fn identify(effect: &str, area: Option<&str>) -> Option<&'static Reward> {
    let area = area?;
    if area.to_ascii_lowercase().starts_with("c_") {
        return None;
    }
    let mut matches = reward_catalog::all().filter(|reward| {
        reward.receipts().any(|receipt| receipt == effect)
            && (reward.areas.is_empty()
                || reward
                    .areas
                    .iter()
                    .any(|source| source.eq_ignore_ascii_case(area)))
    });
    let reward = matches.next()?;
    matches.next().is_none().then_some(reward)
}
#[derive(Clone, Default, Deserialize, PartialEq, Eq, Serialize)]
pub struct Observations(BTreeMap<String, CharacterRewards>);

#[derive(Clone, Deserialize, PartialEq, Eq, Serialize)]
pub struct CharacterRewards {
    pub name: String,
    pub claimed: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    benefits: BTreeMap<String, BTreeSet<String>>,
}

impl Observations {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn record(&mut self, character: &str, effect: &str, area: Option<&str>) -> bool {
        let Some(reward) = identify(effect, area) else {
            return false;
        };
        let character =
            self.0
                .entry(character.to_lowercase())
                .or_insert_with(|| CharacterRewards {
                    name: character.to_owned(),
                    claimed: BTreeSet::new(),
                    benefits: BTreeMap::new(),
                });
        let mut changed = character.claimed.insert(reward.id.to_owned());
        if let Some(choice) = reward
            .choices
            .iter()
            .find(|choice| choice.receipt == effect)
        {
            changed |= character
                .benefits
                .entry(reward.id.to_owned())
                .or_default()
                .insert(choice.id.to_owned());
        }
        changed
    }

    pub fn benefit(&self, key: &str, reward: &str) -> Option<&str> {
        let choices = self.get(key)?.benefits.get(reward)?;
        if choices.len() == 1 {
            choices.first().map(String::as_str)
        } else {
            None
        }
    }
    pub fn merge(&mut self, other: Self) -> bool {
        let mut changed = false;
        for (key, incoming) in other.0 {
            let target = self.0.entry(key).or_insert_with(|| CharacterRewards {
                name: incoming.name,
                claimed: BTreeSet::new(),
                benefits: BTreeMap::new(),
            });
            let previous = target.claimed.len();
            target.claimed.extend(incoming.claimed);
            changed |= previous != target.claimed.len();
            for (id, choices) in incoming.benefits {
                let known = target.benefits.entry(id).or_default();
                let previous = known.len();
                known.extend(choices);
                changed |= previous != known.len();
            }
        }
        changed
    }

    pub fn get(&self, key: &str) -> Option<&CharacterRewards> {
        self.0.get(key)
    }

    pub fn characters(&self) -> impl Iterator<Item = (&str, &CharacterRewards)> {
        self.0
            .iter()
            .filter(|(key, _)| !key.is_empty())
            .map(|(key, value)| (key.as_str(), value))
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "source", content = "value", rename_all = "snake_case")]
pub enum ChoiceOverride {
    Unknown,
    Selected(String),
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
struct ManualDecision {
    checked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    choice: Option<ChoiceOverride>,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
struct ManualCharacter {
    name: String,
    rewards: BTreeMap<String, ManualDecision>,
}

#[derive(Clone, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ManualRewards(BTreeMap<String, ManualCharacter>);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClaimSource {
    Log,
    Manual,
}

impl ClaimSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Log => "Detected",
            Self::Manual => "Recorded",
        }
    }
}

pub struct Confirmation<'a> {
    pub source: ClaimSource,
    pub benefit: Option<&'a str>,
    pub manual_choice: bool,
}

impl ManualRewards {
    pub fn names(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0
            .iter()
            .map(|(key, record)| (key.as_str(), record.name.as_str()))
    }

    pub fn set(
        &mut self,
        character: &str,
        reward: &str,
        checked: bool,
        choice: Option<ChoiceOverride>,
    ) {
        self.0
            .entry(character.to_lowercase())
            .or_insert_with(|| ManualCharacter {
                name: character.to_owned(),
                rewards: BTreeMap::new(),
            })
            .rewards
            .insert(reward.to_owned(), ManualDecision { checked, choice });
    }

    pub fn add_legacy(&mut self, character: &str, reward: &str) {
        self.0
            .entry(character.to_lowercase())
            .or_insert_with(|| ManualCharacter {
                name: character.to_owned(),
                rewards: BTreeMap::new(),
            })
            .rewards
            .entry(reward.to_owned())
            .or_insert(ManualDecision {
                checked: true,
                choice: None,
            });
    }

    pub fn choice(&self, key: &str, reward: &str) -> Option<&ChoiceOverride> {
        self.decision(key, reward)?.choice.as_ref()
    }

    pub fn checked(&self, key: &str, reward: &str) -> bool {
        self.decision(key, reward)
            .is_some_and(|decision| decision.checked)
    }

    fn decision(&self, key: &str, reward: &str) -> Option<&ManualDecision> {
        self.0.get(key)?.rewards.get(reward)
    }

    pub fn confirmation<'a>(
        &'a self,
        observed: &'a Observations,
        key: &str,
        reward: &str,
        legacy_check: bool,
    ) -> Option<Confirmation<'a>> {
        let decision = self.decision(key, reward);
        let detected = observed
            .get(key)
            .is_some_and(|character| character.claimed.contains(reward));
        let source = if detected {
            ClaimSource::Log
        } else if decision.map_or(legacy_check, |decision| decision.checked) {
            ClaimSource::Manual
        } else {
            return None;
        };
        let choice = self.choice(key, reward);
        let benefit = match choice {
            Some(ChoiceOverride::Unknown) => None,
            Some(ChoiceOverride::Selected(id)) => Some(id.as_str()),
            None => observed.benefit(key, reward),
        };
        Some(Confirmation {
            source,
            benefit,
            manual_choice: choice.is_some(),
        })
    }
}
