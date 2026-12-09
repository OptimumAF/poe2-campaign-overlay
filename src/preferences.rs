use std::{cell::Cell, fs::OpenOptions, io, path::Path};

use serde::{Deserialize, Serialize};

use crate::storage;

#[derive(Clone, Copy, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Backdrop {
    Transparent,
    #[default]
    Dim,
    Solid,
}

impl Backdrop {
    pub const CHOICES: [(Self, &str); 3] = [
        (Self::Transparent, "Transparent"),
        (Self::Dim, "Dimmed"),
        (Self::Solid, "Solid"),
    ];
}

/// The game-window point that `position_offset` is measured from. Settings files
/// written before this field existed load as `TopCenter`, so saved offsets keep
/// their original meaning.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HudAnchor {
    #[default]
    TopCenter,
    TopLeft,
}

#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Preferences {
    pub backdrop: Backdrop,
    pub pin: bool,
    pub transparency: u8,
    pub screen_guidance_beta: bool,
    pub compact: bool,
    pub position_anchor: HudAnchor,
    pub position_offset: (i32, i32),
    pub pace: crate::campaign_pace::Settings,
    pub timer_hud: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            backdrop: Backdrop::Dim,
            pin: true,
            transparency: 38,
            screen_guidance_beta: false,
            compact: false,
            position_anchor: HudAnchor::TopCenter,
            position_offset: (0, 0),
            pace: Default::default(),
            timer_hud: false,
        }
    }
}

thread_local! {
    static PREVIEW: Cell<Preferences> = Cell::new(Preferences::default());
}

impl Preferences {
    pub fn background_alpha(self) -> u8 {
        match self.backdrop {
            Backdrop::Transparent => 0,
            Backdrop::Dim => ((100 - self.transparency.min(100)) as u16 * 255 / 100) as u8,
            Backdrop::Solid => 255,
        }
    }

    pub fn load(path: Option<&Path>) -> io::Result<Self> {
        match path {
            Some(path) => Ok(storage::read(path)?.unwrap_or_default()),
            None => Ok(PREVIEW.get()),
        }
    }

    pub fn update(path: Option<&Path>, edit: impl FnOnce(&mut Self)) -> io::Result<Self> {
        // The detached settings window and HUD can both edit the same file.
        let _locked = if let Some(path) = path {
            let lock = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path.with_extension("lock"))?;
            lock.lock()?;
            Some(lock)
        } else {
            None
        };
        let mut settings = Self::load(path)?;
        edit(&mut settings);
        settings.save(path)?;
        Ok(settings)
    }

    pub fn save(self, path: Option<&Path>) -> io::Result<()> {
        match path {
            Some(path) => storage::write(path, &self),
            None => {
                PREVIEW.set(self);
                Ok(())
            }
        }
    }
}

#[derive(Default)]
pub struct BracketKeys {
    previous: Option<[bool; 2]>,
}

impl BracketKeys {
    pub fn event(&mut self, index: usize, down: bool, active: bool) -> isize {
        let mut keys = self.previous.unwrap_or([false; 2]);
        keys[index] = down;
        let offset = self.update(Some(keys));
        if active { offset } else { 0 }
    }

    pub fn update(&mut self, keys: Option<[bool; 2]>) -> isize {
        let previous = std::mem::replace(&mut self.previous, keys);
        match (previous, keys) {
            (Some(prior), Some(now)) => {
                isize::from(now[1] && !prior[1]) - isize::from(now[0] && !prior[0])
            }
            _ => 0,
        }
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
    fn raw_bracket_edges_respect_focus_modifiers_and_repeats() {
        let mut keys = BracketKeys::default();
        assert_eq!(keys.update(Some([false, false])), 0);
        assert_eq!(keys.event(1, true, false), 0);
        assert_eq!(keys.event(1, true, true), 0);
        assert_eq!(keys.event(1, false, true), 0);
        assert_eq!(keys.event(1, true, true), 1);
        assert_eq!(keys.event(1, true, true), 0);
        assert_eq!(keys.event(0, true, true), -1);
    }

    #[test]
    fn brackets_fire_once_and_do_not_act_on_held_keys_when_focus_returns() {
        let mut keys = BracketKeys::default();
        assert_eq!(keys.update(Some([false, false])), 0);
        assert_eq!(keys.update(Some([true, false])), -1);
        assert_eq!(keys.update(Some([true, false])), 0);
        assert_eq!(keys.update(None), 0);
        assert_eq!(keys.update(Some([false, true])), 0);
        assert_eq!(keys.update(Some([false, false])), 0);
        assert_eq!(keys.update(Some([false, true])), 1);
        assert_eq!(keys.update(Some([false, true])), 0);
    }

    #[test]
    fn old_installs_start_pinned_and_dimmed_and_settings_round_trip() -> io::Result<()> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let path = std::env::temp_dir().join(format!("campaign-settings-{stamp}.json"));
        let default = Preferences::load(Some(&path))?;
        assert!(default.pin && default.backdrop == Backdrop::Dim && default.transparency == 38);
        assert!(!default.screen_guidance_beta && !default.timer_hud);
        fs::write(&path, br#"{"backdrop":"dim","pin":true}"#)?;
        assert!(!Preferences::load(Some(&path))?.screen_guidance_beta);
        // A personal offset saved before anchors existed stays relative to top center.
        fs::write(&path, br#"{"position_offset":[-37,90]}"#)?;
        let legacy = Preferences::load(Some(&path))?;
        assert_eq!(legacy.position_anchor, HudAnchor::TopCenter);
        assert_eq!(legacy.position_offset, (-37, 90));
        let selected = Preferences {
            backdrop: Backdrop::Dim,
            pin: false,
            transparency: 76,
            screen_guidance_beta: true,
            compact: true,
            position_anchor: HudAnchor::TopLeft,
            position_offset: (48, 19),
            timer_hud: true,
            pace: crate::campaign_pace::Settings {
                show: true,
                estimate_055: true,
                target: Some(2),
            },
        };
        selected.save(Some(&path))?;
        assert!(Preferences::load(Some(&path))? == selected);
        fs::remove_file(path)
    }

    #[test]
    fn concurrent_hud_and_settings_edits_preserve_both_preferences() -> io::Result<()> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let path = std::env::temp_dir().join(format!("campaign-concurrent-{stamp}.json"));
        std::thread::scope(|scope| -> io::Result<()> {
            let hud = scope.spawn(|| {
                Preferences::update(Some(&path), |prefs| {
                    prefs.position_offset = (82, 47);
                })
            });
            Preferences::update(Some(&path), |prefs| prefs.compact = true)?;
            hud.join().unwrap()?;
            Ok(())
        })?;
        let result = Preferences::load(Some(&path))?;
        assert_eq!(result.position_offset, (82, 47));
        assert!(result.compact);
        fs::remove_file(path.with_extension("lock"))?;
        fs::remove_file(path)
    }
}
