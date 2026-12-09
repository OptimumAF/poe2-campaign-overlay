use std::{
    fmt::{self, Write},
    sync::{Arc, LazyLock},
};

use regex::Regex;

pub const MAX_ITEM_UNITS: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ItemKind {
    Waystone,
    Tablet,
    Other,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModifierKind {
    Explicit,
    Implicit,
    Socket,
    Enchant,
    Unknown,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Field<T> {
    pub value: T,
    pub line: usize,
}

#[derive(Debug, Default)]
pub struct Requirements {
    pub level: Option<Field<u16>>,
    pub strength: Option<Field<u16>>,
    pub dexterity: Option<Field<u16>>,
    pub intelligence: Option<Field<u16>>,
    pub lines: Vec<usize>,
}

#[derive(Debug)]
pub struct Modifier {
    pub kind: ModifierKind,
    pub tier: Option<u16>,
    pub header: Option<usize>,
    pub lines: Vec<usize>,
}

#[derive(Debug)]
pub struct ItemSnapshot {
    raw: String,
    pub class: Field<String>,
    pub rarity: Field<String>,
    pub name: Field<String>,
    pub base: Option<Field<String>>,
    pub kind: ItemKind,
    pub item_level: Option<Field<u16>>,
    pub quality: Option<Field<i16>>,
    pub sockets: Option<Field<Vec<String>>>,
    pub requirements: Requirements,
    pub corrupted: Option<usize>,
    pub unidentified: Option<usize>,
    pub waystone_tier: Option<Field<u16>>,
    pub properties: Vec<usize>,
    pub modifiers: Vec<Modifier>,
    pub unrecognized: Vec<usize>,
}

#[derive(Debug, Eq, PartialEq)]
pub enum InspectionError {
    NoText,
    TooLong,
    InvalidHeader,
}

impl fmt::Display for InspectionError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str(match self {
            Self::NoText => "The clipboard has no readable text. Copy an item in PoE 2 first.",
            Self::TooLong => "The text exceeds the item inspector’s 16,384 UTF-16 code-unit limit.",
            Self::InvalidHeader => {
                "Copy a single item using the English PoE 2 client, then try again."
            }
        })
    }
}

#[derive(Default)]
pub struct Inspection {
    current: Option<Arc<ItemSnapshot>>,
}

impl Inspection {
    pub fn inspect_once(
        &mut self,
        read: impl FnOnce() -> Option<String>,
    ) -> Result<(), InspectionError> {
        let raw = read().ok_or(InspectionError::NoText)?;
        self.current = Some(Arc::new(ItemSnapshot::parse(&raw)?));
        Ok(())
    }

    pub fn current(&self) -> Option<Arc<ItemSnapshot>> {
        self.current.clone()
    }

    pub fn use_snapshot(&mut self, item: Arc<ItemSnapshot>) {
        self.current = Some(item);
    }

    pub fn clear(&mut self) {
        self.current = None;
    }
}

type SourceLine<'a> = (usize, &'a str);

static MOD_HEADER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"^\{\s*(?:(?:Crafted|Desecrated|Fractured|Mutated|Corrupted)\s+)?(Prefix|Suffix|Implicit|Rune|Socket|Enchant(?:ment)?) (?i:Modifier)(?:\s+"([^"]*)")?(?:\s+\(Tier:\s*([0-9]+)\))?(?:\s+—[^}]*)?\s*\}$"#,
).expect("modifier header regex")
});

static UNTAGGED_STAT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:[+-]?[0-9][\d.,%()–-]* (?:to|increased|reduced|more|less|additional|Surpassing|of)\b|(?:Adds|Gain|Leeches|Recover|Regenerate) [+-]?[0-9]|(?:Area|Monsters|Players|Map Bosses|Bow Attacks) (?:has|have|gain|deal|take|inflict|are|fire|Break)\b|Loads an additional bolt\b)",
).expect("untagged stat regex")
});

impl ItemSnapshot {
    pub fn parse(text: &str) -> Result<Self, InspectionError> {
        if text.encode_utf16().take(MAX_ITEM_UNITS + 1).count() > MAX_ITEM_UNITS {
            return Err(InspectionError::TooLong);
        }
        if text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        {
            return Err(InspectionError::InvalidHeader);
        }
        let raw = text.replace("\r\n", "\n").replace('\r', "\n");
        let source = raw
            .lines()
            .enumerate()
            .map(|(index, line)| (index + 1, line.trim()))
            .collect::<Vec<_>>();
        let separator = source
            .iter()
            .position(|(_, line)| is_separator(line))
            .ok_or(InspectionError::InvalidHeader)?;
        let header: Vec<_> = source[..separator]
            .iter()
            .copied()
            .filter(|(_, line)| !line.is_empty())
            .collect();
        let [
            (class_line, class),
            (rarity_line, rarity),
            (name_line, name),
            identity @ ..,
        ] = header.as_slice()
        else {
            return Err(InspectionError::InvalidHeader);
        };
        let class = class
            .strip_prefix("Item Class: ")
            .filter(|value| !value.trim().is_empty())
            .ok_or(InspectionError::InvalidHeader)?;
        let rarity = rarity
            .strip_prefix("Rarity: ")
            .filter(|value| {
                matches!(*value, "Normal" | "Magic" | "Rare" | "Unique")
                    || (matches!(*value, "Currency" | "Gem") && uncut_gem(class, name).is_some())
            })
            .ok_or(InspectionError::InvalidHeader)?;
        // English copies have either one identity line or a name followed by a
        // base. Reject concatenated copies instead of mixing their properties.
        if identity.len() > 1
            || source[separator + 1..]
                .iter()
                .any(|(_, line)| line.starts_with("Item Class: "))
        {
            return Err(InspectionError::InvalidHeader);
        }
        let unidentified = source
            .iter()
            .find(|(_, line)| *line == "Unidentified")
            .map(|(line, _)| *line);
        let base = identity
            .first()
            .copied()
            .or_else(|| {
                (rarity == "Normal" || unidentified.is_some()).then_some((*name_line, *name))
            })
            .map(|(line, value)| string_field(line, value));
        let kind = match class {
            "Waystones" | "Waystone" => ItemKind::Waystone,
            "Tablets" | "Tablet" | "Precursor Tablets" | "Tower Tablets" => ItemKind::Tablet,
            _ => ItemKind::Other,
        };
        let mut item = Self {
            raw: String::new(),
            class: string_field(*class_line, class),
            rarity: string_field(*rarity_line, rarity),
            name: string_field(*name_line, name),
            base,
            kind,
            item_level: None,
            quality: None,
            sockets: None,
            requirements: Requirements::default(),
            corrupted: None,
            unidentified,
            waystone_tier: None,
            properties: Vec::new(),
            modifiers: Vec::new(),
            unrecognized: Vec::new(),
        };
        for group in source[separator + 1..].split(|(_, line)| is_separator(line)) {
            item.read_group(group);
        }
        if item.kind == ItemKind::Waystone {
            let name = item.base.as_ref().unwrap_or(&item.name);
            if let Some((base, tier)) = waystone_name(&name.value) {
                let line = name.line;
                let base = string_field(line, base);
                item.waystone_tier
                    .get_or_insert(Field { value: tier, line });
                item.base.get_or_insert(base);
            }
        }
        item.raw = raw;
        Ok(item)
    }

    pub fn raw(&self) -> &str {
        &self.raw
    }

    fn read_group(&mut self, group: &[SourceLine<'_>]) {
        let standard_explicit_block = self.item_level.is_some()
            && self.rarity.value != "Normal"
            && self.unidentified.is_none()
            && group.iter().all(|(_, line)| {
                line.is_empty()
                    || tagged_kind(line).map_or_else(
                        || UNTAGGED_STAT.is_match(line),
                        |kind| kind == ModifierKind::Explicit,
                    )
            });
        let mut open_modifier: Option<Modifier> = None;
        let mut in_requirements = false;
        for &(line, text) in group {
            if text.is_empty() {
                continue;
            }
            if text.starts_with('{') {
                self.finish_modifier(open_modifier.take());
                open_modifier = Some(mod_header(line, text));
            } else if self.read_property(line, text, &mut in_requirements) {
                self.finish_modifier(open_modifier.take());
            } else if let Some(modifier) = &mut open_modifier {
                modifier.lines.push(line);
            } else if let Some(kind) = tagged_kind(text) {
                self.modifiers.push(Modifier {
                    kind,
                    tier: None,
                    header: None,
                    lines: vec![line],
                });
            } else if self.item_level.is_some() && UNTAGGED_STAT.is_match(text) {
                self.modifiers.push(Modifier {
                    kind: if standard_explicit_block {
                        ModifierKind::Explicit
                    } else {
                        ModifierKind::Unknown
                    },
                    tier: None,
                    header: None,
                    lines: vec![line],
                });
            } else {
                self.unrecognized.push(line);
            }
        }
        self.finish_modifier(open_modifier);
    }

    fn finish_modifier(&mut self, modifier: Option<Modifier>) {
        if let Some(modifier) = modifier {
            if modifier.lines.is_empty() {
                self.unrecognized.extend(modifier.header);
            } else {
                self.modifiers.push(modifier);
            }
        }
    }

    fn read_property(&mut self, line: usize, text: &str, in_requirements: &mut bool) -> bool {
        if text == "Unidentified" {
            return true;
        }
        if text == "Corrupted" {
            self.corrupted = Some(line);
            return true;
        }
        if let Some(value) = text
            .strip_prefix("Requires:")
            .or_else(|| text.strip_prefix("Requirements:"))
        {
            *in_requirements = true;
            self.requirements.lines.push(line);
            for requirement in value
                .split(',')
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                if !self.requirements.read(line, requirement)
                    && self.unrecognized.last() != Some(&line)
                {
                    self.unrecognized.push(line);
                }
            }
            return true;
        }
        if *in_requirements && self.requirements.read(line, text) {
            self.requirements.lines.push(line);
            return true;
        }
        *in_requirements = false;

        let Some((key, value)) = text.split_once(':') else {
            return false;
        };
        let value = value.trim();
        let recognized = match key {
            "Item Level" => assign_number(&mut self.item_level, line, value),
            "Quality" => assign_number(&mut self.quality, line, value),
            "Waystone Tier" if self.kind == ItemKind::Waystone => {
                assign_number(&mut self.waystone_tier, line, value)
            }
            "Sockets" => {
                let sockets = value
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                if !sockets.is_empty() && self.sockets.is_none() {
                    let value = if value == "None" { Vec::new() } else { sockets };
                    self.sockets = Some(Field { value, line });
                    true
                } else {
                    false
                }
            }
            "Physical Damage"
            | "Elemental Damage"
            | "Chaos Damage"
            | "Cold Damage"
            | "Fire Damage"
            | "Lightning Damage"
            | "Critical Hit Chance"
            | "Critical Damage Bonus"
            | "Attacks per Second"
            | "Reload Time"
            | "Armour"
            | "Evasion Rating"
            | "Energy Shield"
            | "Block Chance"
            | "Spirit"
            | "Ward"
            | "Grants Skill"
            | "Revives Available"
            | "Monster Rarity"
            | "Monster Effectiveness"
            | "Waystone Drop Chance"
            | "Monster Pack Size"
            | "Pack Size"
            | "Item Rarity"
            | "Item Quantity"
            | "Tablet Uses Remaining"
            | "Tablet Uses"
            | "Maps Remaining"
            | "Area Level" => {
                self.properties.push(line);
                true
            }
            _ => return false,
        };
        if !recognized {
            self.unrecognized.push(line);
        }
        true
    }

    pub fn summary(&self) -> String {
        let source = self.raw.lines().collect::<Vec<_>>();
        let text = |line: usize| source.get(line - 1).copied().unwrap_or("").trim();
        let mut output = String::new();
        write_field(&mut output, "Class", Some(&self.class), String::as_str);
        write_field(&mut output, "Rarity", Some(&self.rarity), String::as_str);
        write_field(&mut output, "Name", Some(&self.name), String::as_str);
        write_field(&mut output, "Base", self.base.as_ref(), String::as_str);
        write_field(
            &mut output,
            "Item level",
            self.item_level.as_ref(),
            |number| *number,
        );
        write_field(&mut output, "Quality", self.quality.as_ref(), |number| {
            format!("{number:+}%")
        });
        write_field(&mut output, "Sockets", self.sockets.as_ref(), |slots| {
            if slots.is_empty() {
                "None".into()
            } else {
                slots.join(" ")
            }
        });
        if self.kind == ItemKind::Waystone {
            write_field(
                &mut output,
                "Waystone tier",
                self.waystone_tier.as_ref(),
                |number| *number,
            );
        }
        write_marker(&mut output, "Corruption", "Corrupted", self.corrupted);
        if let Some(line) = self.unidentified {
            let _ = writeln!(output, "Unidentified  [line {line}]");
        }
        if self.requirements.lines.is_empty() {
            let _ = writeln!(output, "Requirements  ·  Unknown");
        } else {
            let _ = writeln!(output, "\nRequirements");
            for &line in &self.requirements.lines {
                let _ = writeln!(output, "{}  [line {line}]", text(line));
            }
        }
        if !self.properties.is_empty() {
            let _ = writeln!(output, "\nProperties");
            for &line in &self.properties {
                let _ = writeln!(output, "{}  [line {line}]", text(line));
            }
        }
        for (kind, title) in [
            (ModifierKind::Explicit, "Explicit modifiers"),
            (ModifierKind::Implicit, "Implicit modifiers"),
            (ModifierKind::Socket, "Socket modifiers"),
            (ModifierKind::Enchant, "Enchantments"),
            (ModifierKind::Unknown, "Modifiers with unknown source"),
        ] {
            let mut mods = self
                .modifiers
                .iter()
                .filter(|modifier| modifier.kind == kind)
                .peekable();
            if mods.peek().is_some() {
                let _ = writeln!(output, "\n{title}");
            }
            for modifier in mods {
                if let Some(header) = modifier.header {
                    if let Some(tier) = modifier.tier {
                        let _ = writeln!(output, "Tier {tier}  [line {header}]");
                    } else {
                        let _ = writeln!(output, "{}  [line {header}]", text(header));
                    }
                }
                for &line in &modifier.lines {
                    let _ = writeln!(output, "{}  [line {line}]", text(line));
                }
            }
        }
        if !self.unrecognized.is_empty() {
            let _ = writeln!(output, "\nUnrecognized lines");
            for &line in &self.unrecognized {
                let _ = writeln!(output, "{}  [line {line}]", text(line));
            }
        }
        output
    }
}

impl Requirements {
    fn read(&mut self, line: usize, text: &str) -> bool {
        let text = text.replace(" (augmented)", "");
        let text = text.trim();
        if let Some(level) = text
            .strip_prefix("Level:")
            .or_else(|| text.strip_prefix("Level "))
        {
            return assign_number(&mut self.level, line, level);
        }
        for (suffix, prefix, long_name, target) in [
            (" Str", "Str:", "Strength:", &mut self.strength),
            (" Dex", "Dex:", "Dexterity:", &mut self.dexterity),
            (" Int", "Int:", "Intelligence:", &mut self.intelligence),
        ] {
            if let Some(value) = text
                .strip_suffix(suffix)
                .or_else(|| text.strip_prefix(prefix))
                .or_else(|| text.strip_prefix(long_name))
            {
                return assign_number(target, line, value);
            }
        }
        false
    }
}

pub fn uncut_gem(class: &str, name: &str) -> Option<&'static str> {
    ["Uncut Skill Gem", "Uncut Spirit Gem", "Uncut Support Gem"]
        .into_iter()
        .find(|&gem| {
            (class == gem
                || class.strip_suffix('s') == Some(gem)
                || matches!(class, "Quest Item" | "Quest Items"))
                && name == gem
        })
}

fn string_field(line: usize, value: &str) -> Field<String> {
    Field {
        value: value.to_owned(),
        line,
    }
}

fn assign_number<T: std::str::FromStr>(
    target: &mut Option<Field<T>>,
    line: usize,
    value: &str,
) -> bool {
    if target.is_some() {
        return false;
    }
    let value = value.trim().strip_prefix('+').unwrap_or(value.trim());
    let value = value
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_end_matches('%');
    if let Ok(value) = value.parse() {
        *target = Some(Field { value, line });
        true
    } else {
        false
    }
}

fn waystone_name(name: &str) -> Option<(&str, u16)> {
    let start = name.find("Waystone (Tier ")?;
    let base = &name[start..];
    let end = base.find(')')?;
    let tier = base[..end].strip_prefix("Waystone (Tier ")?.parse().ok()?;
    (tier != 0).then_some((&base[..=end], tier))
}

fn is_separator(line: &str) -> bool {
    line.len() >= 8 && line.bytes().all(|byte| byte == b'-')
}

#[cfg(windows)]
#[derive(Clone, Copy, Eq, PartialEq)]
pub enum AffixSide {
    Prefix,
    Suffix,
}

#[cfg(windows)]
pub fn explicit_header(text: &str) -> Option<(AffixSide, Option<&str>)> {
    let parts = MOD_HEADER.captures(text)?;
    let side = match parts.get(1)?.as_str() {
        "Prefix" => AffixSide::Prefix,
        "Suffix" => AffixSide::Suffix,
        _ => return None,
    };
    Some((side, parts.get(2).map(|part| part.as_str())))
}

fn mod_header(line: usize, text: &str) -> Modifier {
    let parsed = MOD_HEADER.captures(text);
    let kind = match parsed
        .as_ref()
        .and_then(|captured| captured.get(1))
        .map(|kind| kind.as_str())
    {
        Some("Prefix" | "Suffix") => ModifierKind::Explicit,
        Some("Implicit") => ModifierKind::Implicit,
        Some("Rune" | "Socket") => ModifierKind::Socket,
        Some("Enchant" | "Enchantment") => ModifierKind::Enchant,
        _ => ModifierKind::Unknown,
    };
    let tier = parsed
        .and_then(|captured| captured.get(3))
        .and_then(|tier| tier.as_str().parse().ok());
    Modifier {
        kind,
        tier,
        header: Some(line),
        lines: Vec::new(),
    }
}

fn tagged_kind(mut text: &str) -> Option<ModifierKind> {
    let mut kind = None;
    while let Some((rest, tag)) = text
        .strip_suffix(')')
        .and_then(|value| value.rsplit_once(" ("))
    {
        let candidate = match tag {
            "implicit" => Some(ModifierKind::Implicit),
            "rune" | "socket" | "socketed" | "soul core" | "talisman" => Some(ModifierKind::Socket),
            "enchant" => Some(ModifierKind::Enchant),
            "explicit" | "fractured" | "crafted" | "desecrated" | "mutated" => {
                Some(ModifierKind::Explicit)
            }
            _ => None,
        };
        if let Some(candidate) = candidate {
            if kind.is_some_and(|prior| prior != candidate) {
                return Some(ModifierKind::Unknown);
            }
            kind = Some(candidate);
        }
        text = rest;
    }
    kind
}

fn write_field<'a, T: 'a, Value: fmt::Display>(
    output: &mut String,
    label: &str,
    field: Option<&'a Field<T>>,
    value: impl FnOnce(&'a T) -> Value,
) {
    if let Some(field) = field {
        let _ = writeln!(
            output,
            "{label}  ·  {}  [line {}]",
            value(&field.value),
            field.line
        );
    } else {
        let _ = writeln!(output, "{label}  ·  Unknown");
    }
}

fn write_marker(output: &mut String, label: &str, value: &str, line: Option<usize>) {
    if let Some(line) = line {
        let _ = writeln!(output, "{label}  ·  {value}  [line {line}]");
    } else {
        let _ = writeln!(output, "{label}  ·  Unknown");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const BOW_HEADER: &str = "Item Class: Bows\nRarity: Rare\nTest Range\nDualstring Bow\n--------\nQuality: +17% (augmented)\nPhysical Damage: 36-65\n--------";
    const BOW_BODY: &str = "--------\nSockets: S S\n--------\nItem Level: 74\n--------\n7% increased Attack Speed (rune)\n--------\n";
    const WAYSTONE: &str = "Item Class: Waystones\nRarity: Magic\nTest Waystone (Tier 8) of Brambles\n--------\nRevives Available: 3\nMonster Effectiveness: +11% (augmented)\n--------\nItem Level: 77\n--------\n{ Prefix Modifier \"Test Brambles\" (Tier: 2) }\nMonsters gain 14(12-15)% of Damage as Extra Cold Damage\n--------\nGlyph Frequency: 3";
    const TABLET: &str = "Item Class: Tablets\nRarity: Magic\nTest Tablet\nRitual Precursor Tablet\n--------\nItem Level: 68\n--------\nTablet Uses Remaining: 5\n--------\n19% increased Pack Size (implicit)\n--------\n{ Suffix Modifier \"of Tests\" (Tier: 3) }\nPlayers gain 11% increased Experience";

    fn source_line(item: &ItemSnapshot, line: usize) -> &str {
        item.raw().lines().nth(line - 1).unwrap()
    }

    #[test]
    fn paired_normal_and_advanced_copies_preserve_identical_stats_from_different_sources() {
        let standard = format!(
            "{BOW_HEADER}\nRequirements:\nLevel: 61\nDex: 84 (unmet)\n{BOW_BODY}Bow Attacks fire an additional Arrow (implicit)\n--------\nBow Attacks fire an additional Arrow\nAdds 4 to 9 Lightning Damage\n--------\nCorrupted"
        );
        let advanced = format!(
            "{BOW_HEADER}\nRequires: Level 61, 84 (unmet) Dex\n{BOW_BODY}{{ Implicit Modifier }}\nBow Attacks fire an additional Arrow\n--------\n{{ Fractured Suffix Modifier \"of Synthetic Arrows\" (Tier: 4) — Attack }}\nBow Attacks fire an additional Arrow\n{{ Prefix Modifier \"Synthetic Spark\" (Tier: 3) — Damage, Lightning }}\nAdds 4(3-5) to 9(8-10) Lightning Damage\n+4 to Dexterity\n--------\nCorrupted"
        ).replace('\n', "\r\n");
        for copy in [&standard, &advanced] {
            let parsed = ItemSnapshot::parse(copy).unwrap();
            assert_eq!(parsed.class.value, "Bows");
            assert_eq!(parsed.rarity.value, "Rare");
            assert_eq!(parsed.name.value, "Test Range");
            assert_eq!(parsed.base.as_ref().unwrap().value, "Dualstring Bow");
            assert_eq!(parsed.quality.as_ref().unwrap().value, 17);
            assert_eq!(parsed.sockets.as_ref().unwrap().value, ["S", "S"]);
            assert_eq!(parsed.item_level.as_ref().unwrap().value, 74);
            assert_eq!(parsed.requirements.level.as_ref().unwrap().value, 61);
            assert_eq!(parsed.requirements.dexterity.as_ref().unwrap().value, 84);
            assert_eq!(source_line(&parsed, parsed.corrupted.unwrap()), "Corrupted");
            let provenance = parsed
                .modifiers
                .iter()
                .map(|modifier| modifier.kind)
                .collect::<Vec<_>>();
            assert_eq!(
                provenance,
                [
                    ModifierKind::Socket,
                    ModifierKind::Implicit,
                    ModifierKind::Explicit,
                    ModifierKind::Explicit
                ]
            );
            let implicit = &parsed.modifiers[1];
            let explicit = &parsed.modifiers[2];
            assert_ne!(implicit.lines[0], explicit.lines[0]);
            assert_eq!(
                source_line(&parsed, implicit.lines[0]).trim_end_matches(" (implicit)"),
                source_line(&parsed, explicit.lines[0])
            );
            if copy == &advanced {
                assert_eq!(explicit.tier, Some(4));
                assert_eq!(parsed.modifiers[3].lines.len(), 2);
            } else {
                assert_eq!(explicit.tier, None);
            }
        }
    }

    #[test]
    fn reports_unidentified_and_missing_fields_and_preserves_post_patch_text() {
        let text = "Item Class: Body Armours\nRarity: Rare\nTest Silk Robe\n--------\nEnergy Shield: 76\n--------\nUnidentified\n--------\nItem Level: 52\n--------\nNew Forge Slot: dormant\n{ Resonant Modifier \"Future Tag\" (Tier: 8) }\nA new kind of effect";
        let item = ItemSnapshot::parse(text).unwrap();
        assert_eq!(item.base.as_ref().unwrap().value, "Test Silk Robe");
        assert!(item.unidentified.is_some());
        assert!(item.quality.is_none() && item.sockets.is_none() && item.corrupted.is_none());
        assert_eq!(item.unrecognized.len(), 1);
        assert_eq!(
            source_line(&item, item.unrecognized[0]),
            "New Forge Slot: dormant"
        );
        assert_eq!(item.modifiers[0].kind, ModifierKind::Unknown);
        assert_eq!(item.modifiers[0].tier, None);
        assert!(item.summary().contains("New Forge Slot: dormant"));
        assert!(item.summary().contains("Quality  ·  Unknown"));

        let ring = ItemSnapshot::parse("Item Class: Rings\nRarity: Rare\nTest Band\nAmethyst Ring\n--------\nItem Level: 63\n--------\n+7% to Fire Resistance (implicit)\n--------\n+7% to Fire Resistance (crafted)").unwrap();
        assert_eq!(ring.modifiers[0].kind, ModifierKind::Implicit);
        assert_eq!(ring.modifiers[1].kind, ModifierKind::Explicit);
    }

    #[test]
    fn waystone_map_tier_item_level_and_modifier_tier_are_separate() {
        let item = ItemSnapshot::parse(WAYSTONE).unwrap();
        assert_eq!(item.kind, ItemKind::Waystone);
        assert_eq!(item.base.as_ref().unwrap().value, "Waystone (Tier 8)");
        assert_eq!(item.waystone_tier.as_ref().unwrap().value, 8);
        assert_eq!(item.item_level.as_ref().unwrap().value, 77);
        assert_eq!(item.modifiers[0].tier, Some(2));
        assert_eq!(item.properties.len(), 2);
        assert_eq!(
            source_line(&item, item.unrecognized[0]),
            "Glyph Frequency: 3"
        );

        let tablet = ItemSnapshot::parse(TABLET).unwrap();
        assert_eq!(tablet.kind, ItemKind::Tablet);
        assert!(tablet.waystone_tier.is_none());
        assert_eq!(tablet.item_level.as_ref().unwrap().value, 68);
        assert_eq!(tablet.modifiers[0].kind, ModifierKind::Implicit);
        assert_eq!(tablet.modifiers[1].tier, Some(3));
    }

    #[test]
    fn a_single_read_produces_a_shared_snapshot_and_rejected_input_is_not_retained() {
        let mut inspection = Inspection::default();
        let reads = Cell::new(0);
        inspection
            .inspect_once(|| {
                reads.set(reads.get() + 1);
                Some(WAYSTONE.to_owned())
            })
            .unwrap();
        let result = inspection.current().unwrap();
        let other_tool = inspection.current().unwrap();
        assert!(Arc::ptr_eq(&result, &other_tool));
        assert_eq!(reads.get(), 1);
        assert_eq!(
            inspection.inspect_once(|| Some("Example private conversation".into())),
            Err(InspectionError::InvalidHeader)
        );
        assert!(Arc::ptr_eq(&result, &inspection.current().unwrap()));
        assert_eq!(
            ItemSnapshot::parse(&[TABLET, TABLET].join("\n")).unwrap_err(),
            InspectionError::InvalidHeader
        );
        assert_eq!(
            ItemSnapshot::parse(&"x".repeat(MAX_ITEM_UNITS + 1)).unwrap_err(),
            InspectionError::TooLong
        );
        inspection.clear();
        assert!(inspection.current().is_none());
    }
}
