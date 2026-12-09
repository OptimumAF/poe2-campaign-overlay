use std::{
    collections::BTreeMap,
    fmt::Write,
    io,
    path::Path,
    sync::{Arc, LazyLock},
};

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::{
    item_inspection::{Inspection, ItemKind, ItemSnapshot},
    storage,
};

pub const MAX_RULE_TEXT: usize = 4096;
pub const MAX_TABLETS: usize = 8;
const MAX_RULES: usize = 20;
const MAX_PROFILES: usize = 24;
const SEARCH_LIMIT: usize = 50;
const PROFILE_FILE_LIMIT: u64 = 2 * 1024 * 1024;

const RECOVERY: &str = "Recovery-dependent";
const TOLERANT: &str = "Recovery-tolerant";
const RECOVERY_RULES: &str = "avoid: {roll}% less Recovery Rate of Life and Energy Shield >= 25\ncaution: cannot regenerate\ndesirable: waystone drop chance";
const TOLERANT_RULES: &str = "caution: {roll}% less Recovery Rate of Life and Energy Shield >= 40\ndesirable: waystone drop chance";

static PRINTED_RANGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"([0-9])\([+-]?[0-9]+(?:\.[0-9]+)?\s*[-–—]\s*[+-]?[0-9]+(?:\.[0-9]+)?\)")
        .expect("advanced copy range")
});

#[derive(Clone, Serialize, Deserialize)]
pub struct Profiles(BTreeMap<String, String>);

impl Default for Profiles {
    fn default() -> Self {
        Self(BTreeMap::from([
            (RECOVERY.into(), RECOVERY_RULES.into()),
            (TOLERANT.into(), TOLERANT_RULES.into()),
        ]))
    }
}

impl Profiles {
    pub fn load(path: Option<&Path>) -> io::Result<Self> {
        let Some(path) = path else {
            return Ok(Self::default());
        };
        if path
            .metadata()
            .is_ok_and(|file| file.len() > PROFILE_FILE_LIMIT)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Waystone profiles are too large to load.",
            ));
        }
        let Some(profiles): Option<Self> = storage::read(path)? else {
            return Ok(Self::default());
        };
        if profiles.0.len() > MAX_PROFILES
            || profiles
                .0
                .iter()
                .any(|(name, text)| !valid_name(name) || Rules::parse(text).is_err())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "A saved Waystone profile is invalid.",
            ));
        }
        Ok(profiles)
    }

    pub fn list(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    pub fn rules(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    pub fn save_profile(&mut self, path: Option<&Path>, name: &str, text: &str) -> io::Result<()> {
        let name = name.trim();
        if !valid_name(name) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Enter a profile name up to 80 characters.",
            ));
        }
        Rules::parse(text).map_err(|reason| io::Error::new(io::ErrorKind::InvalidInput, reason))?;
        let mut next = if path.is_some() {
            Self::load(path)?
        } else {
            self.clone()
        };
        if next.0.len() >= MAX_PROFILES && !next.0.contains_key(name) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "All 24 profile slots are in use. Choose an existing name to update it.",
            ));
        }
        next.0.insert(name.into(), text.into());
        if let Some(path) = path {
            storage::write(path, &next)?;
        }
        *self = next;
        Ok(())
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.encode_utf16().count() <= 80 && !name.chars().any(char::is_control)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Effect {
    Avoid,
    Caution,
    Desirable,
}

impl Effect {
    fn label(self) -> &'static str {
        match self {
            Self::Avoid => "Avoid",
            Self::Caution => "Caution",
            Self::Desirable => "Desirable",
        }
    }
}

#[derive(Debug)]
struct Threshold {
    operator: &'static str,
    limit: f64,
}

impl Threshold {
    fn passes(&self, value: f64) -> bool {
        match self.operator {
            ">=" => value >= self.limit,
            "<=" => value <= self.limit,
            ">" => value > self.limit,
            _ => value < self.limit,
        }
    }
}

#[derive(Debug)]
struct Term {
    literal: String,
    numeric: Option<(Regex, Threshold)>,
}

impl Term {
    fn parse(text: &str) -> Result<Self, &'static str> {
        let mut literal = text.trim();
        let mut numeric = None;
        for operator in [">=", "<=", ">", "<"] {
            let delimiter = format!(" {operator} ");
            if let Some((pattern, limit)) = literal.rsplit_once(&delimiter) {
                let limit = limit
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite() && n.abs() <= 1_000_000.0)
                    .ok_or("Enter a numeric threshold after the comparison operator.")?;
                let (prefix, suffix) = pattern
                    .split_once("{roll}")
                    .ok_or("Put {roll} where the modifier shows its number.")?;
                if prefix.contains(['{', '}'])
                    || suffix.contains(['{', '}'])
                    || prefix.trim().is_empty() && suffix.trim().is_empty()
                {
                    return Err("Use one {roll} placeholder with identifying modifier text.");
                }
                let compiled = format!(
                    "{}(?P<roll>[+-]?[0-9]{{1,9}}(?:\\.[0-9]{{1,4}})?){}",
                    regex::escape(&prefix.to_ascii_lowercase()),
                    regex::escape(&suffix.to_ascii_lowercase())
                );
                numeric = Some((
                    Regex::new(&compiled).map_err(|_| "Invalid numeric modifier pattern.")?,
                    Threshold { operator, limit },
                ));
                literal = pattern;
                break;
            }
        }
        if literal.chars().count() < 4
            || literal.chars().count() > 180
            || literal.contains(['<', '>', '&'])
            || numeric.is_none() && literal.contains(['{', '}'])
        {
            return Err(
                "Use 4–180 characters of copied modifier text, with a threshold only after {roll}.",
            );
        }
        Ok(Self {
            literal: literal.to_ascii_lowercase(),
            numeric,
        })
    }

    fn test(&self, line: &str) -> Option<Observation> {
        let Some((pattern, threshold)) = &self.numeric else {
            return line
                .contains(&self.literal)
                .then_some(Observation::Presence);
        };
        let capture = pattern.captures(line)?.name("roll")?;
        let before = line[..capture.start()].chars().next_back();
        let after = line[capture.end()..].chars().next();
        let part_of_number = |c: char| c.is_ascii_digit() || matches!(c, '.' | '+' | '-');
        if before.is_some_and(part_of_number) || after.is_some_and(part_of_number) {
            return None;
        }
        let value = capture.as_str().parse::<f64>().ok()?;
        Some(Observation::Roll {
            value,
            passes: threshold.passes(value),
        })
    }

    fn detail(&self, observation: Observation) -> String {
        match (observation, &self.numeric) {
            (Observation::Roll { value, passes }, Some((_, t))) => {
                let relation = if passes { "meets" } else { "outside" };
                format!(
                    " · roll {value} · {relation} threshold {} {}",
                    t.operator, t.limit
                )
            }
            _ => String::new(),
        }
    }
}

#[derive(Clone, Copy)]
enum Observation {
    Presence,
    Roll { value: f64, passes: bool },
}

impl Observation {
    fn matches(self) -> bool {
        !matches!(self, Self::Roll { passes: false, .. })
    }
}

#[derive(Debug)]
struct Rule {
    line: usize,
    effect: Effect,
    terms: Vec<Term>,
}

#[derive(Debug)]
pub struct Rules(Vec<Rule>);

impl Rules {
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.encode_utf16().take(MAX_RULE_TEXT + 1).count() > MAX_RULE_TEXT {
            return Err("Rule text exceeds 4,096 characters.".into());
        }
        let mut rules = Vec::new();
        for (index, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let number = index + 1;
            let (effect, terms) = line.split_once(':').ok_or_else(|| {
                format!("Line {number}. Start with avoid:, caution: or desirable:.")
            })?;
            let effect = match effect.trim().to_ascii_lowercase().as_str() {
                "avoid" => Effect::Avoid,
                "caution" => Effect::Caution,
                "desirable" => Effect::Desirable,
                _ => return Err(format!("Line {number}. Use avoid, caution or desirable.")),
            };
            let terms = terms
                .split(" & ")
                .map(Term::parse)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| format!("Line {number}. {error}"))?;
            if terms.len() > 4 {
                return Err(format!("Line {number}. Combine up to four conditions."));
            }
            rules.push(Rule {
                line: number,
                effect,
                terms,
            });
        }
        if rules.is_empty() || rules.len() > MAX_RULES {
            return Err("Enter 1–20 rules, one per line.".into());
        }
        Ok(Self(rules))
    }

    pub fn labels(&self) -> impl Iterator<Item = String> + '_ {
        self.0.iter().map(|rule| {
            format!(
                "Line {} · {} · {}",
                rule.line,
                rule.effect.label(),
                rule.terms[0].literal
            )
        })
    }

    pub fn stash_search(&self, index: usize) -> Result<String, &'static str> {
        let rule = self.0.get(index).ok_or("Choose a rule to copy.")?;
        let [term] = rule.terms.as_slice() else {
            return Err(
                "Combined rules stay in Waystone Check. Stash search checks individual items.",
            );
        };
        if term.numeric.is_some() {
            return Err(
                "Threshold rules stay in Waystone Check. This search copies literal text only.",
            );
        }
        if !term
            .literal
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " +%-',.".contains(c))
        {
            return Err("This rule has punctuation that the supported stash search cannot copy.");
        }
        let search = format!("\"{}\"", regex::escape(&term.literal));
        if search.len() > SEARCH_LIMIT {
            return Err("This phrase exceeds the 50-character search limit used here.");
        }
        Ok(search)
    }
}

#[derive(Default)]
pub struct Items {
    waystone: Option<Arc<ItemSnapshot>>,
    tablets: Vec<Arc<ItemSnapshot>>,
}

impl Items {
    pub fn paste(
        &mut self,
        expected: ItemKind,
        read: impl FnOnce() -> Option<String>,
    ) -> Result<(), String> {
        let mut inspection = Inspection::default();
        inspection
            .inspect_once(read)
            .map_err(|error| error.to_string())?;
        let item = inspection.current().ok_or("Copy an item first.")?;
        if item.kind != expected {
            return Err(match expected {
                ItemKind::Waystone => "Copy a Waystone for this slot.",
                _ => "Copy a Tablet for this slot.",
            }
            .into());
        }
        self.add(item)
    }

    pub fn add(&mut self, item: Arc<ItemSnapshot>) -> Result<(), String> {
        match item.kind {
            ItemKind::Waystone => self.waystone = Some(item),
            ItemKind::Tablet if self.tablets.len() < MAX_TABLETS => self.tablets.push(item),
            ItemKind::Tablet => return Err("Remove a Tablet before adding another.".into()),
            ItemKind::Other => return Err("Copy a Waystone or Tablet for this check.".into()),
        }
        Ok(())
    }

    pub fn input_count(&self) -> (bool, usize) {
        (self.waystone.is_some(), self.tablets.len())
    }

    pub fn source_item(&self) -> Option<Arc<ItemSnapshot>> {
        self.waystone
            .clone()
            .or_else(|| self.tablets.last().cloned())
    }

    pub fn remove_last(&mut self) {
        self.tablets.pop();
    }

    pub fn report(&self, name: &str, rules: &Rules) -> String {
        let mut list = String::new();
        let mut lines = Vec::new();
        let mut unidentified = false;
        for (index, item) in self.waystone.iter().chain(&self.tablets).enumerate() {
            let label = if item.kind == ItemKind::Waystone {
                "Waystone".into()
            } else {
                format!("Tablet {}", index + usize::from(self.waystone.is_none()))
            };
            let name = &item.name.value;
            let _ = writeln!(list, "{label} · {name}");
            if item.unidentified.is_some() {
                unidentified = true;
                list.push_str("  Unidentified. Modifier information is incomplete.\n");
            }
            add_lines(&mut lines, item, name);
        }
        if self.waystone.is_none() {
            list.push_str(
                "Hover a Waystone in PoE 2 and copy it with Ctrl+C. Then select Paste Waystone.\n",
            );
        }

        let mut matched: [String; 3] = Default::default();
        let mut outside_threshold = String::new();
        for rule in &rules.0 {
            let mut hits = Vec::with_capacity(rule.terms.len());
            for term in &rule.terms {
                let mut first = None;
                let mut outside = None;
                for line in &mut lines {
                    let Some(observed) = term.test(&line.normalized) else {
                        continue;
                    };
                    line.reviewed = true;
                    if observed.matches() && first.is_none() {
                        first = Some((line.name, line.raw, observed));
                    } else if !observed.matches() && outside.is_none() {
                        outside = Some((line.name, line.raw, observed));
                    }
                }
                if let Some((name, raw, observed)) = first {
                    hits.push((name, raw, term.detail(observed)));
                } else if let Some((name, raw, observed)) = outside {
                    let _ = writeln!(
                        outside_threshold,
                        "Line {} · {name} · “{raw}”{}",
                        rule.line,
                        term.detail(observed)
                    );
                }
            }
            if hits.len() == rule.terms.len() {
                let evidence = &mut matched[rule.effect as usize];
                let _ = writeln!(
                    evidence,
                    "{} · rule on line {}",
                    rule.effect.label(),
                    rule.line
                );
                for (name, raw, detail) in hits {
                    let _ = writeln!(evidence, "  {name} · “{raw}”{detail}");
                }
            }
        }
        let unknown: Vec<_> = lines.iter().filter(|line| !line.reviewed).collect();
        let needs_review = unidentified || self.waystone.is_none() || !unknown.is_empty();
        let verdict = match (
            matched.each_ref().map(|evidence| !evidence.is_empty()),
            needs_review,
        ) {
            ([true, _, _], _) => "Avoid",
            ([_, true, _], _) => "Caution",
            (_, _) if self.waystone.is_none() => "Waiting for a Waystone",
            (_, true) => "Review required",
            ([_, _, true], false) => "Desirable rule matched",
            _ => "No rule triggered",
        };
        let mut out = format!("{verdict} · {name}\n");
        if needs_review && matches!(verdict, "Avoid" | "Caution") {
            out.push_str("Other item data still needs review.\n");
        }
        if matched.iter().any(|evidence| !evidence.is_empty()) {
            out.push_str("\nMatched rules\n");
            for evidence in matched {
                out.push_str(&evidence);
            }
        }
        let _ = writeln!(out, "\nItems checked\n{list}");
        if !outside_threshold.is_empty() {
            let _ = writeln!(out, "Outside thresholds\n{outside_threshold}");
        }
        if !unknown.is_empty() {
            out.push_str("\nCopied lines outside this profile\n");
            let length = unknown.len();
            for line in unknown.into_iter().take(30) {
                let _ = writeln!(out, "• {} · {}", line.name, line.raw);
            }
            if length > 30 {
                let _ = writeln!(out, "• {} more copied lines require review.", length - 30);
            }
        }
        out.push_str("\nOnly the pasted items and this profile were checked.");
        out
    }
}

struct Line<'a> {
    name: &'a str,
    raw: &'a str,
    normalized: String,
    reviewed: bool,
}

fn add_lines<'a>(lines: &mut Vec<Line<'a>>, item: &'a ItemSnapshot, name: &'a str) {
    let raw: Vec<_> = item.raw().lines().collect();
    let mods = item
        .modifiers
        .iter()
        .flat_map(|modifier| modifier.lines.iter());
    for (&index, reviewed) in mods
        .chain(&item.unrecognized)
        .map(|index| (index, false))
        .chain(item.properties.iter().map(|index| (index, true)))
    {
        let text = raw[index - 1].trim();
        if text
            == "Can be used in a Map Device, allowing you to enter a Map. Waystones can only be used once."
        {
            continue;
        }
        let normalized = PRINTED_RANGE
            .replace_all(text, "$1")
            .replace('−', "-")
            .to_ascii_lowercase();
        lines.push(Line {
            name,
            raw: text,
            normalized,
            reviewed,
        });
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const WAYSTONE: &str = "Item Class: Waystones\nRarity: Magic\nTest Waystone (Tier 5)\n--------\nWaystone Drop Chance: +10%\n--------\nItem Level: 73\n--------\n{ Suffix Modifier \"Test Recovery\" (Tier: 2) }\nPlayers have 30(24-34)% less Recovery Rate of Life and Energy Shield";
    pub(crate) const TABLET: &str = "Item Class: Tablets\nRarity: Magic\nTest Storm Tablet\n--------\nTablet Uses Remaining: 2\n--------\nItem Level: 72\n--------\n{ Prefix Modifier \"Test Resistance\" (Tier: 2) }\nPlayers have -10% to Maximum Resistances";

    #[test]
    fn compares_profiles_without_losing_the_rolled_value_or_boundary() {
        let mut items = Items::default();
        items
            .paste(ItemKind::Waystone, || Some(WAYSTONE.into()))
            .unwrap();
        let profiles = Profiles::default();
        let run = |name| items.report(name, &Rules::parse(profiles.rules(name).unwrap()).unwrap());
        let recovery = run(RECOVERY);
        assert!(recovery.starts_with("Avoid · Recovery-dependent"));
        assert!(recovery.contains("30(24-34)% less Recovery Rate"));
        assert!(recovery.contains("roll 30 · meets threshold >= 25"));
        let tolerant = run(TOLERANT);
        assert!(tolerant.starts_with("Desirable rule matched · Recovery-tolerant"));
        assert!(tolerant.contains("roll 30 · outside threshold >= 40"));
        let boundary =
            Rules::parse("avoid: {roll}% less Recovery Rate of Life and Energy Shield > 30")
                .unwrap();
        let boundary = items.report("Test Boundary", &boundary);
        assert!(boundary.starts_with("No rule triggered"));
        assert!(boundary.contains("roll 30 · outside threshold > 30"));
    }

    #[test]
    fn combines_a_waystone_with_an_explicitly_added_tablet() {
        let mut items = Items::default();
        let rules = Rules::parse("avoid: {roll}% less Recovery Rate of Life and Energy Shield >= 25 & {roll}% to Maximum Resistances <= -10").unwrap();
        items
            .paste(ItemKind::Waystone, || Some(WAYSTONE.into()))
            .unwrap();
        assert!(
            items
                .report("Test Ranger", &rules)
                .starts_with("No rule triggered")
        );
        let reads = std::cell::Cell::new(0);
        items
            .paste(ItemKind::Tablet, || {
                reads.set(reads.get() + 1);
                Some(TABLET.into())
            })
            .unwrap();
        let report = items.report("Test Ranger", &rules);
        assert!(report.starts_with("Avoid"));
        assert!(report.contains("Test Storm Tablet · “Players have -10% to Maximum Resistances” · roll -10 · meets threshold <= -10"));
        assert_eq!(reads.get(), 1);
        assert!(
            items
                .paste(ItemKind::Waystone, || Some(TABLET.into()))
                .is_err()
        );
        assert!(items.report("Test Ranger", &rules).starts_with("Avoid"));
        items.remove_last();
        assert!(
            items
                .report("Test Ranger", &rules)
                .starts_with("No rule triggered")
        );
    }

    #[test]
    fn unidentified_items_and_new_modifier_text_require_review() {
        let rules = Rules::parse(TOLERANT_RULES).unwrap();
        let mut items = Items::default();
        assert!(
            items
                .report("Test", &rules)
                .starts_with("Waiting for a Waystone")
        );
        let unidentified = "Item Class: Waystones\nRarity: Rare\nWaystone (Tier 5)\n--------\nItem Level: 70\n--------\nUnidentified";
        items
            .paste(ItemKind::Waystone, || Some(unidentified.into()))
            .unwrap();
        let report = items.report("Test", &rules);
        assert!(report.starts_with("Review required"));
        assert!(report.contains("Unidentified"));
        let novel = format!(
            "{WAYSTONE}\n{{ Resonant Modifier \"Test 1.0\" (Tier: 2) }}\nInstability doubles during a lunar surge"
        );
        items.paste(ItemKind::Waystone, || Some(novel)).unwrap();
        let report = items.report("Test", &rules);
        assert!(report.starts_with("Review required"));
        assert!(report.contains("Instability doubles during a lunar surge"));
        assert!(report.contains("Desirable · rule on line 2"));
    }

    #[test]
    fn generates_only_exact_literal_searches_that_fit() {
        let rules = Rules::parse("avoid: patches of burning ground\ndesirable: +20% monster rarity\ncaution: a wild mock phrase that is much longer than the search box can store\ncaution: avoid monsters & more barrels\ncaution: {roll}% less Recovery >= 30").unwrap();
        assert_eq!(
            rules.stash_search(0).as_deref(),
            Ok("\"patches of burning ground\"")
        );
        let metacharacter = rules.stash_search(1).unwrap();
        assert!(metacharacter.contains(r"\+20%"));
        assert!(rules.stash_search(2).unwrap_err().contains("50-character"));
        assert!(
            rules
                .stash_search(3)
                .unwrap_err()
                .contains("individual items")
        );
        assert!(rules.stash_search(4).unwrap_err().contains("Threshold"));
        assert!(Rules::parse("avoid: recovery > 25").is_err());
        let exactly = format!("desirable: {}", "a".repeat(48));
        assert_eq!(
            Rules::parse(&exactly)
                .unwrap()
                .stash_search(0)
                .unwrap()
                .len(),
            50
        );
    }
}
