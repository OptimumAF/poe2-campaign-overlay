use std::{
    env, fs, io,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    time::SystemTime,
};

use serde::{Deserialize, Serialize};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
            Gdi::{
                BeginPaint, DC_BRUSH, DT_CENTER, DT_END_ELLIPSIS, DT_SINGLELINE, DT_VCENTER,
                DeleteObject, DrawFocusRect, EndPaint, GetStockObject, HDC, HFONT, PAINTSTRUCT,
                SetBkColor, SetDCBrushColor, SetTextColor,
            },
        },
        System::{
            DataExchange::COPYDATASTRUCT,
            LibraryLoader::GetModuleHandleW,
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW},
        },
        UI::{
            Controls::{
                DRAWITEMSTRUCT,
                Dialogs::{
                    CommDlgExtendedError, GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
                    OFN_PATHMUSTEXIST, OPENFILENAMEW,
                },
                ODS_FOCUS, ODS_SELECTED,
            },
            WindowsAndMessaging::*,
        },
    },
    w,
};

use crate::{
    native_layout::{AccessibleNames, NativeLayout, PerMonitorDpi},
    windows::{Font, box_at, draw_text, fill, font_handle, rgb},
};

pub const ACTION: u32 = WM_APP + 4;
pub const TRACKING_REQUEST: u32 = WM_APP + 5;
pub const TRACKING_CONTROL: u32 = WM_APP + 6;
pub const TRACKING_RESPONSE: usize = 0x4361_5400;
pub const GUIDE_REQUEST: u32 = WM_APP + 9;
pub const GUIDE_RESPONSE: usize = 0x4361_5401;
pub const GUIDE_LIMIT: usize = 1024 * 1024;
pub const RESUME_FOLLOWING: LPARAM = 1;
pub const LOCK_OBJECTIVES: LPARAM = 2;
pub const UNLOCK_OBJECTIVES: LPARAM = 3;
pub const BROWSE: usize = 201;
pub const EXIT: usize = 202;
pub const EDITION: usize = 203;
pub const INSPECT: usize = 204;
pub const SETTINGS: usize = 205;
pub const PREVIEW: usize = 206;
pub const DIAGNOSTICS: usize = 207;
pub const USE_LOG: usize = 208;
pub const CLOSE: usize = 210;
pub const HIDE: usize = 211;
const LOG_CHOICES: usize = 209;
const SURFACE: u32 = rgb(22, 25, 31);
const READINESS_SIZE: (i32, i32) = (596, 302);
const STEAM_LOG: &str = r"steamapps\common\Path of Exile 2\logs\Client.txt";
const EPIC_LOG: &str = r"Epic Games\Path of Exile 2\logs\Client.txt";
const STANDALONE_LOG: &str = r"Grinding Gear Games\Path of Exile 2\logs\Client.txt";

pub fn configured(state: Option<&Path>) -> io::Result<Option<PathBuf>> {
    state
        .map(|path| crate::storage::read(&path.with_file_name("log-settings.json")))
        .transpose()
        .map(Option::flatten)
}

pub fn save(state: Option<&Path>, log: &Path) -> io::Result<()> {
    state.map_or(Ok(()), |path| {
        crate::storage::write(&path.with_file_name("log-settings.json"), &log)
    })
}

pub fn detect() -> Option<PathBuf> {
    detected_paths().into_iter().next()
}

fn detected_paths() -> Vec<PathBuf> {
    let program_files = [
        env::var_os("ProgramFiles(x86)"),
        env::var_os("ProgramFiles"),
    ];
    let roots = steam_path().into_iter().chain(
        program_files
            .iter()
            .flatten()
            .map(|root| Path::new(root).join("Steam")),
    );
    available_logs(roots, program_files.iter().flatten().map(PathBuf::from))
}

fn available_logs(
    steam_roots: impl IntoIterator<Item = PathBuf>,
    program_files: impl IntoIterator<Item = PathBuf>,
) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for root in steam_roots {
        paths.push(root.join(STEAM_LOG));
        if let Ok(libraries) = fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf"))
        {
            paths.extend(steam_libraries(&libraries).map(|root| root.join(STEAM_LOG)));
        }
    }
    for root in program_files {
        paths.extend([root.join(STANDALONE_LOG), root.join(EPIC_LOG)]);
    }
    let mut seen = std::collections::HashSet::new();
    paths.retain(|path| path.is_file() && seen.insert(path.as_os_str().to_ascii_lowercase()));
    paths
}

fn steam_libraries(text: &str) -> impl Iterator<Item = PathBuf> + '_ {
    text.lines().filter_map(|line| {
        let value = line.trim_start().strip_prefix("\"path\"")?.trim_start();
        let value = value.strip_prefix('"')?.split('"').next()?;
        let path = PathBuf::from(value.replace(r"\\", r"\"));
        path.is_absolute().then_some(path)
    })
}

fn steam_path() -> Option<PathBuf> {
    let mut path = vec![0u16; 32768];
    let mut bytes = (path.len() * size_of::<u16>()) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Valve\\Steam"),
            w!("SteamPath"),
            RRF_RT_REG_SZ,
            null_mut(),
            path.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != 0 {
        return None;
    }
    let end = path.iter().position(|&value| value == 0)?;
    Some(PathBuf::from(std::ffi::OsString::from_wide(&path[..end])))
}

pub fn pick(owner: HWND) -> io::Result<Option<PathBuf>> {
    let mut path = vec![0u16; 32768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: w!("PoE 2 client log (Client.txt)\0Client.txt\0Text files (*.txt)\0*.txt\0\0"),
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        lpstrTitle: w!("Select the Path of Exile 2 client log"),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        let error = unsafe { CommDlgExtendedError() };
        return if error == 0 {
            Ok(None)
        } else {
            Err(io::Error::other(format!(
                "Windows could not open the file picker ({error})."
            )))
        };
    }
    let end = path
        .iter()
        .position(|&value| value == 0)
        .unwrap_or(path.len());
    Ok(Some(PathBuf::from(std::ffi::OsString::from_wide(
        &path[..end],
    ))))
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub enum Status {
    Missing,
    Unreadable,
    Waiting,
    WaitingForEvent,
    UnknownZone,
    Stale,
    Minimized,
    Unfocused,
    Hidden,
    Attached,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameDisplay {
    Closed,
    Minimized,
    Unfocused,
    Hidden,
    Visible,
}

impl Status {
    pub fn evaluate(
        read_error: Option<io::ErrorKind>,
        display: GameDisplay,
        outdated: bool,
        known_zone: Option<bool>,
    ) -> Self {
        match (read_error, display, outdated, known_zone) {
            (Some(io::ErrorKind::NotFound), _, _, _) => Self::Missing,
            (Some(_), _, _, _) => Self::Unreadable,
            (_, GameDisplay::Closed, _, _) => Self::Waiting,
            (_, _, true, _) => Self::Stale,
            (_, GameDisplay::Minimized, _, _) => Self::Minimized,
            (_, GameDisplay::Unfocused, _, _) => Self::Unfocused,
            (_, GameDisplay::Hidden, _, _) => Self::Hidden,
            (_, _, _, None) => Self::WaitingForEvent,
            (_, _, _, Some(false)) => Self::UnknownZone,
            (_, _, _, Some(true)) => Self::Attached,
        }
    }

    pub fn heading(self) -> &'static str {
        match self {
            Self::Missing => "Game log not found",
            Self::Unreadable => "Game log could not be read",
            Self::Waiting => "Waiting for PoE 2",
            Self::WaitingForEvent => "Waiting for a zone event",
            Self::UnknownZone => "Zone outside this guide",
            Self::Stale => "Game log predates this session",
            Self::Minimized => "PoE 2 is minimized",
            Self::Unfocused | Self::Hidden => "Campaign HUD is hidden",
            Self::Attached => "Tracking a supported zone",
        }
    }

    pub fn recovery(self) -> &'static str {
        match self {
            Self::Missing => {
                "Launch PoE 2 to create the log, or browse to logs\\Client.txt under your Steam, standalone or Epic game folder."
            }
            Self::Unreadable => {
                "Choose an accessible Client.txt. The overlay also retries the current path if the file becomes available."
            }
            Self::Waiting => {
                "The log is readable. Start Path of Exile 2 in Windowed or Windowed Fullscreen mode."
            }
            Self::WaitingForEvent => {
                "Enter a campaign area in PoE 2 to generate a new zone event, or open the manual guide while you wait."
            }
            Self::UnknownZone => {
                "No route for this zone. For Acts 5 and 6, choose Full Release 1.0 in Settings → Campaign Edition. Otherwise use the manual guide."
            }
            Self::Stale => {
                "Enter a new zone to refresh Client.txt. If the log stays old, select the current installation’s log below."
            }
            Self::Minimized => "Restore PoE 2 from the taskbar to show the campaign HUD.",
            Self::Unfocused => {
                "Focus PoE 2 or enable Keep the guide visible when PoE 2 loses focus in Settings."
            }
            Self::Hidden => {
                "Bring PoE 2 into view in Windowed or Windowed Fullscreen mode. Settings can reset the HUD position."
            }
            Self::Attached => {
                "The log is tracking this zone. If the HUD is out of view, use Windowed or Windowed Fullscreen and reset its position in Settings."
            }
        }
    }
}

pub fn log_predates_game(modified: Option<SystemTime>, started: Option<SystemTime>) -> bool {
    modified.zip(started).is_some_and(|(modified, started)| {
        started
            .duration_since(modified)
            .is_ok_and(|age| age.as_secs() >= 2)
    })
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub enum EventKind {
    #[default]
    None,
    SessionBoundary,
    SupportedZone,
    UnknownZone,
    CharacterLevel,
    RewardGrant,
}

impl EventKind {
    fn label(self) -> &'static str {
        match self {
            Self::None => "None seen",
            Self::SessionBoundary => "Session boundary",
            Self::SupportedZone => "Supported zone entered",
            Self::UnknownZone => "Unsupported or unknown zone entered",
            Self::CharacterLevel => "Character level notice",
            Self::RewardGrant => "Permanent reward grant",
        }
    }
}

fn route_version(version: &str) -> &str {
    let first = version.split_whitespace().next().unwrap_or_default();
    let mut parts = first.split('.');
    if parts
        .by_ref()
        .take(3)
        .filter(|part| {
            (1..=4).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit())
        })
        .count()
        == 3
        && parts.next().is_none()
    {
        first
    } else {
        "Unspecified"
    }
}

pub fn diagnostics(status: Status, event: EventKind, version: &str) -> String {
    format!(
        "Overlay version: {}\r\nRoute version: {}\r\nTracking status: {}\r\nLast log event: {}",
        env!("CARGO_PKG_VERSION"),
        route_version(version),
        status.heading(),
        event.label()
    )
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct TrackingStatus {
    pub state: Status,
    pub log: Option<String>,
    pub zone: Option<String>,
    pub area_level: Option<u16>,
    #[serde(default)]
    pub area_is_town: bool,
    pub character: Option<String>,
    pub character_level: Option<u8>,
    pub following: Option<bool>,
    pub objectives_locked: Option<bool>,
    #[serde(default)]
    pub reward_history: Option<crate::client_log::history::HistoryStatus>,
    #[serde(default)]
    pub town: Option<crate::town_errands::Visit>,
    #[serde(default)]
    pub pace: Option<crate::campaign_pace::Report>,
    #[serde(default)]
    pub timer: Option<crate::campaign_timer::Context>,
}

impl TrackingStatus {
    pub fn reply(&self, sender: HWND, target: HWND) {
        reply_json(sender, target, TRACKING_RESPONSE, self, 128 * 1024);
    }
}

pub fn reply_json(sender: HWND, target: HWND, kind: usize, payload: &impl Serialize, limit: usize) {
    // Bound the payload and wait when a separate settings process is busy.
    if let Ok(bytes) = serde_json::to_vec(payload)
        && bytes.len() <= limit
    {
        let data = COPYDATASTRUCT {
            dwData: kind,
            cbData: bytes.len() as u32,
            lpData: bytes.as_ptr().cast_mut().cast(),
        };
        unsafe {
            SendMessageTimeoutW(
                target,
                WM_COPYDATA,
                sender as usize,
                (&data as *const COPYDATASTRUCT) as LPARAM,
                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                150,
                null_mut(),
            );
        }
    }
}

pub struct StatusWindow {
    pub handle: HWND,
    heading: HWND,
    detail: HWND,
    event: HWND,
    logs: HWND,
    choices: Vec<PathBuf>,
    shown_on_request: bool,
    dismissed: bool,
    _accessible_names: AccessibleNames,
    status: Option<Status>,
    last_event: EventKind,
}

struct ReadinessLayout {
    native: NativeLayout,
    heading: HWND,
    heading_font: HFONT,
}

impl ReadinessLayout {
    fn fit(&mut self, window: HWND, bounds: Option<RECT>, dpi: Option<u32>) {
        self.native.fit(window, bounds, dpi);
        let font = font_handle(Font::Label, self.native.px(24).max(1));
        if !font.is_null() {
            unsafe {
                SendMessageW(self.heading, WM_SETFONT, font as WPARAM, 1);
                if !self.heading_font.is_null() {
                    DeleteObject(self.heading_font);
                }
            }
            self.heading_font = font;
        }
    }
}

impl Drop for ReadinessLayout {
    fn drop(&mut self) {
        if !self.heading_font.is_null() {
            unsafe { DeleteObject(self.heading_font) };
        }
    }
}

impl StatusWindow {
    pub fn create(owner: HWND) -> io::Result<Self> {
        let class = w!("CampaignOverlayReadiness");
        let _dpi = PerMonitorDpi::enter();
        unsafe {
            let instance = GetModuleHandleW(null());
            let definition = WNDCLASSW {
                lpfnWndProc: Some(status_proc),
                hInstance: instance,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                lpszClassName: class,
                ..Default::default()
            };
            let mut registered = WNDCLASSW::default();
            if GetClassInfoW(instance, class, &mut registered) == 0
                && RegisterClassW(&definition) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let handle = CreateWindowExW(
                WS_EX_APPWINDOW | WS_EX_CONTROLPARENT,
                class,
                w!("PoE 2 Campaign Overlay"),
                WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                612,
                334,
                owner,
                null_mut(),
                instance,
                null(),
            );
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let dark: i32 = 1;
            DwmSetWindowAttribute(
                handle,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&dark as *const i32).cast(),
                4,
            );
            control(
                handle,
                w!("STATIC"),
                w!("CAMPAIGN TRACKING"),
                (22, 15, 550, 19),
                0,
                0,
            );
            let heading = control(handle, w!("STATIC"), w!(""), (22, 36, 550, 36), 0, 0);
            let detail = control(handle, w!("STATIC"), w!(""), (22, 77, 550, 44), 0, 0);
            let event = control(handle, w!("STATIC"), w!(""), (22, 124, 550, 20), 0, 0);
            control(
                handle,
                w!("STATIC"),
                w!("Game logs"),
                (22, 153, 350, 19),
                0,
                0,
            );
            let logs = CreateWindowExW(
                0,
                w!("COMBOBOX"),
                w!(""),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
                22,
                175,
                392,
                154,
                handle,
                LOG_CHOICES as HMENU,
                instance,
                null(),
            );
            for (id, caption, bounds) in [
                (USE_LOG, w!("Use selected log"), (426, 172, 147, 29)),
                (BROWSE, w!("Find Client.txt…"), (22, 211, 137, 31)),
                (PREVIEW, w!("Manual guide"), (167, 211, 162, 31)),
                (SETTINGS, w!("Settings"), (337, 211, 86, 31)),
                (DIAGNOSTICS, w!("Diagnostics…"), (431, 211, 142, 31)),
                (EDITION, w!("Campaign Edition…"), (22, 256, 156, 29)),
                (INSPECT, w!("Item Tools"), (186, 256, 99, 29)),
                (HIDE, w!("Hide status"), (320, 256, 128, 29)),
                (EXIT, w!("Exit overlay"), (456, 256, 117, 29)),
            ] {
                control(handle, w!("BUTTON"), caption, bounds, id, WS_TABSTOP);
            }
            if [heading, detail, event, logs]
                .iter()
                .any(|handle| handle.is_null())
            {
                let error = io::Error::last_os_error();
                DestroyWindow(handle);
                return Err(error);
            }
            let mut layout = Box::new(ReadinessLayout {
                native: NativeLayout::capture(handle, READINESS_SIZE),
                heading,
                heading_font: null_mut(),
            });
            layout.fit(handle, None, None);
            SetWindowLongPtrW(handle, GWLP_USERDATA, Box::into_raw(layout) as isize);
            Ok(Self {
                handle,
                heading,
                detail,
                event,
                logs,
                choices: Vec::new(),
                shown_on_request: false,
                dismissed: false,
                _accessible_names: AccessibleNames::attach(
                    handle,
                    &[(LOG_CHOICES as u16, "Game logs")],
                ),
                status: None,
                last_event: EventKind::None,
            })
        }
    }

    pub fn refresh_logs(&mut self, current: &Path) {
        let mut choices = detected_paths();
        if !current.as_os_str().is_empty() && !choices.iter().any(|path| path.eq(current)) {
            choices.insert(0, current.to_owned());
        }
        self.set_choices(choices, current);
    }

    fn set_choices(&mut self, choices: Vec<PathBuf>, current: &Path) {
        if choices == self.choices && !choices.is_empty() {
            if let Some(index) = self.choices.iter().position(|path| path.eq(current)) {
                unsafe { SendMessageW(self.logs, CB_SETCURSEL, index, 0) };
            }
            return;
        }
        self.choices = choices;
        unsafe {
            SendMessageW(self.logs, CB_RESETCONTENT, 0, 0);
            for path in &self.choices {
                let value = wide(&log_caption(path));
                SendMessageW(self.logs, CB_ADDSTRING, 0, value.as_ptr() as LPARAM);
            }
            let enabled = !self.choices.is_empty();
            if enabled {
                let selected = self
                    .choices
                    .iter()
                    .position(|path| path.eq(current))
                    .unwrap_or(0);
                SendMessageW(self.logs, CB_SETCURSEL, selected, 0);
            } else {
                SendMessageW(
                    self.logs,
                    CB_ADDSTRING,
                    0,
                    w!("No detected logs. Select Find Client.txt…") as LPARAM,
                );
                SendMessageW(self.logs, CB_SETCURSEL, 0, 0);
            }
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
            EnableWindow(self.logs, i32::from(enabled));
            EnableWindow(GetDlgItem(self.handle, USE_LOG as i32), i32::from(enabled));
        }
    }

    pub fn selected_log(&self) -> Option<PathBuf> {
        let index = unsafe { SendMessageW(self.logs, CB_GETCURSEL, 0, 0) };
        self.choices.get(index as usize).cloned()
    }

    pub fn show(&mut self) {
        self.shown_on_request = true;
        self.dismissed = false;
        unsafe {
            ShowWindow(self.handle, SW_RESTORE);
            SetForegroundWindow(self.handle);
        }
    }

    pub fn close(&mut self) -> bool {
        if !self.shown_on_request && self.status != Some(Status::UnknownZone) {
            return false;
        }
        self.hide();
        true
    }

    pub fn hide(&mut self) {
        self.shown_on_request = false;
        self.dismissed = true;
        unsafe { ShowWindow(self.handle, SW_HIDE) };
    }

    pub fn update(&mut self, status: Status, event: EventKind, hud_continues: bool) {
        if self.status != Some(status)
            && (self.status == Some(Status::Attached)
                || matches!(
                    status,
                    Status::Attached | Status::Missing | Status::Unreadable
                ))
        {
            self.dismissed = false;
        }
        if self.status != Some(status) || self.last_event != event {
            self.status = Some(status);
            self.last_event = event;
            unsafe {
                SetWindowTextW(self.heading, wide(status.heading()).as_ptr());
                SetWindowTextW(self.detail, wide(status.recovery()).as_ptr());
                let text = format!("Last log event · {}", event.label());
                SetWindowTextW(self.event, wide(&text).as_ptr());
            }
        }
        let show = self.shown_on_request
            || (!self.dismissed
                && !hud_continues
                && !matches!(status, Status::Attached | Status::Unfocused));
        unsafe {
            if show != (IsWindowVisible(self.handle) != 0) {
                ShowWindow(self.handle, if show { SW_SHOWNOACTIVATE } else { SW_HIDE });
            }
        }
    }
}

fn log_caption(path: &Path) -> String {
    let text = path.to_string_lossy();
    if text.chars().count() <= 46 {
        return text.into_owned();
    }
    let head: String = text.chars().take(10).collect();
    let tail: Vec<_> = text.chars().rev().take(35).collect();
    format!("{head}…{}", tail.into_iter().rev().collect::<String>())
}
fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}
impl Drop for StatusWindow {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(self.handle) != 0 {
                DestroyWindow(self.handle);
            }
        }
    }
}

fn control(
    owner: HWND,
    class: *const u16,
    text: *const u16,
    bounds: (i32, i32, i32, i32),
    id: usize,
    style: u32,
) -> HWND {
    unsafe {
        CreateWindowExW(
            0,
            class,
            text,
            WS_CHILD | WS_VISIBLE | style | if id != 0 { BS_OWNERDRAW as u32 } else { 0 },
            bounds.0,
            bounds.1,
            bounds.2,
            bounds.3,
            owner,
            id as HMENU,
            GetModuleHandleW(null()),
            null(),
        )
    }
}

unsafe extern "system" fn status_proc(
    window: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    let id = wp & 0xffff;
    if message == WM_CLOSE
        || message == WM_COMMAND
            && matches!(
                id,
                BROWSE
                    | EXIT
                    | EDITION
                    | INSPECT
                    | SETTINGS
                    | PREVIEW
                    | DIAGNOSTICS
                    | USE_LOG
                    | HIDE
            )
    {
        let command = if message == WM_CLOSE { CLOSE } else { id };
        unsafe {
            PostMessageW(
                GetWindow(window, GW_OWNER),
                ACTION,
                command,
                window as LPARAM,
            )
        };
        return 0;
    }
    match message {
        WM_ERASEBKGND => return 1,
        WM_DPICHANGED | WM_DISPLAYCHANGE => unsafe {
            let _dpi = PerMonitorDpi::enter();
            let layout = SetWindowLongPtrW(window, GWLP_USERDATA, 0) as *mut ReadinessLayout;
            if let Some(layout) = layout.as_mut() {
                if message == WM_DPICHANGED && lp != 0 {
                    layout.fit(window, Some(*(lp as *const RECT)), Some(wp as u32 & 0xffff));
                } else {
                    layout.fit(window, None, None);
                }
                SetWindowLongPtrW(
                    window,
                    GWLP_USERDATA,
                    layout as *mut ReadinessLayout as isize,
                );
                return 0;
            }
        },
        WM_NCDESTROY => unsafe {
            let layout = SetWindowLongPtrW(window, GWLP_USERDATA, 0) as *mut ReadinessLayout;
            if !layout.is_null() {
                drop(Box::from_raw(layout));
            }
        },
        WM_DRAWITEM if lp != 0 => {
            let item = unsafe { &*(lp as *const DRAWITEMSTRUCT) };
            let title = match item.CtlID as usize {
                BROWSE => "Find Client.txt…",
                PREVIEW => "Manual guide",
                DIAGNOSTICS => "Diagnostics…",
                USE_LOG => "Use selected log",
                SETTINGS => "Settings",
                INSPECT => "Item Tools",
                EDITION => "Campaign Edition…",
                HIDE => "Hide status",
                EXIT => "Exit overlay",
                _ => return unsafe { DefWindowProcW(window, message, wp, lp) },
            };
            let disabled = item.itemState & windows_sys::Win32::UI::Controls::ODS_DISABLED != 0;
            let background = if item.itemState & ODS_SELECTED != 0 {
                rgb(60, 67, 81)
            } else if item.CtlID as usize == BROWSE {
                rgb(49, 67, 90)
            } else {
                rgb(41, 47, 58)
            };
            fill(item.hDC, item.rcItem, background);
            let mut client = RECT::default();
            unsafe { GetClientRect(window, &mut client) };
            let font_size = ((14 * client.right + READINESS_SIZE.0 / 2) / READINESS_SIZE.0).max(1);
            draw_text(
                item.hDC,
                item.rcItem,
                title,
                if disabled {
                    rgb(149, 156, 170)
                } else {
                    rgb(240, 241, 245)
                },
                font_size,
                Font::Label,
                DT_CENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_VCENTER,
            );
            if item.itemState & ODS_FOCUS != 0 {
                let rect = item.rcItem;
                unsafe {
                    DrawFocusRect(
                        item.hDC,
                        &box_at(rect.left + 3, rect.top + 3, rect.right - 3, rect.bottom - 3),
                    );
                }
            }
            return 1;
        }
        WM_PAINT => unsafe {
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(window, &mut paint);
            let mut bounds = RECT::default();
            GetClientRect(window, &mut bounds);
            fill(dc, bounds, SURFACE);
            fill(dc, box_at(0, 0, bounds.right, 2), rgb(240, 186, 106));
            EndPaint(window, &paint);
            return 0;
        },
        WM_CTLCOLORSTATIC => unsafe {
            SetBkColor(wp as HDC, SURFACE);
            SetTextColor(wp as HDC, rgb(234, 237, 242));
            SetDCBrushColor(wp as HDC, SURFACE);
            return GetStockObject(DC_BRUSH) as LRESULT;
        },
        _ => {}
    }
    unsafe { DefWindowProcW(window, message, wp, lp) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_steam_library_folders_without_treating_app_ids_or_relative_paths_as_folders() {
        let vdf = r#"
            "path"      "C:\\Program Files (x86)\\Steam"
            "path"      "W:\\Games Drive\\SteamLibrary"
            "path"      "relative\\path"
            "2694490"   "1"
        "#;
        let found = steam_libraries(vdf).collect::<Vec<_>>();
        assert_eq!(
            found,
            [
                PathBuf::from(r"C:\Program Files (x86)\Steam"),
                PathBuf::from(r"W:\Games Drive\SteamLibrary")
            ]
        );
    }

    #[test]
    fn discovers_steam_libraries_standalone_and_epic_logs_together() -> io::Result<()> {
        let id = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = env::temp_dir().join(format!("overlay-log-choices-{id}"));
        let steam_root = root.join("Steam Fixture");
        let library = root.join("Library Fixture");
        let programs = root.join("Program Files Fixture");
        let expected = [
            library.join(STEAM_LOG),
            programs.join(STANDALONE_LOG),
            programs.join(EPIC_LOG),
        ];
        for log in &expected {
            fs::create_dir_all(log.parent().unwrap())?;
            fs::write(log, "Synthetic log fixture\n")?;
        }
        let folders = steam_root.join("steamapps/libraryfolders.vdf");
        fs::create_dir_all(folders.parent().unwrap())?;
        let path = library.to_string_lossy().replace('\\', r"\\");
        fs::write(
            &folders,
            format!("\"path\" \"{path}\"\n\"path\" \"{path}\"\n"),
        )?;
        assert_eq!(available_logs([steam_root], [programs]), expected);
        for file in expected.into_iter().chain([folders]) {
            fs::remove_file(&file)?;
            let mut directory = file.parent();
            while let Some(path) = directory.filter(|path| *path != root) {
                if fs::remove_dir(path).is_err() {
                    break;
                }
                directory = path.parent();
            }
        }
        fs::remove_dir(root)
    }
    #[test]
    fn tracks_only_a_recognized_zone_from_the_current_session() {
        use GameDisplay::*;
        let state = Status::evaluate;
        assert_eq!(
            state(Some(io::ErrorKind::NotFound), Visible, false, None),
            Status::Missing
        );
        assert_eq!(
            state(Some(io::ErrorKind::PermissionDenied), Visible, false, None),
            Status::Unreadable
        );
        assert_eq!(state(None, Closed, true, Some(true)), Status::Waiting);
        assert_eq!(state(None, Visible, true, Some(true)), Status::Stale);
        assert_eq!(state(None, Visible, false, None), Status::WaitingForEvent);
        assert_eq!(
            state(None, Visible, false, Some(false)),
            Status::UnknownZone
        );
        assert_eq!(state(None, Visible, false, Some(true)), Status::Attached);
        assert_eq!(state(None, Hidden, false, Some(true)), Status::Hidden);
        assert_eq!(state(None, Unfocused, false, Some(true)), Status::Unfocused);
        assert_eq!(state(None, Minimized, false, Some(true)), Status::Minimized);
        let start = SystemTime::now();
        assert!(log_predates_game(
            Some(start - std::time::Duration::from_secs(60)),
            Some(start)
        ));
        assert!(!log_predates_game(Some(start), Some(start)));
        assert!(!log_predates_game(Some(start), None));
    }

    #[test]
    fn long_log_labels_keep_the_drive_and_install_folder_visible() {
        let shown = log_caption(Path::new(
            r"W:\A very long Windows fixture folder\Another folder\Fixture Install\logs\Client.txt",
        ));
        assert!(shown.starts_with(r"W:\"));
        assert!(shown.ends_with(r"Fixture Install\logs\Client.txt"));
        assert_eq!(shown.chars().count(), 46);
    }
    #[test]
    fn diagnostics_accept_only_structured_categories_and_a_numeric_route_version() {
        let summary = diagnostics(
            Status::UnknownZone,
            EventKind::UnknownZone,
            "0.5.5 Fixture_Player C:\\Fixture\\Client.txt raw chat and build export",
        );
        assert_eq!(
            summary,
            format!(
                "Overlay version: {}\r\nRoute version: 0.5.5\r\nTracking status: Zone outside this guide\r\nLast log event: Unsupported or unknown zone entered",
                env!("CARGO_PKG_VERSION")
            )
        );
        let summary = diagnostics(
            Status::Stale,
            EventKind::CharacterLevel,
            "Fixture_Player C:\\Fixture\\Client.txt",
        );
        assert!(summary.contains("Route version: Unspecified"));
        assert!(!summary.contains("Fixture"));
    }

    #[test]
    fn readiness_explains_each_state_and_keeps_every_button_reachable() -> io::Result<()> {
        use windows_sys::Win32::Graphics::Gdi::MapWindowPoints;
        let mut window = StatusWindow::create(null_mut())?;
        window.set_choices(
            vec![
                PathBuf::from(r"W:\Fixture Steam\logs\Client.txt"),
                PathBuf::from(r"E:\Fixture Epic\logs\Client.txt"),
            ],
            Path::new(r"W:\Fixture Steam\logs\Client.txt"),
        );
        assert_eq!(
            window.selected_log().as_deref(),
            Some(Path::new(r"W:\Fixture Steam\logs\Client.txt"))
        );
        unsafe { SendMessageW(window.logs, CB_SETCURSEL, 1, 0) };
        assert_eq!(
            window.selected_log().as_deref(),
            Some(Path::new(r"E:\Fixture Epic\logs\Client.txt"))
        );
        for (state, expected) in [
            (Status::Missing, "Game log not found"),
            (Status::Unreadable, "Game log could not be read"),
            (Status::Waiting, "Waiting for PoE 2"),
            (Status::WaitingForEvent, "Waiting for a zone event"),
            (Status::UnknownZone, "Zone outside this guide"),
            (Status::Stale, "Game log predates this session"),
            (Status::Minimized, "PoE 2 is minimized"),
            (Status::Hidden, "Campaign HUD is hidden"),
        ] {
            window.update(state, EventKind::SessionBoundary, false);
            let mut title = [0; 128];
            let size = unsafe { GetWindowTextW(window.heading, &mut title[0], 128) };
            assert_eq!(String::from_utf16_lossy(&title[..size as usize]), expected);
            assert_ne!(unsafe { GetWindowTextLengthW(window.detail) }, 0);
        }
        window.update(Status::Attached, EventKind::SupportedZone, false);
        assert_eq!(unsafe { IsWindowVisible(window.handle) }, 0);
        window.show();
        assert_ne!(unsafe { IsWindowVisible(window.handle) }, 0);
        assert!(window.close());
        assert_eq!(unsafe { IsWindowVisible(window.handle) }, 0);
        window.update(Status::UnknownZone, EventKind::UnknownZone, false);
        assert_ne!(unsafe { IsWindowVisible(window.handle) }, 0);
        assert!(window.close());
        for state in [
            Status::Minimized,
            Status::Unfocused,
            Status::Hidden,
            Status::UnknownZone,
        ] {
            window.update(state, EventKind::UnknownZone, false);
            assert_eq!(unsafe { IsWindowVisible(window.handle) }, 0);
        }
        window.show();
        assert_ne!(unsafe { IsWindowVisible(window.handle) }, 0);
        window.hide();
        window.update(Status::UnknownZone, EventKind::CharacterLevel, false);
        assert_eq!(unsafe { IsWindowVisible(window.handle) }, 0);
        window.update(Status::Attached, EventKind::SupportedZone, false);
        assert_eq!(unsafe { IsWindowVisible(window.handle) }, 0);
        window.update(Status::UnknownZone, EventKind::UnknownZone, false);
        assert_ne!(unsafe { IsWindowVisible(window.handle) }, 0);
        window.hide();
        window.update(Status::Missing, EventKind::UnknownZone, false);
        assert_ne!(unsafe { IsWindowVisible(window.handle) }, 0);
        assert!(!window.close());
        let ids = [
            LOG_CHOICES,
            USE_LOG,
            BROWSE,
            PREVIEW,
            SETTINGS,
            DIAGNOSTICS,
            EDITION,
            INSPECT,
            HIDE,
            EXIT,
            LOG_CHOICES,
        ];
        for dpi in [96, 144, 192] {
            let suggested = box_at(80, 70, 920, 510);
            unsafe {
                SendMessageW(
                    window.handle,
                    WM_DPICHANGED,
                    dpi,
                    &suggested as *const RECT as LPARAM,
                );
                let mut client = RECT::default();
                GetClientRect(window.handle, &mut client);
                for pair in ids.windows(2) {
                    let first = GetDlgItem(window.handle, pair[0] as i32);
                    let next = GetDlgItem(window.handle, pair[1] as i32);
                    assert!(!first.is_null() && !next.is_null());
                    assert_eq!(GetNextDlgTabItem(window.handle, first, 0), next);
                    let mut bounds = RECT::default();
                    GetWindowRect(first, &mut bounds);
                    MapWindowPoints(
                        null_mut(),
                        window.handle,
                        (&mut bounds as *mut RECT).cast(),
                        2,
                    );
                    assert!(
                        bounds.left >= 0
                            && bounds.top >= 0
                            && bounds.right <= client.right
                            && bounds.bottom <= client.bottom,
                        "readiness control {} clipped at {dpi} DPI",
                        pair[0],
                    );
                }
            }
        }
        Ok(())
    }
}
