use std::{
    cell::RefCell,
    io,
    path::PathBuf,
    ptr::{null, null_mut},
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

use windows_sys::{
    Win32::{
        Foundation::{
            COLORREF, CloseHandle, FILETIME, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
        },
        Graphics::Gdi::*,
        System::{
            Com::CoTaskMemFree,
            DataExchange::COPYDATASTRUCT,
            LibraryLoader::GetModuleHandleW,
            SystemInformation::GetTickCount,
            Threading::{
                GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
                QueryFullProcessImageNameW,
            },
        },
        UI::{
            Input::{
                GetRawInputData, HRAWINPUT,
                KeyboardAndMouse::{
                    GetAsyncKeyState, GetCapture, GetLastInputInfo, LASTINPUTINFO, ReleaseCapture,
                    SetCapture, VK_CONTROL, VK_ESCAPE, VK_LBUTTON, VK_MENU, VK_OEM_4, VK_OEM_6,
                    VK_SHIFT,
                },
                RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT, RIDEV_INPUTSINK, RIDEV_REMOVE,
                RIM_TYPEKEYBOARD, RIM_TYPEMOUSE, RegisterRawInputDevices,
            },
            Shell::{FOLDERID_Documents, SHGetKnownFolderPath},
            WindowsAndMessaging::*,
        },
    },
    w,
};

use crate::{
    build::Link,
    build_screen::{self, Bounds, Equipped, Hint, Panel, Scan},
    campaign_edition::{Selection as CampaignSelection, paired_file, profile_sidecar},
    campaign_pace::{self, Session as PaceSession},
    campaign_timer::{
        self, Book as TimerBook, Context as TimerContext, Owner as TimerOwner,
        Sample as TimerSample,
    },
    client_log::{
        Area, ClientLog, Event, Update,
        history::{HistoryStatus, RewardHistory},
    },
    guide::{Resume, Tracker},
    log_setup::{self, EventKind, GameDisplay, Status, StatusWindow, TrackingStatus},
    passive::PassivePath,
    preferences::{BracketKeys, HudAnchor, Preferences},
    quest_choices::{self, QuestPlans, Reminder},
    rewards, rewards_window, show_rewards_error, storage,
    tool_hub::{self, Pin},
    town_errands::{CONFIRM_MESSAGE, Confirmation, Visit},
};

const WIDTH: i32 = 528;
const PIN_HEIGHT: i32 = 27;
const MAX_HEIGHT: i32 = 660 + PIN_HEIGHT;
const HEADER_HEIGHT: i32 = 37;
const HOVER_DELAY: Duration = Duration::from_millis(350);
const RESUME_TIME: Duration = Duration::from_secs(12);
const LOCK_NOTICE_TIME: Duration = Duration::from_secs(10);
const LOCK_NOTICE: &str =
    "HUD locked · Click the padlock to unlock · Or open Settings › Overlay & Tracking";
const PREVIEW_LOCK_NOTICE: &str = "Locked preview · Click the padlock to unlock · Esc closes";
const PREVIOUS: RECT = box_at(108, 6, 132, 31);
const NEXT: RECT = box_at(133, 6, 157, 31);
const SETTINGS: RECT = box_at(378, 6, 404, 31);
const FOLLOW: RECT = box_at(407, 6, 433, 31);
const INFO: RECT = box_at(436, 6, 462, 31);
/// The padlock glyph. While the live HUD is locked this is also the only rectangle that takes
/// the pointer: a dedicated `CampaignOverlayLock` window covers exactly these 25 × 25 HUD
/// pixels, and every other HUD window carries `WS_EX_TRANSPARENT`.
const LOCK: RECT = box_at(464, 6, 489, 31);
const CLOSE: RECT = box_at(492, 6, 516, 31);
const LOG_TIMER: usize = 1;
const WINDOW_TIMER: usize = 2;
const MASK: COLORREF = rgb(1, 2, 3);
const TEXT: COLORREF = rgb(247, 244, 240);
const MUTED: COLORREF = rgb(184, 187, 190);
const DONE: COLORREF = rgb(150, 151, 154);
const ACCENT: COLORREF = rgb(240, 186, 106);

thread_local! {
    static OVERLAY: RefCell<Option<Overlay>> = const { RefCell::new(None) };
}

struct PendingScan {
    receiver: Receiver<io::Result<Scan>>,
    bounds: Bounds,
    passive_only: bool,
    generation: u32,
    started: Instant,
    character: Option<String>,
    identified: bool,
}

struct ScanEvidence {
    started: Instant,
    character: Option<String>,
    identified: bool,
    panel: Option<Panel>,
    recommendation: bool,
    equipment_seen: Option<Instant>,
    imported_at: Option<SystemTime>,
}

#[derive(Default)]
struct Guidance {
    link: Link,
    reward_profile: Option<String>,
    logged_character: Option<String>,
    passive_path: Option<Arc<PassivePath>>,
    equipped: Option<Equipped>,
    equipped_at: Option<Instant>,
    hint: Option<Hint>,
    evidence: Option<ScanEvidence>,
    pending: Option<PendingScan>,
    highlight: HWND,
    key_held: bool,
    click_held: bool,
    due: Option<Instant>,
    viewport: Option<Bounds>,
    generation: u32,
}

#[derive(Debug, PartialEq, Eq)]
struct RewardReview {
    group: usize,
    character: String,
    count: usize,
}

struct ResumeNotice {
    details: Resume,
    expires: Option<Instant>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HoverTarget {
    Objective(usize),
    Build,
    Review,
    Pin,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Reveal {
    Hint(usize),
    Page,
}

fn guide_row_text<'a>(
    tracker: &Tracker,
    objective: &crate::guide::VisibleObjective<'a>,
    masked: bool,
    reveal: Option<Reveal>,
) -> &'a str {
    if masked && reveal != Some(Reveal::Hint(objective.index)) {
        tracker.spoiler_hint(objective.index)
    } else {
        objective.text
    }
}

/// Whether an objective already names its destination zone, so a separate
/// "Destination ·" row would only repeat it. A leading "The" is optional in the
/// objective text, and the name must stand as whole words.
fn objective_names_zone(objective: &str, zone: &str) -> bool {
    let zone = zone.trim_start();
    let core = zone
        .get(..4)
        .filter(|prefix| prefix.eq_ignore_ascii_case("the "))
        .map_or(zone, |_| &zone[4..])
        .trim();
    if core.is_empty() {
        return false;
    }
    let text = objective.to_lowercase();
    let core = core.to_lowercase();
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    text.match_indices(&core).any(|(start, found)| {
        !word(text[..start].chars().next_back())
            && !word(text[start + found.len()..].chars().next())
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum LandmarkMode {
    Cue,
    Recovery,
}

#[derive(Default)]
struct OverlayDetails {
    resume: Option<ResumeNotice>,
    review: Option<RewardReview>,
    resume_rect: Option<RECT>,
    review_rect: Option<RECT>,
    detour_rect: Option<RECT>,
    town_rect: Option<RECT>,
    hint_rect: Option<RECT>,
    hover: Option<(HoverTarget, Instant)>,
    next_hover_refresh: Option<Instant>,
    explanation: Option<String>,
    reveal: Option<(usize, String, Reveal)>,
    spoiler_rect: Option<RECT>,
    landmark_rect: Option<RECT>,
    landmark: Option<(String, LandmarkMode)>,
    boss_prep_rect: Option<RECT>,
    ascendancy_rect: Option<RECT>,
    open_boss_prep: Option<String>,
    /// Shown once after the player locks the HUD, so the unlock path is known before the
    /// HUD stops answering the pointer.
    lock_notice: Option<Instant>,
}

struct Overlay {
    tracker: Tracker,
    guide_updates: Option<crate::guide_update::Watch>,
    guidance: Guidance,
    header_window: HWND,
    task_window: HWND,
    pin_window: HWND,
    /// The nonactivating padlock target shown while the live HUD or preview is locked.
    lock_window: HWND,
    /// A left press began on the padlock target, so its release may unlock once.
    lock_press: bool,
    pin: Option<Pin>,
    body_end: i32,
    status_window: Option<StatusWindow>,
    log: ClientLog,
    last_detected_zone: Option<Area>,
    pace: PaceSession,
    timer_line: Option<String>,
    reminders: Vec<Reminder>,
    next_log_detection: Instant,
    reward_history: Option<RewardHistory>,
    history_status: Option<HistoryStatus>,
    reward_selection: Option<rewards::Selection>,
    state_path: Option<PathBuf>,
    preview: bool,
    log_error: Option<io::ErrorKind>,
    last_log_event: EventKind,
    game_session: Option<(HWND, Option<SystemTime>)>,
    save_failed: bool,
    prefs: Preferences,
    keys: BracketKeys,
    raw_brackets: bool,
    anchor: Option<(i32, i32)>,
    moving: bool,
    hover: bool,
    cursor: Option<usize>,
    rows: Vec<(usize, RECT)>,
    details: OverlayDetails,
    header_height: i32,
    action_end: i32,
    height: i32,
    dirty: bool,
}

pub fn show_error(error: &str) {
    let error = wide(error);
    unsafe {
        MessageBoxW(
            null_mut(),
            error.as_ptr(),
            w!("Campaign Overlay"),
            MB_OK | MB_ICONERROR,
        )
    };
}

pub fn active_progress_review(preview: bool) -> Option<String> {
    OVERLAY.with(|state| {
        let state = state.try_borrow().ok()?;
        let overlay = state
            .as_ref()
            .filter(|overlay| overlay.preview == preview)?;
        Some(overlay.tracker.progress_review())
    })
}

pub fn active_character(preview: bool) -> Option<String> {
    OVERLAY.with(|state| {
        let state = state.try_borrow().ok()?;
        let overlay = state
            .as_ref()
            .filter(|overlay| overlay.preview == preview)?;
        overlay.tracker.logged_character().map(ToOwned::to_owned)
    })
}

pub fn send_tool_pin(preview: bool, sender: HWND, pin: Option<&Pin>) -> io::Result<()> {
    let class = if preview {
        w!("CampaignOverlayPreview")
    } else {
        w!("CampaignOverlay")
    };
    let target = unsafe { FindWindowW(class, null()) };
    if target.is_null() {
        return Err(io::Error::other(
            "Open the campaign HUD to pin or clear a result.",
        ));
    }
    let bytes = serde_json::to_vec(&pin)?;
    let data = COPYDATASTRUCT {
        dwData: tool_hub::PIN_MESSAGE,
        cbData: bytes.len() as u32,
        lpData: bytes.as_ptr().cast_mut().cast(),
    };
    let mut accepted = 0;
    let delivered = unsafe {
        SendMessageTimeoutW(
            target,
            WM_COPYDATA,
            sender as WPARAM,
            &data as *const _ as LPARAM,
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            400,
            &mut accepted,
        )
    };
    if delivered == 0 || accepted == 0 {
        return Err(io::Error::other(
            "The campaign HUD did not accept the pin. Try again.",
        ));
    }
    Ok(())
}

pub fn send_manual_level(sender: HWND, level: Option<&campaign_pace::Level>) -> io::Result<()> {
    let target = unsafe { FindWindowW(w!("CampaignOverlay"), null()) };
    if target.is_null() {
        return Err(io::Error::other(
            "Open the campaign overlay while playing to enter a manual level.",
        ));
    }
    let bytes = serde_json::to_vec(&level)?;
    let data = COPYDATASTRUCT {
        dwData: campaign_pace::MANUAL_MESSAGE,
        cbData: bytes.len() as u32,
        lpData: bytes.as_ptr().cast_mut().cast(),
    };
    let mut accepted = 0;
    let delivered = unsafe {
        SendMessageTimeoutW(
            target,
            WM_COPYDATA,
            sender as WPARAM,
            &data as *const _ as LPARAM,
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            400,
            &mut accepted,
        )
    };
    match (delivered != 0, accepted) {
        (true, 1) => Ok(()),
        (true, 2) => Err(io::Error::other(
            "Use the current character's name shown by tracking.",
        )),
        _ => Err(io::Error::other(
            "Start PoE 2 and wait for active log tracking, then try again.",
        )),
    }
}

pub fn focus_existing(preview: bool) -> bool {
    let class = if preview {
        w!("CampaignOverlayPreview")
    } else {
        w!("CampaignOverlay")
    };
    unsafe {
        let existing = FindWindowW(class, null());
        if existing.is_null() {
            return false;
        }
        if preview {
            ShowWindow(existing, SW_RESTORE);
            SetForegroundWindow(existing);
            return true;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(existing, &mut pid);
        if pid != 0 {
            AllowSetForegroundWindow(pid);
        }
        PostMessageW(existing, SHOW_TRACKING_HELP, 0, 0);
    }
    true
}

pub fn open_preview() -> io::Result<()> {
    std::process::Command::new(std::env::current_exe()?)
        .arg("--preview")
        .spawn()?;
    Ok(())
}

const PLACE_PREVIEW: u32 = WM_APP + 7;
const SHOW_TRACKING_HELP: u32 = WM_APP + 8;

pub const HUD_HEADER_CLEARANCE: i32 = 90;
/// Gap between a top-left HUD and the game window's edges.
const HUD_EDGE_MARGIN: i32 = 24;
/// PoE 2 centers its boss bar (with frame ornaments) across about 0.37 × game height on
/// each side of center, and the bar, boss status icons and the targeted monster bar end
/// about 0.17 × game height below the top. Measured on 2560 × 1440 Beira and Clearfell
/// captures; PoE 2 scales this UI with game height.
const COMBAT_BAND_HALF_WIDTH_PER_MILLE: i32 = 370;
const COMBAT_BAND_DEPTH_PER_MILLE: i32 = 170;

/// The game-window point the saved `position_offset` is measured from.
///
/// `TopCenter` is the historical default. `TopLeft` sits in the corner when the HUD fits
/// left of the centered boss and monster bars. In a game window too narrow for that, it
/// starts below those bars instead, still at the left edge. The result depends only on the
/// game window size, so the HUD never moves on its own during a fight.
fn hud_anchor(anchor: HudAnchor, game: RECT) -> (i32, i32) {
    let width = game.right - game.left;
    let height = game.bottom - game.top;
    match anchor {
        HudAnchor::TopCenter => (game.left + ((width - WIDTH) / 2).max(0), game.top),
        HudAnchor::TopLeft => {
            let left = game.left + HUD_EDGE_MARGIN;
            let band_left =
                game.left + width / 2 - height * COMBAT_BAND_HALF_WIDTH_PER_MILLE / 1000;
            let top = if left + WIDTH <= band_left {
                game.top + HUD_EDGE_MARGIN
            } else {
                game.top + height * COMBAT_BAND_DEPTH_PER_MILLE / 1000
            };
            (left, top)
        }
    }
}

/// Final HUD origin: the anchor plus the player's saved offset, kept inside the game.
fn hud_origin(anchor: HudAnchor, offset: (i32, i32), game: RECT, height: i32) -> (i32, i32) {
    let (left, top) = hud_anchor(anchor, game);
    (
        left.saturating_add(offset.0)
            .clamp(game.left, (game.right - WIDTH).max(game.left)),
        top.saturating_add(offset.1)
            .clamp(game.top, (game.bottom - height).max(game.top)),
    )
}

pub fn place_preview(anchor: HudAnchor, offset_y: i32) -> bool {
    unsafe {
        let window = FindWindowW(w!("CampaignOverlayPreview"), null());
        !window.is_null()
            && PostMessageW(
                window,
                PLACE_PREVIEW,
                usize::from(anchor == HudAnchor::TopLeft),
                offset_y as isize,
            ) != 0
    }
}

pub fn run(
    preview: bool,
    state_path: Option<PathBuf>,
    log: ClientLog,
    mut tracker: Tracker,
    campaign: Option<CampaignSelection>,
    use_guide_updates: bool,
) -> io::Result<()> {
    if focus_existing(preview) {
        return Ok(());
    }
    let prefs_path = state_path
        .as_ref()
        .map(|path| profile_sidecar(path, "overlay-settings"));
    let prefs = Preferences::load(prefs_path.as_deref()).unwrap_or_default();
    let reward_selection = state_path.as_ref().and_then(|path| {
        rewards::selected_character(&paired_file(path, "rewards"))
            .ok()
            .flatten()
    });
    let preview_source = preview
        .then(crate::route_preferences::preview_source)
        .flatten();
    let profile = campaign
        .as_ref()
        .map(|value| value.character.clone())
        .filter(|character| !character.is_empty())
        .or_else(|| {
            reward_selection
                .as_ref()
                .map(|selection| selection.character.clone())
        })
        .or_else(|| {
            preview_source
                .as_ref()
                .map(|(_, character)| character.clone())
                .filter(|name| !name.is_empty())
        });
    tracker.select_profile(profile.clone());
    tracker.set_league(campaign.as_ref().map_or("", |selection| &selection.league));
    let route_path = state_path
        .as_deref()
        .or_else(|| preview_source.as_ref().map(|(path, _)| path.as_path()));
    if let Ok(profiles) = crate::route_preferences::Profiles::load(route_path) {
        tracker.sync_route_profiles(profiles);
    }
    let (reward_history, history_status) = start_reward_history(
        &log.path,
        state_path.as_deref(),
        preview || tracker.live_log(),
    );
    let guide_updates = state_path
        .as_deref()
        .and_then(std::path::Path::parent)
        .filter(|_| use_guide_updates && !preview)
        .map(|root| {
            crate::guide_update::Watch::new(
                root,
                campaign
                    .as_ref()
                    .map(|item| item.edition)
                    .unwrap_or_default(),
            )
        });
    OVERLAY.with(|state| {
        state.replace(Some(Overlay {
            tracker,
            guide_updates,
            guidance: Guidance {
                reward_profile: profile,
                ..Guidance::default()
            },
            header_window: null_mut(),
            task_window: null_mut(),
            pin_window: null_mut(),
            lock_window: null_mut(),
            lock_press: false,
            pin: None,
            body_end: HEADER_HEIGHT,
            status_window: None,
            log,
            last_detected_zone: None,
            pace: PaceSession::default(),
            timer_line: None,
            reminders: Vec::new(),
            next_log_detection: Instant::now(),
            reward_history,
            history_status,
            reward_selection,
            state_path,
            preview,
            log_error: None,
            last_log_event: EventKind::None,
            game_session: None,
            save_failed: false,
            prefs,
            keys: BracketKeys::default(),
            raw_brackets: false,
            anchor: None,
            moving: false,
            hover: false,
            cursor: None,
            rows: Vec::new(),
            details: OverlayDetails::default(),
            header_height: HEADER_HEIGHT,
            action_end: HEADER_HEIGHT,
            height: HEADER_HEIGHT,
            dirty: true,
        }))
    });

    let class = if preview {
        w!("CampaignOverlayPreview")
    } else {
        w!("CampaignOverlay")
    };
    unsafe {
        let module = GetModuleHandleW(null());
        let wndclass = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: module,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class,
            ..Default::default()
        };
        if RegisterClassW(&wndclass) == 0 {
            return Err(io::Error::last_os_error());
        }
        let locked = OVERLAY.with(|state| {
            state
                .borrow()
                .as_ref()
                .is_some_and(|app| app.tracker.tasks_locked)
        });
        let title = if preview {
            w!("Campaign Overlay Preview")
        } else {
            w!("Campaign Overlay")
        };
        let (x, y) = if preview {
            preview_position(GetForegroundWindow())
        } else {
            (96, 120)
        };
        let tasks_class = w!("CampaignOverlayTasks");
        let tasks_wndclass = WNDCLASSW {
            lpfnWndProc: Some(task_window_proc),
            lpszClassName: tasks_class,
            ..wndclass
        };
        if RegisterClassW(&tasks_wndclass) == 0 {
            return Err(io::Error::last_os_error());
        }
        let [window, tasks, lock_target] =
            create_hud_windows([class, tasks_class], title, preview, locked, (x, y))?;
        OVERLAY.with(|state| {
            if let Some(app) = state.borrow_mut().as_mut() {
                app.header_window = window;
                app.task_window = tasks;
                app.lock_window = lock_target;
                if !preview {
                    app.raw_brackets = register_overlay_input(window, 6, true);
                    app.keys
                        .update(Some([key_down(VK_OEM_4), key_down(VK_OEM_6)]));
                    if prefs.screen_guidance_beta {
                        register_overlay_input(window, 2, true);
                    }
                    let mut status = StatusWindow::create(window)?;
                    status.refresh_logs(&app.log.path);
                    app.status_window = Some(status);
                    if app.tracker.upgraded {
                        app.persist();
                    }
                    app.poll_log(window);
                    app.poll_window(window);
                }
                app.render(window)?;
            }
            Ok::<(), io::Error>(())
        })?;
        if SetTimer(window, LOG_TIMER, 350, None) == 0
            || SetTimer(window, WINDOW_TIMER, 24, None) == 0
        {
            return Err(io::Error::last_os_error());
        }
        if preview {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_SHOWWINDOW;
            SetWindowPos(window, null_mut(), 0, 0, 0, 0, flags);
            SetWindowPos(tasks, null_mut(), 0, 0, 0, 0, flags | SWP_NOACTIVATE);
            SetForegroundWindow(window);
        }
        if !preview {
            let path = OVERLAY.with(|state| {
                state
                    .borrow()
                    .as_ref()
                    .and_then(|app| app.state_path.as_ref())
                    .map(|path| path.with_file_name("craft-check.json"))
            });
            if let Some(path) = path
                && let Err(error) = crate::craft_window::start(path)
            {
                show_error(&format!("Smart Rolling could not start. {error}"));
            }
        }
        let mut message = MSG::default();
        loop {
            match GetMessageW(&mut message, null_mut(), 0, 0) {
                -1 => {
                    let error = io::Error::last_os_error();
                    crate::craft_window::stop();
                    return Err(error);
                }
                0 => break,
                _ if rewards_window::route_message(&message) || readiness_message(&message) => {}
                _ => {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
        crate::craft_window::stop();
    }
    Ok(())
}

/// Creates the header, its owned objectives window and its owned padlock target, with the
/// styles for this mode and lock state. Callers register the two classes, so tests can run the
/// real procedures under their own class names.
fn create_hud_windows(
    classes: [*const u16; 2],
    title: *const u16,
    preview: bool,
    locked: bool,
    (x, y): (i32, i32),
) -> io::Result<[HWND; 3]> {
    unsafe {
        let module = GetModuleHandleW(null());
        let header = CreateWindowExW(
            header_style(preview, locked),
            classes[0],
            title,
            WS_POPUP,
            x,
            y,
            WIDTH,
            HEADER_HEIGHT,
            null_mut(),
            null_mut(),
            module,
            null(),
        );
        if header.is_null() {
            return Err(io::Error::last_os_error());
        }
        let tasks = CreateWindowExW(
            task_style(preview, locked),
            classes[1],
            w!("Campaign Overlay Tasks"),
            WS_POPUP,
            x,
            y + HEADER_HEIGHT,
            WIDTH,
            1,
            header,
            null_mut(),
            module,
            null(),
        );
        // The only window that takes the pointer while the HUD, live or preview, is locked.
        let lock = new_lock_target(header, preview);
        if tasks.is_null() || lock.is_null() {
            let error = io::Error::last_os_error();
            DestroyWindow(header);
            return Err(error);
        }
        Ok([header, tasks, lock])
    }
}

fn preview_work_left(reference: HWND) -> Option<i32> {
    unsafe {
        let monitor = MonitorFromWindow(reference, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        (!monitor.is_null() && GetMonitorInfoW(monitor, &mut info) != 0).then_some(info.rcWork.left)
    }
}

fn preview_position(reference: HWND) -> (i32, i32) {
    unsafe {
        let monitor = MonitorFromWindow(reference, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !monitor.is_null() && GetMonitorInfoW(monitor, &mut info) != 0 {
            let bounds = info.rcWork;
            let live = FindWindowW(w!("CampaignOverlay"), null());
            let overlaps = !live.is_null()
                && IsWindowVisible(live) != 0
                && MonitorFromWindow(live, MONITOR_DEFAULTTONEAREST) == monitor;
            (
                bounds.left + ((bounds.right - bounds.left - WIDTH) / 2).max(0),
                if overlaps {
                    bounds.top + (bounds.bottom - bounds.top).min(750) / 3
                } else {
                    bounds.top
                },
            )
        } else {
            (96, 120)
        }
    }
}

fn start_reward_history(
    path: &std::path::Path,
    state_path: Option<&std::path::Path>,
    disabled: bool,
) -> (Option<RewardHistory>, Option<HistoryStatus>) {
    if disabled || path.as_os_str().is_empty() {
        return (None, None);
    }
    let cache = state_path.map(|path| path.with_file_name("reward-history-cache.json"));
    match RewardHistory::start(path.to_owned(), cache) {
        Ok(history) => (Some(history), Some(HistoryStatus::Checking)),
        Err(_) => (None, Some(HistoryStatus::Unavailable)),
    }
}

fn readiness_message(message: &MSG) -> bool {
    let handle = OVERLAY.with(|slot| {
        slot.borrow()
            .as_ref()
            .and_then(|app| app.status_window.as_ref().map(|status| status.handle))
    });
    handle.is_some_and(|handle| unsafe {
        IsWindowVisible(handle) != 0 && IsDialogMessageW(handle, message) != 0
    })
}

unsafe extern "system" fn window_proc(window: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_DESTROY {
        unsafe { PostQuitMessage(0) };
        return 0;
    }
    let result = OVERLAY.with(|slot| {
        let mut state = slot.try_borrow_mut().ok()?;
        let app = state.as_mut()?;
        unsafe {
            match msg {
                PLACE_PREVIEW if app.preview => {
                    let (x, y) = preview_position(window);
                    // Top left: the left edge of the same work area the centered preview uses.
                    let x = if wp == 1 {
                        preview_work_left(window).map_or(x, |left| left + HUD_EDGE_MARGIN)
                    } else {
                        x
                    };
                    SetWindowPos(
                        window,
                        null_mut(),
                        x,
                        y + lp as i32,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    app.position_tasks(window, false);
                    Some(0)
                }
                WM_TIMER if wp == LOG_TIMER => {
                    app.poll_log(window);
                    Some(0)
                }
                WM_TIMER if wp == WINDOW_TIMER => {
                    app.poll_window(window);
                    Some(0)
                }
                SHOW_TRACKING_HELP if !app.preview => {
                    if let Some(status) = &mut app.status_window {
                        status.refresh_logs(&app.log.path);
                        status.show();
                    }
                    Some(0)
                }
                log_setup::ACTION if wp == log_setup::CLOSE => {
                    if !app.status_window.as_mut().is_some_and(StatusWindow::close) {
                        DestroyWindow(window);
                    }
                    Some(0)
                }
                log_setup::ACTION if wp == log_setup::HIDE => {
                    if let Some(status) = &mut app.status_window {
                        status.hide();
                    }
                    Some(0)
                }
                log_setup::ACTION if wp == log_setup::USE_LOG => {
                    if let Some(path) = app
                        .status_window
                        .as_ref()
                        .and_then(StatusWindow::selected_log)
                    {
                        app.choose_log(window, path);
                    }
                    Some(0)
                }
                log_setup::ACTION if wp == log_setup::DIAGNOSTICS => {
                    let state = app.log_status(game_window(), GetForegroundWindow());
                    let text = log_setup::diagnostics(
                        state,
                        app.last_log_event,
                        &app.tracker.guide.version,
                    );
                    MessageBoxW(
                        lp as HWND,
                        wide(&text).as_ptr(),
                        w!("Tracking diagnostics"),
                        MB_OK | MB_ICONINFORMATION,
                    );
                    Some(0)
                }
                log_setup::ACTION if wp == log_setup::BROWSE => {
                    app.browse_log(window, lp as HWND);
                    Some(0)
                }
                log_setup::ACTION if wp == log_setup::EXIT => {
                    DestroyWindow(window);
                    Some(0)
                }
                log_setup::ACTION if matches!(wp, log_setup::EDITION | log_setup::INSPECT) => {
                    let path = app
                        .state_path
                        .as_deref()
                        .map(|path| paired_file(path, "rewards"));
                    let show = if wp == log_setup::EDITION {
                        rewards_window::show_edition
                    } else {
                        rewards_window::show_tools
                    };
                    if let Err(error) = show(path, app.log.path.clone()) {
                        show_rewards_error(&error);
                    }
                    Some(0)
                }
                log_setup::ACTION if wp == log_setup::SETTINGS => {
                    app.show_settings();
                    Some(0)
                }
                log_setup::ACTION if wp == log_setup::PREVIEW => {
                    if let Err(error) = open_preview() {
                        show_error(&format!("Could not open the preview. {error}"));
                    }
                    Some(0)
                }
                log_setup::GUIDE_REQUEST if !app.preview => {
                    let path = app
                        .state_path
                        .as_deref()
                        .map(|path| paired_file(path, "rewards"));
                    if rewards_window::is_active_settings_window(path.as_deref(), wp as HWND) {
                        let live = app.last_detected_zone.is_some()
                            && !app.log_is_old()
                            && app.log_error.is_none()
                            && game_window().is_some();
                        let snapshot = app.tracker.campaign_snapshot(live);
                        log_setup::reply_json(
                            window,
                            wp as HWND,
                            log_setup::GUIDE_RESPONSE,
                            &snapshot,
                            log_setup::GUIDE_LIMIT,
                        );
                    }
                    Some(0)
                }
                log_setup::TRACKING_REQUEST | log_setup::TRACKING_CONTROL if !app.preview => {
                    let path = app
                        .state_path
                        .as_deref()
                        .map(|path| paired_file(path, "rewards"));
                    if rewards_window::is_active_settings_window(path.as_deref(), wp as HWND) {
                        if msg == log_setup::TRACKING_CONTROL {
                            match lp {
                                log_setup::RESUME_FOLLOWING if !app.tracker.follow => {
                                    app.change_follow()
                                }
                                log_setup::LOCK_OBJECTIVES => app.set_objectives_locked(true),
                                log_setup::UNLOCK_OBJECTIVES => app.set_objectives_locked(false),
                                _ => {}
                            }
                        }
                        app.tracking_status().reply(window, wp as HWND);
                    }
                    Some(0)
                }
                WM_COPYDATA if lp != 0 => {
                    let data = &*(lp as *const COPYDATASTRUCT);
                    let length = data.cbData as usize;
                    let path = app
                        .state_path
                        .as_deref()
                        .map(|path| paired_file(path, "rewards"));
                    if data.lpData.is_null()
                        || !(1..=tool_hub::MAX_PIN_BYTES).contains(&length)
                        || !rewards_window::is_active_settings_window(path.as_deref(), wp as HWND)
                    {
                        return Some(0);
                    }
                    let bytes = std::slice::from_raw_parts(data.lpData.cast::<u8>(), length);
                    let result = match data.dwData {
                        campaign_pace::MANUAL_MESSAGE
                            if !app.preview
                                && game_window().is_some()
                                && app.log_error.is_none()
                                && !app.log_is_old() =>
                        {
                            if let Ok(level) = serde_json::from_slice(bytes) {
                                if !app.pace.use_manual(level) {
                                    return Some(2);
                                }
                                app.dirty = true;
                                true
                            } else {
                                false
                            }
                        }
                        tool_hub::PIN_MESSAGE => tool_hub::read_pin(bytes)
                            .is_some_and(|pin| app.set_tool_pin(window, pin)),
                        CONFIRM_MESSAGE if app.tracked_town().is_some() => {
                            if let Ok(confirmation) = serde_json::from_slice::<Confirmation>(bytes)
                                && app.tracker.confirm_town_errand(&confirmation)
                            {
                                app.persist();
                                app.dirty = true;
                                if app.save_failed {
                                    return Some(2);
                                }
                                true
                            } else {
                                false
                            }
                        }
                        _ => false,
                    };
                    Some(LRESULT::from(result))
                }
                WM_INPUT if !app.preview => {
                    match overlay_input(lp) {
                        Some(OverlayInput::Bracket(index, down)) if app.raw_brackets => {
                            let offset = app.keys.event(
                                index,
                                down,
                                game_window() == Some(GetForegroundWindow()) && unmodified(),
                            );
                            if offset != 0 {
                                app.move_page(offset);
                            }
                        }
                        Some(OverlayInput::PassiveKey(pressed))
                            if app.prefs.screen_guidance_beta =>
                        {
                            app.dirty |= app.guidance.passive_key(pressed);
                        }
                        Some(OverlayInput::Scroll)
                            if app.prefs.screen_guidance_beta
                                && game_window() == Some(GetForegroundWindow()) =>
                        {
                            app.guidance.clear_target();
                        }
                        _ => {}
                    }
                    None
                }
                WM_MOUSEACTIVATE if !app.preview => Some(MA_NOACTIVATE as LRESULT),
                // A locked header, live or preview, carries WS_EX_TRANSPARENT, so Windows skips it
                // for every process. This same-thread backstop covers a briefly out-of-step style
                // only. The padlock is the separate `lock_target_proc` window.
                WM_NCHITTEST if app.passes_input() => Some(HTTRANSPARENT as LRESULT),
                WM_NCHITTEST => {
                    let mut point = coord(lp);
                    ScreenToClient(window, &mut point);
                    let drag =
                        (0..app.header_height).contains(&point.y) && !app.header_control(point);
                    Some(if drag { HTCAPTION } else { HTCLIENT } as LRESULT)
                }
                WM_WINDOWPOSCHANGED => {
                    app.position_tasks(window, false);
                    None
                }
                WM_ENTERSIZEMOVE => {
                    app.moving = true;
                    Some(0)
                }
                WM_EXITSIZEMOVE => {
                    app.moving = false;
                    if let Some((x, y)) = app.anchor {
                        let mut rect = RECT::default();
                        if GetWindowRect(window, &mut rect) != 0 {
                            app.set_appearance(|prefs| {
                                prefs.position_offset = (rect.left - x, rect.top - y);
                            });
                        }
                    }
                    Some(0)
                }
                WM_LBUTTONUP => {
                    let point = coord(lp);
                    if app.hover && contains(&CLOSE, point) {
                        DestroyWindow(window);
                    } else {
                        app.click_header(point);
                    }
                    Some(0)
                }
                WM_KEYDOWN if app.preview => match wp as u16 {
                    VK_ESCAPE => {
                        DestroyWindow(window);
                        Some(0)
                    }
                    key @ (VK_OEM_4 | VK_OEM_6)
                        if lp & (1 << 30) == 0
                            && !key_down(VK_CONTROL)
                            && !key_down(VK_MENU)
                            && !key_down(VK_SHIFT) =>
                    {
                        app.move_page(if key == VK_OEM_4 { -1 } else { 1 });
                        Some(0)
                    }
                    _ => None,
                },
                _ => None,
            }
        }
    });
    result.unwrap_or_else(|| unsafe { DefWindowProcW(window, msg, wp, lp) })
}

unsafe extern "system" fn task_window_proc(
    window: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_LBUTTONUP => {
            OVERLAY.with(|slot| {
                if let Ok(mut state) = slot.try_borrow_mut()
                    && let Some(app) = state.as_mut()
                    && window == app.task_window
                {
                    let mut point = coord(lp);
                    point.y += app.action_end;
                    app.click_task(point);
                }
            });
            return 0;
        }
        WM_RBUTTONUP => {
            OVERLAY.with(|slot| {
                if let Ok(mut state) = slot.try_borrow_mut()
                    && let Some(app) = state.as_mut()
                    && window == app.task_window
                {
                    let mut point = coord(lp);
                    point.y += app.action_end;
                    app.defer_task(point);
                }
            });
            return 0;
        }
        _ => {}
    }
    unsafe { DefWindowProcW(window, msg, wp, lp) }
}

/// The header and notices pass input through with the objectives when locked, live or preview.
/// Windows skips a `WS_EX_TRANSPARENT` layered window for every process, which `HTTRANSPARENT`
/// alone cannot promise across threads. The padlock is a separate window (`lock_target_style`).
/// The preview stays a taskbar window, so it can still be activated for Escape and `[` `]`.
fn header_style(preview: bool, locked: bool) -> u32 {
    let base = if preview {
        WS_EX_APPWINDOW | WS_EX_LAYERED
    } else {
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_LAYERED
    };
    base | if locked { WS_EX_TRANSPARENT } else { 0 }
}

fn task_style(preview: bool, locked: bool) -> u32 {
    WS_EX_TOOLWINDOW
        | WS_EX_NOACTIVATE
        | WS_EX_LAYERED
        | if preview { 0 } else { WS_EX_TOPMOST }
        | if locked { WS_EX_TRANSPARENT } else { 0 }
}

fn set_task_lock(window: HWND, locked: bool) -> bool {
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
        if style == 0 {
            return false;
        }
        let next = if locked {
            style | WS_EX_TRANSPARENT as isize
        } else {
            style & !(WS_EX_TRANSPARENT as isize)
        };
        if style == next {
            return true;
        }
        if SetWindowLongPtrW(window, GWL_EXSTYLE, next) == 0 {
            return false;
        }
        SetWindowPos(
            window,
            null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        true
    }
}

/// The padlock target, live and preview. It is the only HUD window without `WS_EX_TRANSPARENT`
/// while locked, it never activates, and it is owned by the header so it moves, stacks and hides
/// with the HUD. Its layered pixels all carry alpha ≥ 1 (`Surface::floor_alpha`), so the hit
/// area is the whole 25 × 25 square even with a transparent backdrop. It shares the HUD
/// thread's DPI awareness, so Windows scales it exactly like the glyph drawn beneath it. The
/// preview header is not topmost, so neither is its padlock.
fn lock_target_style(preview: bool) -> u32 {
    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | if preview { 0 } else { WS_EX_TOPMOST }
}

fn new_lock_target(header: HWND, preview: bool) -> HWND {
    let class = w!("CampaignOverlayLock");
    unsafe {
        let module = GetModuleHandleW(null());
        let mut existing = WNDCLASSW::default();
        if GetClassInfoW(module, class, &mut existing) == 0 {
            // No class cursor and no CS_DBLCLKS: hover never changes the game's cursor, and a
            // fast second click arrives as an ordinary press.
            let spec = WNDCLASSW {
                hInstance: module,
                lpszClassName: class,
                lpfnWndProc: Some(lock_target_proc),
                ..Default::default()
            };
            // A failed registration surfaces as a failed CreateWindowExW below.
            RegisterClassW(&spec);
        }
        CreateWindowExW(
            lock_target_style(preview),
            class,
            w!("Campaign Overlay Lock"),
            WS_POPUP,
            0,
            0,
            LOCK.right - LOCK.left,
            LOCK.bottom - LOCK.top,
            header,
            null_mut(),
            module,
            null(),
        )
    }
}

/// Runs `action` on the overlay that owns `window`, unless the overlay is already borrowed.
fn with_lock_owner<T>(window: HWND, action: impl FnOnce(&mut Overlay) -> T) -> Option<T> {
    OVERLAY.with(|slot| {
        let mut state = slot.try_borrow_mut().ok()?;
        let app = state.as_mut().filter(|app| app.lock_window == window)?;
        Some(action(app))
    })
}

/// Unlocks on the release of a left press that began on the padlock. A release without that
/// press, such as the end of the header click that just locked the HUD, changes nothing, and so
/// does a press dragged off the padlock. Other buttons are absorbed without effect.
unsafe extern "system" fn lock_target_proc(
    window: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    unsafe {
        match msg {
            WM_NCHITTEST => HTCLIENT as LRESULT,
            WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
            // Leave the cursor as the game set it, so hover stays quiet.
            WM_SETCURSOR => 1,
            WM_LBUTTONDOWN => {
                if with_lock_owner(window, |app| {
                    app.lock_press = app.tracker.tasks_locked;
                    app.lock_press
                }) == Some(true)
                {
                    SetCapture(window);
                }
                0
            }
            WM_LBUTTONUP => {
                let pressed = with_lock_owner(window, |app| std::mem::take(&mut app.lock_press))
                    == Some(true);
                if GetCapture() == window {
                    ReleaseCapture();
                }
                let size = box_at(0, 0, LOCK.right - LOCK.left, LOCK.bottom - LOCK.top);
                if pressed && contains(&size, coord(lp)) {
                    with_lock_owner(window, |app| app.set_objectives_locked(false));
                }
                0
            }
            WM_CAPTURECHANGED => {
                if lp as HWND != window {
                    with_lock_owner(window, |app| app.lock_press = false);
                }
                0
            }
            WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP => 0,
            // Absorbed so Windows does not turn them into Back or Forward commands.
            WM_XBUTTONDOWN | WM_XBUTTONUP => 1,
            _ => DefWindowProcW(window, msg, wp, lp),
        }
    }
}

impl Overlay {
    fn reveal(&self) -> Option<Reveal> {
        self.details
            .reveal
            .as_ref()
            .and_then(|(page, actor, reveal)| {
                (*page == self.tracker.page
                    && actor == self.tracker.session_character().unwrap_or(""))
                .then_some(*reveal)
            })
    }

    fn masked_guide(&self) -> bool {
        self.tracker.route_options().spoiler_light && self.reveal() != Some(Reveal::Page)
    }

    fn defer_task(&mut self, point: POINT) {
        if self.tracker.tasks_locked {
            return;
        }
        let Some(id) = self
            .objective_at(point)
            .and_then(|index| self.tracker.deferrable(index))
        else {
            return;
        };
        let actor = self.tracker.session_character().unwrap_or("");
        if let Some(path) = &self.state_path {
            match crate::route_preferences::Profiles::edit(path, actor, |options| {
                options.deferred.insert(id.to_owned());
            }) {
                Ok(profiles) => {
                    self.tracker.sync_route_profiles(profiles);
                    self.clear_hover();
                    self.dirty = true;
                }
                Err(error) => {
                    show_error(&format!("Could not defer the optional objective. {error}"))
                }
            }
        }
    }

    fn set_tool_pin(&mut self, header: HWND, pin: Option<Pin>) -> bool {
        if self.pin == pin {
            return true;
        }
        if pin.is_some() && self.pin_window.is_null() {
            self.pin_window = unsafe {
                CreateWindowExW(
                    task_style(self.preview, true),
                    w!("CampaignOverlayTasks"),
                    w!("Campaign Overlay Pinned Tool Result"),
                    WS_POPUP,
                    0,
                    0,
                    WIDTH,
                    PIN_HEIGHT,
                    header,
                    null_mut(),
                    GetModuleHandleW(null()),
                    null(),
                )
            };
            if self.pin_window.is_null() {
                return false;
            }
        }
        self.pin = pin;
        self.dirty = true;
        true
    }

    fn header_settings_and_follow(&self) -> [RECT; 2] {
        if self.prefs.screen_guidance_beta {
            [SETTINGS, FOLLOW]
        } else {
            [FOLLOW, INFO]
        }
    }

    fn header_control(&self, point: POINT) -> bool {
        if self.tracker.tasks_locked {
            // The padlock is its own window. A locked header has no controls and no drag area.
            return false;
        }
        [
            PREVIOUS,
            NEXT,
            LOCK,
            CLOSE,
            self.pin_control(),
            self.fold_control(),
        ]
        .into_iter()
        .chain(self.header_settings_and_follow())
        .any(|rect| contains(&rect, point))
            || self.info_control(point)
    }

    fn pin_control(&self) -> RECT {
        let [settings, _] = self.header_settings_and_follow();
        box_at(settings.left - 33, 6, settings.left - 2, 31)
    }

    fn fold_control(&self) -> RECT {
        let pin = self.pin_control();
        box_at(pin.left - 29, 6, pin.left - 2, 31)
    }

    fn set_appearance(&mut self, change: impl FnOnce(&mut Preferences)) {
        let path = self
            .state_path
            .as_ref()
            .map(|p| profile_sidecar(p, "overlay-settings"));
        match Preferences::update(path.as_deref(), change) {
            Ok(prefs) => self.prefs = prefs,
            Err(_) => self.save_failed = true,
        }
        self.clear_hover();
        self.dirty = true;
    }

    fn change_detour(&mut self) {
        if self.tracker.cleanup_stop().is_some() {
            return;
        }
        if !self.tracker.resume_route() {
            self.tracker.pin_step();
        }
        self.details.resume = None;
        self.details.review = None;
        self.clear_hover();
        self.persist();
        self.dirty = true;
    }

    fn show_settings(&self) {
        let path = self
            .state_path
            .as_ref()
            .map(|path| paired_file(path, "rewards"));
        let act = self.tracker.guide.pages[self.tracker.page].act;
        let group = if (1..=self.tracker.guide.campaign_acts()).contains(&act) {
            (act - 1) as usize
        } else {
            0
        };
        if let Err(error) = rewards_window::show_settings(path, group, self.log.path.clone()) {
            show_rewards_error(&error);
        }
    }

    fn click_header(&mut self, point: POINT) {
        if self.tracker.tasks_locked {
            // Windows routes no clicks to a locked header. The padlock, live or preview, is a
            // separate window handled in `lock_target_proc`.
            return;
        }
        if self
            .details
            .ascendancy_rect
            .as_ref()
            .is_some_and(|rect| contains(rect, point))
        {
            let path = self
                .state_path
                .as_deref()
                .map(|path| paired_file(path, "rewards"));
            if let Err(error) = rewards_window::show_ascendancy(
                path,
                self.log.path.clone(),
                self.tracker.session_character(),
                self.tracker.detected_rewards(),
            ) {
                show_rewards_error(&error);
            }
            return;
        }
        if self
            .details
            .boss_prep_rect
            .as_ref()
            .is_some_and(|rect| contains(rect, point))
            && let Some((id, _)) = self.tracker.boss_prep()
        {
            self.details.open_boss_prep =
                (self.details.open_boss_prep.as_deref() != Some(id)).then(|| id.to_owned());
            self.clear_hover();
            self.dirty = true;
            return;
        }
        if self
            .details
            .landmark_rect
            .as_ref()
            .is_some_and(|rect| contains(rect, point))
            && let Some(landmark) = self.tracker.landmark()
        {
            let current = self
                .details
                .landmark
                .as_ref()
                .filter(|(id, _)| id == landmark.id)
                .map(|(_, mode)| *mode);
            let next = match current {
                None => Some(LandmarkMode::Cue),
                Some(mode)
                    if point.x >= WIDTH / 2 && landmark.patch_matches && !landmark.returning =>
                {
                    Some(if mode == LandmarkMode::Cue {
                        LandmarkMode::Recovery
                    } else {
                        LandmarkMode::Cue
                    })
                }
                Some(_) => None,
            };
            self.details.landmark = next.map(|mode| (landmark.id.to_owned(), mode));
            self.clear_hover();
            self.dirty = true;
            return;
        }
        if self
            .details
            .spoiler_rect
            .as_ref()
            .is_some_and(|rect| contains(rect, point))
        {
            let current = self.reveal();
            let reveal = if point.x >= WIDTH / 2 {
                (current != Some(Reveal::Page)).then_some(Reveal::Page)
            } else {
                self.tracker
                    .next_objective()
                    .map(|step| Reveal::Hint(step.index))
                    .filter(|hint| Some(*hint) != current && current != Some(Reveal::Page))
            };
            self.details.reveal = reveal.map(|reveal| {
                (
                    self.tracker.page,
                    self.tracker.session_character().unwrap_or("").to_owned(),
                    reveal,
                )
            });
            self.clear_hover();
            self.dirty = true;
            return;
        }
        if self
            .details
            .town_rect
            .as_ref()
            .is_some_and(|rect| contains(rect, point))
        {
            let path = self
                .state_path
                .as_deref()
                .map(|path| paired_file(path, "rewards"));
            if let Err(error) = rewards_window::show_town(path, self.log.path.clone()) {
                show_rewards_error(&error);
            }
            return;
        }
        if self
            .details
            .detour_rect
            .as_ref()
            .is_some_and(|rect| contains(rect, point))
        {
            if self.tracker.cleanup_stop().is_some() {
                if let Some(character) = self.tracker.session_character() {
                    let path = self
                        .state_path
                        .as_deref()
                        .map(|path| paired_file(path, "rewards"));
                    if let Err(error) = rewards_window::show_cleanup(
                        path,
                        self.log.path.clone(),
                        character,
                        self.tracker.detected_rewards(),
                    ) {
                        show_rewards_error(&error);
                    }
                }
            } else if self.tracker.route_return().is_some() {
                if point.x >= WIDTH - 116 && self.tracker.follow_current_zone() {
                    self.persist();
                    self.clear_hover();
                    self.dirty = true;
                }
            } else if self
                .tracker
                .detour_status()
                .is_some_and(|(_, returning)| !returning)
            {
                self.change_detour();
            }
            return;
        }
        if self
            .details
            .resume_rect
            .as_ref()
            .is_some_and(|rect| contains(rect, point))
        {
            self.details.resume = None;
            self.details.resume_rect = None;
            self.clear_hover();
            self.dirty = true;
            return;
        }
        if self
            .details
            .review_rect
            .as_ref()
            .is_some_and(|rect| contains(rect, point))
        {
            if let Some(review) = &self.details.review {
                let path = self
                    .state_path
                    .as_deref()
                    .map(|path| paired_file(path, "rewards"));
                if let Err(error) = rewards_window::show_filtered(
                    path,
                    review.group,
                    self.log.path.clone(),
                    &review.character,
                    self.tracker.detected_rewards(),
                ) {
                    show_rewards_error(&error);
                }
            }
            return;
        }
        let [settings, follow] = self.header_settings_and_follow();
        let in_control = |rect: &RECT| contains(rect, point);
        if in_control(&self.fold_control()) {
            let compact = !self.prefs.compact;
            self.set_appearance(|prefs| prefs.compact = compact);
        } else if in_control(&self.pin_control()) {
            self.change_detour();
        } else if in_control(&settings) {
            self.show_settings();
        } else if self.info_control(point) {
            if self.guidance.link.build.is_none() {
                let path = self
                    .state_path
                    .as_deref()
                    .map(|path| paired_file(path, "rewards"));
                if let Err(error) = rewards_window::show_build(path, 0, self.log.path.clone()) {
                    show_rewards_error(&error);
                }
            } else {
                self.guidance.start_scan(game_window(), false);
                self.dirty = true;
            }
        } else if in_control(&follow) {
            self.change_follow();
        } else if in_control(&PREVIOUS) {
            self.move_page(-1);
        } else if in_control(&NEXT) {
            self.move_page(1);
        } else if in_control(&LOCK) {
            self.set_objectives_locked(!self.tracker.tasks_locked);
        }
    }

    fn change_follow(&mut self) {
        self.tracker.toggle_follow();
        self.persist();
        self.dirty = true;
    }

    fn set_objectives_locked(&mut self, locked: bool) {
        if locked == self.tracker.tasks_locked || !set_task_lock(self.task_window, locked) {
            return;
        }
        // The header and its notices share the lock, live and preview, so the whole HUD passes
        // input except the padlock target, which this shows or hides below.
        if !self.header_window.is_null() && !set_task_lock(self.header_window, locked) {
            set_task_lock(self.task_window, !locked);
            return;
        }
        self.tracker.tasks_locked = locked;
        self.hover = false;
        self.cursor = None;
        self.lock_press = false;
        self.details.lock_notice = locked.then(|| Instant::now() + LOCK_NOTICE_TIME);
        self.clear_hover();
        self.persist();
        self.dirty = true;
        // Paint before showing the padlock target, so it is clickable as soon as it appears.
        if !self.header_window.is_null() {
            let painted = unsafe { IsWindowVisible(self.header_window) } != 0
                && self.render(self.header_window).is_ok();
            if !painted {
                self.position_tasks(self.header_window, false);
            }
        }
    }

    /// Whether the padlock target should be on screen over a header in this state.
    fn shows_lock_target(&self, header_visible: bool) -> bool {
        self.tracker.tasks_locked && header_visible && !self.lock_window.is_null()
    }

    /// True while the header must ignore the pointer: no hover, no clicks and no drags, live or
    /// preview. The padlock target is the one exception, and it is a separate window.
    fn passes_input(&self) -> bool {
        self.tracker.tasks_locked
    }

    /// Pointer position used for hover. A locked HUD, live or preview, never reacts to hover.
    fn hover_position(&self, position: Option<POINT>) -> Option<POINT> {
        position.filter(|_| !self.tracker.tasks_locked)
    }

    fn info_control(&self, point: POINT) -> bool {
        self.prefs.screen_guidance_beta && contains(&INFO, point)
    }

    fn click_task(&mut self, point: POINT) {
        if self.tracker.tasks_locked {
            return;
        }
        let Some(index) = self.objective_at(point) else {
            // Notices drawn after the objective now belong to this layered window.
            // Preserve their original actions when the player unlocks the HUD.
            self.click_header(point);
            return;
        };
        if let Some((name, id, checked)) = self.tracker.reward_at(index)
            && let Some(path) = &self.state_path
        {
            let path = paired_file(path, "rewards");
            // An observed receipt is permanent. Undo is available for manual checks.
            if self
                .tracker
                .detected_rewards()
                .get(&name.to_lowercase())
                .is_some_and(|record| record.claimed.contains(id))
            {
                return;
            }
            match rewards::set_manual(&path, name, id, !checked, None)
                .and_then(|()| rewards::load_manual_for_hud(&path))
            {
                Ok(manual) => {
                    self.tracker.sync_manual_rewards(manual);
                    self.update_notices();
                    self.clear_hover();
                    self.dirty = true;
                }
                Err(error) => show_error(&format!("Could not record the reward. {error}")),
            }
        } else if self.tracker.toggle_objective(index) {
            self.persist();
            self.dirty = true;
        }
    }
    fn objective_at(&self, point: POINT) -> Option<usize> {
        self.rows
            .iter()
            .find_map(|(index, rect)| contains(rect, point).then_some(*index))
    }

    fn move_page(&mut self, offset: isize) {
        let page = self.tracker.page;
        self.tracker.manual(offset);
        if self.tracker.page != page {
            self.details.reveal = None;
            self.details.landmark = None;
            self.details.open_boss_prep = None;
            self.persist();
            self.dirty = true;
        }
    }

    fn poll_window(&mut self, window: HWND) {
        let foreground = unsafe { GetForegroundWindow() };
        let game = (!self.preview).then(game_window).flatten();
        if !self.preview {
            self.refresh_game_session(game);
            let status_value = self.log_status(game, foreground);
            let continuing = (status_value == Status::UnknownZone
                && self.tracker.route_return().is_some())
                || (matches!(status_value, Status::WaitingForEvent | Status::UnknownZone)
                    && self.tracker.holding_edition_destination());
            if let Some(status) = &mut self.status_window {
                status.update(status_value, self.last_log_event, continuing);
            }
            if !self.moving {
                self.place(
                    window,
                    game.filter(|_| status_value == Status::Attached || continuing),
                    foreground,
                );
            }
        }
        if !self.preview && !self.raw_brackets {
            let keys = (game == Some(foreground) && unmodified())
                .then(|| [key_down(VK_OEM_4), key_down(VK_OEM_6)]);
            let offset = self.keys.update(keys);
            if offset != 0 {
                self.move_page(offset);
            }
        }
        if self.prefs.screen_guidance_beta && self.guidance.poll(game, foreground) {
            if self
                .details
                .hover
                .is_some_and(|(target, _)| target == HoverTarget::Build)
            {
                self.clear_hover();
            }
            self.dirty = true;
        }

        let visible = unsafe { IsWindowVisible(window) != 0 };
        let position = self.hover_position(
            visible
                .then(|| pointer_in_window(window, self.height))
                .flatten(),
        );
        let hover = position.is_some();
        let row = position.and_then(|point| self.objective_at(point));
        if self.hover != hover || self.cursor != row {
            self.hover = hover;
            self.cursor = row;
            self.dirty = true;
        }
        let now = Instant::now();
        if let Some(resume) = self.details.resume.as_mut().filter(|_| visible)
            && now >= *resume.expires.get_or_insert(now + RESUME_TIME)
        {
            self.details.resume = None;
            self.clear_hover();
            self.dirty = true;
        }
        if self.details.lock_notice.is_some_and(|until| now >= until) {
            self.details.lock_notice = None;
            self.dirty = true;
        }
        self.update_hover(position, now);
        if self.dirty && visible {
            let _ = self.render(window);
        }
    }

    fn refresh_game_session(&mut self, game: Option<HWND>) {
        if self.game_session.map(|(window, _)| window) != game {
            self.game_session = game.map(|window| (window, game_start(window)));
            self.pace = PaceSession::default();
            self.dirty |= self.prefs.pace.show;
            if self.log_is_old() {
                self.last_detected_zone = None;
            }
        }
    }

    fn log_is_old(&self) -> bool {
        log_setup::log_predates_game(
            self.log.modified(),
            self.game_session.and_then(|(_, start)| start),
        )
    }

    fn log_status(&self, game: Option<HWND>, foreground: HWND) -> Status {
        let display = match game {
            None => GameDisplay::Closed,
            Some(window) if unsafe { IsIconic(window) != 0 } => GameDisplay::Minimized,
            Some(window)
                if !game_bounds(window).is_some_and(|bounds| unsafe {
                    !MonitorFromRect(&bounds, MONITOR_DEFAULTTONULL).is_null()
                }) =>
            {
                GameDisplay::Hidden
            }
            Some(window) if !self.prefs.pin && window != foreground => GameDisplay::Unfocused,
            Some(_) => GameDisplay::Visible,
        };
        let known_zone = self
            .last_detected_zone
            .as_ref()
            .map(|area| self.tracker.guide.find(&area.id).is_some());
        Status::evaluate(self.log_error, display, self.log_is_old(), known_zone)
    }
    fn tracked_town(&self) -> Option<Visit> {
        if self.preview || self.log_error.is_some() || self.log_is_old() || game_window().is_none()
        {
            return None;
        }
        self.tracker.town_visit()
    }

    fn pace_report(&self) -> campaign_pace::Report {
        let stale = self.log_is_old() || (self.log_error.is_some() && self.pace.has_evidence());
        let supported = self
            .pace
            .area
            .as_ref()
            .is_some_and(|area| self.tracker.reviewed_xp_area(&area.id));
        self.pace.report(stale, supported)
    }

    fn timer_context(&self, game: Option<HWND>) -> TimerContext {
        TimerContext {
            scope: self.tracker.timer_scope(),
            in_hideout: self
                .last_detected_zone
                .as_ref()
                .is_some_and(|area| campaign_timer::is_hideout(&area.id)),
            character: self.tracker.logged_character().map(str::to_owned),
            ready: game.is_some()
                && !self.log_is_old()
                && self.log_error.is_none()
                && self.last_detected_zone.is_some(),
        }
    }

    fn tick_run_timer(&mut self, window: HWND, game: Option<HWND>, update: Option<&Update>) {
        let Some(path) = self
            .state_path
            .as_deref()
            .map(TimerBook::path)
            .filter(|path| path.is_file())
        else {
            return;
        };
        let Some(owner) = timer_owner(window) else {
            return;
        };
        let context = self.timer_context(game);
        let sample = timer_sample(game, self.last_detected_zone.as_ref());
        let line = TimerBook::edit(&path, |book| {
            if book
                .active
                .as_ref()
                .is_some_and(|run| run.scope.course != campaign_timer::Course::PoeOne)
            {
                book.tick(
                    campaign_timer::now_ms(),
                    owner,
                    sample,
                    Some(&context),
                    update,
                );
            }
            Ok(())
        })
        .ok()
        .and_then(|book| book.active)
        .filter(|run| run.scope.course != campaign_timer::Course::PoeOne)
        .map(|run| run.hud());
        if self.timer_line != line {
            self.timer_line = line;
            self.dirty |= self.prefs.timer_hud;
        }
    }

    fn tracking_status(&self) -> TrackingStatus {
        let zone = self.last_detected_zone.as_ref().map(|area| {
            self.tracker.guide.find(&area.id).map_or_else(
                || area.id.clone(),
                |index| self.tracker.guide.pages[index].title.clone(),
            )
        });
        TrackingStatus {
            state: self.log_status(game_window(), unsafe { GetForegroundWindow() }),
            log: (!self.log.path.as_os_str().is_empty())
                .then(|| self.log.path.display().to_string()),
            zone,
            area_level: self.last_detected_zone.as_ref().map(|area| area.level),
            area_is_town: self.last_detected_zone.as_ref().is_some_and(Area::is_town),
            character: self.tracker.logged_character().map(ToOwned::to_owned),
            character_level: self.tracker.logged_level(),
            following: (!self.tracker.atlas()).then_some(self.tracker.follow),
            objectives_locked: Some(self.tracker.tasks_locked),
            reward_history: self.history_status,
            town: self.tracked_town(),
            pace: (!self.preview && game_window().is_some()).then(|| self.pace_report()),
            timer: (!self.preview).then(|| self.timer_context(game_window())),
        }
    }

    fn update_hover(&mut self, position: Option<POINT>, now: Instant) {
        let target = self.hover_position(position).and_then(|point| {
            if contains(&self.pin_control(), point) {
                Some(HoverTarget::Pin)
            } else if self
                .details
                .review_rect
                .as_ref()
                .is_some_and(|rect| contains(rect, point))
            {
                Some(HoverTarget::Review)
            } else if self
                .details
                .hint_rect
                .as_ref()
                .is_some_and(|rect| contains(rect, point))
            {
                Some(HoverTarget::Build)
            } else {
                self.objective_at(point).map(HoverTarget::Objective)
            }
        });
        if self.details.hover.map(|(current, _)| current) != target {
            self.details.hover = target.map(|target| (target, now));
            self.details.next_hover_refresh = None;
            self.dirty |= self.details.explanation.take().is_some();
        }
        if let Some((target, since)) = self.details.hover
            && now.saturating_duration_since(since) >= HOVER_DELAY
            && self
                .details
                .next_hover_refresh
                .is_none_or(|next| now >= next)
        {
            let next = match target {
                HoverTarget::Objective(index) => {
                    let objective = self.tracker.objectives().find(|step| step.index == index);
                    let impact = objective.as_ref().map(|step| step.impact);
                    let context = if self.masked_guide() && self.reveal() != Some(Reveal::Hint(index)) {
                        None
                    } else {
                        self.tracker.objective_explanation(index)
                    };
                    impact.map(|impact| {
                        let mut explanation = impact.to_owned();
                        if self.state_path.is_some() && self.tracker.deferrable(index).is_some() {
                            explanation.push_str(". Right-click to defer this step");
                        }
                        if let Some(context) = context {
                            explanation.push_str(". ");
                            explanation.push_str(&context);
                        }
                        explanation
                    })
                },
                HoverTarget::Build => self.guidance.explanation(now, SystemTime::now()),
                HoverTarget::Review => Some("This count uses your saved checks and rewards confirmed by the game log. Click to open this character’s act checklist.".into()),
                HoverTarget::Pin => Some(if self.tracker.detour_status().is_some_and(|(_, returning)| !returning) {
                    "Resume route · Restore the pinned guide step.".into()
                } else {
                    "Pin current step · Save this guide page before a detour.".into()
                }),
            };
            self.details.next_hover_refresh = Some(now + Duration::from_secs(1));
            if self.details.explanation != next {
                self.details.explanation = next;
                self.dirty = true;
            }
        }
    }

    fn clear_hover(&mut self) {
        self.details.hover = None;
        self.details.next_hover_refresh = None;
        self.dirty |= self.details.explanation.take().is_some();
    }

    fn poll_log(&mut self, window: HWND) {
        if let Some(guide) = self
            .guide_updates
            .as_mut()
            .and_then(crate::guide_update::Watch::poll)
        {
            // Packs retain the same bundled page order, route IDs and objective rules.
            self.tracker.guide = guide;
            self.clear_hover();
            self.dirty = true;
        }
        if !self.preview
            && self.log.path.as_os_str().is_empty()
            && Instant::now() >= self.next_log_detection
        {
            self.next_log_detection = Instant::now() + Duration::from_secs(3);
            if let Some(path) = log_setup::detect() {
                self.set_log(path);
            }
        }
        let prefs_path = self
            .state_path
            .as_ref()
            .map(|path| profile_sidecar(path, "overlay-settings"));
        if let Ok(prefs) = Preferences::load(prefs_path.as_deref())
            && prefs != self.prefs
        {
            if prefs.screen_guidance_beta != self.prefs.screen_guidance_beta {
                if !self.preview {
                    register_overlay_input(window, 2, prefs.screen_guidance_beta);
                }
                if !prefs.screen_guidance_beta {
                    self.guidance.stop();
                }
            }
            self.prefs = prefs;
            self.dirty = true;
        }
        let link_path = self
            .state_path
            .as_ref()
            .map(|path| profile_sidecar(path, "build-link"));
        let mut choice_key = None;
        if let Ok(link) = Link::load(link_path.as_deref()) {
            choice_key = link
                .build
                .as_ref()
                .and_then(|build| quest_choices::build_key(build).ok());
            let character = link.build.as_ref().map_or("", |_| &link.character);
            self.dirty |= self.tracker.set_linked_character(character);
            if self.prefs.screen_guidance_beta && link != self.guidance.link {
                self.guidance.passive_path = link
                    .build
                    .as_ref()
                    .and_then(|build| PassivePath::load(build, &crate::build::pob_root()?))
                    .map(Arc::new);
                self.guidance.link = link;
                self.guidance.clear_equipped();
                self.dirty |= self.guidance.clear();
            }
        }
        let previous_profile = self.tracker.session_character().map(str::to_owned);
        if let Some(path) = &self.state_path
            && let Ok(profiles) = crate::route_preferences::Profiles::load(Some(path))
            && self.tracker.sync_route_profiles(profiles)
        {
            self.details.reveal = None;
            self.details.landmark = None;
            self.details.open_boss_prep = None;
            self.clear_hover();
            self.dirty = true;
        }
        let mut profile_changed = false;
        if let Some(path) = self.state_path.as_ref()
            && let Ok(selection) = rewards::selected_character(&paired_file(path, "rewards"))
            && self.reward_selection != selection
        {
            self.reward_selection = selection;
            let active = self
                .reward_selection
                .as_ref()
                .map(|selection| selection.character.clone());
            if self.guidance.reward_profile != active {
                self.guidance.reward_profile = active.clone();
                if self.guidance.link.character.is_empty() {
                    self.guidance.clear_equipped();
                    self.dirty |= self.guidance.clear();
                }
            }
            profile_changed = self.tracker.select_profile(active);
        }
        if let Some(path) = &self.state_path
            && let Ok(manual) = rewards::load_manual_for_hud(&paired_file(path, "rewards"))
        {
            self.dirty |= self.tracker.sync_manual_rewards(manual);
        }
        let before_zone = self.tracker.zone.clone();
        let page = self.tracker.page;
        let previous_error = self.log_error;
        let previous_pace = self.prefs.pace.show.then(|| self.pace_report());
        let mut completed = self
            .state_path
            .as_deref()
            .and_then(|path| crate::reward_cleanup::Plans::load(path).ok())
            .is_some_and(|plans| self.tracker.sync_cleanup(plans));
        let game = if self.preview { None } else { game_window() };
        let mut timer_ticked = false;
        if !(self.preview && self.log.path.as_os_str().is_empty()) {
            if !self.preview {
                self.refresh_game_session(game);
            }
            match self.log.poll() {
                Ok(update) => {
                    self.log_error = None;
                    if self.log_is_old() {
                        self.last_detected_zone = None;
                    } else {
                        if update.replay {
                            self.pace = PaceSession::default();
                        }
                        for event in &update.events {
                            self.pace.observe(event);
                            self.last_log_event = match event {
                                Event::Area(area) => {
                                    self.last_detected_zone = Some(area.clone());
                                    if self.tracker.guide.find(&area.id).is_some() {
                                        EventKind::SupportedZone
                                    } else {
                                        EventKind::UnknownZone
                                    }
                                }
                                Event::Login => {
                                    self.last_detected_zone = None;
                                    EventKind::SessionBoundary
                                }
                                Event::Character(..) => EventKind::CharacterLevel,
                                Event::Reward { .. } => EventKind::RewardGrant,
                            };
                        }
                        self.tick_run_timer(window, game, Some(&update));
                        timer_ticked = true;
                        completed |= self.tracker.apply_log(update);
                    }
                }
                Err(error) => {
                    self.log_error = Some(if self.log.path.as_os_str().is_empty() {
                        io::ErrorKind::NotFound
                    } else {
                        error.kind()
                    });
                }
            }
        }
        if !timer_ticked && !self.preview {
            self.tick_run_timer(window, game, None);
        }
        if let Some(history) = &self.reward_history {
            for update in history.updates() {
                self.history_status = Some(update.status);
                if let Some(receipts) = update.receipts {
                    completed |= self.tracker.merge_reward_history(receipts);
                }
            }
        }
        completed |= self.tracker.refresh_cleanup();
        let profile_changed =
            profile_changed || self.tracker.session_character() != previous_profile.as_deref();
        if page != self.tracker.page || profile_changed {
            self.details.reveal = None;
            self.details.landmark = None;
            self.details.open_boss_prep = None;
        }
        if page != self.tracker.page || completed || self.save_failed || profile_changed {
            self.persist();
            self.dirty = true;
            self.clear_hover();
        }
        let character = self.tracker.logged_character().map(str::to_owned);
        if before_zone != self.tracker.zone || self.guidance.logged_character != character {
            self.guidance.logged_character = character;
            self.guidance.clear_equipped();
            self.dirty |= self.guidance.clear();
        }
        self.update_notices();
        let reminders = self.choices_for_zone(choice_key.as_deref());
        if self.reminders != reminders {
            self.reminders = reminders;
            self.dirty = true;
        }
        self.dirty |= previous_error != self.log_error
            || previous_pace.is_some_and(|prior| prior != self.pace_report());
    }

    fn choices_for_zone(&self, build: Option<&str>) -> Vec<Reminder> {
        if self.tracker.guide.full_release() {
            return Vec::new();
        }
        let profile = self.state_path.as_deref();
        if let (true, Some(build), Some(profile), Some(zone)) = (
            self.log_error.is_none(),
            build,
            profile,
            self.tracker.zone.as_deref(),
        ) && let Ok(plans) = QuestPlans::load(profile)
        {
            return plans.reminders(
                build,
                zone,
                self.tracker.session_character(),
                self.tracker.detected_rewards(),
            );
        }
        Vec::new()
    }

    fn browse_log(&mut self, window: HWND, owner: HWND) {
        match log_setup::pick(owner) {
            Ok(Some(path)) => self.choose_log(window, path),
            Ok(None) => {}
            Err(error) => show_error(&error.to_string()),
        }
    }

    fn choose_log(&mut self, window: HWND, path: PathBuf) {
        if !path.is_file() || std::fs::File::open(&path).is_err() {
            show_error(
                "Could not read the selected log. Select an accessible Client.txt from the current game folder.",
            );
            return;
        }
        if let Err(error) = log_setup::save(self.state_path.as_deref(), &path) {
            show_error(&format!(
                "The log will be used for this run. Could not save its location. {error}"
            ));
        }
        self.set_log(path);
        if let Some(status) = &mut self.status_window {
            status.refresh_logs(&self.log.path);
        }
        self.poll_log(window);
    }
    fn set_log(&mut self, path: PathBuf) {
        self.reward_history = None;
        (self.reward_history, self.history_status) = start_reward_history(
            &path,
            self.state_path.as_deref(),
            self.preview || self.tracker.live_log(),
        );
        let log = ClientLog::new(path);
        self.log = if self.tracker.live_log() {
            log.live_only()
        } else {
            log
        };
        self.last_detected_zone = None;
        self.pace = PaceSession::default();
        self.last_log_event = EventKind::None;
        self.tracker.apply_log(Update {
            replay: false,
            events: vec![Event::Login],
        });
        self.guidance.clear_equipped();
        self.guidance.clear();
        self.clear_hover();
        self.dirty = true;
    }

    fn update_notices(&mut self) {
        if self.details.resume.as_ref().is_some_and(|notice| {
            self.tracker
                .session_character()
                .is_none_or(|name| !name.eq_ignore_ascii_case(&notice.details.character))
        }) {
            self.details.resume = None;
            self.dirty = true;
        }
        if let Some(details) = self.tracker.take_resume() {
            self.details.resume = Some(ResumeNotice {
                details,
                expires: None,
            });
            self.clear_hover();
            self.dirty = true;
        }
        let review = self.tracker.review_act().and_then(|(act, character)| {
            let group = usize::from(act.checked_sub(1)?);
            // A detached preview has no scoped release checklist. Group 4 in
            // its in-memory checklist belongs to the Early Access Interludes.
            if act > self.tracker.guide.campaign_acts()
                || (self.state_path.is_none() && self.tracker.guide.full_release())
            {
                return None;
            }
            let path = self
                .state_path
                .as_deref()
                .map(|path| paired_file(path, "rewards"));
            let observed = self.tracker.detected_rewards();
            let preview_count = self
                .preview
                .then(|| rewards_window::preview_unconfirmed(observed, character, group))
                .flatten();
            let count = if let Some(count) = preview_count {
                count
            } else {
                rewards::unconfirmed(path.as_deref(), observed, character, group).ok()?
            };
            (count > 0).then(|| RewardReview {
                group,
                character: character.to_owned(),
                count,
            })
        });
        if self.details.review != review {
            self.details.review = review;
            self.dirty = true;
        }
    }

    fn persist(&mut self) {
        self.save_failed = self
            .state_path
            .as_deref()
            .is_some_and(|path| storage::write(path, &self.tracker.progress()).is_err());
    }

    fn place(&mut self, window: HWND, game: Option<HWND>, foreground: HWND) {
        let game = game.filter(|game| self.prefs.pin || *game == foreground);
        let Some(game) =
            game.and_then(|game| game_bounds(game).map(|bounds| visible_game_bounds(game, bounds)))
        else {
            if self.anchor.take().is_some() {
                unsafe {
                    ShowWindow(self.task_window, SW_HIDE);
                    if !self.pin_window.is_null() {
                        ShowWindow(self.pin_window, SW_HIDE);
                    }
                    if !self.lock_window.is_null() {
                        ShowWindow(self.lock_window, SW_HIDE);
                    }
                    ShowWindow(window, SW_HIDE);
                }
            }
            return;
        };
        // A drag saves its offset from this anchor, so personal offsets stay relative to the
        // placement the player chose in Settings.
        let anchor = self.prefs.position_anchor;
        self.anchor = Some(hud_anchor(anchor, game));
        let (x, y) = hud_origin(anchor, self.prefs.position_offset, game, self.height);
        let mut current = RECT::default();
        if unsafe { IsWindowVisible(window) != 0 && GetWindowRect(window, &mut current) != 0 }
            && (current.left, current.top) == (x, y)
        {
            return;
        }
        unsafe {
            SetWindowPos(
                window,
                HWND_TOPMOST,
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        };
        self.position_tasks(window, true);
    }

    fn position_tasks(&self, header: HWND, show: bool) {
        if self.task_window.is_null() {
            return;
        }
        let mut rect = RECT::default();
        unsafe {
            if GetWindowRect(header, &mut rect) != 0 {
                let flags = SWP_NOSIZE
                    | SWP_NOACTIVATE
                    | SWP_NOZORDER
                    | if show { SWP_SHOWWINDOW } else { 0 };
                SetWindowPos(
                    self.task_window,
                    null_mut(),
                    rect.left,
                    rect.top + self.action_end,
                    0,
                    0,
                    flags,
                );
                if !self.pin_window.is_null() && self.pin.is_some() {
                    SetWindowPos(
                        self.pin_window,
                        null_mut(),
                        rect.left,
                        rect.top + self.body_end,
                        0,
                        0,
                        flags,
                    );
                }
            }
            self.position_lock_target(header, show);
        }
    }

    /// Keeps the padlock target exactly over the drawn glyph, and on screen only while the
    /// HUD or preview is locked and visible.
    fn position_lock_target(&self, header: HWND, show: bool) {
        if self.lock_window.is_null() {
            return;
        }
        let mut rect = RECT::default();
        unsafe {
            let visible = self.shows_lock_target(show || IsWindowVisible(header) != 0)
                && GetWindowRect(header, &mut rect) != 0;
            if !visible {
                if GetCapture() == self.lock_window {
                    ReleaseCapture();
                }
                if IsWindowVisible(self.lock_window) != 0 {
                    ShowWindow(self.lock_window, SW_HIDE);
                }
                return;
            }
            SetWindowPos(
                self.lock_window,
                null_mut(),
                rect.left + LOCK.left,
                rect.top + LOCK.top,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
            );
        }
    }

    fn render(&mut self, window: HWND) -> io::Result<()> {
        let surface = Surface::new()?;
        self.draw(&surface);
        surface.apply_alpha(self.height, self.prefs.background_alpha());
        if self.shows_lock_target(true) {
            // The padlock target draws the glyph square itself. Leaving those pixels empty in
            // the header keeps a dimmed backdrop from being composited twice.
            let glyph = surface.take(LOCK);
            surface.display(window, 0, self.action_end)?;
            surface.restore(LOCK, &glyph);
            surface.floor_alpha(LOCK);
            surface.display_rect(self.lock_window, LOCK)?;
        } else {
            surface.display(window, 0, self.action_end)?;
        }
        surface.display(
            self.task_window,
            self.action_end,
            self.body_end - self.action_end,
        )?;
        if self.pin.is_some() {
            surface.display(self.pin_window, self.body_end, PIN_HEIGHT)?;
            if unsafe { IsWindowVisible(window) } != 0 {
                unsafe { ShowWindow(self.pin_window, SW_SHOWNOACTIVATE) };
            }
        } else if !self.pin_window.is_null() {
            unsafe { ShowWindow(self.pin_window, SW_HIDE) };
        }
        self.position_tasks(window, false);
        self.dirty = false;
        Ok(())
    }

    fn draw(&mut self, surface: &Surface) {
        let page = &self.tracker.guide.pages[self.tracker.page];
        let dc = surface.dc;
        let masked = self.masked_guide();
        let reveal = self.reveal();
        let cleanup = self.tracker.cleanup_stop();
        let title = if cleanup.is_some() {
            "Reward Cleanup"
        } else if self.tracker.atlas() {
            "Endgame"
        } else if masked {
            "Campaign guide"
        } else {
            &page.title
        };
        let fold = self.fold_control();
        let warning = self.save_failed || self.log_error.is_some();
        let title_inset = if warning { 30 } else { 4 };
        let title_width = (fold.left - title_inset - 166).max(1);
        let title_line = measure_text(dc, "A", WIDTH, Font::Label, 17);
        let separate_title = measure_text(dc, title, title_width, Font::Label, 17) > title_line;
        let title_height = if separate_title {
            measure_text(dc, title, WIDTH - 32, Font::Label, 17).min(54)
        } else {
            0
        };
        self.header_height = HEADER_HEIGHT + title_height;
        let compact = self.prefs.compact;
        let next = self.tracker.next_objective();
        let primary = next.as_ref().map(|objective| objective.index);
        let destination = primary.and_then(|index| self.tracker.objective_destination(index));
        let route_destination = next
            .as_ref()
            .is_none_or(|objective| objective.optional)
            .then(|| self.tracker.completed_page_destination())
            .flatten();
        let mut action_end = self.header_height;
        let mut resume_lines = Vec::new();
        let route_return = cleanup
            .is_none()
            .then(|| self.tracker.route_return())
            .flatten();
        let detour = (cleanup.is_none() && !self.tracker.holding_edition_destination())
            .then(|| self.tracker.detour_status())
            .flatten()
            .or_else(|| route_return.map(|(target, _)| (target, true)));
        let concise_resume =
            masked || compact || (detour.is_some() && self.details.review.is_some());
        self.details.resume_rect = None;
        if let Some(notice) = self.details.resume.as_ref().filter(|_| cleanup.is_none()) {
            let resume = &notice.details;
            let mut y = action_end + 28;
            for (label, value) in [
                (
                    "Last",
                    resume
                        .last
                        .as_deref()
                        .unwrap_or("No confirmed objective yet"),
                ),
                (
                    "Next",
                    resume
                        .next
                        .as_deref()
                        .unwrap_or("Check the current guide page"),
                ),
            ]
            .into_iter()
            .chain(resume.errand.as_deref().map(|errand| ("Town", errand)))
            .take(if concise_resume { 0 } else { 3 })
            {
                let text = format!("{label} · {value}");
                let bottom = y + measure(dc, &text, WIDTH - 42).min(36) + 2;
                resume_lines.push((box_at(17, y, WIDTH - 20, bottom), text));
                y = bottom;
            }
            let end = if concise_resume {
                action_end + 27
            } else {
                y + 8
            };
            self.details.resume_rect = Some(box_at(0, action_end, WIDTH, end));
            action_end = end;
        }
        self.details.review_rect = self
            .details
            .review
            .as_ref()
            .filter(|_| cleanup.is_none())
            .map(|_| {
                let top = action_end;
                action_end += 27;
                box_at(0, top, WIDTH, action_end)
            });
        self.details.detour_rect = (detour.is_some() || cleanup.is_some()).then(|| {
            let top = action_end;
            action_end += 27;
            box_at(0, top, WIDTH, action_end)
        });
        self.details.spoiler_rect = self.tracker.route_options().spoiler_light.then(|| {
            let top = action_end;
            action_end += 27;
            box_at(0, top, WIDTH, action_end)
        });
        let landmark = self.tracker.landmark();
        if self
            .details
            .landmark
            .as_ref()
            .is_some_and(|(id, _)| landmark.as_ref().is_none_or(|hint| hint.id != id))
        {
            self.details.landmark = None;
        }
        let landmark_mode = self.details.landmark.as_ref().map(|(_, mode)| *mode);
        self.details.landmark_rect = landmark.as_ref().map(|_| {
            let top = action_end;
            action_end += 27;
            box_at(0, top, WIDTH, action_end)
        });
        let landmark_detail = landmark.as_ref().zip(landmark_mode).map(|(hint, mode)| {
            let detail = hint.detail(mode == LandmarkMode::Recovery);
            let height = measure(dc, detail.direction, WIDTH - 50);
            (detail, height)
        });
        let landmark_space = landmark_detail.as_ref().map_or(0, |(detail, height)| {
            height + if detail.destination.is_some() { 53 } else { 34 }
        });
        let town_count = cleanup
            .is_none()
            .then(|| self.tracker.town_visit())
            .flatten()
            .map(|visit| visit.errands.len());
        self.details.town_rect = town_count.filter(|count| *count > 0 || !compact).map(|_| {
            let top = action_end;
            action_end += 27;
            box_at(0, top, WIDTH, action_end)
        });
        let boss_prep = self.tracker.boss_prep();
        if self
            .details
            .open_boss_prep
            .as_deref()
            .is_some_and(|id| boss_prep.is_none_or(|(current, _)| current != id))
        {
            self.details.open_boss_prep = None;
        }
        self.details.boss_prep_rect = boss_prep.map(|_| {
            let top = action_end;
            action_end += 27;
            box_at(0, top, WIDTH, action_end)
        });
        let boss_lines = boss_prep
            .filter(|(id, _)| self.details.open_boss_prep.as_deref() == Some(*id))
            .map(|(_, card)| {
                let mut rows = vec![
                    (card.encounter.clone(), TEXT, Font::Label, 17),
                    (format!("Watch for · {}", card.cue), TEXT, Font::Body, 14),
                    (
                        format!("Respond · {}", card.response),
                        ACCENT,
                        Font::Label,
                        14,
                    ),
                    (format!("On retry · {}", card.retry), TEXT, Font::Body, 14),
                ];
                if let Some(tip) = &card.prep {
                    rows.push((format!("Optional prep · {tip}"), TEXT, Font::Body, 14));
                }
                rows.push((
                    format!("Early Access {} · {}", card.patch, card.source.name),
                    MUTED,
                    Font::Body,
                    12,
                ));
                rows.into_iter()
                    .map(|(text, color, font, size)| {
                        let height = measure_text(dc, &text, WIDTH - 40, font, size) + 3;
                        (text, color, font, size, height)
                    })
                    .collect::<Vec<_>>()
            });
        let boss_space = boss_lines
            .as_ref()
            .map_or(0, |rows| 20 + rows.iter().map(|row| row.4).sum::<i32>());
        self.details.ascendancy_rect = self.tracker.show_ascendancy_link().then(|| {
            let top = action_end;
            action_end += 27;
            box_at(0, top, WIDTH, action_end)
        });
        // Lead with the next action even when several notices arrive together.
        // A return or cleanup trip already uses its notice as the primary destination.
        let objective_first = cleanup.is_none() && route_return.is_none();
        let deferred_height = if objective_first {
            action_end - self.header_height
        } else {
            0
        };
        self.action_end = action_end - deferred_height;
        let body_limit = MAX_HEIGHT - PIN_HEIGHT - 26 - deferred_height;
        self.rows.clear();
        let mut y = self.action_end + 3;
        let mut objectives: Vec<_> = self
            .tracker
            .objectives()
            .filter(|objective| {
                cleanup.is_none()
                    && route_return.is_none()
                    && (!compact || Some(objective.index) == primary)
            })
            .collect();
        // Keep the active instruction above checked rows without changing the objective IDs.
        if let Some(position) = objectives
            .iter()
            .position(|step| Some(step.index) == primary)
        {
            objectives[..=position].rotate_right(1);
        }
        let next_line = if cleanup.is_some() {
            None
        } else if let Some((_, objective)) = route_return {
            objective.map(|text| {
                (
                    if masked {
                        "Return to the saved story objective."
                    } else {
                        text
                    }
                    .to_owned(),
                    false,
                )
            })
        } else if self.tracker.atlas() {
            Some(("Campaign guide paused".into(), false))
        } else if self.tracker.holding_edition_destination() {
            Some((
                if masked {
                    "Follow the story quest in game."
                } else {
                    "Take the ship from Kingsmarch to Oriath Harbour."
                }
                .into(),
                false,
            ))
        } else if let Some(zone) = route_destination {
            Some((
                if masked {
                    "Follow the story marker to continue.".into()
                } else {
                    format!("Continue to {zone}")
                },
                true,
            ))
        } else if primary.is_none() {
            let count = self.tracker.guide.pages.len();
            let state = if objectives.is_empty() && self.tracker.objectives().next().is_none() {
                "No objectives for this preset"
            } else {
                "All objectives checked"
            };
            Some((
                if self.tracker.page + 1 < count {
                    format!("{state} · ] View next guide page")
                } else {
                    state.into()
                },
                false,
            ))
        } else if compact && !masked && landmark.is_none() {
            destination.map(|zone| (format!("Destination · {zone}"), false))
        } else {
            None
        };
        let travel = next_line.as_ref().filter(|(_, is_travel)| *is_travel);
        let travel_bounds = travel.map(|_| {
            let bounds = box_at(16, y + 3, WIDTH - 16, y + 27);
            y += 27;
            bounds
        });
        for objective in &objectives {
            let is_next = Some(objective.index) == primary;
            let width = WIDTH - objective_text_x(objective.optional, is_next) - 18;
            let font = objective_font(objective.checked, is_next);
            let text = guide_row_text(&self.tracker, objective, masked, reveal);
            let height = measure_text(dc, text, width, font, 15).min(108) + 8;
            if y + height + landmark_space + boss_space > body_limit {
                break;
            }
            self.rows
                .push((objective.index, box_at(10, y, WIDTH - 10, y + height)));
            y += height;
        }
        // The compact destination row only adds a zone that no drawn objective row already
        // names. Match the text as displayed, so a spoiler hint or a row cut by the height
        // limit never hides the destination.
        let next_line = next_line.filter(|(text, is_travel)| {
            *is_travel
                || !destination.is_some_and(|zone| {
                    *text == format!("Destination · {zone}")
                        && objectives.iter().any(|objective| {
                            self.rows.iter().any(|(index, _)| *index == objective.index)
                                && objective_names_zone(
                                    guide_row_text(&self.tracker, objective, masked, reveal),
                                    zone,
                                )
                        })
                })
        });
        let next_bounds = next_line
            .as_ref()
            .filter(|(_, is_travel)| !*is_travel)
            .map(|_| {
                let top = y;
                y += 22;
                box_at(16, top, WIDTH - 16, y)
            });
        if deferred_height > 0 {
            let offset = y - self.header_height;
            for (bounds, _) in &mut resume_lines {
                bounds.top += offset;
                bounds.bottom += offset;
            }
            for rect in [
                &mut self.details.resume_rect,
                &mut self.details.review_rect,
                &mut self.details.detour_rect,
                &mut self.details.spoiler_rect,
                &mut self.details.landmark_rect,
                &mut self.details.town_rect,
                &mut self.details.boss_prep_rect,
                &mut self.details.ascendancy_rect,
            ]
            .into_iter()
            .flatten()
            {
                rect.top += offset;
                rect.bottom += offset;
            }
            y += deferred_height;
        }
        let body_limit = body_limit + deferred_height;
        let cleanup_body = cleanup.map(|(trip, _, reward)| {
            use crate::reward_cleanup::directions;
            let text = if masked {
                "Open the saved cleanup trip to reveal its directions.".into()
            } else if let Some(route) = directions(reward.id) {
                let here = self.tracker.zone.as_deref().is_some_and(|zone| {
                    let title = self
                        .tracker
                        .guide
                        .find(zone)
                        .map(|index| self.tracker.guide.pages[index].title.as_str());
                    crate::reward_cleanup::at_stop(reward.id, zone, title, &route)
                });
                if here {
                    route.claim.to_owned()
                } else if trip.via_alternative {
                    route.alternative.into()
                } else {
                    format!(
                        "Use the {} waypoint if unlocked. Open the trip for directions.",
                        route.waypoint
                    )
                }
            } else {
                "Use the act map to locate this reward. Open the trip to review the claim.".into()
            };
            let top = y + 3;
            y = top + measure(dc, &text, WIDTH - 34).min(64) + 9;
            (box_at(17, top, WIDTH - 17, y), text)
        });
        let landmark_body = landmark_detail.map(|(detail, height)| {
            let top = y + 4;
            y += landmark_space;
            (box_at(8, top, WIDTH - 8, y), detail, height)
        });
        let boss_body = boss_lines.map(|rows| {
            let top = y + 4;
            y += boss_space;
            (box_at(8, top, WIDTH - 8, y), rows)
        });
        let timer_line = self
            .timer_line
            .as_deref()
            .filter(|_| self.prefs.timer_hud && y + 22 <= body_limit)
            .map(|text| {
                let bounds = box_at(16, y + 2, WIDTH - 16, y + 22);
                y += 22;
                (bounds, text)
            });
        let mut choices = Vec::new();
        for reminder in self
            .reminders
            .iter()
            .filter(|_| cleanup.is_none() && !masked)
        {
            let start = y + 3;
            let end = start
                + 23
                + if compact {
                    0
                } else {
                    measure(dc, &reminder.reason, WIDTH - 43).min(35)
                };
            if end > body_limit {
                break;
            }
            y = end;
            choices.push((box_at(9, start, WIDTH - 9, y), reminder));
        }
        let guidance_start = y + 5;
        let hint = if cleanup.is_none()
            && self.prefs.screen_guidance_beta
            && guidance_start + 72 < body_limit
        {
            self.guidance.hint.as_ref()
        } else {
            None
        };
        self.details.hint_rect = hint.map(|hint| {
            let text_height = measure_text(dc, &hint.text, WIDTH - 37, Font::Label, 15);
            y = guidance_start + 8 + text_height.min(58);
            box_at(12, guidance_start, WIDTH - 12, y + 4)
        });
        let help = self
            .details
            .explanation
            .as_ref()
            .filter(|_| y + 158 < body_limit)
            .map(|text| {
                let start = y + 7;
                y = start + 29 + measure(dc, text, WIDTH - 52).min(120);
                (box_at(8, start, WIDTH - 8, y), text)
            });
        let pace_line = (self.prefs.pace.show && y + 22 <= body_limit).then(|| {
            let bounds = box_at(16, y + 2, WIDTH - 16, y + 22);
            y += 22;
            (bounds, self.pace_report().compact(self.prefs.pace))
        });
        let stacked_notices = compact
            && [
                self.details.resume_rect,
                self.details.review_rect,
                self.details.detour_rect,
            ]
            .into_iter()
            .flatten()
            .count()
                > 1;
        let edition_notice = if self.details.lock_notice.is_some() {
            Some(if self.preview {
                PREVIEW_LOCK_NOTICE
            } else {
                LOCK_NOTICE
            })
        } else if cleanup.is_some() || masked {
            None
        } else if self.preview && self.tracker.tasks_locked {
            // A locked preview cannot be dragged, so keep its unlock path in view.
            Some(PREVIEW_LOCK_NOTICE)
        } else if self.preview {
            Some("Manual guide · Drag to position · [ ] Browse · Esc close")
        } else if stacked_notices {
            None
        } else {
            self.tracker.guide.coverage_notice.as_deref()
        };
        let coverage = edition_notice
            .into_iter()
            .chain(
                self.tracker
                    .campaign_notice()
                    .or(page.review_notice.as_deref())
                    .filter(|_| {
                        cleanup.is_none()
                            && !masked
                            && (self.tracker.atlas() || !self.tracker.holding_edition_destination())
                    }),
            )
            .take(((body_limit - y) / 16).max(0) as usize)
            .map(|notice| {
                let bounds = box_at(16, y + 5, WIDTH - 16, y + 21);
                y += 16;
                (bounds, notice)
            })
            .collect::<Vec<_>>();
        self.body_end = y + 6;
        self.height = self.body_end + if self.pin.is_some() { PIN_HEIGHT } else { 0 };
        debug_assert!(self.height <= MAX_HEIGHT);
        fill(dc, box_at(0, 0, WIDTH, self.height), MASK);
        let (label, count) = if cleanup.is_some() {
            ("Trip".into(), String::new())
        } else if self.tracker.atlas() {
            ("Atlas".into(), String::new())
        } else {
            (
                format!("Act {}", page.act),
                format!(
                    "{} of {}",
                    self.tracker.page + 1,
                    self.tracker.guide.pages.len()
                ),
            )
        };
        let line = DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS;
        draw_label(
            dc,
            box_at(14, 4, 61, 33),
            &label,
            ACCENT,
            14,
            Font::Label,
            line,
        );
        draw_label(
            dc,
            box_at(65, 4, 109, 33),
            &count,
            MUTED,
            12,
            Font::Body,
            line,
        );
        let [settings, follow] = self.header_settings_and_follow();
        let pin = self.pin_control();
        // Locked: a static lock glyph replaces the hover toolbar, so nothing moves on hover.
        let header_right = if self.hover {
            fold.left
        } else if self.tracker.tasks_locked {
            LOCK.left
        } else {
            WIDTH - 14
        };
        let title_right = header_right - title_inset;
        let (title_rect, title_style) = if separate_title {
            (
                box_at(16, 32, WIDTH - 16, self.header_height),
                DT_WORDBREAK | DT_END_ELLIPSIS,
            )
        } else {
            (box_at(166, 4, title_right, 33), line)
        };
        draw_label(dc, title_rect, title, TEXT, 17, Font::Label, title_style);
        if self.hover {
            let (following, follow_color) = if self.tracker.follow {
                ("⟳", ACCENT)
            } else {
                ("▷", TEXT)
            };
            for (rect, glyph, color) in [
                (
                    PREVIOUS,
                    "‹",
                    if self.tracker.page > 0 { TEXT } else { DONE },
                ),
                (
                    NEXT,
                    "›",
                    if self.tracker.page + 1 < self.tracker.guide.pages.len() {
                        TEXT
                    } else {
                        DONE
                    },
                ),
                (settings, "⚙", TEXT),
                (follow, following, follow_color),
                (fold, if compact { "+" } else { "−" }, TEXT),
                (CLOSE, "×", TEXT),
            ] {
                draw_label(dc, rect, glyph, color, 19, Font::Body, line | DT_CENTER);
            }
            if self.prefs.screen_guidance_beta {
                let color = if self.guidance.link.build.is_some() {
                    ACCENT
                } else {
                    TEXT
                };
                draw_label(dc, INFO, "ⓘ", color, 19, Font::Body, line | DT_CENTER);
            }
            let pin_label = if detour.is_some_and(|(_, returning)| !returning) {
                "↶"
            } else {
                "Pin"
            };
            draw_label(
                dc,
                pin,
                pin_label,
                ACCENT,
                14,
                Font::Label,
                line | DT_CENTER,
            );
            draw_lock(dc, self.tracker.tasks_locked);
        } else if self.tracker.tasks_locked {
            draw_lock(dc, true);
        }
        if warning {
            draw_label(
                dc,
                box_at(title_right, 4, header_right - 4, 33),
                "⚠",
                ACCENT,
                16,
                Font::Body,
                line | DT_RIGHT,
            );
        }
        if let Some((bounds, timer)) = timer_line {
            draw_label(dc, bounds, timer, MUTED, 13, Font::Body, line);
        }
        if let Some((bounds, pace)) = pace_line {
            draw_label(dc, bounds, &pace, TEXT, 13, Font::Body, line);
        }
        for (bounds, notice) in coverage {
            draw_label(dc, bounds, notice, MUTED, 12, Font::Body, line);
        }
        if let (Some(bounds), Some((next, is_travel))) = (travel_bounds.or(next_bounds), next_line)
        {
            let (color, size, font) = if is_travel {
                (ACCENT, 15, Font::Label)
            } else {
                (MUTED, 13, Font::Body)
            };
            draw_label(dc, bounds, &next, color, size, font, line);
        }
        if let Some(pin) = &self.pin {
            fill(
                dc,
                box_at(0, self.body_end, WIDTH, self.body_end + 1),
                rgb(66, 62, 56),
            );
            draw_label(
                dc,
                box_at(16, self.body_end + 1, WIDTH - 16, self.height),
                &pin.line(),
                TEXT,
                14,
                Font::Body,
                line,
            );
        }
        let locked = self.tracker.tasks_locked;
        let notice_right = if locked { WIDTH - 16 } else { WIDTH - 45 };
        let affordance = |rect: RECT, glyph, color, size| {
            if !locked {
                draw_label(
                    dc,
                    box_at(WIDTH - 42, rect.top, WIDTH - 15, rect.bottom),
                    glyph,
                    color,
                    size,
                    Font::Body,
                    line | DT_CENTER,
                );
            }
        };
        if let (Some(rect), Some(notice)) = (self.details.resume_rect, &self.details.resume) {
            fill(dc, rect, rgb(26, 30, 36));
            let title = match (concise_resume && !masked, &notice.details.last) {
                (true, Some(last)) => format!("Resume {} · Last: {last}", notice.details.character),
                _ => format!("Resume {}", notice.details.character),
            };
            draw_label(
                dc,
                box_at(17, rect.top + 4, notice_right, rect.top + 25),
                &title,
                ACCENT,
                15,
                Font::Label,
                line,
            );
            affordance(box_at(0, rect.top + 4, WIDTH, rect.top + 25), "×", TEXT, 20);
            for (bounds, text) in resume_lines {
                draw_label(
                    dc,
                    bounds,
                    &text,
                    TEXT,
                    14,
                    Font::Body,
                    DT_WORDBREAK | DT_END_ELLIPSIS,
                );
            }
        }
        if let (Some(rect), Some(review)) = (self.details.review_rect, &self.details.review) {
            fill(dc, rect, rgb(42, 35, 28));
            let plural = if review.count == 1 { "" } else { "s" };
            let text = format!(
                "Act {} · {} permanent reward{plural} unconfirmed",
                review.group + 1,
                review.count
            );
            draw_label(
                dc,
                box_at(17, rect.top, notice_right, rect.bottom),
                &text,
                ACCENT,
                14,
                Font::Label,
                line,
            );
            affordance(rect, "›", ACCENT, 19);
        }
        if let (Some(rect), Some((trip, index, reward))) = (self.details.detour_rect, cleanup) {
            fill(dc, rect, rgb(38, 35, 30));
            let text = format!(
                "Stop {}/{} · {}",
                index + 1,
                trip.stops.len(),
                if masked {
                    "Permanent reward"
                } else {
                    reward.source
                },
            );
            draw_label(
                dc,
                box_at(17, rect.top, notice_right, rect.bottom),
                &text,
                ACCENT,
                14,
                Font::Label,
                line,
            );
            affordance(rect, "›", ACCENT, 19);
        }
        if let Some((rect, text)) = cleanup_body {
            draw_label(dc, rect, &text, TEXT, 15, Font::Body, DT_WORDBREAK);
        }
        if let (Some(rect), Some((location, returning))) = (self.details.detour_rect, detour) {
            fill(dc, rect, rgb(38, 35, 30));
            let location = if masked {
                "the saved guide page"
            } else {
                location
            };
            let (text, right) = if route_return.is_some() && locked {
                (format!("Return to {location}"), WIDTH - 20)
            } else if route_return.is_some() {
                fill(
                    dc,
                    box_at(WIDTH - 116, rect.top + 3, WIDTH - 13, rect.bottom - 3),
                    rgb(67, 56, 41),
                );
                draw_label(
                    dc,
                    box_at(WIDTH - 116, rect.top, WIDTH - 13, rect.bottom),
                    "Follow here",
                    TEXT,
                    13,
                    Font::Label,
                    line | DT_CENTER,
                );
                (format!("Return to {location}"), WIDTH - 126)
            } else if returning {
                (
                    format!("Return to {location} to resume following"),
                    WIDTH - 20,
                )
            } else if locked {
                (format!("Pinned route · {location}"), WIDTH - 20)
            } else {
                (format!("Resume route · {location}"), WIDTH - 20)
            };
            draw_label(
                dc,
                box_at(17, rect.top, right, rect.bottom),
                &text,
                ACCENT,
                14,
                Font::Label,
                line,
            );
        }
        if let Some(rect) = self.details.spoiler_rect {
            fill(dc, rect, rgb(34, 39, 46));
            let hint = match reveal {
                Some(Reveal::Page) => "Page revealed",
                Some(Reveal::Hint(_)) if locked => "Current hint revealed",
                _ if locked => "Spoiler light · Details hidden",
                Some(Reveal::Hint(index)) if primary == Some(index) => "Hide hint",
                _ if primary.is_some() => "Reveal next hint",
                _ => "Spoiler light",
            };
            draw_label(
                dc,
                box_at(17, rect.top, WIDTH / 2, rect.bottom),
                hint,
                ACCENT,
                14,
                Font::Label,
                line,
            );
            if !locked {
                draw_label(
                    dc,
                    box_at(WIDTH / 2 + 9, rect.top, WIDTH - 16, rect.bottom),
                    if masked {
                        "Reveal page"
                    } else {
                        "Hide page details"
                    },
                    ACCENT,
                    14,
                    Font::Label,
                    line,
                );
            }
        }
        if let (Some(rect), Some(hint)) = (self.details.landmark_rect, landmark) {
            fill(dc, rect, rgb(34, 39, 46));
            let label = if locked {
                if hint.returning {
                    "Backtracking help"
                } else {
                    "Landmark hint"
                }
            } else if landmark_mode.is_some() {
                "Hide landmark"
            } else if masked {
                "Reveal landmark"
            } else if hint.returning {
                "Backtracking help"
            } else {
                "Landmark hint"
            };
            let show_switch =
                !locked && landmark_mode.is_some() && hint.patch_matches && !hint.returning;
            draw_label(
                dc,
                box_at(17, rect.top, WIDTH / 2, rect.bottom),
                label,
                ACCENT,
                14,
                Font::Label,
                line,
            );
            if show_switch {
                let switch = match landmark_mode {
                    Some(LandmarkMode::Recovery) => "Show cue",
                    _ => "Cue doesn't match",
                };
                draw_label(
                    dc,
                    box_at(WIDTH / 2 + 9, rect.top, WIDTH - 16, rect.bottom),
                    switch,
                    ACCENT,
                    14,
                    Font::Label,
                    line,
                );
            }
        }
        if let Some((bounds, detail, height)) = landmark_body {
            fill(dc, bounds, rgb(29, 34, 41));
            let text_top = bounds.top + 7;
            let mut bottom = text_top + height;
            draw_label(
                dc,
                box_at(17, text_top, WIDTH - 33, bottom),
                detail.direction,
                TEXT,
                14,
                Font::Body,
                DT_WORDBREAK,
            );
            if let Some(destination) = detail.destination {
                draw_label(
                    dc,
                    box_at(17, bottom, WIDTH - 17, bottom + 19),
                    &format!("Destination · {destination}"),
                    ACCENT,
                    13,
                    Font::Label,
                    line,
                );
                bottom += 19;
            }
            draw_label(
                dc,
                box_at(17, bottom, WIDTH - 17, bottom + 18),
                &detail.scope,
                MUTED,
                12,
                Font::Body,
                line,
            );
        }
        if let Some(rect) = self.details.ascendancy_rect {
            fill(dc, rect, rgb(34, 39, 46));
            draw_label(
                dc,
                box_at(17, rect.top, WIDTH - 17, rect.bottom),
                if locked {
                    "Ascendancy Trials"
                } else {
                    "Ascendancy Trials  ›"
                },
                ACCENT,
                14,
                Font::Label,
                line,
            );
        }
        if let Some(rect) = self.details.boss_prep_rect {
            fill(dc, rect, rgb(34, 39, 46));
            let label = if locked {
                "Boss preparation"
            } else if self.details.open_boss_prep.is_some() {
                "Hide boss tips"
            } else if masked {
                "Reveal boss tips"
            } else {
                "Boss preparation"
            };
            draw_label(
                dc,
                box_at(17, rect.top, WIDTH - 16, rect.bottom),
                label,
                ACCENT,
                14,
                Font::Label,
                line,
            );
        }
        if let Some((bounds, rows)) = boss_body {
            fill(dc, bounds, rgb(29, 34, 41));
            let mut top = bounds.top + 7;
            for (text, color, font, size, height) in rows {
                draw_label(
                    dc,
                    box_at(20, top, WIDTH - 20, top + height),
                    &text,
                    color,
                    size,
                    font,
                    DT_WORDBREAK,
                );
                top += height;
            }
        }
        if let (Some(rect), Some(count)) = (self.details.town_rect, town_count) {
            fill(dc, rect, rgb(38, 43, 51));
            let text = match count {
                0 => "Town errands · Vendor searches".into(),
                1 => "Town errands · 1 ready hand-in".into(),
                _ => format!("Town errands · {count} ready hand-ins"),
            };
            draw_label(
                dc,
                box_at(17, rect.top, notice_right, rect.bottom),
                &text,
                TEXT,
                14,
                Font::Label,
                line,
            );
            affordance(rect, "›", ACCENT, 19);
        }
        for ((index, rect), objective) in self.rows.iter().zip(objectives) {
            let done = objective.checked;
            let is_next = Some(*index) == primary;
            let text_x = objective_text_x(objective.optional, is_next);
            let color = if done {
                DONE
            } else if self.cursor == Some(*index) {
                ACCENT
            } else {
                TEXT
            };
            let mark = if done {
                "✓"
            } else if objective.optional {
                "Optional"
            } else if is_next {
                "Next"
            } else {
                "•"
            };
            let font = objective_font(done, is_next);
            if is_next && self.prefs.background_alpha() != 0 {
                fill(
                    dc,
                    box_at(rect.left, rect.top, rect.left + 2, rect.bottom),
                    ACCENT,
                );
            }
            draw_label(
                dc,
                box_at(16, rect.top + 5, text_x - 2, rect.bottom),
                mark,
                if done { DONE } else { ACCENT },
                if is_next || objective.optional {
                    13
                } else {
                    15
                },
                Font::Label,
                DT_SINGLELINE,
            );
            draw_label(
                dc,
                box_at(text_x, rect.top + 4, WIDTH - 18, rect.bottom),
                guide_row_text(&self.tracker, &objective, masked, reveal),
                color,
                15,
                font,
                DT_WORDBREAK | DT_END_ELLIPSIS,
            );
        }
        for (rect, reminder) in choices {
            fill(dc, rect, rgb(32, 35, 41));
            fill(
                dc,
                box_at(rect.left, rect.top, rect.left + 2, rect.bottom),
                ACCENT,
            );
            draw_label(
                dc,
                box_at(17, rect.top + 2, WIDTH - 20, rect.top + 22),
                &reminder.title,
                ACCENT,
                14,
                Font::Label,
                line,
            );
            if !compact {
                draw_label(
                    dc,
                    box_at(17, rect.top + 23, WIDTH - 20, rect.bottom),
                    &reminder.reason,
                    TEXT,
                    14,
                    Font::Body,
                    DT_WORDBREAK | DT_END_ELLIPSIS,
                );
            }
        }
        if let Some(hint) = hint {
            fill(
                dc,
                box_at(15, guidance_start, WIDTH - 15, guidance_start + 1),
                rgb(75, 62, 49),
            );
            draw_label(
                dc,
                box_at(
                    17,
                    guidance_start + 7,
                    WIDTH - 20,
                    self.details.hint_rect.unwrap().bottom,
                ),
                &hint.text,
                ACCENT,
                15,
                Font::Label,
                DT_WORDBREAK,
            );
        }
        if let Some((rect, text)) = help {
            fill(dc, rect, rgb(26, 30, 36));
            fill(
                dc,
                box_at(rect.left, rect.top, rect.left + 2, rect.bottom),
                ACCENT,
            );
            draw_label(
                dc,
                box_at(18, rect.top + 4, WIDTH - 20, rect.top + 25),
                if self
                    .details
                    .hover
                    .is_some_and(|(target, _)| target == HoverTarget::Pin)
                {
                    "Detour"
                } else {
                    "Why am I seeing this?"
                },
                ACCENT,
                14,
                Font::Label,
                line,
            );
            draw_label(
                dc,
                box_at(18, rect.top + 24, WIDTH - 20, rect.bottom - 3),
                text,
                TEXT,
                14,
                Font::Body,
                DT_WORDBREAK,
            );
        }
    }
}

fn register_overlay_input(window: HWND, usage: u16, enable: bool) -> bool {
    let device = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: usage,
        dwFlags: if enable {
            RIDEV_INPUTSINK
        } else {
            RIDEV_REMOVE
        },
        hwndTarget: if enable { window } else { null_mut() },
    };
    unsafe { RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32) != 0 }
}

impl Guidance {
    fn stop(&mut self) {
        self.clear();
        self.show_highlight(None);
        self.link = Link::default();
        self.passive_path = None;
        self.clear_equipped();
        self.pending = None;
        self.due = None;
        self.key_held = false;
        self.click_held = false;
    }

    fn passive_key(&mut self, down: bool) -> bool {
        let pressed = down && !self.key_held;
        self.key_held = down;
        if !pressed
            || self.link.build.is_none()
            || game_window() != Some(unsafe { GetForegroundWindow() })
            || key_down(VK_CONTROL)
            || key_down(VK_MENU)
            || key_down(VK_SHIFT)
        {
            return false;
        }
        let dirty = self.clear();
        self.due = Some(Instant::now() + Duration::from_millis(300));
        dirty
    }

    fn clear(&mut self) -> bool {
        self.generation = self.generation.wrapping_add(1);
        self.evidence = None;
        self.hint.take().is_some()
    }

    fn clear_equipped(&mut self) {
        self.equipped = None;
        self.equipped_at = None;
    }

    fn explanation(&self, now: Instant, wall: SystemTime) -> Option<String> {
        self.hint.as_ref()?;
        let Some(evidence) = &self.evidence else {
            return Some(
                "Build guidance starts when you click i in PoE 2 or open the passive tree.".into(),
            );
        };
        let (panel, reason) = match evidence.panel {
            Some(Panel::SkillCutting) if evidence.recommendation => (
                "Skill Gemcutting",
                "The linked build calls for this gem. Its card was available, and the checked equipment did not contain it.",
            ),
            Some(Panel::SupportCutting) if evidence.recommendation => (
                "Support Gemcutting",
                "The linked build calls for this support on the selected skill. Its card was available, and the checked sockets for that skill did not contain it.",
            ),
            Some(Panel::SkillCutting) => (
                "Skill Gemcutting",
                "Compared available gem cards with the linked build and checked equipment.",
            ),
            Some(Panel::SupportCutting) => (
                "Support Gemcutting",
                "Checked the selected skill in the sidebar and compared its planned supports with the available cards.",
            ),
            Some(Panel::Skills) => (
                "Skills",
                "Read visible equipped skills and their supports for later Gemcutting checks.",
            ),
            Some(Panel::Passives) if evidence.recommendation => (
                "Passive tree",
                "Matched the build path to the visible tree and found a planned node next to an allocated node.",
            ),
            Some(Panel::Passives) => (
                "Passive tree",
                "Checked visible points and tried to align the linked build with the tree.",
            ),
            Some(Panel::Other) => (
                "Game screen",
                "The scan looked for Gemcutting, Skills, or the passive tree.",
            ),
            None => (
                "Scan attempt",
                "The screen check ended before a supported panel was read.",
            ),
        };
        let character = match (evidence.character.as_deref(), evidence.identified) {
            (Some(name), true) => format!("Character {name}"),
            (Some(name), false) => format!("Profile {name} · game character unverified"),
            (None, _) => "Character unverified".to_owned(),
        };
        let age = relative_age(now.saturating_duration_since(evidence.started));
        let mut text = format!("{panel} · {age}\n{character}\n{reason}");
        if matches!(
            evidence.panel,
            Some(Panel::SkillCutting | Panel::SupportCutting)
        ) {
            let skills_age = evidence.equipment_seen.map(|seen| {
                format!(
                    "Skills scan {}",
                    relative_age(now.saturating_duration_since(seen))
                )
            });
            let import_age = evidence.imported_at.map(|at| {
                format!(
                    "PoB import {}",
                    relative_age(wall.duration_since(at).unwrap_or_default())
                )
            });
            let equipment = skills_age.into_iter().chain(import_age).collect::<Vec<_>>();
            text.push('\n');
            if equipment.is_empty() {
                text.push_str("Equipment outside this panel is unverified.");
            } else {
                text.push_str(&equipment.join(" · "));
            }
        }
        Some(text)
    }

    fn start_scan(&mut self, game: Option<HWND>, passive_only: bool) {
        if self.pending.is_some() {
            return;
        }
        let foreground = unsafe { GetForegroundWindow() };
        let Some((game, bounds)) = game
            .filter(|game| *game == foreground)
            .and_then(|game| Some((game, game_bounds(game)?)))
        else {
            if !passive_only {
                self.hint = Some(Hint::text(
                    "Focus PoE 2, then click i to inspect the screen.",
                ));
            }
            return;
        };
        let Some(build) = self.link.build.clone() else {
            return;
        };
        self.clear();
        if !passive_only {
            self.hint = Some(Hint::text("Reading game screen..."));
        }
        if !self.highlight.is_null() {
            unsafe { ShowWindow(self.highlight, SW_HIDE) };
        }
        let (sender, receiver) = mpsc::channel();
        let window = game as isize;
        let path = self.passive_path.clone();
        let identified = self.logged_character.is_some();
        let character = self
            .logged_character
            .clone()
            .or_else(|| (!self.link.character.is_empty()).then(|| self.link.character.clone()))
            .or_else(|| self.reward_profile.clone());
        let lookup = character.clone();
        let started = Instant::now();
        thread::spawn(move || {
            let _ = sender.send(build_screen::read(
                window,
                bounds,
                path.as_deref(),
                &build,
                lookup.as_deref(),
            ));
        });
        self.pending = Some(PendingScan {
            receiver,
            bounds: bounds.into(),
            passive_only,
            generation: self.generation,
            started,
            character,
            identified,
        });
    }

    fn poll(&mut self, game: Option<HWND>, foreground: HWND) -> bool {
        let active = game == Some(foreground);
        let viewport = game.and_then(game_bounds).map(Bounds::from);
        let click = key_down(VK_LBUTTON);
        let clicked = click && !self.click_held;
        self.click_held = click;
        let mut dirty = false;
        if self.viewport != viewport {
            self.viewport = viewport;
            dirty |= self.clear();
        }
        if !active {
            self.due = None;
        }
        if self.due.is_some_and(|at| Instant::now() >= at) {
            self.due = None;
            self.start_scan(game, true);
        }
        if active && key_down(VK_ESCAPE) && self.hint.is_some() {
            dirty |= self.clear();
        }
        // A fresh UI action can move or dismiss the labelled target. Keep the text until the next scan.
        if active && clicked {
            self.clear_target();
        }
        if let Some(pending) = self.pending.as_ref() {
            let result = match pending.receiver.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => {
                    Some(Err(io::Error::other("The screen reader stopped.")))
                }
                Err(TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                let pending = self.pending.take().expect("received a pending scan result");
                if active
                    && Some(pending.bounds) == viewport
                    && pending.generation == self.generation
                {
                    if let Some(build) = &self.link.build {
                        let mut evidence = ScanEvidence {
                            started: pending.started,
                            character: pending.character,
                            identified: pending.identified,
                            panel: None,
                            recommendation: false,
                            equipment_seen: self.equipped_at,
                            imported_at: None,
                        };
                        match result {
                            Ok(scan) => {
                                let panel = scan.panel();
                                evidence.panel = Some(panel);
                                evidence.imported_at = scan.imported_at;
                                self.hint =
                                    scan.advise(build, &mut self.equipped, pending.passive_only);
                                evidence.recommendation =
                                    self.hint.as_ref().is_some_and(|hint| hint.target.is_some());
                                if panel == Panel::Skills && !pending.passive_only {
                                    self.equipped_at = Some(pending.started);
                                }
                            }
                            Err(error) if !pending.passive_only => {
                                self.hint =
                                    Some(Hint::text(format!("Screen check failed. {error}")));
                            }
                            Err(_) => {}
                        }
                        self.evidence = self.hint.as_ref().map(|_| evidence);
                        dirty = true;
                    }
                } else if let Some(hint) = self.hint.as_ref()
                    && hint.text == "Reading game screen..."
                {
                    dirty |= self.clear();
                }
            }
        }
        let mark = if active {
            self.hint
                .as_ref()
                .and_then(|hint| hint.target)
                .zip(viewport)
        } else {
            None
        };
        self.show_highlight(mark);
        dirty
    }

    fn clear_target(&mut self) {
        if let Some(hint) = &mut self.hint {
            hint.target = None;
        }
    }

    fn show_highlight(&mut self, highlight: Option<(Bounds, Bounds)>) {
        let Some((target, game)) = highlight else {
            if !self.highlight.is_null() {
                unsafe { ShowWindow(self.highlight, SW_HIDE) };
            }
            return;
        };
        if self.highlight.is_null() {
            self.highlight = new_highlight();
        }
        if self.highlight.is_null() {
            return;
        }
        let (x, y) = (
            (game.left + target.left - 5).max(game.left),
            (game.top + target.top - 4).max(game.top),
        );
        let width = (game.left + target.right + 5).min(game.right) - x;
        let height = (game.top + target.bottom + 4).min(game.bottom) - y;
        if width < 10 || height < 10 {
            return;
        }
        unsafe {
            let mut current = RECT::default();
            if GetWindowRect(self.highlight, &mut current) != 0
                && current.left == x
                && current.top == y
                && current.right - current.left == width
                && current.bottom - current.top == height
                && IsWindowVisible(self.highlight) != 0
            {
                return;
            }
            let outline = CreateRectRgn(0, 0, width, height);
            let middle = CreateRectRgn(3, 3, width - 3, height - 3);
            if !outline.is_null() && !middle.is_null() {
                CombineRgn(outline, outline, middle, RGN_DIFF);
                if SetWindowRgn(self.highlight, outline, 1) == 0 {
                    DeleteObject(outline);
                }
                SetWindowPos(
                    self.highlight,
                    HWND_TOPMOST,
                    x,
                    y,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            } else if !outline.is_null() {
                DeleteObject(outline);
            }
            if !middle.is_null() {
                DeleteObject(middle);
            }
        }
    }
}

fn relative_age(age: Duration) -> String {
    let seconds = age.as_secs();
    if seconds < 2 {
        "just now".into()
    } else if seconds < 60 {
        format!("{seconds}s ago")
    } else if seconds < 3600 {
        format!("{}m ago", seconds / 60)
    } else if seconds < 86_400 {
        format!("{}h ago", seconds / 3600)
    } else {
        format!("{}d ago", seconds / 86_400)
    }
}

impl From<RECT> for Bounds {
    fn from(rect: RECT) -> Self {
        Self {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        }
    }
}

fn new_highlight() -> HWND {
    let class = w!("CampaignOverlayHighlight");
    unsafe {
        let module = GetModuleHandleW(null());
        let mut existing = WNDCLASSW::default();
        if GetClassInfoW(module, class, &mut existing) == 0 {
            let spec = WNDCLASSW {
                hInstance: module,
                lpszClassName: class,
                lpfnWndProc: Some(highlight_proc),
                ..Default::default()
            };
            if RegisterClassW(&spec) == 0 {
                return null_mut();
            }
        }
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT,
            class,
            w!("Campaign Overlay Highlight"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            module,
            null(),
        );
        if !window.is_null() {
            SetLayeredWindowAttributes(window, 0, 255, LWA_ALPHA);
        }
        window
    }
}

unsafe extern "system" fn highlight_proc(
    window: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    unsafe {
        match msg {
            WM_NCHITTEST => HTTRANSPARENT as LRESULT,
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(window, &mut paint);
                let mut bounds = RECT::default();
                if GetClientRect(window, &mut bounds) != 0 {
                    fill(dc, bounds, rgb(255, 196, 101));
                }
                EndPaint(window, &paint);
                0
            }
            _ => DefWindowProcW(window, msg, wp, lp),
        }
    }
}

pub(crate) fn documents_directory() -> io::Result<PathBuf> {
    let mut directory = null_mut();
    let result =
        unsafe { SHGetKnownFolderPath(&FOLDERID_Documents, 0, null_mut(), &mut directory) };
    if result < 0 || directory.is_null() {
        return Err(io::Error::other(
            "Windows could not find your Documents folder.",
        ));
    }
    let mut length = 0;
    let document_path = unsafe {
        while *directory.add(length) != 0 {
            length += 1;
        }
        let path = String::from_utf16_lossy(std::slice::from_raw_parts(directory, length));
        CoTaskMemFree(directory.cast());
        PathBuf::from(path)
    };
    Ok(document_path)
}

struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    pixels: *mut u8,
}

impl Surface {
    fn new() -> io::Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: WIDTH,
                biHeight: -MAX_HEIGHT,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return Err(io::Error::last_os_error());
            }
            let mut pixels = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
            if bitmap.is_null() || pixels.is_null() {
                let error = io::Error::last_os_error();
                if !bitmap.is_null() {
                    DeleteObject(bitmap);
                }
                DeleteDC(dc);
                return Err(error);
            }
            let previous = SelectObject(dc, bitmap);
            Ok(Self {
                dc,
                bitmap,
                previous,
                pixels: pixels.cast(),
            })
        }
    }

    fn display(&self, window: HWND, top: i32, height: i32) -> io::Result<()> {
        self.display_rect(window, box_at(0, top, WIDTH, top + height))
    }

    /// Visits each row of premultiplied BGRA pixels inside `rect`, clipped to the surface.
    fn each_row(&self, rect: RECT, mut visit: impl FnMut(&mut [[u8; 4]])) {
        let left = rect.left.clamp(0, WIDTH);
        let right = rect.right.clamp(left, WIDTH);
        // The DIB owns the pixel storage. GdiFlush completes all drawing before we touch it.
        unsafe { GdiFlush() };
        for y in rect.top.max(0)..rect.bottom.min(MAX_HEIGHT) {
            let row = unsafe {
                std::slice::from_raw_parts_mut(
                    self.pixels
                        .add(((y * WIDTH + left) * 4) as usize)
                        .cast::<[u8; 4]>(),
                    (right - left) as usize,
                )
            };
            visit(row);
        }
    }

    /// Copies `rect` out and clears it to fully transparent.
    fn take(&self, rect: RECT) -> Vec<[u8; 4]> {
        let mut saved = Vec::new();
        self.each_row(rect, |row| {
            saved.extend_from_slice(row);
            row.fill([0; 4]);
        });
        saved
    }

    fn restore(&self, rect: RECT, saved: &[[u8; 4]]) {
        let mut source = saved.iter();
        self.each_row(rect, |row| {
            for (pixel, value) in row.iter_mut().zip(source.by_ref()) {
                *pixel = *value;
            }
        });
    }

    /// Gives every pixel in `rect` at least alpha 1, so a layered window shown from it takes the
    /// pointer across its whole square. Black at alpha 1 is invisible over the game.
    fn floor_alpha(&self, rect: RECT) {
        self.each_row(rect, |row| {
            for pixel in row {
                pixel[3] = pixel[3].max(1);
            }
        });
    }

    fn display_rect(&self, window: HWND, rect: RECT) -> io::Result<()> {
        let size = SIZE {
            cx: rect.right - rect.left,
            cy: rect.bottom - rect.top,
        };
        let origin = POINT {
            x: rect.left,
            y: rect.top,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let shown = unsafe {
            UpdateLayeredWindow(
                window,
                null_mut(),
                null(),
                &size,
                self.dc,
                &origin,
                0,
                &blend,
                ULW_ALPHA,
            )
        };
        if shown == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    fn apply_alpha(&self, height: i32, alpha: u8) {
        let size = (WIDTH * height.min(MAX_HEIGHT) * 4) as usize;
        // The DIB owns the pixel storage. GdiFlush completes all drawing before we touch it.
        unsafe {
            GdiFlush();
            for pixel in std::slice::from_raw_parts_mut(self.pixels, size).chunks_exact_mut(4) {
                if pixel[..3] == [3, 2, 1] {
                    pixel[0] = premultiply(28, alpha);
                    pixel[1] = premultiply(23, alpha);
                    pixel[2] = premultiply(20, alpha);
                    pixel[3] = alpha;
                } else {
                    pixel[3] = 255;
                }
            }
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

fn draw_lock(dc: HDC, locked: bool) {
    let x = (LOCK.left + LOCK.right) / 2;
    let y = (LOCK.top + LOCK.bottom) / 2;
    let color = if locked { ACCENT } else { TEXT };
    fill(dc, box_at(x - 6, y - 1, x + 6, y + 8), color);
    fill(dc, box_at(x - 1, y + 2, x + 1, y + 5), rgb(26, 28, 33));

    let shackle = if locked {
        [
            POINT { x: x - 3, y: y - 1 },
            POINT { x: x - 3, y: y - 5 },
            POINT { x: x - 1, y: y - 7 },
            POINT { x: x + 2, y: y - 7 },
            POINT { x: x + 4, y: y - 5 },
            POINT { x: x + 4, y: y - 1 },
        ]
    } else {
        [
            POINT { x: x - 3, y: y - 4 },
            POINT { x: x - 3, y: y - 5 },
            POINT { x: x - 1, y: y - 7 },
            POINT { x: x + 2, y: y - 7 },
            POINT { x: x + 4, y: y - 5 },
            POINT { x: x + 4, y: y - 1 },
        ]
    };
    unsafe {
        let pen = CreatePen(PS_SOLID, 1, color);
        if !pen.is_null() {
            let old = SelectObject(dc, pen);
            Polyline(dc, shackle.as_ptr(), shackle.len() as i32);
            SelectObject(dc, old);
            DeleteObject(pen);
        }
    }
}

fn premultiply(value: u8, alpha: u8) -> u8 {
    ((u16::from(value) * u16::from(alpha) + 127) / 255) as u8
}

fn pointer_in_window(window: HWND, height: i32) -> Option<POINT> {
    let mut point = POINT::default();
    let present = unsafe {
        IsWindowVisible(window) != 0
            && GetCursorPos(&mut point) != 0
            && ScreenToClient(window, &mut point) != 0
    };
    (present && contains(&box_at(0, 0, WIDTH, height), point)).then_some(point)
}
pub(crate) fn game_window() -> Option<HWND> {
    let window = unsafe { FindWindowW(w!("POEWindowClass"), w!("Path of Exile 2")) };
    (!window.is_null()).then_some(window)
}

pub(crate) fn timer_overlay() -> Option<HWND> {
    let window = unsafe { FindWindowW(w!("CampaignOverlay"), null()) };
    let running = window_executable(window)?;
    let current = std::env::current_exe().ok()?;
    (std::fs::canonicalize(running).ok()? == std::fs::canonicalize(current).ok()?).then_some(window)
}

pub(crate) fn poe_one_window() -> Option<HWND> {
    let window = unsafe { FindWindowW(w!("POEWindowClass"), w!("Path of Exile")) };
    (!window.is_null()).then_some(window)
}

pub(crate) fn window_executable(window: HWND) -> Option<PathBuf> {
    if window.is_null() {
        return None;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, &mut pid) };
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let mut buffer = vec![0_u16; 32_768];
    let mut length = buffer.len() as u32;
    let result =
        unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut length) };
    unsafe { CloseHandle(process) };
    if result == 0 {
        return None;
    }
    use std::os::windows::ffi::OsStringExt;
    Some(PathBuf::from(std::ffi::OsString::from_wide(
        &buffer[..length as usize],
    )))
}

pub(crate) fn timer_owner(window: HWND) -> Option<TimerOwner> {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, &mut pid) };
    Some(TimerOwner {
        pid,
        started_ms: campaign_timer::epoch_ms(game_start(window)?),
    })
}

pub(crate) fn timer_sample(game: Option<HWND>, area: Option<&Area>) -> TimerSample {
    let mut input = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    let idle_seconds = if unsafe { GetLastInputInfo(&mut input) } != 0 {
        (unsafe { GetTickCount() }.wrapping_sub(input.dwTime) / 1000).min(u32::from(u16::MAX))
            as u16
    } else {
        0
    };
    TimerSample {
        unfocused: game.is_some_and(|game| unsafe { GetForegroundWindow() } != game),
        hideout: area.is_some_and(|area| campaign_timer::is_hideout(&area.id)),
        idle_seconds,
    }
}

pub(crate) fn game_start(window: HWND) -> Option<SystemTime> {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, &mut pid) };
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let mut created = FILETIME::default();
    let (mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    let result =
        unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) };
    unsafe { CloseHandle(process) };
    let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    const WINDOWS_TO_UNIX_SECONDS: u64 = 11_644_473_600;
    let since_epoch = ticks.checked_sub(WINDOWS_TO_UNIX_SECONDS * 10_000_000)?;
    (result != 0).then_some(SystemTime::UNIX_EPOCH.checked_add(Duration::new(
        since_epoch / 10_000_000,
        (since_epoch % 10_000_000) as u32 * 100,
    )))?
}

pub(crate) fn game_bounds(window: HWND) -> Option<RECT> {
    let mut rect = RECT::default();
    let mut point = POINT::default();
    unsafe {
        if IsWindowVisible(window) == 0 || IsIconic(window) != 0 {
            return None;
        }
        if GetClientRect(window, &mut rect) == 0 || ClientToScreen(window, &mut point) == 0 {
            return None;
        }
    }
    Some(box_at(
        point.x,
        point.y,
        point.x + rect.right,
        point.y + rect.bottom,
    ))
}

fn visible_game_bounds(window: HWND, rect: RECT) -> RECT {
    unsafe {
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info) != 0 {
            let work = info.rcWork;
            let mut visible = RECT::default();
            if IntersectRect(&mut visible, &rect, &work) != 0 {
                return visible;
            }
        }
    }
    rect
}

fn key_down(key: u16) -> bool {
    unsafe { GetAsyncKeyState(i32::from(key)) < 0 }
}

fn unmodified() -> bool {
    !key_down(VK_CONTROL) && !key_down(VK_MENU) && !key_down(VK_SHIFT)
}

fn draw_label(
    dc: HDC,
    rect: RECT,
    value: &str,
    color: COLORREF,
    pixels: i32,
    font: Font,
    flags: u32,
) {
    for (x, y) in [(0, 1), (-1, 0), (1, 0)] {
        let shadow = box_at(rect.left + x, rect.top + y, rect.right + x, rect.bottom + y);
        draw_text(dc, shadow, value, rgb(10, 12, 15), pixels, font, flags);
    }
    draw_text(dc, rect, value, color, pixels, font, flags);
}

#[derive(Clone, Copy)]
pub(crate) enum Font {
    Body,
    Label,
    Title,
    Completed,
}

pub(crate) fn font_handle(font: Font, pixels: i32) -> HFONT {
    let face = match font {
        Font::Title => w!("Georgia"),
        _ => w!("Segoe UI"),
    };
    let weight = if matches!(font, Font::Label) {
        FW_SEMIBOLD
    } else {
        FW_NORMAL
    };
    unsafe {
        CreateFontW(
            -pixels,
            0,
            0,
            0,
            weight as i32,
            0,
            0,
            matches!(font, Font::Completed) as u32,
            DEFAULT_CHARSET as u32,
            0,
            0,
            ANTIALIASED_QUALITY as u32,
            0,
            face,
        )
    }
}

fn measure(dc: HDC, text: &str, width: i32) -> i32 {
    measure_text(dc, text, width, Font::Body, 15)
}

fn objective_text_x(optional: bool, primary: bool) -> i32 {
    match (optional, primary) {
        (true, _) => 84,
        (_, true) => 58,
        _ => 34,
    }
}

fn objective_font(completed: bool, primary: bool) -> Font {
    if completed {
        Font::Completed
    } else if primary {
        Font::Label
    } else {
        Font::Body
    }
}

fn measure_text(dc: HDC, text: &str, width: i32, face: Font, pixels: i32) -> i32 {
    let mut rect = box_at(0, 0, width, 0);
    let font = font_handle(face, pixels);
    let mut text = wide(text);
    unsafe {
        let old = SelectObject(dc, font);
        DrawTextW(
            dc,
            text.as_mut_ptr(),
            -1,
            &mut rect,
            DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX,
        );
        if !old.is_null() {
            SelectObject(dc, old);
        }
        if !font.is_null() {
            DeleteObject(font);
        }
    }
    rect.bottom.max(18)
}

pub(crate) fn draw_text(
    dc: HDC,
    mut rect: RECT,
    value: &str,
    color: COLORREF,
    pixels: i32,
    font: Font,
    flags: u32,
) {
    let mut text = wide(value);
    unsafe {
        let font = font_handle(font, pixels);
        let old = if font.is_null() {
            null_mut()
        } else {
            SelectObject(dc, font)
        };
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, color);
        DrawTextW(dc, text.as_mut_ptr(), -1, &mut rect, flags | DT_NOPREFIX);
        if !old.is_null() {
            SelectObject(dc, old);
        }
        if !font.is_null() {
            DeleteObject(font);
        }
    }
}

pub(crate) fn fill(dc: HDC, rect: RECT, color: COLORREF) {
    unsafe {
        let brush = CreateSolidBrush(color);
        if !brush.is_null() {
            FillRect(dc, &rect, brush);
            DeleteObject(brush);
        }
    }
}

pub(crate) const fn rgb(red: u32, green: u32, blue: u32) -> COLORREF {
    red | (green << 8) | (blue << 16)
}

pub(crate) const fn box_at(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

enum OverlayInput {
    Bracket(usize, bool),
    PassiveKey(bool),
    Scroll,
}

fn overlay_input(lp: LPARAM) -> Option<OverlayInput> {
    let mut input = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    let length = unsafe {
        GetRawInputData(
            lp as HRAWINPUT,
            RID_INPUT,
            (&mut input as *mut RAWINPUT).cast(),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if length == u32::MAX {
        return None;
    }
    match input.header.dwType {
        RIM_TYPEKEYBOARD => {
            let key = unsafe { input.data.keyboard };
            let down = (u32::from(key.Flags) & RI_KEY_BREAK) == 0;
            match key.VKey {
                VK_OEM_4 => Some(OverlayInput::Bracket(0, down)),
                VK_OEM_6 => Some(OverlayInput::Bracket(1, down)),
                key if key == u16::from(b'P') => Some(OverlayInput::PassiveKey(down)),
                _ => None,
            }
        }
        RIM_TYPEMOUSE => {
            let buttons = unsafe { input.data.mouse.Anonymous.Anonymous.usButtonFlags };
            (u32::from(buttons) & (RI_MOUSE_WHEEL | RI_MOUSE_HWHEEL) != 0)
                .then_some(OverlayInput::Scroll)
        }
        _ => None,
    }
}

fn coord(lp: LPARAM) -> POINT {
    POINT {
        x: lp as i16 as i32,
        y: (lp >> 16) as i16 as i32,
    }
}

fn contains(rect: &RECT, point: POINT) -> bool {
    (rect.left..rect.right).contains(&point.x) && (rect.top..rect.bottom).contains(&point.y)
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    use windows_sys::Win32::{
        Foundation::GENERIC_ALL,
        System::{
            StationsAndDesktops::{CloseDesktop, CreateDesktopW, HDESK, SetThreadDesktop},
            Threading::GetCurrentThreadId,
        },
        UI::Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT,
            SendInput,
        },
    };

    use super::*;
    use crate::{guide::Guide, preferences::Backdrop};

    fn test_overlay() -> Overlay {
        Overlay {
            tracker: Tracker::new(Guide::load(None).unwrap(), None),
            guide_updates: None,
            guidance: Guidance::default(),
            header_window: null_mut(),
            task_window: null_mut(),
            pin_window: null_mut(),
            lock_window: null_mut(),
            lock_press: false,
            pin: None,
            body_end: HEADER_HEIGHT,
            status_window: None,
            log: ClientLog::new(PathBuf::new()),
            last_detected_zone: None,
            pace: PaceSession::default(),
            timer_line: None,
            reminders: Vec::new(),
            next_log_detection: Instant::now(),
            reward_history: None,
            history_status: None,
            reward_selection: None,
            state_path: None,
            preview: false,
            log_error: None,
            last_log_event: EventKind::None,
            game_session: None,
            save_failed: false,
            prefs: Preferences::default(),
            keys: BracketKeys::default(),
            raw_brackets: false,
            anchor: None,
            moving: false,
            hover: false,
            cursor: None,
            rows: Vec::new(),
            details: OverlayDetails::default(),
            header_height: HEADER_HEIGHT,
            action_end: HEADER_HEIGHT,
            height: 0,
            dirty: true,
        }
    }

    #[test]
    fn six_act_hud_shows_a_readable_action_on_each_page() -> io::Result<()> {
        let mut app = test_overlay();
        let surface = Surface::new()?;
        app.tracker = Tracker::new(
            Guide::bundled(crate::campaign_edition::Edition::FullRelease)?,
            None,
        );
        for page in 0..app.tracker.guide.pages.len() {
            app.tracker.page = page;
            let area = app.tracker.guide.pages[page].id().to_owned();
            for compact in [false, true] {
                app.prefs.compact = compact;
                app.draw(&surface);
                let expected = app.tracker.next_objective().map(|step| step.index);
                assert_eq!(app.rows.first().map(|row| row.0), expected, "{area}");
                if !compact {
                    assert_eq!(app.rows.len(), app.tracker.objectives().count(), "{area}");
                }
                if let Some(step) = app.tracker.next_objective() {
                    let available = WIDTH - objective_text_x(step.optional, true) - 18;
                    let required = measure_text(surface.dc, step.text, available, Font::Label, 15);
                    let row = app.rows[0].1;
                    assert!(row.bottom - row.top >= required + 8, "{area}");
                }
                assert!(
                    app.height <= if compact { 150 } else { 240 },
                    "{area} needs {} pixels (compact={compact})",
                    app.height
                );
                assert!(
                    app.rows
                        .windows(2)
                        .all(|pair| pair[0].1.bottom <= pair[1].1.top)
                );
            }
        }
        Ok(())
    }

    #[test]
    fn overlay_renders_every_page_with_compact_rows_and_hover_only_controls() -> io::Result<()> {
        let mut app = test_overlay();
        let mut surface = Surface::new()?;
        // Hold the catch-up notice open while the normal HUD reads and draws a fresh objective.
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let path = std::env::temp_dir().join(format!("overlay-startup-{stamp}.log"));
        let noise = "2026/12/05 19:31:04 123 567 [INFO Client 42] Fixture noise\n";
        let zone =
            "2026/12/05 19:31:05 123 567 [DEBUG Client 42] Generating level 4 area \"G1_2\"\n";
        std::fs::write(&path, noise.repeat(5_000) + zone)?;
        app.preview = true;
        app.history_status = Some(HistoryStatus::Checking);
        app.log = ClientLog::new(path.clone());
        app.poll_log(null_mut());
        std::fs::remove_file(&path)?;
        app.draw(&surface);
        assert_eq!(app.history_status, Some(HistoryStatus::Checking));
        assert_eq!(app.tracker.zone.as_deref(), Some("G1_2"));
        assert!(!app.rows.is_empty());
        let replacement = std::env::temp_dir().join(format!("overlay-replacement-{stamp}.log"));
        std::fs::write(&replacement, zone.replace("G1_2", "G1_4"))?;
        app.choose_log(null_mut(), replacement.clone());
        std::fs::remove_file(&replacement)?;
        assert_eq!(app.log.path, replacement);
        assert_eq!(app.last_log_event, EventKind::SupportedZone);
        assert_eq!(app.tracker.zone.as_deref(), Some("G1_4"));
        app.preview = false;
        app.tracker = Tracker::new(Guide::load(None).unwrap(), None);
        app.history_status = None;
        app.log = ClientLog::new(PathBuf::new());
        app.last_detected_zone = None;
        for index in 0..app.tracker.guide.pages.len() {
            app.tracker.page = index;
            app.draw(&surface);
            assert!(
                app.height <= 240,
                "page {index} needs {} px in full mode",
                app.height
            );
            assert_eq!(app.rows.len(), app.tracker.objectives().count());
            app.prefs.compact = true;
            app.draw(&surface);
            assert!(app.height <= 210, "compact page {index} is too tall");
            assert_eq!(
                app.rows.first().map(|row| row.0),
                app.tracker
                    .next_objective()
                    .map(|objective| objective.index)
            );
            assert!(app.rows.len() <= 1);
            app.prefs.compact = false;
        }
        app.tracker.on_zone(Some("G1_4".into()));
        app.prefs.compact = true;
        app.draw(&surface);
        let click_landmark = |app: &mut Overlay, x| {
            let rect = app.details.landmark_rect.unwrap();
            app.click_header(POINT {
                x,
                y: rect.top + 10,
            });
        };
        assert!(app.details.landmark.is_none());
        assert_eq!(app.rows.len(), 1);
        let compact_height = app.height;
        click_landmark(&mut app, 22);
        app.draw(&surface);
        assert_eq!(
            app.details.landmark.as_ref().map(|(_, mode)| *mode),
            Some(LandmarkMode::Cue)
        );
        assert!(app.height > compact_height);
        click_landmark(&mut app, WIDTH / 2 + 22);
        app.draw(&surface);
        assert_eq!(
            app.details.landmark.as_ref().map(|(_, mode)| *mode),
            Some(LandmarkMode::Recovery)
        );
        click_landmark(&mut app, 22);
        app.draw(&surface);
        assert_eq!(app.height, compact_height);

        app.tracker.sync_route_profiles(
            serde_json::from_value(serde_json::json!({"": {"spoiler_light": true}})).unwrap(),
        );
        app.draw(&surface);
        assert!(app.masked_guide());
        click_landmark(&mut app, 22);
        app.draw(&surface);
        assert!(
            app.masked_guide(),
            "opening a landmark leaves the rest of the page masked"
        );
        assert_eq!(
            app.details.landmark.as_ref().map(|(_, mode)| *mode),
            Some(LandmarkMode::Cue)
        );
        app.tracker.on_zone(Some("G1_5".into()));
        app.draw(&surface);
        assert!(
            app.details.landmark.is_none(),
            "the next objective starts collapsed"
        );

        let click_boss = |app: &mut Overlay| {
            let rect = app.details.boss_prep_rect.unwrap();
            app.click_header(POINT {
                x: 22,
                y: rect.top + 10,
            });
        };
        for (arena, town, compact) in [
            ("G1_15", "G1_town", false),
            ("G2_12", "G2_town", true),
            ("G3_17", "G3_town", true),
        ] {
            app.tracker.on_zone(Some(arena.into()));
            app.prefs.compact = compact;
            app.draw(&surface);
            assert!(app.masked_guide());
            assert!(app.details.open_boss_prep.is_none());
            let boss = app.tracker.boss_prep().unwrap().0.to_owned();
            let height = app.height;
            let objective = app.rows[0].0;
            click_boss(&mut app);
            app.draw(&surface);
            assert_eq!(app.details.open_boss_prep.as_deref(), Some(boss.as_str()));
            assert!(
                app.masked_guide(),
                "revealing boss tips keeps the page masked"
            );
            assert!(app.height > height);
            assert!(
                app.height < 380,
                "expanded card should stay readable without crowding"
            );
            assert_eq!(app.rows[0].0, objective);
            click_boss(&mut app);
            app.draw(&surface);
            assert_eq!(app.height, height);
            app.tracker.on_zone(Some(town.into()));
            app.draw(&surface);
            click_boss(&mut app);
            app.draw(&surface);
            assert_eq!(app.details.open_boss_prep.as_deref(), Some(boss.as_str()));
            assert!(!app.tracker.objectives().any(|row| row.checked));
        }

        app.tracker = Tracker::new(Guide::load(None).unwrap(), None);
        app.prefs.compact = false;
        app.draw(&surface);
        assert_eq!(app.header_height, HEADER_HEIGHT);
        let objective = app.tracker.next_objective().unwrap();
        let (index, row) = app.rows[0];
        let width = WIDTH - objective_text_x(objective.optional, true) - 18;
        let required = measure_text(surface.dc, objective.text, width, Font::Label, 15);
        assert_eq!(index, objective.index);
        assert!(row.bottom - row.top >= required + 8);
        surface.apply_alpha(app.height, 110);
        let pixel = |surface: &Surface, x: i32, y: i32| unsafe {
            *(surface
                .pixels
                .add(((y * WIDTH + x) * 4) as usize)
                .cast::<[u8; 4]>())
        };
        let [settings, follow] = app.header_settings_and_follow();
        assert_eq!(pixel(&surface, 0, 0)[3], 110);
        let after_tasks = app.rows.last().unwrap().1.bottom;
        assert_eq!(
            app.height,
            after_tasks + 6,
            "the bundled Early Access route has no routine footer"
        );
        assert_eq!(settings.left, FOLLOW.left);
        assert_eq!(follow.left, INFO.left);
        assert!(
            (settings.top..settings.bottom)
                .all(|y| (settings.left..settings.right).all(|x| pixel(&surface, x, y)[3] == 110))
        );
        app.hover = true;
        assert_ne!(task_style(false, true) & WS_EX_TRANSPARENT, 0);
        assert_eq!(task_style(false, false) & WS_EX_TRANSPARENT, 0);
        let task_point = POINT {
            x: 40,
            y: app.rows[0].1.top + 4,
        };
        app.task_window = unsafe {
            CreateWindowExW(
                task_style(false, false),
                w!("STATIC"),
                null(),
                WS_POPUP,
                0,
                0,
                10,
                10,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            )
        };
        assert!(!app.task_window.is_null());
        app.set_objectives_locked(true);
        assert!(app.tracker.tasks_locked);
        app.click_task(task_point);
        assert!(!app.tracker.objectives().next().unwrap().checked);
        let now = Instant::now();
        app.update_hover(Some(task_point), now);
        app.update_hover(Some(task_point), now + HOVER_DELAY);
        assert!(app.details.explanation.is_none());

        app.set_objectives_locked(false);
        app.update_hover(Some(task_point), now);
        assert!(app.details.explanation.is_none());
        app.update_hover(Some(task_point), now + HOVER_DELAY);
        assert!(
            app.details
                .explanation
                .as_ref()
                .unwrap()
                .contains("Riverbank")
        );
        app.set_objectives_locked(true);
        assert!(app.tracker.tasks_locked);
        assert!(app.details.hover.is_none());
        assert!(app.details.explanation.is_none());

        // Locked: every header control, including Pin, stays silent on hover.
        let pin = app.pin_control();
        let pin_point = POINT {
            x: pin.left + 1,
            y: pin.top + 1,
        };
        assert!(app.hover_position(Some(pin_point)).is_none());
        app.update_hover(Some(pin_point), now);
        app.update_hover(Some(pin_point), now + HOVER_DELAY);
        assert!(app.details.hover.is_none());
        assert!(app.details.explanation.is_none());
        assert!(app.details.lock_notice.is_some());
        assert!(app.passes_input());
        // Windows routes no clicks to the locked live header. If one arrives anyway, it is ignored.
        let page = app.tracker.page;
        let compact = app.prefs.compact;
        for control in [NEXT, app.fold_control(), LOCK, CLOSE] {
            app.click_header(POINT {
                x: control.left + 2,
                y: control.top + 2,
            });
        }
        assert!(app.tracker.tasks_locked);
        assert_eq!(app.tracker.page, page);
        assert_eq!(app.prefs.compact, compact);
        assert!(!app.hover, "locking hides the hover toolbar at once");
        app.set_objectives_locked(false);
        assert!(app.details.lock_notice.is_none());
        assert!(!app.passes_input());
        // The next poll restores hover while the pointer is still over the unlocked header.
        app.hover = true;
        app.update_hover(Some(pin_point), now);
        app.update_hover(Some(pin_point), now + HOVER_DELAY);
        assert!(
            app.details
                .explanation
                .as_deref()
                .unwrap()
                .contains("Pin current step")
        );
        unsafe { DestroyWindow(app.task_window) };
        app.task_window = null_mut();
        app.click_task(task_point);
        assert!(app.tracker.objectives().next().unwrap().checked);
        surface = Surface::new()?;
        app.draw(&surface);
        surface.apply_alpha(app.height, 110);
        assert!(
            (settings.top..settings.bottom)
                .any(|y| (settings.left..settings.right).any(|x| pixel(&surface, x, y)[3] == 255))
        );
        let checked_row = app.rows.iter().find(|row| row.0 == index).unwrap().1;
        assert!(
            (checked_row.top..checked_row.bottom).any(|y| (34..WIDTH - 24).any(|x| pixel(
                &surface, x, y
            ) == [
                154, 151, 150, 255
            ]))
        );
        app.prefs.backdrop = Backdrop::Transparent;
        app.draw(&surface);
        surface.apply_alpha(app.height, app.prefs.background_alpha());
        assert_eq!(pixel(&surface, 0, 0), [0, 0, 0, 0]);
        assert!(
            (settings.top..settings.bottom)
                .any(|y| (settings.left..settings.right).any(|x| pixel(&surface, x, y)[3] == 255))
        );
        let info = POINT {
            x: (INFO.left + INFO.right) / 2,
            y: (INFO.top + INFO.bottom) / 2,
        };
        assert!(!app.info_control(info));
        assert!(app.header_control(info));
        let pin = app.pin_control();
        assert!(app.header_control(POINT {
            x: pin.left + 1,
            y: info.y
        }));
        assert!(
            (INFO.top..INFO.bottom)
                .any(|y| (INFO.left..INFO.right).any(|x| pixel(&surface, x, y)[3] == 255))
        );
        let was_following = app.tracker.follow;
        app.click_header(info);
        assert_ne!(app.tracker.follow, was_following);
        app.click_header(POINT {
            x: pin.left + 1,
            y: info.y,
        });
        app.draw(&surface);
        let bookmark = app.details.detour_rect.unwrap();
        app.tracker.manual(1);
        app.click_header(POINT {
            x: 60,
            y: bookmark.top + 6,
        });
        assert_eq!(app.tracker.page, 0);
        assert!(app.tracker.detour_status().is_none());

        let initial = std::mem::replace(
            &mut app.tracker,
            Tracker::new(Guide::load(None).unwrap(), None),
        );
        app.tracker.on_zone(Some("G2_5_2".into()));
        app.tracker.on_zone(Some("G2_town".into()));
        let compact = app.prefs.compact;
        app.prefs.compact = true;
        app.draw(&surface);
        let return_row = app.details.detour_rect.unwrap();
        assert!(app.rows.is_empty());
        assert!(app.body_end > return_row.bottom + 20);
        assert!(app.height <= 150);
        app.click_header(POINT {
            x: 30,
            y: return_row.top + 6,
        });
        assert!(app.tracker.route_return().is_some());
        app.click_header(POINT {
            x: WIDTH - 30,
            y: return_row.top + 6,
        });
        assert!(app.tracker.route_return().is_none());
        assert!(app.tracker.follow);
        app.draw(&surface);
        assert!(!app.rows.is_empty());
        app.prefs.compact = compact;
        app.tracker = initial;
        app.prefs.screen_guidance_beta = true;
        let passive_hint = "No passive points available. Follow the blue path in Build Planner.";
        app.guidance.hint = Some(Hint::text(passive_hint));
        app.guidance.due = Some(Instant::now());
        app.draw(&surface);
        surface.apply_alpha(app.height, app.prefs.background_alpha());
        assert!(app.info_control(info));
        let hint_rect = app.details.hint_rect.expect("rendered passive guidance");
        let text_height = measure_text(surface.dc, passive_hint, WIDTH - 37, Font::Label, 15);
        assert!(text_height > 18, "fixture must wrap to a second line");
        assert!(hint_rect.bottom - hint_rect.top - 7 >= text_height);
        let [settings, follow] = app.header_settings_and_follow();
        assert_eq!(settings.left, SETTINGS.left);
        assert_eq!(follow.left, FOLLOW.left);
        assert!(
            (INFO.top..INFO.bottom)
                .any(|y| (INFO.left..INFO.right).any(|x| pixel(&surface, x, y)[3] == 255))
        );

        app.prefs.screen_guidance_beta = false;
        app.guidance.stop();
        assert!(app.guidance.hint.is_none() && app.guidance.due.is_none());
        assert!(!app.info_control(info));

        app.tracker.select_profile(Some("ranger".into()));
        app.tracker.on_zone(Some("G1_15".into()));
        app.update_notices();
        app.draw(&surface);
        assert_eq!(app.details.review.as_ref().unwrap().count, 5);
        assert_eq!(app.action_end, app.header_height);
        let review = app.details.review_rect.unwrap();
        assert_eq!(review.bottom - review.top, 27);
        assert!(app.rows.last().unwrap().1.bottom <= review.top);

        app.tracker.tasks_locked = true;
        app.details.resume = Some(ResumeNotice {
            details: Resume {
                character: "ranger".into(),
                last: Some("Collected the Red Vale runes".into()),
                next: Some("Clearfell Encampment".into()),
                errand: Some("Bring the runes to Renly".into()),
            },
            expires: None,
        });
        app.draw(&surface);
        assert!(!app.rows.is_empty());
        let rect = app.details.resume_rect.unwrap();
        let dismiss = POINT {
            x: rect.right - 22,
            y: rect.top + 12,
        };
        // Locked: the notice ignores the click and keeps its timed lifetime instead.
        app.click_header(dismiss);
        assert!(app.details.resume.is_some());
        app.tracker.tasks_locked = false;
        app.click_task(dismiss);
        assert!(app.details.resume.is_none());
        app.tracker.tasks_locked = true;
        app.draw(&surface);
        assert!(!app.rows.is_empty());
        assert_eq!(app.action_end, app.header_height);
        assert!(app.rows.last().unwrap().1.bottom <= app.details.review_rect.unwrap().top);

        app.tracker.guide.pages[app.tracker.page].title =
            "Tiefenlabyrinth der überfluteten Zitadelle am Ende der verlorenen Kaiserstraße".into();
        app.tracker.pin_step();
        app.details.resume = Some(ResumeNotice {
            details: Resume {
                character: "Example_Ranger".into(),
                last: Some("Collected the runes".into()),
                next: Some("Clearfell Encampment".into()),
                errand: Some("Bring the runes to Renly".into()),
            },
            expires: None,
        });
        app.reminders.push(Reminder {
            title: "Quest choice · Example reward".into(),
            reason: "Keep the build-specific choice visible while the reward can be selected."
                .into(),
        });
        app.prefs.compact = true;
        app.draw(&surface);
        assert!(app.header_height > HEADER_HEIGHT);
        let first = app.rows[0].1;
        let resume = app.details.resume_rect.unwrap();
        let review = app.details.review_rect.unwrap();
        let detour = app.details.detour_rect.unwrap();
        assert_eq!(app.action_end, app.header_height);
        assert!(first.top <= app.header_height + 3);
        assert!(first.bottom <= resume.top);
        assert_eq!(resume.bottom - resume.top, 27);
        assert!(resume.bottom <= review.top);
        assert!(review.bottom <= detour.top);
        assert_eq!(
            app.rows.first().map(|row| row.0),
            app.tracker
                .next_objective()
                .map(|objective| objective.index)
        );
        assert!(
            app.height < 250,
            "compact HUD with stacked notices grew to {} px (header {} px, notices through {} px)",
            app.height,
            app.header_height,
            app.action_end,
        );
        app.tracker.tasks_locked = false;
        app.draw(&surface);
        assert!(app.rows[0].1.bottom <= app.details.detour_rect.unwrap().top);
        let rect = app.details.resume_rect.unwrap();
        app.click_task(POINT {
            x: rect.right - 22,
            y: rect.top + 12,
        });
        assert!(
            app.details.resume.is_none(),
            "deferred notices can still be dismissed"
        );
        Ok(())
    }

    #[test]
    fn destination_row_only_adds_a_zone_the_objective_does_not_name() {
        for (objective, zone) in [
            (
                "Find the Grelwood exit along the edge of Clearfell.",
                "The Grelwood",
            ),
            (
                "Claim Renly's skill gem when you first arrive, then take the exit to Clearfell.",
                "Clearfell",
            ),
            (
                "Return to the Cemetery of the Eternals.",
                "Cemetery of the Eternals",
            ),
            ("enter clearfell encampment.", "Clearfell Encampment"),
            ("Follow the road into Ogham Village.", "  Ogham Village "),
        ] {
            assert!(
                objective_names_zone(objective, zone),
                "{objective} / {zone}"
            );
        }
        for (objective, zone) in [
            // The bundled Hunting Grounds errand names neither the zone nor its core word.
            (
                "After Lachlann, give his ring to Una to free the Hooded One.",
                "The Hunting Grounds",
            ),
            // A partial name is not the destination; the row keeps the full zone.
            (
                "Return to Clearfell to speak to Una.",
                "Clearfell Encampment",
            ),
            // A longer word that merely starts with the zone name does not count.
            ("Search the Grelwoodlands for a shrine.", "The Grelwood"),
            ("Defeat the boss.", "The "),
            ("Defeat the boss.", ""),
            (
                "Erreiche das Tiefenlabyrinth.",
                "Tiefenlabyrinth der überfluteten Zitadelle am Ende der verlorenen Kaiserstraße",
            ),
        ] {
            assert!(
                !objective_names_zone(objective, zone),
                "{objective} / {zone}"
            );
        }
    }

    #[test]
    fn top_left_placement_clears_the_centered_combat_bars_at_each_game_size() {
        let game = |left, top, width, height| RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        };
        // Top center is unchanged: the historical anchor and saved offsets keep their meaning.
        let full = game(0, 0, 2560, 1440);
        assert_eq!(hud_anchor(HudAnchor::TopCenter, full), (1016, 0));
        assert_eq!(
            hud_origin(HudAnchor::TopCenter, (0, HUD_HEADER_CLEARANCE), full, 145),
            (1016, 90)
        );
        assert_eq!(
            hud_origin(HudAnchor::TopCenter, (91, 17), full, 145),
            (1107, 17)
        );

        // (game, expected top-left origin). The assertion below uses the measured boss bar.
        for (bounds, origin) in [
            // 2560 × 1440, as in the Beira capture: the corner sits clear of the bar at x≈748.
            (full, (24, 24)),
            // 3440 × 1440 ultrawide.
            (game(0, 0, 3440, 1440), (24, 24)),
            // 1920 × 1080: the bar starts at about x 561, right of the 24 + 528 px HUD.
            (game(0, 0, 1920, 1080), (24, 24)),
            // 1600 × 900 and 1280 × 720 windows are too narrow, so start below the bars.
            (game(0, 0, 1600, 900), (24, 153)),
            (game(0, 0, 1280, 720), (24, 122)),
            // A windowed game on a second monitor keeps its own origin.
            (game(-1920, 200, 1280, 720), (-1896, 322)),
        ] {
            let (left, top) = hud_origin(HudAnchor::TopLeft, (0, 0), bounds, 145);
            let width = bounds.right - bounds.left;
            let height = bounds.bottom - bounds.top;
            let size = format!("{width} × {height} at {}, {}", bounds.left, bounds.top);
            assert_eq!((left, top), origin, "game {size}");
            let bar_left = bounds.left + width / 2 - height * 368 / 1000;
            let bars_bottom = bounds.top + height * 165 / 1000;
            assert!(
                left + WIDTH <= bar_left || top >= bars_bottom,
                "top-left HUD crosses the combat bars in {size}"
            );
            assert!(left >= bounds.left && left + WIDTH <= bounds.right);
            assert!(top + 145 <= bounds.bottom);
        }

        // A drag saved against the top-left anchor stays relative to that corner.
        assert_eq!(
            hud_origin(HudAnchor::TopLeft, (12, 40), full, 145),
            (36, 64)
        );
        // Offsets and tiny windows stay inside the game.
        assert_eq!(
            hud_origin(HudAnchor::TopLeft, (-500, -500), full, 145),
            (0, 0)
        );
        let tiny = game(0, 0, 500, 300);
        assert_eq!(hud_origin(HudAnchor::TopLeft, (0, 0), tiny, 145), (0, 51));
        assert_eq!(
            hud_origin(HudAnchor::TopLeft, (0, 0), tiny, 400),
            (0, 0),
            "a HUD taller than the game pins to the top edge"
        );
    }

    #[test]
    fn locked_compact_clearfell_drops_the_repeated_destination_row() -> io::Result<()> {
        // The live Riverbank capture state: Clearfell, locked, timer shown and a pinned tool result.
        let mut app = test_overlay();
        let surface = Surface::new()?;
        app.tracker.on_zone(Some("G1_2".into()));
        app.tracker.tasks_locked = true;
        app.prefs.timer_hud = true;
        app.timer_line = Some("Act 1  |  Active 04:36  |  Wall 04:36".into());
        app.pin = Pin::new(
            tool_hub::Tool::Compare,
            "Fixture comparison · Bow attack speed +12%",
        );
        assert!(app.pin.is_some());
        let next = app.tracker.next_objective().unwrap();
        assert!(next.text.contains("Grelwood exit"));
        assert_eq!(
            app.tracker.objective_destination(next.index),
            Some("The Grelwood")
        );
        let index = next.index;

        app.prefs.compact = true;
        app.draw(&surface);
        assert_eq!(app.header_height, HEADER_HEIGHT);
        assert_eq!(app.rows.len(), 1);
        assert_eq!(app.rows[0].0, index);
        // Objective, then timer, then pin: no "Destination · The Grelwood" row between them.
        assert_eq!(app.body_end, app.rows[0].1.bottom + 22 + 6);
        assert_eq!(app.height, app.body_end + PIN_HEIGHT);
        let compact = app.height;

        // Player-selected rows still appear and still cost their own height.
        app.prefs.timer_hud = false;
        app.draw(&surface);
        assert_eq!(app.height, compact - 22);
        app.prefs.timer_hud = true;
        app.pin = None;
        app.draw(&surface);
        assert_eq!(app.height, compact - PIN_HEIGHT);
        app.pin = Pin::new(
            tool_hub::Tool::Compare,
            "Fixture comparison · Bow attack speed +12%",
        );

        // Unlocking keeps the same rows; the dedupe is about content, not the lock state.
        app.tracker.tasks_locked = false;
        app.draw(&surface);
        assert_eq!(app.height, compact);
        app.tracker.tasks_locked = true;

        // Expanded lists the optional Beira row and never used the compact destination row.
        app.prefs.compact = false;
        app.draw(&surface);
        assert_eq!(app.rows.len(), 2);
        assert_eq!(app.rows[0].0, index);
        assert_eq!(app.body_end, app.rows[1].1.bottom + 22 + 6);
        assert!(app.height > compact);
        Ok(())
    }

    #[test]
    fn build_hover_reports_the_character_and_each_source_age() {
        let now = Instant::now();
        let wall = SystemTime::now();
        let mut guidance = Guidance {
            hint: Some(Hint::text("Select Lightning Arrow")),
            evidence: Some(ScanEvidence {
                started: now - Duration::from_secs(27),
                character: Some("Ranger_One".into()),
                identified: true,
                panel: Some(Panel::SkillCutting),
                recommendation: true,
                equipment_seen: Some(now - Duration::from_secs(240)),
                imported_at: Some(wall - Duration::from_secs(7200)),
            }),
            ..Guidance::default()
        };
        let details = guidance.explanation(now, wall).unwrap();
        for expected in [
            "Ranger_One",
            "27s ago",
            "Skills scan 4m ago",
            "PoB import 2h ago",
            "card was available",
        ] {
            assert!(details.contains(expected), "{details}");
        }
        guidance.evidence.as_mut().unwrap().identified = false;
        assert!(
            guidance
                .explanation(now, wall)
                .unwrap()
                .contains("game character unverified")
        );
        guidance.clear();
        assert!(guidance.explanation(now, wall).is_none());
    }

    #[test]
    fn toggles_the_actual_layered_window_click_through_style() -> io::Result<()> {
        // Keep the test HWND hidden so the test never takes focus or receives user input.
        unsafe {
            let instance = GetModuleHandleW(null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(task_window_proc),
                hInstance: instance,
                lpszClassName: w!("CampaignOverlayLockTest"),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(io::Error::last_os_error());
            }
            let task_window = CreateWindowExW(
                task_style(true, false),
                class.lpszClassName,
                null(),
                WS_POPUP,
                0,
                0,
                40,
                40,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if task_window.is_null() {
                return Err(io::Error::last_os_error());
            }
            let locked = set_task_lock(task_window, true);
            let locked_style = GetWindowLongPtrW(task_window, GWL_EXSTYLE);
            let unlocked = set_task_lock(task_window, false);
            let unlocked_style = GetWindowLongPtrW(task_window, GWL_EXSTYLE);
            DestroyWindow(task_window);
            UnregisterClassW(class.lpszClassName, instance);
            assert!(locked && unlocked);
            assert_ne!(locked_style & WS_EX_TRANSPARENT as isize, 0);
            assert_eq!(unlocked_style & WS_EX_TRANSPARENT as isize, 0);
            assert_eq!(locked_style & !(WS_EX_TRANSPARENT as isize), unlocked_style);
        }
        Ok(())
    }

    #[test]
    fn locking_makes_the_whole_live_hud_ignore_the_pointer() -> io::Result<()> {
        // Header, notices and objectives all pass input when the live HUD is locked. This checks
        // styles and calls `click_header` directly, so it cannot show that Windows delivers a
        // click to the padlock. It passed while the live padlock was unreachable. See
        // `locked_padlock_is_the_only_click_target` for the routed boundary.
        for preview in [false, true] {
            assert_ne!(header_style(preview, true) & WS_EX_TRANSPARENT, 0);
            assert_eq!(header_style(preview, false) & WS_EX_TRANSPARENT, 0);
            assert_eq!(lock_target_style(preview) & WS_EX_TRANSPARENT, 0);
            assert_ne!(lock_target_style(preview) & WS_EX_NOACTIVATE, 0);
        }
        // The preview stays a taskbar window, so it can be activated for Escape and paging.
        assert_ne!(header_style(true, true) & WS_EX_APPWINDOW, 0);
        for style in [header_style(false, true), task_style(false, true)] {
            assert_ne!(
                style & WS_EX_NOACTIVATE,
                0,
                "passive HUD windows never activate"
            );
            assert_ne!(style & WS_EX_LAYERED, 0);
        }

        // Hidden windows: the test never shows a window, takes focus or receives input.
        let hidden = |style: u32| unsafe {
            CreateWindowExW(
                style,
                w!("STATIC"),
                null(),
                WS_POPUP,
                0,
                0,
                40,
                40,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            )
        };
        let transparent = |window: HWND| unsafe {
            (GetWindowLongPtrW(window, GWL_EXSTYLE) & WS_EX_TRANSPARENT as isize) != 0
        };
        let mut app = test_overlay();
        app.header_window = hidden(header_style(false, false));
        app.task_window = hidden(task_style(false, false));
        if app.header_window.is_null() || app.task_window.is_null() {
            return Err(io::Error::last_os_error());
        }
        let inside = POINT { x: 40, y: 12 };
        app.hover = true;
        app.set_objectives_locked(true);
        let locked = [transparent(app.header_window), transparent(app.task_window)];
        let locked_hover = (
            app.hover,
            app.hover_position(Some(inside)).is_some(),
            app.passes_input(),
        );
        app.set_objectives_locked(false);
        let unlocked = [transparent(app.header_window), transparent(app.task_window)];
        let unlocked_hover = app.hover_position(Some(inside));
        // The locked desktop preview passes input the same way. Its padlock is its own window,
        // so the header has no control or drag area and ignores a stray click on the glyph.
        app.preview = true;
        app.set_objectives_locked(true);
        let lock_point = POINT {
            x: (LOCK.left + LOCK.right) / 2,
            y: (LOCK.top + LOCK.bottom) / 2,
        };
        let preview_locked = (
            app.tracker.tasks_locked,
            transparent(app.header_window),
            app.hover_position(Some(inside)).is_some(),
            app.passes_input(),
            app.header_control(lock_point),
        );
        app.click_header(lock_point);
        let preview_stays_locked = app.tracker.tasks_locked;
        unsafe {
            DestroyWindow(app.header_window);
            DestroyWindow(app.task_window);
        }
        assert_eq!(locked, [true, true], "header and objectives pass input");
        assert_eq!(locked_hover, (false, false, true));
        assert_eq!(unlocked, [false, false]);
        assert!(unlocked_hover.is_some());
        assert_eq!(preview_locked, (true, true, false, true, false));
        assert!(preview_stays_locked);
        Ok(())
    }

    static GAME_PRESSES: AtomicUsize = AtomicUsize::new(0);
    static GAME_RELEASES: AtomicUsize = AtomicUsize::new(0);
    static GAME_CAPTURED_MOVES: AtomicUsize = AtomicUsize::new(0);

    /// Stand-in for PoE 2. It captures the pointer for a press, as a game drag does, and never
    /// activates so the test leaves focus alone.
    unsafe extern "system" fn fixture_game_proc(
        window: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        unsafe {
            match msg {
                WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
                WM_LBUTTONDOWN => {
                    GAME_PRESSES.fetch_add(1, SeqCst);
                    SetCapture(window);
                    0
                }
                WM_MOUSEMOVE => {
                    if GetCapture() == window {
                        GAME_CAPTURED_MOVES.fetch_add(1, SeqCst);
                    }
                    0
                }
                WM_LBUTTONUP => {
                    GAME_RELEASES.fetch_add(1, SeqCst);
                    ReleaseCapture();
                    0
                }
                _ => DefWindowProcW(window, msg, wp, lp),
            }
        }
    }

    /// A visible fixture game on its own thread, so every hit test against it crosses threads,
    /// as the real game crosses processes.
    struct FixtureGame {
        window: HWND,
        thread: u32,
        worker: Option<thread::JoinHandle<()>>,
    }

    impl FixtureGame {
        /// Opens the fixture on `desktop` when given, the same private desktop as the test
        /// driver thread, or on the caller's desktop otherwise.
        fn open(bounds: RECT, per_monitor: bool, desktop: Option<usize>) -> io::Result<Self> {
            let (sender, receiver) = mpsc::channel();
            let worker = thread::spawn(move || unsafe {
                if let Some(desktop) = desktop
                    && SetThreadDesktop(desktop as HDESK) == 0
                {
                    let error = io::Error::last_os_error().raw_os_error().unwrap_or(0);
                    let _ = sender.send((0, GetCurrentThreadId(), error));
                    return;
                }
                let _dpi = per_monitor.then(crate::native_layout::PerMonitorDpi::enter);
                let module = GetModuleHandleW(null());
                let class = w!("CampaignOverlayFixtureGame");
                let mut existing = WNDCLASSW::default();
                if GetClassInfoW(module, class, &mut existing) == 0 {
                    let spec = WNDCLASSW {
                        hInstance: module,
                        lpszClassName: class,
                        lpfnWndProc: Some(fixture_game_proc),
                        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                        ..Default::default()
                    };
                    RegisterClassW(&spec);
                }
                // Not topmost, so the non-topmost preview can sit above it as on a desktop. The
                // default test runs on a private desktop, so no unrelated window covers it.
                let window = CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    class,
                    w!("Campaign Overlay Fixture Game"),
                    WS_POPUP,
                    bounds.left,
                    bounds.top,
                    bounds.right - bounds.left,
                    bounds.bottom - bounds.top,
                    null_mut(),
                    null_mut(),
                    module,
                    null(),
                );
                let error = if window.is_null() {
                    io::Error::last_os_error().raw_os_error().unwrap_or(0)
                } else {
                    SetWindowPos(
                        window,
                        HWND_TOP,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                    0
                };
                // Reply once the fixture is on screen, so the HUD is stacked above it.
                let _ = sender.send((window as usize, GetCurrentThreadId(), error));
                if window.is_null() {
                    return;
                }
                let mut message = MSG::default();
                while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
                DestroyWindow(window);
            });
            let (window, thread, error) = receiver.recv().map_err(io::Error::other)?;
            let game = Self {
                window: window as HWND,
                thread,
                worker: Some(worker),
            };
            if game.window.is_null() {
                return Err(io::Error::other(format!(
                    "the fixture game window did not open: {}",
                    io::Error::from_raw_os_error(error)
                )));
            }
            Ok(game)
        }

        fn bounds(&self) -> RECT {
            let mut rect = RECT::default();
            unsafe { GetWindowRect(self.window, &mut rect) };
            rect
        }
    }

    impl Drop for FixtureGame {
        fn drop(&mut self) {
            unsafe { PostThreadMessageW(self.thread, WM_QUIT, 0, 0) };
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
    }

    /// The real header procedure, except that destroying the test HUD does not post WM_QUIT.
    unsafe extern "system" fn test_header_proc(
        window: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        if msg == WM_DESTROY {
            return 0;
        }
        unsafe { window_proc(window, msg, wp, lp) }
    }

    fn register_test_class(class: *const u16, procedure: WNDPROC) {
        unsafe {
            let module = GetModuleHandleW(null());
            let mut existing = WNDCLASSW::default();
            if GetClassInfoW(module, class, &mut existing) == 0 {
                let spec = WNDCLASSW {
                    lpfnWndProc: procedure,
                    hInstance: module,
                    lpszClassName: class,
                    ..Default::default()
                };
                // A concurrent registration is fine. Window creation reports a missing class.
                RegisterClassW(&spec);
            }
        }
    }

    fn with_app<T>(action: impl FnOnce(&mut Overlay) -> T) -> T {
        OVERLAY.with(|slot| action(slot.borrow_mut().as_mut().expect("the test HUD is open")))
    }

    /// Destroys the test HUD. The owned objectives, pin and padlock windows go with the header.
    struct TestHud;

    impl Drop for TestHud {
        fn drop(&mut self) {
            if let Some(app) = OVERLAY.with(|slot| slot.borrow_mut().take()) {
                unsafe { DestroyWindow(app.header_window) };
            }
        }
    }

    /// Opens HUD windows through `create_hud_windows`, as `run` does after a restart with the
    /// lock saved, with the real procedures, a pinned result and the given mode and density.
    fn open_locked_test_hud(
        preview: bool,
        origin: POINT,
        compact: bool,
        backdrop: Backdrop,
    ) -> io::Result<TestHud> {
        let classes = [
            w!("CampaignOverlayPadlockHeader"),
            w!("CampaignOverlayPadlockTasks"),
        ];
        register_test_class(classes[0], Some(test_header_proc));
        register_test_class(classes[1], Some(task_window_proc));
        let [header, tasks, lock] =
            create_hud_windows(classes, null(), preview, true, (origin.x, origin.y))?;
        let mut app = test_overlay();
        app.preview = preview;
        app.tracker.tasks_locked = true;
        app.prefs.compact = compact;
        app.prefs.backdrop = backdrop;
        app.header_window = header;
        app.task_window = tasks;
        app.lock_window = lock;
        OVERLAY.with(|slot| slot.replace(Some(app)));
        let hud = TestHud;
        // `set_tool_pin` creates the pin window under the production objectives class.
        add_test_pin(classes[1])?;
        with_app(|app| {
            // As in production: the live HUD is topmost, and the preview sits at the top of
            // ordinary windows, above the non-topmost fixture.
            let order = if preview { HWND_TOP } else { HWND_TOPMOST };
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
            unsafe { SetWindowPos(header, order, 0, 0, 0, 0, flags) };
            app.render(header)?;
            app.position_tasks(header, true);
            Ok::<(), io::Error>(())
        })?;
        Ok(hud)
    }

    fn add_test_pin(class: *const u16) -> io::Result<()> {
        with_app(|app| {
            app.pin_window = unsafe {
                CreateWindowExW(
                    task_style(app.preview, true),
                    class,
                    null(),
                    WS_POPUP,
                    0,
                    0,
                    WIDTH,
                    PIN_HEIGHT,
                    app.header_window,
                    null_mut(),
                    GetModuleHandleW(null()),
                    null(),
                )
            };
            app.pin = Pin::new(
                tool_hub::Tool::Compare,
                "Fixture comparison · Bow attack speed +12%",
            );
            if app.pin_window.is_null() {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        })
    }

    fn work_area_near(point: POINT) -> io::Result<RECT> {
        unsafe {
            let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTOPRIMARY);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if monitor.is_null() || GetMonitorInfoW(monitor, &mut info) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(info.rcWork)
        }
    }

    /// The padlock in screen coordinates, from the header's actual position.
    fn screen_padlock() -> (RECT, RECT) {
        let (header, lock) = with_app(|app| (app.header_window, app.lock_window));
        let mut origin = RECT::default();
        let mut actual = RECT::default();
        unsafe {
            GetWindowRect(header, &mut origin);
            GetWindowRect(lock, &mut actual);
        }
        let expected = box_at(
            origin.left + LOCK.left,
            origin.top + LOCK.top,
            origin.left + LOCK.right,
            origin.top + LOCK.bottom,
        );
        (expected, actual)
    }

    /// Real Windows hit testing, as used for mouse routing: `WindowFromPoint` skips
    /// `WS_EX_TRANSPARENT` and zero-alpha layered pixels for every thread.
    fn assert_lock_boundary(game: HWND, label: &str) {
        let (header, lock, row, body_end, locked) = with_app(|app| {
            (
                app.header_window,
                app.lock_window,
                app.rows.first().map(|(_, rect)| *rect),
                app.body_end,
                app.tracker.tasks_locked,
            )
        });
        assert!(locked, "{label}: the HUD is locked");
        let (target, actual) = screen_padlock();
        assert_eq!(
            (actual.left, actual.top, actual.right, actual.bottom),
            (target.left, target.top, target.right, target.bottom),
            "{label}: the padlock target covers exactly the drawn glyph"
        );
        assert_ne!(
            unsafe { IsWindowVisible(lock) },
            0,
            "{label}: padlock shown"
        );
        let mut origin = RECT::default();
        unsafe { GetWindowRect(header, &mut origin) };
        let at = |x: i32, y: i32| unsafe { WindowFromPoint(POINT { x, y }) };
        let cx = (target.left + target.right) / 2;
        let cy = (target.top + target.bottom) / 2;
        for (name, x, y) in [
            ("center", cx, cy),
            ("left edge", target.left, cy),
            ("right edge", target.right - 1, cy),
            ("top edge", cx, target.top),
            ("bottom edge", cx, target.bottom - 1),
            ("top-left corner", target.left, target.top),
            ("bottom-right corner", target.right - 1, target.bottom - 1),
        ] {
            assert_eq!(at(x, y), lock, "{label}: {name} ({x}, {y}) is the padlock");
        }
        let row = row.expect("the fixture page has an objective");
        for (name, x, y) in [
            ("just left of the padlock", target.left - 1, cy),
            ("just right of the padlock", target.right, cy),
            ("just above the padlock", cx, target.top - 1),
            ("just below the padlock", cx, target.bottom),
            ("header padding", origin.left + 4, origin.top + 4),
            ("act label", origin.left + 30, origin.top + 18),
            ("title", origin.left + 200, origin.top + 18),
            ("objective text", origin.left + 40, origin.top + row.top + 4),
            (
                "objective padding",
                origin.left + WIDTH - 6,
                origin.top + row.top + 4,
            ),
            (
                "notice or bottom padding",
                origin.left + 40,
                origin.top + body_end - 4,
            ),
            (
                "pinned result",
                origin.left + 40,
                origin.top + body_end + PIN_HEIGHT / 2,
            ),
        ] {
            assert_eq!(
                at(x, y),
                game,
                "{label}: {name} ({x}, {y}) reaches the game"
            );
        }
    }

    fn pack(point: POINT) -> LPARAM {
        (((point.y as u16 as u32) << 16) | (point.x as u16 as u32)) as LPARAM
    }

    fn transparent_style(window: HWND) -> bool {
        (unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } & WS_EX_TRANSPARENT as isize) != 0
    }

    /// Delivers the padlock's own messages in the order Windows sends them, through the real
    /// procedures, and checks single-toggle, no-activation and quiet-hover behavior.
    fn check_padlock_clicks(game: HWND, label: &str, opaque_backdrop: bool) {
        let (header, lock) = with_app(|app| (app.header_window, app.lock_window));
        let locked = || with_app(|app| app.tracker.tasks_locked);
        let center = POINT {
            x: (LOCK.right - LOCK.left) / 2,
            y: (LOCK.bottom - LOCK.top) / 2,
        };
        let header_center = POINT {
            x: (LOCK.left + LOCK.right) / 2,
            y: (LOCK.top + LOCK.bottom) / 2,
        };
        let (target, _) = screen_padlock();
        let screen_center = POINT {
            x: (target.left + target.right) / 2,
            y: (target.top + target.bottom) / 2,
        };
        let send = |window: HWND, msg: u32, wp: WPARAM, point: POINT| unsafe {
            SendMessageW(window, msg, wp, pack(point))
        };
        assert_eq!(
            send(lock, WM_NCHITTEST, 0, screen_center),
            HTCLIENT as LRESULT
        );
        assert_eq!(
            send(lock, WM_MOUSEACTIVATE, header as WPARAM, center),
            MA_NOACTIVATE as LRESULT,
            "{label}: the padlock never activates"
        );
        assert_eq!(
            send(lock, WM_SETCURSOR, lock as WPARAM, POINT::default()),
            1,
            "{label}: hover keeps the game's cursor"
        );
        let quiet = with_app(|app| {
            app.update_hover(Some(header_center), Instant::now());
            app.update_hover(Some(header_center), Instant::now() + HOVER_DELAY);
            !app.hover
                && app.hover_position(Some(header_center)).is_none()
                && app.details.explanation.is_none()
        });
        assert!(quiet, "{label}: hover over the locked padlock stays quiet");

        send(lock, WM_LBUTTONUP, 0, center);
        assert!(
            locked(),
            "{label}: a release without a press changes nothing"
        );
        let outside = POINT {
            x: LOCK.right - LOCK.left,
            y: center.y,
        };
        send(lock, WM_LBUTTONDOWN, 0, center);
        send(lock, WM_LBUTTONUP, 0, outside);
        assert!(
            locked(),
            "{label}: a press dragged off the padlock changes nothing"
        );
        send(lock, WM_RBUTTONDOWN, 0, center);
        send(lock, WM_RBUTTONUP, 0, center);
        assert!(locked(), "{label}: right-click does not unlock");

        send(lock, WM_LBUTTONDOWN, 0, center);
        send(lock, WM_LBUTTONUP, 0, center);
        assert!(!locked(), "{label}: one click on the padlock unlocks");
        assert_eq!(
            unsafe { IsWindowVisible(lock) },
            0,
            "{label}: target hidden"
        );
        assert!(
            !transparent_style(header),
            "{label}: header takes the pointer"
        );
        assert_eq!(
            unsafe { GetCapture() },
            null_mut(),
            "{label}: capture released"
        );
        if opaque_backdrop {
            let hit = unsafe { WindowFromPoint(screen_center) };
            assert_eq!(
                hit, header,
                "{label}: the unlocked header owns the same glyph"
            );
        }

        // The same glyph on the unlocked header locks again. Its release must not bounce.
        send(header, WM_LBUTTONUP, 0, header_center);
        assert!(locked(), "{label}: one click on the header padlock locks");
        send(lock, WM_LBUTTONUP, 0, center);
        assert!(locked(), "{label}: the locking release does not unlock");
        assert!(
            transparent_style(header),
            "{label}: header passes input again"
        );
        assert_lock_boundary(game, &format!("{label}, relocked"));
    }

    /// A fixture game in the chosen monitor's top-left corner, and the HUD origin inside it.
    fn open_fixture(
        per_monitor: bool,
        desktop: Option<usize>,
        monitor_point: POINT,
    ) -> io::Result<(FixtureGame, POINT)> {
        let work = work_area_near(monitor_point)?;
        let (left, top) = (work.left + 16, work.top + 16);
        let game = FixtureGame::open(
            box_at(left, top, left + WIDTH + 120, top + 360),
            per_monitor,
            desktop,
        )?;
        let bounds = game.bounds();
        let origin = POINT {
            x: bounds.left + 40,
            y: bounds.top + 40,
        };
        Ok((game, origin))
    }

    const PADLOCK_CASES: [(&str, bool, bool, Backdrop, bool); 5] = [
        ("live expanded dimmed", false, false, Backdrop::Dim, true),
        (
            "live compact transparent",
            false,
            true,
            Backdrop::Transparent,
            false,
        ),
        ("live compact solid", false, true, Backdrop::Solid, true),
        ("preview expanded dimmed", true, false, Backdrop::Dim, true),
        (
            "preview compact transparent",
            true,
            true,
            Backdrop::Transparent,
            false,
        ),
    ];

    /// A private Win32 desktop that is never switched to. Windows on it are not shown to the
    /// user, and no window from the user's desktop, such as a running game, can cover them.
    struct PrivateDesktop(HDESK);

    impl PrivateDesktop {
        fn create() -> io::Result<Self> {
            let stamp = SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(io::Error::other)?
                .as_nanos();
            let name = wide(&format!(
                "CampaignOverlayPadlockTest-{}-{stamp}",
                std::process::id()
            ));
            let desktop =
                unsafe { CreateDesktopW(name.as_ptr(), null(), null(), 0, GENERIC_ALL, null()) };
            if desktop.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(desktop))
        }
    }

    impl Drop for PrivateDesktop {
        // Runs only after the driver and fixture threads that used it have exited.
        fn drop(&mut self) {
            unsafe { CloseDesktop(self.0) };
        }
    }

    #[test]
    fn locked_padlock_is_the_only_click_target() -> io::Result<()> {
        // A fresh driver thread can join the private desktop because it owns no windows yet.
        // The fixture worker joins the same desktop, so every hit test stays on it.
        let desktop = PrivateDesktop::create()?;
        let handle = desktop.0 as usize;
        let driver = thread::spawn(move || {
            if unsafe { SetThreadDesktop(handle as HDESK) } == 0 {
                return Err(io::Error::last_os_error());
            }
            padlock_routing_on_this_desktop(handle)
        });
        // Every window and thread on the desktop is gone before it closes.
        let outcome = driver.join();
        drop(desktop);
        match outcome {
            Ok(result) => result,
            Err(panic) => std::panic::resume_unwind(panic),
        }
    }

    fn padlock_routing_on_this_desktop(desktop: usize) -> io::Result<()> {
        // Shows nonactivating fixture windows in the primary work area's top-left corner and
        // asks Windows which window owns each point. No pointer input is sent.
        for per_monitor in [false, true] {
            let _dpi = per_monitor.then(crate::native_layout::PerMonitorDpi::enter);
            let (game, origin) = open_fixture(per_monitor, Some(desktop), POINT::default())?;
            let context = if per_monitor {
                "per-monitor DPI"
            } else {
                "HUD DPI context"
            };
            for (name, preview, compact, backdrop, opaque) in PADLOCK_CASES {
                let label = format!("{name}, {context}");
                let hud = open_locked_test_hud(preview, origin, compact, backdrop)?;
                assert_lock_boundary(game.window, &label);
                check_padlock_clicks(game.window, &label, opaque);
                let ours = with_app(|app| {
                    [
                        app.header_window,
                        app.task_window,
                        app.pin_window,
                        app.lock_window,
                    ]
                });
                let foreground = unsafe { GetForegroundWindow() };
                assert!(
                    !ours.contains(&foreground) && foreground != game.window,
                    "{label}: no HUD or fixture window took focus"
                );
                if preview {
                    // Keyboard recovery: Escape still closes a locked preview that has focus.
                    let header = ours[0];
                    unsafe { SendMessageW(header, WM_KEYDOWN, VK_ESCAPE as WPARAM, 0) };
                    assert_eq!(unsafe { IsWindow(header) }, 0, "{label}: Escape closes");
                }
                drop(hud);
            }
        }
        Ok(())
    }

    fn pump(milliseconds: u64) {
        let until = Instant::now() + Duration::from_millis(milliseconds);
        let mut message = MSG::default();
        while Instant::now() < until {
            unsafe {
                while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn press(flags: u32) {
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: flags,
                    ..MOUSEINPUT::default()
                },
            },
        };
        unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) };
        pump(120);
    }

    /// Restores the pointer when the real-input test ends, including on failure.
    struct RestoreCursor(POINT);

    impl Drop for RestoreCursor {
        fn drop(&mut self) {
            unsafe { SetCursorPos(self.0.x, self.0.y) };
        }
    }

    /// Moves the pointer and refuses to continue unless Windows routes that point to
    /// `expected`. Nothing is pressed when another window covers the fixture.
    fn point_at(x: i32, y: i32, expected: HWND) -> io::Result<()> {
        unsafe { SetCursorPos(x, y) };
        pump(80);
        let mut actual = POINT::default();
        let owner = unsafe {
            GetCursorPos(&mut actual);
            WindowFromPoint(POINT { x, y })
        };
        if (actual.x, actual.y) != (x, y) || owner != expected {
            return Err(io::Error::other(format!(
                "({x}, {y}) is not routed to the fixture window, so no input was sent"
            )));
        }
        Ok(())
    }

    fn real_click(x: i32, y: i32, expected: HWND) -> io::Result<()> {
        point_at(x, y, expected)?;
        press(MOUSEEVENTF_LEFTDOWN);
        press(MOUSEEVENTF_LEFTUP);
        Ok(())
    }

    #[test]
    #[ignore = "moves the real pointer and sends left clicks to fixture windows; run alone on an idle Windows desktop"]
    fn padlock_takes_a_real_click_and_the_game_keeps_the_rest() -> io::Result<()> {
        let mut saved = POINT::default();
        unsafe { GetCursorPos(&mut saved) };
        let _restore = RestoreCursor(saved);
        // Deliberately on the active desktop: real pointer input only reaches that one.
        let (game, origin) = open_fixture(false, None, saved)?;
        let locked = || with_app(|app| app.tracker.tasks_locked);
        let presses = || GAME_PRESSES.load(SeqCst);
        for (name, preview, compact) in [
            ("live compact", false, true),
            ("live expanded", false, false),
            ("preview compact", true, true),
        ] {
            let _hud = open_locked_test_hud(preview, origin, compact, Backdrop::Dim)?;
            let (header, lock) = with_app(|app| (app.header_window, app.lock_window));
            let (target, _) = screen_padlock();
            let cx = (target.left + target.right) / 2;
            let cy = (target.top + target.bottom) / 2;
            let title = (origin.x + 200, origin.y + 18);
            // Check every target before the first press, so a covering window stops the run.
            for (x, y, owner) in [
                (title.0, title.1, game.window),
                (target.right, cy, game.window),
                (cx, cy, lock),
            ] {
                point_at(x, y, owner)?;
            }

            let before = presses();
            real_click(title.0, title.1, game.window)?;
            assert_eq!((presses() - before, locked()), (1, true), "{name}: title");
            let before = presses();
            real_click(target.right, cy, game.window)?;
            assert_eq!((presses() - before, locked()), (1, true), "{name}: beside");
            let before = presses();
            real_click(cx, cy, lock)?;
            assert_eq!((presses() - before, locked()), (0, false), "{name}: unlock");
            let before = presses();
            real_click(cx, cy, header)?;
            assert_eq!((presses() - before, locked()), (0, true), "{name}: relock");

            // A drag that starts on the game title, crosses the padlock and ends past it.
            let path = (title.0..target.right + 12).step_by(3);
            for x in path.clone() {
                let owner = if (target.left..target.right).contains(&x) {
                    lock
                } else {
                    game.window
                };
                point_at(x, cy, owner)?;
            }
            point_at(title.0, cy, game.window)?;
            let (before, released, moved) = (
                presses(),
                GAME_RELEASES.load(SeqCst),
                GAME_CAPTURED_MOVES.load(SeqCst),
            );
            press(MOUSEEVENTF_LEFTDOWN);
            for x in path {
                unsafe { SetCursorPos(x, cy) };
                pump(10);
            }
            press(MOUSEEVENTF_LEFTUP);
            let drag = (
                presses() - before,
                GAME_RELEASES.load(SeqCst) - released,
                GAME_CAPTURED_MOVES.load(SeqCst) > moved,
                locked(),
            );
            assert_eq!(
                drag,
                (1, 1, true, true),
                "{name}: game drag crosses the padlock"
            );
        }
        Ok(())
    }
}
