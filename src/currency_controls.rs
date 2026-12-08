use std::{
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
};

use super::*;
use crate::currency_exchange::{
    self as exchange, COMMON, Cache, Form, HOUR, ManualQuote, Source, Units, Workspace,
};

const SOURCE: u16 = 827;
const LEAGUE: u16 = 828;
const GIVE: u16 = 829;
const RECEIVE: u16 = 830;
const QUANTITY: u16 = 831;
const SWAP: u16 = 832;
const GIVEN: u16 = 833;
const RECEIVED: u16 = 834;
const NOTE: u16 = 835;
const SAVE: u16 = 836;
const HOUR_PICK: u16 = 837;
const LOAD: u16 = 838;
const RESULT: u16 = 839;

pub(super) const NAMES: [(u16, &str); 10] = [
    (SOURCE, "Rate source"),
    (LEAGUE, "PoE 2 league"),
    (GIVE, "Currency you give"),
    (RECEIVE, "Currency you receive"),
    (QUANTITY, "Stack quantity"),
    (GIVEN, "Quoted amount given"),
    (RECEIVED, "Quoted amount received"),
    (NOTE, "Manual quote source"),
    (HOUR_PICK, "Completed exchange hour in UTC"),
    (RESULT, "Conversion result and source details"),
];

pub(super) fn button_title(id: u16) -> Option<&'static str> {
    match id {
        SWAP => Some("Swap currencies"),
        SAVE => Some("Save manual quote"),
        LOAD => Some("Load completed hour"),
        _ => None,
    }
}

pub(super) struct CurrencyControls {
    window: HWND,
    root: Option<PathBuf>,
    workspace: Workspace,
    cache: Cache,
    worker: Option<Receiver<io::Result<String>>>,
    hours: Vec<u64>,
    source: HWND,
    league: HWND,
    give: HWND,
    receive: HWND,
    quantity: HWND,
    swap: HWND,
    given: HWND,
    received: HWND,
    note: HWND,
    save: HWND,
    hour: HWND,
    load: HWND,
    result: HWND,
    initialized: bool,
    pub(super) status: String,
}

impl CurrencyControls {
    pub(super) fn new(window: HWND, progress: Option<PathBuf>) -> io::Result<Self> {
        let combo = |id, bounds, limit: Option<usize>| -> io::Result<HWND> {
            let style = if limit.is_some() {
                CBS_DROPDOWN
            } else {
                CBS_DROPDOWNLIST
            };
            let handle = control(
                window,
                w!("COMBOBOX"),
                "",
                bounds,
                id,
                WS_TABSTOP | WS_VSCROLL | style as u32,
            )?;
            if let Some(limit) = limit {
                unsafe { SendMessageW(handle, CB_LIMITTEXT, limit, 0) };
            }
            Ok(handle)
        };
        let edit = |id, bounds, limit| -> io::Result<HWND> {
            let handle = control(
                window,
                w!("EDIT"),
                "",
                bounds,
                id,
                WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
            )?;
            unsafe { SendMessageW(handle, EM_SETLIMITTEXT, limit, 0) };
            Ok(handle)
        };
        let button = |id, bounds| {
            control(
                window,
                w!("BUTTON"),
                button_title(id).unwrap_or_default(),
                bounds,
                id,
                WS_TABSTOP | BS_OWNERDRAW as u32,
            )
        };
        let source = combo(SOURCE, (222, 135, 220, 130), None)?;
        let league = combo(LEAGUE, (462, 135, 355, 200), Some(120))?;
        let give = combo(GIVE, (222, 195, 218, 235), Some(256))?;
        let receive = combo(RECEIVE, (454, 195, 218, 235), Some(256))?;
        let quantity = edit(QUANTITY, (686, 195, 131, 28), 24)?;
        let swap = button(SWAP, (640, 233, 177, 29))?;
        let given = edit(GIVEN, (222, 306, 130, 28), 24)?;
        let received = edit(RECEIVED, (368, 306, 137, 28), 24)?;
        let note = edit(NOTE, (521, 306, 296, 28), 100)?;
        let save = button(SAVE, (222, 348, 196, 31))?;
        let hour = combo(HOUR_PICK, (222, 306, 362, 220), None)?;
        let load = button(LOAD, (602, 305, 215, 31))?;
        let result = control(
            window,
            w!("EDIT"),
            "",
            (222, 411, 595, 184),
            RESULT,
            WS_TABSTOP
                | WS_BORDER
                | WS_VSCROLL
                | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
        )?;
        for title in ["Manual quote", "GGG completed hour"] {
            combo_add(source, title);
        }
        Ok(Self {
            window,
            root: progress
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_owned),
            workspace: Workspace::default(),
            cache: Cache::default(),
            worker: None,
            hours: Vec::new(),
            source,
            league,
            give,
            receive,
            quantity,
            swap,
            given,
            received,
            note,
            save,
            hour,
            load,
            result,
            initialized: false,
            status: String::new(),
        })
    }

    pub(super) fn first(&self) -> HWND {
        self.source
    }

    pub(super) fn enter(&mut self) {
        if !self.initialized {
            match Workspace::load(self.root.as_deref()) {
                Ok(workspace) => self.workspace = workspace,
                Err(error) => self.status = format!("Could not read saved quotes. {error}"),
            }
            let form = &self.workspace.form;
            Self::select(self.source, usize::from(form.source == Source::History));
            label(self.league, &form.league);
            label(self.give, &form.give);
            label(self.receive, &form.receive);
            label(self.quantity, &form.quantity);
            self.initialized = true;
            self.fill_quote();
        }
        if self.worker.is_none() {
            self.reload_cache();
        }
        self.render();
    }

    fn mode(&self) -> Source {
        if Self::index(self.source) == Some(1) {
            Source::History
        } else {
            Source::Manual
        }
    }

    fn index(handle: HWND) -> Option<usize> {
        usize::try_from(unsafe { SendMessageW(handle, CB_GETCURSEL, 0, 0) }).ok()
    }

    fn select(handle: HWND, index: usize) {
        unsafe { SendMessageW(handle, CB_SETCURSEL, index, 0) };
    }

    fn form(&self) -> Form {
        Form {
            source: self.mode(),
            league: window_text(self.league),
            give: window_text(self.give),
            receive: window_text(self.receive),
            quantity: window_text(self.quantity),
            selected_hour: Self::index(self.hour)
                .and_then(|index| self.hours.get(index))
                .copied(),
        }
    }

    fn fill_quote(&self) {
        let form = self.form();
        let values = form.pair().ok().and_then(|pair| {
            let quote = self.workspace.manual(&pair)?;
            let (given, received) = quote.amounts(&pair)?;
            Some((given.text(), received.text(), quote.note.as_str()))
        });
        let (given, received, note) = values.unwrap_or_default();
        label(self.given, &given);
        label(self.received, &received);
        label(self.note, note);
    }

    fn reload_cache(&mut self) {
        match Cache::load(self.root.as_deref()) {
            Ok(cache) => self.cache = cache,
            Err(error) => self.status = format!("Could not read cached exchange hours. {error}"),
        }
        let selection = self
            .form()
            .selected_hour
            .or(self.workspace.form.selected_hour);
        let boundary = exchange::hour_boundary(exchange::now());
        let mut hours: Vec<_> = [1, 2, 3, 6, 12, 24]
            .map(|ago| boundary.saturating_sub(ago * HOUR))
            .to_vec();
        hours.extend(self.cache.hours());
        hours.extend(selection);
        hours.retain(|&hour| hour < boundary && hour % HOUR == 0);
        hours.sort_unstable_by(|left, right| right.cmp(left));
        hours.dedup();
        self.hours = hours;
        unsafe { SendMessageW(self.hour, CB_RESETCONTENT, 0, 0) };
        for &hour in &self.hours {
            let mut caption = exchange::utc(hour);
            if self.cache.hour(hour).is_some() {
                caption.push_str(" · Saved offline");
            }
            combo_add(self.hour, &caption);
        }
        let index = selection
            .and_then(|hour| self.hours.iter().position(|&candidate| candidate == hour))
            .unwrap_or(0);
        Self::select(self.hour, index);
        self.suggestions(true);
    }

    fn options(combo: HWND, values: impl IntoIterator<Item = impl AsRef<str>>) {
        let text = window_text(combo);
        unsafe { SendMessageW(combo, CB_RESETCONTENT, 0, 0) };
        for value in values {
            combo_add(combo, value.as_ref());
        }
        label(combo, &text);
    }

    fn suggestions(&self, update_leagues: bool) {
        let form = self.form();
        let hour = form
            .selected_hour
            .and_then(|key| self.cache.hour(key))
            .filter(|_| form.source == Source::History);
        if update_leagues {
            let leagues = hour.map_or_else(|| vec!["Standard", "Hardcore"], |hour| hour.leagues());
            Self::options(self.league, leagues);
        }
        let currencies = hour.map_or_else(Vec::new, |hour| hour.currencies(&form.league));
        for combo in [self.give, self.receive] {
            Self::options(
                combo,
                COMMON.map(|(name, _)| name).into_iter().chain(
                    currencies
                        .iter()
                        .copied()
                        .filter(|value| !COMMON.iter().any(|(name, _)| name == value)),
                ),
            );
        }
    }

    pub(super) fn show(&self, visible: bool) {
        for handle in [
            self.source,
            self.league,
            self.give,
            self.receive,
            self.quantity,
            self.swap,
            self.result,
        ] {
            set_visible(handle, visible);
        }
        let manual = self.mode() == Source::Manual;
        for handle in [self.given, self.received, self.note, self.save] {
            set_visible(handle, visible && manual);
        }
        for handle in [self.hour, self.load] {
            set_visible(handle, visible && !manual);
        }
    }

    pub(super) fn paint(&self, dc: HDC) {
        let field = |x, y, right, text| {
            draw_text(
                dc,
                box_at(x, y, right, y + 19),
                text,
                BODY,
                14,
                Font::Label,
                DT_SINGLELINE,
            );
        };
        for (x, y, right, text) in [
            (222, 114, 442, "Rate source"),
            (462, 114, 817, "PoE 2 league"),
            (222, 174, 440, "Currency you give"),
            (454, 174, 672, "Currency you receive"),
            (686, 174, 817, "Stack quantity"),
            (222, 390, 817, "Conversion and source details"),
        ] {
            field(x, y, right, text);
        }
        match self.mode() {
            Source::Manual => {
                field(222, 284, 352, "Quote given");
                field(368, 284, 505, "Quote received");
                field(521, 284, 817, "Quote source or note (optional)");
            }
            Source::History => {
                field(222, 284, 817, "Completed exchange hour (UTC)");
                draw_text(
                    dc,
                    box_at(222, 346, 817, 376),
                    "GGG traded-volume average for the exact league. Historical reference only.",
                    MUTED,
                    14,
                    Font::Label,
                    DT_WORDBREAK,
                );
            }
        }
    }

    fn render(&self) {
        let form = self.form();
        let result = match form.pair().and_then(|pair| Ok((pair, Units::parse(&form.quantity)?))) {
            Err(error) => error.to_string(),
            Ok((pair, units)) => match form.source {
                Source::Manual => exchange::manual_report(&pair, units, self.workspace.manual(&pair), exchange::now()),
                Source::History => form.selected_hour.and_then(|key| self.cache.hour(key).map(|hour| hour.report(key, &pair, units, exchange::now()))).unwrap_or_else(|| {
                    "This completed hour is unavailable locally. Choose Load completed hour to request it from GGG, or select an hour marked Saved offline.".into()
                }),
            },
        };
        label(self.result, &result);
        let can_load = self.root.is_some() && self.worker.is_none() && form.selected_hour.is_some();
        unsafe { EnableWindow(self.load, i32::from(can_load)) };
    }

    pub(super) fn command(&mut self, id: u16, notification: u32) -> Option<()> {
        match (id, notification) {
            (SOURCE, CBN_SELCHANGE) => {
                self.status.clear();
                self.suggestions(true);
                self.show(true);
                unsafe { InvalidateRect(self.window, null(), 0) };
            }
            (HOUR_PICK, CBN_SELCHANGE) => {
                self.status.clear();
                self.suggestions(true);
            }
            (LEAGUE, CBN_KILLFOCUS) => self.suggestions(false),
            (LEAGUE | GIVE | RECEIVE, CBN_EDITCHANGE | CBN_SELCHANGE) => self.fill_quote(),
            (QUANTITY, EN_CHANGE) => {}
            (SWAP, BN_CLICKED) => {
                let form = self.form();
                let given = window_text(self.given);
                label(self.given, &window_text(self.received));
                label(self.received, &given);
                label(self.give, &form.receive);
                label(self.receive, &form.give);
                self.status.clear();
            }
            (SAVE | LOAD, BN_CLICKED) => {
                if let Err(error) = self.act(id) {
                    self.status = error.to_string();
                }
            }
            _ => return None,
        }
        self.render();
        Some(())
    }

    fn act(&mut self, id: u16) -> io::Result<()> {
        let form = self.form();
        if id == SAVE {
            let quote = ManualQuote::new(
                form.pair()?,
                &window_text(self.given),
                &window_text(self.received),
                &window_text(self.note),
                exchange::now(),
            )?;
            Units::parse(&form.quantity)?;
            self.workspace
                .record(self.root.as_deref(), form, Some(quote))?;
            self.status = if self.root.is_some() {
                "Manual quote saved for this pair and league."
            } else {
                "Manual quote available for this preview session."
            }
            .into();
        } else if self.worker.is_none() {
            let root = self.root.clone().ok_or_else(|| {
                io::Error::other("Open the installed Item Tools to save exchange hours.")
            })?;
            let hour = form
                .selected_hour
                .ok_or_else(|| io::Error::other("Select a completed hour."))?;
            self.workspace.record(Some(&root), form, None)?;
            let (sender, receiver) = mpsc::channel();
            std::thread::Builder::new()
                .name("currency-exchange-hour".into())
                .spawn(move || {
                    let _ = sender.send(Cache::fetch(&root, hour));
                })?;
            self.worker = Some(receiver);
            self.status = format!("Loading the hour starting {}…", exchange::utc(hour));
        }
        Ok(())
    }

    pub(super) fn pulse(&mut self) -> bool {
        let Some(receiver) = &self.worker else {
            return false;
        };
        self.status = match receiver.try_recv() {
            Ok(Ok(message)) => message,
            Ok(Err(error)) => error.to_string(),
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => {
                "The exchange request stopped. Try loading the hour again.".into()
            }
        };
        self.worker = None;
        self.reload_cache();
        self.render();
        true
    }
}
