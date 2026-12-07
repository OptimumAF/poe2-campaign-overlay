use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

pub const BEIRA_EFFECT: &str = "+10% to [Resistances|Cold Resistance].";
const LIGHTNING: &str = "+10% to [Resistances|Lightning Resistance].";
const SPIRIT: &str = "+30 to [Spirit|Spirit].";
const BOOK: &str = "2 Weapon Set Passive Skill Points.";

struct Rule {
    id: &'static str,
    areas: &'static [&'static str],
    effects: &'static [&'static str],
}

const fn rule(
    id: &'static str,
    areas: &'static [&'static str],
    effects: &'static [&'static str],
) -> Rule {
    Rule { id, areas, effects }
}

// Shared effects need a source area. The passive-point receipt carries no item name,
// so a generic book used in town cannot establish which quest granted it.
const RULES: &[Rule] = &[
    rule("beira", &[], &[BEIRA_EFFECT]),
    rule("crowbell", &["G1_11"], &[BOOK]),
    rule("gembloom", &["G1_12"], &[SPIRIT]),
    rule("candlemass", &[], &["+20 to maximum Life."]),
    rule("kabala", &["G2_4_1"], &[BOOK]),
    rule(
        "ancient-vows",
        &["G2_6"],
        &[
            "+1 [Charm] Slot.",
            "30% increased [Charm] Charges gained.",
            "30% increased [Charm] Effect Duration.",
        ],
    ),
    rule("garukhan", &["G2_9_2"], &[LIGHTNING]),
    rule("silverfist", &["G3_3"], &[BOOK]),
    rule(
        "venom-draught",
        &[],
        &[
            "25% increased [StunThreshold|Stun Threshold].",
            "30% increased [AilmentThreshold|Elemental Ailment Threshold].",
            "25% increased Mana Regeneration Rate.",
        ],
    ),
    rule("blackjaw", &[], &["+10% to [Resistances|Fire Resistance]."]),
    rule("gemrot", &["G3_7"], &[SPIRIT]),
    rule("sacrificial-heart", &["G3_16"], &[BOOK]),
    rule("sulphite", &["G4_1_1"], &[LIGHTNING]),
    rule("mist-tome", &["G4_2_2"], &[BOOK]),
    rule("navali-rest", &["G4_4_1"], &["5% increased maximum Mana."]),
    rule(
        "tawhoa",
        &[],
        &[
            "+5 to [Dexterity|Dexterity].",
            "+5% to [Resistances|Lightning Resistance].",
        ],
    ),
    rule(
        "tasalio",
        &[],
        &[
            "+5 to [Intelligence|Intelligence].",
            "+5% to [Resistances|Cold Resistance].",
        ],
    ),
    rule(
        "ngamahu",
        &[],
        &[
            "+5 to [Strength|Strength].",
            "+5% to [Resistances|Fire Resistance].",
        ],
    ),
    rule("hinekora-tattoo", &["G4_4_3"], &[BOOK]),
    rule(
        "justice",
        &[],
        &[
            "30% increased Life Recovery from [Flask|Flasks].",
            "30% increased Mana Recovery from [Flask|Flasks].",
        ],
    ),
    rule("warden-ledger", &["P1_5"], &[BOOK]),
    rule("molten-gift", &[], &["5% increased maximum Life."]),
    rule(
        "seven-pillars",
        &["P2_6"],
        &[
            "+5 to all [Attributes|Attributes].",
            "15% increased Global Defences.",
            "20% increased Presence Area of Effect.",
            "12% increased Cooldown Recovery Rate.",
            "3% increased Movement Speed.",
            "+5% to all Elemental Resistances.",
            "5% increased Experience Gain.",
        ],
    ),
    rule("gemcrust", &[], &["+40 to [Spirit|Spirit]."]),
];

pub fn effect(text: &str) -> Option<&'static str> {
    RULES
        .iter()
        .flat_map(|rule| rule.effects)
        .copied()
        .find(|effect| *effect == text)
}

fn identify(effect: &str, area: Option<&str>) -> Option<&'static str> {
    // Legacy Cruel areas granted some identical effects for different checklist rows.
    let area = area?;
    if area.starts_with("C_") {
        return None;
    }
    RULES
        .iter()
        .find(|rule| {
            rule.effects.contains(&effect)
                && (rule.areas.is_empty()
                    || rule
                        .areas
                        .iter()
                        .any(|source| source.eq_ignore_ascii_case(area)))
        })
        .map(|rule| rule.id)
}

#[derive(Clone, Default, Deserialize, PartialEq, Eq, Serialize)]
pub struct Observations(BTreeMap<String, CharacterRewards>);

#[derive(Clone, Deserialize, PartialEq, Eq, Serialize)]
pub struct CharacterRewards {
    pub name: String,
    pub claimed: BTreeSet<String>,
}

impl Observations {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn record(&mut self, character: &str, effect: &str, area: Option<&str>) -> bool {
        let Some(id) = identify(effect, area) else {
            return false;
        };
        self.0
            .entry(character.to_lowercase())
            .or_insert_with(|| CharacterRewards {
                name: character.to_owned(),
                claimed: BTreeSet::new(),
            })
            .claimed
            .insert(id.to_owned())
    }

    pub fn merge(&mut self, other: Self) -> bool {
        let mut changed = false;
        for (key, incoming) in other.0 {
            let target = self.0.entry(key).or_insert_with(|| CharacterRewards {
                name: incoming.name,
                claimed: BTreeSet::new(),
            });
            let previous = target.claimed.len();
            target.claimed.extend(incoming.claimed);
            changed |= previous != target.claimed.len();
        }
        changed
    }

    pub fn get(&self, key: &str) -> Option<&CharacterRewards> {
        self.0.get(key)
    }

    pub fn characters(&self) -> impl Iterator<Item = (&str, &CharacterRewards)> {
        self.0.iter().map(|(key, value)| (key.as_str(), value))
    }
}
