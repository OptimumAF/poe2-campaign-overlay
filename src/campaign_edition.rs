use std::{
    fs::{File, OpenOptions},
    io,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    guide::Guide,
    guide_progress::{Progress, RouteIdentity, SessionProgress},
    rewards, storage,
};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Edition {
    #[default]
    EarlyAccess,
    FullRelease,
}

impl Edition {
    pub const CHOICES: [(Self, &'static str); 2] = [
        (Self::EarlyAccess, "Early Access 0.5.5"),
        (Self::FullRelease, "Full Release 1.0"),
    ];

    pub fn coverage(self) -> &'static str {
        match self {
            Self::EarlyAccess => "Acts 1–4 guide and Early Access reward checklist.",
            Self::FullRelease => "Acts 1–6 • Story route, permanent rewards and Atlas handoff.",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Start {
    #[default]
    Saved,
    Fresh,
    Campaign,
    Interludes,
    Atlas,
    NewStory,
}

impl Start {
    pub const CHOICES: [(Self, &'static str); 6] = [
        (Self::Saved, "Continue saved route"),
        (Self::Fresh, "New character at the Riverbank"),
        (Self::Campaign, "Return from Acts 1–4"),
        (Self::Interludes, "Return from Interludes"),
        (Self::Atlas, "Stay in the Atlas"),
        (Self::NewStory, "Start Act 5 from Kingsmarch"),
    ];

    pub(crate) fn imports(self) -> bool {
        matches!(
            self,
            Self::Campaign | Self::Interludes | Self::Atlas | Self::NewStory
        )
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Selection {
    pub edition: Edition,
    pub league: String,
    pub character: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub run: String,
    pub start: Start,
}

#[derive(Clone, Eq, PartialEq)]
pub struct Preview {
    pub text: String,
    revision: Revision,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
struct Revision {
    before: Option<String>,
    after: Option<String>,
}

struct Preparation {
    preview: Preview,
    progress: Option<Vec<u8>>,
}

impl Revision {
    fn backup(&self, target: &Path) -> Option<PathBuf> {
        let before = self.before.as_deref()?;
        Some(target.with_extension(format!("before-edition-switch-{before}.json")))
    }

    fn validate(&self) -> io::Result<()> {
        if self.before.is_some() && self.after.is_none()
            || self
                .before
                .iter()
                .chain(&self.after)
                .any(|hash| hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
        {
            return Err(invalid(
                "Invalid campaign migration receipt. Preview the selection again.",
            ));
        }
        Ok(())
    }
}

impl Selection {
    pub fn new(edition: Edition, league: &str, character: &str, start: Start) -> io::Result<Self> {
        let selection = Self {
            edition,
            league: league.trim().to_ascii_lowercase(),
            character: character.trim().to_owned(),
            run: String::new(),
            start,
        };
        selection.validate()?;
        Ok(selection)
    }

    pub(crate) fn validate(&self) -> io::Result<()> {
        if !self.run.is_empty() && self.character.is_empty() {
            return Err(invalid("Choose a character for this named run."));
        }
        if !scope_label(&self.run) {
            return Err(invalid(
                "Use up to 32 letters, numbers, or hyphens for the run name.",
            ));
        }
        if self.league.len() > 32
            || !self
                .league
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        {
            return Err(invalid(
                "Use up to 32 letters, numbers, or hyphens for the league profile.",
            ));
        }
        if (!self.character.is_empty() || self.start != Start::Saved)
            && !crate::client_log::character_name(&self.character)
            || self.character.chars().count() > 40
        {
            return Err(invalid(
                "Enter the in-game character name to choose a starting point.",
            ));
        }
        if self.start.imports()
            && (self.edition != Edition::FullRelease || self.scoped_league_or_run())
        {
            return Err(invalid(
                "Use Full Release with a blank league profile to import an Early Access character.",
            ));
        }
        Ok(())
    }

    pub fn scoped(&self) -> bool {
        self.edition == Edition::FullRelease || self.scoped_league_or_run()
    }

    fn scoped_league_or_run(&self) -> bool {
        !self.league.is_empty() || !self.run.is_empty()
    }

    pub fn with_run(mut self, run: &str) -> io::Result<Self> {
        self.run = run.trim().to_ascii_lowercase();
        self.validate()?;
        Ok(self)
    }

    pub fn file(&self, root: &Path, stem: &str) -> PathBuf {
        if !self.scoped() {
            return root.join(format!("{stem}.json"));
        }
        let edition = match self.edition {
            Edition::EarlyAccess => "early-access",
            Edition::FullRelease => "full-release",
        };
        let league = if self.league.is_empty() {
            "_"
        } else {
            &self.league
        };
        if self.run.is_empty() {
            root.join(format!("{stem}.{edition}.{league}.json"))
        } else {
            root.join(format!("{stem}.{edition}.{league}.{}.json", self.run))
        }
    }

    fn key(&self) -> String {
        self.character.to_lowercase()
    }

    pub fn preview(&self, root: &Path) -> io::Result<Preview> {
        let guide = Guide::bundled(self.edition)?;
        let target = storage::read_bytes(&self.file(root, "progress"))?;
        Ok(self.inspect(root, &guide, target.as_deref())?.preview)
    }

    fn inspect(
        &self,
        root: &Path,
        guide: &Guide,
        target: Option<&[u8]>,
    ) -> io::Result<Preparation> {
        let current = target.map(serde_json::from_slice).transpose()?;
        let (progress, mut text) = self.prepare(root, guide, current)?;
        let progress = progress.as_ref().map(serde_json::to_vec).transpose()?;
        let revision = Revision {
            before: target
                .filter(|_| progress.is_some())
                .map(storage::fingerprint)
                .transpose()?,
            after: progress.as_deref().map(storage::fingerprint).transpose()?,
        };
        if let Some(backup) = revision.backup(&self.file(root, "progress")) {
            text.push_str(&format!(
                "\r\n\r\nRecovery copy of the current destination progress\r\n{}",
                backup.file_name().unwrap_or_default().to_string_lossy()
            ));
        }
        Ok(Preparation {
            preview: Preview { text, revision },
            progress,
        })
    }

    fn prepare(
        &self,
        root: &Path,
        guide: &Guide,
        target: Option<Progress>,
    ) -> io::Result<(Option<Progress>, String)> {
        self.validate()?;
        let label = if self.league.is_empty() {
            "Default"
        } else {
            &self.league
        };
        let mut review = format!("{}\r\nLeague profile: {label}", self.edition.coverage());
        if !self.run.is_empty() {
            review.push_str(&format!("\r\nRun: {}", self.run));
        }
        if !self.character.is_empty() {
            review.push_str(&format!("\r\nCharacter: {}", self.character));
        }
        if self.start == Start::Saved {
            let description = if target.is_some() || self.file(root, "rewards").is_file() {
                "Continue the selected profile."
            } else {
                "This profile will start with a clean guide and reward checklist."
            };
            review.push_str(&format!("\r\n\r\n{description}"));
            return Ok((None, review));
        }
        let mut target = target.unwrap_or_else(Progress::current);
        target.upgrade();
        let key = self.key();
        let observed = target.observed_rewards.get(&key).is_some();
        let state = target.route_state_mut(guide.identity());
        let previous = state.starts.get(&key).copied();
        if self.start == Start::Fresh {
            if previous == Some(Start::Fresh) {
                review.push_str(
                    "\r\n\r\nThis starting point is already saved. Current progress will resume.",
                );
                return Ok((None, review));
            }
            if previous.is_some()
                || state.sessions.contains_key(&key)
                || state.completed.contains_key(&key)
                || observed
                || rewards::has_character(&self.file(root, "rewards"), &key)?
            {
                return Err(invalid(
                    "This character already has progress in that profile. Choose Continue saved route or use a new league profile.",
                ));
            }
            let first = &guide.pages[0];
            state.sessions.insert(
                key.clone(),
                SessionProgress {
                    return_to: None,
                    area: first.id().to_owned(),
                    recent: Vec::new(),
                },
            );
            state.starts.insert(key, self.start);
            review.push_str("\r\n\r\nStart at the Riverbank with a clean route and checklist.");
            return Ok((Some(target), review));
        }

        let mut source: Progress =
            storage::read(&root.join("progress.json"))?.unwrap_or_else(Progress::current);
        source.upgrade();
        let receipts = source
            .observed_rewards
            .get(&key)
            .map(|record| &record.claimed);
        let legacy = rewards::legacy_interlude_claims(&root.join("rewards.json"), &key, receipts)?;
        if previous == Some(self.start) {
            review.push_str(
                "\r\n\r\nThis starting point is already saved. Current progress will resume.",
            );
            append_legacy_rewards(&mut review, legacy);
            return Ok((None, review));
        }
        let old = source.route_state(&RouteIdentity::bundled());
        let old_session = old.and_then(|state| state.sessions.get(&key));
        let history = old_session
            .map(|session| session.recent.as_slice())
            .unwrap_or_default();
        let checked = old.and_then(|state| state.completed.get(&key));
        let can_import = |id: &str| guide.has_objective(id) && !guide.is_reward_objective(id);
        let eligible = checked
            .into_iter()
            .flatten()
            .filter(|id| can_import(id))
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();
        let checkpoint = match self.start {
            Start::Campaign => old_session.and_then(|session| guide.page_with_id(&session.area)),
            Start::Interludes | Start::Atlas | Start::NewStory => guide.page_with_id("kingsmarch"),
            Start::Saved | Start::Fresh => unreachable!("handled above"),
        };
        let destination = match self.start {
            Start::Atlas => "Atlas • campaign guide paused",
            Start::Interludes | Start::NewStory => "Kingsmarch • Sail to Oriath Harbour for Act 5",
            _ => checkpoint.map_or(
                "Choose an Acts 1–6 page or enter a recognized area",
                |page| page.title.as_str(),
            ),
        };

        let has_target_progress =
            state.sessions.contains_key(&key) || state.completed.contains_key(&key);
        if !has_target_progress {
            if !eligible.is_empty() {
                state.completed.insert(key.clone(), eligible.clone());
            }
            state.sessions.insert(
                key.clone(),
                SessionProgress {
                    return_to: None,
                    area: String::new(),
                    recent: history
                        .iter()
                        .filter(|id| can_import(id))
                        .cloned()
                        .collect(),
                },
            );
        }
        let session = state.sessions.entry(key.clone()).or_default();
        if let Some(checkpoint) = checkpoint {
            session.area = checkpoint.id().to_owned();
        }
        state.starts.insert(key.clone(), self.start);
        let copied = if has_target_progress {
            0
        } else {
            eligible.len()
        };
        review.push_str(&format!(
            "\r\n\r\nDestination: {destination}\r\n{copied} matching route checkmarks will be copied. Existing Full Release checkmarks stay in place.\r\nChecked rewards and log receipts stay in the original Early Access profile."
        ));
        if !has_target_progress && !eligible.is_empty() {
            for text in eligible.iter().filter_map(|id| guide.objective_text(id)) {
                review.push_str(&format!("\r\n• {text}"));
            }
        }
        if !has_target_progress
            && let Some(restored) = state.sessions.get(&key)
            && !restored.recent.is_empty()
        {
            review.push_str("\r\n\r\nResume history to copy");
            for text in restored
                .recent
                .iter()
                .filter_map(|id| guide.objective_text(id))
            {
                review.push_str(&format!("\r\n• {text}"));
            }
        }
        append_legacy_rewards(&mut review, legacy);
        Ok((Some(target), review))
    }
}

fn append_legacy_rewards(review: &mut String, rewards: Vec<&str>) {
    if !rewards.is_empty() {
        review.push_str("\r\n\r\nSaved Interlude rewards");
        for reward in rewards {
            review.push_str(&format!("\r\n• {reward}"));
        }
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

#[derive(Default, Deserialize, Serialize)]
pub struct Config {
    pub active: Option<Selection>,
    pub pending: Option<Pending>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Pending {
    pub selection: Selection,
    pub(crate) review: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    revision: Option<Revision>,
}

impl Config {
    fn initial(root: &Path) -> Self {
        // Pre-edition installs own the unscoped saves. Never redirect those behind a
        // player's back. A brand-new install can start on the current campaign.
        if ["progress.json", "rewards.json", "reward-claims.json"]
            .iter()
            .any(|name| root.join(name).exists())
        {
            return Self::default();
        }
        Self {
            active: Some(Selection {
                edition: Edition::FullRelease,
                ..Selection::default()
            }),
            pending: None,
        }
    }

    pub fn load(root: &Path) -> io::Result<Self> {
        let config: Self = storage::read(&root.join("campaign-edition.json"))?
            .unwrap_or_else(|| Self::initial(root));
        for selection in config
            .active
            .iter()
            .chain(config.pending.iter().map(|request| &request.selection))
        {
            selection.validate()?;
        }
        Ok(config)
    }

    pub fn stage(root: &Path, selection: Selection, reviewed: &Preview) -> io::Result<()> {
        let _lock = Self::lock(root)?;
        let review = selection.preview(root)?;
        if &review != reviewed {
            return Err(invalid(
                "Saved progress changed. Preview this selection again.",
            ));
        }
        let mut config = Self::load(root)?;
        config.pending = Some(Pending {
            selection,
            review: review.text,
            revision: Some(review.revision),
        });
        storage::write(&root.join("campaign-edition.json"), &config)
    }

    pub fn activate(root: &Path) -> io::Result<Option<Selection>> {
        let current = Self::load(root)?;
        if current.pending.is_none() {
            return Ok(current.active);
        }
        let _lock = Self::lock(root)?;
        let mut config = Self::load(root)?;
        if let Some(pending) = config.pending.take() {
            pending.apply(root)?;
            config.active = Some(pending.selection);
            storage::write(&root.join("campaign-edition.json"), &config)?;
        }
        Ok(config.active)
    }

    pub fn discard(root: &Path) -> io::Result<()> {
        let _lock = Self::lock(root)?;
        let mut config = Self::load(root)?;
        if config.pending.take().is_some() {
            storage::write(&root.join("campaign-edition.json"), &config)?;
        }
        Ok(())
    }

    pub(crate) fn lock(root: &Path) -> io::Result<File> {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(root.join("campaign-edition.lock"))
    }
}

impl Pending {
    fn apply(&self, root: &Path) -> io::Result<()> {
        let revision = self.revision.as_ref().ok_or_else(|| invalid(
            "This selection was saved with an older overlay. Preview and save it again in Campaign Edition.",
        ))?;
        revision.validate()?;
        let target = self.selection.file(root, "progress");
        let original = storage::read_bytes(&target)?;
        let actual = original.as_deref().map(storage::fingerprint).transpose()?;
        if actual.is_some() && actual == revision.after {
            // The progress write can succeed before the active selection is updated.
            if let Some(backup) = revision.backup(&target) {
                let matching = storage::read_bytes(&backup)?
                    .as_deref()
                    .map(storage::fingerprint)
                    .transpose()?;
                if matching != revision.before {
                    return Err(invalid(
                        "The recovery copy is missing or changed. Review Campaign Edition again.",
                    ));
                }
            }
            return Ok(());
        }
        let guide = Guide::bundled(self.selection.edition)?;
        let prepared = self.selection.inspect(root, &guide, original.as_deref())?;
        if prepared.preview.text != self.review || &prepared.preview.revision != revision {
            return Err(invalid(
                "Saved progress changed since the preview. Review Campaign Edition again.",
            ));
        }
        if let Some(progress) = prepared.progress {
            if let (Some(backup), Some(original)) = (revision.backup(&target), original) {
                match storage::read_bytes(&backup)? {
                    Some(previous) if previous == original => {}
                    Some(_) => {
                        return Err(invalid(
                            "The existing recovery copy differs. Keep it and review Campaign Edition again.",
                        ));
                    }
                    None => storage::write_new_bytes(&backup, &original)?,
                }
            }
            storage::write_bytes(&target, &progress)?;
        }
        Ok(())
    }
}

fn scope_label(label: &str) -> bool {
    label.len() <= 32
        && label
            .bytes()
            .all(|value| value.is_ascii_lowercase() || value.is_ascii_digit() || value == b'-')
}

pub fn has_named_run(path: &Path) -> bool {
    matches!(
        path.file_name()
            .and_then(|name| name.to_str())
            .map(|name| name.split('.').collect::<Vec<_>>())
            .as_deref(),
        Some([_, "early-access" | "full-release", _, _, "json"])
    )
}

pub fn profile_sidecar(path: &Path, stem: &str) -> PathBuf {
    if has_named_run(path) {
        paired_file(path, stem)
    } else {
        path.with_file_name(format!("{stem}.json"))
    }
}

pub fn paired_file(path: &Path, stem: &str) -> PathBuf {
    let suffix = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.split_once('.'))
        .map_or("json", |(_, suffix)| suffix);
    path.with_file_name(format!("{stem}.{suffix}"))
}

pub fn is_full_release(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.split_once('.'))
        .is_some_and(|(_, suffix)| suffix.starts_with("full-release."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client_log::{Event, Update},
        guide::Tracker,
        guide_progress::SessionProgress,
    };
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> io::Result<Self> {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(io::Error::other)?
                .as_nanos();
            let root = std::env::temp_dir().join(format!("campaign-edition-{stamp}"));
            fs::create_dir(&root)?;
            Ok(Self(root))
        }

        fn legacy(&self) -> io::Result<()> {
            let mut progress = Progress::current();
            let campaign = progress.route_state_mut(&RouteIdentity::bundled());
            campaign.completed.insert(
                "test_ranger".into(),
                [
                    "find-grelwood-exit",
                    "retired-objective",
                    "beira-cold-resistance",
                ]
                .map(str::to_owned)
                .into(),
            );
            campaign
                .completed
                .insert("".into(), ["pick-up-weapon".into()].into());
            campaign.sessions.insert(
                "test_ranger".into(),
                SessionProgress {
                    return_to: None,
                    area: "clearfell".into(),
                    recent: vec![
                        "find-grelwood-exit".into(),
                        "retired-objective".into(),
                        "beira-cold-resistance".into(),
                    ],
                },
            );
            campaign.sessions.insert(
                "test_oracle".into(),
                SessionProgress {
                    return_to: None,
                    area: "unrecognized-interlude".into(),
                    recent: Vec::new(),
                },
            );
            progress.observed_rewards.record(
                "Test_Oracle",
                "2 Weapon Set Passive Skill Points.",
                Some("P1_5"),
            );
            // Schema 1 is the stable-ID format preceding campaign edition selection.
            let mut old = serde_json::to_value(&progress)?;
            old["schema"] = 1.into();
            storage::write(&self.0.join("progress.json"), &old)?;
            fs::write(
                self.0.join("rewards.json"),
                r#"{"active":"test_ranger","characters":{"test_ranger":{"name":"Test_Ranger","claimed":["beira"]},"test_oracle":{"name":"Test_Oracle","claimed":["molten-gift"]}}}"#,
            )
        }

        fn stage(&self, selection: &Selection) -> io::Result<String> {
            let review = selection.preview(&self.0)?;
            Config::stage(&self.0, selection.clone(), &review)?;
            Ok(review.text)
        }

        fn start(&self, selection: &Selection) -> io::Result<Tracker> {
            self.stage(selection)?;
            assert_eq!(Config::activate(&self.0)?, Some(selection.clone()));
            let progress = storage::read(&selection.file(&self.0, "progress"))?;
            let mut tracker = Tracker::new(Guide::bundled(selection.edition)?, progress);
            if selection.scoped() {
                tracker.use_live_log();
            }
            tracker.select_profile(Some(selection.character.clone()));
            Ok(tracker)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            if let Ok(files) = fs::read_dir(&self.0) {
                for entry in files.flatten() {
                    let _ = fs::remove_file(entry.path());
                }
            }
            let _ = fs::remove_dir(&self.0);
        }
    }

    #[test]
    fn fresh_install_uses_six_acts_and_legacy_saves_keep_their_edition() -> io::Result<()> {
        let fixture = Fixture::new()?;
        let current = Config::load(&fixture.0)?.active.unwrap();
        assert_eq!(current.edition, Edition::FullRelease);
        assert!(is_full_release(&current.file(&fixture.0, "progress")));
        fixture.legacy()?;
        assert!(Config::load(&fixture.0)?.active.is_none());
        assert!(Config::activate(&fixture.0)?.is_none());
        Ok(())
    }

    #[test]
    fn applies_the_four_starting_states_and_keeps_the_legacy_profile() -> io::Result<()> {
        let fixture = Fixture::new()?;
        fixture.legacy()?;
        let old_progress = fs::read(fixture.0.join("progress.json"))?;
        let old_rewards = fs::read(fixture.0.join("rewards.json"))?;
        let full = |name, start| Selection::new(Edition::FullRelease, "", name, start);

        let campaign = full("Test_Ranger", Start::Campaign)?;
        let review = campaign.preview(&fixture.0)?.text;
        assert!(review.contains("Destination: Clearfell"));
        assert!(review.contains("Find the Grelwood exit"));
        assert!(!review.contains("retired-objective"));
        assert!(!review.contains("Winter Wolf"));
        let tracker = fixture.start(&campaign)?;
        assert_eq!(tracker.guide.pages[tracker.page].id(), "clearfell");
        assert!(tracker.objectives().next().unwrap().checked);
        assert!(tracker.objectives().skip(1).all(|step| !step.checked));
        assert!(tracker.detected_rewards().is_empty());

        let interludes = full("Test_Oracle", Start::Interludes)?;
        let review = interludes.preview(&fixture.0)?.text;
        assert!(review.contains("Saved Interlude rewards"));
        assert!(review.contains("Wolvenhold"));
        assert!(review.contains("Molten Shrine"));
        let mut tracker = fixture.start(&interludes)?;
        assert!(
            interludes
                .preview(&fixture.0)?
                .text
                .contains("Molten Shrine")
        );
        assert_eq!(tracker.guide.pages[tracker.page].id(), "kingsmarch");
        assert!(tracker.campaign_notice().unwrap().contains("Act 5 handoff"));
        tracker.apply_log(Update {
            replay: false,
            events: vec![
                Event::Area(crate::client_log::Area {
                    id: "P1_5".into(),
                    level: 4,
                }),
                Event::Reward {
                    character: Some("Test_Oracle".into()),
                    effect: "2 Weapon Set Passive Skill Points.",
                },
            ],
        });
        assert!(tracker.detected_rewards().is_empty());
        tracker.on_zone(Some("future_area".into()));
        assert_eq!(tracker.guide.pages[tracker.page].id(), "kingsmarch");
        assert!(tracker.holding_edition_destination());
        assert!(tracker.campaign_notice().unwrap().contains("Act 5 handoff"));
        assert!(tracker.objectives().next().is_none());
        tracker.on_zone(Some("G4_town".into()));
        assert!(tracker.town_visit().is_none());
        assert!(!tracker.toggle_objective(0));
        tracker.on_zone(Some("G5_1".into()));
        assert_eq!(tracker.guide.pages[tracker.page].id(), "oriath-harbour");
        assert!(!tracker.holding_edition_destination());
        assert!(tracker.objectives().next().is_some());
        tracker.on_zone(Some("G6_town".into()));
        assert_eq!(tracker.guide.pages[tracker.page].act, 6);
        tracker.on_zone(Some("G4_town".into()));
        assert!(!tracker.holding_edition_destination());
        assert!(tracker.town_visit().is_some());
        assert!(tracker.campaign_notice().is_none());

        let atlas = full("Test_Monk", Start::Atlas)?;
        let mut tracker = fixture.start(&atlas)?;
        assert!(tracker.atlas());
        assert!(tracker.objectives().next().is_none());
        tracker.on_zone(Some("G1_1".into()));
        assert!(
            tracker.atlas(),
            "a portal into a story area must not change the Atlas choice"
        );
        assert!(tracker.holding_edition_destination());
        let corrected = full("Test_Monk", Start::NewStory)?;
        let target = atlas.file(&fixture.0, "progress");
        let bytes_before_correction = fs::read(&target)?;
        let correction_preview = corrected.preview(&fixture.0)?;
        let backup = correction_preview
            .revision
            .backup(&target)
            .expect("existing destination progress");
        assert!(
            correction_preview
                .text
                .contains(backup.file_name().unwrap().to_str().unwrap())
        );
        assert!(!backup.exists(), "preview has no filesystem side effects");
        let mut tracker = fixture.start(&corrected)?;
        assert_eq!(fs::read(&backup)?, bytes_before_correction);
        assert!(!tracker.atlas());
        assert_eq!(tracker.guide.pages[tracker.page].id(), "kingsmarch");
        assert!(tracker.campaign_notice().unwrap().contains("Act 5 handoff"));
        tracker.select_profile(Some("Test_Ranger".into()));
        assert_eq!(tracker.guide.pages[tracker.page].id(), "clearfell");
        assert!(tracker.objectives().next().unwrap().checked);

        let fresh = Selection::new(
            Edition::FullRelease,
            "test-league",
            "Test_Ranger",
            Start::Fresh,
        )?;
        let tracker = fixture.start(&fresh)?;
        assert_eq!(tracker.guide.pages[tracker.page].id(), "riverbank");
        assert!(tracker.objectives().all(|objective| !objective.checked));
        assert!(tracker.detected_rewards().is_empty());
        assert!(!rewards::has_character(
            &fresh.file(&fixture.0, "rewards"),
            "test_ranger"
        )?);
        assert_ne!(
            fresh.file(&fixture.0, "progress"),
            campaign.file(&fixture.0, "progress")
        );
        let original = Selection::new(Edition::EarlyAccess, "", "Test_Ranger", Start::Saved)?;
        fixture.start(&original)?;
        assert_eq!(fs::read(fixture.0.join("progress.json"))?, old_progress);
        assert_eq!(fs::read(fixture.0.join("rewards.json"))?, old_rewards);
        Ok(())
    }

    #[test]
    fn handles_missing_checkpoint_stale_preview_and_retry_without_copying_twice() -> io::Result<()>
    {
        let fixture = Fixture::new()?;
        fixture.legacy()?;
        let unknown = Selection::new(Edition::FullRelease, "", "Test_Oracle", Start::Campaign)?;
        let mut tracker = fixture.start(&unknown)?;
        assert!(
            tracker
                .campaign_notice()
                .unwrap()
                .contains("Saved area unavailable")
        );
        tracker.on_zone(Some("future_area".into()));
        assert!(tracker.campaign_notice().is_some());
        tracker.on_zone(Some("G1_2".into()));
        assert_eq!(tracker.guide.pages[tracker.page].id(), "clearfell");
        assert!(tracker.campaign_notice().is_none());
        assert!(
            Selection::new(
                Edition::FullRelease,
                "../legacy",
                "Test_Oracle",
                Start::Fresh
            )
            .is_err()
        );
        assert!(
            Selection::new(
                Edition::FullRelease,
                "new-league",
                "Test_Ranger",
                Start::Atlas
            )
            .is_err()
        );

        let returning = Selection::new(Edition::FullRelease, "", "Test_Ranger", Start::Campaign)?;
        let guide = Guide::bundled(Edition::FullRelease)?;
        let path = returning.file(&fixture.0, "progress");
        let original = fs::read(&path)?;
        let reviewed = returning.preview(&fixture.0)?;
        let prepared = returning.inspect(&fixture.0, &guide, Some(&original))?;
        let bytes = prepared.progress.expect("migration prepares a target");
        let mut edited: Progress = serde_json::from_slice(&bytes)?;
        let state = edited.route_state_mut(guide.identity());
        state
            .completed
            .get_mut("test_ranger")
            .unwrap()
            .remove("find-grelwood-exit");
        storage::write(&path, &edited)?;
        assert!(Config::stage(&fixture.0, returning.clone(), &reviewed).is_err());
        storage::write_bytes(&path, &original)?;
        Config::stage(&fixture.0, returning.clone(), &reviewed)?;

        // Seeing the requested starting point is insufficient. It could be a
        // distinct edit made after the player reviewed the copy.
        storage::write(&path, &edited)?;
        let edited_bytes = fs::read(&path)?;
        assert!(Config::activate(&fixture.0).is_err());
        assert_eq!(Config::load(&fixture.0)?.active, Some(unknown));
        assert_eq!(fs::read(&path)?, edited_bytes);
        assert!(Config::load(&fixture.0)?.pending.is_some());

        // The target write succeeded before the selection file could activate.
        let backup = reviewed.revision.backup(&path).unwrap();
        storage::write_bytes(&path, &bytes)?;
        assert!(
            Config::activate(&fixture.0).is_err(),
            "reject a missing recovery copy"
        );
        storage::write_new_bytes(&backup, &original)?;
        assert_eq!(Config::activate(&fixture.0)?, Some(returning.clone()));
        let before = fs::read(&path)?;
        assert_eq!(Config::activate(&fixture.0)?, Some(returning));
        assert_eq!(fs::read(&path)?, before);
        let restored: Progress = storage::read(&path)?.unwrap();
        assert_eq!(
            restored.route_state(guide.identity()).unwrap().completed["test_ranger"],
            ["find-grelwood-exit".to_owned()].into()
        );
        assert_eq!(fs::read(&backup)?, original);
        Ok(())
    }

    #[test]
    fn a_preview_that_would_no_longer_start_clean_can_be_discarded() -> io::Result<()> {
        let fixture = Fixture::new()?;
        fixture.legacy()?;
        let original = Selection::new(Edition::EarlyAccess, "", "Test_Ranger", Start::Saved)?;
        fixture.start(&original)?;
        let new_league = Selection::new(
            Edition::FullRelease,
            "new-league",
            "Test_Ranger",
            Start::Saved,
        )?;
        let preview = fixture.stage(&new_league)?;
        assert!(preview.contains("start with a clean guide"));

        let target = new_league.file(&fixture.0, "progress");
        storage::write(&target, &Progress::current())?;
        let changed = fs::read(&target)?;
        assert!(Config::activate(&fixture.0).is_err());
        assert_eq!(Config::load(&fixture.0)?.active, Some(original.clone()));
        Config::discard(&fixture.0)?;
        assert_eq!(Config::activate(&fixture.0)?, Some(original));
        assert!(Config::load(&fixture.0)?.pending.is_none());
        assert_eq!(fs::read(target)?, changed);
        Ok(())
    }

    #[test]
    fn keeps_an_exact_recovery_copy_in_a_long_windows_folder() -> io::Result<()> {
        let parent = Fixture::new()?;
        let fixture = Fixture(parent.0.join("campaign".repeat(18)));
        fs::create_dir(&fixture.0)?;
        let atlas = Selection::new(Edition::FullRelease, "", "Test_Ranger", Start::Atlas)?;
        fixture.start(&atlas)?;
        let target = atlas.file(&fixture.0, "progress");
        let prior = fs::read(&target)?;
        let new_story = Selection::new(Edition::FullRelease, "", "Test_Ranger", Start::NewStory)?;
        let preview = new_story.preview(&fixture.0)?;
        let backup = preview.revision.backup(&target).unwrap();
        assert!(backup.as_os_str().len() > 260);
        fixture.start(&new_story)?;
        assert_eq!(fs::read(&backup)?, prior);
        assert_eq!(Config::activate(&fixture.0)?, Some(new_story));
        Ok(())
    }
}
