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
        (Self::FullRelease, "Full Release 1.0 (provisional)"),
    ];

    pub fn coverage(self) -> &'static str {
        match self {
            Self::EarlyAccess => "Acts 1–4 guide and Early Access reward checklist.",
            Self::FullRelease => {
                "Acts 1–4 provisional. Act 5 handoff only. Acts 5–6 walkthrough pending."
            }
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
        (Self::Saved, "Continue this profile's saved route"),
        (Self::Fresh, "New character at the Riverbank"),
        (Self::Campaign, "Returning from Early Access Acts 1–4"),
        (
            Self::Interludes,
            "Returning from the Early Access Interludes",
        ),
        (Self::Atlas, "Keep my established Atlas destination"),
        (Self::NewStory, "Start the new story from Kingsmarch"),
    ];

    fn imports(self) -> bool {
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
    pub start: Start,
}

impl Selection {
    pub fn new(edition: Edition, league: &str, character: &str, start: Start) -> io::Result<Self> {
        let selection = Self {
            edition,
            league: league.trim().to_ascii_lowercase(),
            character: character.trim().to_owned(),
            start,
        };
        selection.validate()?;
        Ok(selection)
    }

    fn validate(&self) -> io::Result<()> {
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
        if self.start.imports() && (self.edition != Edition::FullRelease || !self.league.is_empty())
        {
            return Err(invalid(
                "Use Full Release with a blank league profile to import an Early Access character.",
            ));
        }
        Ok(())
    }

    pub fn scoped(&self) -> bool {
        self.edition == Edition::FullRelease || !self.league.is_empty()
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
        root.join(format!("{stem}.{edition}.{league}.json"))
    }

    fn key(&self) -> String {
        self.character.to_lowercase()
    }

    pub fn preview(&self, root: &Path) -> io::Result<String> {
        let guide = Guide::bundled(self.edition)?;
        let (_, review) = self.prepare(root, &guide)?;
        Ok(review)
    }

    fn prepare(&self, root: &Path, guide: &Guide) -> io::Result<(Option<Progress>, String)> {
        self.validate()?;
        let label = if self.league.is_empty() {
            "Default"
        } else {
            &self.league
        };
        let mut review = format!("{}\r\nLeague profile: {label}", self.edition.coverage());
        if !self.character.is_empty() {
            review.push_str(&format!("\r\nCharacter: {}", self.character));
        }
        let target_path = self.file(root, "progress");
        let target: Option<Progress> = storage::read(&target_path)?;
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
        let eligible = checked
            .into_iter()
            .flatten()
            .filter(|id| guide.has_objective(id))
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();
        let checkpoint = match self.start {
            Start::Campaign => old_session.and_then(|session| guide.page_with_id(&session.area)),
            Start::Interludes | Start::Atlas | Start::NewStory => guide.page_with_id("kingsmarch"),
            Start::Saved | Start::Fresh => unreachable!("handled above"),
        };
        let destination = match self.start {
            Start::Atlas => "Atlas • campaign guide paused",
            Start::Interludes | Start::NewStory => "Kingsmarch • Act 5 handoff pending",
            _ => checkpoint.map_or(
                "Choose an Acts 1–4 page or enter a recognized area",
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
                        .filter(|id| guide.has_objective(id))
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
}

impl Config {
    pub fn load(root: &Path) -> io::Result<Self> {
        let config: Self = storage::read(&root.join("campaign-edition.json"))?.unwrap_or_default();
        for selection in config
            .active
            .iter()
            .chain(config.pending.iter().map(|request| &request.selection))
        {
            selection.validate()?;
        }
        Ok(config)
    }

    pub fn stage(root: &Path, selection: Selection, reviewed: &str) -> io::Result<()> {
        let _lock = Self::lock(root)?;
        let review = selection.preview(root)?;
        if review != reviewed {
            return Err(invalid(
                "Saved progress changed. Preview this selection again.",
            ));
        }
        let mut config = Self::load(root)?;
        config.pending = Some(Pending { selection, review });
        storage::write(&root.join("campaign-edition.json"), &config)
    }

    pub fn activate(root: &Path) -> io::Result<Option<Selection>> {
        let current = Self::load(root)?;
        if current.pending.is_none() {
            return Ok(current.active);
        }
        let _lock = Self::lock(root)?;
        let mut config = Self::load(root)?;
        if let Some(Pending { selection, review }) = config.pending.take() {
            let guide = Guide::bundled(selection.edition)?;
            let (progress, latest) = selection.prepare(root, &guide)?;
            if let Some(progress) = progress {
                if latest != review {
                    return Err(invalid(
                        "Saved progress changed since the preview. Review Campaign Edition again.",
                    ));
                }
                storage::write(&selection.file(root, "progress"), &progress)?;
            }
            config.active = Some(selection);
            storage::write(&root.join("campaign-edition.json"), &config)?;
        }
        Ok(config.active)
    }

    fn lock(root: &Path) -> io::Result<File> {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(root.join("campaign-edition.lock"))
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
                ["find-grelwood-exit", "retired-objective"]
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
                    recent: vec!["find-grelwood-exit".into(), "retired-objective".into()],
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
            Ok(review)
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
    fn applies_the_four_starting_states_and_keeps_the_legacy_profile() -> io::Result<()> {
        let fixture = Fixture::new()?;
        fixture.legacy()?;
        let old_progress = fs::read(fixture.0.join("progress.json"))?;
        let old_rewards = fs::read(fixture.0.join("rewards.json"))?;
        let full = |name, start| Selection::new(Edition::FullRelease, "", name, start);

        let campaign = full("Test_Ranger", Start::Campaign)?;
        let review = campaign.preview(&fixture.0)?;
        assert!(review.contains("Destination: Clearfell"));
        assert!(review.contains("Find the Grelwood exit"));
        assert!(!review.contains("retired-objective"));
        let tracker = fixture.start(&campaign)?;
        assert_eq!(tracker.guide.pages[tracker.page].id(), "clearfell");
        assert!(tracker.objectives().next().unwrap().checked);
        assert!(tracker.detected_rewards().is_empty());

        let interludes = full("Test_Oracle", Start::Interludes)?;
        let review = interludes.preview(&fixture.0)?;
        assert!(review.contains("Saved Interlude rewards"));
        assert!(review.contains("Wolvenhold"));
        assert!(review.contains("Molten Shrine"));
        let mut tracker = fixture.start(&interludes)?;
        assert!(interludes.preview(&fixture.0)?.contains("Molten Shrine"));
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
        assert!(
            tracker
                .guide
                .coverage_notice
                .as_deref()
                .unwrap()
                .contains("provisional")
        );

        let atlas = full("Test_Monk", Start::Atlas)?;
        let mut tracker = fixture.start(&atlas)?;
        assert!(tracker.atlas());
        assert!(tracker.objectives().next().is_none());
        tracker.on_zone(Some("G1_1".into()));
        assert!(
            tracker.atlas(),
            "a portal into a story area must not change the Atlas choice"
        );
        let corrected = full("Test_Monk", Start::NewStory)?;
        let mut tracker = fixture.start(&corrected)?;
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
        assert!(Config::stage(&fixture.0, returning.clone(), "stale preview").is_err());
        fixture.stage(&returning)?;
        let guide = Guide::bundled(Edition::FullRelease)?;
        let path = returning.file(&fixture.0, "progress");
        let (pending, _) = returning.prepare(&fixture.0, &guide)?;
        let mut pending = pending.expect("migration prepares a target");
        let state = pending.route_state_mut(guide.identity());
        state
            .completed
            .get_mut("test_ranger")
            .unwrap()
            .remove("find-grelwood-exit");
        storage::write(&path, &pending)?;

        // The target write succeeded before the selection file could activate.
        assert_eq!(Config::activate(&fixture.0)?, Some(returning.clone()));
        let before = fs::read(&path)?;
        assert_eq!(Config::activate(&fixture.0)?, Some(returning));
        assert_eq!(fs::read(&path)?, before);
        let restored: Progress = storage::read(&path)?.unwrap();
        assert!(
            restored.route_state(guide.identity()).unwrap().completed["test_ranger"].is_empty()
        );
        Ok(())
    }
}
