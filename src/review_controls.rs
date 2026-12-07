use std::time::{Duration, Instant, SystemTime};

use super::*;
use crate::{
    character_review::{self, Focus, WatchedSave},
    client_log::character_name,
};

pub(super) const NAME: u16 = 320;
pub(super) const USE_NAME: u16 = 321;
const BROWSE: u16 = 322;
const USE_OPEN: u16 = 323;
const REFRESH: u16 = 324;
const OVERVIEW: u16 = 325;
pub(super) const DAMAGE: u16 = 326;
pub(super) const SURVIVAL: u16 = 327;
pub(super) const REPORT: u16 = 328;
pub(super) const SOURCE: u16 = 329;
pub(super) const AREA_LABEL: u16 = 330;
const DISCONNECT: u16 = 331;

const REFRESH_INTERVAL: Duration = Duration::from_secs(4);

pub(super) struct ReviewControls {
    window: HWND,
    path: Option<PathBuf>,
    settings: character_review::Settings,
    loaded: bool,
    watch: WatchedSave,
    live: Option<String>,
    tracking: Option<TrackingStatus>,
    tracking_received: Option<Instant>,
    focus: Focus,
    next_read: Option<Instant>,
    fields: Vec<HWND>,
    context: HWND,
    freshness: HWND,
    notice: String,
}

impl ReviewControls {
    pub(super) fn new(window: HWND, path: Option<PathBuf>) -> io::Result<Self> {
        let mut fields = Vec::new();
        let mut create = |class, text, rect, id, style| {
            let hwnd = control(window, class, text, rect, id, style)?;
            fields.push(hwnd);
            Ok::<_, io::Error>(hwnd)
        };
        create(w!("STATIC"), "Character", (222, 109, 595, 21), 0, 0)?;
        let name = create(
            w!("EDIT"),
            "",
            (222, 133, 340, 28),
            NAME,
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
        )?;
        unsafe {
            SendMessageW(name, EM_SETLIMITTEXT, 80, 0);
        }
        for (id, text, rect) in [
            (USE_NAME, "Use character", (569, 131, 105, 31)),
            (REFRESH, "Refresh now", (681, 131, 136, 31)),
            (USE_OPEN, "Use open PoB save", (497, 215, 151, 31)),
            (BROWSE, "Browse for XML…", (655, 215, 162, 31)),
            (DISCONNECT, "Disconnect", (704, 187, 113, 25)),
            (OVERVIEW, "Overview", (222, 289, 111, 32)),
            (DAMAGE, "Low damage", (340, 289, 130, 32)),
            (SURVIVAL, "Taking too much damage", (477, 289, 208, 32)),
        ] {
            create(
                w!("BUTTON"),
                text,
                rect,
                id,
                WS_TABSTOP | BS_OWNERDRAW as u32,
            )?;
        }
        let context = create(w!("STATIC"), "", (222, 173, 475, 22), AREA_LABEL, 0)?;
        create(w!("STATIC"), "PoB2 save", (222, 196, 264, 19), 0, 0)?;
        create(
            w!("EDIT"),
            "",
            (222, 216, 268, 29),
            SOURCE,
            WS_TABSTOP | WS_BORDER | (ES_AUTOHSCROLL | ES_READONLY) as u32,
        )?;
        let freshness = create(w!("STATIC"), "", (222, 253, 595, 28), 0, 0)?;
        create(
            w!("EDIT"),
            "",
            (222, 331, 595, 248),
            REPORT,
            WS_TABSTOP | WS_BORDER | WS_VSCROLL | (ES_READONLY | ES_MULTILINE) as u32,
        )?;
        Ok(Self {
            window,
            path,
            settings: character_review::Settings::default(),
            loaded: false,
            watch: WatchedSave::default(),
            live: None,
            tracking: None,
            tracking_received: None,
            focus: Focus::default(),
            next_read: None,
            fields,
            context,
            freshness,
            notice: String::new(),
        })
    }

    pub(super) fn enter(&mut self) {
        if !self.loaded {
            match character_review::Settings::load(self.path.as_deref()) {
                Ok(settings) => {
                    self.settings = settings;
                    self.loaded = true;
                }
                Err(error) => self.notice = format!("Could not load character links. {error}"),
            }
        }
        self.select_effective_character();
    }

    pub(super) fn show(&self, visible: bool) {
        for &field in &self.fields {
            set_visible(field, visible);
        }
    }

    pub(super) fn first(&self) -> HWND {
        self.field(if self.live.is_some() { REFRESH } else { NAME })
    }

    pub(super) fn status(&self) -> &str {
        if self.notice.is_empty() {
            "Refresh checks the saved file. Re-import your character in PoB to update gear and gems."
        } else {
            &self.notice
        }
    }

    pub(super) fn button(&self, id: u16) -> Option<(&'static str, bool)> {
        Some(match id {
            USE_NAME => ("Use character", false),
            BROWSE => ("Browse for XML…", false),
            USE_OPEN => ("Use open PoB save", false),
            DISCONNECT => ("Disconnect", false),
            REFRESH => ("Refresh now", false),
            OVERVIEW => ("Overview", self.focus == Focus::Overview),
            DAMAGE => ("Low damage", self.focus == Focus::Damage),
            SURVIVAL => ("Taking too much damage", self.focus == Focus::Survival),
            _ => return None,
        })
    }

    pub(super) fn command(&mut self, id: u16, notification: u32) -> Option<()> {
        if notification != BN_CLICKED || self.button(id).is_none() {
            return None;
        }
        let result = match id {
            USE_NAME if self.live.is_none() => self.change_name(),
            BROWSE => browse_file(self.window, "Path of Building 2 XML saves\0*.xml\0")
                .map_or(Ok(()), |path| self.link(path)),
            USE_OPEN => open_pob::selected_save().and_then(|(path, _)| self.link(path)),
            DISCONNECT => self.disconnect(),
            REFRESH => {
                self.next_read = None;
                self.watch.poll(true);
                self.render();
                Ok(())
            }
            OVERVIEW | DAMAGE | SURVIVAL => {
                self.focus = match id {
                    DAMAGE => Focus::Damage,
                    SURVIVAL => Focus::Survival,
                    _ => Focus::Overview,
                };
                self.render();
                Ok(())
            }
            _ => return None,
        };
        self.notice = result
            .err()
            .map_or_else(String::new, |error| error.to_string());
        Some(())
    }

    pub(super) fn update_tracking(&mut self, tracking: Option<TrackingStatus>) {
        self.tracking_received = tracking.as_ref().map(|_| Instant::now());
        if self.tracking == tracking {
            return;
        }
        let live = tracking
            .as_ref()
            .filter(|tracking| tracking.state == Status::Attached)
            .and_then(|tracking| tracking.character.clone());
        let changed = self.live != live;
        self.live = live;
        self.tracking = tracking;
        if changed {
            self.notice.clear();
            self.select_effective_character();
        } else {
            self.render();
        }
    }

    pub(super) fn tick(&mut self) {
        let now = Instant::now();
        if self
            .tracking_received
            .is_some_and(|received| now.duration_since(received) > REFRESH_INTERVAL * 2)
        {
            self.update_tracking(None);
        }
        if self.next_read.is_none_or(|next| now >= next) {
            self.next_read = Some(now + REFRESH_INTERVAL);
            if self.watch.poll(false) {
                self.render();
            }
        }
        self.render_freshness();
    }

    fn select_effective_character(&mut self) {
        let name = self
            .live
            .as_deref()
            .unwrap_or(&self.settings.offline_character);
        self.set(NAME, name);
        for id in [NAME, USE_NAME] {
            unsafe { EnableWindow(self.field(id), i32::from(self.live.is_none())) };
        }
        let path = self.settings.source(name);
        unsafe { EnableWindow(self.field(DISCONNECT), i32::from(path.is_some())) };
        self.set(
            SOURCE,
            &path.map_or_else(String::new, |path| path.to_string_lossy().into_owned()),
        );
        self.watch.select(path);
        self.watch.poll(false);
        self.next_read = Some(Instant::now() + REFRESH_INTERVAL);
        self.render();
    }

    fn change_name(&mut self) -> io::Result<()> {
        let name = window_text(self.field(NAME)).trim().to_owned();
        if !character_name(&name) {
            return Err(io::Error::other(
                "Enter a character name using letters, dashes, or underscores.",
            ));
        }
        let mut settings = self.pending_settings()?;
        settings.offline_character = name;
        settings.save(self.path.as_deref())?;
        self.settings = settings;
        self.select_effective_character();
        Ok(())
    }

    pub(super) fn link(&mut self, path: PathBuf) -> io::Result<()> {
        let name = self
            .live
            .clone()
            .unwrap_or_else(|| window_text(self.field(NAME)).trim().to_owned());
        if !character_name(&name) {
            return Err(io::Error::other(
                "Enter the character this PoB save represents first.",
            ));
        }
        let mut watch = WatchedSave::default();
        watch.select(Some(&path));
        watch.poll(true);
        if let Some(error) = watch.error.as_ref() {
            return Err(io::Error::other(error.clone()));
        }
        let mut settings = self.pending_settings()?;
        settings.bind(&name, path)?;
        if self.live.is_none() {
            settings.offline_character = name;
        }
        settings.save(self.path.as_deref())?;
        self.settings = settings;
        self.watch = watch;
        self.select_effective_character();
        Ok(())
    }

    fn pending_settings(&self) -> io::Result<character_review::Settings> {
        if self.path.is_some() {
            character_review::Settings::load(self.path.as_deref())
        } else {
            Ok(self.settings.clone())
        }
    }

    fn disconnect(&mut self) -> io::Result<()> {
        let mut settings = self.pending_settings()?;
        settings.unbind(
            self.live
                .as_deref()
                .unwrap_or(&self.settings.offline_character),
        );
        settings.save(self.path.as_deref())?;
        self.settings = settings;
        self.select_effective_character();
        Ok(())
    }

    fn render(&self) {
        let area = self
            .tracking
            .as_ref()
            .filter(|tracking| tracking.state == Status::Attached);
        let zone = area.and_then(|tracking| tracking.zone.as_deref());
        let level = area.and_then(|tracking| tracking.area_level);
        let context = match (zone, level) {
            (Some(zone), Some(level)) => format!("{zone} · Area level {level} · Client.txt"),
            (Some(zone), None) => format!("{zone} · Area level unavailable"),
            _ => "Area level appears when the running overlay detects a zone.".into(),
        };
        set_text(self.context, &context);
        let report = self.watch.snapshot().map_or_else(
            || "Choose the PoB2 XML save for this character. In PoB, import the character’s current equipment and skills and save to that file.".into(),
            |(snapshot, _)| snapshot.describe(
                self.focus, self.live.as_ref().and(level), area.and_then(|tracking| tracking.character_level),
            ),
        );
        self.set(REPORT, &report.replace('\n', "\r\n"));
        self.render_freshness();
    }

    fn render_freshness(&self) {
        let now = SystemTime::now();
        let timing = self.watch.snapshot().map(|(_, written)| {
            let seconds = now.duration_since(written).unwrap_or_default().as_secs();
            match seconds {
                0..=59 => format!("PoB save updated {seconds}s ago"),
                60..=3599 => format!("PoB save updated {}m ago", seconds / 60),
                _ => format!("PoB save updated {}h ago", seconds / 3600),
            }
        });
        let text = match (&self.watch.error, timing) {
            (Some(error), Some(age)) => format!("Using the previous save · {age} · {error}"),
            (Some(error), None) => format!("Could not read PoB save · {error}"),
            (None, Some(age)) => format!("{age} · checks every 4s while this page is open"),
            (None, None) => "No PoB save linked for this character.".into(),
        };
        set_text(self.freshness, &text);
    }

    fn field(&self, id: u16) -> HWND {
        unsafe { GetDlgItem(self.window, i32::from(id)) }
    }

    fn set(&self, id: u16, value: &str) {
        set_text(self.field(id), value);
    }
}

fn set_text(window: HWND, text: &str) {
    if window_text(window) != text {
        label(window, text);
    }
}
