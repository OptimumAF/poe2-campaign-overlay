use std::{collections::BTreeSet, io};

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

use crate::item_inspection::ItemSnapshot;

pub const OVERLAY_LIMIT: usize = 2048;
pub const COMPAT_GAME_LIMIT: usize = 50;
pub const STASH_GAME_LIMIT: usize = 250;
pub const ENTRY_LIMIT: usize = 160;
const MAX_PICKS: usize = (OVERLAY_LIMIT + 1) / 4;
const VALUE: &str = "{value}";
const GAME_NUMBER: &str = r"([+-]?\d+(\.\d+)?)";
const NUMBER: &str = r"[+-]?[0-9]+(?:\.[0-9]+)?";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Modifier,
    Unique,
    Base,
    Property,
    Tooltip,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub category: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub class: String,
    pub field: Field,
    pub template: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub game_search: bool,
}

impl Entry {
    pub fn custom(field: Field, line: &str) -> io::Result<Self> {
        let line = line.trim();
        if !valid_text(line) || line.contains(VALUE) {
            return Err(invalid("Enter one exact tooltip line of 1–160 characters."));
        }
        Ok(Self {
            name: line.into(),
            category: "Custom".into(),
            class: String::new(),
            field,
            template: line.into(),
            game_search: field == Field::Tooltip,
        })
    }

    pub fn supports_minimum(&self) -> bool {
        self.template.matches(VALUE).count() == 1
    }

    fn expression(&self) -> io::Result<String> {
        if !valid_text(&self.name)
            || !valid_text(&self.category)
            || (!self.class.is_empty() && !valid_text(&self.class))
            || !valid_text(&self.template)
        {
            return Err(invalid("A selected entry has invalid text."));
        }
        let spans: Vec<_> = self.template.split(VALUE).collect();
        if spans.len() > 1
            && (matches!(self.field, Field::Tooltip | Field::Unique | Field::Base)
                || spans.iter().all(|span| span.is_empty())
                || spans[1..spans.len() - 1].iter().any(|span| span.is_empty()))
        {
            return Err(invalid("An entry has an unsupported number template."));
        }
        let body = spans
            .into_iter()
            .map(regex::escape)
            .collect::<Vec<_>>()
            .join(&format!("({NUMBER})"));
        Ok(format!("^{body}$"))
    }
}

#[derive(Deserialize)]
pub struct Catalog {
    pub version: String,
    pub source: String,
    pub coverage: String,
    pub entries: Vec<Entry>,
}

impl Catalog {
    pub fn bundled() -> io::Result<Self> {
        let catalog: Self =
            serde_json::from_str(include_str!("../data/smart-rolling-catalog.json"))?;
        for entry in &catalog.entries {
            entry.expression()?;
        }
        Ok(catalog)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Pick {
    pub entry: Entry,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub minimum: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Selection {
    pub all: bool,
    pub picks: Vec<Pick>,
}

impl Selection {
    pub fn toggle(&mut self, entry: Entry) -> io::Result<()> {
        if let Some(index) = self.picks.iter().position(|pick| pick.entry == entry) {
            self.picks.remove(index);
        } else {
            self.add(entry)?;
        }
        Ok(())
    }

    pub fn add(&mut self, entry: Entry) -> io::Result<()> {
        if self.picks.len() >= MAX_PICKS {
            return Err(invalid(
                "The target already has the maximum number of selections.",
            ));
        }
        if !self.picks.iter().any(|pick| pick.entry == entry) {
            self.picks.push(Pick {
                entry,
                minimum: String::new(),
            });
        }
        Ok(())
    }

    pub fn expressions(&self) -> io::Result<Vec<String>> {
        if self.picks.is_empty() {
            return Err(invalid(
                "Add at least one item, mod, property, or tooltip line.",
            ));
        }
        if self.picks.len() > MAX_PICKS {
            return Err(invalid("The target contains too many selections."));
        }
        self.picks
            .iter()
            .map(|pick| pick.entry.expression())
            .collect()
    }

    pub fn compile(&self) -> io::Result<Matcher> {
        let expressions = self.expressions()?;
        if overlay_size(&expressions) > OVERLAY_LIMIT {
            return Err(invalid("The selection exceeds the overlay regex limit."));
        }
        let conditions = self
            .picks
            .iter()
            .zip(expressions)
            .map(|(pick, expression)| {
                Ok(Condition {
                    field: pick.entry.field,
                    class: pick.entry.class.clone(),
                    minimum: minimum(pick)?,
                    regex: RegexBuilder::new(&expression)
                        .case_insensitive(true)
                        .size_limit(1024 * 1024)
                        .build()
                        .map_err(io::Error::other)?,
                })
            })
            .collect::<io::Result<_>>()?;
        Ok(Matcher {
            all: self.all,
            conditions,
        })
    }

    pub fn game_search(&self) -> io::Result<String> {
        if self.picks.is_empty() || self.picks.len() > MAX_PICKS {
            self.expressions()?;
        }
        let mut fragments = BTreeSet::new();
        for pick in &self.picks {
            let entry = &pick.entry;
            if !entry.game_search
                || !entry.class.is_empty()
                || matches!(entry.field, Field::Unique | Field::Base)
            {
                return Err(invalid(&format!(
                    "The game search can’t verify the scope of “{}”.",
                    entry.name
                )));
            }
            if entry.template.contains(['"', '\\']) {
                return Err(invalid(
                    "This tooltip contains a quote or backslash that game search cannot safely escape.",
                ));
            }
            entry.expression()?;
            let escaped_chars = |text: &str| {
                text.chars()
                    .map(|ch| regex::escape(ch.encode_utf8(&mut [0; 4])))
                    .collect::<Vec<_>>()
            };
            let mut spans = entry.template.split(VALUE);
            let mut atoms = escaped_chars(spans.next().unwrap_or_default());
            if let Some(first) = spans.next() {
                let number = game_number(pick)?;
                for span in std::iter::once(first).chain(spans) {
                    atoms.push(number.clone());
                    atoms.extend(escaped_chars(span));
                }
            }
            fragments.insert(atoms);
        }
        let fragments: Vec<_> = fragments.into_iter().collect();
        if self.all {
            Ok(fragments
                .iter()
                .map(|part| format!("\"^{}$\"", part.concat()))
                .collect::<Vec<_>>()
                .join(" "))
        } else {
            Ok(format!("\"^{}$\"", combine_alternatives(&fragments)))
        }
    }
}

fn game_number(pick: &Pick) -> io::Result<String> {
    if minimum(pick)?.is_none() {
        return Ok(GAME_NUMBER.into());
    }
    let minimum: u32 = pick.minimum.trim().parse().map_err(|_| {
        invalid("Game search supports nonnegative whole-number minimums. This minimum is available in the overlay.")
    })?;
    if minimum == 0 {
        return Ok(r"(\+?\d+(\.\d+)?)".into());
    }

    // Match the exact minimum, then every greater prefix of the same width,
    // then every longer integer. Game tooltip numbers have no leading zeros.
    let digits = minimum.to_string();
    let mut alternatives = vec![digits.clone()];
    for (index, digit) in digits.bytes().enumerate() {
        if digit == b'9' {
            continue;
        }
        let first_greater = char::from(digit + 1);
        let mut greater = format!("{}[{first_greater}-9]", &digits[..index]);
        let remaining = digits.len() - index - 1;
        if remaining > 0 {
            greater.push_str(&format!(r"\d{{{remaining}}}"));
        }
        alternatives.push(greater);
    }
    alternatives.push(format!(r"[1-9]\d{{{},}}", digits.len()));
    Ok(format!(r"(\+?({})(\.\d+)?)", alternatives.join("|")))
}

fn combine_alternatives(fragments: &[Vec<String>]) -> String {
    let first = &fragments[0];
    if fragments.len() == 1 {
        return first.concat();
    }
    // Factor complete regex atoms only. Every alternative keeps its line anchors.
    let prefix = first
        .iter()
        .enumerate()
        .take_while(|(index, atom)| fragments.iter().all(|part| part.get(*index) == Some(*atom)))
        .count();
    let suffix = first[prefix..]
        .iter()
        .rev()
        .enumerate()
        .take_while(|(index, atom)| {
            fragments
                .iter()
                .all(|part| part[prefix..].iter().rev().nth(*index) == Some(*atom))
        })
        .count();
    let alternatives = fragments
        .iter()
        .map(|part| part[prefix..part.len() - suffix].concat())
        .collect::<Vec<_>>()
        .join("|");
    format!(
        "{}({alternatives}){}",
        first[..prefix].concat(),
        first[first.len() - suffix..].concat()
    )
}

pub fn overlay_size(expressions: &[String]) -> usize {
    expressions.iter().map(String::len).sum::<usize>() + expressions.len().saturating_sub(1)
}

pub fn game_size(search: &str) -> usize {
    search.encode_utf16().count()
}

fn minimum(pick: &Pick) -> io::Result<Option<f64>> {
    let text = pick.minimum.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if pick.entry.supports_minimum()
        && text.len() <= 24
        && let Ok(value) = text.parse::<f64>()
        && value.is_finite()
    {
        return Ok(Some(value));
    }
    Err(invalid(&format!(
        "Enter a valid minimum for “{}”.",
        pick.entry.name
    )))
}

fn valid_text(text: &str) -> bool {
    !text.trim().is_empty()
        && text.chars().count() <= ENTRY_LIMIT
        && !text.chars().any(char::is_control)
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

struct Condition {
    field: Field,
    class: String,
    minimum: Option<f64>,
    regex: Regex,
}

impl Condition {
    fn find<'a>(&self, item: &ItemSnapshot, lines: &[&'a str]) -> Option<&'a str> {
        if !self.class.is_empty() && !item.class.value.eq_ignore_ascii_case(&self.class) {
            return None;
        }
        let find = |line: usize| {
            let original = *lines.get(line.checked_sub(1)?)?;
            let text = original.trim();
            let text = if self.field == Field::Modifier {
                [
                    " (implicit)",
                    " (rune)",
                    " (enchant)",
                    " (crafted)",
                    " (fractured)",
                    " (desecrated)",
                ]
                .iter()
                .find_map(|suffix| text.strip_suffix(suffix))
                .unwrap_or(text)
            } else {
                text
            };
            self.matches(text).then_some(original)
        };
        match self.field {
            Field::Unique => (item.rarity.value == "Unique" && item.unidentified.is_none())
                .then(|| find(item.name.line))
                .flatten(),
            Field::Base => find(item.base.as_ref()?.line),
            Field::Modifier => item
                .modifiers
                .iter()
                .flat_map(|m| &m.lines)
                .find_map(|&line| find(line)),
            Field::Property => item
                .properties
                .iter()
                .copied()
                .chain(item.item_level.iter().map(|field| field.line))
                .chain(item.quality.iter().map(|field| field.line))
                .chain(item.waystone_tier.iter().map(|field| field.line))
                .chain(item.sockets.iter().map(|field| field.line))
                .find_map(find),
            Field::Tooltip => lines.iter().copied().find(|line| self.matches(line.trim())),
        }
    }

    fn matches(&self, text: &str) -> bool {
        let Some(minimum) = self.minimum else {
            return self.regex.is_match(text);
        };
        self.regex
            .captures(text)
            .and_then(|captures| captures.get(1))
            .and_then(|value| value.as_str().parse::<f64>().ok())
            .is_some_and(|value| value >= minimum)
    }
}

pub struct Matcher {
    all: bool,
    conditions: Vec<Condition>,
}

impl Matcher {
    pub fn matching_lines<'a>(&self, item: &'a ItemSnapshot) -> Vec<&'a str> {
        let lines: Vec<_> = item.raw().lines().collect();
        let mut found = Vec::new();
        let mut has_unique = false;
        let mut found_unique = false;
        for condition in &self.conditions {
            let unique = condition.field == Field::Unique;
            has_unique |= unique;
            if let Some(line) = condition.find(item, &lines) {
                found_unique |= unique;
                if !found.contains(&line) {
                    found.push(line);
                }
            } else if self.all && !unique {
                return Vec::new();
            }
        }
        if self.all && has_unique && !found_unique {
            return Vec::new();
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::craft_check::{SAMPLE, Settings};

    fn pick(field: Field, text: &str) -> Pick {
        Pick {
            entry: Entry::custom(field, text).unwrap(),
            minimum: String::new(),
        }
    }

    fn custom(text: &str) -> Pick {
        pick(Field::Tooltip, text)
    }

    fn modifier(name: &str, min: &str) -> Pick {
        let entry = Catalog::bundled()
            .unwrap()
            .entries
            .into_iter()
            .find(|entry| entry.name == name)
            .unwrap();
        Pick {
            entry,
            minimum: min.into(),
        }
    }

    fn inspect(selection: &Selection, item: &str) -> Vec<String> {
        let item = ItemSnapshot::parse(item).unwrap();
        selection
            .compile()
            .unwrap()
            .matching_lines(&item)
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn selects_mods_with_minimums_and_checks_all_on_one_item() {
        let mut selection = Selection {
            all: true,
            picks: vec![modifier("Dexterity", "21"), modifier("Attack Speed", "26")],
        };
        assert_eq!(
            inspect(&selection, SAMPLE),
            ["+21 to Dexterity", "26% increased Attack Speed"]
        );
        assert!(inspect(&selection, &SAMPLE.replace("+21", "+20")).is_empty());
        assert_eq!(inspect(&selection, &SAMPLE.replace("+21", "+22")).len(), 2);
        assert!(selection.game_search().is_ok());
        selection.all = false;
        assert_eq!(
            inspect(&selection, &SAMPLE.replace("+21", "+20")),
            ["26% increased Attack Speed"]
        );
        selection.picks[0].minimum = "NaN".into();
        assert!(selection.compile().is_err());
    }

    #[test]
    fn multi_value_catalog_rows_match_ranges_in_both_outputs() {
        let mut selection = Selection {
            all: false,
            picks: vec![Pick {
                entry: Entry {
                    name: "Added Lightning Damage".into(),
                    category: "Gear mods".into(),
                    class: String::new(),
                    field: Field::Modifier,
                    template: "Adds {value} to {value} Lightning Damage".into(),
                    game_search: true,
                },
                minimum: String::new(),
            }],
        };
        assert_eq!(
            inspect(&selection, SAMPLE),
            ["Adds 8 to 22 Lightning Damage"]
        );
        assert!(inspect(&selection, &SAMPLE.replace("to 22", "to high")).is_empty());
        let search = selection.game_search().unwrap();
        let regex = Regex::new(search.trim_matches('"')).unwrap();
        assert!(regex.is_match("Adds 8 to 22 Lightning Damage"));
        assert!(!regex.is_match("Adds 8 to 22 Fire Damage"));
        assert!(!selection.picks[0].entry.supports_minimum());
        selection.picks[0].minimum = "12".into();
        assert!(selection.compile().is_err());
        assert!(selection.game_search().is_err());
    }

    #[test]
    fn game_export_matches_whole_number_minimums_across_digit_boundaries() {
        for minimum in [0, 1, 9, 10, 29, 30, 99, 101, 999, 1_000] {
            let selection = Selection {
                all: false,
                picks: vec![modifier("Fire Resistance", &minimum.to_string())],
            };
            let search = selection.game_search().unwrap();
            let regex = Regex::new(search.trim_matches('"')).unwrap();
            for roll in -1..=1_005 {
                assert_eq!(
                    regex.is_match(&format!("+{roll}% to Fire Resistance")),
                    roll >= minimum
                );
            }
            assert!(regex.is_match(&format!("+{minimum}.5% to Fire Resistance")));
            assert!(!regex.is_match(&format!("+{minimum}% to Cold Resistance")));
        }
        let selection = Selection {
            all: false,
            picks: vec![modifier("Fire Resistance", "29.5")],
        };
        assert!(selection.compile().is_ok());
        assert!(selection.game_search().is_err());
    }

    #[test]
    fn exact_unique_names_are_alternatives_and_cannot_match_body_text() {
        let mut selection = Selection {
            all: true,
            picks: vec![
                pick(Field::Unique, "Compass [Test]"),
                pick(Field::Unique, "Broken Compass"),
                pick(Field::Base, "Test Bow"),
                modifier("Attack Speed", "26"),
            ],
        };
        let item = "Item Class: Bows\nRarity: Unique\nCompass [Test]\nTest Bow\n--------\nItem Level: 35\n--------\n26% increased Attack Speed\n--------\nBroken Compass";
        assert_eq!(
            inspect(&selection, item),
            ["Compass [Test]", "Test Bow", "26% increased Attack Speed"]
        );
        assert!(inspect(&selection, &item.replace("Rarity: Unique", "Rarity: Rare")).is_empty());
        assert!(inspect(&selection, &item.replace("Compass [Test]", "Other Bow")).is_empty());
        assert!(inspect(&selection, &format!("{item}\n--------\nUnidentified")).is_empty());
        selection.picks[3].minimum.clear();
        assert!(
            selection
                .game_search()
                .unwrap_err()
                .to_string()
                .contains("scope")
        );
    }

    #[test]
    fn game_export_preserves_any_and_all_and_counts_the_entire_input() {
        let mut selection = Selection {
            all: false,
            picks: vec![custom("b (test)"), custom("a.")],
        };
        assert_eq!(selection.game_search().unwrap(), r#""^(a\.|b \(test\))$""#);
        selection.all = true;
        assert_eq!(
            selection.game_search().unwrap(),
            r#""^a\.$" "^b \(test\)$""#
        );
        selection.all = false;
        for (len, expected) in [
            (45, 49),
            (46, 50),
            (47, 51),
            (245, 249),
            (246, 250),
            (247, 251),
        ] {
            selection.picks = if len > ENTRY_LIMIT {
                // The shared prefix is factored, but both exact alternatives still contribute.
                vec![custom(&"x".repeat(120)), custom(&"y".repeat(len - 123))]
            } else {
                vec![custom(&"x".repeat(len))]
            };
            assert_eq!(game_size(&selection.game_search().unwrap()), expected);
        }
        selection.picks = vec![custom(&"🧪".repeat(23))];
        assert_eq!(
            game_size(&selection.game_search().unwrap()),
            COMPAT_GAME_LIMIT
        );
        selection.picks = vec![custom(r#"with a "quote""#)];
        assert!(selection.game_search().is_err());
        selection.picks = vec![modifier("Fire Resistance", "")];
        assert!(game_size(&selection.game_search().unwrap()) <= COMPAT_GAME_LIMIT);
        selection.all = false;
        selection.picks.push(modifier("Cold Resistance", ""));
        let compact = selection.game_search().unwrap();
        let pattern = Regex::new(compact.trim_matches('"')).unwrap();
        assert!(pattern.is_match("+12% to Fire Resistance"));
        assert!(pattern.is_match("+22% to Cold Resistance"));
        assert!(!pattern.is_match("+22% to Chaos Resistance"));
        assert!(!pattern.is_match("Grants +22% to Cold Resistance"));
    }

    #[test]
    fn applies_the_overlay_byte_limit_and_reads_legacy_and_builder_settings() {
        let mut selection = Selection {
            all: false,
            picks: (0..12)
                .map(|index| custom(&format!("{index:02}{}", "x".repeat(158))))
                .collect(),
        };
        selection.picks.push(custom(&"é".repeat(45)));
        assert_eq!(
            overlay_size(&selection.expressions().unwrap()),
            OVERLAY_LIMIT
        );
        assert!(selection.compile().is_ok());
        selection.picks.last_mut().unwrap().entry.template.push('x');
        assert!(selection.compile().is_err());

        let old: Settings =
            serde_json::from_str(r#"{"name":"Example","pattern":"Dexterity"}"#).unwrap();
        assert!(old.selection.is_none());
        assert!(old.target().is_ok());
        let builder = Settings {
            name: "Example".into(),
            selection: Some(Selection {
                all: false,
                picks: vec![modifier("Dexterity", "20")],
            }),
            ..Settings::default()
        };
        let encoded = serde_json::to_string(&builder).unwrap();
        let reloaded = serde_json::from_str::<Settings>(&encoded).unwrap();
        assert!(reloaded == builder);
        assert_eq!(
            reloaded.target().unwrap().inspect(SAMPLE),
            Some(crate::craft_check::ResultText::Match(
                "+21 to Dexterity".into()
            ))
        );
        assert!(!encoded.contains("Storm String"));
    }
}
