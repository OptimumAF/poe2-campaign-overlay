use std::io;

use super::*;
use crate::spirit_check::{INPUT_LIMIT, Inputs, SetDraft};

pub(super) const WEAPON_SET: u16 = 260;
pub(super) const CHARACTER_NAME: u16 = 261;
pub(super) const PREVIEW_CHANGE: u16 = 262;
pub(super) const CALCULATE: u16 = 263;
pub(super) const NOTES: u16 = 264;
pub(super) const BREAKDOWN: u16 = 265;

pub(super) struct SpiritControls {
    set: HWND,
    character: HWND,
    preview: HWND,
    calculate: HWND,
    notes: HWND,
    breakdown: HWND,
    headings: [HWND; 4],
    pub(super) status: String,
    drafts: [SetDraft; 2],
    active_set: usize,
}

impl SpiritControls {
    pub(super) fn new(window: HWND) -> io::Result<Self> {
        let heading =
            |title, x, y, width| control(window, w!("STATIC"), title, (x, y, width, 19), 0, 0);
        let headings = [
            heading("Weapon set", 222, 150, 117)?,
            heading("Character name", 347, 150, 207)?,
            heading("Enter the values you know", 222, 225, 276)?,
            heading("Spirit and activation breakdown", 516, 225, 301)?,
        ];
        let set = control(
            window,
            w!("COMBOBOX"),
            "",
            (222, 172, 117, 114),
            WEAPON_SET,
            WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
        )?;
        for name in ["Weapon set I", "Weapon set II"] {
            combo_add(set, name);
        }
        unsafe { SendMessageW(set, CB_SETCURSEL, 0, 0) };
        let character = control(
            window,
            w!("EDIT"),
            "",
            (347, 172, 207, 27),
            CHARACTER_NAME,
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
        )?;
        unsafe { SendMessageW(character, EM_SETLIMITTEXT, 80, 0) };
        let button = |id, title, x, width| {
            control(
                window,
                w!("BUTTON"),
                title,
                (x, 170, width, 31),
                id,
                WS_TABSTOP | BS_OWNERDRAW as u32,
            )
        };
        let preview = button(PREVIEW_CHANGE, "Try a change", 563, 141)?;
        let calculate = button(CALCULATE, "Calculate", 713, 104)?;
        let pane = |id, x, width, mode| {
            control(
                window,
                w!("EDIT"),
                "",
                (x, 248, width, 327),
                id,
                WS_TABSTOP | WS_BORDER | WS_VSCROLL | (ES_MULTILINE | ES_AUTOVSCROLL | mode) as u32,
            )
        };
        let notes = pane(NOTES, 222, 282, ES_WANTRETURN)?;
        unsafe { SendMessageW(notes, EM_SETLIMITTEXT, INPUT_LIMIT, 0) };
        let breakdown = pane(BREAKDOWN, 516, 301, ES_READONLY)?;
        let mut controls = Self {
            set,
            character,
            preview,
            calculate,
            notes,
            breakdown,
            headings,
            status: String::new(),
            drafts: Default::default(),
            active_set: 0,
        };
        controls.load_draft();
        Ok(controls)
    }

    pub(super) fn first(&self) -> HWND {
        self.set
    }

    pub(super) fn pin_summary(&self) -> Option<String> {
        let report = window_text(self.breakdown);
        let headroom = report
            .lines()
            .find_map(|line| line.strip_prefix("Headroom after this skill · "))?
            .parse::<i64>()
            .ok()?;
        let sets = ["I", "II"];
        let mention = report.lines().nth(1)?;
        Some(format!(
            "Weapon set {} · {mention} · {headroom} Spirit left",
            sets[self.active_set]
        ))
    }

    pub(super) fn show(&self, visible: bool) {
        for handle in self.headings.into_iter().chain([
            self.set,
            self.character,
            self.preview,
            self.calculate,
            self.notes,
            self.breakdown,
        ]) {
            set_visible(handle, visible);
        }
    }

    pub(super) fn button_title(&self, id: u16) -> Option<&'static str> {
        match id {
            PREVIEW_CHANGE => Some(if self.drafts[self.active_set].previewing() {
                "Show entered setup"
            } else {
                "Try a change"
            }),
            CALCULATE => Some("Calculate"),
            _ => None,
        }
    }

    pub(super) fn command(&mut self, id: u16, notification: u32) -> Option<()> {
        match (id, notification) {
            (WEAPON_SET, CBN_SELCHANGE) => {
                let selected = unsafe { SendMessageW(self.set, CB_GETCURSEL, 0, 0) };
                if (0..2).contains(&selected) && selected as usize != self.active_set {
                    self.save_current();
                    self.active_set = selected as usize;
                    self.load_draft();
                }
            }
            (PREVIEW_CHANGE, BN_CLICKED) => {
                self.save_current();
                self.drafts[self.active_set].toggle_preview();
                self.load_draft();
            }
            (CALCULATE, BN_CLICKED) => {
                self.save_current();
                self.render();
            }
            (NOTES | CHARACTER_NAME, EN_CHANGE) => {
                label(
                    self.breakdown,
                    "Inputs changed. Select Calculate to refresh the result.",
                );
                self.status = "Check the values for the selected weapon set.".into();
            }
            _ => return None,
        }
        Some(())
    }

    fn save_current(&mut self) {
        self.drafts[self.active_set].save(window_text(self.notes));
    }

    fn load_draft(&mut self) {
        let text = self.drafts[self.active_set]
            .text()
            .replace("\r\n", "\n")
            .replace('\n', "\r\n");
        label(self.notes, &text);
        label(
            self.preview,
            self.button_title(PREVIEW_CHANGE).unwrap_or("Try a change"),
        );
        unsafe { InvalidateRect(self.preview, null(), 0) };
        self.render();
    }

    fn render(&mut self) {
        let preview = self.drafts[self.active_set].previewing();
        let report = match Inputs::parse(&window_text(self.notes)) {
            Ok(inputs) => {
                self.status = if preview {
                    "What-if changes stay in this set's preview.".into()
                } else {
                    "Enter reservations for other active skills in this set.".into()
                };
                inputs.report(&window_text(self.character), self.active_set, preview)
            }
            Err(error) => {
                self.status = "Correct the marked input and select Calculate.".into();
                error
            }
        };
        label(self.breakdown, &report.replace('\n', "\r\n"));
    }
}
