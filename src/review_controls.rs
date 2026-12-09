use std::{
    path::{Component, Path, Prefix},
    time::{Duration, Instant, SystemTime},
};

use super::*;
use crate::{
    character_review::{self, Focus, WatchedSave},
    client_log::character_name,
};
use windows_sys::Win32::System::SystemServices::{SS_ENDELLIPSIS, SS_NOPREFIX};

pub(super) const NAME: u16 = 320;
pub(super) const USE_NAME: u16 = 321;
pub(super) const BROWSE: u16 = 322;
pub(super) const CONNECT: u16 = 323;
pub(super) const REFRESH: u16 = 324;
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
    character_heading: HWND,
    context: HWND,
    source_heading: HWND,
    freshness: HWND,
    notice: String,
    connecting: bool,
}

impl ReviewControls {
    pub(super) fn new(window: HWND, path: Option<PathBuf>) -> io::Result<Self> {
        let mut fields = Vec::new();
        let mut create = |class, text, rect, id, style| {
            let hwnd = control(window, class, text, rect, id, style)?;
            fields.push(hwnd);
            Ok::<_, io::Error>(hwnd)
        };
        let character_heading = create(w!("STATIC"), "", (222, 111, 595, 20), 0, 0)?;
        let name = create(
            w!("EDIT"),
            "",
            (222, 133, 439, 29),
            NAME,
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
        )?;
        unsafe {
            SendMessageW(name, EM_SETLIMITTEXT, 80, 0);
        }
        create(
            w!("BUTTON"),
            "Use character",
            (669, 132, 148, 31),
            USE_NAME,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let context = create(w!("STATIC"), "", (222, 174, 595, 36), AREA_LABEL, 0)?;
        let source_heading = create(
            w!("STATIC"),
            "Path of Building 2 save",
            (222, 215, 595, 19),
            0,
            SS_ENDELLIPSIS | SS_NOPREFIX,
        )?;
        create(
            w!("EDIT"),
            "",
            (222, 236, 289, 29),
            SOURCE,
            WS_TABSTOP | WS_BORDER | (ES_AUTOHSCROLL | ES_READONLY) as u32,
        )?;
        for (id, text, rect) in [
            (CONNECT, "Connect to PoB2", (519, 235, 145, 31)),
            (BROWSE, "Browse for XML…", (672, 235, 145, 31)),
            (REFRESH, "Refresh now", (589, 273, 113, 27)),
            (DISCONNECT, "Disconnect", (710, 273, 107, 27)),
        ] {
            create(
                w!("BUTTON"),
                text,
                rect,
                id,
                WS_TABSTOP | BS_OWNERDRAW as u32,
            )?;
        }
        let freshness = create(w!("STATIC"), "", (222, 273, 358, 35), 0, 0)?;
        create(w!("STATIC"), "Recommendations", (222, 312, 595, 20), 0, 0)?;
        for (id, text, rect) in [
            (OVERVIEW, "Overview", (222, 334, 111, 32)),
            (DAMAGE, "Low damage", (340, 334, 130, 32)),
            (SURVIVAL, "Taking too much damage", (477, 334, 208, 32)),
        ] {
            create(
                w!("BUTTON"),
                text,
                rect,
                id,
                WS_TABSTOP | BS_OWNERDRAW as u32,
            )?;
        }
        create(
            w!("EDIT"),
            "",
            (222, 375, 595, 209),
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
            character_heading,
            context,
            source_heading,
            freshness,
            notice: String::new(),
            connecting: false,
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
        self.field(if self.live.is_some() { CONNECT } else { NAME })
    }

    pub(super) fn status(&self) -> &str {
        if !self.notice.is_empty() {
            &self.notice
        } else if self.name_pending() {
            "Choose Use character to switch this review before linking or refreshing a save."
        } else if self.connecting {
            "Looking for the open PoB2 import for this character."
        } else if self.name().is_empty() {
            "Choose a character to start a review."
        } else if self.watch.error.is_some() {
            "The XML could not be read. Save it again and select Refresh now, or choose another XML."
        } else if self.watch.snapshot().is_none() {
            "Use Connect to PoB2 for an imported character or Browse for XML to choose a saved build."
        } else {
            "Recommendations use the last readable XML. Import and save again in PoB2 to update gear and skills."
        }
    }

    fn name(&self) -> &str {
        self.live
            .as_deref()
            .unwrap_or(&self.settings.offline_character)
    }

    fn name_pending(&self) -> bool {
        self.live.is_none()
            && !window_text(self.field(NAME))
                .trim()
                .eq_ignore_ascii_case(self.name())
    }

    fn update_source_controls(&self) {
        let active = !self.name().is_empty() && !self.name_pending();
        let linked = self.settings.source(self.name()).is_some();
        let connection = self.field(CONNECT);
        let title = if self.connecting {
            "Cancel connection"
        } else {
            "Connect to PoB2"
        };
        set_text(connection, title);
        unsafe {
            EnableWindow(connection, i32::from(active || self.connecting));
            EnableWindow(self.field(BROWSE), i32::from(active));
            EnableWindow(self.field(REFRESH), i32::from(active && linked));
            EnableWindow(self.field(DISCONNECT), i32::from(active && linked));
            InvalidateRect(connection, null(), 0);
        }
    }

    pub(super) fn button(&self, id: u16) -> Option<(&'static str, bool)> {
        Some(match id {
            USE_NAME => ("Use character", false),
            BROWSE => ("Browse for XML…", false),
            CONNECT if self.connecting => ("Cancel connection", false),
            CONNECT => ("Connect to PoB2", false),
            DISCONNECT => ("Disconnect", false),
            REFRESH => ("Refresh now", false),
            OVERVIEW => ("Overview", self.focus == Focus::Overview),
            DAMAGE => ("Low damage", self.focus == Focus::Damage),
            SURVIVAL => ("Taking too much damage", self.focus == Focus::Survival),
            _ => return None,
        })
    }

    pub(super) fn command(&mut self, id: u16, notification: u32) -> Option<()> {
        if (id, notification) == (NAME, EN_CHANGE) {
            self.notice.clear();
            self.update_source_controls();
            return Some(());
        }
        if notification != BN_CLICKED || self.button(id).is_none() {
            return None;
        }
        if id == CONNECT {
            self.notice = if self.connecting {
                self.connecting = false;
                "Stopped looking for the open PoB2 save.".into()
            } else {
                self.connect().unwrap_or_else(|error| error.to_string())
            };
            self.update_source_controls();
            return Some(());
        }
        if matches!(id, BROWSE | REFRESH | DISCONNECT) && self.name_pending() {
            return Some(());
        }
        let result = match id {
            USE_NAME if self.live.is_none() => self.change_name(),
            BROWSE => browse_file(self.window, "Path of Building 2 XML saves\0*.xml\0")
                .map_or(Ok(()), |path| self.link(path)),
            DISCONNECT => self.disconnect(),
            REFRESH => {
                self.next_read = Some(Instant::now() + REFRESH_INTERVAL);
                self.watch.poll(true);
                self.render();
                self.notice = if self.watch.error.is_some() {
                    "Refresh could not read the save. Follow the steps above to recover."
                } else {
                    "PoB2 save checked. The report reflects the latest saved XML."
                }
                .into();
                return Some(());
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
        let identity_changed = !self
            .live
            .as_deref()
            .unwrap_or(&self.settings.offline_character)
            .eq_ignore_ascii_case(live.as_deref().unwrap_or(&self.settings.offline_character));
        self.live = live;
        self.tracking = tracking;
        if changed {
            if identity_changed {
                self.connecting = false;
                self.notice.clear();
            }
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
            if self.connecting && !self.name_pending() {
                let result = self.try_connect();
                self.notice = Self::connection_status(result);
            }
            if self.watch.poll(false) {
                if !self.connecting {
                    self.notice.clear();
                }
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
        set_text(
            self.character_heading,
            if self.live.is_some() {
                "Character · following the game"
            } else {
                "Character · manual selection"
            },
        );
        for id in [NAME, USE_NAME] {
            unsafe { EnableWindow(self.field(id), i32::from(self.live.is_none())) };
        }
        let path = self.settings.source(name);
        let heading = path.and_then(|path| path.file_name()).map_or_else(
            || "Path of Building 2 save".into(),
            |file| format!("PoB2 save · {}", file.to_string_lossy()),
        );
        set_text(self.source_heading, &heading);
        self.update_source_controls();
        self.set(
            SOURCE,
            &path.map_or_else(|| "No XML selected".into(), display_save_path),
        );
        self.watch.select(path, name);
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
        self.connecting = false;
        self.select_effective_character();
        Ok(())
    }

    pub(super) fn link(&mut self, path: PathBuf) -> io::Result<()> {
        self.link_file(path, false)
    }

    fn connect(&mut self) -> io::Result<String> {
        if self.name().is_empty() || self.name_pending() {
            return Err(io::Error::other(
                "Choose Use character before connecting a save.",
            ));
        }
        let result = self.try_connect();
        if result.is_err() {
            open_pob::show_pob()?;
            self.connecting = true;
        }
        Ok(Self::connection_status(result))
    }

    fn connection_status(result: io::Result<()>) -> String {
        match result {
            Ok(()) => "Connected to the verified PoB2 save for this character.".into(),
            Err(error) => format!("Waiting for a matching PoB2 import. {error}"),
        }
    }

    fn try_connect(&mut self) -> io::Result<()> {
        let (path, _) = open_pob::selected_save()?;
        self.link_file(path, true)
    }

    fn link_file(&mut self, path: PathBuf, require_import: bool) -> io::Result<()> {
        let name = self.name().to_owned();
        if !character_name(&name) || self.name_pending() {
            return Err(io::Error::other(
                "Choose Use character before linking an XML save.",
            ));
        }
        let mut watch = WatchedSave::default();
        watch.select(Some(&path), &name);
        watch.poll(true);
        if let Some(error) = watch.error.as_ref() {
            return Err(io::Error::other(error.clone()));
        }
        if require_import
            && !watch
                .snapshot()
                .is_some_and(|(snapshot, _)| snapshot.has_import())
        {
            return Err(io::Error::other(
                "Import this character in PoB2, save the XML, and leave the build open.",
            ));
        }
        let mut settings = self.pending_settings()?;
        settings.bind(&name, path)?;
        if self.live.is_none() {
            settings.offline_character = name;
        }
        settings.save(self.path.as_deref())?;
        self.settings = settings;
        self.watch = watch;
        self.connecting = false;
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
        self.connecting = false;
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
        let town = area.is_some_and(|tracking| tracking.area_is_town);
        let context = match (zone, level) {
            (Some(zone), Some(level)) if town => {
                format!("{zone} · Town · Logged area level {level}")
            }
            (Some(zone), Some(level)) => format!("{zone} · Area level {level} · Client.txt"),
            (Some(zone), None) => format!("{zone} · Area level unavailable"),
            _ => "No area detected. Start campaign tracking to add area context.".into(),
        };
        let name = self
            .live
            .as_deref()
            .unwrap_or(&self.settings.offline_character);
        let context = if name.is_empty() {
            context
        } else {
            format!("Reviewing {name} · {context}")
        };
        set_text(self.context, &context);
        let mut report = String::new();
        let saved = self.watch.snapshot();
        if let Some(error) = &self.watch.error {
            if saved.is_some() {
                report.push_str("Showing the last readable PoB2 save. Gear and skill advice may be out of date.\n");
            } else {
                report.push_str("Could not load the selected PoB2 save.\n");
            }
            report.push_str(&format!("{error}\nSave the character again in PoB2 and use Refresh now, or Browse for XML to choose a different file.\n\n"));
        }
        if let Some((snapshot, _)) = saved {
            report.push_str(&snapshot.describe(
                self.focus,
                self.live.as_ref().filter(|_| !town).and(level),
                area.and_then(|tracking| tracking.character_level),
            ));
        } else if self.watch.error.is_none() {
            report.push_str("Start with a PoB2 save for this character.\n\nUse Connect to PoB2 for an open character import, or Browse for XML if it is already saved. In PoB2, import the character’s gear and skills into a separate build before saving.");
        }
        for id in [OVERVIEW, DAMAGE, SURVIVAL] {
            unsafe { EnableWindow(self.field(id), i32::from(saved.is_some())) };
        }
        self.set(REPORT, &report.replace('\n', "\r\n"));
        self.render_freshness();
    }

    fn render_freshness(&self) {
        let now = SystemTime::now();
        let timing = self.watch.snapshot().map(|(_, written)| {
            let seconds = now.duration_since(written).unwrap_or_default().as_secs();
            match seconds {
                0..=59 => format!("{seconds}s ago"),
                60..=3599 => format!("{}m ago", seconds / 60),
                _ => format!("{}h ago", seconds / 3600),
            }
        });
        let text = match (&self.watch.error, timing) {
            (Some(_), Some(age)) => format!("Showing previous save · updated {age}"),
            (Some(_), None) => "PoB2 save unavailable · see recovery steps below".into(),
            (None, Some(age)) => format!("Save updated {age} · checks every 4s on this page"),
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

fn display_save_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return text.into_owned();
    };
    match prefix.kind() {
        Prefix::VerbatimDisk(_) => text[4..].to_owned(),
        Prefix::VerbatimUNC(..) => format!(r"\\{}", &text[8..]),
        _ => text.into_owned(),
    }
}

fn set_text(window: HWND, text: &str) {
    if window_text(window) != text {
        label(window, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displays_readable_windows_save_paths() {
        assert_eq!(
            display_save_path(Path::new(r"\\?\D:\Fixtures\saved-build.xml")),
            r"D:\Fixtures\saved-build.xml"
        );
        assert_eq!(
            display_save_path(Path::new(r"\\?\UNC\FixtureHost\Builds\saved-build.xml")),
            r"\\FixtureHost\Builds\saved-build.xml"
        );
        assert_eq!(
            display_save_path(Path::new(r"D:\Fixtures\saved-build.xml")),
            r"D:\Fixtures\saved-build.xml"
        );
    }
}
