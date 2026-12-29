use super::*;
use crate::{
    campaign_timer::{self, Action, Book, Context, Course, Policy, Scope, Start},
    client_log::{Area, ClientLog, Event, Update},
    guide::Guide,
    route_preferences::Profiles,
    windows,
};

pub(super) const OPEN: u16 = 773;
pub(super) const BACK: u16 = 774;
pub(super) const SHOW: u16 = 775;
pub(super) const CHARACTER: u16 = 776;
pub(super) const COURSE: u16 = 777;
pub(super) const IDLE: u16 = 778;
const FOCUS: u16 = 779;
const HIDEOUT: u16 = 780;
const AUTO: u16 = 781;
pub(super) const CLOCK: u16 = 782;
const SPLIT: u16 = 783;
const UNDO: u16 = 784;
const SAVE: u16 = 785;
const MANUAL: u16 = 786;
const EXPORT: u16 = 787;
pub(super) const HISTORY: u16 = 788;
pub(super) const COMPARE: u16 = 789;
pub(super) const REPORT: u16 = 790;

pub(super) const BUTTONS: [u16; 8] = [OPEN, BACK, CLOCK, SPLIT, UNDO, SAVE, MANUAL, EXPORT];
const IDLE_SECONDS: [u16; 5] = [0, 60, 120, 300, 600];

pub(super) struct TimerControls {
    launch: HWND,
    back: HWND,
    show: HWND,
    name: HWND,
    course: HWND,
    idle: HWND,
    focus: HWND,
    hideout: HWND,
    automatic: HWND,
    clock: HWND,
    split: HWND,
    undo: HWND,
    save: HWND,
    manual: HWND,
    export: HWND,
    history: HWND,
    compare: HWND,
    report: HWND,
    progress: Option<PathBuf>,
    path: Option<PathBuf>,
    context: Option<Context>,
    poe_one: Option<PoeOneLog>,
    runs: Vec<(u64, String)>,
    active_id: Option<u64>,
    baselines: Vec<u64>,
    pub(super) status: String,
}

impl TimerControls {
    pub(super) fn new(window: HWND, progress: Option<PathBuf>) -> io::Result<Self> {
        let button = |id, text, bounds| {
            control(
                window,
                w!("BUTTON"),
                text,
                bounds,
                id,
                WS_TABSTOP | BS_OWNERDRAW as u32,
            )
        };
        let check = |id, text, bounds| {
            control(
                window,
                w!("BUTTON"),
                text,
                bounds,
                id,
                WS_TABSTOP | BS_CHECKBOX as u32,
            )
        };
        let combo = |id, bounds| {
            control(
                window,
                w!("COMBOBOX"),
                "",
                bounds,
                id,
                WS_TABSTOP | CBS_DROPDOWNLIST as u32,
            )
        };
        let path = progress.as_deref().map(Book::path);
        let page = Self {
            launch: button(OPEN, "Run Timer", (640, 270, 177, 27))?,
            back: button(BACK, "Overlay & Tracking", (640, 115, 177, 30))?,
            show: check(SHOW, "Show the timer on the PoE 2 HUD", (222, 115, 396, 28))?,
            name: control(
                window,
                w!("EDIT"),
                "",
                (222, 172, 219, 28),
                CHARACTER,
                WS_TABSTOP | ES_AUTOHSCROLL as u32,
            )?,
            course: combo(COURSE, (453, 172, 219, 136))?,
            idle: combo(IDLE, (684, 172, 133, 160))?,
            automatic: check(AUTO, "Split from the game log", (222, 209, 215, 26))?,
            focus: check(
                FOCUS,
                "Pause when the game loses focus",
                (453, 209, 331, 26),
            )?,
            hideout: check(HIDEOUT, "Exclude hideout time", (453, 237, 331, 26))?,
            clock: button(CLOCK, "Start run", (222, 269, 143, 31))?,
            split: button(SPLIT, "Split", (376, 269, 143, 31))?,
            undo: button(UNDO, "Undo last split", (530, 269, 134, 31))?,
            save: button(SAVE, "Save partial", (675, 269, 142, 31))?,
            manual: button(MANUAL, "Switch to manual splits", (222, 311, 228, 29))?,
            export: button(EXPORT, "Export runs as CSV", (640, 311, 177, 29))?,
            history: combo(HISTORY, (222, 371, 288, 164))?,
            compare: combo(COMPARE, (522, 371, 295, 164))?,
            report: control(
                window,
                w!("EDIT"),
                "",
                (222, 409, 595, 173),
                REPORT,
                WS_TABSTOP | WS_VSCROLL | (ES_MULTILINE | ES_AUTOVSCROLL | ES_READONLY) as u32,
            )?,
            progress,
            path,
            context: None,
            poe_one: None,
            runs: Vec::new(),
            active_id: None,
            baselines: Vec::new(),
            status: String::new(),
        };
        for course in Course::ALL {
            combo_add(
                page.course,
                &format!("{} · {}", course.game(), course.edition()),
            );
        }
        for label in ["Off", "1 minute", "2 minutes", "5 minutes", "10 minutes"] {
            combo_add(page.idle, label);
        }
        unsafe { SendMessageW(page.name, EM_SETLIMITTEXT, 80, 0) };
        select(page.idle, 0);
        select(
            page.course,
            usize::from(page.progress.as_deref().is_some_and(is_full_release)),
        );
        Ok(page)
    }

    pub(super) fn first(&self) -> HWND {
        self.show
    }

    pub(super) fn enter(&mut self, character: Option<&str>) {
        self.status.clear();
        if window_text(self.name).trim().is_empty() {
            label(self.name, character.unwrap_or_default());
        }
        self.refresh();
    }

    pub(super) fn sync(&mut self, context: Option<Context>) {
        if let Some(context) = &context
            && context.ready
            && let Some(name) = &context.character
            && window_text(self.name).trim().is_empty()
        {
            label(self.name, name);
        }
        self.context = context;
        self.refresh();
    }

    pub(super) fn pulse(&mut self, window: HWND, visible: bool) {
        let run_course = self
            .load()
            .ok()
            .and_then(|book| book.active.map(|run| run.scope.course));
        let poe_one = run_course == Some(Course::PoeOne);
        let update = if poe_one || (visible && self.selected_course() == Course::PoeOne) {
            PoeOneLog::poll(&mut self.poe_one)
        } else {
            self.poe_one = None;
            None
        };
        if (poe_one || windows::timer_overlay().is_none())
            && run_course.is_some()
            && let Some(path) = &self.path
            && let Some(owner) = windows::timer_owner(window)
        {
            let source = self.poe_one.as_ref().filter(|_| poe_one);
            let sample = windows::timer_sample(
                source.map(|source| source.window),
                source.and_then(|source| source.area.as_ref()),
            );
            if let Err(error) = Book::edit(path, |book| {
                book.tick(
                    campaign_timer::now_ms(),
                    owner,
                    sample,
                    source.map(|source| &source.context),
                    update.as_ref(),
                );
                Ok(())
            }) {
                self.status = format!("Could not save the timer checkpoint. {error}");
            }
        }
        if visible {
            if let Some(name) = self
                .attached()
                .and_then(|context| context.character.as_deref())
                && window_text(self.name).trim().is_empty()
            {
                label(self.name, name);
            }
            self.refresh();
        }
    }

    fn selected_course(&self) -> Course {
        Course::ALL[selection(self.course)
            .unwrap_or_default()
            .min(Course::ALL.len() - 1)]
    }

    fn attached(&self) -> Option<&Context> {
        let course = self.selected_course();
        let context = if course == Course::PoeOne {
            self.poe_one.as_ref().map(|source| &source.context)
        } else {
            self.context
                .as_ref()
                .filter(|_| windows::timer_overlay().is_some())
        };
        context.filter(|context| context.ready && context.scope.course == course)
    }

    pub(super) fn show(&self, visible: bool, overlay: bool, hud: bool) {
        set_visible(self.launch, overlay);
        for handle in [
            self.back,
            self.show,
            self.name,
            self.course,
            self.idle,
            self.focus,
            self.hideout,
            self.automatic,
            self.clock,
            self.split,
            self.undo,
            self.save,
            self.manual,
            self.export,
            self.history,
            self.compare,
            self.report,
        ] {
            set_visible(handle, visible);
        }
        set_checked(self.show, hud);
        enable(self.show, self.path.is_some());
    }

    fn load(&self) -> io::Result<Book> {
        self.path
            .as_deref()
            .map(Book::load)
            .transpose()
            .map(Option::unwrap_or_default)
    }

    fn refresh(&mut self) {
        match self.load() {
            Ok(book) => self.render(&book),
            Err(error) => {
                for handle in [
                    self.clock,
                    self.split,
                    self.undo,
                    self.save,
                    self.manual,
                    self.export,
                ] {
                    enable(handle, false);
                }
                update_label(
                    self.report,
                    &format!(
                        "Could not read campaign-runs.json.\r\n{error}\r\nRestore a readable copy and reopen Run Timer."
                    ),
                );
            }
        }
    }

    fn render(&mut self, book: &Book) {
        let active = book.active.as_ref();
        let course = self.selected_course();
        let attached = self.attached();
        let editing = self.path.is_some() && active.is_none();
        let log_available = attached.is_some();
        let auto_available = attached.is_some_and(|context| context.scope.automatic());
        for handle in [self.name, self.course, self.idle] {
            enable(handle, editing);
        }
        for (check, available) in [
            (self.automatic, auto_available),
            (self.focus, log_available),
            (self.hideout, log_available),
        ] {
            enable(check, editing && available);
            if editing && !available {
                set_checked(check, false);
            }
        }
        if let Some(run) = active {
            update_label(self.name, &run.character);
            select(
                self.course,
                Course::ALL
                    .iter()
                    .position(|&item| item == run.scope.course)
                    .unwrap_or_default(),
            );
            select(
                self.idle,
                IDLE_SECONDS
                    .iter()
                    .position(|&item| item == run.policy.idle_seconds)
                    .unwrap_or_default(),
            );
            set_checked(self.automatic, run.log_assisted());
            set_checked(self.focus, run.uses_game_context() && run.policy.focus);
            set_checked(self.hideout, run.uses_game_context() && run.policy.hideout);
        }
        let pending = active.filter(|run| !run.finished());
        enable(
            self.clock,
            self.path.is_some() && (active.is_none() || pending.is_some()),
        );
        enable(self.split, pending.is_some_and(|run| !run.needs_resume()));
        enable(self.undo, active.is_some_and(|run| run.has_split()));
        enable(self.save, active.is_some());
        enable(
            self.manual,
            pending.is_some_and(|run| run.uses_game_context()),
        );
        enable(self.export, active.is_some() || !book.history.is_empty());

        update_label(
            self.clock,
            match active {
                None => "Start run",
                Some(run) if run.needs_resume() => "Resume run",
                Some(_) => "Pause run",
            },
        );
        update_label(
            self.split,
            &pending
                .and_then(|run| run.next_segment())
                .map_or_else(|| "Split".to_owned(), |segment| format!("Split {segment}")),
        );
        update_label(
            self.save,
            if active.is_some_and(|run| run.finished()) {
                "Save run"
            } else {
                "Save partial"
            },
        );

        let next_active = active.map(|run| run.id);
        let selected = if next_active.is_some() && self.active_id != next_active {
            next_active
        } else {
            selection(self.history)
                .and_then(|index| self.runs.get(index))
                .map(|(id, _)| *id)
        };
        self.active_id = next_active;
        let runs: Vec<_> = book
            .active
            .iter()
            .chain(book.history.iter().rev())
            .collect();
        let entries: Vec<_> = runs.iter().map(|run| (run.id, run.label())).collect();
        if self.runs != entries {
            unsafe { SendMessageW(self.history, CB_RESETCONTENT, 0, 0) };
            for (_, title) in &entries {
                combo_add(self.history, title);
            }
            select(
                self.history,
                entries
                    .iter()
                    .position(|(id, _)| Some(*id) == selected)
                    .unwrap_or_default(),
            );
            self.runs = entries;
        }
        enable(self.history, !runs.is_empty());
        let viewing = selection(self.history)
            .and_then(|index| self.runs.get(index))
            .and_then(|(id, _)| book.run(*id));
        let last_baseline = selection(self.compare)
            .and_then(|index| index.checked_sub(1))
            .and_then(|index| self.baselines.get(index))
            .copied();
        let baselines = viewing.map_or_else(Vec::new, |run| book.baseline(run).collect());
        let baseline_ids: Vec<_> = baselines.iter().map(|run| run.id).collect();
        if self.baselines != baseline_ids
            || unsafe { SendMessageW(self.compare, CB_GETCOUNT, 0, 0) } == 0
        {
            unsafe { SendMessageW(self.compare, CB_RESETCONTENT, 0, 0) };
            combo_add(self.compare, "Fastest comparable run");
            for run in &baselines {
                combo_add(self.compare, &run.label());
            }
            select(
                self.compare,
                baseline_ids
                    .iter()
                    .position(|&id| Some(id) == last_baseline)
                    .map_or(0, |index| index + 1),
            );
            self.baselines = baseline_ids;
        }
        enable(self.compare, !self.baselines.is_empty());
        let baseline = selection(self.compare)
            .and_then(|index| index.checked_sub(1))
            .and_then(|index| self.baselines.get(index))
            .copied();

        let text = if self.path.is_none() {
            "Open the installed overlay settings to save campaign runs.".into()
        } else if let Some(run) = viewing {
            book.report(run, baseline)
        } else {
            let help = match course {
                Course::EarlyAccess if auto_available => {
                    "Log splits can record Acts 1–4. Split Interludes when you unlock the Atlas."
                }
                Course::EarlyAccess => {
                    "Split at each act handoff and when you unlock the Atlas. Attach a working Early Access 0.5.5 log for automatic act splits."
                }
                Course::FullRelease if auto_available => {
                    "Log splits follow Acts 1–6. The last split fires when you enter the Ziggurat Refuge."
                }
                Course::FullRelease => {
                    "Attach the six-act 1.0 guide and enter a zone for log splits, or split manually at each act change."
                }
                Course::PoeOne if auto_available => {
                    "Log splits record Acts 1–10 through first entry into Karui Shores. Keep this Settings window open while timing."
                }
                Course::PoeOne => {
                    "Launch PoE 1 and enter a zone to enable log splits, or split at each act handoff and when you reach Karui Shores."
                }
            };
            format!(
                "{}\r\n{help}\r\nThe timer keeps running while you browse the guide or use other Settings pages.",
                course.start_hint()
            )
        };
        update_label(self.report, &text);
    }

    fn start(&self, linked: &Link) -> io::Result<Start> {
        let course = self.selected_course();
        let progress = self
            .progress
            .as_deref()
            .ok_or_else(|| io::Error::other("Open the installed overlay settings to time runs."))?;
        let character = window_text(self.name).trim().to_owned();
        let attached = self.attached();
        let same_actor = attached.is_some_and(|context| {
            context
                .character
                .as_deref()
                .is_none_or(|name| name.eq_ignore_ascii_case(&character))
        });
        let automatic =
            attached.is_some_and(|context| context.scope.automatic()) && checked(self.automatic);
        let focus = attached.is_some() && checked(self.focus);
        let hideout = attached.is_some() && checked(self.hideout);
        if (automatic || focus || hideout) && !same_actor {
            return Err(io::Error::other(
                "Enter the character name shown by the game log, or turn off game-based timing options.",
            ));
        }
        let configured = progress
            .parent()
            .map(EditionConfig::load)
            .transpose()?
            .and_then(|config| config.active);
        let league = configured
            .as_ref()
            .map(|selection| selection.league.clone())
            .unwrap_or_default();
        let slot = if course == Course::PoeOne {
            String::new()
        } else {
            progress
                .file_name()
                .and_then(|stem| stem.to_str())
                .unwrap_or_default()
                .strip_prefix("progress.")
                .and_then(|name| name.strip_suffix(".json"))
                .unwrap_or("default")
                .to_owned()
        };
        let scope = if let Some(context) = attached.filter(|_| same_actor) {
            context.scope.clone()
        } else if course == Course::PoeOne {
            Scope::poe_one()
        } else {
            let edition = if course == Course::FullRelease {
                Edition::FullRelease
            } else {
                Edition::EarlyAccess
            };
            let options = Profiles::load(Some(progress))?.options(&character);
            Scope::for_guide(&Guide::bundled(edition)?, league, options)
        };
        let game = if course == Course::PoeOne {
            windows::poe_one_window()
        } else {
            windows::game_window()
        };
        let mut sample = windows::timer_sample(game, None);
        sample.hideout = attached.is_some_and(|context| context.in_hideout);
        Ok(Start {
            scope,
            sample,
            slot,
            build: linked
                .build
                .as_ref()
                .filter(|_| {
                    course != Course::PoeOne && linked.character.eq_ignore_ascii_case(&character)
                })
                .map_or_else(String::new, |build| build.name.clone()),
            character,
            policy: Policy {
                automatic,
                focus,
                hideout,
                idle_seconds: IDLE_SECONDS[selection(self.idle)
                    .unwrap_or_default()
                    .min(IDLE_SECONDS.len() - 1)],
            },
        })
    }

    pub(super) fn command(
        &mut self,
        window: HWND,
        id: u16,
        notification: u32,
        linked: &Link,
    ) -> Option<()> {
        if notification == CBN_SELCHANGE && matches!(id, COURSE | HISTORY | COMPARE) {
            self.refresh();
            return Some(());
        }
        if notification != BN_CLICKED
            || !matches!(
                id,
                AUTO | FOCUS | HIDEOUT | CLOCK | SPLIT | UNDO | SAVE | MANUAL | EXPORT
            )
        {
            return None;
        }
        let result = match id {
            AUTO | FOCUS | HIDEOUT => {
                let control = match id {
                    AUTO => self.automatic,
                    FOCUS => self.focus,
                    _ => self.hideout,
                };
                set_checked(control, !checked(control));
                Ok(String::new())
            }
            EXPORT => self.export(window),
            _ => self.change(window, id, linked),
        };
        self.status = result.unwrap_or_else(|error| error.to_string());
        self.refresh();
        Some(())
    }

    fn change(&self, window: HWND, id: u16, linked: &Link) -> io::Result<String> {
        let path = self
            .path
            .as_deref()
            .ok_or_else(|| io::Error::other("Open the installed overlay settings first."))?;
        let poe_one = self.selected_course() == Course::PoeOne;
        let overlay = if poe_one {
            None
        } else {
            windows::timer_overlay()
        };
        let owner = windows::timer_owner(overlay.unwrap_or(window)).ok_or_else(|| {
            io::Error::other("Could not identify the timer session. Reopen Settings.")
        })?;
        let context = self.attached().filter(|_| poe_one || overlay.is_some());
        let mut notice = String::new();
        Book::edit(path, |book| {
            let at = campaign_timer::now_ms();
            if id == CLOCK && book.active.is_none() {
                let start = self.start(linked)?;
                if start.policy.automatic && context.is_none() {
                    return Err(io::Error::other(
                        "Reconnect the game log, or turn off log splits to start manually.",
                    ));
                }
                book.start(start, at, owner)?;
                notice = "Run started.".into();
                return Ok(());
            }
            let action = match id {
                CLOCK if book.active.as_ref().is_some_and(|run| run.needs_resume()) => {
                    Action::Resume
                }
                CLOCK => Action::Pause,
                SPLIT => Action::Split,
                UNDO => Action::Undo,
                SAVE => Action::Save,
                MANUAL => Action::Manual,
                _ => return Err(io::Error::other("Unknown timer action.")),
            };
            book.act(action, at, owner, context)?;
            notice = match action {
                Action::Pause => "Timer paused.",
                Action::Resume => "Timer resumed. Automatic pause rules still apply.",
                Action::Split => "Split recorded.",
                Action::Undo => "Last split removed. This run is marked corrected.",
                Action::Save => "Run saved to local history.",
                Action::Manual => "Switched to manual splits. This run is marked corrected.",
            }
            .into();
            Ok(())
        })?;
        Ok(notice)
    }

    fn export(&self, window: HWND) -> io::Result<String> {
        let Some(path) = save_local_file(
            window,
            "campaign-runs.csv",
            w!("CSV files (*.csv)\0*.csv\0"),
            w!("csv"),
            w!("Export campaign runs"),
        )?
        else {
            return Ok(String::new());
        };
        let book = self.load()?;
        storage::write_new_bytes(&path, book.csv().as_bytes()).map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                io::Error::other(
                    "That file already exists. Choose a new filename to export your runs.",
                )
            } else {
                error
            }
        })?;
        Ok("Campaign runs exported.".into())
    }

    pub(super) fn paint(&self, dc: HDC) {
        for (text, bounds) in [
            ("Character or run label", box_at(222, 151, 441, 170)),
            ("Campaign", box_at(453, 151, 672, 170)),
            ("Pause after idle", box_at(684, 151, 817, 170)),
            ("View run", box_at(222, 350, 510, 370)),
            ("Compare with", box_at(522, 350, 817, 370)),
        ] {
            draw_text(dc, bounds, text, BODY, 14, Font::Label, DT_SINGLELINE);
        }
    }
}

struct PoeOneLog {
    window: HWND,
    started: Option<std::time::SystemTime>,
    log: ClientLog,
    area: Option<Area>,
    context: Context,
}

impl PoeOneLog {
    fn open(window: HWND) -> Option<Self> {
        let exe = windows::window_executable(window)?;
        let folder = exe.parent()?;
        let path = [
            folder.join("logs").join("Client.txt"),
            folder.join("Client.txt"),
        ]
        .into_iter()
        .find(|path| path.is_file())?;
        Some(Self {
            window,
            started: windows::game_start(window),
            log: ClientLog::new(path),
            area: None,
            context: Context {
                scope: Scope::poe_one(),
                character: None,
                ready: false,
                in_hideout: false,
            },
        })
    }

    fn poll(source: &mut Option<Self>) -> Option<Update> {
        let window = windows::poe_one_window();
        if source.as_ref().map(|source| source.window) != window {
            *source = window.and_then(Self::open);
        }
        let source = source.as_mut()?;
        source.context.ready = false;
        let update = source.log.poll().ok()?;
        if crate::log_setup::log_predates_game(source.log.modified(), source.started) {
            source.area = None;
            source.context.character = None;
            return None;
        }
        for event in &update.events {
            match event {
                Event::Area(area) => source.area = Some(area.clone()),
                Event::Login => {
                    source.area = None;
                    source.context.character = None;
                }
                Event::Character(name, _) => source.context.character = Some(name.clone()),
                Event::Reward { .. } => {}
            }
        }
        source.context.in_hideout = source
            .area
            .as_ref()
            .is_some_and(|area| campaign_timer::is_hideout(&area.id));
        source.context.ready = source.area.as_ref().is_some_and(|area| {
            area.id.starts_with("1_")
                || area.id.starts_with("2_")
                || campaign_timer::is_hideout(&area.id)
        });
        Some(update)
    }
}

fn selection(handle: HWND) -> Option<usize> {
    usize::try_from(unsafe { SendMessageW(handle, CB_GETCURSEL, 0, 0) }).ok()
}

fn select(handle: HWND, index: usize) {
    if selection(handle) != Some(index) {
        unsafe { SendMessageW(handle, CB_SETCURSEL, index, 0) };
    }
}

fn checked(handle: HWND) -> bool {
    unsafe { SendMessageW(handle, BM_GETCHECK, 0, 0) == 1 }
}

fn set_checked(handle: HWND, value: bool) {
    unsafe { SendMessageW(handle, BM_SETCHECK, usize::from(value), 0) };
}

fn enable(handle: HWND, enabled: bool) {
    unsafe { EnableWindow(handle, i32::from(enabled)) };
}

fn update_label(handle: HWND, text: &str) {
    if window_text(handle) != text {
        label(handle, text);
    }
}
