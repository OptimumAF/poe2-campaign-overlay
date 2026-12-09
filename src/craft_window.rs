use std::{
    cell::RefCell,
    collections::VecDeque,
    io,
    mem::size_of,
    path::PathBuf,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};

use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            BeginPaint, DT_END_ELLIPSIS, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, EndPaint,
            GetMonitorInfoW, HDC, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO,
            MonitorFromWindow, PAINTSTRUCT, ScreenToClient,
        },
        System::{
            DataExchange::{
                AddClipboardFormatListener, GetClipboardOwner, GetClipboardSequenceNumber,
                RemoveClipboardFormatListener,
            },
            LibraryLoader::GetModuleHandleW,
            SystemInformation::GetTickCount,
        },
        UI::{
            Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
    w,
};

use crate::{
    craft_check::{
        Check, Clipboard, CopyRequest, FAILED, Game, Gate, Press, ResultText, Settings, Target,
    },
    item_clipboard::Clipboard as ItemClipboard,
    windows::{Font, box_at, draw_text, fill, game_bounds, game_window, rgb},
};

const CLASS: *const u16 = w!("CampaignOverlayCraftCheck");
const PREVIEW_CLASS: *const u16 = w!("CampaignOverlayCraftPreview");
const BANNER_STYLE: u32 =
    WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
const ACTION: u32 = WM_APP + 21;
const INVALIDATE: u32 = WM_APP + 22;
const SETTINGS_CHANGED: u32 = WM_APP + 23;
const COPY_TIMER: usize = 1;
const CONFETTI_TIMER: usize = 2;
const PREVIEW_TIMER: usize = 3;
const PREVIEW_MS: u32 = 5_000;
const COPY_MS: u32 = 1400;
const CONFETTI_DURATION: Duration = Duration::from_millis(720);
const WIDTH: i32 = 530;
const HEIGHT: i32 = 172;
const KEY_L: VIRTUAL_KEY = b'L' as VIRTUAL_KEY;
const KEY_K: VIRTUAL_KEY = b'K' as VIRTUAL_KEY;
const KEY_C: VIRTUAL_KEY = b'C' as VIRTUAL_KEY;
const MODIFIERS: [VIRTUAL_KEY; 4] = [VK_LCONTROL, VK_RCONTROL, VK_LSHIFT, VK_RSHIFT];
const COPY_INPUT_TAG: usize = 0x4352_4654;

thread_local! {
    static TOOL: RefCell<Option<Tool>> = const { RefCell::new(None) };
    static WATCH: RefCell<Option<Watch>> = const { RefCell::new(None) };
    static PREVIEW: RefCell<Option<BannerPreview>> = const { RefCell::new(None) };
}

enum Notice {
    Checking,
    Failed(&'static str),
    Result(ResultText, Roll),
}

/// Whether the shown result still describes the item and can arm one Roll.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Roll {
    /// A fresh verified check: one Ctrl+Shift+K roll is available.
    Ready,
    /// The one roll was sent. The result describes the item before that roll.
    Used,
    /// Settings preview. Nothing was checked, and Roll is never available.
    Preview,
}

/// The text a banner shows for one notice. Kept separate from painting so each
/// lifecycle state can be checked without a window or game input.
struct BannerCopy {
    heading: &'static str,
    detail: String,
    hint: &'static str,
    /// A current match: amber heading and highlighted evidence.
    matched: bool,
}

fn banner_copy(notice: &Notice) -> BannerCopy {
    let (heading, detail, hint, matched) = match notice {
        Notice::Checking => (
            "Checking item…",
            "Waiting for the game's clipboard update.".to_owned(),
            "Roll unavailable while checking · Release to dismiss",
            false,
        ),
        Notice::Failed(detail) => (
            FAILED,
            (*detail).to_owned(),
            "Roll unavailable · Release to dismiss",
            false,
        ),
        Notice::Result(result, Roll::Used) => (
            "Rolled · not checked yet",
            match result {
                ResultText::Match(text) => format!("Before this roll: {text}"),
                ResultText::Miss => "The item before this roll didn’t match.".to_owned(),
            },
            "Roll used · Ctrl+Shift+L checks the new item · Release to dismiss",
            false,
        ),
        Notice::Result(ResultText::Match(text), roll) => (
            "Target matched",
            text.clone(),
            if *roll == Roll::Ready {
                "Roll ready · Ctrl+Shift+K rerolls this match · Release to keep"
            } else {
                "Preview only · Roll unavailable · closes automatically"
            },
            true,
        ),
        Notice::Result(ResultText::Miss, roll) => (
            "No match",
            "The checked item didn’t match this target.".to_owned(),
            if *roll == Roll::Ready {
                "Roll ready · Ctrl+Shift+K rolls once · Release to dismiss"
            } else {
                "Preview only · Roll unavailable · closes automatically"
            },
            false,
        ),
    };
    BannerCopy {
        heading,
        detail,
        hint,
        matched,
    }
}

/// After the one Roll click is sent, the shown result no longer describes the item.
fn after_roll(notice: Option<Notice>) -> Option<Notice> {
    match notice {
        Some(Notice::Result(result, _)) => Some(Notice::Result(result, Roll::Used)),
        other => other,
    }
}

struct BannerPreview {
    window: HWND,
    notice: Notice,
    target: String,
    burst: Option<Instant>,
}

struct Watch {
    window: HWND,
    game: Option<Game>,
    hold: usize,
    check: Press,
    roll: Press,
    modifiers: u8,
    actions: VecDeque<(usize, VIRTUAL_KEY)>,
}

impl Watch {
    fn chord_down(&self) -> bool {
        self.modifiers & 0b0011 != 0
            && self.modifiers & 0b1100 != 0
            && ![VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(key_down)
    }

    fn invalidate(&mut self) {
        self.hold = self.hold.wrapping_add(1);
        self.actions.clear();
        unsafe { PostMessageW(self.window, INVALIDATE, self.hold, 0) };
    }
}

struct Tool {
    window: HWND,
    path: PathBuf,
    settings: Settings,
    target: Option<Target>,
    gate: Gate,
    hold: usize,
    keyboard: HHOOK,
    focus: HWINEVENTHOOK,
    notice: Option<Notice>,
    burst: Option<Instant>,
    copy_until: Option<Instant>,
}

pub fn start(path: PathBuf) -> io::Result<()> {
    unsafe {
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: CLASS,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(io::Error::last_os_error());
        }
        let window = CreateWindowExW(
            BANNER_STYLE,
            CLASS,
            w!("Smart Rolling"),
            WS_POPUP,
            0,
            0,
            WIDTH,
            HEIGHT,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        if SetLayeredWindowAttributes(window, 0, 247, LWA_ALPHA) == 0
            || AddClipboardFormatListener(window) == 0
        {
            let error = io::Error::last_os_error();
            DestroyWindow(window);
            return Err(error);
        }
        let mut tool = Tool {
            window,
            path,
            settings: Settings::default(),
            target: None,
            gate: Gate::default(),
            hold: 0,
            keyboard: null_mut(),
            focus: null_mut(),
            notice: None,
            burst: None,
            copy_until: None,
        };
        let result = tool.reload();
        TOOL.with(|slot| slot.replace(Some(tool)));
        result
    }
}

pub fn stop() {
    TOOL.with(|slot| {
        if let Some(mut tool) = slot.borrow_mut().take() {
            tool.unwatch();
            unsafe {
                RemoveClipboardFormatListener(tool.window);
                DestroyWindow(tool.window);
            }
        }
    });
}

pub fn settings_changed() {
    unsafe {
        let window = FindWindowW(CLASS, null());
        if !window.is_null() {
            PostMessageW(window, SETTINGS_CHANGED, 0, 0);
        }
    }
}

pub fn preview(owner: HWND, target: String, result: ResultText, confetti: bool) -> io::Result<()> {
    let existing = PREVIEW.with(|slot| slot.borrow_mut().take());
    if let Some(existing) = existing {
        unsafe { DestroyWindow(existing.window) };
    }
    unsafe {
        let monitor = MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return Err(io::Error::last_os_error());
        }
        let instance = GetModuleHandleW(null());
        let mut registered = WNDCLASSW::default();
        if GetClassInfoW(instance, PREVIEW_CLASS, &mut registered) == 0
            && RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(preview_proc),
                hInstance: instance,
                lpszClassName: PREVIEW_CLASS,
                ..Default::default()
            }) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let work = info.rcWork;
        let (left, top) = banner_position(work);
        let window = CreateWindowExW(
            BANNER_STYLE,
            PREVIEW_CLASS,
            w!("Craft Check banner preview"),
            WS_POPUP,
            left,
            top,
            WIDTH,
            HEIGHT,
            owner,
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        if SetLayeredWindowAttributes(window, 0, 247, LWA_ALPHA) == 0
            || SetTimer(window, PREVIEW_TIMER, PREVIEW_MS, None) == 0
        {
            let error = io::Error::last_os_error();
            DestroyWindow(window);
            return Err(error);
        }
        let burst = (shows_celebration(
            matches!(&result, ResultText::Match(_)),
            confetti,
            motion_allowed(),
        ) && SetTimer(window, CONFETTI_TIMER, 32, None) != 0)
            .then(Instant::now);
        PREVIEW.with(|slot| {
            slot.replace(Some(BannerPreview {
                window,
                notice: Notice::Result(result, Roll::Preview),
                target,
                burst,
            }))
        });
        ShowWindow(window, SW_SHOWNOACTIVATE);
    }
    Ok(())
}

fn banner_position(bounds: RECT) -> (i32, i32) {
    (
        bounds.left + ((bounds.right - bounds.left - WIDTH) / 2).max(0),
        (bounds.bottom - HEIGHT - 118).max(bounds.top),
    )
}

unsafe extern "system" fn preview_proc(
    window: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    unsafe {
        match message {
            WM_NCHITTEST => return HTTRANSPARENT as LRESULT,
            WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
            WM_ERASEBKGND => return 1,
            WM_TIMER if wp == PREVIEW_TIMER => {
                DestroyWindow(window);
                return 0;
            }
            WM_TIMER if wp == CONFETTI_TIMER => {
                PREVIEW.with(|slot| {
                    if let Some(preview) = slot
                        .borrow_mut()
                        .as_mut()
                        .filter(|preview| preview.window == window)
                        && preview
                            .burst
                            .is_none_or(|burst| burst.elapsed() >= CONFETTI_DURATION)
                    {
                        preview.burst = None;
                        KillTimer(window, CONFETTI_TIMER);
                    }
                });
                InvalidateRect(window, null(), 0);
                return 0;
            }
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(window, &mut paint);
                PREVIEW.with(|slot| {
                    if let Some(preview) = slot
                        .borrow()
                        .as_ref()
                        .filter(|preview| preview.window == window)
                    {
                        paint_banner(dc, &preview.notice, &preview.target, preview.burst);
                    }
                });
                EndPaint(window, &paint);
                return 0;
            }
            WM_NCDESTROY => {
                PREVIEW.with(|slot| {
                    let mut preview = slot.borrow_mut();
                    if preview
                        .as_ref()
                        .is_some_and(|preview| preview.window == window)
                    {
                        preview.take();
                    }
                });
            }
            _ => {}
        }
        DefWindowProcW(window, message, wp, lp)
    }
}

impl Tool {
    fn reload(&mut self) -> io::Result<()> {
        let settings = Settings::load(&self.path).inspect_err(|_| self.cancel())?;
        if self.settings == settings && (!settings.enabled || !self.keyboard.is_null()) {
            return Ok(());
        }
        self.cancel();
        WATCH.with(|slot| {
            if let Some(watch) = slot.borrow_mut().as_mut() {
                watch.invalidate();
            }
        });
        let target = settings.enabled.then(|| settings.target()).transpose()?;
        self.settings = settings;
        self.target = target;
        if self.target.is_none() {
            self.unwatch();
        } else if self.keyboard.is_null() {
            self.watch()?;
        }
        Ok(())
    }

    fn watch(&mut self) -> io::Result<()> {
        let mut watch = Watch {
            window: self.window,
            game: focused_game(),
            hold: self.hold.wrapping_add(1),
            check: Press::default(),
            roll: Press::default(),
            modifiers: MODIFIERS
                .into_iter()
                .enumerate()
                .fold(0, |mask, (index, key)| {
                    mask | (u8::from(key_down(key)) << index)
                }),
            actions: VecDeque::new(),
        };
        watch.check.initially_down(key_down(KEY_L));
        watch.roll.initially_down(key_down(KEY_K));
        self.hold = watch.hold;
        WATCH.with(|slot| slot.replace(Some(watch)));
        unsafe {
            self.focus = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                null_mut(),
                Some(foreground_changed),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            );
            self.keyboard = SetWindowsHookExW(
                WH_KEYBOARD_LL,
                Some(keyboard_event),
                GetModuleHandleW(null()),
                0,
            );
        }
        if self.focus.is_null() || self.keyboard.is_null() {
            let error = io::Error::last_os_error();
            self.unwatch();
            return Err(error);
        }
        Ok(())
    }

    fn unwatch(&mut self) {
        WATCH.with(|slot| slot.replace(None));
        unsafe {
            if !self.keyboard.is_null() {
                UnhookWindowsHookEx(self.keyboard);
                self.keyboard = null_mut();
            }
            if !self.focus.is_null() {
                UnhookWinEvent(self.focus);
                self.focus = null_mut();
            }
        }
    }

    fn cancel(&mut self) {
        self.gate.cancel();
        self.notice = None;
        self.burst = None;
        self.copy_until = None;
        unsafe {
            KillTimer(self.window, COPY_TIMER);
            KillTimer(self.window, CONFETTI_TIMER);
            ShowWindow(self.window, SW_HIDE);
        }
    }

    fn current(&mut self, hold: usize) -> Option<Game> {
        let (current_hold, game) = WATCH.with(|slot| {
            let watch = slot.try_borrow().ok()?;
            let watch = watch.as_ref()?;
            Some((watch.hold, watch.game.filter(|_| watch.chord_down())))
        })?;
        if self.hold != current_hold {
            self.cancel();
            self.hold = current_hold;
        }
        game.filter(|&game| hold == current_hold && focused_game() == Some(game))
    }

    fn action(&mut self, hold: usize, key: VIRTUAL_KEY) {
        let Some(game) = self.current(hold).filter(|_| self.target.is_some()) else {
            return;
        };
        let sequence = unsafe { GetClipboardSequenceNumber() };
        match key {
            KEY_L => {
                if sequence == 0 || !cursor_over_game(game) {
                    self.gate.cancel();
                    self.show(
                        game,
                        Notice::Failed("Hover a PoE 2 item and press L."),
                        false,
                    );
                    return;
                }
                let request = CopyRequest {
                    game,
                    hold,
                    sequence,
                    requested_at: unsafe { GetTickCount() },
                };
                match self.gate.check(request) {
                    Check::AlreadyChecking => {}
                    Check::DrainPrevious => self.show(
                        game,
                        Notice::Failed(
                            "Copy an item manually with Ctrl+C, then hold Ctrl+Shift and press L.",
                        ),
                        false,
                    ),
                    Check::Copy => {
                        if unsafe { SetTimer(self.window, COPY_TIMER, COPY_MS, None) } == 0 {
                            self.gate.copy_never_sent();
                            self.show(
                                game,
                                Notice::Failed("The clipboard check could not start."),
                                false,
                            );
                            return;
                        }
                        self.copy_until =
                            Some(Instant::now() + Duration::from_millis(u64::from(COPY_MS)));
                        match copy_item() {
                            Sent::All => self.show(game, Notice::Checking, false),
                            sent => {
                                unsafe { KillTimer(self.window, COPY_TIMER) };
                                self.copy_until = None;
                                if sent == Sent::None {
                                    self.gate.copy_never_sent();
                                } else {
                                    self.gate.cancel();
                                }
                                self.show(
                                    game,
                                    Notice::Failed(
                                        "Windows did not send the complete copy shortcut.",
                                    ),
                                    false,
                                );
                            }
                        }
                    }
                }
            }
            KEY_K => {
                if !self.gate.roll(game, hold, sequence) {
                    return;
                }
                if self.current(hold) != Some(game)
                    || !cursor_over_game(game)
                    || key_down(VK_LBUTTON)
                    || key_down(VK_RBUTTON)
                {
                    self.show(
                        game,
                        Notice::Failed("Hover the item with your selected currency, then press L."),
                        false,
                    );
                    return;
                }
                if click_once() != Sent::All {
                    self.show(
                        game,
                        Notice::Failed("Windows did not send one complete click."),
                        false,
                    );
                } else if let Some(notice) = after_roll(self.notice.take()) {
                    self.show(game, notice, false);
                }
            }
            _ => {}
        }
    }

    fn clipboard(&mut self, posted_at: u32) {
        if !self.gate.tracking_copy() {
            return;
        }
        let sequence = unsafe { GetClipboardSequenceNumber() };
        let owner = process_of(unsafe { GetClipboardOwner() });
        let hold = WATCH.with(|slot| slot.borrow().as_ref().map(|watch| watch.hold));
        let game = hold.and_then(|hold| self.current(hold));
        if game.is_none() {
            self.gate.cancel();
        }
        let was_ready = self.gate.ready();
        match self.gate.clipboard(sequence, owner, posted_at) {
            Clipboard::Ignore => {
                if was_ready
                    && !self.gate.ready()
                    && let Some(game) = game
                {
                    self.show(
                        game,
                        Notice::Failed("The clipboard changed. Press L for a new check."),
                        false,
                    );
                }
            }
            Clipboard::Failed => {
                unsafe { KillTimer(self.window, COPY_TIMER) };
                self.copy_until = None;
                if let Some(game) = game {
                    self.show(
                        game,
                        Notice::Failed("The clipboard update did not come from PoE 2."),
                        false,
                    );
                }
            }
            Clipboard::Read(request) => {
                unsafe { KillTimer(self.window, COPY_TIMER) };
                if game != Some(request.game) || hold != Some(request.hold) {
                    return;
                }
                if self
                    .copy_until
                    .take()
                    .is_none_or(|deadline| Instant::now() > deadline)
                {
                    self.show(
                        request.game,
                        Notice::Failed("The copied item arrived too late. Press L to check again."),
                        false,
                    );
                    return;
                }
                let result = clipboard_text(self.window, sequence, request.game.process).and_then(
                    |(text, sequence)| {
                        self.target
                            .as_ref()?
                            .inspect(&text)
                            .map(|result| (result, sequence))
                    },
                );
                let Some(game) = self.current(request.hold) else {
                    return;
                };
                if let Some((result, sequence)) = result
                    && self.gate.completed(request, game, request.hold, sequence)
                {
                    let celebration = matches!(result, ResultText::Match(_));
                    self.show(game, Notice::Result(result, Roll::Ready), celebration);
                } else {
                    self.show(
                        game,
                        Notice::Failed(
                            "No fresh English PoE 2 item was available. Press L to check again.",
                        ),
                        false,
                    );
                }
            }
        }
    }

    fn deadline(&mut self) {
        if self
            .copy_until
            .is_none_or(|deadline| Instant::now() < deadline)
        {
            return;
        }
        self.copy_until = None;
        unsafe { KillTimer(self.window, COPY_TIMER) };
        self.gate.cancel();
        if let Some(game) = self.current(self.hold) {
            self.show(game, Notice::Failed("No item copy arrived. Copy an item manually with Ctrl+C before checking again."), false);
        }
    }

    fn show(&mut self, game: Game, notice: Notice, celebrate: bool) {
        let Some(bounds) = game_bounds(game.window as HWND) else {
            return;
        };
        self.notice = Some(notice);
        self.burst = None;
        unsafe {
            KillTimer(self.window, CONFETTI_TIMER);
            if shows_celebration(celebrate, self.settings.confetti, motion_allowed())
                && SetTimer(self.window, CONFETTI_TIMER, 32, None) != 0
            {
                self.burst = Some(Instant::now());
            }
            let (left, top) = banner_position(bounds);
            SetWindowPos(
                self.window,
                HWND_TOPMOST,
                left,
                top,
                WIDTH,
                HEIGHT,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            InvalidateRect(self.window, null(), 0);
        }
    }

    fn paint(&self, dc: HDC) {
        let Some(notice) = &self.notice else { return };
        let target = self
            .target
            .as_ref()
            .map_or("", |target| target.name.as_str());
        paint_banner(dc, notice, target, self.burst);
    }
}

fn paint_banner(dc: HDC, notice: &Notice, target: &str, burst: Option<Instant>) {
    let amber = rgb(249, 193, 109);
    let text = rgb(233, 232, 229);
    fill(dc, box_at(0, 0, WIDTH, HEIGHT), rgb(23, 24, 30));
    fill(dc, box_at(0, 0, WIDTH, 3), amber);
    if let Some(burst) = burst {
        draw_confetti(dc, burst.elapsed());
    }
    let BannerCopy {
        heading,
        detail,
        hint,
        matched,
    } = banner_copy(notice);
    let detail = bounded_excerpt(&detail);
    // Amber marks a current match only; a miss, a used roll and failures read in plain text.
    let heading_color = if matched { amber } else { text };
    if matched {
        fill(dc, box_at(24, 66, WIDTH - 24, 127), rgb(63, 47, 31));
    }
    draw_text(
        dc,
        box_at(24, 12, WIDTH - 24, 44),
        heading,
        heading_color,
        25,
        Font::Label,
        DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
    );
    draw_text(
        dc,
        box_at(24, 45, WIDTH - 24, 64),
        target,
        rgb(194, 198, 210),
        13,
        Font::Label,
        DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
    );
    draw_text(
        dc,
        box_at(33, 72, WIDTH - 32, 123),
        &detail,
        if matched { amber } else { text },
        15,
        Font::Body,
        DT_WORDBREAK | DT_END_ELLIPSIS,
    );
    draw_text(
        dc,
        box_at(24, 134, WIDTH - 24, 162),
        hint,
        rgb(173, 176, 187),
        13,
        Font::Label,
        DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
    );
}

fn bounded_excerpt(detail: &str) -> String {
    let mut chars = detail.chars();
    let mut excerpt = chars.by_ref().take(154).collect::<String>();
    if chars.next().is_some() {
        excerpt.push('…');
    }
    excerpt
}

fn motion_allowed() -> bool {
    let mut allowed = 0i32;
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut allowed as *mut i32).cast(),
            0,
        ) != 0
            && allowed != 0
    }
}

fn shows_celebration(matched: bool, enabled: bool, system_motion: bool) -> bool {
    matched && enabled && system_motion
}

fn draw_confetti(dc: windows_sys::Win32::Graphics::Gdi::HDC, elapsed: Duration) {
    let tick = elapsed.as_millis().min(CONFETTI_DURATION.as_millis()) as i32;
    let colors = [
        rgb(240, 185, 106),
        rgb(236, 104, 124),
        rgb(113, 178, 180),
        rgb(224, 215, 171),
    ];
    for particle in 0..24 {
        let start_x = (particle * 103 + 19) % WIDTH;
        let x = start_x + (particle % 7 - 3) * tick / 33;
        let y = (particle * 19) % 42 - 38 + tick * tick / 2900;
        if (0..WIDTH - 5).contains(&x) && (3..HEIGHT - 8).contains(&y) {
            fill(
                dc,
                box_at(x, y, x + 5, y + 7),
                colors[particle as usize % colors.len()],
            );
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
        WM_NCHITTEST => return HTTRANSPARENT as LRESULT,
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_ERASEBKGND => return 1,
        _ => {}
    }
    let posted_at = unsafe { GetMessageTime() } as u32;
    let handled = TOOL.with(|slot| {
        let Ok(mut tool) = slot.try_borrow_mut() else {
            return false;
        };
        let Some(tool) = tool.as_mut().filter(|tool| tool.window == window) else {
            return false;
        };
        match message {
            ACTION => {
                let action =
                    WATCH.with(|slot| slot.try_borrow_mut().ok()?.as_mut()?.actions.pop_front());
                if let Some((hold, key)) = action {
                    tool.action(hold, key);
                }
            }
            INVALIDATE => {
                if WATCH.with(|slot| slot.borrow().as_ref().is_some_and(|watch| watch.hold == wp))
                    && tool.hold != wp
                {
                    tool.cancel();
                    tool.hold = wp;
                }
            }
            SETTINGS_CHANGED => {
                if let Err(error) = tool.reload() {
                    tool.unwatch();
                    crate::windows::show_error(&format!("Smart Rolling could not start. {error}"));
                }
            }
            WM_CLIPBOARDUPDATE => tool.clipboard(posted_at),
            WM_TIMER if wp == COPY_TIMER => tool.deadline(),
            WM_TIMER if wp == CONFETTI_TIMER => {
                if tool
                    .burst
                    .is_none_or(|burst| burst.elapsed() >= CONFETTI_DURATION)
                {
                    tool.burst = None;
                    unsafe { KillTimer(window, CONFETTI_TIMER) };
                }
                unsafe { InvalidateRect(window, null(), 0) };
            }
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = unsafe { BeginPaint(window, &mut paint) };
                tool.paint(dc);
                unsafe { EndPaint(window, &paint) };
            }
            _ => return false,
        }
        true
    });
    if handled {
        0
    } else {
        unsafe { DefWindowProcW(window, message, wp, lp) }
    }
}

unsafe extern "system" fn foreground_changed(
    _: HWINEVENTHOOK,
    _: u32,
    window: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    WATCH.with(|slot| {
        if let Ok(mut slot) = slot.try_borrow_mut()
            && let Some(watch) = slot.as_mut()
        {
            watch.game = focused_game().filter(|game| game.window == window as usize);
            watch.invalidate();
        }
    });
}

unsafe extern "system" fn keyboard_event(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let event = unsafe { &*(lp as *const KBDLLHOOKSTRUCT) };
        if event.flags & LLKHF_INJECTED != 0
            && event.flags & LLKHF_UP == 0
            && event.vkCode as VIRTUAL_KEY == KEY_C
            && event.dwExtraInfo != COPY_INPUT_TAG
        {
            WATCH.with(|slot| {
                if let Ok(mut watch) = slot.try_borrow_mut()
                    && let Some(watch) = watch.as_mut()
                {
                    watch.invalidate();
                }
            });
        }
        if event.flags & LLKHF_INJECTED == 0 {
            let down = event.flags & LLKHF_UP == 0;
            let key = event.vkCode as VIRTUAL_KEY;
            let captured = WATCH.with(|slot| {
                let Ok(mut slot) = slot.try_borrow_mut() else {
                    return false;
                };
                let Some(watch) = slot.as_mut() else {
                    return false;
                };
                if let Some(index) = MODIFIERS.iter().position(|&modifier| modifier == key) {
                    let mask = 1 << index;
                    if down {
                        watch.modifiers |= mask;
                    } else {
                        watch.modifiers &= !mask;
                        watch.invalidate();
                    }
                } else if down && key == KEY_C && watch.modifiers & 0b0011 != 0 {
                    watch.invalidate();
                }
                let eligible = watch.chord_down()
                    && watch.game.is_some_and(|game| unsafe {
                        GetForegroundWindow() as usize == game.window
                    });
                let press = match key {
                    KEY_L => &mut watch.check,
                    KEY_K => &mut watch.roll,
                    _ => return false,
                };
                let (invoke, captured) = press.event(down, eligible);
                if invoke {
                    // The message only wakes the window. Its payload cannot
                    // manufacture a manual keyboard press.
                    watch.actions.push_back((watch.hold, key));
                    if unsafe { PostMessageW(watch.window, ACTION, 0, 0) } == 0 {
                        watch.actions.pop_back();
                    }
                }
                captured
            });
            if captured {
                return 1;
            }
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, wp, lp) }
}

fn key_down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(i32::from(key)) < 0 }
}

fn process_of(window: HWND) -> Option<u32> {
    if window.is_null() {
        return None;
    }
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(window, &mut process) };
    (process != 0).then_some(process)
}

fn focused_game() -> Option<Game> {
    let window = game_window()?;
    (unsafe { GetForegroundWindow() } == window).then_some(Game {
        window: window as usize,
        process: process_of(window)?,
    })
}

fn cursor_over_game(game: Game) -> bool {
    let mut point = POINT::default();
    let mut client = RECT::default();
    let window = game.window as HWND;
    unsafe {
        if GetCursorPos(&mut point) == 0
            || GetAncestor(WindowFromPoint(point), GA_ROOT) != window
            || GetClientRect(window, &mut client) == 0
        {
            return false;
        }
        ScreenToClient(window, &mut point) != 0
            && (client.left..client.right).contains(&point.x)
            && (client.top..client.bottom).contains(&point.y)
    }
}

fn clipboard_text(window: HWND, expected: u32, process: u32) -> Option<(String, u32)> {
    let clipboard = ItemClipboard::open(window)?;
    unsafe {
        if GetClipboardSequenceNumber() != expected
            || process_of(GetClipboardOwner()) != Some(process)
        {
            return None;
        }
        let text = clipboard.unicode_text()?;
        let sequence = GetClipboardSequenceNumber();
        (sequence != 0 && process_of(GetClipboardOwner()) == Some(process))
            .then_some((text, sequence))
    }
}

#[derive(PartialEq, Eq)]
enum Sent {
    All,
    None,
    Partial(usize),
}

fn send(inputs: &[INPUT]) -> Sent {
    let count = inputs.len() as u32;
    match unsafe { SendInput(count, inputs.as_ptr(), size_of::<INPUT>() as i32) } {
        0 => Sent::None,
        sent if sent == count => Sent::All,
        sent => Sent::Partial(sent as usize),
    }
}

fn copy_item() -> Sent {
    let key = |vk, flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: flags,
                dwExtraInfo: COPY_INPUT_TAG,
                ..KEYBDINPUT::default()
            },
        },
    };
    // Hold Ctrl throughout. Temporarily lift each physical Shift key in the
    // same input batch so the game receives its ordinary Ctrl+C shortcut.
    let shifts = [VK_LSHIFT, VK_RSHIFT]
        .into_iter()
        .filter(|&shift| key_down(shift))
        .collect::<Vec<_>>();
    if shifts.is_empty() || !key_down(VK_CONTROL) || key_down(KEY_C) {
        return Sent::None;
    }
    let mut input = shifts
        .iter()
        .map(|&shift| key(shift, KEYEVENTF_KEYUP))
        .collect::<Vec<_>>();
    input.extend([key(KEY_C, 0), key(KEY_C, KEYEVENTF_KEYUP)]);
    input.extend(shifts.iter().map(|&shift| key(shift, 0)));
    let sent = send(&input);
    if let Sent::Partial(count) = sent {
        // Restore only keys already changed by the partial batch. Never
        // send another C down to retry the copy.
        let mut restore = Vec::new();
        if count == shifts.len() + 1 {
            restore.push(key(KEY_C, KEYEVENTF_KEYUP));
        }
        let lifted = count.min(shifts.len());
        let already_restored = count.saturating_sub(shifts.len() + 2);
        restore.extend(
            shifts[already_restored..lifted]
                .iter()
                .map(|&shift| key(shift, 0)),
        );
        if !restore.is_empty() {
            send(&restore);
        }
    }
    sent
}

fn click_packet() -> [INPUT; 2] {
    let button = |flags| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                ..MOUSEINPUT::default()
            },
        },
    };
    [button(MOUSEEVENTF_LEFTDOWN), button(MOUSEEVENTF_LEFTUP)]
}

fn click_once() -> Sent {
    let packet = click_packet();
    let sent = send(&packet);
    if sent == Sent::Partial(1) {
        // A partial click must not leave the button held or press it again.
        send(&packet[1..]);
    }
    sent
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roll_packet_is_one_left_click_and_has_no_movement_flags() {
        let inputs = click_packet();
        assert!(inputs.iter().all(|input| input.r#type == INPUT_MOUSE));
        let down = unsafe { inputs[0].Anonymous.mi };
        let up = unsafe { inputs[1].Anonymous.mi };
        assert_eq!(down.dwFlags, MOUSEEVENTF_LEFTDOWN);
        assert_eq!(up.dwFlags, MOUSEEVENTF_LEFTUP);
        assert_eq!((down.dx, down.dy, up.dx, up.dy), (0, 0, 0, 0));
    }

    #[test]
    fn banner_states_say_whether_the_result_is_current_and_roll_is_available() {
        let matched = || ResultText::Match("+12% increased Attack Speed".into());
        let copy = |notice: Notice| banner_copy(&notice);

        // Fresh verified results: both result types arm exactly one roll and say so.
        let fresh_match = copy(Notice::Result(matched(), Roll::Ready));
        assert_eq!(fresh_match.heading, "Target matched");
        assert!(fresh_match.matched);
        assert_eq!(fresh_match.detail, "+12% increased Attack Speed");
        assert!(fresh_match.hint.starts_with("Roll ready"));
        assert!(
            fresh_match.hint.contains("rerolls this match") && fresh_match.hint.contains("keep"),
            "a ready match warns that rolling replaces it"
        );
        let fresh_miss = copy(Notice::Result(ResultText::Miss, Roll::Ready));
        assert_eq!(fresh_miss.heading, "No match");
        assert!(!fresh_miss.matched);
        assert!(fresh_miss.hint.starts_with("Roll ready"));
        assert!(fresh_miss.hint.contains("Ctrl+Shift+K"));

        // After the roll the old result is history: no match heading, highlight or Roll.
        for (result, before) in [
            (matched(), "Before this roll: +12% increased Attack Speed"),
            (ResultText::Miss, "The item before this roll didn’t match."),
        ] {
            let used = copy(Notice::Result(result, Roll::Used));
            assert_eq!(used.heading, "Rolled · not checked yet");
            assert!(!used.matched);
            assert_eq!(used.detail, before);
            assert!(used.hint.starts_with("Roll used"));
            assert!(used.hint.contains("Ctrl+Shift+L"));
            assert!(!used.hint.contains("Ctrl+Shift+K"));
        }

        // Preview, checking and failures never offer a roll.
        for notice in [
            Notice::Result(matched(), Roll::Preview),
            Notice::Result(ResultText::Miss, Roll::Preview),
            Notice::Checking,
            Notice::Failed("The clipboard changed. Press L for a new check."),
        ] {
            let copy = banner_copy(&notice);
            assert!(copy.hint.contains("Roll unavailable"), "{}", copy.heading);
            assert!(!copy.hint.contains("Ctrl+Shift+K"));
        }
        assert!(copy(Notice::Result(matched(), Roll::Preview)).matched);
        assert!(!copy(Notice::Failed("x")).matched);

        // Every hint fits the banner's single footer line without an ellipsis at 13 px
        // (482 px wide). 7 px per character is a conservative Segoe UI Semibold estimate.
        for notice in [
            Notice::Result(matched(), Roll::Ready),
            Notice::Result(ResultText::Miss, Roll::Ready),
            Notice::Result(matched(), Roll::Used),
            Notice::Result(matched(), Roll::Preview),
            Notice::Checking,
            Notice::Failed("x"),
        ] {
            let hint = banner_copy(&notice).hint;
            assert!(hint.chars().count() * 7 <= (WIDTH - 48) as usize, "{hint}");
        }
    }

    #[test]
    fn lifecycle_allows_one_roll_per_verified_check_and_marks_the_result_used() {
        // A disposable gate and banner state only. Nothing here sends input, reads the
        // clipboard or touches a game window, so no currency can be spent.
        const GAME: Game = Game {
            window: 7,
            process: 70,
        };
        let request = |hold, sequence| CopyRequest {
            game: GAME,
            hold,
            sequence,
            requested_at: 100,
        };
        let ready = |result| Some(Notice::Result(result, Roll::Ready));
        let roll_state = |notice: &Option<Notice>| match notice {
            Some(Notice::Result(_, roll)) => Some(*roll),
            _ => None,
        };

        for matched in [true, false] {
            let result = || {
                if matched {
                    ResultText::Match("Attack Speed".into())
                } else {
                    ResultText::Miss
                }
            };
            let mut gate = Gate::default();
            // A verified check: L, the game's own copy, then a completed read.
            let check = request(1, 10);
            assert_eq!(gate.check(check), Check::Copy);
            assert!(!gate.roll(GAME, 1, 11), "no roll while checking");
            assert_eq!(
                gate.clipboard(11, Some(GAME.process), 101),
                Clipboard::Read(check)
            );
            assert!(gate.completed(check, GAME, 1, 11));
            let mut notice = ready(result());
            assert_eq!(roll_state(&notice), Some(Roll::Ready));
            assert!(
                banner_copy(notice.as_ref().unwrap())
                    .hint
                    .starts_with("Roll ready")
            );

            // The first K rolls once and the banner stops presenting the old result.
            assert!(gate.roll(GAME, 1, 11));
            notice = after_roll(notice);
            assert_eq!(roll_state(&notice), Some(Roll::Used));
            // A second K before a new check is refused, and the banner stays "used".
            assert!(!gate.roll(GAME, 1, 11));
            assert!(!gate.ready());
            notice = after_roll(notice);
            assert_eq!(roll_state(&notice), Some(Roll::Used));
            assert!(
                banner_copy(notice.as_ref().unwrap())
                    .hint
                    .starts_with("Roll used")
            );

            // A new verified check re-arms exactly one roll.
            let again = request(1, 11);
            assert_eq!(gate.check(again), Check::Copy);
            assert_eq!(
                gate.clipboard(12, Some(GAME.process), 102),
                Clipboard::Read(again)
            );
            assert!(gate.completed(again, GAME, 1, 12));
            assert!(gate.ready());

            // Releasing the modifiers or losing focus (a new hold) cancels it.
            gate.cancel();
            assert!(!gate.roll(GAME, 1, 12));

            // A clipboard change after a verified check also cancels it.
            let third = request(2, 12);
            assert_eq!(gate.check(third), Check::Copy);
            assert_eq!(
                gate.clipboard(13, Some(GAME.process), 103),
                Clipboard::Read(third)
            );
            assert!(gate.completed(third, GAME, 2, 13));
            assert_eq!(
                gate.clipboard(14, Some(GAME.process), 104),
                Clipboard::Ignore
            );
            assert!(!gate.ready());
            assert!(!gate.roll(GAME, 2, 14));
            assert!(!gate.roll(GAME, 2, 13));
        }

        // Rolling never turns a non-result notice into a result, and a preview stays
        // unable to roll because no gate was ever armed for it.
        assert!(matches!(
            after_roll(Some(Notice::Checking)),
            Some(Notice::Checking)
        ));
        assert!(after_roll(None).is_none());
        assert!(!Gate::default().roll(GAME, 0, 0));
    }

    #[test]
    fn reduced_motion_keeps_matches_static() {
        assert!(!shows_celebration(true, true, false));
        assert!(!shows_celebration(true, false, true));
        assert!(!shows_celebration(false, true, true));
        assert!(shows_celebration(true, true, true));
    }

    #[test]
    fn preview_renders_without_arming_or_activating_and_expires() -> io::Result<()> {
        let foreground = unsafe { GetForegroundWindow() };
        preview(
            null_mut(),
            "Sample · Example target".into(),
            ResultText::Miss,
            false,
        )?;
        let window = PREVIEW.with(|slot| {
            let state = slot.borrow();
            let preview = state.as_ref().unwrap();
            assert!(matches!(
                preview.notice,
                Notice::Result(ResultText::Miss, Roll::Preview)
            ));
            assert!(
                banner_copy(&preview.notice)
                    .hint
                    .contains("Roll unavailable")
            );
            assert!(preview.burst.is_none());
            preview.window
        });
        assert!(WATCH.with(|slot| slot.borrow().is_none()));
        assert_eq!(unsafe { GetForegroundWindow() }, foreground);
        let style = unsafe { GetWindowLongW(window, GWL_EXSTYLE) } as u32;
        assert_eq!(style & BANNER_STYLE, BANNER_STYLE);
        assert_eq!(
            unsafe { SendMessageW(window, WM_NCHITTEST, 0, 0) },
            HTTRANSPARENT as LRESULT
        );
        unsafe { SendMessageW(window, WM_TIMER, PREVIEW_TIMER, 0) };
        assert_eq!(unsafe { IsWindow(window) }, 0);
        assert!(PREVIEW.with(|slot| slot.borrow().is_none()));
        Ok(())
    }

    #[test]
    fn banner_window_is_click_through_and_inactive_with_default_settings() -> io::Result<()> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let path = std::env::temp_dir().join(format!("craft-check-test-{stamp}.json"));
        start(path)?;
        struct Cleanup;
        impl Drop for Cleanup {
            fn drop(&mut self) {
                stop();
            }
        }
        let _cleanup = Cleanup;
        let window = TOOL.with(|slot| {
            let state = slot.borrow();
            let tool = state.as_ref().unwrap();
            assert!(tool.target.is_none());
            assert!(tool.keyboard.is_null());
            tool.window
        });
        let style = unsafe { GetWindowLongW(window, GWL_EXSTYLE) } as u32;
        let required = WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED;
        assert_eq!(style & required, required);
        assert_eq!(
            unsafe { SendMessageW(window, WM_NCHITTEST, 0, 0) },
            HTTRANSPARENT as LRESULT
        );
        assert_eq!(unsafe { IsWindowVisible(window) }, 0);
        Ok(())
    }
}
