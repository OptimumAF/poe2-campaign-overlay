use std::{io, path::PathBuf, sync::Arc};

use super::*;
use crate::loot_filter::{self, EMPTY_FACTS, FACT_LIMIT, Facts, Filter};

pub(super) const OPEN: u16 = 250;
pub(super) const PASTE: u16 = 251;
pub(super) const FROM_INSPECT: u16 = 252;
pub(super) const TRACE: u16 = 253;
pub(super) const PATH: u16 = 254;
pub(super) const FACTS: u16 = 255;
pub(super) const REPORT: u16 = 256;

type Button = (u16, &'static str, (i32, i32, i32, i32));
const BUTTONS: [Button; 4] = [
    (OPEN, "Open filter…", (222, 153, 136, 33)),
    (PASTE, "Paste item", (366, 153, 114, 33)),
    (FROM_INSPECT, "Use inspected item", (488, 153, 166, 33)),
    (TRACE, "Trace filter", (662, 153, 155, 33)),
];

pub(super) fn button_title(id: u16) -> Option<&'static str> {
    BUTTONS
        .iter()
        .find_map(|(code, title, _)| (*code == id).then_some(*title))
}

pub(super) struct FilterControls {
    pub(super) status: String,
    selection: Option<PathBuf>,
    pub(super) source: Option<Arc<ItemSnapshot>>,
    pub(super) summary: Option<String>,
    window: HWND,
    buttons: [HWND; BUTTONS.len()],
    path: HWND,
    facts: HWND,
    report: HWND,
    headings: [HWND; 2],
}

impl FilterControls {
    pub(super) fn new(window: HWND) -> io::Result<Self> {
        let mut buttons = [null_mut(); BUTTONS.len()];
        for ((id, title, bounds), handle) in BUTTONS.into_iter().zip(&mut buttons) {
            *handle = control(
                window,
                w!("BUTTON"),
                title,
                bounds,
                id,
                WS_TABSTOP | BS_OWNERDRAW as u32,
            )?;
        }
        let path = control(
            window,
            w!("EDIT"),
            "",
            (222, 196, 595, 27),
            PATH,
            WS_TABSTOP | WS_BORDER | (ES_READONLY | ES_AUTOHSCROLL) as u32,
        )?;
        let pane = |id, bounds, read_only| {
            let mode = if read_only {
                ES_READONLY
            } else {
                ES_WANTRETURN
            };
            control(
                window,
                w!("EDIT"),
                "",
                bounds,
                id,
                WS_TABSTOP | WS_BORDER | WS_VSCROLL | (ES_MULTILINE | ES_AUTOVSCROLL | mode) as u32,
            )
        };
        let facts = pane(FACTS, (222, 259, 207, 316), false)?;
        unsafe { SendMessageW(facts, EM_SETLIMITTEXT, FACT_LIMIT, 0) };
        label(facts, &EMPTY_FACTS.replace('\n', "\r\n"));
        let report = pane(REPORT, (443, 259, 374, 316), true)?;
        let heading =
            |title, x, width| control(window, w!("STATIC"), title, (x, 232, width, 23), 0, 0);
        let headings = [
            heading("Drop facts · ? if unknown", 222, 210)?,
            heading("Visibility, style and rule order", 443, 374)?,
        ];
        label(
            report,
            "Choose a local .filter file and enter the facts about one drop.",
        );
        Ok(Self {
            status: "Use values from when the item was on the ground.".into(),
            selection: None,
            source: None,
            summary: None,
            window,
            buttons,
            path,
            facts,
            report,
            headings,
        })
    }

    pub(super) fn first(&self) -> HWND {
        self.buttons[0]
    }

    pub(super) fn show(&self, visible: bool, inspected: bool) {
        for handle in self.headings.into_iter().chain(self.buttons).chain([
            self.path,
            self.facts,
            self.report,
        ]) {
            set_visible(handle, visible);
        }
        unsafe {
            EnableWindow(self.buttons[2], i32::from(inspected));
            EnableWindow(self.buttons[3], i32::from(self.selection.is_some()));
        }
    }

    pub(super) fn select_file(&mut self, path: PathBuf) {
        label(self.path, &path.to_string_lossy());
        self.selection = Some(path);
        self.trace();
    }

    fn use_item(&mut self, item: Arc<ItemSnapshot>) {
        label(
            self.facts,
            &loot_filter::facts_from_copy(&item).replace('\n', "\r\n"),
        );
        self.source = Some(item);
        self.summary = None;
        self.status =
            "Copied details loaded. Confirm the drop facts and enter the area level.".into();
        label(
            self.report,
            "Select Trace filter to evaluate the copied item.",
        );
    }

    fn trace(&mut self) {
        self.summary = None;
        let Some(path) = &self.selection else { return };
        let facts = match Facts::parse(&window_text(self.facts)) {
            Ok(facts) => facts,
            Err(error) => {
                label(self.report, &error);
                self.status = "Correct the item facts and try again.".into();
                return;
            }
        };
        match Filter::load(path) {
            Ok(filter) => {
                let report = filter.trace(&facts);
                self.summary = report.lines().next().map(ToOwned::to_owned);
                label(self.report, &report.replace('\n', "\r\n"));
                self.status = "Checked the selected filter and its available local imports.".into();
            }
            Err(error) => {
                label(self.report, &format!("Could not read the filter. {error}"));
                self.status = "Select a readable local .filter file.".into();
            }
        }
    }

    pub(super) fn command(
        &mut self,
        id: u16,
        notification: u32,
        inspected: Option<Arc<ItemSnapshot>>,
    ) -> Option<()> {
        match (id, notification) {
            (FACTS, EN_CHANGE) => {
                self.summary = None;
                self.status = "Select Trace filter to check these facts.".into();
                label(self.report, "Drop facts changed.");
            }
            (OPEN, BN_CLICKED) => {
                if let Some(path) = browse_file(self.window, "PoE 2 item filters\0*.filter\0") {
                    self.select_file(path);
                }
            }
            (PASTE, BN_CLICKED) => {
                let mut item = Inspection::default();
                match item.inspect_once(|| ItemClipboard::open(self.window)?.unicode_text()) {
                    Ok(()) => {
                        let snapshot = item.current()?;
                        self.use_item(snapshot);
                    }
                    Err(error) => self.status = error.to_string(),
                }
            }
            (FROM_INSPECT, BN_CLICKED) => self.use_item(inspected?),
            (TRACE, BN_CLICKED) => self.trace(),
            _ => return None,
        }
        Some(())
    }
}
