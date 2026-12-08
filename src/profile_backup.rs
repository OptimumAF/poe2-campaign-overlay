use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    build::Link,
    campaign_edition::{Config, Edition, Selection, Start, profile_sidecar},
    guide_progress::Progress,
    preferences::Preferences,
    quest_choices::QuestPlans,
    reward_cleanup::Plans,
    reward_log::ManualRewards,
    rewards,
    route_preferences::Profiles,
    storage,
    town_errands::Searches,
};

const VERSION: u32 = 1;
const MAX_BACKUP: usize = 24 * 1024 * 1024;
const REGISTRY: &str = "campaign-profiles.json";
const JOURNAL: &str = "profile-restore.json";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Profile {
    pub selection: Selection,
    #[serde(default)]
    pub archived: bool,
}

impl Profile {
    pub fn title(&self) -> String {
        let selection = &self.selection;
        let edition = match selection.edition {
            Edition::EarlyAccess => "Early Access",
            Edition::FullRelease => "Full Release",
        };
        [
            self.archived.then_some("Archived"),
            Some(edition),
            (!selection.league.is_empty()).then_some(selection.league.as_str()),
            (!selection.run.is_empty()).then_some(selection.run.as_str()),
            Some(if selection.character.is_empty() {
                "Unassigned"
            } else {
                &selection.character
            }),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
enum Document {
    Progress,
    Rewards,
    RewardClaims,
    RoutePreferences,
    RewardCleanup,
    TownSearches,
    BuildLink,
    QuestChoices,
    Appearance,
}

impl Document {
    const ALL: [Self; 9] = [
        Self::Progress,
        Self::Rewards,
        Self::RewardClaims,
        Self::RoutePreferences,
        Self::RewardCleanup,
        Self::TownSearches,
        Self::BuildLink,
        Self::QuestChoices,
        Self::Appearance,
    ];

    fn path(self, root: &Path, selection: &Selection) -> PathBuf {
        let stem = match self {
            Self::Progress => "progress",
            Self::Rewards => "rewards",
            Self::RewardClaims => "reward-claims",
            Self::RoutePreferences => "route-preferences",
            Self::RewardCleanup => "reward-cleanup",
            Self::TownSearches => "town-searches",
            Self::BuildLink => "build-link",
            Self::QuestChoices => "quest-choices",
            Self::Appearance => "overlay-settings",
        };
        if matches!(
            self,
            Self::BuildLink | Self::QuestChoices | Self::Appearance
        ) {
            profile_sidecar(&selection.file(root, "progress"), stem)
        } else {
            selection.file(root, stem)
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Progress => "Campaign progress and saved log observations",
            Self::Rewards => "Reward checklist and selected character",
            Self::RewardClaims => "Reward choices and manual confirmations",
            Self::RoutePreferences => "Route presets and deferred objectives",
            Self::RewardCleanup => "Reward cleanup plans",
            Self::TownSearches => "Saved town searches",
            Self::BuildLink => "Linked build data",
            Self::QuestChoices => "Build-specific quest plans",
            Self::Appearance => "Overlay appearance and placement",
        }
    }

    fn portable(self, bytes: &[u8]) -> io::Result<String> {
        fn known_fields<T: serde::de::DeserializeOwned + Serialize>(
            bytes: &[u8],
        ) -> io::Result<String> {
            Ok(serde_json::to_string(&serde_json::from_slice::<T>(bytes)?)?)
        }
        match self {
            Self::Progress => {
                let mut progress: Progress = serde_json::from_slice(bytes)?;
                progress.upgrade();
                Ok(serde_json::to_string(&progress)?)
            }
            Self::Rewards => rewards::portable_profile_document(bytes),
            Self::RewardClaims => known_fields::<ManualRewards>(bytes),
            Self::RoutePreferences => known_fields::<Profiles>(bytes),
            Self::RewardCleanup => known_fields::<Plans>(bytes),
            Self::TownSearches => known_fields::<Searches>(bytes),
            _ => Err(invalid(
                "The selected document requires an explicit export option.",
            )),
        }
    }

    fn validate(self, bytes: &[u8]) -> io::Result<()> {
        match self {
            Self::Progress => {
                serde_json::from_slice::<Progress>(bytes)?;
            }
            Self::Rewards => rewards::validate_profile_document(bytes)?,
            Self::RewardClaims => {
                serde_json::from_slice::<ManualRewards>(bytes)?;
            }
            Self::RoutePreferences => {
                serde_json::from_slice::<Profiles>(bytes)?;
            }
            Self::RewardCleanup => {
                serde_json::from_slice::<Plans>(bytes)?;
            }
            Self::TownSearches => {
                serde_json::from_slice::<Searches>(bytes)?;
            }
            Self::BuildLink => {
                serde_json::from_slice::<Link>(bytes)?;
            }
            Self::QuestChoices => {
                serde_json::from_slice::<QuestPlans>(bytes)?;
            }
            Self::Appearance => {
                serde_json::from_slice::<Preferences>(bytes)?;
            }
        }
        Ok(())
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub fn same_scope(left: &Selection, right: &Selection) -> bool {
    left.edition == right.edition && left.league == right.league && left.run == right.run
}

fn saved(mut selection: Selection) -> Selection {
    selection.start = Start::Saved;
    selection
}

fn named(selection: &Selection) -> io::Result<()> {
    selection.validate()?;
    if selection.run.is_empty() || selection.character.is_empty() || selection.start != Start::Saved
    {
        return Err(invalid("Enter a run name and the in-game character name."));
    }
    Ok(())
}

fn label_ok(value: &str) -> bool {
    !value.trim().is_empty() && value.chars().count() <= 64 && !value.chars().any(char::is_control)
}

fn read_limit(file: File) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(MAX_BACKUP as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BACKUP {
        return Err(invalid("The profile data exceeds the 24 MiB limit."));
    }
    Ok(bytes)
}

fn registered(root: &Path) -> io::Result<Vec<Profile>> {
    let profiles: Vec<Profile> = storage::read(&root.join(REGISTRY))?.unwrap_or_default();
    for (index, profile) in profiles.iter().enumerate() {
        profile.selection.validate()?;
        if profiles[..index]
            .iter()
            .any(|prior| same_scope(&prior.selection, &profile.selection))
        {
            return Err(invalid("The campaign profile list has duplicate entries."));
        }
    }
    Ok(profiles)
}

pub fn known(root: &Path) -> io::Result<Vec<Profile>> {
    let mut entries = registered(root)?;
    let active = saved(Config::load(root)?.active.unwrap_or_default());
    if let Some(entry) = entries
        .iter_mut()
        .find(|entry| same_scope(&entry.selection, &active))
    {
        entry.selection = active.clone();
    } else {
        entries.insert(
            0,
            Profile {
                selection: active.clone(),
                archived: false,
            },
        );
    }
    let files = fs::read_dir(root)?;
    for file in files {
        let filename = file?.file_name();
        let Some(filename) = filename.to_str() else {
            continue;
        };
        let parts: Vec<_> = filename.split('.').collect();
        let (edition, league) = match parts.as_slice() {
            ["progress" | "rewards", "json"] => (Edition::EarlyAccess, ""),
            ["progress" | "rewards", "early-access", league, "json"] => {
                (Edition::EarlyAccess, *league)
            }
            ["progress" | "rewards", "full-release", league, "json"] => {
                (Edition::FullRelease, *league)
            }
            _ => continue,
        };
        let league = if league == "_" { "" } else { league };
        let Ok(mut selection) = Selection::new(edition, league, "", Start::Saved) else {
            continue;
        };
        if selection
            .file(root, parts[0])
            .file_name()
            .and_then(|name| name.to_str())
            != Some(filename)
            || entries
                .iter()
                .any(|entry| same_scope(&entry.selection, &selection))
        {
            continue;
        }
        if let Ok(Some(actor)) = rewards::selected_character(&selection.file(root, "rewards"))
            && crate::client_log::character_name(&actor.character)
        {
            selection.character = actor.character;
        }
        entries.push(Profile {
            selection,
            archived: false,
        });
    }
    Ok(entries)
}

fn ensure_new(root: &Path, selection: &Selection, entries: &[Profile]) -> io::Result<()> {
    named(selection)?;
    if entries
        .iter()
        .any(|entry| same_scope(&entry.selection, selection))
        || Document::ALL
            .into_iter()
            .any(|doc| doc.path(root, selection).exists())
    {
        return Err(invalid(
            "That run already exists, including any archived or partially restored copies. Choose a different run name.",
        ));
    }
    Ok(())
}

pub fn create(root: &Path, selection: &Selection) -> io::Result<()> {
    let _lock = Config::lock(root)?;
    let mut entries = registered(root)?;
    if pending(root)?.is_some_and(|job| same_scope(&job.target, selection)) {
        return Err(invalid(
            "That name belongs to an unfinished restore. Choose a different run name.",
        ));
    }
    ensure_new(root, selection, &entries)?;
    entries.push(Profile {
        selection: selection.clone(),
        archived: false,
    });
    storage::write(&root.join(REGISTRY), &entries)
}

pub fn set_archived(root: &Path, profile: &Profile, archived: bool) -> io::Result<()> {
    let _lock = Config::lock(root)?;
    let mut entries = registered(root)?;
    if let Some(entry) = entries
        .iter_mut()
        .find(|entry| same_scope(&entry.selection, &profile.selection))
    {
        entry.archived = archived;
    } else {
        entries.push(Profile {
            selection: profile.selection.clone(),
            archived,
        });
    }
    storage::write(&root.join(REGISTRY), &entries)
}

pub fn queue(root: &Path, profile: &Profile) -> io::Result<()> {
    if profile.archived {
        return Err(invalid("Unarchive this profile to make it active."));
    }
    let selection = saved(profile.selection.clone());
    let preview = selection.preview(root)?;
    Config::stage(root, selection, &preview)
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Backup {
    schema: u32,
    pub name: String,
    pub source: Selection,
    docs: BTreeMap<Document, String>,
}

impl Backup {
    pub fn read(path: &Path) -> io::Result<Self> {
        let backup: Self = serde_json::from_slice(&read_limit(File::open(path)?)?)?;
        backup.validate()?;
        Ok(backup)
    }

    pub fn export(
        root: &Path,
        selection: &Selection,
        name: &str,
        build: bool,
        appearance: bool,
        destination: &Path,
    ) -> io::Result<()> {
        let mut source = saved(selection.clone());
        if source.character.is_empty()
            && let Some(actor) = rewards::selected_character(&source.file(root, "rewards"))?
            && crate::client_log::character_name(&actor.character)
        {
            source.character = actor.character;
        }
        let mut docs = BTreeMap::new();
        let mut total = 0;
        let mut sampled = Vec::new();
        for document in Document::ALL {
            if (!build && matches!(document, Document::BuildLink | Document::QuestChoices))
                || (!appearance && document == Document::Appearance)
            {
                continue;
            }
            let path = document.path(root, &source);
            let f = match File::open(&path) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    sampled.push((path, None));
                    continue;
                }
                Err(error) => return Err(error),
            };
            let bytes = read_limit(f)?;
            sampled.push((path, Some(storage::fingerprint(&bytes)?)));
            total += bytes.len();
            if total > MAX_BACKUP {
                return Err(invalid(
                    "The selected profile exceeds the backup size limit.",
                ));
            }
            let content = if !build && !appearance {
                document.portable(&bytes)?
            } else {
                String::from_utf8(bytes).map_err(io::Error::other)?
            };
            docs.insert(document, content);
        }
        for (path, expected) in sampled {
            let actual = match File::open(path) {
                Ok(file) => Some(storage::fingerprint(&read_limit(file)?)?),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error),
            };
            if actual != expected {
                return Err(invalid(
                    "The profile changed during export. Wait for tracking or edits to finish, then save again.",
                ));
            }
        }
        let backup = Self {
            schema: VERSION,
            name: name.trim().to_owned(),
            source,
            docs,
        };
        backup.validate()?;
        let bytes = serde_json::to_vec_pretty(&backup)?;
        if bytes.len() > MAX_BACKUP {
            return Err(invalid(
                "The serialized backup exceeds the profile size limit.",
            ));
        }
        storage::write_new_bytes(destination, &bytes).map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                invalid("That backup file already exists. Choose a new filename.")
            } else {
                error
            }
        })
    }

    fn validate(&self) -> io::Result<()> {
        if self.schema != VERSION {
            return Err(invalid("This app does not support the backup version."));
        }
        if !label_ok(&self.name) {
            return Err(invalid(
                "Enter a backup name of 1 to 64 printable characters.",
            ));
        }
        self.source.validate()?;
        if self.source.start != Start::Saved {
            return Err(invalid("Backups must refer to saved progress."));
        }
        for (document, content) in &self.docs {
            document.validate(content.as_bytes()).map_err(|error| {
                invalid(format!("{} could not be read. {error}", document.title()))
            })?;
        }
        Ok(())
    }

    pub fn has_appearance(&self) -> bool {
        self.docs.contains_key(&Document::Appearance)
    }

    pub fn preview(
        &self,
        root: &Path,
        run: &str,
        actor: &str,
        use_appearance: bool,
    ) -> (String, bool) {
        let origin = Profile {
            selection: self.source.clone(),
            archived: false,
        };
        let destination = self.target(run, actor).and_then(|selection| {
            ensure_new(root, &selection, &registered(root)?)?;
            Ok(selection)
        });
        let ready = destination.is_ok();
        let heading = match destination {
            Ok(selection) => format!(
                "Create {}",
                Profile {
                    selection,
                    archived: false
                }
                .title()
            ),
            Err(error) => error.to_string(),
        };
        let items = self
            .docs
            .keys()
            .map(|document| {
                let suffix = if *document == Document::Appearance && !use_appearance {
                    " · omitted"
                } else {
                    ""
                };
                format!("{}{}", document.title(), suffix)
            })
            .collect::<Vec<_>>()
            .join("\r\n");
        let build = if self.docs.contains_key(&Document::BuildLink) {
            ""
        } else {
            "\r\nBuild contents omitted from backup."
        };
        (
            format!(
                "{}\r\nSource · {}\r\n{heading}\r\nRestore creates an independent run from this copy.\r\n\r\n{items}{build}",
                self.name,
                origin.title()
            ),
            ready,
        )
    }

    fn target(&self, run: &str, actor: &str) -> io::Result<Selection> {
        let picked = actor.trim();
        if !self.source.character.is_empty() && !picked.eq_ignore_ascii_case(&self.source.character)
        {
            return Err(invalid(
                "Use the source character name. Existing progress stays keyed to its original character.",
            ));
        }
        let target = Selection::new(
            self.source.edition,
            &self.source.league,
            picked,
            Start::Saved,
        )?
        .with_run(run)?;
        named(&target)?;
        Ok(target)
    }

    pub fn restore(
        &self,
        root: &Path,
        run: &str,
        actor: &str,
        appearance: bool,
    ) -> io::Result<Selection> {
        let _lock = Config::lock(root)?;
        if pending(root)?.is_some() {
            return Err(invalid("Resume or set aside the unfinished restore first."));
        }
        self.validate()?;
        let target = self.target(run, actor)?;
        ensure_new(root, &target, &registered(root)?)?;
        let mut backup = self.clone();
        if !appearance {
            backup.docs.remove(&Document::Appearance);
        }
        let job = Pending { target, backup };
        let bytes = serde_json::to_vec(&Some(&job))?;
        if bytes.len() > MAX_BACKUP {
            return Err(invalid("This backup is too large to stage safely."));
        }
        storage::write_new_bytes(&root.join(JOURNAL), &bytes).or_else(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                storage::write_bytes(&root.join(JOURNAL), &bytes)
            } else {
                Err(error)
            }
        })?;
        job.finish(root)
    }
}

#[derive(Deserialize, Serialize)]
struct Pending {
    target: Selection,
    backup: Backup,
}

fn pending(root: &Path) -> io::Result<Option<Pending>> {
    match File::open(root.join(JOURNAL)) {
        Ok(file) => Ok(serde_json::from_slice(&read_limit(file)?)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn pending_target(root: &Path) -> io::Result<Option<String>> {
    Ok(pending(root)?.map(|job| job.target.run))
}

impl Pending {
    fn finish(self, root: &Path) -> io::Result<Selection> {
        self.backup.validate()?;
        if self
            .backup
            .target(&self.target.run, &self.target.character)?
            != self.target
        {
            return Err(invalid(
                "The saved restore target is incompatible with its backup.",
            ));
        }
        let mut entries = registered(root)?;
        if let Some(existing) = entries
            .iter()
            .find(|entry| same_scope(&entry.selection, &self.target))
        {
            if existing.selection != self.target
                || !self
                    .backup
                    .docs
                    .keys()
                    .all(|document| document.path(root, &self.target).is_file())
            {
                return Err(invalid(
                    "A different profile now owns the restore target. Set aside this restore and choose another run.",
                ));
            }
        } else {
            for (document, content) in &self.backup.docs {
                let path = document.path(root, &self.target);
                if let Err(error) = storage::write_new_bytes(&path, content.as_bytes()) {
                    if error.kind() != io::ErrorKind::AlreadyExists {
                        return Err(error);
                    }
                    if read_limit(File::open(path)?)? != content.as_bytes() {
                        return Err(invalid(format!(
                            "{} conflicts with the staged copy. Set aside this restore and choose another run.",
                            document.title()
                        )));
                    }
                }
            }
            entries.push(Profile {
                selection: self.target.clone(),
                archived: false,
            });
            storage::write(&root.join(REGISTRY), &entries)?;
        }
        storage::write(&root.join(JOURNAL), &Option::<Pending>::None)?;
        Ok(self.target)
    }
}

pub fn resume(root: &Path) -> io::Result<Selection> {
    let _lock = Config::lock(root)?;
    pending(root)?
        .ok_or_else(|| invalid("There is no unfinished restore."))?
        .finish(root)
}

pub fn set_aside(root: &Path) -> io::Result<()> {
    let _lock = Config::lock(root)?;
    let Some(job) = pending(root)? else {
        return Ok(());
    };
    let bytes = serde_json::to_vec(&job.backup)?;
    let hash = storage::fingerprint(&bytes)?;
    let recovery = root.join(format!("profile-restore-recovery-{hash}.json"));
    if let Err(error) = storage::write_new_bytes(&recovery, &bytes)
        && (error.kind() != io::ErrorKind::AlreadyExists
            || read_limit(File::open(recovery)?)? != bytes)
    {
        return Err(error);
    }
    storage::write(&root.join(JOURNAL), &Option::<Pending>::None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        build::{Build, Gem, Skill},
        client_log::{Area, Event, Update},
        guide::{Guide, Tracker},
        quest_choices::{self, QUESTS},
        reward_log::{BEIRA_EFFECT, ChoiceOverride},
        route_preferences::Preset,
    };
    use serde_json::json;

    fn fixture_root(label: &str) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "overlay-profile-{label}-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        root
    }

    fn named_run(id: &str) -> Selection {
        Selection::new(
            Edition::EarlyAccess,
            "fixture-league",
            "Fixture_Ranger",
            Start::Saved,
        )
        .unwrap()
        .with_run(id)
        .unwrap()
    }

    #[test]
    fn round_trips_portable_and_full_profiles_with_distinct_run_identity() -> io::Result<()> {
        let source = fixture_root("source");
        let target = fixture_root("target");
        let first = named_run("first");
        let reroll = named_run("reroll");
        create(&source, &first)?;
        create(&source, &reroll)?;
        assert_ne!(
            first.file(&source, "progress"),
            reroll.file(&source, "progress")
        );
        let profile = Profile {
            selection: first.clone(),
            archived: false,
        };
        queue(&source, &profile)?;
        assert_eq!(Config::activate(&source)?, Some(first.clone()));
        set_archived(&source, &profile, true)?;
        assert!(
            known(&source)?
                .iter()
                .any(|entry| entry.selection == first && entry.archived)
        );
        queue(
            &source,
            &Profile {
                selection: reroll.clone(),
                archived: false,
            },
        )?;
        assert_eq!(Config::activate(&source)?, Some(reroll.clone()));
        set_archived(&source, &profile, false)?;
        assert!(
            !known(&source)?
                .iter()
                .find(|entry| entry.selection == first)
                .unwrap()
                .archived
        );

        let progress = first.file(&source, "progress");
        let mut tracker = Tracker::new(Guide::bundled(first.edition)?, None);
        tracker.bind_run(&first.character);
        assert!(tracker.toggle_objective(0));
        storage::write(&progress, &tracker.progress())?;
        let reward_path = first.file(&source, "rewards");
        let mut checklist = rewards::Checklist::open(Some(reward_path.clone()))?;
        checklist.switch(&first.character)?;
        let choice = ChoiceOverride::Selected("stun".into());
        checklist.record_choice("venom-draught", Some(choice))?;
        drop(checklist);
        Profiles::edit(&progress, &first.character, |options| {
            options.preset = Preset::Story;
            options.deferred.insert("fixture-task".into());
        })?;
        let build = Build {
            name: "Fixture private build".into(),
            skills: vec![Skill {
                gem: Gem {
                    id: "FixtureSkill".into(),
                    name: "Fixture Arrow".into(),
                },
                supports: Vec::new(),
            }],
            planner: json!({"fixture":"fixture/private/build-path"}),
            tree_version: None,
        };
        Link {
            character: first.character.clone(),
            fallback_level: Some(8),
            build: Some(build.clone()),
        }
        .save(Some(&Document::BuildLink.path(&source, &first)))?;
        let key = quest_choices::build_key(&build)?;
        let mut plans = QuestPlans::default();
        plans.set(
            &key,
            &QUESTS[0],
            QUESTS[0].options.first(),
            "Fixture build reminder",
        );
        plans.save(&progress)?;
        let appearance = Preferences {
            transparency: 61,
            position_offset: (27, 91),
            ..Preferences::default()
        };
        appearance.save(Some(&Document::Appearance.path(&source, &first)))?;
        storage::write(
            &source.join("log-settings.json"),
            &"fixture-device/log-location",
        )?;

        let portable = source.join("portable.json");
        Backup::export(&source, &first, "Portable fixture", false, false, &portable)?;
        let portable_text = fs::read_to_string(&portable)?;
        assert!(!portable_text.contains("fixture/private/build-path"));
        assert!(!portable_text.contains("fixture-device/log-location"));
        assert!(!portable_text.contains("overlay_settings"));
        let backup = Backup::read(&portable)?;
        assert_eq!(backup.name, "Portable fixture");
        let restored = backup.restore(&target, "portable-restored", &first.character, false)?;
        assert_eq!(restored.league, first.league);
        assert!(!Document::BuildLink.path(&target, &restored).exists());
        assert!(!Document::Appearance.path(&target, &restored).exists());
        assert!(
            backup
                .restore(&target, "portable-restored", &first.character, true)
                .is_err()
        );
        assert!(
            backup
                .restore(&target, "other-character", "Fixture_Other", true)
                .is_err()
        );

        let full = source.join("full.json");
        Backup::export(&source, &first, "Complete fixture", true, true, &full)?;
        let backup = Backup::read(&full)?;
        let full_run = backup.restore(&target, "full-restored", &first.character, true)?;
        for document in backup.docs.keys() {
            assert_eq!(
                fs::read(document.path(&target, &full_run))?,
                fs::read(document.path(&source, &first))?
            );
        }
        let backup_copy = backup.restore(&target, "without-placement", &first.character, false)?;
        assert!(!Document::Appearance.path(&target, &backup_copy).exists());
        assert!(Document::BuildLink.path(&target, &backup_copy).exists());

        let restored_progress = restored.file(&target, "progress");
        let loaded = Tracker::new(
            Guide::bundled(restored.edition)?,
            storage::read(&restored_progress)?,
        );
        assert!(loaded.guide.has_objective("pick-up-weapon"));
        let options = Profiles::load(Some(&restored_progress))?.options(&first.character);
        assert_eq!(options.preset, Preset::Story);
        assert!(options.deferred.contains("fixture-task"));
        let mut checklist = rewards::Checklist::open(Some(restored.file(&target, "rewards")))?;
        checklist.switch(&first.character)?;
        assert!(checklist.choice("venom-draught").is_some());
        Ok(())
    }

    #[test]
    fn resumes_interrupted_restore_and_preserves_a_conflicting_file() -> io::Result<()> {
        let root = fixture_root("recovery");
        let source = named_run("first");
        let target = named_run("restore");
        let documents = BTreeMap::from([
            (Document::Progress, "{\"schema\":2,\"routes\":[]}".into()),
            (Document::Rewards, "{\"characters\":{}}".into()),
        ]);
        let job = Pending {
            target: target.clone(),
            backup: Backup {
                schema: VERSION,
                name: "Interrupted fixture".into(),
                source,
                docs: documents,
            },
        };
        storage::write(&root.join(JOURNAL), &Some(&job))?;
        let progress = Document::Progress.path(&root, &target);
        storage::write_bytes(&progress, job.backup.docs[&Document::Progress].as_bytes())?;
        assert_eq!(resume(&root)?, target.clone());
        assert!(pending_target(&root)?.is_none());
        assert_eq!(
            known(&root)?
                .iter()
                .filter(|entry| entry.selection == target)
                .count(),
            1
        );

        let target = named_run("conflict");
        let conflicting = Document::Progress.path(&root, &target);
        storage::write_bytes(&conflicting, b"{\"schema\":2}")?;
        storage::write(&root.join(JOURNAL), &Some(Pending { target, ..job }))?;
        assert!(resume(&root).is_err());
        assert_eq!(fs::read(&conflicting)?, b"{\"schema\":2}");
        set_aside(&root)?;
        assert!(pending_target(&root)?.is_none());
        let path = fs::read_dir(&root)?
            .filter_map(Result::ok)
            .find(|file| {
                file.file_name()
                    .to_string_lossy()
                    .starts_with("profile-restore-recovery-")
            })
            .unwrap()
            .path();
        let recovery = Backup::read(&path)?;
        assert_eq!(recovery.name, "Interrupted fixture");
        assert!(
            recovery
                .restore(&root, "recovered", "Fixture_Ranger", false)
                .is_ok()
        );
        Ok(())
    }

    #[test]
    fn portable_copy_keeps_unassigned_legacy_progress_and_rejects_invalid_input() -> io::Result<()>
    {
        let root = fixture_root("legacy");
        let destination = fixture_root("legacy-destination");
        let legacy = Selection::default();
        let progress = legacy.file(&root, "progress");
        storage::write_bytes(&progress, br#"{"area":"g1_4","completed":{"":["test_area:Unmatched check."]},"device_path":"fixture/local/device-log"}"#)?;
        let original = fs::read(&progress)?;
        let path = root.join("legacy.json");
        Backup::export(&root, &legacy, "Legacy fixture", false, false, &path)?;
        let portable_text = fs::read_to_string(&path)?;
        assert!(!portable_text.contains("fixture/local/device-log"));
        let backup = Backup::read(&path)?;
        assert!(backup.source.character.is_empty());
        let restored = backup.restore(&destination, "restored-legacy", "Fixture_Ranger", false)?;
        let restored_progress = storage::read(&restored.file(&destination, "progress"))?;
        let tracker = Tracker::new(Guide::bundled(legacy.edition)?, restored_progress);
        assert!(tracker.progress_review().contains("Unmatched check."));
        assert_eq!(fs::read(&progress)?, original);

        let bad = root.join("invalid.json");
        fs::write(
            &bad,
            r#"{"schema":99,"name":"broken","source":{},"docs":{}}"#,
        )?;
        assert!(Backup::read(&bad).is_err());
        let mut bad_backup = backup;
        bad_backup
            .docs
            .insert(Document::Progress, "{\"schema\":99}".into());
        storage::write(&bad, &bad_backup)?;
        assert!(Backup::read(&bad).is_err());
        Ok(())
    }

    #[test]
    fn named_run_rejects_other_characters_and_waits_to_record_log_rewards() -> io::Result<()> {
        let mut tracker = Tracker::new(Guide::bundled(Edition::EarlyAccess)?, None);
        tracker.bind_run("Fixture_Ranger");
        let observe = |tracker: &mut Tracker, events| {
            tracker.apply_log(Update {
                replay: false,
                events,
            })
        };
        let beira = || Event::Reward {
            character: None,
            effect: BEIRA_EFFECT,
        };
        let clearfell = || {
            Event::Area(Area {
                id: "G1_2".into(),
                level: 3,
            })
        };
        assert!(!tracker.select_profile(Some("Different_Ranger".into())));
        observe(&mut tracker, vec![clearfell(), beira()]);
        assert!(tracker.detected_rewards().is_empty());
        observe(
            &mut tracker,
            vec![
                Event::Character("Fixture_Other".into(), 3),
                clearfell(),
                beira(),
            ],
        );
        assert!(tracker.detected_rewards().is_empty());
        assert!(
            tracker
                .campaign_notice()
                .unwrap()
                .contains("Different character")
        );
        assert_eq!(tracker.session_character(), Some("Fixture_Ranger"));
        observe(
            &mut tracker,
            vec![
                Event::Character("Fixture_Ranger".into(), 3),
                clearfell(),
                beira(),
            ],
        );
        assert!(!tracker.detected_rewards().is_empty());
        assert!(tracker.campaign_notice().is_none());
        Ok(())
    }
}
