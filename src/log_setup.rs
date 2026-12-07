use std::{
    env, fs, io,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};

use serde::{Deserialize, Serialize};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::{COLOR_WINDOW, DEFAULT_GUI_FONT, GetStockObject, HBRUSH},
        System::{
            DataExchange::COPYDATASTRUCT,
            LibraryLoader::GetModuleHandleW,
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW},
        },
        UI::{
            Controls::Dialogs::{
                CommDlgExtendedError, GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
                OFN_PATHMUSTEXIST, OPENFILENAMEW,
            },
            WindowsAndMessaging::*,
        },
    },
    w,
};

pub const ACTION: u32 = WM_APP + 4;
pub const TRACKING_REQUEST: u32 = WM_APP + 5;
pub const TRACKING_RESPONSE: usize = 0x4361_5400;
pub const BROWSE: usize = 201;
pub const EXIT: usize = 202;
pub const EDITION: usize = 203;
pub const INSPECT: usize = 204;
pub const SETTINGS: usize = 205;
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
}

impl TrackingStatus {
    pub fn reply(&self, sender: HWND, target: HWND) {
        // Reply only to the active settings window and never block the overlay
        // indefinitely if a separate settings process is busy.
        if target.is_null() || target != unsafe { FindWindowW(w!("CampaignRewards"), null()) } {
            return;
        }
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

impl StatusWindow {
    pub fn create(owner: HWND) -> io::Result<Self> {
        let class = w!("CampaignOverlayReadiness");
        unsafe {
            let instance = GetModuleHandleW(null());
            let definition = WNDCLASSW {
                lpfnWndProc: Some(status_proc),
                hInstance: instance,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: (COLOR_WINDOW + 1) as usize as HBRUSH,
                lpszClassName: class,
                ..Default::default()
            };
            if RegisterClassW(&definition) == 0 {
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
                218,
                owner,
                null_mut(),
                instance,
                null(),
            );
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let heading = control(handle, w!("STATIC"), w!(""), (20, 16, 501, 21), 0, 0);
            let detail = control(handle, w!("STATIC"), w!(""), (20, 44, 501, 45), 0, 0);
            control(
                handle,
                w!("BUTTON"),
                w!("Find Client.txt…"),
                (20, 97, 138, 31),
                BROWSE,
                WS_TABSTOP,
            );
            control(
                handle,
                w!("BUTTON"),
                w!("Settings"),
                (166, 97, 95, 31),
                SETTINGS,
                WS_TABSTOP,
            );
            control(
                handle,
                w!("BUTTON"),
                w!("Campaign Edition…"),
                (269, 97, 140, 31),
                EDITION,
                WS_TABSTOP,
            );
            control(
                handle,
                w!("BUTTON"),
                w!("Item Tools"),
                (417, 97, 94, 31),
                INSPECT,
                WS_TABSTOP,
            );
            control(
                handle,
                w!("BUTTON"),
                w!("Exit"),
                (519, 97, 58, 31),
                EXIT,
                WS_TABSTOP,
            );
            control(
                handle,
                w!("STATIC"),
                w!("Independent community project. No Grinding Gear Games endorsement."),
                (20, 140, 419, 27),
                0,
                0,
            );
            if heading.is_null() || detail.is_null() {
                let error = io::Error::last_os_error();
                DestroyWindow(handle);
                return Err(error);
            }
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

fn control(
    owner: HWND,
    class: *const u16,
    text: *const u16,
    bounds: (i32, i32, i32, i32),
    id: usize,
    style: u32,
) -> HWND {
    unsafe {
        let window = CreateWindowExW(
            0,
            class,
            text,
            WS_CHILD | WS_VISIBLE | style,
            bounds.0,
            bounds.1,
            bounds.2,
            bounds.3,
            owner,
            id as HMENU,
            GetModuleHandleW(null()),
            null(),
        );
        if !window.is_null() {
            SendMessageW(
                window,
                WM_SETFONT,
                GetStockObject(DEFAULT_GUI_FONT) as WPARAM,
                1,
            );
        }
        window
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
        || message == WM_COMMAND && matches!(id, BROWSE | EXIT | EDITION | INSPECT | SETTINGS)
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
}
