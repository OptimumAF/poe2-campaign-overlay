use std::fmt::Write;

use crate::{
    item_decision,
    item_inspection::{AffixSide, ItemSnapshot, ModifierKind, explicit_header},
};

pub const SIMULATOR: &str = "https://www.craftofexile.com/?game=poe2";
const BASES: [&str; 3] = ["Crude Bow", "Protector Bow", "Tribal Bow"];
const PATCH: &str = "PoE 2 Early Access 0.5.5";
const COPY_AGAIN: &str = "Enable Advanced Mod Descriptions in PoE 2, hover the item, press Ctrl+Alt+C, then paste again.";

// Ordinary bow mod families and minimum item levels, strongest tier first.
// Cross-checked against ExileDB's 0.5.5 table and PoE2DB's Bows table.
const PHYSICAL: [(&str, u16); 8] = [
    ("Merciless", 82),
    ("Tyrannical", 75),
    ("Cruel", 60),
    ("Bloodthirsty", 46),
    ("Vicious", 33),
    ("Wicked", 16),
    ("Serrated", 8),
    ("Heavy", 1),
];
const FLAT: [(&str, u16); 9] = [
    ("Flaring", 75),
    ("Tempered", 65),
    ("Razor-sharp", 60),
    ("Annealed", 54),
    ("Gleaming", 46),
    ("Honed", 33),
    ("Polished", 16),
    ("Burnished", 8),
    ("Glinting", 1),
];
const SPEED: [(&str, u16); 5] = [
    ("of Acclaim", 37),
    ("of Renown", 30),
    ("of Mastery", 22),
    ("of Ease", 11),
    ("of Skill", 1),
];
const HYBRID: [&str; 8] = [
    "Dictator's",
    "Emperor's",
    "Conqueror's",
    "Champion's",
    "Mercenary's",
    "Reaver's",
    "Journeyman's",
    "Squire's",
];

const MATERIALS: [(&str, u16); 3] = [
    ("Exalted Orb", 1),
    ("Greater Exalted Orb", 35),
    ("Perfect Exalted Orb", 50),
];

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Target {
    Physical,
    Flat,
    Speed,
}

impl Target {
    pub const ALL: [Self; 3] = [Self::Physical, Self::Flat, Self::Speed];

    pub fn label(self) -> &'static str {
        match self {
            Self::Physical => "Increased physical damage",
            Self::Flat => "Added physical damage",
            Self::Speed => "Increased attack speed",
        }
    }

    pub fn tiers(self) -> &'static [(&'static str, u16)] {
        match self {
            Self::Physical => &PHYSICAL,
            Self::Flat => &FLAT,
            Self::Speed => &SPEED,
        }
    }

    fn side(self) -> AffixSide {
        match self {
            Self::Physical | Self::Flat => AffixSide::Prefix,
            Self::Speed => AffixSide::Suffix,
        }
    }

    fn side_label(self) -> &'static str {
        match self.side() {
            AffixSide::Prefix => "prefix",
            AffixSide::Suffix => "suffix",
        }
    }

    fn line_matches(self, line: &str) -> bool {
        match self {
            Self::Physical => line.contains("% increased Physical Damage"),
            Self::Flat => line.starts_with("Adds ") && line.contains(" Physical Damage"),
            Self::Speed => line.contains("% increased Attack Speed"),
        }
    }
}

#[derive(Default)]
struct Affixes {
    prefixes: usize,
    suffixes: usize,
    ambiguous: bool,
    matching: Option<String>,
    special: bool,
    evidence: String,
}

fn read_affixes(item: &ItemSnapshot, target: Target) -> Affixes {
    let lines: Vec<_> = item.raw().lines().map(str::trim).collect();
    let line = |number: usize| lines[number - 1];
    let mut result = Affixes {
        ambiguous: item
            .unrecognized
            .iter()
            .any(|&index| !line(index).starts_with("Note: ")),
        ..Affixes::default()
    };
    for modifier in &item.modifiers {
        let header = modifier.header.map(line);
        let display = modifier
            .lines
            .iter()
            .map(|&index| line(index))
            .collect::<Vec<_>>()
            .join(" / ");
        let kind = match modifier.kind {
            ModifierKind::Explicit => {
                if let Some((side, name)) = header.and_then(explicit_header) {
                    let side_label = match side {
                        AffixSide::Prefix => {
                            result.prefixes += 1;
                            "Prefix"
                        }
                        AffixSide::Suffix => {
                            result.suffixes += 1;
                            "Suffix"
                        }
                    };
                    if header.is_some_and(|text| {
                        ["{ Desecrated ", "{ Mutated ", "{ Crafted "]
                            .iter()
                            .any(|marker| text.starts_with(marker))
                    }) {
                        result.special = true;
                    }
                    if let Some(name) = name.filter(|name| {
                        target
                            .tiers()
                            .iter()
                            .any(|(known, _)| known.eq_ignore_ascii_case(name))
                    }) && side == target.side()
                    {
                        result.matching = Some(name.to_owned());
                    } else if modifier
                        .lines
                        .iter()
                        .any(|&index| target.line_matches(line(index)))
                    {
                        // The known damage/accuracy hybrid is counted once as a
                        // prefix and belongs to a distinct group from pure % phys.
                        let verified_hybrid = target == Target::Physical
                            && side == AffixSide::Prefix
                            && name.is_some_and(|name| {
                                HYBRID.iter().any(|known| name.eq_ignore_ascii_case(known))
                            })
                            && modifier
                                .lines
                                .iter()
                                .any(|&index| line(index).contains(" to Accuracy Rating"));
                        result.ambiguous |= !verified_hybrid;
                    }
                    if let Some(name) = name {
                        let _ = writeln!(result.evidence, "{side_label} · {name} · {display}");
                        continue;
                    }
                    side_label
                } else {
                    result.ambiguous = true;
                    "Explicit line · slot unknown"
                }
            }
            ModifierKind::Implicit => "Implicit · outside affix slots",
            ModifierKind::Socket => "Socket-granted · outside affix slots",
            ModifierKind::Enchant => "Enchant · outside affix slots",
            ModifierKind::Unknown => {
                result.ambiguous = true;
                "Source unknown"
            }
        };
        let _ = writeln!(result.evidence, "{kind} · {display}");
    }
    // A rare copy with no explicit headers cannot prove zero occupied slots.
    result.ambiguous |=
        result.prefixes + result.suffixes == 0 || result.prefixes > 3 || result.suffixes > 3;
    result
}

pub fn report(
    item: Option<&ItemSnapshot>,
    target: Target,
    tier: Option<usize>,
    full_release: bool,
) -> String {
    let Some(item) = item else {
        return format!(
            "Paste an advanced item copy or select Use inspected item.\n\n{COPY_AGAIN}\n\nReviewed bases · {}",
            BASES.join(", ")
        );
    };
    let base = item
        .base
        .as_ref()
        .map_or("Base not copied", |field| &field.value);
    let item_level = item.item_level.as_ref().map(|field| field.value);
    let level = item_level.map_or_else(
        || "item level unknown".into(),
        |value| format!("item level {value}"),
    );
    let context = format!(
        "{} · {base} · {} · {level}",
        item.name.value, item.rarity.value
    );
    let next = |title: &str, text: &str| format!("{title}\n{context}\n\n{text}");
    if full_release {
        return next(
            "Full Release crafting is unverified",
            "This tool covers Early Access 0.5.5. Full Release currencies and reforging stay unavailable. Use Craft of Exile with the right patch.",
        );
    }
    if let Some(reason) = item_decision::restriction(item) {
        let recovery = if item.unidentified.is_some() {
            "Identify the item in PoE 2 and copy it again before planning a craft."
        } else {
            "The reviewed Exalted Orb actions are unavailable for this item state. Check the game’s restrictions before choosing a different action."
        };
        return next(&format!("Restricted · {reason}"), recovery);
    }
    if item.class.value != "Bows" || !BASES.contains(&base) {
        return next(
            "Outside reviewed bases",
            &format!(
                "{PATCH} covers {}. Check a different base or open Craft of Exile.",
                BASES.join(", ")
            ),
        );
    }
    if item.rarity.value != "Rare" {
        return next(
            "Ineligible · The reviewed Exalted Orbs require a rare item",
            "Use an identified rare bow or plan the rarity change on a copy in Craft of Exile.",
        );
    }
    let affixes = read_affixes(item, target);
    let requested = tier.and_then(|index| target.tiers().get(index)).copied();
    let chosen = tier.map_or_else(|| "Any tier".into(), |index| format!("T{}", index + 1));
    let target_line = format!("{} · {chosen} · {}", target.label(), target.side_label());
    let count = if target.side() == AffixSide::Prefix {
        affixes.prefixes
    } else {
        affixes.suffixes
    };
    let (headline, next_step) = if let Some(name) = &affixes.matching {
        (
            format!("Blocked · {name} already occupies this modifier group"),
            "Keep the existing modifier or model a replacement in Craft of Exile. An Exalted Orb adds an affix and will leave this group occupied.",
        )
    } else if affixes.ambiguous || affixes.special || item_level.is_none() {
        (
            String::from("Evidence incomplete · Eligibility is unknown"),
            "Check for grouped Prefix and Suffix headers, the exact name of any overlapping or hybrid modifier, and the item level. Special craft modifiers need their own game rules.",
        )
    } else if count == 3 {
        (
            format!("Blocked · No open {} slot", target.side_label()),
            "Review whether to keep the item or simulate freeing that slot in Craft of Exile.",
        )
    } else if let (Some((name, minimum)), Some(level)) = (requested, item_level)
        && level < minimum
    {
        (
            format!("Blocked · {name} needs item level {minimum}"),
            "Try a lower target tier or an item with a higher item level. An orb cannot raise the item's level.",
        )
    } else {
        (
            format!(
                "Eligible to roll · Open {} and free modifier group",
                target.side_label()
            ),
            "Try the eligible orb on a copy in Craft of Exile first. The orb can roll other modifiers and, if both sides have room, can add to either side.",
        )
    };

    let mut output = format!("{headline}\n{context}\n{target_line}\n\n");
    if affixes.ambiguous {
        let _ = writeln!(
            output,
            "Slots unknown · Detected {} prefix and {} suffix headers.\n{COPY_AGAIN}",
            affixes.prefixes, affixes.suffixes
        );
    } else {
        let _ = writeln!(
            output,
            "Slots · {}/3 prefixes · {}/3 suffixes",
            affixes.prefixes, affixes.suffixes
        );
    }
    if item_level.is_none() {
        let _ = writeln!(output, "Item level missing · {COPY_AGAIN}");
    }
    if let Some(level) = item_level {
        if let Some((rank, (name, minimum))) = target
            .tiers()
            .iter()
            .enumerate()
            .find(|(_, (_, minimum))| *minimum <= level)
        {
            let _ = writeln!(
                output,
                "Best tier by level · T{} {name} (ilvl {minimum}+)",
                rank + 1
            );
        }
        output.push_str("\nMaterial compatibility · Plain use with no active Omen\n");
        for (orb, floor) in MATERIALS {
            let reason = if affixes.matching.is_some() {
                "Blocked by the existing modifier group"
            } else if affixes.ambiguous || affixes.special {
                "Check advanced details before choosing an orb"
            } else if count == 3 {
                "The target side has no open slot"
            } else if target
                .tiers()
                .iter()
                .enumerate()
                .any(|(index, (_, required))| {
                    tier.is_none_or(|selected| selected == index)
                        && (floor..=level).contains(required)
                })
            {
                "Can roll the target within the reviewed pool"
            } else {
                "No selected tier meets both the item level and the orb floor"
            };
            let _ = writeln!(output, "  {orb} · {reason} · min. modifier level {floor}");
        }
    }
    let breakpoints = target
        .tiers()
        .iter()
        .enumerate()
        .map(|(rank, (_, level))| format!("T{} {level}+", rank + 1))
        .collect::<Vec<_>>()
        .join(" · ");
    let _ = writeln!(
        output,
        "\nTier breakpoints by item level · {breakpoints}\n\nNext step · {next_step}"
    );
    if !affixes.evidence.is_empty() {
        let _ = writeln!(
            output,
            "\nCopied affix evidence\n{}",
            affixes.evidence.trim_end()
        );
    }
    output.push_str("\nLocal weapon stats shown in the item summary include other effects. Slot counts use copied explicit headers only. Each recognized hybrid header occupies one slot.\n");
    let _ = writeln!(
        output,
        "\n{PATCH} · ExileDB and PoE2DB bow tiers · PoE 2 Wiki slot limits and Exalted Orb rules\nReviewed range · These three bow bases, the listed natural tiers and plain exaltation.",
    );
    output
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub const HYBRID_BOW: &str = "Item Class: Bows\nRarity: Rare\nFixture Dusk\nTribal Bow\n--------\nPhysical Damage: 50-80 (augmented)\nAttacks per Second: 1.6 (augmented)\n--------\nSockets: S\n--------\nItem Level: 82\n--------\n{ Implicit Modifier }\n50% increased Physical Damage\n--------\n10% increased Attack Speed (rune)\n--------\n{ Prefix modifier \"Dictator's\" (Tier: 1) — Damage, Physical }\n76(75-79)% increased Physical Damage\n+181(175-200) to Accuracy Rating\n{ Suffix Modifier \"of the Lynx\" (Tier: 7) — Attribute }\n+10 to Dexterity";

    fn evaluate(raw: &str, target: Target, tier: Option<usize>, full: bool) -> String {
        let item = ItemSnapshot::parse(raw).unwrap();
        report(Some(&item), target, tier, full)
    }

    #[test]
    fn an_open_prefix_excludes_socket_and_implicit_and_counts_a_hybrid_once() {
        let report = evaluate(HYBRID_BOW, Target::Physical, Some(0), false);
        assert!(report.starts_with("Eligible to roll · Open prefix"));
        assert!(report.contains("Slots · 1/3 prefixes · 1/3 suffixes"));
        assert!(report.contains("T1 Merciless (ilvl 82+)"));
        assert!(report.contains("Socket-granted · outside affix slots"));
        assert!(report.contains("Implicit · outside affix slots"));
        assert!(report.contains("Perfect Exalted Orb · Can roll"));
        assert!(report.contains("PoE 2 Early Access 0.5.5"));
    }

    #[test]
    fn a_pure_existing_group_or_a_full_target_side_blocks_exaltation() {
        let existing = format!(
            "{HYBRID_BOW}\n{{ Fractured Prefix Modifier \"Cruel\" (Tier: 3) }}\n141% increased Physical Damage"
        );
        let result = evaluate(&existing, Target::Physical, Some(0), false);
        assert!(result.starts_with("Blocked · Cruel already occupies this modifier group"));
        assert!(result.contains("Blocked by the existing modifier group"));
        let full = format!(
            "{HYBRID_BOW}\n{{ Prefix Modifier \"Flaming\" (Tier: 6) }}\nAdds 20 to 33 Fire Damage\n{{ Prefix Modifier \"Freezing\" (Tier: 3) }}\nAdds 40 to 66 Cold Damage"
        );
        let result = evaluate(&full, Target::Physical, None, false);
        assert!(result.starts_with("Blocked · No open prefix slot"));
        assert!(result.contains("Slots · 3/3 prefixes · 1/3 suffixes"));
    }

    #[test]
    fn target_tier_respects_both_the_item_level_and_the_currency_floor() {
        let lower = HYBRID_BOW.replace("Item Level: 82", "Item Level: 81");
        let result = evaluate(&lower, Target::Physical, Some(0), false);
        assert!(result.starts_with("Blocked · Merciless needs item level 82"));
        assert!(result.contains("Best tier by level · T2 Tyrannical (ilvl 75+)"));
        let result = evaluate(HYBRID_BOW, Target::Speed, Some(0), false);
        assert!(result.starts_with("Eligible to roll · Open suffix"));
        assert!(result.contains("Greater Exalted Orb · Can roll"));
        assert!(result.contains("Perfect Exalted Orb · No selected tier"));
        let result = evaluate(HYBRID_BOW, Target::Flat, Some(0), false);
        assert!(result.contains("T1 Flaring (ilvl 75+)"));
    }

    #[test]
    fn incomplete_or_special_inputs_withhold_eligibility_and_name_the_missing_evidence() {
        let plain = "Item Class: Bows\nRarity: Rare\nFixture Dusk\nTribal Bow\n--------\nItem Level: 82\n--------\n76% increased Physical Damage\n+181 to Accuracy Rating";
        for raw in [
            plain.to_owned(),
            HYBRID_BOW.replace("Dictator's", "Fixture unknown hybrid"),
            HYBRID_BOW.replace("{ Prefix modifier", "{ Desecrated Prefix modifier"),
        ] {
            let result = evaluate(&raw, Target::Physical, None, false);
            assert!(result.starts_with("Evidence incomplete"), "{result}");
            assert!(!result.contains("Can roll the target"));
        }
        assert!(evaluate(plain, Target::Physical, None, false).contains("Ctrl+Alt+C"));
        assert!(
            evaluate(
                &format!("{HYBRID_BOW}\n--------\nCorrupted"),
                Target::Physical,
                None,
                false
            )
            .starts_with("Restricted · Corrupted item")
        );
        assert!(
            evaluate(HYBRID_BOW, Target::Physical, None, true)
                .starts_with("Full Release crafting is unverified")
        );
        let unexpected_base = HYBRID_BOW.replace("Tribal Bow", "Fixture Unverified Bow");
        assert!(
            evaluate(&unexpected_base, Target::Physical, None, false)
                .starts_with("Outside reviewed bases")
        );
    }
}
