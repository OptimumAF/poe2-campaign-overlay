use std::{
    collections::{BTreeMap, BTreeSet},
    fs::OpenOptions,
    io,
    path::Path,
};

use serde::{Deserialize, Serialize};

use crate::{campaign_edition::paired_file, storage};

pub fn preview_source() -> Option<(std::path::PathBuf, String)> {
    use crate::{campaign_edition::Config, rewards};

    let exe = std::env::current_exe().ok()?;
    let root = exe.parent()?;
    let selection = Config::load(root).ok()?.active.unwrap_or_default();
    let character = if selection.character.is_empty() {
        rewards::selected_character(&selection.file(root, "rewards"))
            .ok()
            .flatten()
            .map_or_else(String::new, |entry| entry.character)
    } else {
        selection.character.clone()
    };
    Some((selection.file(root, "progress"), character))
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    Story,
    Power,
    #[default]
    Full,
}

impl Preset {
    pub const LABELS: [&str; 3] = ["Story only", "Story and permanent power", "Full guide"];
    pub const ALL: [Self; 3] = [Self::Story, Self::Power, Self::Full];
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Story,
    Power,
    Unlock,
    Loot,
    Trial,
    League,
}

impl Category {
    pub fn in_preset(self, preset: Preset) -> bool {
        match preset {
            Preset::Story => self == Self::Story,
            Preset::Power => matches!(self, Self::Story | Self::Power | Self::Trial),
            Preset::Full => true,
        }
    }

    pub fn impact(self) -> &'static str {
        match self {
            Self::Story => "Required for the story",
            Self::Power | Self::Trial => "Optional permanent power",
            Self::Unlock => "Optional feature unlock",
            Self::Loot | Self::League => "Optional loot or side activity",
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Options {
    pub preset: Preset,
    pub spoiler_light: bool,
    pub deferred: BTreeSet<String>,
}

#[derive(Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Profiles(BTreeMap<String, Options>);

impl Profiles {
    pub fn load(profile: Option<&Path>) -> io::Result<Self> {
        match profile {
            Some(path) => {
                Ok(storage::read(&paired_file(path, "route-preferences"))?.unwrap_or_default())
            }
            None => Ok(Self::default()),
        }
    }

    pub fn options(&self, actor: &str) -> Options {
        self.0
            .get(&actor.to_lowercase())
            .cloned()
            .unwrap_or_else(|| {
                let mut fallback = self.0.get("").cloned().unwrap_or_default();
                fallback.deferred.clear();
                fallback
            })
    }

    pub fn has_spoiler_light(&self) -> bool {
        self.0.values().any(|options| options.spoiler_light)
    }

    pub fn edit(
        profile: &Path,
        actor: &str,
        change: impl FnOnce(&mut Options),
    ) -> io::Result<Self> {
        let path = paired_file(profile, "route-preferences");
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        let mut profiles = Self::load(Some(profile))?;
        let mut options = profiles.options(actor);
        change(&mut options);
        profiles.0.insert(actor.to_lowercase(), options);
        storage::write(&path, &profiles)?;
        Ok(profiles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn keeps_preferences_and_deferrals_separate_by_character_and_campaign_profile() -> io::Result<()>
    {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("route-preferences-{}-{stamp}", std::process::id()));
        fs::create_dir(&dir)?;
        let profile = dir.join("progress.json");
        Profiles::edit(&profile, "", |options| {
            options.spoiler_light = true;
            options.deferred.insert("default-task".into());
        })?;
        Profiles::edit(&profile, "Test_Ranger", |options| {
            options.preset = Preset::Power;
            options.deferred.insert("side-trip".into());
        })?;
        Profiles::edit(&profile, "Test_Monk", |options| {
            options.preset = Preset::Story
        })?;
        let profiles = Profiles::load(Some(&profile))?;
        let ranger = profiles.options("test_ranger");
        assert_eq!(ranger.preset, Preset::Power);
        assert!(ranger.spoiler_light);
        assert_eq!(ranger.deferred, ["side-trip".to_owned()].into());
        assert_eq!(profiles.options("test_monk").preset, Preset::Story);
        assert!(profiles.options("test_monk").deferred.is_empty());
        let other_league = dir.join("progress.full-release.example.json");
        assert_eq!(
            Profiles::load(Some(&other_league))?.options("test_ranger"),
            Options::default()
        );
        fs::remove_file(dir.join("route-preferences.json"))?;
        fs::remove_file(dir.join("route-preferences.lock"))?;
        fs::remove_dir(dir)
    }
}
