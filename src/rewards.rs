use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{File, OpenOptions},
    io,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    campaign_edition::{is_full_release, paired_file},
    guide_progress::{Progress, RouteIdentity},
    reward_catalog,
    reward_log::{ChoiceOverride, Confirmation, ManualRewards, Observations},
    storage,
};

use crate::reward_catalog::GROUPS;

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
    manual: ManualRewards,
    tracked: Option<(String, String)>,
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

pub(crate) fn portable_profile_document(bytes: &[u8]) -> io::Result<String> {
    Ok(serde_json::to_string(&serde_json::from_slice::<Saved>(
        bytes,
    )?)?)
}

pub(crate) fn validate_profile_document(bytes: &[u8]) -> io::Result<()> {
    serde_json::from_slice::<Saved>(bytes)?;
    Ok(())
}

fn claims_path(rewards: &Path) -> PathBuf {
    paired_file(rewards, "reward-claims")
}

pub fn load_manual(path: &Path) -> io::Result<ManualRewards> {
    let saved: Option<Saved> = storage::read(path)?;
    let progress: Option<Progress> = storage::read(&paired_file(path, "progress")).ok().flatten();
    manual_from_saves(Some(path), saved.as_ref(), progress.as_ref())
}

pub fn load_manual_for_hud(path: &Path) -> io::Result<ManualRewards> {
    let saved: Option<Saved> = storage::read(path)?;
    manual_from_saves(Some(path), saved.as_ref(), None)
}

fn manual_from_saves(
    path: Option<&Path>,
    saved: Option<&Saved>,
    progress: Option<&Progress>,
) -> io::Result<ManualRewards> {
    let mut manual: ManualRewards = path
        .map(|path| storage::read(&claims_path(path)))
        .transpose()?
        .flatten()
        .unwrap_or_default();
    if let Some(saved) = saved {
        for character in saved.characters.values() {
            for id in &character.claimed {
                manual.add_legacy(&character.name, id);
            }
        }
    }
    let route = if path.is_some_and(is_full_release) {
        RouteIdentity::full_release()
    } else {
        RouteIdentity::bundled()
    };
    if let Some(state) = progress.and_then(|progress| progress.route_state(&route)) {
        for (key, checks) in &state.completed {
            if key.is_empty() {
                continue;
            }
            let name = saved
                .and_then(|saved| saved.characters.get(key))
                .map_or(key.as_str(), |record| record.name.as_str());
            for reward in reward_catalog::all().filter(|reward| {
                reward
                    .legacy_objective
                    .is_some_and(|objective| checks.contains(objective))
            }) {
                manual.add_legacy(name, reward.id);
            }
        }
    }
    Ok(manual)
}

pub fn set_manual(
    path: &Path,
    name: &str,
    reward: &str,
    checked: bool,
    choice: Option<ChoiceOverride>,
) -> io::Result<()> {
    let (_, name) = validated_name(name)?;
    let path = claims_path(path);
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    lock.lock()?;
    let mut manual: ManualRewards = storage::read(&path)?.unwrap_or_default();
    manual.set(&name, reward, checked, choice);
    storage::write(&path, &manual)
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
    let manual = manual_from_saves(Some(path), saved.as_ref(), None)?;
    Ok(GROUPS[4..]
        .iter()
        .flat_map(|(_, rewards)| *rewards)
        .filter(|reward| {
            manual
                .confirmation(&Observations::default(), key, reward.id, false)
                .is_some()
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
    let manual = path.map(load_manual).transpose()?.unwrap_or_default();
    Ok(count_unconfirmed(
        &manual,
        observed,
        character,
        group,
        path.is_some_and(is_full_release),
    ))
}

fn count_unconfirmed(
    manual: &ManualRewards,
    observed: &Observations,
    character: &str,
    group: usize,
    full_release: bool,
) -> usize {
    let key = character.to_lowercase();
    let Some((_, rewards)) = reward_catalog::groups(full_release).get(group) else {
        return 0;
    };
    rewards
        .iter()
        .filter(|reward| {
            manual
                .confirmation(observed, &key, reward.id, false)
                .is_none()
        })
        .count()
}
impl Checklist {
    pub fn unconfirmed(&self, observed: &Observations, character: &str, group: usize) -> usize {
        count_unconfirmed(
            &self.manual,
            observed,
            character,
            group,
            self.path.as_deref().is_some_and(is_full_release),
        )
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
        let progress = path.as_ref().and_then(|path| {
            storage::read::<Progress>(&paired_file(path, "progress"))
                .ok()
                .flatten()
        });
        let manual = manual_from_saves(path.as_deref(), Some(&saved), progress.as_ref())?;
        Ok(Self {
            path,
            saved,
            observed: Observations::default(),
            manual,
            tracked: None,
            linked: None,
            filtered: None,
            _lock: lock,
        })
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        let mut seen = BTreeSet::new();
        self.saved
            .characters
            .iter()
            .map(|(key, character)| (key.as_str(), character.name.as_str()))
            .chain(
                self.observed
                    .characters()
                    .map(|(key, character)| (key, character.name.as_str())),
            )
            .chain(self.manual.names())
            .chain(
                self.tracked
                    .iter()
                    .chain(&self.linked)
                    .chain(&self.filtered)
                    .map(|(key, name)| (key.as_str(), name.as_str())),
            )
            .filter_map(move |(key, name)| seen.insert(key).then_some(name))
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
                self.manual
                    .names()
                    .find_map(|(manual, name)| (manual == key).then_some(name))
            })
            .or_else(|| {
                self.filtered
                    .iter()
                    .chain(&self.tracked)
                    .chain(&self.linked)
                    .find(|(candidate, _)| candidate == key)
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

    pub fn sync_tracked(&mut self, name: Option<&str>) -> bool {
        let tracked = name.and_then(|name| validated_name(name).ok());
        if self.tracked == tracked {
            return false;
        }
        self.tracked = tracked;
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

    pub fn sync_manual(&mut self, progress: Option<&Progress>) -> bool {
        if self.path.is_none() {
            return false;
        }
        let Ok(manual) = manual_from_saves(self.path.as_deref(), Some(&self.saved), progress)
        else {
            return false;
        };
        if manual == self.manual {
            return false;
        }
        self.manual = manual;
        true
    }

    pub fn confirmation(&self, id: &str) -> Option<Confirmation<'_>> {
        self.manual
            .confirmation(&self.observed, self.active_key()?, id, false)
    }

    pub fn choice(&self, id: &str) -> Option<&ChoiceOverride> {
        self.manual.choice(self.active_key()?, id)
    }

    pub fn checked(&self, id: &str) -> bool {
        self.confirmation(id).is_some()
    }

    pub fn observed(&self, id: &str) -> bool {
        self.active_key()
            .and_then(|key| self.observed.get(key))
            .is_some_and(|character| character.claimed.contains(id))
    }

    pub fn toggle(&mut self, id: &str) -> io::Result<()> {
        if self.observed(id) {
            return Ok(());
        }
        self.record(id, !self.checked(id), None)
    }

    pub fn record_choice(&mut self, id: &str, choice: Option<ChoiceOverride>) -> io::Result<()> {
        let expected = reward_catalog::by_id(id)
            .filter(|reward| !reward.choices.is_empty())
            .ok_or_else(|| io::Error::other("This reward has no benefit to select."))?;
        if let Some(ChoiceOverride::Selected(id)) = &choice
            && !expected.choices.iter().any(|choice| choice.id == id)
        {
            return Err(io::Error::other(
                "Select one of this reward's listed benefits.",
            ));
        }
        let checked = choice.is_some()
            || self
                .active_key()
                .is_some_and(|key| self.manual.checked(key, id));
        self.record(id, checked, choice)
    }

    fn record(
        &mut self,
        id: &str,
        checked: bool,
        choice: Option<ChoiceOverride>,
    ) -> io::Result<()> {
        if reward_catalog::by_id(id).is_none() {
            return Err(io::Error::other("Unknown reward."));
        }
        let name = self
            .active_name()
            .ok_or_else(|| io::Error::other("Choose a character first."))?
            .to_owned();
        if let Some(path) = &self.path {
            set_manual(path, &name, id, checked, choice.clone())?;
        }
        self.manual.set(&name, id, checked, choice);
        Ok(())
    }
    fn active_key(&self) -> Option<&str> {
        self.filtered
            .as_ref()
            .map(|(key, _)| key.as_str())
            .or(self.saved.active.as_deref())
            .or_else(|| self.tracked.as_ref().map(|(key, _)| key.as_str()))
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
        let folder = std::env::temp_dir().join(format!("campaign-checklist-{id}"));
        fs::create_dir(&folder)?;
        Ok(folder.join("rewards.json"))
    }

    fn clean_fixture(path: &Path) -> io::Result<()> {
        let folder = path.parent().expect("fixture folder");
        for entry in fs::read_dir(folder)? {
            fs::remove_file(entry?.path())?;
        }
        fs::remove_dir(folder)
    }

    #[test]
    fn editable_build_reward_settings_do_not_confirm_earned_bonuses() -> io::Result<()> {
        use crate::{
            build::{Build, Link},
            guide::{Guide, Tracker},
        };

        let build = Build::import(
            r#"<PathOfBuilding2>
                <Build className="Ranger" level="45"/>
                <Skills activeSkillSet="1"><SkillSet id="1"><Skill>
                    <Gem gemId="Metadata/Items/Gems/SkillGemLightningArrow" nameSpec="Lightning Arrow"/>
                </Skill></SkillSet></Skills>
                <Config activeConfigSet="1"><ConfigSet id="1" title="Fixture">
                    <Input name="questAct 1ClearfellBeira" boolean="true"/>
                    <Input name="questAct 1FreythornKing In The Mists" boolean="true"/>
                </ConfigSet></Config>
            </PathOfBuilding2>"#,
            None,
        )
        .map_err(io::Error::other)?;
        let link = Link {
            character: "Fixture_Ranger".into(),
            build: Some(build),
            fallback_level: None,
        };

        let path = temp_path()?;
        let mut checklist = Checklist::open(Some(path.clone()))?;
        checklist.switch("Fixture_Ranger")?;
        let mut guide = Tracker::new(
            Guide::bundled(crate::campaign_edition::Edition::EarlyAccess)?,
            None,
        );
        guide.select_profile(Some(link.character.clone()));
        guide.set_linked_character(&link.character);
        guide.on_zone(Some("G1_12".into()));
        checklist.sync_observed(guide.detected_rewards().clone(), &link.character);

        assert_eq!(checklist.active_name(), Some("Fixture_Ranger"));
        for id in ["beira", "gembloom", "gemrot"] {
            assert!(!checklist.checked(id));
        }

        checklist.toggle("gembloom")?;
        assert!(checklist.checked("gembloom"));
        assert!(!checklist.checked("gemrot"));
        checklist.switch("Fixture_Monk")?;
        assert!(!checklist.checked("gembloom"));
        checklist.switch("Fixture_Ranger")?;
        assert!(checklist.checked("gembloom"));
        checklist.toggle("gembloom")?;
        assert!(!checklist.checked("gembloom"));
        drop(checklist);
        clean_fixture(&path)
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
        clean_fixture(&path)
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
        clean_fixture(&path)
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
        assert_eq!(ids.len(), 29);
        for (_, rewards) in &reward_catalog::groups(true)[4..] {
            for reward in *rewards {
                assert!(ids.insert(reward.id), "duplicate reward {}", reward.id);
            }
        }
        assert_eq!(ids.len(), 35);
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
        clean_fixture(&path)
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
        assert_eq!(unconfirmed(None, &detected, "Ranger", 5)?, 0);
        assert_eq!(checklist.unconfirmed(&detected, "Ranger", 5), 0);
        assert_eq!(
            count_unconfirmed(&ManualRewards::default(), &detected, "Ranger", 5, true),
            2
        );
        drop(checklist);
        clean_fixture(&path)
    }

    #[test]
    fn guide_and_checklist_share_named_receipts_and_manual_choice_corrections() -> io::Result<()> {
        use crate::{
            client_log::{Area, Event, Update},
            guide::{Guide, Tracker},
            reward_log::ClaimSource,
        };

        let path = temp_path()?;
        let progress_path = path.with_file_name("progress.json");
        let mut guide = Tracker::new(Guide::load(None).expect("bundled guide"), None);
        let events = || {
            vec![
                Event::Character("Fixture_Ranger".into(), 20),
                Event::Area(Area {
                    id: "G2_6".into(),
                    level: 22,
                }),
                Event::Reward {
                    character: Some("Fixture_Party".into()),
                    effect: "30% increased [Charm] Effect Duration.",
                },
                Event::Reward {
                    character: Some("Fixture_Ranger".into()),
                    effect: "+1 [Charm] Slot.",
                },
                Event::Reward {
                    character: Some("Fixture_Ranger".into()),
                    effect: "30% increased [Charm] Charges gained.",
                },
            ]
        };
        assert!(guide.apply_log(Update {
            replay: false,
            events: events()
        }));
        let reward_index = guide
            .objectives()
            .find(|step| step.text.contains("Relic Altar"))
            .expect("Ancient Vows reward on the Valley of the Titans page")
            .index;
        let explanation = |guide: &Tracker| guide.objective_explanation(reward_index).unwrap();
        assert!(explanation(&guide).contains("game log confirmed"));
        assert!(explanation(&guide).contains("30% increased charm charges gained"));
        assert!(!explanation(&guide).contains("duration"));
        assert_eq!(
            guide
                .detected_rewards()
                .get("fixture_ranger")
                .unwrap()
                .claimed
                .len(),
            1
        );
        guide.apply_log(Update {
            replay: true,
            events: events(),
        });
        assert_eq!(
            guide
                .detected_rewards()
                .get("fixture_ranger")
                .unwrap()
                .claimed
                .len(),
            1
        );
        storage::write(&progress_path, &guide.progress())?;
        {
            let mut checklist = Checklist::open(Some(path.clone()))?;
            checklist.sync_observed(guide.detected_rewards().clone(), "Fixture_Ranger");
            let confirmation = checklist.confirmation("ancient-vows").unwrap();
            assert_eq!(confirmation.source, ClaimSource::Log);
            assert_eq!(confirmation.benefit, Some("charges"));
            checklist.record_choice("ancient-vows", Some(ChoiceOverride::Unknown))?;
            guide.sync_manual_rewards(load_manual_for_hud(&path)?);
            assert!(explanation(&guide).contains("Choice unknown"));
            checklist.record_choice(
                "ancient-vows",
                Some(ChoiceOverride::Selected("duration".into())),
            )?;
        }
        let mut resumed = Tracker::new(
            Guide::load(None).expect("bundled guide"),
            storage::read(&progress_path)?,
        );
        resumed.select_profile(Some("Fixture_Ranger".into()));
        resumed.on_zone(Some("G2_6".into()));
        resumed.sync_manual_rewards(load_manual_for_hud(&path)?);
        assert!(
            explanation(&resumed).contains("Recorded choice · 30% increased charm effect duration")
        );
        {
            let mut checklist = Checklist::open(Some(path.clone()))?;
            checklist.sync_observed(resumed.detected_rewards().clone(), "Fixture_Ranger");
            let confirmation = checklist.confirmation("ancient-vows").unwrap();
            assert_eq!(confirmation.benefit, Some("duration"));
            assert!(confirmation.manual_choice);
            checklist.switch("Fixture_Party")?;
            let confirmation = checklist.confirmation("ancient-vows").unwrap();
            assert_eq!(confirmation.benefit, Some("duration"));
            assert!(!confirmation.manual_choice);
            checklist.switch("Fixture_Monk")?;
            assert!(!checklist.checked("ancient-vows"));
        }
        clean_fixture(&path)
    }

    #[test]
    fn release_benefits_survive_restart_and_never_count_as_interludes() -> io::Result<()> {
        let legacy = temp_path()?;
        let path = legacy.with_file_name("rewards.full-release._.json");
        let mut rewards = Checklist::open(Some(path.clone()))?;
        rewards.switch("Fixture_Runner")?;
        let observed = Observations::default();
        for (index, (_, group)) in reward_catalog::groups(true).iter().enumerate().skip(4) {
            assert_eq!(
                unconfirmed(Some(&path), &observed, "Fixture_Runner", index)?,
                group.len()
            );
            for reward in *group {
                rewards.toggle(reward.id)?;
            }
        }
        drop(rewards);
        let mut saved = Checklist::open(Some(path.clone()))?;
        for group in [4, 5] {
            assert_eq!(
                unconfirmed(Some(&path), &observed, "Fixture_Runner", group)?,
                0
            );
            assert!(unconfirmed(Some(&path), &observed, "Other_Runner", group)? > 0);
        }
        assert!(saved.checked("refuge-book"));
        saved.toggle("refuge-book")?;
        assert_eq!(unconfirmed(Some(&path), &observed, "Fixture_Runner", 5)?, 1);
        assert!(!legacy.exists());
        drop(saved);
        clean_fixture(&path)
    }

    #[test]
    fn ambiguous_grants_and_visits_stay_unconfirmed_until_manual_check() -> io::Result<()> {
        use crate::guide::{Guide, Tracker};

        let path = temp_path()?;
        let mut guide = Tracker::new(Guide::load(None).expect("bundled guide"), None);
        guide.select_profile(Some("Fixture_Ranger".into()));
        guide.on_zone(Some("G1_12".into()));
        let reward_index = guide
            .objectives()
            .find(|step| step.text.contains("Gembloom"))
            .expect("Gembloom reward in Freythorn")
            .index;
        assert!(!guide.reward_at(reward_index).unwrap().2);
        let mut detected = Observations::default();
        assert!(!detected.record(
            "Fixture_Ranger",
            "2 Weapon Set Passive Skill Points.",
            Some("G1_town")
        ));
        assert!(!detected.record("Fixture_Ranger", "+30 to [Spirit|Spirit].", Some("G1_town")));
        assert!(detected.record("Fixture_Party", "+30 to [Spirit|Spirit].", Some("G1_12")));
        guide.merge_reward_history(detected.clone());
        assert!(!guide.reward_at(reward_index).unwrap().2);
        set_manual(&path, "Fixture_Ranger", "gembloom", true, None)?;
        guide.sync_manual_rewards(load_manual_for_hud(&path)?);
        assert!(guide.reward_at(reward_index).unwrap().2);
        assert!(
            guide
                .objective_explanation(reward_index)
                .unwrap()
                .contains("checked manually")
        );
        {
            let mut checklist = Checklist::open(Some(path.clone()))?;
            checklist.sync_observed(detected, "Fixture_Ranger");
            assert!(checklist.checked("gembloom"));
            checklist.toggle("gembloom")?;
            assert!(!checklist.checked("gembloom"));
        }
        guide.sync_manual_rewards(load_manual_for_hud(&path)?);
        assert!(!guide.reward_at(reward_index).unwrap().2);

        // A decision from the old route migrates into the checklist. Undo must
        // still win when the older checked objective is read after a restart.
        let mut old = Tracker::new(Guide::load(None).expect("bundled guide"), None);
        old.select_profile(Some("Fixture_Legacy".into()));
        old.on_zone(Some("G1_12".into()));
        assert!(old.toggle_objective(reward_index));
        storage::write(&path.with_file_name("progress.json"), &old.progress())?;
        {
            let mut checklist = Checklist::open(Some(path.clone()))?;
            checklist.switch("Fixture_Legacy")?;
            assert!(checklist.checked("gembloom"));
            checklist.toggle("gembloom")?;
        }
        old.sync_manual_rewards(load_manual_for_hud(&path)?);
        assert!(!old.reward_at(reward_index).unwrap().2);
        let checklist = Checklist::open(Some(path.clone()))?;
        assert!(!checklist.checked("gembloom"));
        drop(checklist);
        clean_fixture(&path)
    }
}
