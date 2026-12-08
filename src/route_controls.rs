use super::*;
use crate::route_preferences::{Options, Preset, Profiles};

pub(super) const PRESET: u16 = 742;
pub(super) const SPOILERS: u16 = 743;
pub(super) const RESTORE: u16 = 744;
pub(super) const REVEAL: u16 = 745;

pub(super) struct RouteControls {
    actor: String,
    options: Options,
    path: Option<PathBuf>,
    preview: bool,
    protect_unknown: bool,
    context: HWND,
    pub(super) preset: HWND,
    spoilers: HWND,
    restore: HWND,
    example: HWND,
    pub(super) reveal: HWND,
    pub(super) status: String,
}

impl RouteControls {
    pub(super) fn new(window: HWND, path: Option<PathBuf>, preview: bool) -> io::Result<Self> {
        let preset = control(
            window,
            w!("COMBOBOX"),
            "",
            (222, 174, 315, 145),
            PRESET,
            WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
        )?;
        for title in Preset::LABELS {
            combo_add(preset, title);
        }
        Ok(Self {
            actor: String::new(),
            options: Options::default(),
            path: path.or_else(|| crate::route_preferences::preview_source().map(|(path, _)| path)),
            preview,
            protect_unknown: false,
            context: control(window, w!("STATIC"), "", (222, 113, 595, 24), 0, 0)?,
            preset,
            spoilers: control(
                window,
                w!("BUTTON"),
                "Spoiler light · reveal story details on demand",
                (222, 307, 591, 30),
                SPOILERS,
                WS_TABSTOP | BS_CHECKBOX as u32,
            )?,
            restore: control(
                window,
                w!("BUTTON"),
                "Restore deferred objectives",
                (222, 452, 223, 34),
                RESTORE,
                WS_TABSTOP | BS_OWNERDRAW as u32,
            )?,
            example: control(window, w!("STATIC"), "", (222, 211, 595, 75), 0, 0)?,
            reveal: control(
                window,
                w!("BUTTON"),
                "Reveal details",
                (222, 347, 162, 34),
                REVEAL,
                WS_TABSTOP | BS_OWNERDRAW as u32,
            )?,
            status: String::new(),
        })
    }

    pub(super) fn spoiler_light(&self) -> bool {
        self.options.spoiler_light || self.protect_unknown
    }

    pub(super) fn sync(&mut self, actor: &str) -> bool {
        match Profiles::load(self.path.as_deref()) {
            Ok(profiles) => {
                let options = profiles.options(actor);
                let protect_unknown = actor.is_empty() && profiles.has_spoiler_light();
                let changed = actor != self.actor
                    || options != self.options
                    || protect_unknown != self.protect_unknown;
                if changed {
                    self.actor = actor.to_owned();
                    self.options = options;
                    self.protect_unknown = protect_unknown;
                    self.status.clear();
                }
                changed
            }
            Err(error) => {
                let text = format!("Could not read route preferences. {error}");
                if self.status == text {
                    return false;
                }
                self.status = text;
                true
            }
        }
    }

    pub(super) fn show(&self, visible: bool, gated: bool) {
        for handle in [
            self.context,
            self.preset,
            self.spoilers,
            self.restore,
            self.example,
        ] {
            set_visible(handle, visible);
        }
        set_visible(self.reveal, gated);
        if !visible {
            return;
        }
        let index = Preset::ALL
            .iter()
            .position(|preset| *preset == self.options.preset)
            .unwrap_or(2);
        unsafe {
            SendMessageW(self.preset, CB_SETCURSEL, index, 0);
            SendMessageW(
                self.spoilers,
                BM_SETCHECK,
                usize::from(self.options.spoiler_light),
                0,
            );
            EnableWindow(self.preset, i32::from(!self.preview && self.path.is_some()));
            EnableWindow(
                self.spoilers,
                i32::from(!self.preview && self.path.is_some()),
            );
            EnableWindow(
                self.restore,
                i32::from(
                    !self.preview && self.path.is_some() && !self.options.deferred.is_empty(),
                ),
            );
        }
        let context = if self.actor.is_empty() {
            "Editing the default for this campaign profile.".into()
        } else {
            format!("Editing route preferences for {}", self.actor)
        };
        label(self.context, &context);
        let example = match self.options.preset {
            Preset::Story => {
                "Follow the required quest route and its prerequisites. For example, the guide shows the onward exit and skips the optional resistance encounter."
            }
            Preset::Power => {
                "Follow the story and include permanent bonuses and Ascendancy trials. For example, the guide adds the resistance encounter beside the onward exit."
            }
            Preset::Full => {
                "Include permanent bonuses, trials, unlocks, and optional loot. For example, the guide also shows a nearby side area that awards a gem."
            }
        };
        label(self.example, example);
    }

    pub(super) fn command(&mut self, id: u16, notification: u32) -> Option<()> {
        if self.preview {
            return None;
        }
        let preset = usize::try_from(unsafe { SendMessageW(self.preset, CB_GETCURSEL, 0, 0) }).ok();
        let change = match (id, notification) {
            (PRESET, CBN_SELCHANGE) => {
                let preset = *Preset::ALL.get(preset?)?;
                Some(preset)
            }
            (SPOILERS | RESTORE, BN_CLICKED) => None,
            _ => return None,
        };
        let path = self.path.as_deref()?;
        match Profiles::edit(path, &self.actor, |options| {
            if let Some(preset) = change {
                options.preset = preset;
            } else if id == SPOILERS {
                options.spoiler_light = !options.spoiler_light;
            } else {
                options.deferred.clear();
            }
        }) {
            Ok(profiles) => {
                self.options = profiles.options(&self.actor);
                self.status = if id == RESTORE {
                    "Deferred objectives restored.".into()
                } else {
                    "Route preferences saved.".into()
                };
            }
            Err(error) => self.status = format!("Could not save route preferences. {error}"),
        }
        Some(())
    }
}
