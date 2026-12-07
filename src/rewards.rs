use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{File, OpenOptions},
    io,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{reward_log::Observations, storage};

pub struct Reward {
    pub id: &'static str,
    pub source: &'static str,
    pub effect: &'static str,
}

const fn reward(id: &'static str, source: &'static str, effect: &'static str) -> Reward {
    Reward { id, source, effect }
}

pub const GROUPS: &[(&str, &[Reward])] = &[
    (
        "Act 1",
        &[
            reward("beira", "Clearfell • Beira", "+10% cold resistance"),
            reward(
                "crowbell",
                "Hunting Grounds • Crowbell",
                "2 weapon set passive points",
            ),
            reward(
                "gembloom",
                "Freythorn • King in the Mists",
                "+30 Spirit from the Gembloom Skull",
            ),
            reward(
                "una-lute",
                "Ogham Farmlands • Una's Lute",
                "2 weapon set passive points",
            ),
            reward("candlemass", "Ogham Manor • Candlemass", "+20 maximum life"),
        ],
    ),
    (
        "Act 2",
        &[
            reward("kabala", "Keth • Kabala", "2 weapon set passive points"),
            reward(
                "ancient-vows",
                "Valley of the Titans • Relic Altar",
                "+1 charm slot and a choice of charm bonus",
            ),
            reward(
                "final-letter",
                "Deshar • Fallen Dekhara's letter",
                "2 weapon set passive points from Shambrin",
            ),
            reward(
                "garukhan",
                "Spires of Deshar • Sisters of Garukhan",
                "+10% lightning resistance",
            ),
        ],
    ),
    (
        "Act 3",
        &[
            reward(
                "silverfist",
                "Jungle Ruins • Mighty Silverfist",
                "2 weapon set passive points",
            ),
            reward(
                "venom-draught",
                "Venom Crypts • Corpse-Snake Venom",
                "Choose a permanent draught from Servi",
            ),
            reward(
                "blackjaw",
                "Jiquani's Machinarium • Blackjaw",
                "+10% fire resistance from the Flame Core",
            ),
            reward(
                "gemrot",
                "Azak Bog • Ignagduk",
                "+30 Spirit from the Gemrot Skull",
            ),
            reward(
                "sacrificial-heart",
                "Aggorat • Sacrificial Heart",
                "2 weapon set passive points at the Dais",
            ),
        ],
    ),
    (
        "Act 4",
        &[
            reward(
                "sulphite",
                "Isle of Kin • The Blind Beast quest",
                "+10% lightning resistance from the Sulphite Potion",
            ),
            reward(
                "mist-tome",
                "Journey's End • Omniphobia / Dark Mists",
                "2 weapon set passive points from the Mist-shrouded Tome",
            ),
            reward(
                "navali-rest",
                "Eye of Hinekora • Silent Hall",
                "5% increased maximum mana",
            ),
            reward(
                "tawhoa",
                "Halls of the Dead • Tawhoa's Test",
                "Tattoo choice of Dexterity or lightning resistance",
            ),
            reward(
                "tasalio",
                "Halls of the Dead • Tasalio's Test",
                "Tattoo choice of Intelligence or cold resistance",
            ),
            reward(
                "ngamahu",
                "Halls of the Dead • Ngamahu's Test",
                "Tattoo choice of Strength or fire resistance",
            ),
            reward(
                "hinekora-tattoo",
                "Trial of the Ancestors • Yama and Navali",
                "2 weapon set passive points from Navali after Yama",
            ),
            reward(
                "justice",
                "Abandoned Prison • Goddess of Justice",
                "Choose increased life or mana recovery from flasks",
            ),
        ],
    ),
    (
        "Early Access Interludes",
        &[
            reward(
                "warden-ledger",
                "Wolvenhold • Oswin",
                "2 weapon set passive points from the Warden's Ledger",
            ),
            reward(
                "khari-bosses",
                "Khari Crossing • Akthi and Anundr",
                "2 weapon set passive points",
            ),
            reward(
                "molten-gift",
                "Khari Crossing • Molten Shrine",
                "5% increased maximum life",
            ),
            reward(
                "seven-pillars",
                "Qimah • The Seven Pillars",
                "Choose a bonus at one of the pillars",
            ),
            reward(
                "cave-yeti",
                "Howling Caves • Abominable Yeti",
                "2 weapon set passive points",
            ),
            reward(
                "gemcrust",
                "Kriar Village • Lythara",
                "+40 Spirit from the Gemcrust Skull",
            ),
            reward(
                "siege-oriath",
                "Kingsmarch • Siege of Oriath",
                "2 weapon set passive points from the interlude finale",
            ),
        ],
    ),
];

#[derive(Clone, Default, Deserialize, Serialize)]
struct Saved {
    active: Option<String>,
    characters: BTreeMap<String, Character>,
    #[serde(default)]
    selection_revision: u64,
}

#[derive(Clone, Deserialize, Serialize)]
struct Character {
    name: String,
    claimed: BTreeSet<String>,
}

pub struct Checklist {
    path: Option<PathBuf>,
    saved: Saved,
    observed: Observations,
    linked: Option<(String, String)>,
    filtered: Option<(String, String)>,
    // The Windows handle holds exclusive access for this window's lifetime.
    _lock: Option<File>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Selection {
    pub character: String,
    revision: u64,
}

pub fn selected_character(path: &Path) -> io::Result<Option<Selection>> {
    Ok(storage::read::<Saved>(path)?.and_then(|saved| {
        let key = saved.active?;
        let character = saved
            .characters
            .get(&key)
            .map_or(key, |record| record.name.clone());
        Some(Selection {
            character,
            revision: saved.selection_revision,
        })
    }))
}

pub fn has_character(path: &Path, key: &str) -> io::Result<bool> {
    Ok(storage::read::<Saved>(path)?.is_some_and(|saved| saved.characters.contains_key(key)))
}

pub fn legacy_interlude_claims(
    path: &Path,
    key: &str,
    observed: Option<&BTreeSet<String>>,
) -> io::Result<Vec<&'static str>> {
    let saved = storage::read::<Saved>(path)?;
    let manual = saved.as_ref().and_then(|saved| saved.characters.get(key));
    Ok(GROUPS[4..]
        .iter()
        .flat_map(|(_, rewards)| *rewards)
        .filter(|reward| {
            manual.is_some_and(|character| character.claimed.contains(reward.id))
                || observed.is_some_and(|claims| claims.contains(reward.id))
        })
        .map(|reward| reward.source)
        .collect())
}

pub fn unconfirmed(
    path: Option<&Path>,
    observed: &Observations,
    character: &str,
    group: usize,
) -> io::Result<usize> {
    let saved = path.map(storage::read::<Saved>).transpose()?.flatten();
    Ok(count_unconfirmed(
        saved.as_ref(),
        observed,
        character,
        group,
    ))
}

fn count_unconfirmed(
    saved: Option<&Saved>,
    observed: &Observations,
    character: &str,
    group: usize,
) -> usize {
    let key = character.to_lowercase();
    let manual = saved.and_then(|saved| saved.characters.get(&key));
    let logged = observed.get(&key);
    GROUPS[group]
        .1
        .iter()
        .filter(|reward| {
            !manual.is_some_and(|record| record.claimed.contains(reward.id))
                && !logged.is_some_and(|record| record.claimed.contains(reward.id))
        })
        .count()
}

impl Checklist {
    pub fn unconfirmed(&self, observed: &Observations, character: &str, group: usize) -> usize {
        count_unconfirmed(Some(&self.saved), observed, character, group)
    }

    pub fn open(path: Option<PathBuf>) -> io::Result<Self> {
        let (saved, lock) = match &path {
            Some(path) => {
                let lock = OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .share_mode(0)
                    .open(path.with_extension("lock"))?;
                (storage::read(path)?.unwrap_or_default(), Some(lock))
            }
            None => (Saved::default(), None),
        };
        Ok(Self {
            path,
            saved,
            observed: Observations::default(),
            linked: None,
            filtered: None,
            _lock: lock,
        })
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        let saved = &self.saved.characters;
        let observed = self.observed.characters().filter_map(|(key, character)| {
            (!saved.contains_key(key)).then_some(character.name.as_str())
        });
        let linked = self.linked.as_ref().and_then(|(key, name)| {
            (!saved.contains_key(key) && self.observed.get(key).is_none()).then_some(name.as_str())
        });
        let filtered = self.filtered.as_ref().and_then(|(key, name)| {
            (!saved.contains_key(key)
                && self.observed.get(key).is_none()
                && self.linked.as_ref().is_none_or(|(linked, _)| linked != key))
            .then_some(name.as_str())
        });
        saved
            .values()
            .map(|character| character.name.as_str())
            .chain(observed)
            .chain(linked)
            .chain(filtered)
    }

    pub fn active_name(&self) -> Option<&str> {
        let key = self.active_key()?;
        self.saved
            .characters
            .get(key)
            .map(|character| character.name.as_str())
            .or_else(|| {
                self.observed
                    .get(key)
                    .map(|character| character.name.as_str())
            })
            .or_else(|| {
                self.filtered
                    .as_ref()
                    .or(self.linked.as_ref())
                    .map(|(_, name)| name.as_str())
            })
    }

    pub fn sync_observed(&mut self, observed: Observations, linked: &str) -> bool {
        let linked = linked.trim();
        let linked = (!linked.is_empty()).then(|| (linked.to_lowercase(), linked.to_owned()));
        if self.observed == observed && self.linked == linked {
            return false;
        }
        self.observed = observed;
        self.linked = linked;
        true
    }

    pub fn switch(&mut self, name: &str) -> io::Result<()> {
        let (key, name) = validated_name(name)?;
        let mut next = self.saved.clone();
        next.characters
            .entry(key.clone())
            .or_insert_with(|| Character {
                name,
                claimed: BTreeSet::new(),
            });
        next.active = Some(key);
        next.selection_revision = next.selection_revision.wrapping_add(1);
        self.commit(next)?;
        self.filtered = None;
        Ok(())
    }

    pub fn filter_to(&mut self, name: &str) -> io::Result<()> {
        self.filtered = Some(validated_name(name)?);
        Ok(())
    }

    pub fn checked(&self, id: &str) -> bool {
        self.observed(id)
            || self
                .active_key()
                .and_then(|key| self.saved.characters.get(key))
                .is_some_and(|character| character.claimed.contains(id))
    }

    pub fn observed(&self, id: &str) -> bool {
        self.active_key()
            .and_then(|key| self.observed.get(key))
            .is_some_and(|character| character.claimed.contains(id))
    }

    pub fn toggle(&mut self, id: &str) -> io::Result<()> {
        if !GROUPS
            .iter()
            .any(|(_, rewards)| rewards.iter().any(|reward| reward.id == id))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Unknown reward.",
            ));
        }
        if self.observed(id) {
            return Ok(());
        }
        let (Some(key), Some(name)) = (self.active_key(), self.active_name()) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Choose a character first.",
            ));
        };
        let mut next = self.saved.clone();
        let character = next
            .characters
            .entry(key.to_owned())
            .or_insert_with(|| Character {
                name: name.to_owned(),
                claimed: BTreeSet::new(),
            });
        if !character.claimed.remove(id) {
            character.claimed.insert(id.to_owned());
        }
        self.commit(next)
    }

    fn active_key(&self) -> Option<&str> {
        self.filtered
            .as_ref()
            .map(|(key, _)| key.as_str())
            .or(self.saved.active.as_deref())
            .or_else(|| self.linked.as_ref().map(|(key, _)| key.as_str()))
    }

    fn commit(&mut self, next: Saved) -> io::Result<()> {
        if let Some(path) = &self.path {
            storage::write(path, &next)?;
        }
        self.saved = next;
        Ok(())
    }
}

fn validated_name(name: &str) -> io::Result<(String, String)> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 40 || name.chars().any(char::is_control) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Enter a character name (1–40 characters).",
        ));
    }
    Ok((name.to_lowercase(), name.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    fn temp_path() -> io::Result<PathBuf> {
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        Ok(std::env::temp_dir().join(format!("campaign-checklist-{id}.json")))
    }

    #[test]
    fn preserves_two_characters_across_restarts_and_unchecking() -> io::Result<()> {
        let path = temp_path()?;
        {
            let mut checklist = Checklist::open(Some(path.clone()))?;
            assert!(checklist.toggle("beira").is_err());
            checklist.switch("Ranger_Alpha")?;
            checklist.toggle("beira")?;
            checklist.toggle("gembloom")?;
            checklist.switch("Monk_Beta")?;
            assert!(!checklist.checked("beira"));
            checklist.toggle("crowbell")?;
        }
        {
            let mut checklist = Checklist::open(Some(path.clone()))?;
            assert_eq!(checklist.active_name(), Some("Monk_Beta"));
            assert!(checklist.checked("crowbell"));
            assert!(!checklist.checked("gembloom"));
            checklist.switch("  ranger_alpha  ")?;
            assert_eq!(checklist.active_name(), Some("Ranger_Alpha"));
            assert!(checklist.checked("beira") && checklist.checked("gembloom"));
            assert!(!checklist.checked("crowbell"));
            checklist.toggle("beira")?;
        }
        {
            let mut checklist = Checklist::open(Some(path.clone()))?;
            assert_eq!(checklist.names().count(), 2);
            assert_eq!(checklist.active_name(), Some("Ranger_Alpha"));
            assert!(!checklist.checked("beira") && checklist.checked("gembloom"));
            checklist.switch("Monk_Beta")?;
            assert!(checklist.checked("crowbell"));
            assert!(!checklist.checked("beira"));
        }
        fs::remove_file(path.with_extension("lock"))?;
        fs::remove_file(path)
    }

    #[test]
    fn excludes_concurrent_windows_and_preserves_corrupt_data() -> io::Result<()> {
        let path = temp_path()?;
        let first = Checklist::open(Some(path.clone()))?;
        assert!(Checklist::open(Some(path.clone())).is_err());
        drop(first);
        fs::write(&path, b"{incomplete")?;
        assert!(Checklist::open(Some(path.clone())).is_err());
        assert_eq!(fs::read(&path)?, b"{incomplete");
        fs::remove_file(path.with_extension("lock"))?;
        fs::remove_file(path)
    }

    #[test]
    fn reward_ids_are_unique_and_fit_the_view() {
        let mut ids = BTreeSet::new();
        for (_, rewards) in GROUPS {
            assert!(!rewards.is_empty() && rewards.len() <= 8);
            for reward in *rewards {
                assert!(ids.insert(reward.id), "duplicate reward {}", reward.id);
            }
        }
    }

    #[test]
    fn combines_detected_and_manual_rewards_for_each_character() -> io::Result<()> {
        let path = temp_path()?;
        let mut detected = Observations::default();
        detected.record("Ranger_One", "+30 to [Spirit|Spirit].", Some("G1_12"));
        detected.record(
            "Monk_Two",
            "2 Weapon Set Passive Skill Points.",
            Some("G1_11"),
        );
        {
            let mut checklist = Checklist::open(Some(path.clone()))?;
            assert!(checklist.sync_observed(detected.clone(), "RANGER_ONE"));
            assert_eq!(checklist.active_name(), Some("Ranger_One"));
            assert_eq!(checklist.names().count(), 2);
            assert!(checklist.observed("gembloom") && checklist.checked("gembloom"));
            assert!(!checklist.checked("crowbell"));
            checklist.toggle("una-lute")?;
            checklist.toggle("gembloom")?;
            assert!(checklist.checked("gembloom"));
            checklist.switch("Monk_Two")?;
            assert!(checklist.checked("crowbell"));
            assert!(!checklist.checked("gembloom") && !checklist.checked("una-lute"));
        }
        {
            let mut checklist = Checklist::open(Some(path.clone()))?;
            checklist.sync_observed(detected, "Ranger_One");
            assert_eq!(checklist.active_name(), Some("Monk_Two"));
            checklist.switch("ranger_one")?;
            assert!(checklist.checked("una-lute") && checklist.checked("gembloom"));
            assert!(!checklist.observed("una-lute"));
        }
        fs::remove_file(path.with_extension("lock"))?;
        fs::remove_file(path)
    }

    #[test]
    fn unconfirmed_counts_union_for_the_named_character_and_act() -> io::Result<()> {
        let path = temp_path()?;
        let mut checklist = Checklist::open(Some(path.clone()))?;
        checklist.switch("Ranger")?;
        checklist.toggle("beira")?;
        checklist.toggle("una-lute")?;
        checklist.toggle("kabala")?;
        checklist.switch("Monk")?;
        checklist.toggle("crowbell")?;
        let mut detected = Observations::default();
        detected.record("Ranger", crate::reward_log::BEIRA_EFFECT, Some("G1_2"));
        detected.record("RANGER", "+30 to [Spirit|Spirit].", Some("G1_12"));
        assert_eq!(unconfirmed(Some(&path), &detected, "ranger", 0)?, 2);
        assert_eq!(unconfirmed(Some(&path), &detected, "ranger", 1)?, 3);
        assert_eq!(unconfirmed(Some(&path), &detected, "Monk", 0)?, 4);
        drop(checklist);
        fs::remove_file(path.with_extension("lock"))?;
        fs::remove_file(path)
    }
}
