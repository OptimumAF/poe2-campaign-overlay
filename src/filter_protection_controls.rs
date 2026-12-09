use std::{
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
};

use windows_sys::Win32::{System::SystemServices::SS_ENDELLIPSIS, UI::Shell::ShellExecuteW};

use super::*;
use crate::filter_protection::{self as protection, Draft, Goal, Plan, Preview, RARITIES, STYLE};

pub(super) const OPEN: u16 = 848;
pub(super) const BACK: u16 = 849;
pub(super) const SOURCE: u16 = 850;
pub(super) const COMPARE: u16 = 851;
pub(super) const CLEAR_COMPARISON: u16 = 852;
pub(super) const LIST: u16 = 853;
pub(super) const BASE: u16 = 854;
pub(super) const RARITY: u16 = 855;
pub(super) const LEVEL: u16 = 856;
pub(super) const ADD: u16 = 857;
pub(super) const REMOVE: u16 = 858;
pub(super) const REPORT: u16 = 859;
pub(super) const PREVIEW: u16 = 860;
pub(super) const EXPORT: u16 = 861;
pub(super) const ROLLBACK: u16 = 862;
pub(super) const ACCOUNT: u16 = 863;

pub(super) fn button_title(id: u16) -> Option<&'static str> {
    match id {
        OPEN => Some("Protect wanted bases"),
        BACK => Some("Filter Trace"),
        SOURCE => Some("Choose base filter…"),
        COMPARE => Some("Compare strictness…"),
        CLEAR_COMPARISON => Some("Clear comparison"),
        ADD => Some("Save wanted base"),
        REMOVE => Some("Remove selected"),
        PREVIEW => Some("Preview / rebase"),
        EXPORT => Some("Export filter…"),
        ROLLBACK => Some("Rollback…"),
        ACCOUNT => Some("Account filters"),
        _ => None,
    }
}

pub(super) struct ProtectionControls {
    window: HWND,
    path: Option<PathBuf>,
    plan: Plan,
    worker: Option<Receiver<io::Result<Preview>>>,
    draft: Option<Draft>,
    open: HWND,
    back: HWND,
    source: HWND,
    compare: HWND,
    clear_compare: HWND,
    source_caption: HWND,
    compare_caption: HWND,
    list: HWND,
    base: HWND,
    rarity: HWND,
    level: HWND,
    add: HWND,
    remove: HWND,
    report: HWND,
    preview: HWND,
    export: HWND,
    rollback: HWND,
    account: HWND,
    pub(super) status: String,
}

impl ProtectionControls {
    pub(super) fn new(window: HWND, path: Option<PathBuf>) -> io::Result<Self> {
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
        let edit = |id, bounds, limit| -> io::Result<HWND> {
            let field = control(
                window,
                w!("EDIT"),
                "",
                bounds,
                id,
                WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            )?;
            unsafe { SendMessageW(field, EM_SETLIMITTEXT, limit, 0) };
            Ok(field)
        };
        let caption = |bounds| control(window, w!("STATIC"), "", bounds, 0, SS_ENDELLIPSIS);
        let open = button(OPEN, (646, 190, 171, 25))?;
        let source = button(SOURCE, (222, 110, 147, 29))?;
        let compare = button(COMPARE, (378, 110, 156, 29))?;
        let clear_compare = button(CLEAR_COMPARISON, (543, 110, 144, 29))?;
        let back = button(BACK, (696, 110, 121, 29))?;
        let source_caption = caption((222, 148, 595, 19))?;
        let compare_caption = caption((222, 170, 595, 19))?;
        let list = control(
            window,
            w!("LISTBOX"),
            "",
            (222, 218, 271, 88),
            LIST,
            WS_TABSTOP | WS_BORDER | WS_VSCROLL | LBS_NOINTEGRALHEIGHT as u32 | LBS_NOTIFY as u32,
        )?;
        let base = edit(BASE, (510, 218, 307, 26), 120)?;
        let rarity = control(
            window,
            w!("COMBOBOX"),
            "",
            (510, 270, 167, 145),
            RARITY,
            WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
        )?;
        for name in RARITIES {
            combo_add(rarity, name);
        }
        Self::select(rarity, 0);
        let level = edit(LEVEL, (695, 270, 122, 26), 3)?;
        let remove = button(REMOVE, (222, 312, 145, 28))?;
        let add = button(ADD, (648, 312, 169, 28))?;
        let report = control(
            window,
            w!("EDIT"),
            "",
            (222, 380, 595, 171),
            REPORT,
            WS_TABSTOP
                | WS_BORDER
                | WS_VSCROLL
                | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
        )?;
        let preview = button(PREVIEW, (222, 560, 143, 30))?;
        let export = button(EXPORT, (375, 560, 142, 30))?;
        let rollback = button(ROLLBACK, (527, 560, 130, 30))?;
        let account = button(ACCOUNT, (667, 560, 150, 30))?;
        Ok(Self {
            window,
            path,
            plan: Plan::default(),
            worker: None,
            draft: None,
            open,
            back,
            source,
            compare,
            clear_compare,
            source_caption,
            compare_caption,
            list,
            base,
            rarity,
            level,
            add,
            remove,
            report,
            preview,
            export,
            rollback,
            account,
            status: String::new(),
        })
    }

    pub(super) fn enter(&mut self, selected: Option<&Path>) {
        if self.path.is_some() {
            match Plan::load(self.path.as_deref()) {
                Ok(plan) => self.plan = plan,
                Err(error) => {
                    self.status = format!("Could not read this profile's filter plan. {error}")
                }
            }
        }
        if self.plan.source.is_none()
            && let Some(selected) = selected
            && let Err(error) = self.select_file(selected.to_owned(), false)
        {
            self.status = error.to_string();
        }
        self.render_plan(None);
        if self.worker.is_none() {
            self.invalidate();
        }
    }

    pub(super) fn first(&self) -> HWND {
        self.source
    }

    pub(super) fn show(&self, visible: bool, trace: bool) {
        set_visible(self.open, trace);
        for handle in [
            self.back,
            self.source,
            self.compare,
            self.clear_compare,
            self.source_caption,
            self.compare_caption,
            self.list,
            self.base,
            self.rarity,
            self.level,
            self.add,
            self.remove,
            self.report,
            self.preview,
            self.export,
            self.rollback,
            self.account,
        ] {
            set_visible(handle, visible);
        }
        self.update_actions();
    }

    pub(super) fn paint(&self, dc: HDC) {
        for (x, y, right, text) in [
            (222, 196, 493, "Wanted bases · this campaign profile"),
            (510, 196, 817, "Exact English base name"),
            (510, 248, 677, "Rarity"),
            (695, 248, 817, "Min. item level"),
        ] {
            draw_text(
                dc,
                box_at(x, y, right, y + 19),
                text,
                BODY,
                14,
                Font::Label,
                DT_SINGLELINE,
            );
        }
        fill(dc, box_at(222, 350, 253, 373), rgb(30, 23, 14));
        draw_text(
            dc,
            box_at(229, 350, 250, 373),
            "◆",
            rgb(255, 225, 156),
            15,
            Font::Body,
            DT_SINGLELINE,
        );
        draw_text(
            dc,
            box_at(262, 351, 817, 374),
            STYLE,
            BODY,
            14,
            Font::Label,
            DT_SINGLELINE,
        );
    }

    fn index(handle: HWND, message: u32) -> Option<usize> {
        usize::try_from(unsafe { SendMessageW(handle, message, 0, 0) }).ok()
    }

    fn select(handle: HWND, index: usize) {
        unsafe { SendMessageW(handle, CB_SETCURSEL, index, 0) };
    }

    fn render_plan(&self, selection: Option<usize>) {
        let caption =
            |path: Option<&Path>| path.map_or_else(|| "None selected".into(), protection::filename);
        label(
            self.source_caption,
            &format!("Base filter · {}", caption(self.plan.source.as_deref())),
        );
        label(
            self.compare_caption,
            &format!("Comparison · {}", caption(self.plan.comparison.as_deref())),
        );
        unsafe { SendMessageW(self.list, LB_RESETCONTENT, 0, 0) };
        for goal in &self.plan.goals {
            let title = wide(&goal.description().replace("item level ", "ilvl "));
            unsafe { SendMessageW(self.list, LB_ADDSTRING, 0, title.as_ptr() as LPARAM) };
        }
        if let Some(index) = selection.filter(|index| *index < self.plan.goals.len()) {
            unsafe { SendMessageW(self.list, LB_SETCURSEL, index, 0) };
        }
        self.update_actions();
    }

    fn update_actions(&self) {
        let idle = self.worker.is_none();
        for (handle, enabled) in [
            (self.source, idle),
            (self.compare, idle),
            (self.clear_compare, idle && self.plan.comparison.is_some()),
            (self.add, idle),
            (
                self.remove,
                idle && Self::index(self.list, LB_GETCURSEL).is_some(),
            ),
            (
                self.preview,
                idle && self.plan.source.is_some() && !self.plan.goals.is_empty(),
            ),
            (self.export, idle && self.draft.is_some()),
            (self.rollback, idle && self.plan.previous().is_some()),
        ] {
            unsafe { EnableWindow(handle, i32::from(enabled)) };
        }
    }

    fn invalidate(&mut self) {
        self.draft = None;
        label(
            self.report,
            if self.plan.source.is_none() {
                "Choose a local base filter. Add an exact base and optional rarity or item level, then preview before exporting."
            } else if self.plan.goals.is_empty() {
                "Add a wanted base to see how the filter treats its drops. You can also select a second file to compare strictness."
            } else {
                "Select Preview / rebase to check the current files, see representative drops, and review the rules that will be added."
            },
        );
        self.update_actions();
    }

    pub(super) fn select_file(&mut self, path: PathBuf, comparison: bool) -> io::Result<()> {
        if !crate::loot_filter::local_path(&path) || !crate::loot_filter::filter_extension(&path) {
            return Err(io::Error::other("Choose a local .filter file."));
        }
        self.plan.change(self.path.as_deref(), |plan| {
            if comparison {
                plan.comparison = Some(path);
            } else {
                plan.source = Some(path);
            }
            Ok(())
        })?;
        self.render_plan(None);
        self.invalidate();
        Ok(())
    }

    fn selected_destination(&self, rollback: bool) -> io::Result<Option<PathBuf>> {
        let (name, title) = if rollback {
            (
                "PoE2-Wanted-Bases-Previous.filter",
                w!("Save previous filter as a new copy"),
            )
        } else {
            (
                "PoE2-Wanted-Bases.filter",
                w!("Save protected filter as a new copy"),
            )
        };
        save_local_file(
            self.window,
            name,
            w!("PoE 2 filter (*.filter)\0*.filter\0"),
            w!("filter"),
            title,
        )
    }

    fn act(&mut self, id: u16) -> io::Result<()> {
        match id {
            SOURCE | COMPARE => {
                if let Some(path) = browse_file(self.window, "PoE 2 item filters\0*.filter\0") {
                    self.select_file(path, id == COMPARE)?;
                    self.status =
                        "Filter selected. Preview when the wanted-base list is ready.".into();
                }
            }
            CLEAR_COMPARISON => {
                self.plan.change(self.path.as_deref(), |plan| {
                    plan.comparison = None;
                    Ok(())
                })?;
                self.render_plan(None);
                self.invalidate();
                self.status = "Comparison cleared.".into();
            }
            ADD => {
                let goal = Goal::new(
                    &window_text(self.base),
                    Self::index(self.rarity, CB_GETCURSEL).unwrap_or(0),
                    &window_text(self.level),
                )?;
                self.plan
                    .change(self.path.as_deref(), |plan| plan.add_goal(goal))?;
                label(self.base, "");
                label(self.level, "");
                Self::select(self.rarity, 0);
                self.render_plan(None);
                self.invalidate();
                self.status = "Wanted base saved for this campaign profile.".into();
            }
            REMOVE => {
                let index = Self::index(self.list, LB_GETCURSEL)
                    .ok_or_else(|| io::Error::other("Select a wanted base to remove."))?;
                let selected = self
                    .plan
                    .goals
                    .get(index)
                    .cloned()
                    .ok_or_else(|| io::Error::other("Select a wanted base to remove."))?;
                self.plan.change(self.path.as_deref(), |plan| {
                    plan.goals.retain(|goal| *goal != selected);
                    Ok(())
                })?;
                self.render_plan(None);
                self.invalidate();
                self.status = "Wanted base removed.".into();
            }
            PREVIEW => {
                if self.path.is_some() {
                    self.plan = Plan::load(self.path.as_deref())?;
                    self.render_plan(None);
                }
                let input = self.plan.clone();
                let (send, receive) = mpsc::channel();
                self.draft = None;
                std::thread::Builder::new()
                    .name("filter-protection-preview".into())
                    .spawn(move || {
                        let _ = send.send(protection::preview(&input));
                    })?;
                self.worker = Some(receive);
                label(
                    self.report,
                    "Reading the selected files and evaluating representative drops…",
                );
                self.status = "Checking the filter and local imports…".into();
            }
            EXPORT | ROLLBACK => {
                if let Some(destination) = self.selected_destination(id == ROLLBACK)? {
                    self.export_to(&destination, id == ROLLBACK)?;
                }
            }
            ACCOUNT => {
                let result = unsafe {
                    ShellExecuteW(
                        self.window,
                        w!("open"),
                        w!("https://www.pathofexile.com/item-filter/create/"),
                        null(),
                        null(),
                        SW_SHOWNORMAL,
                    )
                };
                if result as usize <= 32 {
                    return Err(io::Error::other(
                        "Open Item Filters on the official Path of Exile website.",
                    ));
                }
                self.status = "Choose Path of Exile 2 in the account filter editor, then paste and validate the exported text.".into();
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn export_to(&mut self, destination: &Path, rollback: bool) -> io::Result<()> {
        let current = if self.path.is_some() {
            Plan::load(self.path.as_deref())?
        } else {
            self.plan.clone()
        };
        let exported = if rollback {
            current
                .previous()
                .ok_or_else(|| {
                    io::Error::other("Export two different versions before rolling back.")
                })?
                .rollback(destination)?
        } else {
            self.draft
                .as_ref()
                .ok_or_else(|| io::Error::other("Preview the latest filter first."))?
                .export(destination, &current)?
        };
        let name = protection::filename(&exported.path);
        self.plan
            .change(self.path.as_deref(), |plan| {
                plan.record(exported);
                Ok(())
            })
            .map_err(|error| {
                io::Error::other(format!(
                    "Saved {name}. Could not update rollback history. {error}"
                ))
            })?;
        self.status = format!(
            "Saved {name}. Choose it in PoE 2 under Options → Game → Item Filter, then reload."
        );
        Ok(())
    }

    pub(super) fn command(&mut self, id: u16, notification: u32) -> Option<()> {
        if id == LIST && notification == LBN_SELCHANGE {
            if let Some(goal) =
                Self::index(self.list, LB_GETCURSEL).and_then(|index| self.plan.goals.get(index))
            {
                let (base, rarity, level) = goal.fields();
                label(self.base, base);
                Self::select(self.rarity, rarity);
                label(self.level, &level);
                self.status = "Edit the selected base, or choose Remove selected.".into();
            }
            self.update_actions();
        } else if notification == BN_CLICKED
            && matches!(
                id,
                SOURCE
                    | COMPARE
                    | CLEAR_COMPARISON
                    | ADD
                    | REMOVE
                    | PREVIEW
                    | EXPORT
                    | ROLLBACK
                    | ACCOUNT
            )
        {
            if let Err(error) = self.act(id) {
                if id == EXPORT && error.kind() == io::ErrorKind::InvalidData {
                    self.draft = None;
                    label(
                        self.report,
                        &format!("Could not confirm this export. {error}"),
                    );
                }
                self.status = error.to_string();
            }
            self.update_actions();
        } else {
            return None;
        }
        Some(())
    }

    pub(super) fn pulse(&mut self) -> bool {
        let Some(worker) = &self.worker else {
            return false;
        };
        let result = match worker.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err(io::Error::other(
                "The preview stopped. Choose Preview / rebase to retry.",
            )),
        };
        self.worker = None;
        match result {
            Ok(preview) => {
                self.draft = preview.export;
                self.status = if self.draft.is_some() {
                    "Preview ready. Review both filters and export a new copy."
                } else {
                    "Preview blocked. Resolve the issues listed before exporting."
                }
                .into();
                label(self.report, &preview.report.replace('\n', "\r\n"));
            }
            Err(error) => {
                self.status = "Could not prepare a preview.".into();
                label(
                    self.report,
                    &format!(
                        "{error}\r\n\r\nChoose a readable source or correct the wanted-base list, then preview again."
                    ),
                );
            }
        }
        self.update_actions();
        true
    }
}
