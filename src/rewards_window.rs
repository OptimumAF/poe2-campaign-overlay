use std::{
    cell::RefCell,
    io,
    path::PathBuf,
    ptr::{null, null_mut},
};

use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
        Graphics::Gdi::{
            BeginPaint, CreateSolidBrush, DEFAULT_GUI_FONT, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT,
            DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, DeleteObject, EndPaint, GetStockObject,
            HBRUSH, HDC, InvalidateRect, PAINTSTRUCT, SetBkColor, SetTextColor, UpdateWindow,
        },
        System::{DataExchange::COPYDATASTRUCT, LibraryLoader::GetModuleHandleW},
        UI::{
            Controls::{
                DRAWITEMSTRUCT,
                Dialogs::{
                    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
                    OPENFILENAMEW,
                },
                EM_SETLIMITTEXT, ICC_BAR_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx,
                ODS_DISABLED, ODS_FOCUS, ODS_SELECTED, SetWindowTheme, TBM_SETPOS, TBM_SETRANGEMAX,
                TBS_NOTICKS,
            },
            Input::KeyboardAndMouse::{EnableWindow, SetFocus},
            WindowsAndMessaging::*,
        },
    },
    w,
};

use crate::{
    build::{self, Build, Link},
    guide::Progress,
    log_setup::{Status, TRACKING_REQUEST, TRACKING_RESPONSE, TrackingStatus},
    open_pob,
    preferences::{Backdrop, Preferences},
    quest_choices::{self, QUESTS, QuestPlans, REASON_LIMIT},
    reward_log::Observations,
    rewards::{Checklist, GROUPS},
    storage,
    windows::{Font, box_at, draw_text, fill, rgb},
};

const CHARACTER: u16 = 101;
const USE_CHARACTER: u16 = 102;
const SECTION: u16 = 103;
const FIRST_ROW: u16 = 120;
const ROWS: usize = 8;
const REWARDS_NAV: u16 = 131;
const SETTINGS_NAV: u16 = 132;
const BACKDROP: u16 = 133;
const PIN: u16 = 134;
const REVEAL_PAGE: u32 = WM_APP + 3;
const FILTER_REWARDS: usize = 0x4361_5200;
const OPACITY: u16 = 135;
const BUILD_NAV: u16 = 136;
const BUILD_SOURCE: u16 = 137;
const BUILD_CHARACTER: u16 = 138;
const BUILD_LEVEL: u16 = 139;
const BROWSE_BUILD: u16 = 140;
const LINK_BUILD: u16 = 141;
const CLEAR_BUILD: u16 = 142;
const OPEN_POB: u16 = 143;
const EXPORT_PLANNER: u16 = 144;
const SCREEN_GUIDANCE_BETA: u16 = 145;
const QUEST_NAV: u16 = 146;
const QUEST_PICK: u16 = 147;
const REWARD_PICK: u16 = 148;
const CHOICE_REASON: u16 = 149;
const SAVE_CHOICE: u16 = 150;
const PREVIEW_OVERLAY: u16 = 151;
const TRACKING_LOG: u16 = 152;
const REWARD_TIMER: usize = 1;
const TBM_GETPOS: u32 = WM_USER;
const CONTENT: u32 = rgb(25, 28, 34);
const FIELD: u32 = rgb(38, 42, 50);

const SIDE: u32 = rgb(17, 20, 25);
const SELECTED: u32 = rgb(45, 50, 59);
const BODY: u32 = rgb(234, 237, 240);
const MUTED: u32 = rgb(166, 172, 181);
const SOFT: u32 = rgb(173, 181, 193);
const AMBER: u32 = rgb(240, 185, 107);
const RULE: u32 = rgb(49, 54, 63);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Rewards,
    Overlay,
    Build,
    Choices,
}

thread_local! {
    static DIALOG: RefCell<Option<Dialog>> = const { RefCell::new(None) };
}

struct Dialog {
    window: HWND,
    checklist: Checklist,
    standalone: bool,
    preview: bool,
    group: usize,
    page: Section,
    prefs_path: Option<PathBuf>,
    preferences: Preferences,
    reward_fields: [HWND; 3],
    settings_fields: [HWND; 4],
    tracking_fields: [HWND; 5],
    build_fields: [HWND; 9],
    quest_fields: [HWND; 4],
    quest_group: usize,
    quest_key: Option<String>,
    quest_status: Option<String>,
    export_control: HWND,
    beta_control: HWND,
    log_path: PathBuf,
    linked: Link,
    build_status: Option<String>,
    surface: HBRUSH,
    field: HBRUSH,
    selector: HWND,
    header: HWND,
    status: HWND,
    rows: [HWND; ROWS],
}

pub fn run(path: PathBuf, log_path: PathBuf) -> io::Result<()> {
    if open(Some(path), true, 0, true, Section::Rewards, log_path, None)?.is_none() {
        return Ok(());
    }
    unsafe {
        let mut message = MSG::default();
        loop {
            match GetMessageW(&mut message, null_mut(), 0, 0) {
                -1 => return Err(io::Error::last_os_error()),
                0 => return Ok(()),
                _ if route_message(&message) => {}
                _ => {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    }
}

pub fn route_message(message: &MSG) -> bool {
    let window = DIALOG.with(|slot| slot.borrow().as_ref().map(|dialog| dialog.window));
    window.is_some_and(|window| unsafe { IsDialogMessageW(window, message) != 0 })
}

pub fn show_settings(path: Option<PathBuf>, group: usize, log_path: PathBuf) -> io::Result<()> {
    open(path, false, group, true, Section::Overlay, log_path, None).map(|_| ())
}

pub fn show_build(path: Option<PathBuf>, group: usize, log_path: PathBuf) -> io::Result<()> {
    open(path, false, group, true, Section::Build, log_path, None).map(|_| ())
}

pub fn show_filtered(
    path: Option<PathBuf>,
    group: usize,
    log_path: PathBuf,
    character: &str,
    observed: &Observations,
) -> io::Result<()> {
    open(
        path,
        false,
        group,
        true,
        Section::Rewards,
        log_path,
        Some((character, observed)),
    )
    .map(|_| ())
}

pub fn preview_unconfirmed(
    observed: &Observations,
    character: &str,
    group: usize,
) -> Option<usize> {
    DIALOG.with(|slot| {
        let slot = slot.try_borrow().ok()?;
        let dialog = slot.as_ref().filter(|dialog| dialog.preview)?;
        Some(dialog.checklist.unconfirmed(observed, character, group))
    })
}

fn open(
    path: Option<PathBuf>,
    standalone: bool,
    group: usize,
    visible: bool,
    page: Section,
    log_path: PathBuf,
    filter: Option<(&str, &Observations)>,
) -> io::Result<Option<HWND>> {
    let preview = path.is_none();
    let class = if preview {
        w!("CampaignRewardsPreview")
    } else {
        w!("CampaignRewards")
    };
    unsafe {
        let existing = FindWindowW(class, null());
        if visible && !existing.is_null() {
            if let Some((character, observed)) = filter {
                if preview {
                    DIALOG.with(|slot| {
                        if let Some(dialog) = slot.borrow_mut().as_mut() {
                            dialog.checklist.sync_observed(observed.clone(), "");
                        }
                    });
                }
                // The desktop shortcut can own the existing settings window in another process.
                let data = COPYDATASTRUCT {
                    dwData: FILTER_REWARDS + group,
                    cbData: character.len() as u32,
                    lpData: character.as_ptr().cast_mut().cast(),
                };
                let mut accepted = 0;
                if SendMessageTimeoutW(
                    existing,
                    WM_COPYDATA,
                    0,
                    (&data as *const COPYDATASTRUCT) as LPARAM,
                    SMTO_ABORTIFHUNG | SMTO_BLOCK,
                    400,
                    &mut accepted,
                ) == 0
                    || accepted == 0
                {
                    return Err(io::Error::other(
                        "The rewards window did not accept the character and act.",
                    ));
                }
            } else {
                PostMessageW(existing, REVEAL_PAGE, page as usize, 0);
            }
            ShowWindow(existing, SW_RESTORE);
            SetForegroundWindow(existing);
            return Ok(None);
        }
        let prefs_path = path
            .as_ref()
            .map(|path| path.with_file_name("overlay-settings.json"));
        let checklist = Checklist::open(path)?;
        let module = GetModuleHandleW(null());
        let mut registered = WNDCLASSW::default();
        if GetClassInfoW(module, class, &mut registered) == 0 {
            let class_info = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: module,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: null_mut(),
                lpszClassName: class,
                ..Default::default()
            };
            if RegisterClassW(&class_info) == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        let title = if preview {
            w!("Campaign Overlay Settings — Preview")
        } else {
            w!("Campaign Overlay Settings")
        };
        let window = CreateWindowExW(
            WS_EX_APPWINDOW | WS_EX_CONTROLPARENT,
            class,
            title,
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            866,
            690,
            null_mut(),
            null_mut(),
            module,
            null(),
        );
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        let dark = 1_i32;
        DwmSetWindowAttribute(
            window,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&dark as *const i32).cast(),
            4,
        );
        let bars = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES,
        };
        if InitCommonControlsEx(&bars) == 0 {
            DestroyWindow(window);
            return Err(io::Error::last_os_error());
        }
        let dialog = Dialog::new(
            window,
            checklist,
            standalone,
            (group, page),
            prefs_path,
            log_path,
        )
        .and_then(|mut dialog| {
            if let Some((character, observed)) = filter {
                if preview {
                    dialog.checklist.sync_observed(observed.clone(), "");
                }
                dialog.show_filtered(group, character)?;
            }
            Ok(dialog)
        });
        match dialog {
            Ok(dialog) => DIALOG.with(|slot| slot.replace(Some(dialog))),
            Err(error) => {
                DestroyWindow(window);
                return Err(error);
            }
        };
        if !preview && SetTimer(window, REWARD_TIMER, 750, None) == 0 {
            DestroyWindow(window);
            return Err(io::Error::last_os_error());
        }
        if visible {
            SetWindowPos(
                window,
                null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_SHOWWINDOW,
            );
            SetForegroundWindow(window);
            UpdateWindow(window);
        }
        Ok(Some(window))
    }
}

impl Dialog {
    fn new(
        window: HWND,
        checklist: Checklist,
        standalone: bool,
        entry: (usize, Section),
        prefs_path: Option<PathBuf>,
        log_path: PathBuf,
    ) -> io::Result<Self> {
        let preview = prefs_path.is_none();
        let group = entry.0.min(GROUPS.len() - 1);
        let preferences = Preferences::load(prefs_path.as_deref()).unwrap_or_default();
        control(
            window,
            w!("BUTTON"),
            "Permanent Rewards",
            (16, 110, 158, 38),
            REWARDS_NAV,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        control(
            window,
            w!("BUTTON"),
            "Overlay Settings",
            (16, 154, 158, 38),
            SETTINGS_NAV,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        control(
            window,
            w!("BUTTON"),
            "Build Guidance",
            (16, 198, 158, 38),
            BUILD_NAV,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        control(
            window,
            w!("BUTTON"),
            "Quest Choices",
            (16, 242, 158, 38),
            QUEST_NAV,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let quest = control(
            window,
            w!("COMBOBOX"),
            "",
            (222, 213, 496, 255),
            QUEST_PICK,
            WS_TABSTOP | CBS_DROPDOWNLIST as u32,
        )?;
        for item in QUESTS {
            combo_add(quest, item.name);
        }
        unsafe { SendMessageW(quest, CB_SETCURSEL, 0, 0) };
        let reward_choice = control(
            window,
            w!("COMBOBOX"),
            "",
            (222, 305, 595, 245),
            REWARD_PICK,
            WS_TABSTOP | CBS_DROPDOWNLIST as u32,
        )?;
        let reason = control(
            window,
            w!("EDIT"),
            "",
            (222, 396, 595, 30),
            CHOICE_REASON,
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
        )?;
        unsafe { SendMessageW(reason, EM_SETLIMITTEXT, REASON_LIMIT, 0) };
        let save_choice = control(
            window,
            w!("BUTTON"),
            "Save choice",
            (222, 447, 144, 34),
            SAVE_CHOICE,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let source = control(
            window,
            w!("EDIT"),
            "",
            (222, 155, 440, 30),
            BUILD_SOURCE,
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
        )?;
        let browse = control(
            window,
            w!("BUTTON"),
            "Browse…",
            (674, 155, 143, 30),
            BROWSE_BUILD,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let open_pob = control(
            window,
            w!("BUTTON"),
            "Use open PoB2 build",
            (222, 193, 182, 28),
            OPEN_POB,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let character = control(
            window,
            w!("EDIT"),
            "",
            (222, 262, 385, 30),
            BUILD_CHARACTER,
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
        )?;
        let level = control(
            window,
            w!("EDIT"),
            "",
            (640, 262, 177, 30),
            BUILD_LEVEL,
            WS_TABSTOP | WS_BORDER | ES_NUMBER as u32,
        )?;
        let connect = control(
            window,
            w!("BUTTON"),
            "Connect build",
            (222, 363, 152, 36),
            LINK_BUILD,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let clear = control(
            window,
            w!("BUTTON"),
            "Disconnect build",
            (386, 363, 152, 36),
            CLEAR_BUILD,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let export_control = control(
            window,
            w!("BUTTON"),
            "Add to Build Planner",
            (550, 363, 185, 36),
            EXPORT_PLANNER,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let beta_control = control(
            window,
            w!("BUTTON"),
            "Enable screen guidance (beta)",
            (222, 463, 595, 30),
            SCREEN_GUIDANCE_BETA,
            WS_TABSTOP | BS_CHECKBOX as u32,
        )?;
        unsafe {
            SendMessageW(source, EM_SETLIMITTEXT, 8 * 1024 * 1024, 0);
            SendMessageW(character, EM_SETLIMITTEXT, 64, 0);
            SendMessageW(level, EM_SETLIMITTEXT, 3, 0);
        }
        let build_path = prefs_path
            .as_ref()
            .map(|path| path.with_file_name("build-link.json"));
        let (linked, build_status) = match Link::load(build_path.as_deref()) {
            Ok(link) => (link, None),
            Err(error) => (
                Link::default(),
                Some(format!("Could not read the existing build link. {error}")),
            ),
        };
        label(
            character,
            if linked.character.is_empty() {
                checklist.active_name().unwrap_or("")
            } else {
                &linked.character
            },
        );
        if let Some(saved) = linked.fallback_level {
            label(level, &saved.to_string());
        }
        let selector = control(
            window,
            w!("COMBOBOX"),
            "",
            (222, 132, 421, 246),
            CHARACTER,
            WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWN as u32,
        )?;
        let use_character = control(
            window,
            w!("BUTTON"),
            "Use character",
            (657, 129, 160, 31),
            USE_CHARACTER,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let header = control(window, w!("STATIC"), "", (222, 173, 595, 24), 0, 0)?;
        let section = control(
            window,
            w!("COMBOBOX"),
            "",
            (364, 203, 453, 200),
            SECTION,
            WS_TABSTOP | CBS_DROPDOWNLIST as u32,
        )?;
        for (title, _) in GROUPS {
            combo_add(section, title);
        }
        unsafe {
            SendMessageW(selector, CB_LIMITTEXT, 80, 0);
            SendMessageW(section, CB_SETCURSEL, group, 0);
        }
        let mut rows = [null_mut(); ROWS];
        for (index, row) in rows.iter_mut().enumerate() {
            *row = control(
                window,
                w!("BUTTON"),
                "",
                (222, 240 + index as i32 * 43, 595, 40),
                FIRST_ROW + index as u16,
                WS_TABSTOP | BS_CHECKBOX as u32 | BS_MULTILINE as u32,
            )?;
        }
        let backdrop = control(
            window,
            w!("COMBOBOX"),
            "",
            (222, 146, 320, 168),
            BACKDROP,
            WS_TABSTOP | CBS_DROPDOWNLIST as u32,
        )?;
        for (_, title) in Backdrop::CHOICES {
            combo_add(backdrop, title);
        }
        let pin = control(
            window,
            w!("BUTTON"),
            "Keep the guide visible when PoE 2 loses focus",
            (222, 335, 590, 30),
            PIN,
            WS_TABSTOP | BS_CHECKBOX as u32,
        )?;
        let slider = control(
            window,
            w!("msctls_trackbar32"),
            "",
            (219, 224, 465, 33),
            OPACITY,
            WS_TABSTOP | TBS_NOTICKS,
        )?;
        let percentage = control(window, w!("STATIC"), "", (708, 227, 109, 24), 0, 0)?;
        let tracking_state = control(window, w!("STATIC"), "", (240, 437, 556, 21), 0, 0)?;
        let tracking_log = control(
            window,
            w!("EDIT"),
            "",
            (323, 462, 478, 23),
            TRACKING_LOG,
            WS_TABSTOP | WS_BORDER | ES_READONLY as u32 | ES_AUTOHSCROLL as u32,
        )?;
        let tracking_zone = control(window, w!("STATIC"), "", (323, 492, 478, 20), 0, 0)?;
        let tracking_character = control(window, w!("STATIC"), "", (323, 516, 478, 20), 0, 0)?;
        let launch_preview = control(
            window,
            w!("BUTTON"),
            "Preview overlay",
            (652, 546, 149, 30),
            PREVIEW_OVERLAY,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let status = control(window, w!("STATIC"), "", (222, 606, 595, 32), 0, 0)?;
        unsafe { SendMessageW(slider, TBM_SETRANGEMAX, 1, 100) };
        let surface = unsafe { CreateSolidBrush(CONTENT) };
        let field = unsafe { CreateSolidBrush(FIELD) };
        if surface.is_null() || field.is_null() {
            unsafe {
                if !surface.is_null() {
                    DeleteObject(surface);
                }
                if !field.is_null() {
                    DeleteObject(field);
                }
            }
            return Err(io::Error::last_os_error());
        }

        let mut dialog = Self {
            window,
            checklist,
            standalone,
            preview,
            group,
            prefs_path,
            preferences,
            selector,
            page: entry.1,
            reward_fields: [selector, use_character, section],
            settings_fields: [backdrop, pin, slider, percentage],
            tracking_fields: [
                tracking_state,
                tracking_log,
                tracking_zone,
                tracking_character,
                launch_preview,
            ],
            build_fields: [
                source,
                browse,
                open_pob,
                character,
                level,
                connect,
                clear,
                export_control,
                beta_control,
            ],
            quest_fields: [quest, reward_choice, reason, save_choice],
            quest_group: 0,
            quest_key: None,
            quest_status: None,
            export_control,
            beta_control,
            log_path,
            linked,
            build_status,
            surface,
            field,
            header,
            status,
            rows,
        };
        dialog.read_observed();
        dialog.reload_names(None);
        dialog.update_tracking(None);
        if dialog.page == Section::Overlay {
            dialog.request_tracking();
        } else if dialog.page == Section::Choices {
            dialog.reload_quest_choices();
        }
        dialog.refresh(None);
        Ok(dialog)
    }

    fn navigate(&mut self, page: Section) {
        self.page = page;
        if page == Section::Rewards {
            self.update_observed();
        } else if page == Section::Overlay {
            self.request_tracking();
        } else if page == Section::Choices {
            self.reload_quest_choices();
        }
        self.refresh(None);
        unsafe { InvalidateRect(self.window, null(), 0) };
        let first = self.focus_field();
        if unsafe { IsWindowVisible(self.window) } != 0 {
            unsafe { SetFocus(first) };
        }
    }

    fn request_tracking(&self) {
        let overlay = unsafe { FindWindowW(w!("CampaignOverlay"), null()) };
        if self.preview || overlay.is_null() {
            self.update_tracking(None);
        } else {
            unsafe { PostMessageW(overlay, TRACKING_REQUEST, self.window as usize, 0) };
        }
    }

    fn update_tracking(&self, tracking: Option<&TrackingStatus>) {
        let message = match tracking.map(|tracking| tracking.state) {
            Some(Status::Attached) => "Reading the PoE 2 log",
            Some(Status::Waiting) => "Waiting for PoE 2 · log readable",
            Some(Status::Missing) => "Game log not found",
            Some(Status::Unreadable) => "Game log could not be read",
            None if self.preview => "Preview mode",
            None => "Campaign Overlay is not running",
        };
        let watched = tracking
            .and_then(|tracking| tracking.log.as_deref())
            .unwrap_or("—");
        let last = tracking
            .and_then(|tracking| tracking.zone.as_deref())
            .unwrap_or("—");
        let active = self
            .checklist
            .active_name()
            .unwrap_or("Choose a character in Permanent Rewards");
        for (control, value) in self.tracking_fields[..4]
            .iter()
            .copied()
            .zip([message, watched, last, active])
        {
            if window_text(control) != value {
                label(control, value);
            }
        }
    }

    fn reload_quest_choices(&mut self) {
        let quest = &QUESTS[self.quest_group];
        let [_, options, reason, save] = self.quest_fields;
        unsafe { SendMessageW(options, CB_RESETCONTENT, 0, 0) };
        combo_add(options, "No reminder");
        for option in quest.options {
            combo_add(options, option.title);
        }
        let plan = (|| -> io::Result<_> {
            let Some(folder) = self.prefs_path.as_deref().and_then(std::path::Path::parent) else {
                return Ok(None);
            };
            self.linked = Link::load(Some(&folder.join("build-link.json")))?;
            let Some(build) = &self.linked.build else {
                return Ok(None);
            };
            let key = quest_choices::build_key(build)?;
            let plans = QuestPlans::load(folder)?;
            let selection = plans.selection(&key, quest).cloned();
            Ok(Some((key, selection)))
        })();
        let selection = match plan {
            Ok(Some((key, selection))) => {
                self.quest_key = Some(key);
                self.quest_status = None;
                selection
            }
            other => {
                self.quest_key = None;
                self.quest_status = Some(match other {
                    Err(error) => format!("Could not load quest choices. {error}"),
                    _ => "Connect a build in Build Guidance to save quest choices.".into(),
                });
                None
            }
        };
        let index = selection
            .as_ref()
            .and_then(|selection| {
                quest
                    .options
                    .iter()
                    .position(|option| option.id == selection.choice)
            })
            .map_or(0, |index| index + 1);
        unsafe {
            SendMessageW(options, CB_SETCURSEL, index, 0);
            for control in [options, reason, save] {
                EnableWindow(control, i32::from(self.quest_key.is_some()));
            }
        }
        label(
            reason,
            selection
                .as_ref()
                .map_or("", |selection| selection.reason.as_str()),
        );
    }

    fn save_quest_choice(&self) -> io::Result<()> {
        let Some((folder, key)) = self
            .prefs_path
            .as_deref()
            .and_then(std::path::Path::parent)
            .zip(self.quest_key.as_deref())
        else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Connect a build first.",
            ));
        };
        let selected = unsafe { SendMessageW(self.quest_fields[1], CB_GETCURSEL, 0, 0) };
        if selected < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Choose a reward first.",
            ));
        }
        let quest = &QUESTS[self.quest_group];
        let option = (selected as usize)
            .checked_sub(1)
            .and_then(|index| quest.options.get(index));
        let mut plans = QuestPlans::load(folder)?;
        plans.set(key, quest, option, &window_text(self.quest_fields[2]));
        plans.save(folder)
    }

    fn show_filtered(&mut self, group: usize, character: &str) -> io::Result<()> {
        self.checklist.filter_to(character)?;
        self.group = group;
        unsafe { SendMessageW(self.reward_fields[2], CB_SETCURSEL, group, 0) };
        self.reload_names(None);
        self.navigate(Section::Rewards);
        Ok(())
    }

    fn focus_field(&self) -> HWND {
        match self.page {
            Section::Rewards => self.selector,
            Section::Overlay => self.settings_fields[0],
            Section::Build => self.build_fields[0],
            Section::Choices => self.quest_fields[0],
        }
    }

    fn build_with_character_details(&self) -> io::Result<Link> {
        let mut next = self.linked.clone();
        next.character = window_text(self.build_fields[3]).trim().to_owned();
        if !next.character.is_empty() {
            Link::validate_character(&next.character)?;
        }
        let fallback = window_text(self.build_fields[4]);
        next.fallback_level = if fallback.is_empty() {
            None
        } else {
            let level = fallback
                .parse::<u8>()
                .ok()
                .filter(|level| (1..=100).contains(level))
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "Enter a level from 1 to 100.")
                })?;
            Some(level)
        };
        Ok(next)
    }

    fn export_build(&mut self) {
        if self.preview {
            return;
        }
        let result = self
            .build_with_character_details()
            .and_then(|link| link.export_planner(self.checklist.active_name(), &self.log_path));
        self.build_status = Some(match result {
            Ok(title) => {
                let text = wide(&format!(
                    "Open the passive tree in PoE 2, then open Build Planner in the upper left and select:

{title}"
                ));
                unsafe {
                    MessageBoxW(
                        self.window,
                        text.as_ptr(),
                        w!("Build added"),
                        MB_OK | MB_ICONINFORMATION,
                    );
                }
                format!("Added {title} to Build Planner.")
            }
            Err(error) => format!("Could not add the build. {error}"),
        });
        self.refresh(None);
    }

    fn configure_build(&mut self, id: u16) -> Option<()> {
        let source = self.build_fields[0];
        if id == BROWSE_BUILD {
            if let Some(path) = browse_build(self.window) {
                label(source, &path.to_string_lossy());
            }
            return Some(());
        }
        if id == EXPORT_PLANNER {
            self.export_build();
            return Some(());
        }
        if id == SCREEN_GUIDANCE_BETA {
            let mut next = self.preferences;
            next.screen_guidance_beta = !next.screen_guidance_beta;
            let result = next.save(self.prefs_path.as_deref());
            self.build_status = Some(match result {
                Ok(()) => {
                    self.preferences = next;
                    if next.screen_guidance_beta {
                        "Screen guidance beta enabled.".into()
                    } else {
                        "Screen guidance beta disabled.".into()
                    }
                }
                Err(error) => format!("Could not save this setting. {error}"),
            });
            self.refresh(None);
            return Some(());
        }
        if ![LINK_BUILD, CLEAR_BUILD, OPEN_POB].contains(&id) {
            return None;
        }
        let result = (|| {
            let mut next = if id == CLEAR_BUILD {
                self.linked.clone()
            } else {
                self.build_with_character_details()?
            };
            if id == CLEAR_BUILD {
                next.build = None;
            } else {
                let input = window_text(source);
                if id == OPEN_POB {
                    next.build = Some(open_pob::selected_build()?);
                } else if next.build.is_none() || !input.trim().is_empty() {
                    next.build = Some(Build::import(&input, build::pob_root().as_deref())?);
                }
            }
            let path = self
                .prefs_path
                .as_ref()
                .map(|path| path.with_file_name("build-link.json"));
            next.save(path.as_deref())?;
            self.linked = next;
            label(source, "");
            Ok::<_, io::Error>(())
        })();
        self.build_status = Some(match result {
            Ok(()) if id == CLEAR_BUILD => "Build disconnected.".into(),
            Ok(()) if id == OPEN_POB => "Connected the open PoB2 build from its saved file.".into(),
            Ok(()) => "Build connected. Open a game panel and click i on the overlay.".into(),
            Err(error) => error.to_string(),
        });
        self.refresh(None);
        unsafe { InvalidateRect(self.window, null(), 0) };
        Some(())
    }

    fn update_setting(&mut self, id: u16, notification: u32) -> Option<()> {
        let mut next = self.preferences;
        match (id, notification) {
            (BACKDROP, CBN_SELCHANGE) => {
                let index =
                    unsafe { SendMessageW(self.settings_fields[0], CB_GETCURSEL, 0, 0) } as usize;
                next.backdrop = Backdrop::CHOICES.get(index)?.0;
            }
            (PIN, BN_CLICKED) => next.pin = !next.pin,
            _ => return None,
        }
        let report = next.save(self.prefs_path.as_deref());
        if report.is_ok() {
            self.preferences = next;
        }
        self.refresh(report.as_ref().err());
        Some(())
    }

    fn slide(&mut self, source: HWND) -> bool {
        if self.page != Section::Overlay
            || source != self.settings_fields[2]
            || self.preferences.backdrop != Backdrop::Dim
        {
            return false;
        }
        let transparency = unsafe { SendMessageW(source, TBM_GETPOS, 0, 0) }.clamp(0, 100) as u8;
        let mut next = self.preferences;
        next.transparency = transparency;
        if next != self.preferences {
            let result = next.save(self.prefs_path.as_deref());
            if result.is_ok() {
                self.preferences = next;
            }
            self.refresh(result.as_ref().err());
        }
        true
    }

    fn paint(&self, dc: HDC) {
        let mut bounds = RECT::default();
        unsafe { GetClientRect(self.window, &mut bounds) };
        fill(dc, bounds, CONTENT);
        fill(dc, box_at(0, 0, 190, bounds.bottom), SIDE);
        fill(dc, box_at(190, 0, 191, bounds.bottom), RULE);
        fill(dc, box_at(23, 28, 51, 30), AMBER);
        draw_text(
            dc,
            box_at(22, 39, 177, 93),
            "Campaign\nOverlay",
            rgb(250, 249, 246),
            20,
            Font::Title,
            DT_WORDBREAK,
        );
        draw_text(
            dc,
            box_at(22, bounds.bottom - 37, 177, bounds.bottom - 13),
            "PATH OF EXILE 2",
            SOFT,
            11,
            Font::Label,
            DT_SINGLELINE,
        );
        let (title, description) = match self.page {
            Section::Rewards => (
                "Permanent Rewards",
                "Track campaign bonuses separately for each character.",
            ),
            Section::Overlay => (
                "Overlay Settings",
                "Adjust how the guide looks and behaves while you play.",
            ),
            Section::Build => (
                "Build Guidance",
                "Connect a PoB2 build to guide skill gems, supports, and passives.",
            ),
            Section::Choices => (
                "Quest Choices",
                "Save the reward you want before you reach its quest.",
            ),
        };
        draw_text(
            dc,
            box_at(222, 28, 817, 64),
            title,
            BODY,
            31,
            Font::Title,
            DT_SINGLELINE,
        );
        draw_text(
            dc,
            box_at(222, 72, 817, 96),
            description,
            MUTED,
            15,
            Font::Body,
            DT_SINGLELINE,
        );
        fill(dc, box_at(222, 101, 817, 102), RULE);
        fill(dc, box_at(222, 592, 817, 593), RULE);
        if self.page == Section::Rewards {
            draw_text(
                dc,
                box_at(222, 111, 817, 129),
                "Character",
                BODY,
                14,
                Font::Label,
                DT_SINGLELINE,
            );
            draw_text(
                dc,
                box_at(222, 206, 345, 228),
                "Campaign section",
                BODY,
                14,
                Font::Label,
                DT_SINGLELINE,
            );
            for index in 0..=GROUPS[self.group].1.len() as i32 {
                let top = 237 + index * 43;
                fill(dc, box_at(222, top, 817, top + 1), RULE);
            }
        } else if self.page == Section::Build {
            for (text, x, top) in [
                ("Build file or PoB2 export code", 222, 123),
                ("In-game character name", 222, 230),
                ("Level if absent in log", 640, 230),
            ] {
                draw_text(
                    dc,
                    box_at(x, top, 817, top + 24),
                    text,
                    BODY,
                    15,
                    Font::Label,
                    DT_SINGLELINE,
                );
            }
            let name = self
                .linked
                .build
                .as_ref()
                .map_or("No build connected", |build| build.name.as_str());
            draw_text(
                dc,
                box_at(222, 321, 817, 348),
                name,
                AMBER,
                16,
                Font::Label,
                DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            draw_text(
                dc,
                box_at(222, 411, 817, 445),
                "In PoE 2, select the exported build from the upper-left menu of the passive tree.",
                MUTED,
                14,
                Font::Body,
                DT_WORDBREAK,
            );
            fill(dc, box_at(222, 452, 817, 453), RULE);
            draw_text(
                dc,
                box_at(222, 504, 817, 566),
                "Adds the info button and checks the screen when you click it or open the passive tree with P. For offscreen gems, import Items and Skills for this character in PoB2.",
                MUTED,
                14,
                Font::Body,
                DT_WORDBREAK,
            );
        } else if self.page == Section::Choices {
            for (label, top) in [
                ("Linked build", 123),
                ("Quest", 184),
                ("Reward", 278),
                ("Reason (optional)", 372),
            ] {
                draw_text(
                    dc,
                    box_at(222, top, 817, top + 22),
                    label,
                    BODY,
                    15,
                    Font::Label,
                    DT_SINGLELINE,
                );
            }
            draw_text(
                dc,
                box_at(222, 148, 817, 176),
                self.linked
                    .build
                    .as_ref()
                    .map_or("No build connected", |build| build.name.as_str()),
                AMBER,
                17,
                Font::Label,
                DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            draw_text(
                dc,
                box_at(222, 245, 817, 272),
                QUESTS[self.quest_group].location,
                MUTED,
                14,
                Font::Body,
                DT_SINGLELINE,
            );
            draw_text(
                dc,
                box_at(222, 511, 817, 558),
                "The reminder appears when the game log reports the quest area. Leave the reason blank to use the reward’s default explanation.",
                MUTED,
                14,
                Font::Body,
                DT_WORDBREAK,
            );
        } else {
            draw_text(
                dc,
                box_at(222, 120, 817, 143),
                "Guide background",
                BODY,
                16,
                Font::Label,
                DT_SINGLELINE,
            );
            draw_text(
                dc,
                box_at(222, 201, 817, 224),
                "Dimmed background transparency",
                MUTED,
                14,
                Font::Body,
                DT_SINGLELINE,
            );
            draw_text(
                dc,
                box_at(222, 266, 817, 292),
                "Affects the background only. Guide text stays readable.",
                MUTED,
                14,
                Font::Body,
                DT_SINGLELINE,
            );
            fill(dc, box_at(222, 309, 817, 310), RULE);
            draw_text(
                dc,
                box_at(222, 372, 817, 396),
                "The guide hides when you minimize or close PoE 2.",
                MUTED,
                14,
                Font::Body,
                DT_SINGLELINE,
            );
            fill(dc, box_at(222, 402, 817, 588), RULE);
            fill(dc, box_at(223, 403, 816, 587), CONTENT);
            draw_text(
                dc,
                box_at(239, 411, 799, 434),
                "Tracking status",
                BODY,
                16,
                Font::Label,
                DT_SINGLELINE,
            );
            for (label, top) in [("Log", 465), ("Last zone", 491), ("Checklist", 515)] {
                draw_text(
                    dc,
                    box_at(240, top, 321, top + 20),
                    label,
                    MUTED,
                    14,
                    Font::Body,
                    DT_SINGLELINE,
                );
            }
            draw_text(
                dc,
                box_at(240, 553, 649, 578),
                "[  Previous page       ]  Next page",
                MUTED,
                14,
                Font::Body,
                DT_SINGLELINE,
            );
        }
    }

    fn draw_button(&self, item: &DRAWITEMSTRUCT) -> bool {
        let (title, selected) = match item.CtlID as u16 {
            REWARDS_NAV => ("Permanent Rewards", self.page == Section::Rewards),
            SETTINGS_NAV => ("Overlay Settings", self.page == Section::Overlay),
            BUILD_NAV => ("Build Guidance", self.page == Section::Build),
            QUEST_NAV => ("Quest Choices", self.page == Section::Choices),
            USE_CHARACTER => ("Use character", false),
            BROWSE_BUILD => ("Browse…", false),
            LINK_BUILD => ("Connect build", false),
            OPEN_POB => ("Use open PoB2 build", false),
            EXPORT_PLANNER => ("Add to Build Planner", false),
            CLEAR_BUILD => ("Disconnect build", false),
            SAVE_CHOICE => ("Save choice", false),
            PREVIEW_OVERLAY => ("Preview overlay", false),
            _ => return false,
        };
        let action = [
            USE_CHARACTER,
            BROWSE_BUILD,
            LINK_BUILD,
            CLEAR_BUILD,
            OPEN_POB,
            EXPORT_PLANNER,
            SAVE_CHOICE,
            PREVIEW_OVERLAY,
        ]
        .contains(&(item.CtlID as u16));
        let pressed = item.itemState & ODS_SELECTED != 0;
        let focused = item.itemState & ODS_FOCUS != 0;
        let disabled = item.itemState & ODS_DISABLED != 0;
        let background = if selected || pressed || focused {
            SELECTED
        } else {
            SIDE
        };
        fill(item.hDC, item.rcItem, background);
        if selected || focused {
            fill(
                item.hDC,
                box_at(
                    item.rcItem.left,
                    item.rcItem.top,
                    item.rcItem.left + 3,
                    item.rcItem.bottom,
                ),
                AMBER,
            );
        }
        let mut bounds = item.rcItem;
        if !action {
            bounds.left += 12;
        }
        let align = if action { DT_CENTER } else { DT_LEFT };
        let color = if disabled {
            MUTED
        } else if selected {
            AMBER
        } else {
            rgb(247, 248, 250)
        };
        draw_text(
            item.hDC,
            bounds,
            title,
            color,
            13,
            Font::Label,
            DT_VCENTER | DT_SINGLELINE | align,
        );
        true
    }

    fn read_observed(&mut self) -> bool {
        let Some(path) = self.prefs_path.as_ref() else {
            return false;
        };
        let Ok(progress) = storage::read::<Progress>(&path.with_file_name("progress.json")) else {
            return false;
        };
        let linked = Link::load(Some(&path.with_file_name("build-link.json")))
            .unwrap_or_else(|_| self.linked.clone());
        let character = linked
            .build
            .as_ref()
            .map_or("", |_| linked.character.as_str());
        self.checklist.sync_observed(
            progress.map_or_else(Default::default, |progress| progress.observed_rewards),
            character,
        )
    }

    fn update_observed(&mut self) {
        let previous_active = self.checklist.active_name().map(str::to_owned);
        if self.read_observed() {
            let entered = window_text(self.selector);
            let preserve = entered != previous_active.as_deref().unwrap_or("");
            self.reload_names(preserve.then_some(entered.as_str()));
            self.refresh(None);
        }
    }

    fn reload_names(&self, entered: Option<&str>) {
        unsafe { SendMessageW(self.selector, CB_RESETCONTENT, 0, 0) };
        for name in self.checklist.names() {
            combo_add(self.selector, name);
        }
        label(
            self.selector,
            entered
                .or_else(|| self.checklist.active_name())
                .unwrap_or(""),
        );
    }

    fn command(&mut self, id: u16, notification: u32, source: HWND) -> Option<()> {
        if notification == BN_CLICKED {
            let page = match id {
                REWARDS_NAV => Some(Section::Rewards),
                SETTINGS_NAV => Some(Section::Overlay),
                BUILD_NAV => Some(Section::Build),
                QUEST_NAV => Some(Section::Choices),
                _ => None,
            };
            if let Some(page) = page {
                self.navigate(page);
                return Some(());
            }
            if self.page == Section::Build {
                return self.configure_build(id);
            }
            if self.page == Section::Overlay && id == PREVIEW_OVERLAY {
                let result = std::env::current_exe()
                    .and_then(|path| std::process::Command::new(path).arg("--preview").spawn());
                if let Err(error) = result {
                    label(self.status, &format!("Could not open the preview. {error}"));
                }
                return Some(());
            }
            if self.page == Section::Choices && id == SAVE_CHOICE {
                self.quest_status = Some(match self.save_quest_choice() {
                    Ok(()) => "Choice saved for this build.".into(),
                    Err(error) => format!("Could not save the choice. {error}"),
                });
                self.refresh(None);
                return Some(());
            }
        }
        if self.page == Section::Build {
            return None;
        }
        if self.page == Section::Choices {
            if id == QUEST_PICK && notification == CBN_SELCHANGE {
                let index = unsafe { SendMessageW(source, CB_GETCURSEL, 0, 0) } as usize;
                QUESTS.get(index)?;
                self.quest_group = index;
                self.reload_quest_choices();
                self.refresh(None);
                unsafe { InvalidateRect(self.window, null(), 0) };
                return Some(());
            }
            return None;
        }
        if self.page == Section::Overlay {
            return self.update_setting(id, notification);
        }
        if id == USE_CHARACTER && notification == BN_CLICKED {
            let name = window_text(self.selector);
            match self.checklist.switch(&name) {
                Ok(()) => {
                    self.reload_names(None);
                    self.refresh(None);
                }
                Err(error) => self.refresh(Some(&error)),
            }
            return Some(());
        }
        if id == SECTION && notification == CBN_SELCHANGE {
            let selection = unsafe { SendMessageW(source, CB_GETCURSEL, 0, 0) } as usize;
            if selection < GROUPS.len() {
                self.group = selection;
                self.refresh(None);
            }
            return Some(());
        }
        let index = id.checked_sub(FIRST_ROW)? as usize;
        let reward = GROUPS[self.group].1.get(index)?;
        if notification != BN_CLICKED || source != self.rows[index] {
            return None;
        }
        let result = self.checklist.toggle(reward.id);
        self.refresh(result.as_ref().err());
        Some(())
    }

    fn refresh(&self, error: Option<&io::Error>) {
        let rewards_visible = self.page == Section::Rewards;
        for handle in self.reward_fields.into_iter().chain([self.header]) {
            set_visible(handle, rewards_visible);
        }
        for handle in self.settings_fields.into_iter().chain(self.tracking_fields) {
            set_visible(handle, self.page == Section::Overlay);
        }
        for handle in self.build_fields {
            set_visible(handle, self.page == Section::Build);
        }
        for handle in self.quest_fields {
            set_visible(handle, self.page == Section::Choices);
        }
        unsafe {
            EnableWindow(
                self.export_control,
                i32::from(!self.preview && self.linked.build.is_some()),
            );
            SendMessageW(
                self.beta_control,
                BM_SETCHECK,
                usize::from(self.preferences.screen_guidance_beta),
                0,
            );
        }
        let index = Backdrop::CHOICES
            .iter()
            .position(|(choice, _)| *choice == self.preferences.backdrop)
            .unwrap_or(0);
        unsafe {
            SendMessageW(self.settings_fields[0], CB_SETCURSEL, index, 0);
            SendMessageW(
                self.settings_fields[1],
                BM_SETCHECK,
                self.preferences.pin as usize,
                0,
            );
            let slider = self.settings_fields[2];
            if SendMessageW(slider, TBM_GETPOS, 0, 0) != isize::from(self.preferences.transparency)
            {
                SendMessageW(
                    slider,
                    TBM_SETPOS,
                    1,
                    self.preferences.transparency.min(100) as LPARAM,
                );
            }
            EnableWindow(
                slider,
                i32::from(self.preferences.backdrop == Backdrop::Dim),
            );
        }
        label(
            self.settings_fields[3],
            &format!("{}%", self.preferences.transparency.min(100)),
        );
        let rewards = GROUPS[self.group].1;
        let claimed = rewards
            .iter()
            .filter(|reward| self.checklist.checked(reward.id))
            .count();
        let active = self.checklist.active_name();
        let header = match active {
            Some(name) => format!(
                "Tracking {name}    •    {claimed}/{} claimed in this section",
                rewards.len()
            ),
            None => {
                "Enter a name or choose a saved character, then select Use character.".to_owned()
            }
        };
        label(self.header, &header);
        for (index, &row) in self.rows.iter().enumerate() {
            if let Some(reward) = rewards.get(index) {
                let observed = self.checklist.observed(reward.id);
                let marker = if observed { " • Detected" } else { "" };
                label(
                    row,
                    &format!("{}{}\r\n{}", reward.source, marker, reward.effect),
                );
                unsafe {
                    SendMessageW(
                        row,
                        BM_SETCHECK,
                        usize::from(self.checklist.checked(reward.id)),
                        0,
                    );
                    EnableWindow(row, i32::from(active.is_some() && !observed));
                    set_visible(row, rewards_visible);
                }
            } else {
                unsafe { ShowWindow(row, SW_HIDE) };
            }
        }
        let text = if self.page == Section::Build {
            self.build_status
                .clone()
                .unwrap_or_else(|| "Choose a .xml or .build file, or paste an export code.".into())
        } else if self.page == Section::Choices {
            self.quest_status
                .clone()
                .unwrap_or_else(|| "Choose a reward and save it for this build.".into())
        } else if let Some(error) = error {
            if error.kind() == io::ErrorKind::InvalidInput {
                error.to_string()
            } else {
                format!("Save failed. Last saved checklist retained. {error}")
            }
        } else if self.page == Section::Overlay {
            if self.preview {
                "Changes apply to this preview only."
            } else {
                "Overlay settings save as you change them."
            }
            .to_owned()
        } else if self.preview {
            "Preview only • Checks are discarded when you close this window.".to_owned()
        } else {
            "Recognized rewards are checked from the game log. You can check the rest by hand."
                .to_owned()
        };
        label(self.status, &text);
    }
}

impl Drop for Dialog {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.surface);
            DeleteObject(self.field);
        }
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    match message {
        WM_DESTROY => {
            let dialog = DIALOG.with(|slot| slot.borrow_mut().take());
            if dialog.is_some_and(|dialog| dialog.standalone) {
                unsafe { PostQuitMessage(0) };
            }
            return 0;
        }
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            let dc = unsafe { BeginPaint(window, &mut paint) };
            DIALOG.with(|slot| {
                if let Ok(slot) = slot.try_borrow()
                    && let Some(dialog) = slot.as_ref()
                {
                    dialog.paint(dc);
                }
            });
            unsafe { EndPaint(window, &paint) };
            return 0;
        }
        WM_ERASEBKGND => return 1,
        WM_TIMER if wp == REWARD_TIMER => {
            DIALOG.with(|slot| {
                if let Ok(mut slot) = slot.try_borrow_mut()
                    && let Some(dialog) = slot.as_mut()
                {
                    match dialog.page {
                        Section::Rewards => dialog.update_observed(),
                        Section::Overlay => {
                            dialog.update_observed();
                            dialog.request_tracking();
                        }
                        Section::Build | Section::Choices => {}
                    }
                }
            });
            return 0;
        }
        WM_DRAWITEM if lp != 0 => {
            let painted = DIALOG.with(|slot| {
                slot.try_borrow().ok().is_some_and(|slot| {
                    slot.as_ref().is_some_and(|dialog| {
                        dialog.draw_button(unsafe { &*(lp as *const DRAWITEMSTRUCT) })
                    })
                })
            });
            if painted {
                return 1;
            }
        }
        WM_ACTIVATE => {
            let order = if wp as u16 == WA_INACTIVE as u16 {
                HWND_NOTOPMOST
            } else {
                HWND_TOPMOST
            };
            unsafe {
                SetWindowPos(
                    window,
                    order,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                )
            };
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => {
            let field = message == WM_CTLCOLOREDIT || message == WM_CTLCOLORLISTBOX;
            let brush = DIALOG.with(|slot| {
                slot.try_borrow().ok().and_then(|state| {
                    state
                        .as_ref()
                        .map(|dialog| if field { dialog.field } else { dialog.surface })
                })
            });
            if let Some(brush) = brush {
                let dc = wp as HDC;
                unsafe {
                    SetTextColor(dc, BODY);
                    SetBkColor(dc, if field { FIELD } else { CONTENT });
                }
                return brush as LRESULT;
            }
        }
        WM_HSCROLL => {
            let handled = DIALOG.with(|slot| {
                slot.try_borrow_mut().ok().is_some_and(|mut dialog| {
                    dialog
                        .as_mut()
                        .is_some_and(|dialog| dialog.slide(lp as HWND))
                })
            });
            if handled {
                return 0;
            }
        }
        WM_COPYDATA if lp != 0 => {
            let data = unsafe { &*(lp as *const COPYDATASTRUCT) };
            if data.dwData == TRACKING_RESPONSE {
                let overlay = unsafe { FindWindowW(w!("CampaignOverlay"), null()) };
                if overlay.is_null()
                    || wp != overlay as usize
                    || !(1..=128 * 1024).contains(&data.cbData)
                    || data.lpData.is_null()
                {
                    return 0;
                }
                let bytes = unsafe {
                    std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize)
                };
                if let Ok(tracking) = serde_json::from_slice::<TrackingStatus>(bytes) {
                    return isize::from(DIALOG.with(|slot| {
                        slot.try_borrow().ok().is_some_and(|slot| {
                            slot.as_ref()
                                .filter(|dialog| dialog.page == Section::Overlay)
                                .is_some_and(|dialog| {
                                    dialog.update_tracking(Some(&tracking));
                                    true
                                })
                        })
                    }));
                }
                return 0;
            }
            let group = data
                .dwData
                .checked_sub(FILTER_REWARDS)
                .filter(|&group| group < GROUPS.len());
            if let Some(group) = group
                && (1..=160).contains(&data.cbData)
                && !data.lpData.is_null()
            {
                let bytes = unsafe {
                    std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize)
                };
                if let Ok(character) = std::str::from_utf8(bytes) {
                    return isize::from(DIALOG.with(|slot| {
                        slot.try_borrow_mut().ok().is_some_and(|mut slot| {
                            slot.as_mut().is_some_and(|dialog| {
                                dialog.show_filtered(group, character).is_ok()
                            })
                        })
                    }));
                }
            }
            return 0;
        }
        REVEAL_PAGE => {
            DIALOG.with(|slot| {
                if let Ok(mut slot) = slot.try_borrow_mut()
                    && let Some(dialog) = slot.as_mut()
                {
                    dialog.navigate(match wp {
                        0 => Section::Rewards,
                        2 => Section::Build,
                        3 => Section::Choices,
                        _ => Section::Overlay,
                    });
                }
            });
            return 0;
        }
        WM_SETFOCUS => {
            let selector = DIALOG.with(|slot| {
                slot.try_borrow()
                    .ok()
                    .and_then(|slot| slot.as_ref().map(Dialog::focus_field))
            });
            if let Some(selector) = selector {
                unsafe { SetFocus(selector) };
                return 0;
            }
        }
        WM_COMMAND => {
            let id = wp as u16;
            let notification = ((wp >> 16) as u16) as u32;
            if id == IDCANCEL as u16 {
                unsafe { DestroyWindow(window) };
                return 0;
            }
            let handled = DIALOG.with(|slot| {
                let mut slot = slot.try_borrow_mut().ok()?;
                slot.as_mut()?.command(id, notification, lp as HWND)
            });
            if handled.is_some() {
                return 0;
            }
        }
        _ => {}
    }
    unsafe { DefWindowProcW(window, message, wp, lp) }
}

fn browse_build(owner: HWND) -> Option<PathBuf> {
    let filter = wide("PoE 2 builds\0*.xml;*.build\0All files\0*.*\0");
    let mut selected = vec![0u16; 32768];
    let mut options = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: selected.as_mut_ptr(),
        nMaxFile: selected.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut options) } == 0 {
        return None;
    }
    let end = selected.iter().position(|&ch| ch == 0)?;
    Some(PathBuf::from(String::from_utf16_lossy(&selected[..end])))
}

fn control(
    parent: HWND,
    class: *const u16,
    value: &str,
    bounds: (i32, i32, i32, i32),
    id: u16,
    style: u32,
) -> io::Result<HWND> {
    let text = wide(value);
    let (x, y, width, height) = bounds;
    unsafe {
        let hwnd = CreateWindowExW(
            0,
            class,
            text.as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            width,
            height,
            parent,
            id as usize as HMENU,
            GetModuleHandleW(null()),
            null(),
        );
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }
        if id != 0 {
            SetWindowTheme(hwnd, w!(""), w!(""));
        }
        SendMessageW(
            hwnd,
            WM_SETFONT,
            GetStockObject(DEFAULT_GUI_FONT) as WPARAM,
            0,
        );
        Ok(hwnd)
    }
}

fn set_visible(hwnd: HWND, visible: bool) {
    unsafe { ShowWindow(hwnd, if visible { SW_SHOWNA } else { SW_HIDE }) };
}

fn combo_add(combo: HWND, value: &str) {
    let value = wide(value);
    unsafe { SendMessageW(combo, CB_ADDSTRING, 0, value.as_ptr() as LPARAM) };
}

fn label(hwnd: HWND, value: &str) {
    let value = wide(value);
    unsafe { SetWindowTextW(hwnd, value.as_ptr()) };
}

fn window_text(hwnd: HWND) -> String {
    unsafe {
        let length = GetWindowTextLengthW(hwnd);
        let mut text = vec![0u16; length as usize + 1];
        let length = GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32);
        String::from_utf16_lossy(&text[..length as usize])
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn checklist_controls_restore_each_characters_checks_after_reopening() -> io::Result<()> {
        const PATH_ENV: &str = "CAMPAIGN_REWARDS_TEST_PATH";
        const PHASE_ENV: &str = "CAMPAIGN_REWARDS_TEST_PHASE";
        if let (Some(path), Ok(phase)) = (std::env::var_os(PATH_ENV), std::env::var(PHASE_ENV)) {
            return exercise_restarted_window(PathBuf::from(path), &phase);
        }

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rewards-window-{stamp}"));
        fs::create_dir(&dir)?;
        let path = dir.join("rewards.json");
        for phase in ["first", "restore", "confirm"] {
            let result = std::process::Command::new(std::env::current_exe()?)
                .args(["--exact", "rewards_window::tests::checklist_controls_restore_each_characters_checks_after_reopening"])
                .env(PATH_ENV, &path)
                .env(PHASE_ENV, phase)
                .output()?;
            assert!(
                result.status.success()
                    && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
                "phase {phase} failed\n{}\n{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
        }
        fs::remove_file(path.with_extension("lock"))?;
        fs::remove_file(path.with_file_name("overlay-settings.json"))?;
        fs::remove_file(path.with_file_name("progress.json"))?;
        fs::remove_file(path.with_file_name("build-link.json"))?;
        fs::remove_file(path.with_file_name("quest-choices.json"))?;
        fs::remove_file(path)?;
        fs::remove_dir(dir)
    }

    fn exercise_restarted_window(path: PathBuf, phase: &str) -> io::Result<()> {
        // Three fresh test processes drive the real command handlers in hidden windows.
        let open_window = || {
            open(
                Some(path.clone()),
                false,
                0,
                false,
                Section::Rewards,
                PathBuf::new(),
                None,
            )?
            .ok_or_else(|| io::Error::other("Checklist window is already open"))
        };
        struct TestWindow(HWND);
        impl Drop for TestWindow {
            fn drop(&mut self) {
                unsafe { DestroyWindow(self.0) };
            }
        }
        impl TestWindow {
            fn item(&self, id: u16) -> HWND {
                let control = unsafe { GetDlgItem(self.0, i32::from(id)) };
                assert!(!control.is_null(), "missing control {id}");
                control
            }

            fn click(&self, id: u16) {
                let control = self.item(id);
                let command = usize::from(id) | ((BN_CLICKED as usize) << 16);
                unsafe { SendMessageW(self.0, WM_COMMAND, command, control as LPARAM) };
            }

            fn choose(&self, name: &str) {
                label(self.item(CHARACTER), name);
                self.click(USE_CHARACTER);
            }

            fn checked(&self, row: u16) -> bool {
                unsafe { SendMessageW(self.item(FIRST_ROW + row), BM_GETCHECK, 0, 0) != 0 }
            }
        }

        let prefs = path.with_file_name("overlay-settings.json");
        let window = TestWindow(open_window()?);
        match phase {
            "first" => {
                window.click(SETTINGS_NAV);
                window.click(PIN);
                assert!(!Preferences::load(Some(&prefs))?.pin);
                unsafe {
                    let dropdown = window.item(BACKDROP);
                    SendMessageW(dropdown, CB_SETCURSEL, 1, 0);
                    SendMessageW(
                        window.0,
                        WM_COMMAND,
                        usize::from(BACKDROP) | ((CBN_SELCHANGE as usize) << 16),
                        dropdown as LPARAM,
                    );
                    let slider = window.item(OPACITY);
                    SendMessageW(slider, TBM_SETPOS, 1, 69);
                    SendMessageW(window.0, WM_HSCROLL, 0, slider as LPARAM);
                    SendMessageW(window.0, REVEAL_PAGE, 0, 0);
                }
                assert!(Preferences::load(Some(&prefs))?.backdrop == Backdrop::Dim);
                window.choose("Test_Ranger");
                window.click(FIRST_ROW);
                assert!(window.checked(0));
                window.choose("Test_Monk");
                assert!(!window.checked(0));
                window.click(FIRST_ROW + 1);
                assert!(window.checked(1));
                let guide = crate::guide::Guide::load(None).expect("bundled guide loads");
                let mut progress = crate::guide::Tracker::new(guide, None).progress();
                assert!(progress.observed_rewards.record(
                    "Test_Monk",
                    "+30 to [Spirit|Spirit].",
                    Some("G1_12")
                ));
                storage::write(&path.with_file_name("progress.json"), &progress)?;
                assert!(!window.checked(2));
                unsafe { SendMessageW(window.0, WM_TIMER, REWARD_TIMER, 0) };
                assert!(window.checked(2));
                assert!(window_text(window.item(FIRST_ROW + 2)).contains("Detected"));
                let build = Build {
                    name: "Fixture route".into(),
                    skills: Vec::new(),
                    planner: serde_json::json!({"nodes": [42]}),
                    tree_version: None,
                };
                Link {
                    build: Some(build),
                    ..Link::default()
                }
                .save(Some(&path.with_file_name("build-link.json")))?;
                window.click(QUEST_NAV);
                unsafe { SendMessageW(window.item(REWARD_PICK), CB_SETCURSEL, 1, 0) };
                label(window.item(CHOICE_REASON), "Fixture charm uptime");
                window.click(SAVE_CHOICE);
            }
            "restore" => {
                assert!(!Preferences::load(Some(&prefs))?.pin);
                assert!(Preferences::load(Some(&prefs))?.backdrop == Backdrop::Dim);
                assert_eq!(Preferences::load(Some(&prefs))?.transparency, 69);
                window.click(QUEST_NAV);
                assert_eq!(
                    unsafe { SendMessageW(window.item(REWARD_PICK), CB_GETCURSEL, 0, 0) },
                    1
                );
                assert_eq!(
                    window_text(window.item(CHOICE_REASON)),
                    "Fixture charm uptime"
                );
                window.click(SETTINGS_NAV);
                DIALOG.with(|slot| {
                    let slot = slot.borrow();
                    let dialog = slot.as_ref().unwrap();
                    dialog.update_tracking(Some(&TrackingStatus {
                        state: Status::Waiting,
                        log: Some(r"W:\Fixture Steam\logs\Client.txt".into()),
                        zone: Some("The Grelwood".into()),
                    }));
                    assert_eq!(
                        window_text(window.item(TRACKING_LOG)),
                        r"W:\Fixture Steam\logs\Client.txt"
                    );
                    assert_eq!(window_text(dialog.tracking_fields[2]), "The Grelwood");
                    assert_eq!(window_text(dialog.tracking_fields[3]), "Test_Monk");
                });
                window.click(REWARDS_NAV);
                assert_eq!(window_text(window.item(CHARACTER)), "Test_Monk");
                assert!(!window.checked(0));
                assert!(window.checked(1));
                assert!(window.checked(2));
                let filter = "Test_Ranger";
                let data = COPYDATASTRUCT {
                    dwData: FILTER_REWARDS + 1,
                    cbData: filter.len() as u32,
                    lpData: filter.as_ptr().cast_mut().cast(),
                };
                unsafe {
                    assert_eq!(
                        SendMessageW(
                            window.0,
                            WM_COPYDATA,
                            0,
                            (&data as *const COPYDATASTRUCT) as LPARAM
                        ),
                        1
                    );
                    assert_eq!(SendMessageW(window.item(SECTION), CB_GETCURSEL, 0, 0), 1);
                }
                assert_eq!(window_text(window.item(CHARACTER)), filter);
                assert_eq!(
                    crate::rewards::selected_character(&path)?
                        .unwrap()
                        .character,
                    "Test_Monk"
                );
                unsafe {
                    let section = window.item(SECTION);
                    SendMessageW(section, CB_SETCURSEL, 0, 0);
                    SendMessageW(
                        window.0,
                        WM_COMMAND,
                        usize::from(SECTION) | ((CBN_SELCHANGE as usize) << 16),
                        section as LPARAM,
                    );
                }
                window.choose("Test_Ranger");
                assert!(window.checked(0));
                assert!(!window.checked(1));
                assert!(!window.checked(2));
                window.click(FIRST_ROW);
            }
            "confirm" => {
                assert_eq!(window_text(window.item(CHARACTER)), "Test_Ranger");
                assert!(!window.checked(0));
                window.choose("Test_Monk");
                assert!(window.checked(1));
                drop(window);

                let mut observed = Observations::default();
                observed.record(
                    "Preview_Ranger",
                    crate::reward_log::BEIRA_EFFECT,
                    Some("G1_2"),
                );
                let preview = TestWindow(
                    open(
                        None,
                        false,
                        0,
                        false,
                        Section::Rewards,
                        PathBuf::new(),
                        Some(("Preview_Ranger", &observed)),
                    )?
                    .expect("preview checklist opened"),
                );
                assert_eq!(window_text(preview.item(CHARACTER)), "Preview_Ranger");
                assert!(preview.checked(0));
                assert_eq!(preview_unconfirmed(&observed, "Preview_Ranger", 0), Some(4));
                preview.click(FIRST_ROW + 1);
                assert_eq!(preview_unconfirmed(&observed, "Preview_Ranger", 0), Some(3));
            }
            _ => panic!("unknown phase {phase}"),
        }
        Ok(())
    }
}
