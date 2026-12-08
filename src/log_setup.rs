use std::{
    env, fs, io,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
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
    native_layout::{NativeLayout, PerMonitorDpi},
    windows::{Font, box_at, draw_text, fill, font_handle, rgb},
};

pub const ACTION: u32 = WM_APP + 4;
pub const TRACKING_REQUEST: u32 = WM_APP + 5;
pub const TRACKING_CONTROL: u32 = WM_APP + 6;
pub const TRACKING_RESPONSE: usize = 0x4361_5400;
pub const RESUME_FOLLOWING: LPARAM = 1;
pub const LOCK_OBJECTIVES: LPARAM = 2;
pub const UNLOCK_OBJECTIVES: LPARAM = 3;
pub const BROWSE: usize = 201;
pub const EXIT: usize = 202;
pub const EDITION: usize = 203;
pub const INSPECT: usize = 204;
pub const SETTINGS: usize = 205;
pub const PREVIEW: usize = 206;
const SURFACE: u32 = rgb(22, 25, 31);
const READINESS_SIZE: (i32, i32) = (596, 200);
const STEAM_LOG: &str = r"steamapps\common\Path of Exile 2\logs\Client.txt";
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
    for root in roots {
        let local = root.join(STEAM_LOG);
        if local.is_file() {
            return Some(local);
        }
        if let Ok(libraries) = fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf"))
            && let Some(found) = steam_libraries(&libraries)
                .map(|root| root.join(STEAM_LOG))
                .find(|path| path.is_file())
        {
            return Some(found);
        }
    }
    program_files
        .into_iter()
        .flatten()
        .map(|root| PathBuf::from(root).join(STANDALONE_LOG))
        .find(|path| path.is_file())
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
    Attached,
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
}

impl TrackingStatus {
    pub fn reply(&self, sender: HWND, target: HWND) {
        // Bound the wait when a separate settings process is busy.
        if let Ok(bytes) = serde_json::to_vec(self) {
            let data = COPYDATASTRUCT {
                dwData: TRACKING_RESPONSE,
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
}

pub struct StatusWindow {
    pub handle: HWND,
    heading: HWND,
    detail: HWND,
    status: Status,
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
                230,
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
            let detail = control(handle, w!("STATIC"), w!(""), (22, 77, 550, 43), 0, 0);
            control(
                handle,
                w!("BUTTON"),
                w!("Find Client.txt…"),
                (22, 122, 138, 31),
                BROWSE,
                WS_TABSTOP,
            );
            control(
                handle,
                w!("BUTTON"),
                w!("Preview overlay"),
                (168, 122, 132, 31),
                PREVIEW,
                WS_TABSTOP,
            );
            control(
                handle,
                w!("BUTTON"),
                w!("Settings"),
                (308, 122, 90, 31),
                SETTINGS,
                WS_TABSTOP,
            );
            control(
                handle,
                w!("BUTTON"),
                w!("Item Tools"),
                (406, 122, 94, 31),
                INSPECT,
                WS_TABSTOP,
            );
            control(
                handle,
                w!("BUTTON"),
                w!("Exit"),
                (508, 122, 65, 31),
                EXIT,
                WS_TABSTOP,
            );
            control(
                handle,
                w!("STATIC"),
                w!("Choose the guide for your character's campaign."),
                (22, 168, 340, 22),
                0,
                0,
            );
            control(
                handle,
                w!("BUTTON"),
                w!("Campaign Edition…"),
                (406, 161, 167, 27),
                EDITION,
                WS_TABSTOP,
            );
            if heading.is_null() || detail.is_null() {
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
                status: Status::Attached,
            })
        }
    }

    pub fn update(&mut self, status: Status) {
        if self.status == status {
            return;
        }
        self.status = status;
        let (heading, detail) = match status {
            Status::Missing => (
                w!("Game log not found"),
                w!(
                    "Start Path of Exile 2 to create its log, or choose the Client.txt file in your game’s logs folder."
                ),
            ),
            Status::Unreadable => (
                w!("Game log could not be read"),
                w!(
                    "Check that Client.txt is accessible, or choose another copy from your Path of Exile 2 installation."
                ),
            ),
            Status::Waiting => (
                w!("Waiting for PoE 2"),
                w!(
                    "The game log is ready. Start Path of Exile 2 in windowed or borderless mode to show the overlay."
                ),
            ),
            Status::Attached => {
                unsafe { ShowWindow(self.handle, SW_HIDE) };
                return;
            }
        };
        unsafe {
            SetWindowTextW(self.heading, heading);
            SetWindowTextW(self.detail, detail);
            if IsWindowVisible(self.handle) == 0 {
                ShowWindow(self.handle, SW_SHOWNOACTIVATE);
            }
        }
    }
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
            && matches!(id, BROWSE | EXIT | EDITION | INSPECT | SETTINGS | PREVIEW)
    {
        let command = if message == WM_CLOSE { EXIT } else { id };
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
                PREVIEW => "Preview overlay",
                SETTINGS => "Settings",
                INSPECT => "Item Tools",
                EDITION => "Campaign Edition…",
                EXIT => "Exit",
                _ => return unsafe { DefWindowProcW(window, message, wp, lp) },
            };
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
                rgb(240, 241, 245),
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
    fn readiness_explains_each_state_and_keeps_every_button_reachable() -> io::Result<()> {
        use windows_sys::Win32::Graphics::Gdi::MapWindowPoints;
        let mut window = StatusWindow::create(null_mut())?;
        for (state, expected) in [
            (Status::Missing, "Game log not found"),
            (Status::Unreadable, "Game log could not be read"),
            (Status::Waiting, "Waiting for PoE 2"),
        ] {
            window.update(state);
            let mut title = [0; 128];
            let size = unsafe { GetWindowTextW(window.heading, &mut title[0], 128) };
            assert_eq!(String::from_utf16_lossy(&title[..size as usize]), expected);
            assert_ne!(unsafe { GetWindowTextLengthW(window.detail) }, 0);
        }
        window.update(Status::Attached);
        assert_eq!(unsafe { IsWindowVisible(window.handle) }, 0);
        let ids = [BROWSE, PREVIEW, SETTINGS, INSPECT, EXIT, EDITION, BROWSE];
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
