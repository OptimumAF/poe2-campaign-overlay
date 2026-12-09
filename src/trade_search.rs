use std::{
    fmt::Write, fs::OpenOptions, io, os::windows::fs::OpenOptionsExt, path::Path, sync::LazyLock,
};

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::{
    item_inspection::{ItemKind, ItemSnapshot, ModifierKind},
    storage,
};

pub const FILE: &str = "trade-searches.json";
pub const TRADE_HOME: &str = "https://www.pathofexile.com/trade2";
pub const FACT_LIMIT: usize = 120;
const MAX_STATS: usize = 48;
const MAX_LISTINGS: usize = 16;
const MAX_BRIEFS: usize = 80;
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_UNDO: usize = 50;

static ROLL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[+-]?(?:[0-9]+(?:\.[0-9]+)?|#)").expect("roll token"));
static ADVANCED_RANGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"([0-9])\s*\([+−-]?\d+(?:\.\d+)?\s*[-–—]\s*[+−-]?\d+(?:\.\d+)?\)")
        .expect("roll tier range")
});
static JOINED_RANGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([0-9])\s*[-–—]\s*([0-9])").expect("paired values"));
static OFFICIAL_LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^https://www\.pathofexile\.com/trade2/search/poe2/(?:[A-Za-z0-9_~-]|%[0-9a-fA-F]{2})+/[A-Za-z0-9]{1,64}/?$")
        .expect("official trade URL")
});

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Origin {
    Property,
    Explicit,
    Implicit,
    Socket,
    Enchant,
    Unknown,
}

impl Origin {
    pub const ALL: [Self; 6] = [
        Self::Explicit,
        Self::Implicit,
        Self::Socket,
        Self::Property,
        Self::Enchant,
        Self::Unknown,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Property => "Item property",
            Self::Explicit => "Explicit",
            Self::Implicit => "Implicit",
            Self::Socket => "Socket",
            Self::Enchant => "Enchant",
            Self::Unknown => "Unclassified",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fact {
    pub text: String,
    pub origin: Origin,
}

impl Fact {
    fn display(&self) -> String {
        format!("{} · {}", self.origin.label(), self.text)
    }

    fn signature(&self) -> (String, Vec<Option<f64>>) {
        let without_tags = self.text.trim_end_matches(|c: char| c.is_whitespace());
        let mut without_tags = without_tags.to_lowercase();
        while let Some((prefix, suffix)) = without_tags.rsplit_once(" (") {
            if !matches!(
                suffix,
                "explicit)"
                    | "implicit)"
                    | "rune)"
                    | "socket)"
                    | "socketed)"
                    | "soul core)"
                    | "talisman)"
                    | "enchant)"
                    | "enchantment)"
                    | "augmented)"
                    | "crafted)"
                    | "fractured)"
                    | "desecrated)"
                    | "mutated)"
                    | "corrupted)"
            ) {
                break;
            }
            without_tags.truncate(prefix.len());
        }
        let without_tiers = ADVANCED_RANGE.replace_all(&without_tags, "$1");
        let joined = JOINED_RANGE.replace_all(&without_tiers, "${1} to ${2}");
        let normalized = joined.replace('−', "-");
        let values = ROLL
            .find_iter(&normalized)
            .map(|token| amount(token.as_str()))
            .collect();
        let pattern = ROLL
            .replace_all(&normalized, |value: &regex::Captures<'_>| {
                if value[0].starts_with('-') { "-#" } else { "#" }
            })
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        (pattern, values)
    }

    pub fn values(&self) -> Vec<Option<f64>> {
        self.signature().1
    }

    /// The stat line without advanced-copy tier annotations, so `10(8-12)` reads `10`.
    /// Source tags such as `(augmented)` stay. The full line, tier ranges included,
    /// remains in the stored fact, the Wanted stats row, Copy brief and the reports.
    pub fn without_tier_ranges(&self) -> String {
        ADVANCED_RANGE.replace_all(&self.text, "$1").into_owned()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ItemFacts {
    name: String,
    pub class: String,
    pub base: String,
    facts: Vec<Fact>,
    incomplete: bool,
}

impl ItemFacts {
    pub fn from_snapshot(item: &ItemSnapshot) -> Result<Self, &'static str> {
        if item.kind != ItemKind::Other || item.rarity.value != "Rare" {
            return Err(
                "Copy a rare item, or enter the class, base and desired stats in a new brief.",
            );
        }
        let copy = item.raw().lines().collect::<Vec<_>>();
        let read = |line: usize, origin| Fact {
            text: copy[line - 1].trim().into(),
            origin,
        };
        let modifiers = item.modifiers.iter().flat_map(|modifier| {
            let origin = match modifier.kind {
                ModifierKind::Explicit => Origin::Explicit,
                ModifierKind::Implicit => Origin::Implicit,
                ModifierKind::Socket => Origin::Socket,
                ModifierKind::Enchant => Origin::Enchant,
                ModifierKind::Unknown => Origin::Unknown,
            };
            modifier.lines.iter().map(move |&line| (line, origin))
        });
        let facts = item
            .properties
            .iter()
            .copied()
            .map(|line| (line, Origin::Property))
            .chain(modifiers)
            .take(MAX_STATS + 1)
            .map(|(line, origin)| read(line, origin))
            .collect::<Vec<_>>();
        let incomplete =
            item.unidentified.is_some() || !item.unrecognized.is_empty() || facts.len() > MAX_STATS;
        Ok(Self {
            name: bounded(&item.name.value, FACT_LIMIT)?.into(),
            class: bounded(&item.class.value, FACT_LIMIT)?.into(),
            base: item
                .base
                .as_ref()
                .map_or("", |base| base.value.as_str())
                .into(),
            incomplete,
            facts: facts.into_iter().take(MAX_STATS).collect(),
        })
    }

    pub fn title(&self) -> String {
        if self.base.is_empty() || self.base == self.name {
            self.name.clone()
        } else {
            format!("{} · {}", self.name, self.base)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Range {
    pub min: Option<f64>,
    pub max: Option<f64>,
}

/// The roll bound a player corrects to recover from a `RangeError`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bound {
    Min,
    Max,
}

/// Why a drafted roll range was rejected, and which bound needs the correction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeError {
    /// One bound is not a number. The other one parsed or was blank.
    NotNumber(Bound),
    /// Neither bound is a number. Recovery starts at Minimum, in reading order.
    NeitherNumber,
    /// Both are numbers, but Minimum is above Maximum. Recovery starts at Minimum,
    /// in reading order, so an inverted pair always lands in the same field.
    Inverted,
}

impl RangeError {
    /// The field that receives focus for recovery.
    pub fn bound(self) -> Bound {
        match self {
            Self::NotNumber(bound) => bound,
            Self::NeitherNumber | Self::Inverted => Bound::Min,
        }
    }
}

impl std::fmt::Display for RangeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotNumber(Bound::Min) => {
                "Minimum roll is not a number. Enter a number, or leave it blank for no lower limit."
            }
            Self::NotNumber(Bound::Max) => {
                "Maximum roll is not a number. Enter a number, or leave it blank for no upper limit."
            }
            Self::NeitherNumber => {
                "Minimum and Maximum roll are not numbers. Enter numbers, or leave them blank."
            }
            Self::Inverted => "Minimum roll is above Maximum roll. Lower Minimum or raise Maximum.",
        })
    }
}

impl Range {
    pub fn parse(min: &str, max: &str) -> Result<Self, RangeError> {
        // `None` is a bound that is not a number. Blank is a valid open bound.
        let parse = |text: &str| {
            if text.trim().is_empty() {
                Some(None)
            } else {
                amount(text).map(Some)
            }
        };
        let (min, max) = match (parse(min), parse(max)) {
            (Some(min), Some(max)) => (min, max),
            (None, Some(_)) => return Err(RangeError::NotNumber(Bound::Min)),
            (Some(_), None) => return Err(RangeError::NotNumber(Bound::Max)),
            (None, None) => return Err(RangeError::NeitherNumber),
        };
        if matches!((min, max), (Some(min), Some(max)) if min > max) {
            return Err(RangeError::Inverted);
        }
        Ok(Self { min, max })
    }

    fn contains(self, value: Option<f64>) -> bool {
        self == Self::default()
            || value.is_some_and(|value| {
                self.min.is_none_or(|min| value >= min) && self.max.is_none_or(|max| value <= max)
            })
    }

    fn describe(self) -> String {
        match (self.min, self.max) {
            (None, None) => "any".into(),
            (Some(min), None) => format!("≥ {min}"),
            (None, Some(max)) => format!("≤ {max}"),
            (Some(min), Some(max)) => format!("{min}–{max}"),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Criterion {
    pub fact: Fact,
    pub required: bool,
    pub ranges: Vec<Range>,
}

impl Criterion {
    fn new(fact: Fact, required: bool) -> Self {
        let ranges = vec![Range::default(); fact.values().len()];
        Self {
            fact,
            ranges,
            required,
        }
    }

    pub fn details(&self) -> String {
        format!("{}{}", self.fact.display(), self.bounds())
    }

    /// Sets the requirement and, for one roll, its bounds. `Brief::update_stat`
    /// records undo around this; the trade editor also uses it to preview a row.
    pub fn apply(&mut self, required: bool, roll: Option<(usize, Range)>) {
        self.required = required;
        if let Some((axis, range)) = roll
            && let Some(old) = self.ranges.get_mut(axis)
        {
            *old = range;
        }
    }

    /// The Wanted stats row. Requirement and bounds come first, so a narrow list
    /// clips the end of a long stat line instead of the thresholds the player set.
    pub fn list_label(&self) -> String {
        let requirement = if self.required {
            "Required"
        } else {
            "Optional"
        };
        match self.bound_summary() {
            Some(bounds) => format!("{requirement} {bounds} · {}", self.fact.display()),
            None => format!("{requirement} · {}", self.fact.display()),
        }
    }

    /// One entry per roll in order, such as `≥ 13 / any`, or `None` when unbounded.
    fn bound_summary(&self) -> Option<String> {
        if self.ranges.iter().all(|range| *range == Range::default()) {
            return None;
        }
        Some(
            self.ranges
                .iter()
                .map(|range| range.describe())
                .collect::<Vec<_>>()
                .join(" / "),
        )
    }

    fn bounds(&self) -> String {
        self.bound_summary()
            .map_or_else(String::new, |ranges| format!(" [bounds: {ranges}]"))
    }

    fn evaluate(&self, item: &ItemFacts) -> (bool, String) {
        let (pattern, _) = self.fact.signature();
        let mut hits = item.facts.iter().filter_map(|fact| {
            if fact.origin != self.fact.origin {
                return None;
            }
            let (candidate, values) = fact.signature();
            (pattern == candidate).then_some((fact, values))
        });
        match (hits.next(), hits.next()) {
            (Some((fact, values)), None) => {
                let in_range = values.len() == self.ranges.len()
                    && self
                        .ranges
                        .iter()
                        .zip(values)
                        .all(|(range, value)| range.contains(value));
                let verdict = if in_range { "Match" } else { "Outside bounds" };
                (in_range, format!("{verdict} · {}", fact.text))
            }
            (Some(_), Some(_)) => (
                false,
                "Multiple matching lines · verify rolls separately".into(),
            ),
            _ if item.incomplete => (false, "Unconfirmed in this copy".into()),
            _ => (false, "Missing matching text from this source".into()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Price {
    amount: f64,
    currency: String,
}

impl Price {
    pub fn parse(text: &str) -> Result<Self, &'static str> {
        let (number, currency) = text
            .trim()
            .split_once(char::is_whitespace)
            .ok_or("Enter an amount and a currency, e.g. 4 Exalted Orbs.")?;
        let amount = amount(number)
            .filter(|value| *value > 0.0)
            .ok_or("The amount must be a positive number.")?;
        let currency = required(currency, 50, "Enter a currency name.")?;
        Ok(Self { amount, currency })
    }

    pub fn display(&self) -> String {
        format!("{} {}", self.amount, self.currency)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Listing {
    item: ItemFacts,
    price: Price,
    league: String,
    date: String,
    source: String,
}

impl Listing {
    pub fn new(
        item: ItemFacts,
        price: &str,
        league: &str,
        date: &str,
        source: &str,
    ) -> Result<Self, &'static str> {
        let league = required(league, FACT_LIMIT, "Enter the listing's league.")?;
        let source = required(source, 300, "Enter where you saw the listing.")?;
        let date = date.trim();
        if !valid_date(date) {
            return Err("Enter the listing date as a valid YYYY-MM-DD date.");
        }
        Ok(Self {
            item,
            price: Price::parse(price)?,
            league,
            date: date.into(),
            source,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StatEdit {
    index: usize,
    required: bool,
    ranges: Vec<Range>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Brief {
    pub id: u64,
    revision: u64,
    pub retired: bool,
    pub name: String,
    pub class: String,
    pub base: String,
    pub league: String,
    pub ssf: bool,
    pub budget: Option<Price>,
    pub url: String,
    pub stats: Vec<Criterion>,
    listings: Vec<Listing>,
    undo: Vec<StatEdit>,
}

impl Brief {
    pub fn new(league: String, ssf: bool) -> Self {
        Self {
            league,
            ssf,
            ..Self::default()
        }
    }

    pub fn use_item(&mut self, facts: ItemFacts) {
        self.name = facts.name;
        self.class = facts.class;
        self.base = facts.base;
        self.stats = facts
            .facts
            .into_iter()
            .map(|fact| {
                let required = fact.origin == Origin::Explicit;
                Criterion::new(fact, required)
            })
            .collect();
        self.undo.clear();
    }

    pub fn add_stat(&mut self, origin: Origin, text: &str) -> Result<usize, &'static str> {
        if self.stats.len() >= MAX_STATS {
            return Err("This brief has reached its stat limit.");
        }
        let text = required(text, 240, "Enter a stat or property.")?;
        let fact = Fact { origin, text };
        if fact.values().len() > 12 {
            return Err("Enter a stat with up to 12 numeric values.");
        }
        let index = self.stats.len();
        self.stats.push(Criterion::new(fact, true));
        Ok(index)
    }

    pub fn update_stat(&mut self, index: usize, required: bool, roll: Option<(usize, Range)>) {
        let Some(stat) = self.stats.get_mut(index) else {
            return;
        };
        let before = StatEdit {
            index,
            required: stat.required,
            ranges: stat.ranges.clone(),
        };
        stat.apply(required, roll);
        if stat.required != before.required || stat.ranges != before.ranges {
            if self.undo.len() >= MAX_UNDO {
                self.undo.remove(0);
            }
            self.undo.push(before);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn undo(&mut self) -> Option<usize> {
        let edit = self.undo.pop()?;
        let stat = self.stats.get_mut(edit.index)?;
        stat.required = edit.required;
        stat.ranges = edit.ranges;
        Some(edit.index)
    }

    pub fn add_listing(&mut self, listing: Listing) -> Result<(), &'static str> {
        if self.ssf {
            return Err("Switch to a trade league to record an asking price.");
        }
        if self.listings.len() >= MAX_LISTINGS {
            return Err("This brief has reached its listing limit.");
        }
        if self.listings.contains(&listing) {
            return Err("This observation is already recorded.");
        }
        self.listings.push(listing);
        Ok(())
    }

    pub fn directions(&self) -> String {
        let mut out = format!(
            "{}\nLeague: {}\nClass: {}\nBase: {}\n",
            self.name,
            fallback(&self.league, "choose a league"),
            fallback(&self.class, "any class"),
            fallback(&self.base, "any base"),
        );
        if self.ssf {
            out.push_str("Solo Self-Found · wanted item checklist\n");
        } else {
            out.push_str("On official trade, select the league, class and base above. Add only the required stats and bounds. Use optional stats to sort similar items by hand. Verify the source shown on each result.\n");
            if let Some(budget) = &self.budget {
                let _ = writeln!(out, "Budget: {}", budget.display());
            }
        }
        for required in [true, false] {
            let _ = writeln!(
                out,
                "\n{} stats",
                if required { "Required" } else { "Optional" }
            );
            let mut found = false;
            for stat in self.stats.iter().filter(|stat| stat.required == required) {
                found = true;
                let _ = writeln!(out, "• {}", stat.details());
            }
            if !found {
                out.push_str("None\n");
            }
        }
        out
    }

    pub fn report(&self) -> String {
        if self.ssf {
            return self.directions();
        }
        let mut reviewed = self
            .listings
            .iter()
            .map(|listing| {
                let some_identity = !self.class.is_empty() || !self.base.is_empty();
                let same_league = !self.league.is_empty() && equal(&self.league, &listing.league);
                let same_class = self.class.is_empty() || equal(&self.class, &listing.item.class);
                let same_base = self.base.is_empty() || equal(&self.base, &listing.item.base);
                let evaluations = self
                    .stats
                    .iter()
                    .map(|stat| stat.evaluate(&listing.item))
                    .collect::<Vec<_>>();
                let matches_required = self
                    .stats
                    .iter()
                    .zip(&evaluations)
                    .all(|(stat, (matched, _))| !stat.required || *matched);
                let comparable =
                    some_identity && same_league && same_class && same_base && matches_required;
                let matches = evaluations.iter().filter(|(matched, _)| *matched).count();
                (comparable, matches, listing, evaluations)
            })
            .collect::<Vec<_>>();
        reviewed.sort_by_key(|(comparable, matches, _, _)| {
            (std::cmp::Reverse(*comparable), std::cmp::Reverse(*matches))
        });
        let count = reviewed
            .iter()
            .filter(|(comparable, _, _, _)| *comparable)
            .count();
        let mut out = format!(
            "{count} comparable out of {} recorded\n",
            self.listings.len()
        );
        if self.league.is_empty() || (self.class.is_empty() && self.base.is_empty()) {
            out.push_str("Enter the league and an item class or base in Search brief to identify comparables.\n");
        }
        if self.listings.is_empty() {
            out.push_str(
                "Paste an observed item and enter its asking price, league, date and source.\n",
            );
        } else if count < 3 {
            out.push_str(
                "Limited sample. Record more matching examples before drawing a conclusion.\n",
            );
        }
        out.push_str(
            "Prices are manually recorded asks. Review source and date for each listing.\n",
        );
        for (comparable, matches, listing, evaluations) in reviewed {
            let _ = writeln!(
                out,
                "\n{} · {} · {matches}/{} stats match",
                listing.item.title(),
                if comparable {
                    "Comparable"
                } else {
                    "Differs from brief"
                },
                self.stats.len()
            );
            let _ = writeln!(
                out,
                "{} · {} · {} · {}",
                listing.price.display(),
                listing.league,
                listing.date,
                listing.source
            );
            let _ = writeln!(
                out,
                "Class: {} · Base: {}",
                listing.item.class,
                fallback(&listing.item.base, "unconfirmed")
            );
            if !equal(&self.league, &listing.league) {
                out.push_str("League differs from the brief.\n");
            }
            if !self.class.is_empty() && !equal(&self.class, &listing.item.class) {
                out.push_str("Item class differs from the brief.\n");
            }
            if !self.base.is_empty() && !equal(&self.base, &listing.item.base) {
                out.push_str("The copy does not confirm the requested base.\n");
            }
            if let Some(budget) = &self.budget {
                let status = if !equal(&budget.currency, &listing.price.currency) {
                    "Different currency from budget"
                } else if listing.price.amount > budget.amount {
                    "Above budget"
                } else {
                    "Within budget"
                };
                let _ = writeln!(out, "{status}");
            }
            for (stat, (_, reason)) in self.stats.iter().zip(evaluations) {
                let purpose = if stat.required {
                    "Required"
                } else {
                    "Optional"
                };
                let _ = writeln!(out, "{purpose} · {} · {reason}", stat.details());
            }
        }
        out
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    pub briefs: Vec<Brief>,
}

impl Book {
    pub fn load(path: Option<&Path>) -> io::Result<Self> {
        let Some(path) = path else {
            return Ok(Self::default());
        };
        if path
            .metadata()
            .is_ok_and(|file| file.len() > MAX_FILE_BYTES)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Trade search data is too large.",
            ));
        }
        let book: Self = storage::read(path)?.unwrap_or_default();
        Ok(book)
    }

    pub fn save(&mut self, path: Option<&Path>, draft: &mut Brief) -> io::Result<()> {
        // Different companion windows can share the same folder. Reload while holding
        // an exclusive file handle and reject conflicting edits to the same brief.
        let _lock = path
            .map(|path| {
                OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .share_mode(0)
                    .open(path.with_extension("lock"))
            })
            .transpose()?;
        let mut next = match path {
            Some(path) => Self::load(Some(path))?,
            None => Self {
                briefs: self.briefs.clone(),
            },
        };
        let mut saved = draft.clone();
        if saved.id == 0 {
            if next.briefs.len() >= MAX_BRIEFS {
                return Err(io::Error::other("The saved brief limit has been reached."));
            }
            saved.id = next
                .briefs
                .iter()
                .map(|brief| brief.id)
                .max()
                .unwrap_or(0)
                .checked_add(1)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Invalid brief ID."))?;
            saved.revision = 1;
            next.briefs.push(saved.clone());
        } else {
            let current = next
                .briefs
                .iter_mut()
                .find(|brief| brief.id == saved.id)
                .filter(|brief| brief.revision == saved.revision)
                .ok_or_else(|| {
                    io::Error::other(
                        "This brief changed on disk. Reopen it and apply your changes.",
                    )
                })?;
            saved.revision = saved.revision.checked_add(1).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "Invalid brief revision.")
            })?;
            *current = saved.clone();
        }
        if let Some(path) = path {
            if serde_json::to_vec(&next)?.len() as u64 > MAX_FILE_BYTES {
                return Err(io::Error::other("The trade search file is full."));
            }
            storage::write(path, &next)?;
        }
        *self = next;
        *draft = saved;
        Ok(())
    }
}

pub fn official_url(raw: &str) -> Result<&str, &'static str> {
    let url = raw.trim();
    if url.is_empty() {
        return Ok(TRADE_HOME);
    }
    if url.len() <= 512 && OFFICIAL_LINK.is_match(url) {
        // Dot segments and encoded separators can normalize to another site path.
        let league = url
            .strip_prefix("https://www.pathofexile.com/trade2/search/poe2/")
            .and_then(|tail| tail.split('/').next())
            .unwrap_or("");
        let safe = !league.is_empty()
            && league.split('%').skip(1).all(|suffix| {
                suffix
                    .get(..2)
                    .and_then(|encoded| u8::from_str_radix(encoded, 16).ok())
                    .is_some_and(|value| {
                        value >= b' '
                            && !matches!(value, b'.' | b'/' | b'\\' | b'%' | b'?' | b'#' | 127)
                    })
            });
        if safe {
            return Ok(url);
        }
    }
    Err("Use a saved https://www.pathofexile.com/trade2/search/poe2/ link, or leave it blank.")
}

pub fn bounded(text: &str, max: usize) -> Result<&str, &'static str> {
    let text = text.trim();
    if text.chars().count() <= max && !text.chars().any(char::is_control) {
        Ok(text)
    } else {
        Err("One of the fields is too long or contains control characters.")
    }
}

fn required(text: &str, max: usize, message: &'static str) -> Result<String, &'static str> {
    let text = bounded(text, max)?;
    if text.is_empty() {
        Err(message)
    } else {
        Ok(text.into())
    }
}

fn amount(text: &str) -> Option<f64> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite() && value.abs() <= 1_000_000_000.0)
}

fn equal(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn fallback<'a>(value: &'a str, default: &'a str) -> &'a str {
    if value.is_empty() { default } else { value }
}

fn valid_date(date: &str) -> bool {
    let [year, month, day]: [&str; 3] = match date.split('-').collect::<Vec<_>>().try_into() {
        Ok(date) => date,
        Err(_) => return false,
    };
    if year.len() != 4
        || month.len() != 2
        || day.len() != 2
        || ![year, month, day]
            .iter()
            .all(|part| part.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return false;
    }
    let (Ok(year), Ok(month), Ok(day)) =
        (year.parse::<u16>(), month.parse::<u8>(), day.parse::<u8>())
    else {
        return false;
    };
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => 0,
    };
    year > 0 && (1..=days).contains(&day)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const RARE_BOW: &str = concat!(
        "Item Class: Bows\nRarity: Rare\nFixture String\nFixture Bow\n--------\n",
        "Physical Damage: 82-142 (augmented)\nAttacks per Second: 1.25 (augmented)\n",
        "--------\nItem Level: 55\n--------\n",
        "18% increased Attack Speed (implicit)\n--------\n",
        "Adds 7 to 9 Lightning Damage (rune)\n--------\n",
        "{ Prefix Modifier \"Fixture\" (Tier: 3) }\n",
        "25(21-30)% increased Physical Damage\n",
        "{ Prefix Modifier \"Fixture\" (Tier: 3) }\n",
        "Adds 10(8-12) to 21(18-22) Lightning Damage\n",
        "{ Suffix Modifier \"Fixture\" (Tier: 6) }\n",
        "+12 to Dexterity"
    );

    fn facts(raw: &str) -> ItemFacts {
        ItemFacts::from_snapshot(&ItemSnapshot::parse(raw).unwrap()).unwrap()
    }

    fn brief() -> Brief {
        let mut brief = Brief {
            league: "Fixture League".into(),
            ..Brief::default()
        };
        brief.use_item(facts(RARE_BOW));
        brief
    }

    #[test]
    fn relaxes_and_undoes_one_stat_at_a_time_without_combining_sources() {
        let mut brief = brief();
        assert_eq!(brief.stats[0].fact.origin, Origin::Property);
        assert_eq!(brief.stats[0].fact.values(), [Some(82.0), Some(142.0)]);
        assert_eq!(brief.stats[2].fact.origin, Origin::Implicit);
        assert_eq!(brief.stats[3].fact.origin, Origin::Socket);
        assert_eq!(brief.stats[5].fact.origin, Origin::Explicit);
        assert_eq!(brief.stats[5].fact.values(), [Some(10.0), Some(21.0)]);

        brief.update_stat(6, false, None);
        brief.update_stat(5, true, Some((1, Range::parse("20", "24").unwrap())));
        assert!(!brief.stats[6].required);
        assert_eq!(brief.stats[5].ranges[1].min, Some(20.0));
        assert_eq!(brief.undo(), Some(5));
        assert_eq!(brief.stats[5].ranges[1], Range::default());
        assert!(!brief.stats[6].required);
        assert_eq!(brief.undo(), Some(6));
        assert!(brief.stats[6].required);
        assert_eq!(brief.undo(), None);
        assert!(Range::parse("25", "20").is_err());
        assert!(Range::parse("inf", "").is_err());
        // Each rejection names the bound to correct, with field-specific copy.
        for (min, max, error, bound) in [
            ("abc", "24", RangeError::NotNumber(Bound::Min), Bound::Min),
            ("inf", "", RangeError::NotNumber(Bound::Min), Bound::Min),
            ("20", "abc", RangeError::NotNumber(Bound::Max), Bound::Max),
            ("", "NaN", RangeError::NotNumber(Bound::Max), Bound::Max),
            ("abc", "xyz", RangeError::NeitherNumber, Bound::Min),
            ("25", "20", RangeError::Inverted, Bound::Min),
        ] {
            let rejected = Range::parse(min, max).unwrap_err();
            assert_eq!(
                (rejected, rejected.bound()),
                (error, bound),
                "{min:?} {max:?}"
            );
        }
        assert!(
            RangeError::NotNumber(Bound::Max)
                .to_string()
                .starts_with("Maximum roll")
        );
        assert!(RangeError::Inverted.to_string().contains("Lower Minimum"));
        assert_eq!(
            Range::parse(" ", "24"),
            Ok(Range {
                min: None,
                max: Some(24.0)
            })
        );

        let candidate = facts(&RARE_BOW.replace("+12 to Dexterity", "-12 to Dexterity"));
        assert!(!brief.stats[6].evaluate(&candidate).0);
        let candidate = facts(&RARE_BOW.replace(
            "Adds 10(8-12) to 21(18-22) Lightning Damage",
            "Adds 9 to 12 Cold Damage",
        ));
        assert!(!brief.stats[5].evaluate(&candidate).0);
        assert!(brief.stats[3].evaluate(&candidate).0);
    }

    #[test]
    fn wanted_stat_rows_lead_with_requirement_and_every_drafted_bound() {
        let mut brief = brief();
        // Unbounded rows keep their original reading.
        let unbounded = brief.stats[5].list_label();
        assert_eq!(
            unbounded,
            format!("Required · {}", brief.stats[5].fact.display())
        );
        assert!(unbounded.contains("Lightning Damage"));
        brief.update_stat(5, true, Some((0, Range::parse("13", "").unwrap())));
        brief.update_stat(5, true, Some((1, Range::parse("", "27").unwrap())));
        brief.update_stat(6, false, Some((0, Range::parse("10", "15").unwrap())));
        // Bounds precede the stat text, so a narrow list clips the stat name, not them.
        let lightning = brief.stats[5].list_label();
        assert!(
            lightning.starts_with("Required ≥ 13 / ≤ 27 · Explicit · Adds"),
            "{lightning}"
        );
        let dexterity = brief.stats[6].list_label();
        assert!(
            dexterity.starts_with("Optional 10–15 · Explicit · ")
                && dexterity.ends_with("Dexterity"),
            "{dexterity}"
        );
        // The detailed form used for Copy brief and reports is unchanged.
        assert!(brief.stats[6].details().ends_with(" [bounds: 10–15]"));
        // Selected stat drops only advanced-copy tier ranges; values and tags stay.
        let fact = &brief.stats[5].fact;
        assert_eq!(fact.text, "Adds 10(8-12) to 21(18-22) Lightning Damage");
        assert_eq!(fact.without_tier_ranges(), "Adds 10 to 21 Lightning Damage");
        assert_eq!(fact.values(), [Some(10.0), Some(21.0)]);
        assert!(brief.stats[5].details().contains("10(8-12) to 21(18-22)"));
        assert_eq!(
            brief.stats[0].fact.without_tier_ranges(),
            brief.stats[0].fact.text,
            "lines without tier ranges, including source tags, are unchanged"
        );
        assert_eq!(
            brief.stats[6].fact.without_tier_ranges(),
            "+12 to Dexterity"
        );
        // Undo restores the unbounded row.
        brief.undo();
        brief.undo();
        brief.undo();
        assert_eq!(brief.stats[5].list_label(), unbounded);
    }

    #[test]
    fn explains_comparables_and_suppresses_all_pricing_in_ssf() {
        let mut brief = brief();
        brief.update_stat(6, false, None);
        brief.update_stat(5, true, Some((1, Range::parse("20", "24").unwrap())));
        brief.budget = Some(Price::parse("3 Exalted Orbs").unwrap());
        assert!(brief.report().contains("0 comparable out of 0 recorded"));
        let bow = RARE_BOW
            .replace("Fixture String", "Fixture Listing")
            .replace("+12 to Dexterity", "+21 to Intelligence");
        let entry = Listing::new(
            facts(&bow),
            "4 Exalted Orbs",
            "Fixture League",
            "2026-12-05",
            "Fixture trade tab",
        )
        .unwrap();
        brief.add_listing(entry.clone()).unwrap();
        assert!(brief.add_listing(entry).is_err());
        brief
            .add_listing(
                Listing::new(
                    facts(&bow),
                    "2 Divine Orbs",
                    "Fixture Standard",
                    "2026-12-06",
                    "Second fixture",
                )
                .unwrap(),
            )
            .unwrap();
        let report = brief.report();
        for text in [
            "1 comparable out of 2 recorded",
            "Limited sample",
            "Above budget",
            "Different currency",
            "4 Exalted Orbs · Fixture League · 2026-12-05 · Fixture trade tab",
            "Required · Explicit · Adds 10(8-12) to 21(18-22) Lightning Damage",
            "Optional · Explicit · +12 to Dexterity · Missing",
            "League differs",
        ] {
            assert!(report.contains(text), "{text}\n{report}");
        }
        brief.ssf = true;
        let report = brief.report();
        assert!(report.contains("wanted item checklist"));
        assert!(report.contains("Socket · Adds 7 to 9 Lightning Damage (rune)"));
        assert!(!report.contains("Exalted Orbs"));
        assert!(!report.contains("Fixture trade tab"));
        assert!(!report.contains("Asks"));
        assert!(
            Listing::new(
                facts(&bow),
                "4 Exalted Orbs",
                "Fixture League",
                "2026-02-29",
                "Fixture"
            )
            .is_err()
        );
        assert!(Price::parse("-2 Exalted Orbs").is_err());
    }

    #[test]
    fn saves_reopens_and_retires_briefs_with_conflict_detection() -> io::Result<()> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("trade-book-{stamp}"));
        std::fs::create_dir(&dir)?;
        let path = dir.join(FILE);
        let mut book = Book::load(Some(&path))?;
        let mut brief = brief();
        brief.url = "https://www.pathofexile.com/trade2/search/poe2/Fixture%20League/ABCD1".into();
        brief.update_stat(6, false, None);
        book.save(Some(&path), &mut brief)?;
        let mut reopened = Book::load(Some(&path))?;
        let mut draft = reopened.briefs[0].clone();
        assert_eq!(draft.url, brief.url);
        assert_eq!(draft.undo(), Some(6));
        draft.retired = true;
        reopened.save(Some(&path), &mut draft)?;
        assert!(book.save(Some(&path), &mut brief).is_err());
        let book = Book::load(Some(&path))?;
        assert!(book.briefs[0].retired);
        assert!(book.briefs[0].stats[6].required);
        let saved = std::fs::read_to_string(&path)?;
        assert!(!saved.contains("Item Class:"));
        std::fs::remove_file(path.with_extension("lock"))?;
        std::fs::remove_file(path)?;
        std::fs::remove_dir(dir)
    }

    #[test]
    fn allows_only_the_official_trade_handoff_and_preserves_manual_setup() {
        assert_eq!(official_url(" "), Ok(TRADE_HOME));
        let url = "https://www.pathofexile.com/trade2/search/poe2/Fixture%20League/Abc123";
        assert_eq!(official_url(url), Ok(url));
        for url in [
            "http://www.pathofexile.com/trade2/search/poe2/Standard/Abcd",
            "https://www.pathofexile.com.example/trade2/search/poe2/Standard/Abcd",
            "https://www.pathofexile.com@somewhere.example/trade2/search/poe2/Standard/Abcd",
            "https://www.pathofexile.com/trade2/search/poe2/%2e%2e/Abcd",
            "https://www.pathofexile.com/trade2/search/poe2/Test%2FLeague/Abcd",
            "https://www.pathofexile.com/trade/search/Standard/Abcd",
        ] {
            assert!(official_url(url).is_err(), "{url}");
        }
        let mut wanted = Brief {
            name: "Fixture wand".into(),
            class: "Wands".into(),
            ..Brief::default()
        };
        let stat = wanted
            .add_stat(Origin::Explicit, "+# to maximum Mana")
            .unwrap();
        wanted.update_stat(stat, true, Some((0, Range::parse("30", "").unwrap())));
        let brief = wanted.directions();
        assert!(brief.contains("Class: Wands"));
        assert!(brief.contains("Required stats"));
        assert!(brief.contains("bounds: ≥ 30"));
    }
}
