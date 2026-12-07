use std::io;

use super::*;
use crate::spirit_check::{INPUT_LIMIT, Inputs, SetDraft};

pub(super) const WEAPON_SET: u16 = 260;
pub(super) const CHARACTER_NAME: u16 = 261;
pub(super) const PREVIEW_CHANGE: u16 = 262;
pub(super) const CALCULATE: u16 = 263;
pub(super) const NOTES: u16 = 264;
pub(super) const BREAKDOWN: u16 = 265;
pub(super) const INPUT_MODE: u16 = 266;
pub(super) const BASIC: [(u16, &str, &str); 5] = [
    (360, "Skill", "Skill name"),
    (361, "Total Spirit", "Total Spirit"),
    (362, "Reserved Spirit", "Reserved by other skills"),
    (363, "Base cost", "Skill base cost"),
    (364, "In-game cost", "Displayed in-game cost (optional)"),
];

pub(super) struct SpiritControls {
    set: HWND,
    character: HWND,
    preview: HWND,
    calculate: HWND,
    input_mode: HWND,
    guided: [(HWND, HWND); BASIC.len()],
    notes: HWND,
    breakdown: HWND,
    headings: [HWND; 4],
    pub(super) status: String,
    drafts: [SetDraft; 2],
    active_set: usize,
    advanced: bool,
}

impl SpiritControls {
    pub(super) fn new(window: HWND) -> io::Result<Self> {
        let heading =
            |title, x, y, width| control(window, w!("STATIC"), title, (x, y, width, 19), 0, 0);
        let headings = [
            heading("Weapon set", 222, 150, 117)?,
            heading("Character name", 347, 150, 207)?,
            heading("Skill and Spirit", 222, 225, 150)?,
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
        let input_mode = control(
            window,
            w!("BUTTON"),
            "Advanced inputs",
            (366, 216, 138, 27),
            INPUT_MODE,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let mut guided = [(null_mut(), null_mut()); BASIC.len()];
        for (index, ((id, _, title), (label_control, field))) in
            BASIC.into_iter().zip(&mut guided).enumerate()
        {
            let y = 249 + index as i32 * 60;
            *label_control = heading(title, 222, y, 282)?;
            *field = control(
                window,
                w!("EDIT"),
                "",
                (222, y + 20, 282, 27),
                id,
                WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
            )?;
            unsafe {
                SendMessageW(*field, EM_SETLIMITTEXT, if index == 0 { 80 } else { 16 }, 0);
            }
        }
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
            input_mode,
            guided,
            notes,
            breakdown,
            headings,
            status: String::new(),
            drafts: Default::default(),
            active_set: 0,
            advanced: false,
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
            self.input_mode,
            self.breakdown,
        ]) {
            set_visible(handle, visible);
        }
        set_visible(self.notes, visible && self.advanced);
        for (label, input) in self.guided {
            set_visible(label, visible && !self.advanced);
            set_visible(input, visible && !self.advanced);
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
            INPUT_MODE => Some(if self.advanced {
                "Basic inputs"
            } else {
                "Advanced inputs"
            }),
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
            (INPUT_MODE, BN_CLICKED) => {
                self.save_current();
                self.advanced = !self.advanced;
                self.load_draft();
                label(self.input_mode, self.button_title(INPUT_MODE).unwrap());
            }
            (NOTES | CHARACTER_NAME, EN_CHANGE) => self.mark_changed(),
            (id, EN_CHANGE) if BASIC.iter().any(|(field, _, _)| *field == id) => {
                self.mark_changed()
            }
            _ => return None,
        }
        Some(())
    }

    fn mark_changed(&mut self) {
        label(
            self.breakdown,
            "Inputs changed. Select Calculate to refresh the result.",
        );
        self.status = "Check the values for the selected weapon set.".into();
    }

    fn save_current(&mut self) {
        let draft = window_text(self.notes);
        let text = if self.advanced {
            draft
        } else {
            let values = self.guided.map(|(_, input)| window_text(input));
            merge_basic_inputs(&draft, &values)
        };
        label(self.notes, &text);
        self.drafts[self.active_set].save(text);
    }

    fn load_draft(&mut self) {
        let text = self.drafts[self.active_set]
            .text()
            .replace("\r\n", "\n")
            .replace('\n', "\r\n");
        label(self.notes, &text);
        for ((_, field), (_, key, _)) in self.guided.into_iter().zip(BASIC) {
            let value = text
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.trim()
                        .eq_ignore_ascii_case(key)
                        .then_some(value.trim())
                })
                .unwrap_or_default();
            label(field, value);
        }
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
                    "Enter 0 if other skills reserve no Spirit. Use Advanced inputs for modifiers and requirements.".into()
                };
                let full = inputs.report(&window_text(self.character), self.active_set, preview);
                if !self.advanced
                    && self
                        .guided
                        .iter()
                        .all(|&(_, field)| window_text(field).trim().is_empty())
                {
                    format!(
                        "{}\n\nEnter your skill, total Spirit and the amount your other skills reserve. Enter the base cost or the cost shown in game, then select Calculate.",
                        full.lines().next().unwrap_or_default()
                    )
                } else {
                    full
                }
            }
            Err(error) => {
                self.status = "Correct the marked input and select Calculate.".into();
                error
            }
        };
        label(self.breakdown, &report.replace('\n', "\r\n"));
    }
}

fn merge_basic_inputs(draft: &str, values: &[String; BASIC.len()]) -> String {
    let mut lines = draft
        .lines()
        .filter(|line| {
            line.split_once(':').is_none_or(|(name, _)| {
                !BASIC
                    .iter()
                    .any(|(_, key, _)| name.trim().eq_ignore_ascii_case(key))
            })
        })
        .map(str::to_owned)
        .collect::<Vec<_>>();
    for ((_, key, _), value) in BASIC.into_iter().zip(values) {
        lines.push(format!("{key}: {value}"));
    }
    lines.join("\r\n")
}
