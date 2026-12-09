use std::{fmt::Write, sync::Arc};

use crate::item_inspection::{Inspection, ItemSnapshot, ModifierKind};

pub const SOURCES: [&str; 2] = ["Equipped gear", "Guide target"];
pub const SETS: [&str; 2] = ["Weapon set I", "Weapon set II"];
pub const SKILLS: [&str; 3] = ["Other skill", "Lightning Arrow", "Poisonburst Arrow"];
pub const SLOTS: [&str; 3] = ["Main hand", "Off hand", "Armour / jewellery"];
pub const TOTAL_LABELS: [&str; 9] = [
    "Level",
    "Str",
    "Dex",
    "Int",
    "Spirit",
    "Fire %",
    "Cold %",
    "Lightning %",
    "Chaos %",
];

const STATS: [&str; 8] = [
    "Strength",
    "Dexterity",
    "Intelligence",
    "Spirit",
    "Fire Resistance",
    "Cold Resistance",
    "Lightning Resistance",
    "Chaos Resistance",
];

#[derive(Default)]
pub struct Comparison {
    pub candidate: Inspection,
    pub sets: [[Set; 2]; 2],
}

#[derive(Default)]
pub struct Set {
    pub baseline: [Inspection; 3],
    pub offhand: Offhand,
}

#[derive(Default)]
pub enum Offhand {
    #[default]
    Unknown,
    Empty,
    Item(Arc<ItemSnapshot>),
}

pub struct Selection {
    pub set: usize,
    pub source: usize,
    pub slot: usize,
    pub skill: usize,
    pub totals: [Option<i32>; 9],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Gear<'a> {
    Bow,
    TwoHand,
    OneHand,
    Quiver,
    Offhand,
    Wearable(&'a str),
    Unsupported,
}

impl Gear<'_> {
    fn weapon(self) -> bool {
        matches!(self, Self::Bow | Self::TwoHand | Self::OneHand)
    }

    fn fits_with(self, other: Self, slot: usize) -> bool {
        self.fits(slot) && other.fits(slot) && (slot != 2 || self == other)
    }

    fn fits(self, slot: usize) -> bool {
        match slot {
            0 => self.weapon(),
            1 => matches!(self, Self::Quiver | Self::Offhand | Self::OneHand),
            _ => matches!(self, Self::Wearable(_)),
        }
    }
}

struct Item<'a> {
    source: &'a ItemSnapshot,
    lines: Vec<&'a str>,
    gear: Gear<'a>,
}

impl<'a> Item<'a> {
    fn new(source: &'a ItemSnapshot) -> Self {
        let class = source.class.value.as_str();
        let gear = match class {
            "Bows" => Gear::Bow,
            "Crossbows" | "Quarterstaves" | "Staves" | "Talismans" | "Two Hand Axes"
            | "Two Hand Maces" | "Two Hand Swords" => Gear::TwoHand,
            "Claws" | "Daggers" | "Flails" | "One Hand Axes" | "One Hand Maces"
            | "One Hand Swords" | "Sceptres" | "Spears" | "Wands" => Gear::OneHand,
            "Quivers" => Gear::Quiver,
            "Shields" | "Bucklers" | "Foci" => Gear::Offhand,
            "Amulets" | "Belts" | "Body Armours" | "Boots" | "Gloves" | "Helmets" | "Rings" => {
                Gear::Wearable(class)
            }
            _ => Gear::Unsupported,
        };
        Self {
            source,
            lines: source.raw().lines().collect(),
            gear,
        }
    }

    fn property(&self, name: &str) -> Option<&str> {
        self.source.properties.iter().find_map(|&line| {
            let (key, value) = self.lines[line - 1].trim().split_once(':')?;
            (key == name).then_some(value.trim())
        })
    }

    fn property_number(&self, name: &str) -> Option<f64> {
        number(
            self.property(name)?
                .split_whitespace()
                .next()?
                .trim_end_matches('%'),
        )
    }

    fn mods(&self) -> impl Iterator<Item = (ModifierKind, &'a str)> + '_ {
        self.source.modifiers.iter().flat_map(|modifier| {
            modifier
                .lines
                .iter()
                .map(|line| (modifier.kind, self.lines[*line - 1].trim()))
        })
    }

    fn unmodeled(&self) -> impl Iterator<Item = &'a str> + '_ {
        self.mods()
            .filter(|(kind, line)| *kind == ModifierKind::Unknown || flat(line).is_none())
            .map(|(_, line)| line)
            .chain(
                self.source
                    .unrecognized
                    .iter()
                    .map(|&line| self.lines[line - 1].trim()),
            )
    }

    fn flats(&self) -> [i32; 8] {
        let spirit = self.property_number("Spirit");
        let mut values = [0; 8];
        if let Some(value) = spirit {
            values[3] = value as i32;
        }
        for (_, line) in self
            .mods()
            .filter(|(kind, _)| *kind != ModifierKind::Unknown)
        {
            let Some((amount, name)) = flat(line) else {
                continue;
            };
            if name == "all Attributes" {
                for value in &mut values[..3] {
                    *value += amount;
                }
            } else if name == "all Elemental Resistances" {
                for value in &mut values[4..7] {
                    *value += amount;
                }
            } else if let Some(index) = STATS.iter().position(|stat| *stat == name)
                && (index != 3 || spirit.is_none())
            {
                values[index] += amount;
            }
        }
        values
    }

    fn damage(&self, name: &str) -> Option<f64> {
        match self.property(name) {
            Some(value) => average_damage(value),
            None if self.property("Physical Damage").is_some() => Some(0.0),
            None => None,
        }
    }

    fn elementary_damage(&self) -> Option<f64> {
        if let Some(value) = self.property("Elemental Damage") {
            return average_damage(value);
        }
        let mut total = 0.0;
        let mut found = false;
        for label in ["Fire Damage", "Cold Damage", "Lightning Damage"] {
            if let Some(value) = self.property(label) {
                total += average_damage(value)?;
                found = true;
            }
        }
        (found || self.property("Physical Damage").is_some()).then_some(total)
    }
}

fn number(text: &str) -> Option<f64> {
    text.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && (0.0..=10_000_000.0).contains(v))
}

fn average_damage(value: &str) -> Option<f64> {
    value.split(',').try_fold(0.0, |sum, part| {
        let range = part.split_whitespace().next()?;
        let (min, max) = range.split_once('-').or_else(|| range.split_once('–'))?;
        let (min, max) = (number(min)?, number(max)?);
        (min <= max).then_some(sum + (min + max) / 2.0)
    })
}

fn flat(text: &str) -> Option<(i32, &str)> {
    let (amount, mut name) = text.split_once(" to ")?;
    let sign = amount.as_bytes().first().copied()?;
    if !matches!(sign, b'+' | b'-') {
        return None;
    }
    let percent = amount.ends_with('%');
    let amount = amount.trim_end_matches('%');
    let amount = if let Some((value, range)) = amount.split_once('(') {
        let range = range.strip_suffix(')')?;
        let (min, max) = range.split_once('-').or_else(|| range.split_once('–'))?;
        number(min)?;
        number(max)?;
        value
    } else {
        amount
    };
    let amount = amount
        .parse::<i32>()
        .ok()
        .filter(|v| v.unsigned_abs() <= 10_000)?;
    while let Some((rest, tag)) = name.rsplit_once(" (") {
        if !matches!(
            tag,
            "augmented)"
                | "implicit)"
                | "rune)"
                | "socket)"
                | "socketed)"
                | "soul core)"
                | "talisman)"
                | "enchant)"
                | "explicit)"
                | "crafted)"
                | "fractured)"
                | "desecrated)"
                | "mutated)"
        ) {
            break;
        }
        name = rest;
    }
    let supported = if percent {
        STATS[4..].contains(&name) || name == "all Elemental Resistances"
    } else {
        STATS[..4].contains(&name) || name == "all Attributes"
    };
    supported.then_some((amount, name))
}

fn swap_offhand<'a>(
    before: &Item<'_>,
    after: &Item<'_>,
    offhand: &'a Offhand,
    slot: usize,
) -> (Option<Item<'a>>, &'static str, bool) {
    if slot != 0 {
        return (
            None,
            "Other equipped slots stay outside this preview.",
            true,
        );
    }
    match offhand {
        Offhand::Empty => (None, "Off hand is empty in this weapon set.", true),
        Offhand::Unknown
            if before.gear == after.gear && matches!(after.gear, Gear::Bow | Gear::OneHand) =>
        {
            (
                None,
                "Off hand stays in place under standard hand rules.",
                true,
            )
        }
        Offhand::Unknown => (
            None,
            "Off hand is unknown. Supply it to preview a possible removal.",
            false,
        ),
        Offhand::Item(item) => {
            let item = Item::new(item);
            let clears = match after.gear {
                Gear::Bow => item.gear != Gear::Quiver,
                Gear::TwoHand => true,
                Gear::OneHand => item.gear == Gear::Quiver,
                _ => false,
            };
            if clears {
                let identified = item.source.unidentified.is_none();
                let note = if identified {
                    "Standard hand rules remove the existing off hand."
                } else {
                    "Standard hand rules remove the unidentified off hand. Its modifiers are unknown."
                };
                (Some(item), note, identified)
            } else {
                (
                    None,
                    "Standard hand rules keep the existing off hand.",
                    true,
                )
            }
        }
    }
}

pub fn is_equipment(item: &ItemSnapshot) -> bool {
    Item::new(item).gear != Gear::Unsupported
}

pub fn candidate_slot(candidate: &ItemSnapshot, current_slot: usize) -> Option<usize> {
    let gear = Item::new(candidate).gear;
    if gear.fits(current_slot) {
        Some(current_slot)
    } else {
        (0..SLOTS.len()).find(|&slot| gear.fits(slot))
    }
}

pub fn pinnable_swap(baseline: &ItemSnapshot, candidate: &ItemSnapshot, slot: usize) -> bool {
    baseline.unidentified.is_none()
        && candidate.unidentified.is_none()
        && Item::new(baseline)
            .gear
            .fits_with(Item::new(candidate).gear, slot)
}

/// A short, same-class comparison using visible item properties. Skill
/// damage, requirements and interacting modifiers still need Compare Gear.
pub fn higher_displayed_stat(
    candidate: &ItemSnapshot,
    baseline: &ItemSnapshot,
) -> Option<(&'static str, f64, f64)> {
    if candidate.class.value != baseline.class.value
        || candidate.unidentified.is_some()
        || baseline.unidentified.is_some()
    {
        return None;
    }
    let before = Item::new(baseline);
    let after = Item::new(candidate);
    let physical_dps = |item: &Item<'_>| {
        Some(item.damage("Physical Damage")? * item.property_number("Attacks per Second")?)
    };
    if before.gear.weapon()
        && let (Some(old), Some(new)) = (physical_dps(&before), physical_dps(&after))
        && new > old
    {
        return Some(("physical weapon DPS", old, new));
    }
    for property in ["Armour", "Evasion Rating", "Energy Shield", "Block Chance"] {
        if let (Some(old), Some(new)) = (
            before.property_number(property),
            after.property_number(property),
        ) && new > old
        {
            return Some((property, old, new));
        }
    }
    None
}

pub fn valid_offhand(item: &ItemSnapshot) -> bool {
    Item::new(item).gear.fits(1)
}

pub fn totals(values: [&str; 9]) -> Result<[Option<i32>; 9], &'static str> {
    let mut totals = [None; 9];
    for (index, input) in values.into_iter().enumerate() {
        if !input.trim().is_empty() {
            let min = [1, 0, 0, 0, 0, -10_000, -10_000, -10_000, -10_000][index];
            let max = if index == 0 { 100 } else { 10_000 };
            totals[index] = Some(
                input
                    .trim()
                    .parse()
                    .ok()
                    .filter(|value| (min..=max).contains(value))
                    .ok_or(TOTAL_LABELS[index])?,
            );
        }
    }
    Ok(totals)
}

impl Comparison {
    pub fn preview(&self, selection: &Selection) -> String {
        let mut context = format!(
            "{}  ·  {}  ·  {}\n",
            SETS[selection.set], SLOTS[selection.slot], SKILLS[selection.skill]
        );
        let set = &self.sets[selection.set][selection.source];
        let baseline = set.baseline[selection.slot].current();
        let candidate = self.candidate.current();
        let baseline_label = if selection.source == 0 {
            "Player-confirmed equipped"
        } else {
            "Guide target"
        };
        for (label, item) in [
            (baseline_label, baseline.as_deref()),
            ("Hypothetical candidate", candidate.as_deref()),
        ] {
            let _ = writeln!(
                context,
                "{label}  ·  {}",
                item.map_or("Paste item", |item| item.name.value.as_str())
            );
        }
        if selection.slot == 0 {
            let _ = writeln!(
                context,
                "Off hand  ·  {}",
                match &set.offhand {
                    Offhand::Unknown => "Unknown",
                    Offhand::Empty => "Empty",
                    Offhand::Item(item) => item.name.value.as_str(),
                }
            );
        }
        let (Some(baseline), Some(candidate)) = (baseline.as_deref(), candidate.as_deref()) else {
            let next = match (baseline.is_some(), candidate.is_some()) {
                (true, _) => {
                    "Copy the proposed upgrade in PoE 2 with Ctrl+C, then select Paste candidate."
                }
                (_, true) => {
                    "Copy the baseline item in PoE 2 with Ctrl+C, then select Paste baseline."
                }
                _ => {
                    "Copy an item in PoE 2 with Ctrl+C, then select Paste baseline. Repeat with the proposed upgrade and Paste candidate."
                }
            };
            return format!("{next}\n\n{context}");
        };
        let before = Item::new(baseline);
        let after = Item::new(candidate);
        let matches_slot = before.gear.fits_with(after.gear, selection.slot);
        let identified = baseline.unidentified.is_none() && candidate.unidentified.is_none();
        let mut out = String::new();
        if !matches_slot {
            out.push_str(
                "Item-only · Both items must fit the selected slot to preview a swap.\n\n",
            );
        } else if !identified {
            out.push_str("Item-only · Identify both items to preview the swap.\n\n");
        }
        out.push_str("Copied item facts  ·  Baseline → Candidate\n");
        if before.gear.weapon() || after.gear.weapon() {
            weapon_lines(&mut out, &before, &after, selection.skill);
        }
        for label in ["Armour", "Evasion Rating", "Energy Shield", "Block Chance"] {
            let (old, new) = (before.property_number(label), after.property_number(label));
            if old.is_some() || new.is_some() {
                row(
                    &mut out,
                    label,
                    old,
                    new,
                    if label == "Block Chance" { "%" } else { "" },
                );
            }
        }
        for (label, old, new) in [
            (
                "Level required",
                &baseline.requirements.level,
                &candidate.requirements.level,
            ),
            (
                "Str required",
                &baseline.requirements.strength,
                &candidate.requirements.strength,
            ),
            (
                "Dex required",
                &baseline.requirements.dexterity,
                &candidate.requirements.dexterity,
            ),
            (
                "Int required",
                &baseline.requirements.intelligence,
                &candidate.requirements.intelligence,
            ),
        ] {
            if old.is_some() || new.is_some() {
                row(
                    &mut out,
                    label,
                    old.as_ref().map(|f| f64::from(f.value)),
                    new.as_ref().map(|f| f64::from(f.value)),
                    "",
                );
            }
        }
        if matches_slot && identified {
            swap_lines(&mut out, &before, &after, set, selection);
        }
        let _ = write!(out, "\nComparison inputs\n{context}");
        out.push_str("\nCalculation  ·  Local item comparison v1\n");
        out.push_str("Uses displayed damage, rate and crit as copied. Skill notes use Early Access mechanics. For skill damage, conversion, crit scaling, recovery, reservations, conditions and combat defenses, paste the items into a duplicate PoB2 build. Use a version that supports your patch and keep the skill, weapon set, item set and configuration consistent.\n");
        for (name, item) in [("Baseline", &before), ("Candidate", &after)] {
            list_unmodeled(&mut out, name, item);
        }
        out
    }
}

fn weapon_lines(out: &mut String, before: &Item<'_>, after: &Item<'_>, skill: usize) {
    let attack_rate = |item: &Item<'_>| item.property_number("Attacks per Second");
    let physical = |item: &Item<'_>| item.damage("Physical Damage");
    let element = |item: &Item<'_>| item.elementary_damage();
    let dps = |item: &Item<'_>, damage: Option<f64>| Some(damage? * attack_rate(item)?);
    row(
        out,
        "Physical weapon DPS",
        dps(before, physical(before)),
        dps(after, physical(after)),
        "",
    );
    row(
        out,
        "Elemental weapon DPS",
        dps(before, element(before)),
        dps(after, element(after)),
        "",
    );
    row(
        out,
        "Attack rate",
        attack_rate(before),
        attack_rate(after),
        " /s",
    );
    for label in ["Critical Hit Chance", "Critical Damage Bonus"] {
        let (old, new) = (before.property_number(label), after.property_number(label));
        if label == "Critical Hit Chance" || old.is_some() || new.is_some() {
            row(out, label, old, new, "%");
        }
    }
    if skill == 0 {
        return;
    }
    if before.gear != Gear::Bow || after.gear != Gear::Bow {
        out.push_str("The selected skill requires a bow.\n");
    } else if skill == 1 {
        out.push_str("Lightning Arrow projectile scales from bow hits. Check physical and elemental input together. Conversion, shock and beams need PoB2.\n");
    } else {
        let poison_input = |item: &Item<'_>| Some(physical(item)? + item.damage("Chaos Damage")?);
        row(
            out,
            "Default poison input per hit (phys + chaos)",
            poison_input(before),
            poison_input(after),
            "",
        );
        out.push_str("Attack rate can affect application. Elemental damage joins poison magnitude only with a separate effect. Check poison stacks and exceptions in PoB2.\n");
    }
}

fn swap_lines(
    out: &mut String,
    before: &Item<'_>,
    after: &Item<'_>,
    set: &Set,
    selection: &Selection,
) {
    let (removed, equipment, known) = swap_offhand(before, after, &set.offhand, selection.slot);
    if !known {
        let _ = writeln!(
            out,
            "\n{equipment}\nFlat deltas exclude unknown off-hand effects."
        );
    }
    let (initial, final_stats) = (before.flats(), after.flats());
    let losing = removed.as_ref().map(Item::flats).unwrap_or_default();
    let character = selection.source == 0 && selection.totals.iter().any(Option::is_some);
    let missing = TOTAL_LABELS
        .iter()
        .zip(selection.totals)
        .filter_map(|(name, value)| value.is_none().then_some(*name))
        .collect::<Vec<_>>();
    out.push_str("\nCopied modifier changes\n");
    let mut shown = false;
    for (i, label) in STATS.iter().enumerate() {
        let delta = final_stats[i] - initial[i] - losing[i];
        let total = if character && known {
            selection.totals[i + 1]
        } else {
            None
        };
        if delta == 0 && total.is_none() {
            continue;
        }
        shown = true;
        let unit = if i >= 4 { " pp" } else { "" };
        let _ = write!(out, "{label}  ·  {delta:+}{unit}");
        if let Some(total) = total {
            let _ = write!(out, "  ·  {total} → {}", total + delta);
        }
        out.push('\n');
    }
    if !shown {
        out.push_str("No supported flat modifiers changed.\n");
    }
    if known {
        let _ = writeln!(out, "\n{equipment}");
    }
    if let Some(item) = &removed {
        let _ = writeln!(out, "Remove off hand  ·  {}", item.source.name.value);
    }
    if !character {
        out.push_str("\nItem-only. Missing character inputs: level, attributes, Spirit and uncapped resistances.\n");
    } else if !missing.is_empty() {
        let _ = writeln!(out, "\nMissing character inputs: {}.", missing.join(", "));
    }
    if character {
        out.push_str("Estimates assume unchanged modifiers elsewhere. Resistance totals are uncapped. Spirit is total, before reservation.\n");
        let without_removed = |index: usize| {
            selection.totals[index + 1]
                .filter(|_| known)
                .map(|value| value - initial[index] - losing[index])
        };
        let needs = [
            (
                "Level",
                selection.totals[0],
                &after.source.requirements.level,
            ),
            (
                "Str",
                without_removed(0),
                &after.source.requirements.strength,
            ),
            (
                "Dex",
                without_removed(1),
                &after.source.requirements.dexterity,
            ),
            (
                "Int",
                without_removed(2),
                &after.source.requirements.intelligence,
            ),
        ];
        for (label, have, required) in needs {
            if let Some((have, want)) = have.zip(required.as_ref().map(|f| i32::from(f.value)))
                && have < want
            {
                let _ = writeln!(
                    out,
                    "Check {label} requirement  ·  {have} estimated / {want} needed."
                );
            }
        }
    }
    if selection.slot != 2 {
        out.push_str("Confirm dual wield or special off-hand rules in PoB2.\n");
    }
    if let Some(item) = &removed {
        list_unmodeled(out, "Removed off hand", item);
    }
}

fn list_unmodeled(out: &mut String, name: &str, item: &Item<'_>) {
    let mut lines = item.unmodeled().peekable();
    if lines.peek().is_some() {
        let _ = writeln!(out, "\n{name} lines outside the flat-stat calculation");
        for line in lines {
            let _ = writeln!(out, "• {line}");
        }
    }
}

fn row(out: &mut String, label: &str, before: Option<f64>, after: Option<f64>, unit: &str) {
    let value = |v: Option<f64>| v.map_or("Unknown".to_owned(), |n| format!("{n:.2}{unit}"));
    let _ = write!(out, "{label}  ·  {} → {}", value(before), value(after));
    if let Some((before, after)) = before.zip(after) {
        let change_unit = if unit == "%" { " pp" } else { unit };
        let _ = write!(out, " ({:+.2}{change_unit})", after - before);
    }
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOW: &str = "Item Class: Bows\nRarity: Rare\nTest Ash Bow\nTest Bow\n--------\nPhysical Damage: 90-110 (augmented)\nCold Damage: 10-20 (augmented)\nAttacks per Second: 1.20\nCritical Hit Chance: 5%\n--------\nItem Level: 60\n--------\n80% increased Physical Damage\nAdds 10 to 20 Cold Damage";
    const CANDIDATE: &str = "Item Class: Bows\nRarity: Rare\nTest Spark Bow\nTest Bow\n--------\nPhysical Damage: 35-45\nElemental Damage: 54-66 (lightning), 6-14 (cold)\nLightning Damage: 54-66\nChaos Damage: 6-14\nAttacks per Second: 1.60 (augmented)\nCritical Hit Chance: 7%\n--------\nRequires: 120 Dex\n--------\nItem Level: 60\n--------\nAdds 54 to 66 Lightning Damage\n25% increased Attack Speed";
    const ONE_HAND: &str = "Item Class: One Hand Maces\nRarity: Rare\nTest Mace\nTest Hammer\n--------\nPhysical Damage: 14-24\nAttacks per Second: 1.10\n--------\nItem Level: 44\n--------\n+12 to Strength\n+10% to Fire Resistance";
    const SHIELD: &str = "Item Class: Shields\nRarity: Rare\nTest Guard\nTest Shield\n--------\nBlock Chance: 25%\n--------\nItem Level: 54\n--------\n+28 to Spirit\n+22% to Cold Resistance";
    const TWO_HAND: &str = "Item Class: Two Hand Maces\nRarity: Rare\nTest Maul\nTest Maul Base\n--------\nPhysical Damage: 100-110\nAttacks per Second: 0.92\n--------\nRequires: Level 50, 100 Str\n--------\nItem Level: 55\n--------\n{ Prefix Modifier \"Test\" (Tier: 2) }\n+15(12-18) to Strength\n+5% to all Elemental Resistances\n{ Suffix Modifier \"Test side\" (Tier: 2) }\n+14% to Fire Resistance while on Full Life";

    fn item(text: &str) -> Arc<ItemSnapshot> {
        Arc::new(ItemSnapshot::parse(text).unwrap())
    }

    fn selection() -> Selection {
        Selection {
            set: 0,
            source: 0,
            slot: 0,
            skill: 1,
            totals: [None; 9],
        }
    }

    #[test]
    fn local_weapon_comparison_reads_each_displayed_property_once() {
        let mut comparison = Comparison::default();
        comparison.sets[0][0].baseline[0].use_snapshot(item(BOW));
        comparison.candidate.use_snapshot(item(CANDIDATE));
        let mut config = selection();
        let attack = comparison.preview(&config);
        assert!(attack.starts_with("Copied item facts"));
        assert!(attack.contains("Physical weapon DPS  ·  120.00 → 64.00"));
        assert!(attack.contains("Elemental weapon DPS  ·  18.00 → 112.00"));
        assert!(attack.contains("Attack rate  ·  1.20 /s → 1.60 /s"));
        assert!(attack.contains("Critical Hit Chance  ·  5.00% → 7.00%"));
        assert!(attack.contains("Missing character inputs"));
        assert!(attack.contains("Lightning Arrow projectile"));
        config.skill = 2;
        let poison = comparison.preview(&config);
        assert!(poison.contains("Default poison input per hit (phys + chaos)  ·  100.00 → 50.00"));
        assert!(!poison.contains("Lightning Arrow projectile"));
        assert!(poison.contains("Conversion") || poison.contains("conversion"));
    }

    #[test]
    fn previews_two_handed_swap_and_scopes_equipped_and_guide_baselines() {
        let mut comparison = Comparison::default();
        comparison.sets[0][0].baseline[0].use_snapshot(item(ONE_HAND));
        comparison.sets[0][0].offhand = Offhand::Item(item(SHIELD));
        comparison.sets[1][0].baseline[0].use_snapshot(item(TWO_HAND));
        comparison.sets[1][0].offhand = Offhand::Empty;
        comparison.sets[0][1].baseline[0].use_snapshot(item(BOW));
        comparison.candidate.use_snapshot(item(TWO_HAND));
        let mut config = selection();
        config.skill = 0;
        config.totals = totals(["55", "107", "", "", "75", "75", "80", "", "-10"]).unwrap();
        let result = comparison.preview(&config);
        assert!(result.contains("Remove off hand  ·  Test Guard"));
        assert!(result.contains("Strength  ·  +3  ·  107 → 110"));
        assert!(result.contains("Spirit  ·  -28  ·  75 → 47"));
        assert!(result.contains("Fire Resistance  ·  -5 pp  ·  75 → 70"));
        assert!(result.contains("Cold Resistance  ·  -17 pp  ·  80 → 63"));
        assert!(result.contains("Check Str requirement  ·  95 estimated / 100 needed"));
        assert!(result.contains("+14% to Fire Resistance while on Full Life"));
        config.set = 1;
        let other = comparison.preview(&config);
        assert!(other.contains("Player-confirmed equipped  ·  Test Maul"));
        assert!(other.contains("Off hand is empty"));
        assert!(!other.contains("Test Guard"));
        config.set = 0;
        config.source = 1;
        let guide = comparison.preview(&config);
        assert!(guide.contains("Guide target  ·  Test Ash Bow"));
        assert!(guide.contains("Off hand is unknown"));
        assert!(!guide.contains("75 →"));
        comparison.candidate.use_snapshot(item(SHIELD));
        let incompatible = comparison.preview(&config);
        assert!(incompatible.starts_with("Item-only · Both items must fit"));
        assert!(incompatible.contains("Copied item facts"));
    }

    #[test]
    fn uses_displayed_sceptre_spirit_and_keeps_bow_quivers() {
        let text = "Item Class: Sceptres\nRarity: Rare\nTest Sceptre\nTest Sceptre Base\n--------\nSpirit: 135 (augmented)\n--------\nItem Level: 50\n--------\n+100 to Spirit (implicit)\n--------\n35% increased Spirit";
        assert_eq!(Item::new(&item(text)).flats()[3], 135);
        let quiver = "Item Class: Quivers\nRarity: Normal\nTest Quiver\n--------\nItem Level: 30";
        let quiver = Offhand::Item(item(quiver));
        let before = item(BOW);
        let after = item(CANDIDATE);
        let (removed, note, known) =
            swap_offhand(&Item::new(&before), &Item::new(&after), &quiver, 0);
        assert!(removed.is_none() && known && note.contains("keep"));
        let spear =
            item("Item Class: Spears\nRarity: Normal\nTest Spear\n--------\nItem Level: 40");
        let shield = Offhand::Item(item(SHIELD));
        let (removed, note, known) =
            swap_offhand(&Item::new(&item(ONE_HAND)), &Item::new(&spear), &shield, 0);
        assert!(removed.is_none() && known && note.contains("keep"));
        assert_eq!(
            totals(["", "", "", "", "", "", "", "", "75%"]),
            Err("Chaos %")
        );
    }
}
