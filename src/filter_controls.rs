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
    summary: Option<String>,
    window: HWND,
    buttons: [HWND; BUTTONS.len()],
    path: HWND,
    facts: HWND,
    report: HWND,
    headings: [HWND; 3],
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
            (222, 215, 595, 25),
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
        let facts = pane(FACTS, (222, 268, 222, 307), false)?;
        unsafe { SendMessageW(facts, EM_SETLIMITTEXT, FACT_LIMIT, 0) };
        label(facts, &EMPTY_FACTS.replace('\n', "\r\n"));
        let report = pane(REPORT, (457, 268, 360, 307), true)?;
        let heading =
            |title, x, y, width| control(window, w!("STATIC"), title, (x, y, width, 20), 0, 0);
        let headings = [
            heading("Local filter file", 222, 194, 411)?,
            heading("Drop facts · ? if unknown", 222, 247, 222)?,
            heading("Visibility, style and rule evidence", 457, 247, 360)?,
        ];
        label(
            report,
            "Select Open filter to choose a local .filter file.\r\n\r\nPaste a copied item or enter what you know about the drop. Leave ? for unknown values, then select Trace filter.",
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

    pub(super) fn pin_summary(&self) -> Option<&str> {
        self.summary.as_deref()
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

    pub(super) fn selected(&self) -> Option<&std::path::Path> {
        self.selection.as_deref()
    }

    pub(super) fn select_file(&mut self, path: PathBuf) {
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy();
        label(self.headings[0], &format!("Local filter file · {name}"));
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
        self.status = self.pending_status();
        label(
            self.report,
            "Confirm the drop facts and enter the area level if you know it.",
        );
    }

    fn pending_status(&self) -> String {
        let next = if self.selection.is_some() {
            "Select Trace filter to check these facts."
        } else {
            "Select Open filter to choose a filter first."
        };
        self.source.as_ref().map_or_else(
            || next.into(),
            |item| format!("Source copy · {}. {next}", item.name.value),
        )
    }

    fn trace(&mut self) {
        self.summary = None;
        let Some(path) = &self.selection else { return };
        let filter = match Filter::load(path) {
            Ok(filter) => filter,
            Err(error) => {
                label(self.report, &format!("Could not read this filter. {error}"));
                self.status = "Select Open filter to choose a readable .filter file, or fix this file and retry.".into();
                return;
            }
        };
        let facts = match Facts::parse(&window_text(self.facts)) {
            Ok(facts) => facts,
            Err(error) => {
                label(self.report, &error);
                self.status = "Correct the item facts and try again.".into();
                return;
            }
        };
        let report = filter.trace(&facts);
        let (headline, details) = report.split_once('\n').unwrap_or((&report, ""));
        let (identity, context) = match &self.source {
            Some(item) if facts.matches_copied_identity(item) => (
                item.name.value.as_str(),
                format!("Drop facts from {} and any edits shown.", item.name.value),
            ),
            Some(item) => (
                "Entered drop facts",
                format!(
                    "Using the entered identity. {} remains available through Inspect source.",
                    item.name.value
                ),
            ),
            None => ("Entered drop facts", "Using the drop facts shown.".into()),
        };
        self.summary = Some(format!("{headline} · {identity}"));
        let report = format!("{headline}\n{context}\n{details}");
        label(self.report, &report.replace('\n', "\r\n"));
        self.status = context;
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
                self.status = self.pending_status();
                label(
                    self.report,
                    "The drop facts changed. Choose Trace filter for an updated result.",
                );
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
                    Err(error) => {
                        let retained = if self.source.is_some() {
                            " Previous facts kept."
                        } else {
                            ""
                        };
                        self.status = format!("{error}{retained}");
                    }
                }
            }
            (FROM_INSPECT, BN_CLICKED) => self.use_item(inspected?),
            (TRACE, BN_CLICKED) => self.trace(),
            _ => return None,
        }
        Some(())
    }
}
