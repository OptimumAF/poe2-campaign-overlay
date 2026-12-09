use std::{collections::BTreeMap, fs::OpenOptions, io, path::Path};

use serde::{Deserialize, Serialize};

use crate::{
    gear_compare,
    item_inspection::{ItemSnapshot, uncut_gem},
    storage,
    trade_search::Price,
};

#[derive(Clone, Copy, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum Mode {
    #[default]
    Trade,
    Ssf,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Trade => "Trade",
            Self::Ssf => "Solo Self-Found",
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Goal {
    pub base: String,
    pub minimum: Option<u16>,
}

impl Goal {
    pub fn parse(base: &str, level: &str) -> io::Result<Option<Self>> {
        let (base, level) = (base.trim(), level.trim());
        if base.is_empty() && level.is_empty() {
            return Ok(None);
        }
        if base.is_empty() || base.chars().any(char::is_control) || base.chars().count() > 140 {
            return Err(io::Error::other(
                "Enter the exact wanted base name, up to 140 characters.",
            ));
        }
        let minimum = if level.is_empty() {
            None
        } else {
            Some(
                level
                    .parse::<u16>()
                    .ok()
                    .filter(|&value| value > 0)
                    .ok_or_else(|| {
                        io::Error::other("Enter a positive whole item level, or leave it blank.")
                    })?,
            )
        };
        Ok(Some(Self {
            base: base.into(),
            minimum,
        }))
    }

    fn check(&self, item: &ItemSnapshot) -> Option<&'static str> {
        let Some(base) = item.base.as_ref() else {
            return Some(
                "Wanted base unknown · This copy does not identify the base. Check the exact base in game before disposing of it.",
            );
        };
        if !base.value.eq_ignore_ascii_case(&self.base) {
            return None;
        }
        match self.minimum {
            Some(minimum) => match item.item_level.as_ref() {
                Some(level) if level.value >= minimum => {
                    Some("Keep · Matches your wanted base and minimum item level.")
                }
                Some(_) => Some(
                    "Below wanted level · Base matches, but the copied item level is too low for your goal.",
                ),
                None => Some(
                    "Possible keep · Base matches. Copy with item level visible to check your minimum.",
                ),
            },
            None => Some("Keep · Matches your wanted base."),
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Plan {
    pub mode: Mode,
    trade: Option<Goal>,
    ssf: Option<Goal>,
}

impl Plan {
    pub fn goal(&self) -> Option<&Goal> {
        match self.mode {
            Mode::Trade => self.trade.as_ref(),
            Mode::Ssf => self.ssf.as_ref(),
        }
    }

    pub fn set_goal(&mut self, goal: Option<Goal>) {
        match self.mode {
            Mode::Trade => self.trade = goal,
            Mode::Ssf => self.ssf = goal,
        }
    }
}

const MAX_FILE: u64 = 256 * 1024;

#[derive(Default, Deserialize, Serialize)]
pub struct Plans(BTreeMap<String, Plan>);

impl Plans {
    fn load(path: &Path) -> io::Result<Self> {
        if path.metadata().is_ok_and(|meta| meta.len() > MAX_FILE) {
            return Err(io::Error::other(
                "Saved wanted bases exceed the file size limit.",
            ));
        }
        Ok(storage::read(path)?.unwrap_or_default())
    }

    pub fn get(&self, profile: &str) -> Option<&Plan> {
        self.0.get(profile)
    }

    pub fn open(path: Option<&Path>) -> io::Result<Self> {
        path.map_or_else(|| Ok(Self::default()), Self::load)
    }

    pub fn change(
        &mut self,
        path: Option<&Path>,
        profile: &str,
        change: impl FnOnce(&mut Plan),
    ) -> io::Result<()> {
        if let Some(path) = path {
            let guard = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path.with_extension("lock"))?;
            guard.lock()?;
            let mut saved = Self::load(path)?;
            saved.change(None, profile, change)?;
            let bytes = serde_json::to_vec(&saved)?;
            if bytes.len() as u64 > MAX_FILE {
                return Err(io::Error::other(
                    "Saved wanted bases exceed the file size limit.",
                ));
            }
            storage::write_bytes(path, &bytes)?;
            *self = saved;
        } else {
            change(self.0.entry(profile.to_owned()).or_default());
        }
        Ok(())
    }
}

pub struct Baseline<'a> {
    pub item: &'a ItemSnapshot,
    pub set: &'static str,
    pub slot: &'static str,
}

pub fn report(
    item: Option<&ItemSnapshot>,
    baseline: Option<Baseline<'_>>,
    mode: Mode,
    goal: Option<&Goal>,
    price: &str,
    full_release: bool,
) -> String {
    let Some(item) = item else {
        return "Copy an item in PoE 2, then choose Paste item. You can save a wanted base before you find one.".into();
    };
    let mut sections = vec![format!(
        "{} · {} · {}",
        item.name.value,
        item.rarity.value,
        mode.label()
    )];
    let gear = gear_compare::is_equipment(item);
    if gear && let Some(goal) = goal {
        let match_text = goal
            .check(item)
            .unwrap_or("Does not match your wanted base.");
        let level = goal
            .minimum
            .map_or_else(String::new, |level| format!(" · item level {level}+"));
        sections.push(format!("{match_text}\nWanted: {}{level}", goal.base));
    }

    if let Some(gem) = uncut_gem(&item.class.value, &item.name.value) {
        if full_release {
            sections.push(
                "Gemcutting · Open the gem in game to review the available options for this patch."
                    .into(),
            );
        } else {
            let use_text = match gem {
                "Uncut Skill Gem" => "engrave a skill or level an eligible skill you already use",
                "Uncut Spirit Gem" => {
                    "engrave a persistent skill or level an eligible one you already use"
                }
                _ => "engrave a support that works with your chosen skill",
            };
            sections.push(format!("Use or keep · Right-click the gem in PoE 2 to {use_text}. Check the requirements before engraving."));
        }
        if matches!(item.class.value.as_str(), "Quest Item" | "Quest Items") {
            sections.push("Quest copy · Review its gemcutting options in game.".into());
        } else {
            sections.push(market(mode, price));
        }
        return sections.join("\n\n");
    }
    if !gear {
        sections.push("Unknown options for this item class. Check the item's in-game description or a relevant Item Tool before deciding what to do with it.".into());
        sections.push(market(mode, price));
        return sections.join("\n\n");
    }

    if item.unidentified.is_some() {
        sections.push("Identify first · Hidden modifiers can change the result. Use a Scroll of Wisdom or ask the Hooded One, then copy again.".into());
    } else if let Some(baseline) = baseline {
        if let Some((metric, before, after)) =
            gear_compare::higher_displayed_stat(item, baseline.item)
        {
            sections.push(format!(
                "Possible upgrade · {metric} rises from {before:.2} to {after:.2}.\nBaseline · {} · {} · {}.",
                baseline.item.name.value, baseline.set, baseline.slot
            ));
        } else {
            sections.push(format!(
                "Equip · No gain established against {} in {} / {}. Compare with your equipped item in the same slot.",
                baseline.item.name.value, baseline.set, baseline.slot
            ));
        }
    } else {
        sections.push("Equip · Choose Compare this item and paste your equipped gear to check for an upgrade.".into());
    }

    if let Some(reason) = restriction(item) {
        sections.push(format!("{reason} · Bench eligibility, crafting options and returns are uncertain for this copy. Inspect the in-game preview before confirming anything."));
    } else if full_release {
        sections.push("Salvage or disenchant · Returns for Full Release are unverified. Use the bench or vendor preview for the current rules.".into());
    } else {
        if let Some(salvage) = salvage(item) {
            sections.push(salvage);
        }
        let disenchant = match item.rarity.value.as_str() {
            "Magic" => Some("1 Transmutation Shard"),
            "Rare" => Some("1–2 Regal Shards, depending on the number of explicit modifiers"),
            "Unique" => Some("1 Chance Shard"),
            _ => None,
        };
        if let Some(yield_text) = disenchant {
            sections.push(format!(
                "Disenchant · {yield_text}. Use a town disenchanter such as Una in Clearfell."
            ));
        }
    }
    sections.push("Sell to an NPC · Check the gold value in the vendor preview. Selling, salvaging and disenchanting consume the item.".into());
    sections.push(market(mode, price));
    if !full_release {
        sections.push(
            "Bench and shard rules reviewed for Early Access 0.5.5. Confirm the preview in game."
                .into(),
        );
    }
    sections.join("\n\n")
}

fn market(mode: Mode, price: &str) -> String {
    if mode == Mode::Ssf {
        return "Solo Self-Found · Decide using your build, stash and crafting needs.".into();
    }
    if price.trim().is_empty() {
        "Trade price unknown · Check comparable listings or enter a price you observed before listing it.".into()
    } else {
        match Price::parse(price) {
            Ok(price) => format!(
                "Trade price · {} (player-entered for this copy).",
                price.display()
            ),
            Err(error) => format!("Trade price unknown · {error}"),
        }
    }
}

pub fn restriction(item: &ItemSnapshot) -> Option<&'static str> {
    if item.unidentified.is_some() {
        return Some("Unidentified item");
    }
    if item.corrupted.is_some() {
        return Some("Corrupted item");
    }
    item.raw()
        .lines()
        .map(str::trim)
        .find_map(|line| match line {
            "Mirrored" => Some("Mirrored item"),
            "Twice Corrupted" => Some("Twice-corrupted item"),
            "Sanctified" => Some("Sanctified item"),
            _ if line.starts_with("Skin Transfer") => Some("Skin Transfer applied"),
            _ => None,
        })
}

fn salvage(item: &ItemSnapshot) -> Option<String> {
    let quality_currency = match item.class.value.as_str() {
        "Body Armours" | "Boots" | "Gloves" | "Helmets" | "Shields" | "Bucklers" | "Foci" => {
            "Armourer's Scraps"
        }
        "Sceptres" | "Staves" | "Wands" => "Arcanist's Etchers",
        "Bows" | "Crossbows" | "Quarterstaves" | "Spears" | "Daggers" | "Claws"
        | "One Hand Axes" | "One Hand Maces" | "One Hand Swords" | "Two Hand Axes"
        | "Two Hand Maces" | "Two Hand Swords" | "Flails" => "Blacksmith's Whetstones",
        _ => return None,
    };
    let mut returns = Vec::new();
    if let Some(quality) = item
        .quality
        .as_ref()
        .map(|field| field.value)
        .filter(|&value| value > 0)
    {
        let extra = if quality % 5 == 0 {
            ""
        } else {
            ", with a chance at one more"
        };
        returns.push(format!(
            "{} {quality_currency} from {quality}% quality{extra}",
            quality / 5
        ));
    }
    if let Some(sockets) = item
        .sockets
        .as_ref()
        .filter(|sockets| !sockets.value.is_empty())
    {
        if sockets.value.iter().all(|socket| socket == "S") {
            let count = sockets.value.len();
            returns.push(format!(
                "{count} Artificer's {} from {count} augment {}",
                if count == 1 { "Shard" } else { "Shards" },
                if count == 1 { "socket" } else { "sockets" }
            ));
        } else {
            returns.push("a socket return to verify in the bench preview".into());
        }
    }
    if returns.is_empty() {
        return Some("Salvage · This copy shows no positive quality or augment sockets. Check the item in the Salvage Bench if those details are missing.".into());
    }
    Some(format!(
        "Salvage · {}.\nUnlock the Salvage Bench by returning the Smithing Tools to Renly in Act 1. Socketed augments are consumed with the item.",
        returns.join("\n"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn bow(name: &str, damage: &str, traits: &str) -> ItemSnapshot {
        ItemSnapshot::parse(&format!(
            "Item Class: Bows\nRarity: Rare\n{name}\nFixture Longbow\n--------\nPhysical Damage: {damage}\nAttacks per Second: 1.50\nQuality: +12%\n--------\nSockets: S S\n--------\n{traits}"
        )).unwrap()
    }

    #[test]
    fn shows_wanted_base_and_upgrade_from_the_confirmed_equipped_copy() {
        let candidate = bow("Fixture Storm", "30-50", "Item Level: 72");
        let equipped = bow("Fixture Breeze", "20-40", "Item Level: 66");
        let wanted = Goal::parse("fixture longbow", "70").unwrap().unwrap();
        let baseline = Baseline {
            item: &equipped,
            set: "Weapon set II",
            slot: "Main hand",
        };
        let result = report(
            Some(&candidate),
            Some(baseline),
            Mode::Ssf,
            Some(&wanted),
            "4 Divine Orbs",
            false,
        );
        assert!(result.contains("Keep · Matches your wanted base and minimum item level"));
        assert!(result.contains("physical weapon DPS rises from 45.00 to 60.00"));
        assert!(result.contains("Fixture Breeze · Weapon set II · Main hand"));
        assert!(
            result
                .contains("2 Blacksmith's Whetstones from 12% quality, with a chance at one more")
        );
        assert!(result.contains("2 Artificer's Shards from 2 augment sockets"));
        assert!(result.contains("returning the Smithing Tools to Renly in Act 1"));
        assert!(result.contains("1–2 Regal Shards"));
        assert!(result.contains("Check the gold value in the vendor preview"));
        assert!(!result.contains("Divine Orbs"));
        assert!(result.find("Keep ·") < result.find("Salvage ·"));
    }

    #[test]
    fn distinguishes_quality_socket_and_shard_rules_from_restrictions() {
        let examine = |item: &ItemSnapshot| report(Some(item), None, Mode::Trade, None, "", false);
        for (marker, expected) in [
            ("Unidentified", "Identify first"),
            ("Corrupted", "Corrupted item"),
            ("Mirrored", "Mirrored item"),
            ("Skin Transfer: Fixture", "Skin Transfer applied"),
        ] {
            let item = bow(
                "Fixture Storm",
                "30-50",
                &format!("Item Level: 72\n--------\n{marker}"),
            );
            let result = examine(&item);
            assert!(result.contains(expected), "{result}");
            assert!(result.contains("returns are uncertain"));
            assert!(!result.contains("Whetstones"));
            assert!(!result.contains("Regal Shards"));
        }

        let boots = ItemSnapshot::parse(
            "Item Class: Boots\nRarity: Magic\nFixture Boots\n--------\nQuality: +5%\n--------\nItem Level: 23"
        ).unwrap();
        let magic = examine(&boots);
        assert!(magic.contains("Armourer's Scraps from 5% quality"));
        assert!(magic.contains("1 Transmutation Shard"));
        assert!(magic.contains("Trade price unknown"));
        let release = report(
            Some(&boots),
            None,
            Mode::Trade,
            None,
            "4 Exalted Orbs",
            true,
        );
        assert!(release.contains("Returns for Full Release are unverified"));
        assert!(release.contains("4 Exalted Orbs (player-entered for this copy)"));
        assert!(!release.contains("1 Transmutation Shard"));
    }

    #[test]
    fn recognizes_uncut_copies_and_returns_unknown_for_other_item_classes() {
        for (class, gem, rarity, option) in [
            (
                "Uncut Skill Gems",
                "Uncut Skill Gem",
                "Currency",
                "engrave a skill",
            ),
            (
                "Uncut Spirit Gem",
                "Uncut Spirit Gem",
                "Gem",
                "engrave a persistent skill",
            ),
            (
                "Uncut Support Gems",
                "Uncut Support Gem",
                "Normal",
                "engrave a support",
            ),
        ] {
            let item = ItemSnapshot::parse(&format!(
                "Item Class: {class}\nRarity: {rarity}\n{gem}\n--------\nLevel: 9"
            ))
            .unwrap();
            let result = report(Some(&item), None, Mode::Trade, None, "invalid", false);
            assert!(result.contains(option));
            assert!(result.contains("Trade price unknown"));
            assert!(!result.contains("Salvage"));
        }
        let map = ItemSnapshot::parse(
            "Item Class: Waystones\nRarity: Normal\nWaystone (Tier 1)\n--------\nWaystone Tier: 1",
        )
        .unwrap();
        assert!(report(Some(&map), None, Mode::Trade, None, "", false).contains("Unknown options"));
        assert!(ItemSnapshot::parse("Item Class: Stackable Currency\nRarity: Currency\nFixture Orb\n--------\nStack Size: 1/20").is_err());
    }

    #[test]
    fn saved_goals_are_separate_and_handle_a_missing_or_low_level() -> io::Result<()> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let folder = std::env::temp_dir().join(format!(
            "item-decision-fixture-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir(&folder)?;
        let path = folder.join("item-decisions.json");
        let mut first = Plans::open(Some(&path))?;
        let mut second = Plans::open(Some(&path))?;
        let key = "false:fixture";
        first.change(Some(&path), key, |plan| {
            plan.set_goal(Goal::parse("Fixture Trade Base", "").unwrap())
        })?;
        second.change(Some(&path), key, |plan| {
            plan.mode = Mode::Ssf;
            plan.set_goal(Goal::parse("Fixture Longbow", "70").unwrap());
        })?;
        let mut reopened = Plans::open(Some(&path))?;
        assert!(reopened.get("true:fixture").is_none());
        let goal = reopened.get(key).and_then(Plan::goal).unwrap();
        assert_eq!(goal.minimum, Some(70));
        let unknown = bow("Fixture Bow", "20-40", "--------");
        assert!(goal.check(&unknown).unwrap().contains("Possible keep"));
        let low = bow("Fixture Bow", "20-40", "Item Level: 69");
        assert!(goal.check(&low).unwrap().contains("Below wanted level"));
        reopened.change(Some(&path), key, |plan| plan.mode = Mode::Trade)?;
        assert_eq!(
            reopened.get(key).unwrap().goal().unwrap().base,
            "Fixture Trade Base"
        );
        assert!(Goal::parse("Fixture Trade Base", "-1").is_err());
        assert!(Goal::parse("", "5").is_err());
        assert!(Goal::parse("", "")?.is_none());
        std::fs::remove_file(path.with_extension("lock"))?;
        std::fs::remove_file(path)?;
        std::fs::remove_dir(folder)?;
        Ok(())
    }
}
