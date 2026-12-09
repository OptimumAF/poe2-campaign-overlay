use std::{io, path::Path};

use serde::{Deserialize, Serialize};

use crate::storage;

pub const FILE: &str = "item-tools.json";
pub const PIN_MESSAGE: usize = 0x4361_5001;
pub const MAX_PIN_BYTES: usize = 2048;
const PIN_CHARS: usize = 100;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    Inspect,
    Compare,
    Waystone,
    Filter,
    Spirit,
    Trade,
    Currency,
    Eligibility,
    CraftProject,
}

impl Tool {
    pub const ALL: [Self; 9] = [
        Self::Inspect,
        Self::Compare,
        Self::Waystone,
        Self::Filter,
        Self::Spirit,
        Self::Trade,
        Self::Currency,
        Self::Eligibility,
        Self::CraftProject,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Inspect => "Inspect Item",
            Self::Compare => "Compare Gear",
            Self::Waystone => "Waystone Check",
            Self::Filter => "Loot Filter Trace",
            Self::Spirit => "Spirit Check",
            Self::Trade => "Trade Search",
            Self::Currency => "Currency Converter",
            Self::Eligibility => "Craft Eligibility",
            Self::CraftProject => "Craft Projects",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Inspect => {
                "Read a copied item's base, properties and modifiers.\r\n\r\nNeeds an English item copy."
            }
            Self::Compare => {
                "Compare weapon stats and preview an equipment swap.\r\n\r\nNeeds a copied baseline item and candidate."
            }
            Self::Waystone => {
                "Check map modifiers against a danger profile.\r\n\r\nNeeds a copied Waystone. Tablets are optional."
            }
            Self::Filter => {
                "Trace which filter rules show, hide or style a drop.\r\n\r\nNeeds a local filter and known drop facts."
            }
            Self::Spirit => {
                "Find Spirit costs and skill requirements by weapon set.\r\n\r\nNeeds manually entered values for the selected set."
            }
            Self::CraftProject => {
                "Plan a recipe, record attempts and keep the actual result. Compare your remaining budget with a purchase or plan an SSF craft in materials."
            }
            Self::Eligibility => {
                "Check whether an Exalted Orb can roll a selected modifier on a copied bow. Shows open affix slots and item-level breakpoints."
            }
            Self::Currency => {
                "Convert currency stacks with a saved manual quote or a completed GGG exchange hour for a specific league."
            }
            Self::Trade => {
                "Build a rare-item search from a copy or desired stats. Relax one affix at a time and review manually recorded comparables."
            }
        }
    }

    fn keywords(self) -> &'static str {
        match self {
            Self::Inspect => "clipboard affixes item level",
            Self::Compare => "weapon dps upgrade equipment pob",
            Self::Waystone => "map atlas tablet danger regex",
            Self::Filter => "loot visibility continue imports",
            Self::Spirit => "aura reservation skill support attributes",
            Self::Trade => "rare market listings comparable prices budget buy ssf",
            Self::Currency => "exchange orbs rates stacks conversion",
            Self::Eligibility => "craft crafting exalted orb prefix suffix simulator",
            Self::CraftProject => "craft crafting recipe ledger attempts materials budget ssf",
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Preferences {
    favorites: Vec<Tool>,
    recent: Vec<Tool>,
}

impl Preferences {
    pub fn load(path: Option<&Path>) -> io::Result<Self> {
        let Some(path) = path else {
            return Ok(Self::default());
        };
        if path.metadata().is_ok_and(|file| file.len() > 16 * 1024) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Tool preferences are too large.",
            ));
        }
        Ok(storage::read(path)?.unwrap_or_default())
    }

    pub fn favorite(&self, tool: Tool) -> bool {
        self.favorites.contains(&tool)
    }

    pub fn recent(&self, tool: Tool) -> bool {
        self.recent.contains(&tool)
    }

    pub fn record(&mut self, path: Option<&Path>, tool: Tool) -> io::Result<()> {
        self.update(path, |next| {
            next.recent.retain(|prior| *prior != tool);
            next.recent.insert(0, tool);
            next.recent.truncate(Tool::ALL.len());
        })
    }

    pub fn toggle_favorite(&mut self, path: Option<&Path>, tool: Tool) -> io::Result<()> {
        self.update(path, |next| {
            if next.favorite(tool) {
                next.favorites.retain(|prior| *prior != tool);
            } else {
                next.favorites.push(tool);
            }
        })
    }

    fn update(&mut self, path: Option<&Path>, change: impl FnOnce(&mut Self)) -> io::Result<()> {
        let mut next = match path {
            Some(_) => Self::load(path)?,
            None => self.clone(),
        };
        let previous = next.clone();
        change(&mut next);
        if let Some(path) = path
            && next != previous
        {
            storage::write(path, &next)?;
        }
        *self = next;
        Ok(())
    }

    pub fn search(&self, query: &str) -> Vec<Tool> {
        let query = query.to_lowercase();
        let mut matches = Vec::new();
        for &tool in self.favorites.iter().chain(&self.recent).chain(&Tool::ALL) {
            if matches.contains(&tool) {
                continue;
            }
            let searchable = format!(
                "{} {} {}",
                tool.title(),
                tool.description(),
                tool.keywords()
            )
            .to_lowercase();
            if query
                .split_whitespace()
                .all(|word| searchable.contains(word))
            {
                matches.push(tool);
            }
        }
        matches
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_favorites_first_and_searches_all_terms() {
        let mut prefs = Preferences::default();
        assert_eq!(prefs.search(""), Tool::ALL);
        prefs.record(None, Tool::Waystone).unwrap();
        prefs.record(None, Tool::Compare).unwrap();
        prefs.toggle_favorite(None, Tool::Spirit).unwrap();
        prefs.toggle_favorite(None, Tool::Waystone).unwrap();
        assert_eq!(
            prefs.search(""),
            [
                Tool::Spirit,
                Tool::Waystone,
                Tool::Compare,
                Tool::Inspect,
                Tool::Filter,
                Tool::Trade,
                Tool::Currency,
                Tool::Eligibility,
                Tool::CraftProject,
            ],
        );
        assert_eq!(prefs.search("DPS swap"), [Tool::Compare]);
        assert!(prefs.search("loot dps").is_empty());
        assert_eq!(prefs.search("loot imports"), [Tool::Filter]);
        assert_eq!(prefs.search("rare comparable"), [Tool::Trade]);
        prefs.toggle_favorite(None, Tool::Waystone).unwrap();
        assert_eq!(
            prefs.search("")[..3],
            [Tool::Spirit, Tool::Compare, Tool::Waystone]
        );
    }

    #[test]
    fn validates_replacement_and_clear_payloads() {
        let pin = Pin::new(Tool::Filter, "  Hidden\r\n ·  Rule 3 ").unwrap();
        assert_eq!(pin.line(), "Loot Filter Trace · Hidden · Rule 3");
        let encoded = serde_json::to_vec(&pin).unwrap();
        assert_eq!(read_pin(&encoded), Some(Some(pin)));
        assert_eq!(read_pin(b"null"), Some(None));
        assert_eq!(read_pin(br#"{"tool":"invalid","summary":"text"}"#), None);
        assert_eq!(read_pin(br#"{"tool":"inspect","summary":" "}"#), None);
        assert_eq!(read_pin(&[b' '; MAX_PIN_BYTES + 1]), None);
        assert_eq!(
            Pin::new(Tool::Inspect, &"🏹".repeat(101))
                .unwrap()
                .summary
                .chars()
                .count(),
            100
        );
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Pin {
    tool: Tool,
    summary: String,
}

impl Pin {
    pub fn new(tool: Tool, summary: &str) -> Option<Self> {
        let summary = summary.split_whitespace().collect::<Vec<_>>().join(" ");
        let summary: String = summary
            .chars()
            .filter(|c| !c.is_control())
            .take(PIN_CHARS)
            .collect();
        (!summary.is_empty()).then_some(Self { tool, summary })
    }

    pub fn line(&self) -> String {
        format!("{} · {}", self.tool.title(), self.summary)
    }
}

pub fn read_pin(bytes: &[u8]) -> Option<Option<Pin>> {
    if bytes.is_empty() || bytes.len() > MAX_PIN_BYTES {
        return None;
    }
    let decoded = serde_json::from_slice::<Option<Pin>>(bytes).ok()?;
    match decoded {
        Some(pin) => Pin::new(pin.tool, &pin.summary).map(Some),
        None => Some(None),
    }
}
