use std::{io, sync::Arc};

use super::*;
use crate::gear_compare::{self, Comparison, Offhand, Selection};
use windows_sys::Win32::System::SystemServices::{SS_ENDELLIPSIS, SS_NOPREFIX};

pub(super) const COMPARE_PANE: u16 = 181;
pub(super) const BASELINE: u16 = 182;
pub(super) const CANDIDATE: u16 = 183;
pub(super) const OFFHAND: u16 = 184;
pub(super) const EMPTY_HAND: u16 = 185;
pub(super) const UNKNOWN_HAND: u16 = 186;
pub(super) const COPY_BASELINE: u16 = 187;
pub(super) const COPY_CANDIDATE: u16 = 188;
pub(super) const CLEAR_COMPARE: u16 = 189;
pub(super) const COMPARE_ROLE: u16 = 190;
pub(super) const COMPARE_SET: u16 = 191;
pub(super) const COMPARE_SLOT: u16 = 192;
pub(super) const COMPARE_SKILL: u16 = 193;
pub(super) const FIRST_TOTAL: u16 = 200;

type Button = (u16, &'static str, (i32, i32, i32, i32));

const BUTTONS: [Button; 8] = [
    (BASELINE, "Paste baseline", (222, 243, 144, 30)),
    (CANDIDATE, "Paste candidate", (529, 243, 137, 30)),
    (CLEAR_COMPARE, "Clear comparison", (674, 243, 143, 30)),
    (OFFHAND, "Paste off hand", (222, 284, 138, 27)),
    (EMPTY_HAND, "Mark off hand empty", (368, 284, 178, 27)),
    (UNKNOWN_HAND, "Mark off hand unknown", (554, 284, 196, 27)),
    (COPY_BASELINE, "Copy baseline to PoB2", (222, 563, 192, 27)),
    (
        COPY_CANDIDATE,
        "Copy candidate to PoB2",
        (422, 563, 204, 27),
    ),
];

pub(super) fn button_title(id: u16) -> Option<&'static str> {
    BUTTONS
        .iter()
        .find_map(|(code, title, _)| (*code == id).then_some(*title))
}

pub(super) struct CompareControls {
    pub(super) comparison: Comparison,
    window: HWND,
    pane: HWND,
    source: HWND,
    weapon_set: HWND,
    slot: HWND,
    skill: HWND,
    captions: [HWND; 7],
    item_names: [HWND; 2],
    offhand_summary: HWND,
    total_heading: HWND,
    total_inputs: [HWND; 9],
    total_labels: [HWND; 9],
    buttons: [HWND; BUTTONS.len()],
    selected_scope: (usize, usize, usize),
    drafts: [[Option<[String; 9]>; 3]; 2],
    pub(super) status: String,
}

impl CompareControls {
    pub(super) fn new(window: HWND) -> io::Result<Self> {
        let button = |(id, title, bounds)| {
            control(
                window,
                w!("BUTTON"),
                title,
                bounds,
                id,
                WS_TABSTOP | BS_OWNERDRAW as u32,
            )
        };
        let combo = |id, bounds, labels: &[&str]| -> io::Result<HWND> {
            let handle = control(
                window,
                w!("COMBOBOX"),
                "",
                bounds,
                id,
                WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
            )?;
            for title in labels {
                let text = wide(title);
                unsafe { SendMessageW(handle, CB_ADDSTRING, 0, text.as_ptr() as LPARAM) };
            }
            unsafe { SendMessageW(handle, CB_SETCURSEL, 0, 0) };
            Ok(handle)
        };
        let source = combo(COMPARE_ROLE, (222, 170, 139, 120), &gear_compare::SOURCES)?;
        let weapon_set = combo(COMPARE_SET, (369, 170, 114, 120), &gear_compare::SETS)?;
        let slot = combo(COMPARE_SLOT, (491, 170, 156, 120), &gear_compare::SLOTS)?;
        let skill = combo(COMPARE_SKILL, (655, 170, 162, 120), &gear_compare::SKILLS)?;
        let caption = |text, bounds| control(window, w!("STATIC"), text, bounds, 0, 0);
        let captions = [
            caption("Baseline source", (222, 150, 139, 18))?,
            caption("Weapon set", (369, 150, 114, 18))?,
            caption("Equipment slot", (491, 150, 156, 18))?,
            caption("Skill context", (655, 150, 162, 18))?,
            caption("Baseline item", (222, 200, 287, 18))?,
            caption("Candidate item", (529, 200, 288, 18))?,
            caption("Swap results", (222, 319, 595, 18))?,
        ];
        let item_name = |bounds| {
            control(
                window,
                w!("STATIC"),
                "",
                bounds,
                0,
                SS_ENDELLIPSIS | SS_NOPREFIX,
            )
        };
        let item_names = [
            item_name((222, 220, 287, 19))?,
            item_name((529, 220, 288, 19))?,
        ];
        let offhand_summary = item_name((425, 319, 392, 18))?;
        let mut buttons = [null_mut(); BUTTONS.len()];
        for (handle, definition) in buttons.iter_mut().zip(BUTTONS).take(6) {
            *handle = button(definition)?;
        }
        let pane = control(
            window,
            w!("EDIT"),
            "",
            (222, 339, 595, 150),
            COMPARE_PANE,
            WS_TABSTOP
                | WS_BORDER
                | WS_VSCROLL
                | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
        )?;
        let total_heading = control(
            window,
            w!("STATIC"),
            "Optional totals before the swap · uncapped resistances",
            (222, 494, 595, 21),
            0,
            0,
        )?;
        let mut total_inputs = [null_mut(); 9];
        let mut total_labels = [null_mut(); 9];
        let mut x = 222;
        for (index, name) in gear_compare::TOTAL_LABELS.into_iter().enumerate() {
            let width = [52, 55, 55, 55, 60, 65, 65, 78, 61][index];
            total_labels[index] = control(window, w!("STATIC"), name, (x, 515, width, 22), 0, 0)?;
            total_inputs[index] = control(
                window,
                w!("EDIT"),
                "",
                (x, 538, width, 22),
                FIRST_TOTAL + index as u16,
                WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
            )?;
            unsafe { SendMessageW(total_inputs[index], EM_SETLIMITTEXT, 6, 0) };
            x += width + 6;
        }
        for (handle, definition) in buttons.iter_mut().zip(BUTTONS).skip(6) {
            *handle = button(definition)?;
        }
        Ok(Self {
            comparison: Comparison::default(),
            window,
            pane,
            source,
            weapon_set,
            slot,
            skill,
            captions,
            item_names,
            offhand_summary,
            total_heading,
            total_inputs,
            total_labels,
            buttons,
            selected_scope: (0, 0, 0),
            drafts: Default::default(),
            status: String::new(),
        })
    }

    pub(super) fn first(&self) -> HWND {
        self.source
    }

    #[cfg(test)]
    pub(super) fn total_labels(&self) -> [HWND; 9] {
        self.total_labels
    }

    pub(super) fn show(&self, visible: bool) {
        for handle in [
            self.pane,
            self.source,
            self.weapon_set,
            self.slot,
            self.skill,
        ]
        .into_iter()
        .chain(self.captions)
        .chain(self.item_names)
        {
            set_visible(handle, visible);
        }
        let (set, role, slot) = self.selected_scope;
        set_visible(self.offhand_summary, visible && slot == 0);
        for ((id, _, _), handle) in BUTTONS.into_iter().zip(self.buttons) {
            let main = matches!(id, OFFHAND | EMPTY_HAND | UNKNOWN_HAND);
            set_visible(handle, visible && (!main || slot == 0));
            let enabled = match id {
                COPY_BASELINE => self.comparison.sets[set][role].baseline[slot]
                    .current()
                    .is_some(),
                COPY_CANDIDATE => self.comparison.candidate.current().is_some(),
                _ => true,
            };
            unsafe { EnableWindow(handle, i32::from(enabled)) };
        }
        for handle in self
            .total_inputs
            .into_iter()
            .chain(self.total_labels)
            .chain([self.total_heading])
        {
            set_visible(handle, visible && role == 0);
        }
    }

    pub(super) fn use_candidate(&mut self, item: Arc<ItemSnapshot>) {
        let previous = self.selected_scope.2;
        let Some(slot) = gear_compare::candidate_slot(&item, previous) else {
            return;
        };
        if slot != previous {
            unsafe { SendMessageW(self.slot, CB_SETCURSEL, slot, 0) };
            self.change_scope();
        }
        self.comparison.candidate.use_snapshot(item);
        self.status = format!(
            "Inspected item loaded as the candidate · {} · {}.",
            gear_compare::SETS[self.selected_scope.0],
            gear_compare::SLOTS[slot]
        );
        self.render();
    }

    pub(super) fn paste(&mut self, id: u16, read: impl FnOnce() -> Option<String>) {
        self.status.clear();
        let (set, role, slot) = self.selected_scope;
        let scope = &mut self.comparison.sets[set][role];
        let result = match id {
            BASELINE => scope.baseline[slot].inspect_once(read),
            CANDIDATE => self.comparison.candidate.inspect_once(read),
            OFFHAND => {
                let mut item = Inspection::default();
                item.inspect_once(read).map(|()| {
                    if let Some(item) = item
                        .current()
                        .filter(|item| gear_compare::valid_offhand(item))
                    {
                        scope.offhand = Offhand::Item(item);
                    } else {
                        self.status = "The item does not fit a standard off-hand slot.".into();
                    }
                })
            }
            _ => return,
        };
        if let Err(error) = result {
            let input = match id {
                BASELINE => "baseline",
                CANDIDATE => "candidate",
                _ => "off hand",
            };
            let retained = match id {
                BASELINE => scope.baseline[slot].current().is_some(),
                CANDIDATE => self.comparison.candidate.current().is_some(),
                _ => matches!(scope.offhand, Offhand::Item(_)),
            };
            let recovery = if retained { " Previous item kept." } else { "" };
            self.status = format!("Could not paste {input}. {error}{recovery}");
        } else if self.status.is_empty() || id != OFFHAND {
            self.status = match id {
                BASELINE if role == 0 => {
                    "Saved as your confirmed equipped baseline for this comparison."
                }
                BASELINE => "Saved as a guide target for this comparison.",
                CANDIDATE => "Candidate ready for a hypothetical swap.",
                _ => "Off-hand item added to this comparison.",
            }
            .into();
            if id != CANDIDATE && role == 0 {
                if id == OFFHAND {
                    self.drafts[set] = Default::default();
                } else {
                    self.drafts[set][slot] = None;
                }
                self.load_draft();
            }
        }
        self.render();
    }

    pub(super) fn command(&mut self, id: u16, notification: u32) -> Option<()> {
        if notification == CBN_SELCHANGE
            && matches!(
                id,
                COMPARE_ROLE | COMPARE_SET | COMPARE_SLOT | COMPARE_SKILL
            )
        {
            self.change_scope();
        } else if notification == EN_CHANGE && (FIRST_TOTAL..FIRST_TOTAL + 9).contains(&id) {
            self.render();
        } else if notification == BN_CLICKED {
            let (set, role, slot) = self.selected_scope;
            match id {
                BASELINE | CANDIDATE | OFFHAND => {
                    let window = self.window;
                    self.paste(id, || ItemClipboard::open(window)?.unicode_text());
                    return Some(());
                }
                EMPTY_HAND | UNKNOWN_HAND => {
                    self.comparison.sets[set][role].offhand = if id == EMPTY_HAND {
                        Offhand::Empty
                    } else {
                        Offhand::Unknown
                    };
                    if role == 0 {
                        self.drafts[set] = Default::default();
                        self.load_draft();
                    }
                    self.status.clear();
                }
                CLEAR_COMPARE => {
                    self.comparison = Comparison::default();
                    self.drafts = Default::default();
                    self.load_draft();
                    self.status = "Comparison cleared.".into();
                }
                COPY_BASELINE | COPY_CANDIDATE => {
                    let item = if id == COPY_BASELINE {
                        self.comparison.sets[set][role].baseline[slot].current()
                    } else {
                        self.comparison.candidate.current()
                    }?;
                    self.status = match ItemClipboard::copy_unicode(self.window, &item.raw().replace('\n', "\r\n")) {
                        Ok(()) => "Copied. In a duplicate PoB2 build, paste into Items. Use the same set and skill.".into(),
                        Err(error) => format!("Could not copy the item. {error}"),
                    };
                }
                _ => return None,
            }
        } else {
            return None;
        }
        self.render();
        Some(())
    }

    fn change_scope(&mut self) {
        let previous = self.selected_scope;
        let next = (
            selected(self.weapon_set),
            selected(self.source),
            selected(self.slot),
        );
        self.status.clear();
        if next != previous {
            let (set, role, slot) = previous;
            if role == 0 {
                self.drafts[set][slot] = Some(self.total_inputs.map(window_text));
            }
            self.selected_scope = next;
            self.load_draft();
        }
    }

    fn load_draft(&self) {
        let (set, _, slot) = self.selected_scope;
        for (i, handle) in self.total_inputs.into_iter().enumerate() {
            label(
                handle,
                self.drafts[set][slot]
                    .as_ref()
                    .map_or("", |values| &values[i]),
            );
        }
    }

    pub(super) fn render(&self) {
        let (set, source, slot) = self.selected_scope;
        let active = &self.comparison.sets[set][source];
        for (control, item) in self.item_names.into_iter().zip([
            active.baseline[slot].current(),
            self.comparison.candidate.current(),
        ]) {
            let name = item
                .as_ref()
                .map_or("No item yet", |item| item.name.value.as_str());
            if window_text(control) != name {
                label(control, name);
            }
        }
        let offhand = match &active.offhand {
            Offhand::Unknown => "Unknown",
            Offhand::Empty => "Empty",
            Offhand::Item(item) => item.name.value.as_str(),
        };
        label(self.offhand_summary, &format!("Off hand · {offhand}"));
        let inputs = self.total_inputs.map(window_text);
        let totals = if source == 0 {
            gear_compare::totals(inputs.each_ref().map(String::as_str))
        } else {
            Ok([None; 9])
        };
        let mut report = self.comparison.preview(&Selection {
            set,
            source,
            slot,
            skill: selected(self.skill),
            totals: totals.unwrap_or([None; 9]),
        });
        if let Err(field) = totals {
            report = format!("Enter a whole number for {field}, or leave it blank.\n\n{report}");
        }
        let report = report.replace('\n', "\r\n");
        if window_text(self.pane) != report {
            label(self.pane, &report);
        }
    }

    pub(super) fn equipped_baseline(
        &self,
    ) -> Option<(Arc<ItemSnapshot>, &'static str, &'static str)> {
        let (set, _, slot) = self.selected_scope;
        Some((
            self.comparison.sets[set][0].baseline[slot].current()?,
            gear_compare::SETS[set],
            gear_compare::SLOTS[slot],
        ))
    }

    pub(super) fn pin_summary(&self) -> Option<String> {
        let (set, source, slot) = self.selected_scope;
        let baseline = self.comparison.sets[set][source].baseline[slot].current()?;
        let candidate = self.comparison.candidate.current()?;
        if !gear_compare::pinnable_swap(&baseline, &candidate, slot) {
            return None;
        }
        let comparison = format!("{} vs {}", candidate.name.value, baseline.name.value);
        let report = window_text(self.pane);
        let delta = report
            .lines()
            .find(|line| line.starts_with("Physical weapon DPS"));
        Some(match delta {
            Some(delta) => format!("{delta} · {comparison}"),
            None => format!("{} · {comparison}", gear_compare::SETS[set]),
        })
    }
}

fn selected(control: HWND) -> usize {
    let index = unsafe { SendMessageW(control, CB_GETCURSEL, 0, 0) };
    index.max(0) as usize
}
