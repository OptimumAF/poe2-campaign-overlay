use std::{collections::BTreeMap, fmt::Write, io, path::Path, ptr::null};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};

use crate::{build::Build, reward_log::Observations, storage};

pub const REASON_LIMIT: usize = 110;

pub struct Quest {
    pub id: &'static str,
    pub name: &'static str,
    pub location: &'static str,
    zones: &'static [&'static str],
    pub options: &'static [RewardChoice],
    final_choice: bool,
}

pub struct RewardChoice {
    pub id: &'static str,
    pub title: &'static str,
    pub reason: &'static str,
}

const fn choice(id: &'static str, title: &'static str, reason: &'static str) -> RewardChoice {
    RewardChoice { id, title, reason }
}

// Permanent campaign choices in the bundled Early Access route.
pub const QUESTS: &[Quest] = &[
    Quest {
        id: "ancient-vows",
        name: "Ancient Vows",
        location: "Act 2 · Valley of the Titans",
        zones: &["g2_6"],
        options: &[
            choice(
                "charges",
                "30% increased Charm Charges gained",
                "Refill your charms more often.",
            ),
            choice(
                "duration",
                "30% increased Charm Effect Duration",
                "Keep charm effects active longer.",
            ),
        ],
        final_choice: false,
    },
    Quest {
        id: "venom-draught",
        name: "Venom Draught",
        location: "Act 3 · Venom Crypts and Servi in town",
        zones: &["g3_4", "g3_town"],
        options: &[
            choice(
                "stun",
                "25% increased Stun Threshold",
                "Improve resistance to stuns.",
            ),
            choice(
                "ailments",
                "30% increased Elemental Ailment Threshold",
                "Make elemental ailments harder to inflict.",
            ),
            choice(
                "mana",
                "25% increased Mana Regeneration Rate",
                "Sustain skills that spend mana.",
            ),
        ],
        final_choice: true,
    },
    Quest {
        id: "tribal-medicine",
        name: "Tribal Medicine",
        location: "Act 4 · Whakapanu Island and Kaimana in Ngakanu",
        zones: &["g4_3_1", "g4_11_1a", "g4_11_1b"],
        options: &[
            choice(
                "kaom",
                "Kaom’s Lesson · 30% increased Armour, Evasion and Energy Shield",
                "Scale armour, evasion, and energy shield.",
            ),
            choice(
                "rakiata",
                "Rakiata’s Lesson · mixed defences",
                "Apply 15% of armour to elemental damage and gain deflection and faster energy shield recharge.",
            ),
        ],
        final_choice: true,
    },
    Quest {
        id: "tawhoa",
        name: "Tawhoa’s Tattoo",
        location: "Act 4 · Halls of the Dead",
        zones: &["g4_4_2"],
        options: &[
            choice(
                "dexterity",
                "+5 Dexterity",
                "Meet Dexterity requirements for skills or gear.",
            ),
            choice(
                "lightning",
                "+5% Lightning Resistance",
                "Help reach the lightning resistance cap.",
            ),
        ],
        final_choice: true,
    },
    Quest {
        id: "tasalio",
        name: "Tasalio’s Tattoo",
        location: "Act 4 · Halls of the Dead",
        zones: &["g4_4_2"],
        options: &[
            choice(
                "intelligence",
                "+5 Intelligence",
                "Meet Intelligence requirements for skills or gear.",
            ),
            choice(
                "cold",
                "+5% Cold Resistance",
                "Help reach the cold resistance cap.",
            ),
        ],
        final_choice: true,
    },
    Quest {
        id: "ngamahu",
        name: "Ngamahu’s Tattoo",
        location: "Act 4 · Halls of the Dead",
        zones: &["g4_4_2"],
        options: &[
            choice(
                "strength",
                "+5 Strength",
                "Meet Strength requirements for skills or gear.",
            ),
            choice(
                "fire",
                "+5% Fire Resistance",
                "Help reach the fire resistance cap.",
            ),
        ],
        final_choice: true,
    },
    Quest {
        id: "justice",
        name: "Goddess of Justice",
        location: "Act 4 · Abandoned Prison chapel",
        zones: &["g4_5_1"],
        options: &[
            choice(
                "life",
                "30% increased Life Recovery from Flasks",
                "Recover more life from each flask use.",
            ),
            choice(
                "mana",
                "30% increased Mana Recovery from Flasks",
                "Recover more mana from each flask use.",
            ),
        ],
        final_choice: false,
    },
    Quest {
        id: "seven-pillars",
        name: "The Seven Pillars",
        location: "Early Access Interlude · Qimah",
        zones: &["p2_6"],
        options: &[
            choice(
                "attributes",
                "+5 to all Attributes",
                "Meet several skill or gear requirements.",
            ),
            choice(
                "defences",
                "15% increased Global Defences",
                "Scale armour, evasion, and energy shield.",
            ),
            choice(
                "presence",
                "20% increased Presence Area of Effect",
                "Reach farther with effects that use Presence.",
            ),
            choice(
                "cooldowns",
                "12% increased Cooldown Recovery Rate",
                "Reuse skills with cooldowns sooner.",
            ),
            choice(
                "movement",
                "3% increased Movement Speed",
                "Move faster while clearing and backtracking.",
            ),
            choice(
                "resistances",
                "+5% to all Elemental Resistances",
                "Close gaps in several elemental resistances.",
            ),
            choice(
                "experience",
                "5% increased Experience Gain",
                "Gain experience faster at the cost of the other pillar stats.",
            ),
        ],
        final_choice: false,
    },
];

#[derive(Clone, Deserialize, Serialize)]
pub struct Selection {
    pub choice: String,
    pub reason: String,
}

#[derive(Default, Deserialize, Serialize)]
pub struct QuestPlans(BTreeMap<String, BTreeMap<String, Selection>>);

#[derive(Debug, PartialEq, Eq)]
pub struct Reminder {
    pub title: String,
    pub reason: String,
}

pub fn build_key(build: &Build) -> io::Result<String> {
    // The Build schema uses ordered values, so identical imports share a key.
    let bytes = serde_json::to_vec(build)?;
    let length = u32::try_from(bytes.len()).map_err(io::Error::other)?;
    let mut digest = [0; 32];
    let result = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            null(),
            0,
            bytes.as_ptr(),
            length,
            digest.as_mut_ptr(),
            digest.len() as u32,
        )
    };
    if result < 0 {
        return Err(io::Error::other(format!(
            "Could not identify the linked build ({result:#x})."
        )));
    }
    let mut key = String::from("v1-");
    for byte in digest {
        write!(key, "{byte:02x}").expect("a string can hold hexadecimal digits");
    }
    Ok(key)
}

impl QuestPlans {
    pub fn load(state_folder: &Path) -> io::Result<Self> {
        Ok(storage::read(&state_folder.join("quest-choices.json"))?.unwrap_or_default())
    }

    pub fn save(&self, state_folder: &Path) -> io::Result<()> {
        storage::write(&state_folder.join("quest-choices.json"), self)
    }

    pub fn selection(&self, build: &str, quest: &Quest) -> Option<&Selection> {
        self.0.get(build)?.get(quest.id)
    }

    pub fn set(&mut self, build: &str, quest: &Quest, option: Option<&RewardChoice>, reason: &str) {
        if let Some(option) = option {
            let selection = Selection {
                choice: option.id.to_owned(),
                reason: reason
                    .trim()
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(REASON_LIMIT)
                    .collect(),
            };
            self.0
                .entry(build.to_owned())
                .or_default()
                .insert(quest.id.to_owned(), selection);
        } else if let Some(plan) = self.0.get_mut(build) {
            plan.remove(quest.id);
            if plan.is_empty() {
                self.0.remove(build);
            }
        }
    }

    pub fn reminders(
        &self,
        build: &str,
        zone: &str,
        character: Option<&str>,
        observed: &Observations,
    ) -> Vec<Reminder> {
        let confirmed = character.and_then(|name| observed.get(&name.to_lowercase()));
        QUESTS
            .iter()
            .filter(|quest| {
                quest
                    .zones
                    .iter()
                    .any(|candidate| candidate.eq_ignore_ascii_case(zone))
                    && !(quest.final_choice
                        && confirmed.is_some_and(|record| record.claimed.contains(quest.id)))
            })
            .filter_map(|quest| {
                let selection = self.selection(build, quest)?;
                let option = quest
                    .options
                    .iter()
                    .find(|option| option.id == selection.choice)?;
                let reason = if selection.reason.is_empty() {
                    option.reason
                } else {
                    &selection.reason
                };
                Some(Reminder {
                    title: format!("{} · {}", quest.name, option.title),
                    reason: reason.to_owned(),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn saves_separate_choices_for_distinct_builds_and_matches_the_actual_zone() -> io::Result<()> {
        let build = |node| Build {
            name: "Same visible name".into(),
            skills: Vec::new(),
            planner: json!({"nodes": [node]}),
            tree_version: None,
        };
        let ranger = build_key(&build(11))?;
        let monk = build_key(&build(12))?;
        assert_ne!(ranger, monk);
        assert_eq!(ranger, build_key(&build(11))?);
        let mut plans = QuestPlans::default();
        let vows = &QUESTS[0];
        let venom = &QUESTS[1];
        plans.set(
            &ranger,
            vows,
            Some(&vows.options[0]),
            "More frequent defensive charms",
        );
        plans.set(&monk, vows, Some(&vows.options[1]), "");
        plans.set(&ranger, venom, Some(&venom.options[1]), "");
        let stored = serde_json::to_vec(&plans)?;
        let mut plans: QuestPlans = serde_json::from_slice(&stored)?;
        let mut observed = Observations::default();
        observed.record(
            "Fixture_Ranger",
            "25% increased Mana Regeneration Rate.",
            Some("G3_town"),
        );
        assert!(plans.reminders(&ranger, "G1_2", None, &observed).is_empty());
        assert_eq!(
            plans.reminders(&ranger, "G2_6", None, &observed)[0].reason,
            "More frequent defensive charms"
        );
        assert_eq!(
            plans.reminders(&monk, "g2_6", None, &observed)[0].reason,
            vows.options[1].reason
        );
        assert!(
            plans
                .reminders(&ranger, "G3_town", Some("Fixture_Ranger"), &observed)
                .is_empty()
        );
        assert_eq!(
            plans
                .reminders(&ranger, "G3_4", Some("Fixture_Monk"), &observed)
                .len(),
            1
        );
        plans.set(&ranger, vows, None, "");
        assert!(plans.reminders(&ranger, "G2_6", None, &observed).is_empty());
        Ok(())
    }
}
