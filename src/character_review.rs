use std::{
    collections::BTreeMap,
    fmt::Write,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    ptr::null,
    time::SystemTime,
};

use roxmltree::{Document, Node};
use serde::{Deserialize, Serialize};
use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA1_ALG_HANDLE, BCryptHash};

use crate::{client_log::character_name, storage};

pub const FILE: &str = "character-review.json";
const MAX_SAVE: u64 = 8 * 1024 * 1024;

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Settings {
    pub offline_character: String,
    saves: BTreeMap<String, PathBuf>,
}

impl Settings {
    pub fn load(path: Option<&Path>) -> io::Result<Self> {
        match path {
            Some(path) => Ok(storage::read(path)?.unwrap_or_default()),
            None => Ok(Self::default()),
        }
    }

    pub fn save(&self, path: Option<&Path>) -> io::Result<()> {
        path.map_or(Ok(()), |path| storage::write(path, self))
    }

    pub fn source(&self, character: &str) -> Option<&Path> {
        self.saves
            .get(&character.to_ascii_lowercase())
            .map(PathBuf::as_path)
    }

    pub fn bind(&mut self, character: &str, source: PathBuf) -> io::Result<()> {
        if !character_name(character) || !source.is_absolute() {
            return Err(io::Error::other(
                "Choose a character and a saved PoB2 XML file.",
            ));
        }
        let key = character.to_ascii_lowercase();
        let resolved = source.canonicalize()?;
        if self.saves.iter().any(|(other, path)| {
            *other != key
                && (path == &source || path.canonicalize().is_ok_and(|path| path == resolved))
        }) {
            return Err(io::Error::other(
                "This save is already linked to another character. Use a separate PoB save for each character.",
            ));
        }
        self.saves.insert(key, source);
        Ok(())
    }

    pub fn unbind(&mut self, character: &str) {
        self.saves.remove(&character.to_ascii_lowercase());
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    written: SystemTime,
    len: u64,
}

impl Stamp {
    fn read(file: &File) -> io::Result<Self> {
        let info = file.metadata()?;
        if !info.is_file() || info.len() > MAX_SAVE {
            return Err(io::Error::other("Choose a PoB2 save smaller than 8 MiB."));
        }
        Ok(Self {
            written: info.modified()?,
            len: info.len(),
        })
    }
}

#[derive(Default)]
pub struct WatchedSave {
    source: Option<PathBuf>,
    character: String,
    saved: Option<(Stamp, Snapshot)>,
    pub error: Option<String>,
}

impl WatchedSave {
    pub fn select(&mut self, source: Option<&Path>, character: &str) {
        if self.source.as_deref() != source || !self.character.eq_ignore_ascii_case(character) {
            *self = Self {
                source: source.map(Path::to_path_buf),
                character: character.into(),
                ..Self::default()
            };
        }
    }

    pub fn poll(&mut self, force: bool) -> bool {
        let Some(path) = self.source.as_deref() else {
            return false;
        };
        match self.read(path, force) {
            Ok(Some(saved)) => {
                self.saved = Some(saved);
                self.error = None;
                true
            }
            Ok(None) => self.error.take().is_some(),
            Err(error) => {
                let message = error.to_string();
                if self.error.as_ref() == Some(&message) {
                    return false;
                }
                self.error = Some(message);
                true
            }
        }
    }

    pub fn snapshot(&self) -> Option<(&Snapshot, SystemTime)> {
        self.saved
            .as_ref()
            .map(|(stamp, snapshot)| (snapshot, stamp.written))
    }

    fn read(&self, path: &Path, force: bool) -> io::Result<Option<(Stamp, Snapshot)>> {
        let mut file = File::open(path)?;
        let stamp = Stamp::read(&file)?;
        if !force
            && self
                .saved
                .as_ref()
                .is_some_and(|(prior, _)| *prior == stamp)
        {
            return Ok(None);
        }
        let mut xml = String::new();
        (&mut file).take(MAX_SAVE + 1).read_to_string(&mut xml)?;
        if xml.len() as u64 != stamp.len
            || Stamp::read(&file)? != stamp
            || Stamp::read(&File::open(path)?)? != stamp
        {
            return Err(io::Error::other(
                "PoB is writing the save. The overlay will retry.",
            ));
        }
        let snapshot = Snapshot::parse(&xml)?;
        if snapshot.has_import() && !snapshot.import_matches(&self.character)? {
            return Err(io::Error::other(
                "This PoB save was imported for a different character.",
            ));
        }
        Ok(Some((stamp, snapshot)))
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Focus {
    #[default]
    Overview,
    Damage,
    Survival,
}

#[derive(Default)]
pub struct Snapshot {
    level: Option<u8>,
    class: String,
    ascendancy: String,
    item_set: String,
    weapon_set_two: bool,
    equipment: Vec<Equipped>,
    empty: Vec<String>,
    skills: Vec<Skill>,
    stats: BTreeMap<String, f64>,
    character_import: Option<String>,
}

struct Equipped {
    slot: String,
    name: String,
    level: Option<u16>,
    locked: bool,
    life_mod: bool,
    open_rune: bool,
    swap: bool,
}

struct Skill {
    name: String,
    level: Option<u8>,
    main: bool,
    supports: Vec<Support>,
}

struct Support {
    name: String,
    enabled: bool,
}

impl Snapshot {
    pub fn has_import(&self) -> bool {
        self.character_import.is_some()
    }

    fn import_matches(&self, character: &str) -> io::Result<bool> {
        let Some(saved) = self.character_import.as_deref() else {
            return Ok(false);
        };
        // PoB writes SHA-1 of the imported character name. This is a local
        // identity marker rather than an account credential.
        for name in [
            character.to_owned(),
            character.to_lowercase(),
            character.to_uppercase(),
        ] {
            if saved.eq_ignore_ascii_case(&import_id(&name)?) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn parse(xml: &str) -> io::Result<Self> {
        let document = Document::parse(xml.trim_start_matches('\u{feff}'))
            .map_err(|_| io::Error::other("Could not read a complete PoB2 XML save."))?;
        let root = document.root_element();
        if !matches!(root.tag_name().name(), "PathOfBuilding" | "PathOfBuilding2") {
            return Err(io::Error::other("Choose a Path of Building 2 XML save."));
        }
        let build = child(root, "Build")
            .ok_or_else(|| io::Error::other("The PoB save has no Build section."))?;
        let mut result = Self {
            character_import: child(root, "Import")
                .and_then(|node| node.attribute("lastCharacterHash"))
                .filter(|hash| !hash.is_empty())
                .map(str::to_owned),
            level: build
                .attribute("level")
                .or_else(|| build.attribute("characterLevel"))
                .and_then(|value| value.parse().ok())
                .filter(|level| (1..=100).contains(level)),
            class: text_attr(build, "className"),
            ascendancy: text_attr(build, "ascendClassName"),
            stats: build
                .children()
                .filter(|node| node.has_tag_name("PlayerStat"))
                .filter_map(|node| {
                    let value: f64 = node.attribute("value")?.parse().ok()?;
                    value
                        .is_finite()
                        .then_some((text_attr(node, "stat"), value))
                })
                .collect(),
            ..Self::default()
        };
        if let Some(items) = child(root, "Items") {
            let set = active_set(items, "ItemSet", "activeItemSet")?;
            result.item_set = text_attr(set, "title");
            result.weapon_set_two = set
                .attribute("useSecondWeaponSet")
                .or_else(|| items.attribute("useSecondWeaponSet"))
                == Some("true");
            let entries: BTreeMap<_, _> = items
                .children()
                .filter(|node| node.has_tag_name("Item"))
                .filter_map(|node| Some((node.attribute("id")?, node)))
                .collect();
            for slot in set.children().filter(|node| node.has_tag_name("Slot")) {
                let name = text_attr(slot, "name");
                if let Some(item) = slot.attribute("itemId").and_then(|id| entries.get(id)) {
                    if let Some(mut row) = Equipped::parse(&name, *item) {
                        row.open_rune = row.open_rune
                            && set
                                .children()
                                .filter(|node| node.has_tag_name("RuneSlot"))
                                .filter(|node| {
                                    node.attribute("slotName").is_some_and(|slot| {
                                        slot.starts_with(&format!("{name} Rune "))
                                    })
                                })
                                .all(|node| node.attribute("runeName") == Some("None"));
                        result.equipment.push(row);
                    }
                } else if slot.attribute("itemId") == Some("0")
                    && matches!(
                        name.as_str(),
                        "Helmet"
                            | "Body Armour"
                            | "Gloves"
                            | "Boots"
                            | "Amulet"
                            | "Ring 1"
                            | "Ring 2"
                            | "Belt"
                    )
                {
                    result.empty.push(name);
                }
            }
        }
        if let Some(skills) = child(root, "Skills") {
            let set = active_set(skills, "SkillSet", "activeSkillSet")?;
            let main = build
                .attribute("mainSocketGroup")
                .and_then(|index| index.parse().ok())
                .unwrap_or(1usize);
            for (index, group) in set
                .children()
                .filter(|node| node.has_tag_name("Skill"))
                .enumerate()
            {
                if !enabled(group) || group.attribute("removed") == Some("true") {
                    continue;
                }
                let gems: Vec<_> = group
                    .children()
                    .filter(|node| node.has_tag_name("Gem"))
                    .collect();
                let Some(skill) = gems
                    .iter()
                    .copied()
                    .find(|gem| enabled(*gem) && !support(*gem))
                else {
                    continue;
                };
                let name = text_attr(skill, "nameSpec");
                if name.is_empty() {
                    continue;
                }
                result.skills.push(Skill {
                    name,
                    level: skill
                        .attribute("level")
                        .and_then(|level| level.parse().ok()),
                    main: index + 1 == main,
                    supports: gems
                        .into_iter()
                        .filter(|gem| support(*gem))
                        .map(|gem| Support {
                            name: text_attr(gem, "nameSpec"),
                            enabled: enabled(gem),
                        })
                        .filter(|support| !support.name.is_empty())
                        .collect(),
                });
            }
        }
        Ok(result)
    }

    pub fn describe(&self, focus: Focus, area: Option<u16>, live_level: Option<u8>) -> String {
        let mut out = format!(
            "PoB save · Level {} · {}{}\n",
            self.level
                .map_or_else(|| "unknown".into(), |level| level.to_string()),
            self.class,
            if self.ascendancy.is_empty() || self.ascendancy == "None" {
                String::new()
            } else {
                format!(" · {}", self.ascendancy)
            }
        );
        if !self.has_import() {
            out.push_str("PoB saved build · no recorded character import. Review this as a build plan unless you have matched its gear and skills to the game.\n");
        }
        let stats = [
            ("Life", "Life", ""),
            ("Energy shield", "EnergyShield", ""),
            ("Fire", "FireResist", "%"),
            ("Cold", "ColdResist", "%"),
            ("Lightning", "LightningResist", "%"),
            ("Chaos", "ChaosResist", "%"),
        ]
        .into_iter()
        .filter_map(|(label, key, suffix)| {
            self.stats
                .get(key)
                .map(|value| format!("{label} {value:.0}{suffix}"))
        })
        .collect::<Vec<_>>();
        if !stats.is_empty() {
            let _ = writeln!(out, "PoB totals · {}", stats.join("  ·  "));
        }
        if let Some(live) = live_level
            && self.level != Some(live)
        {
            let _ = writeln!(
                out,
                "Client.txt last recorded level {live}. Re-import and save the latest character in PoB before acting on older gear or skill advice."
            );
        }
        if let (Some(level), Some(area)) = (live_level.or(self.level), area)
            && area >= u16::from(level) + 4
        {
            let _ = writeln!(
                out,
                "The area is {} levels above the {} level. Try a lower-level area for experience and bases if you're struggling.",
                area - u16::from(level),
                if live_level.is_some() {
                    "last recorded"
                } else {
                    "PoB"
                },
            );
        }
        if focus != Focus::Survival {
            out.push_str("\nDamage\n");
            self.damage(&mut out);
        }
        if focus != Focus::Damage {
            out.push_str("\nSurvivability\n");
            self.survival(&mut out);
        }
        let _ = writeln!(
            out,
            "\nSaved equipment{} · Weapon set {}",
            if self.item_set.is_empty() {
                String::new()
            } else {
                format!(" · {}", self.item_set)
            },
            if self.weapon_set_two { "II" } else { "I" }
        );
        for equipped in &self.equipment {
            let _ = writeln!(
                out,
                "{} · {}{}",
                equipped.slot,
                equipped.name,
                equipped
                    .level
                    .map_or_else(String::new, |level| format!(" · item level {level}"))
            );
        }
        if self.equipment.is_empty() {
            out.push_str("No equipped items in this save.\n");
        }
        out.push_str("\nSaved skills and supports\n");
        for skill in &self.skills {
            let supports = skill
                .supports
                .iter()
                .map(|support| {
                    if support.enabled {
                        support.name.clone()
                    } else {
                        format!("{} (disabled)", support.name)
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(
                out,
                "{}{}{} · {}",
                skill.name,
                skill
                    .level
                    .map_or_else(String::new, |level| format!(" level {level}")),
                if skill.main { " (PoB main skill)" } else { "" },
                if supports.is_empty() {
                    "No supports listed"
                } else {
                    &supports
                }
            );
        }
        if self.skills.is_empty() {
            out.push_str("No enabled skill groups in this save.\n");
        }
        out
    }

    fn damage(&self, out: &mut String) {
        let Some(skill) = self.skills.iter().find(|skill| skill.main) else {
            out.push_str("Select your primary damage skill as Main Skill in PoB and save to get skill-specific checks.\n");
            return;
        };
        let _ = writeln!(out, "PoB2 main skill · {}", skill.name);
        out.push_str("To review a different skill, select it as Main Skill in PoB2 and save.\n");
        let _ = writeln!(
            out,
            "• Compare the next usable gem level for {}. Check requirements before cutting it.",
            skill.name
        );
        let mut flagged = false;
        for support in &skill.supports {
            let effect = if support.enabled {
                support_check(&support.name)
            } else {
                Some("Disabled in PoB. Check whether it should be enabled to reflect what you use.")
            };
            if let Some(effect) = effect {
                let _ = writeln!(out, "• {} → {}. {effect}", support.name, skill.name);
                flagged = true;
            }
        }
        if !skill.supports.iter().any(|support| support.enabled) {
            let _ = writeln!(
                out,
                "• {} has no enabled supports in the save. Check its usable sockets and compare a compatible support in PoB.",
                skill.name
            );
        } else if !flagged {
            out.push_str("• Compare an alternate support in PoB using the same enemy and skill setup. This save does not show the effect of swapping one out.\n");
        }
        let weapon = if self.weapon_set_two {
            "Weapon 1 Swap"
        } else {
            "Weapon 1"
        };
        if let Some(gear) = self.equipment.iter().find(|gear| gear.slot == weapon) {
            let _ = writeln!(
                out,
                "• Compare {} ({}) with a vendor or dropped weapon. For a weapon-based attack, compare relevant weapon DPS. For gem-based damage, look for levels or modifiers that scale {}.",
                gear.name, gear.slot, skill.name
            );
            if gear.open_rune && !gear.locked {
                let _ = writeln!(
                    out,
                    "• The save shows an unused rune socket on {}. Verify it in game and compare a rune that scales your chosen skill.",
                    gear.name
                );
            }
        }
    }

    fn survival(&self, out: &mut String) {
        let resists = [
            ("Fire", "FireResist"),
            ("Cold", "ColdResist"),
            ("Lightning", "LightningResist"),
        ];
        let weakest = resists
            .into_iter()
            .filter_map(|(element, key)| {
                let value = *self.stats.get(key)?;
                let cap = self.stats.get(&format!("{key}Max")).copied();
                let target = cap.unwrap_or(75.0);
                (value < target).then_some((element, value, target, cap.is_some()))
            })
            .max_by(|a, b| (a.2 - a.1).total_cmp(&(b.2 - b.1)));
        if let Some((element, value, cap, known)) = weakest {
            let _ = writeln!(
                out,
                "• {element} resistance is {value:.0}% in PoB. Look for {element} resistance on a ring, belt, boots, or a compatible armour rune. {} is {cap:.0}%.",
                if known {
                    "Your saved cap"
                } else {
                    "The usual cap"
                }
            );
        } else if resists
            .iter()
            .any(|(_, key)| !self.stats.contains_key(*key))
        {
            out.push_str("• Check elemental resistances in PoB or in game. The save is missing one or more totals.\n");
        }
        if let Some(slot) = self.empty.first() {
            let _ = writeln!(
                out,
                "• Fill {slot}. The active PoB item set shows this slot empty. Check vendor stock and recent drops."
            );
        }
        let life = self.stats.get("Life");
        let shield = self.stats.get("EnergyShield").copied().unwrap_or(0.0);
        if let Some(life) = life
            && *life > 1.0
            && *life >= shield
        {
            if let Some(gear) = self.equipment.iter().find(|gear| {
                matches!(
                    gear.slot.as_str(),
                    "Ring 1"
                        | "Ring 2"
                        | "Belt"
                        | "Boots"
                        | "Helmet"
                        | "Gloves"
                        | "Body Armour"
                        | "Amulet"
                ) && !gear.life_mod
            }) {
                let _ = writeln!(
                    out,
                    "• {} ({}) shows no maximum-life mod. Compare a life roll on an upgrade while preserving needed resists, attributes and movement speed.",
                    gear.name, gear.slot
                );
                if !gear.locked {
                    let _ = writeln!(
                        out,
                        "  If {} has an open prefix in game, check an applicable life craft before replacing it.",
                        gear.name
                    );
                }
            }
        } else if shield > 0.0 && life.is_some() {
            out.push_str("• Energy shield is the larger saved pool. Compare a higher-ES armour piece and check how reliably your shield recovers during the fight.\n");
        }
        if let Some(gear) = self.equipment.iter().find(|gear| {
            gear.open_rune
                && !gear.locked
                && !gear.swap
                && matches!(
                    gear.slot.as_str(),
                    "Body Armour" | "Helmet" | "Gloves" | "Boots"
                )
        }) {
            let _ = writeln!(
                out,
                "• {} has a saved empty rune socket. Verify it in game before using a defensive rune. For affix crafting, check the actual item for an open slot before spending currency.",
                gear.name
            );
        }
        for skill in &self.skills {
            if skill
                .supports
                .iter()
                .any(|support| support.enabled && support.name.eq_ignore_ascii_case("Lifetap"))
            {
                let _ = writeln!(
                    out,
                    "• Lifetap makes {} spend life. If spamming it is draining you, compare a mana-funded setup you can sustain.",
                    skill.name
                );
            }
        }
        out.push_str("• Check your life or recovery flask and identify the damage type that is killing you. Saved totals reflect the configuration in PoB.\n");
    }
}

impl Equipped {
    fn parse(slot: &str, item: Node<'_, '_>) -> Option<Self> {
        let raw = item
            .children()
            .filter_map(|node| node.is_text().then(|| node.text()).flatten())
            .collect::<String>();
        let mut lines = raw.lines().map(str::trim).filter(|line| !line.is_empty());
        let rarity = lines
            .by_ref()
            .find_map(|line| line.strip_prefix("Rarity:"))?;
        let name = lines.next()?.to_owned();
        let mut result = Self {
            slot: slot.into(),
            name,
            level: None,
            locked: rarity.trim().eq_ignore_ascii_case("unique"),
            life_mod: false,
            open_rune: false,
            swap: slot.ends_with(" Swap"),
        };
        for line in lines {
            let normalized = line.to_ascii_lowercase();
            result.locked |= matches!(normalized.as_str(), "corrupted" | "mirrored" | "split");
            if !normalized.contains("{disabled}") {
                result.life_mod |= normalized.contains("to maximum life")
                    || normalized.contains("increased maximum life");
            }
            result.open_rune |= normalized == "rune: none";
            result.level = result.level.or_else(|| {
                line.strip_prefix("Item Level:")
                    .and_then(|value| value.trim().parse().ok())
            });
        }
        Some(result)
    }
}

fn support_check(name: &str) -> Option<&'static str> {
    match name {
        "Elemental Focus" => Some(
            "Prevents this skill from inflicting elemental ailments. Compare without it if this skill needs to shock, chill, freeze or ignite.",
        ),
        "Controlled Destruction" => Some(
            "Prevents critical hits. Compare another support if you rely on crits for damage or triggers.",
        ),
        "Brutality I" | "Brutality II" | "Brutality III" => Some(
            "Favours physical damage at the expense of elemental damage. Compare the actual damage mix and the current gem text.",
        ),
        "Rapid Attacks I" | "Rapid Casting I" | "Elemental Armament I" => Some(
            "Compare the tier II version in PoB if available. Check its extra cost, requirements and net damage before swapping.",
        ),
        "Concentrated Area" => Some(
            "Trades area coverage for damage. Test a wider setup if packs are surviving outside the smaller area.",
        ),
        _ => None,
    }
}

fn child<'a, 'input>(node: Node<'a, 'input>, tag: &str) -> Option<Node<'a, 'input>> {
    node.children().find(|entry| entry.has_tag_name(tag))
}

fn active_set<'a, 'input>(
    node: Node<'a, 'input>,
    tag: &str,
    attr: &str,
) -> io::Result<Node<'a, 'input>> {
    let mut sets = node.children().filter(|entry| entry.has_tag_name(tag));
    if let Some(id) = node.attribute(attr) {
        sets.find(|set| set.attribute("id") == Some(id))
            .ok_or_else(|| io::Error::other("The active loadout is missing from the PoB save."))
    } else {
        Ok(sets.next().unwrap_or(node))
    }
}

fn enabled(node: Node<'_, '_>) -> bool {
    !matches!(node.attribute("enabled"), Some("false" | "0"))
}

fn support(node: Node<'_, '_>) -> bool {
    node.attribute("gemId")
        .is_some_and(|id| id.contains("/SupportGem"))
}

fn text_attr(node: Node<'_, '_>, name: &str) -> String {
    node.attribute(name).unwrap_or("").trim().to_owned()
}

fn import_id(character: &str) -> io::Result<String> {
    let bytes = character.as_bytes();
    let length = u32::try_from(bytes.len()).map_err(io::Error::other)?;
    let mut digest = [0; 20];
    let result = unsafe {
        BCryptHash(
            BCRYPT_SHA1_ALG_HANDLE,
            null(),
            0,
            bytes.as_ptr(),
            length,
            digest.as_mut_ptr(),
            digest.len() as u32,
        )
    };
    if result < 0 {
        return Err(io::Error::other(
            "Could not verify the PoB character import identifier.",
        ));
    }
    let mut hex = String::with_capacity(40);
    for byte in digest {
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const FIXTURE: &str = r#"
<PathOfBuilding>
  <Build level="24" className="Ranger" ascendClassName="Deadeye" mainSocketGroup="2">
    <PlayerStat stat="Life" value="560"/>
    <PlayerStat stat="EnergyShield" value="0"/>
    <PlayerStat stat="FireResist" value="63"/>
    <PlayerStat stat="ColdResist" value="12"/>
    <PlayerStat stat="ColdResistMax" value="76"/>
    <PlayerStat stat="LightningResist" value="38"/>
  </Build>
  <Skills activeSkillSet="2">
    <SkillSet id="1"><Skill><Gem nameSpec="Guide skill"/></Skill></SkillSet>
    <SkillSet id="2">
      <Skill enabled="false"><Gem nameSpec="Unused skill"/></Skill>
      <Skill>
        <Gem nameSpec="Fixture Arrow" gemId="Metadata/Items/Gems/SkillGemExample" level="7"/>
        <Gem nameSpec="Elemental Focus" gemId="Metadata/Items/Gems/SupportGemElementalFocus"/>
        <Gem nameSpec="Rapid Attacks I" gemId="Metadata/Items/Gems/SupportGemRapidAttacks"/>
        <Gem nameSpec="Lifetap" gemId="Metadata/Items/Gems/SupportGemLifeTap"/>
        <Gem nameSpec="Controlled Destruction" enabled="false" gemId="Metadata/Items/Gems/SupportGemControlledDestruction"/>
      </Skill>
    </SkillSet>
  </Skills>
  <Items activeItemSet="2">
    <Item id="1">Rarity: RARE
Fixture Ring
Fixture Base
Item Level: 19
Implicits: 0
+12 to Dexterity
</Item>
    <Item id="2">Rarity: RARE
Fixture Bow
Fixture Base
Sockets: S
Rune: None
Implicits: 0
</Item>
    <Item id="3">Rarity: UNIQUE
Guide Bow
Guide Base
Implicits: 0
</Item>
    <ItemSet id="1"><Slot name="Weapon 1" itemId="3"/></ItemSet>
    <ItemSet id="2" title="Worn">
      <Slot name="Ring 1" itemId="1"/>
      <Slot name="Weapon 1" itemId="2"/>
      <Slot name="Belt" itemId="0"/>
    </ItemSet>
  </Items>
</PathOfBuilding>"#;

    #[test]
    fn shows_active_sets_and_evidence_for_each_focus() -> io::Result<()> {
        let snapshot = Snapshot::parse(FIXTURE)?;
        let damage = snapshot.describe(Focus::Damage, Some(31), None);
        for expected in [
            "Level 24 · Ranger · Deadeye",
            "area is 7 levels above",
            "PoB2 main skill · Fixture Arrow",
            "Fixture Arrow level 7 (PoB main skill)",
            "Prevents this skill from inflicting elemental ailments",
            "tier II version",
            "Disabled in PoB",
            "unused rune socket on Fixture Bow",
            "Fixture Ring",
        ] {
            assert!(damage.contains(expected), "missing {expected}\n{damage}");
        }
        for not_used in [
            "Guide Bow",
            "Guide skill",
            "Unused skill",
            "Prevents critical hits",
            "Cold resistance is",
        ] {
            assert!(!damage.contains(not_used), "{not_used}\n{damage}");
        }
        let survival = snapshot.describe(Focus::Survival, None, None);
        for expected in [
            "Cold resistance is 12%",
            "Your saved cap is 76%",
            "Fill Belt",
            "Fixture Ring (Ring 1) shows no maximum-life mod",
            "check an applicable life craft",
            "Lifetap makes Fixture Arrow spend life",
        ] {
            assert!(
                survival.contains(expected),
                "missing {expected}\n{survival}"
            );
        }
        assert!(!survival.contains("area is 7 levels above"));
        assert!(!survival.contains("Compare the next usable gem level"));
        let current = snapshot.describe(Focus::Damage, Some(31), Some(29));
        assert!(current.contains("Client.txt last recorded level 29"));
        assert!(!current.contains("area is 7 levels above"));
        assert!(
            Snapshot::parse(&FIXTURE.replace("activeSkillSet=\"2\"", "activeSkillSet=\"5\""))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn identifies_the_saved_import_without_an_account_token() -> io::Result<()> {
        assert_eq!(
            import_id("abc")?,
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        let import = format!(
            r#"<Import lastCharacterHash="{}"/>"#,
            import_id("test_ranger")?
        );
        let xml = FIXTURE.replace("</PathOfBuilding>", &format!("{import}</PathOfBuilding>"));
        let snapshot = Snapshot::parse(&xml)?;
        assert!(snapshot.import_matches("Test_Ranger")?);
        assert!(!snapshot.import_matches("Test_Monk")?);
        let guide = Snapshot::parse(FIXTURE)?;
        assert!(!guide.import_matches("test_ranger")?);
        assert!(
            guide
                .describe(Focus::Damage, None, None)
                .contains("no recorded character import")
        );
        Ok(())
    }

    #[test]
    fn refreshes_changed_saves_and_keeps_failed_reads_from_crossing_characters() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "review-test-{}",
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_err(io::Error::other)?
                .as_nanos()
        ));
        std::fs::create_dir(&dir)?;
        let alpha = dir.join("alpha.xml");
        let beta = dir.join("beta.xml");
        let config = dir.join(FILE);
        std::fs::write(&alpha, FIXTURE)?;
        std::fs::write(
            &beta,
            FIXTURE.replace("Fixture Bow", "Second Character Bow"),
        )?;
        let mut settings = Settings::default();
        settings.bind("Test_Alpha", alpha.clone())?;
        settings.bind("Test_Beta", beta.clone())?;
        assert!(settings.bind("Test_Other", alpha.clone()).is_err());
        settings.save(Some(&config))?;
        let settings = Settings::load(Some(&config))?;

        let mut watch = WatchedSave::default();
        watch.select(settings.source("test_alpha"), "test_alpha");
        assert!(watch.poll(false));
        assert!(!watch.poll(false));
        std::fs::write(
            &alpha,
            FIXTURE.replace("Fixture Bow", "Changed Bow With New Rolls"),
        )?;
        assert!(watch.poll(false));
        let (snapshot, _) = watch.snapshot().unwrap();
        assert!(
            snapshot
                .describe(Focus::Damage, None, None)
                .contains("Changed Bow With New Rolls")
        );

        std::fs::write(&alpha, b"<PathOfBuilding>")?;
        assert!(watch.poll(false));
        assert!(watch.error.is_some());
        assert!(watch.snapshot().is_some());
        watch.select(settings.source("Test_Beta"), "Test_Beta");
        assert!(watch.snapshot().is_none());
        assert!(watch.error.is_none());
        assert!(watch.poll(false));
        let (snapshot, _) = watch.snapshot().unwrap();
        let report = snapshot.describe(Focus::Damage, None, None);
        assert!(report.contains("Second Character Bow"));
        assert!(!report.contains("Changed Bow With New Rolls"));

        for file in [alpha, beta, config] {
            std::fs::remove_file(file)?;
        }
        std::fs::remove_dir(dir)
    }
}
