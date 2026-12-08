use super::*;
use crate::{
    item_decision::{self, Baseline, Goal, Mode, Plans},
    item_inspection::ItemSnapshot,
};

pub(super) const DECISION: u16 = 840;
pub(super) const DETAILS: u16 = 841;
pub(super) const REPORT: u16 = 842;
pub(super) const MODE: u16 = 843;
pub(super) const PRICE: u16 = 844;
pub(super) const BASE: u16 = 845;
pub(super) const LEVEL: u16 = 846;
pub(super) const SAVE: u16 = 847;

pub(super) fn button_title(id: u16) -> Option<&'static str> {
    match id {
        DECISION => Some("Item decision"),
        DETAILS => Some("Copied details"),
        SAVE => Some("Save wanted base"),
        _ => None,
    }
}

pub(super) struct DecisionControls {
    path: Option<PathBuf>,
    profile: String,
    key: String,
    full_release: bool,
    plans: Plans,
    item: Option<Arc<ItemSnapshot>>,
    decision: HWND,
    details: HWND,
    report: HWND,
    mode: HWND,
    price: HWND,
    base: HWND,
    level: HWND,
    save: HWND,
    pub(super) opened: bool,
}

impl DecisionControls {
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
                WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
            )?;
            unsafe { SendMessageW(field, EM_SETLIMITTEXT, limit, 0) };
            Ok(field)
        };
        let decision = button(DECISION, (222, 194, 135, 28))?;
        let details = button(DETAILS, (367, 194, 135, 28))?;
        let report = control(
            window,
            w!("EDIT"),
            "",
            (222, 251, 595, 188),
            REPORT,
            WS_TABSTOP
                | WS_BORDER
                | WS_VSCROLL
                | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
        )?;
        let mode = control(
            window,
            w!("COMBOBOX"),
            "",
            (222, 468, 205, 110),
            MODE,
            WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
        )?;
        for option in [Mode::Trade, Mode::Ssf] {
            combo_add(mode, option.label());
        }
        let price = edit(PRICE, (443, 468, 374, 27), 70)?;
        let base = edit(BASE, (222, 529, 267, 27), 140)?;
        let level = edit(LEVEL, (504, 529, 130, 27), 5)?;
        let save = button(SAVE, (648, 528, 169, 29))?;
        Ok(Self {
            path,
            profile: "Default".into(),
            key: String::new(),
            full_release: false,
            plans: Plans::default(),
            item: None,
            decision,
            details,
            report,
            mode,
            price,
            base,
            level,
            save,
            opened: false,
        })
    }

    pub(super) fn enter(&mut self, league: &str, full_release: bool) -> io::Result<()> {
        self.full_release = full_release;
        self.profile = if league.is_empty() {
            "Default".into()
        } else {
            league.into()
        };
        self.key = format!("{full_release}:{}", league.to_lowercase());
        if self.path.is_some() {
            self.plans = Plans::open(self.path.as_deref())?;
        }
        self.populate();
        Ok(())
    }

    fn populate(&self) {
        let plan = self.plans.get(&self.key);
        let mode = plan.map_or(Mode::Trade, |plan| plan.mode);
        unsafe {
            SendMessageW(self.mode, CB_SETCURSEL, usize::from(mode == Mode::Ssf), 0);
            EnableWindow(self.price, i32::from(mode == Mode::Trade));
        }
        let goal = plan.and_then(|plan| plan.goal());
        label(self.base, goal.map_or("", |goal| &goal.base));
        label(
            self.level,
            &goal
                .and_then(|goal| goal.minimum)
                .map_or_else(String::new, |level| level.to_string()),
        );
    }

    pub(super) fn show(&self, visible: bool) {
        for handle in [self.decision, self.details] {
            set_visible(handle, visible);
        }
        for handle in [
            self.report,
            self.mode,
            self.price,
            self.base,
            self.level,
            self.save,
        ] {
            set_visible(handle, visible && self.opened);
        }
    }

    pub(super) fn paint(&self, dc: HDC) {
        for (text, x, y, right) in [
            ("Decision and evidence", 222, 229, 490),
            ("Play style", 222, 447, 427),
            ("Observed trade price (optional)", 443, 447, 817),
            ("Wanted base for your build or farm", 222, 508, 489),
            ("Minimum item level", 504, 508, 645),
        ] {
            draw_text(
                dc,
                box_at(x, y, right, y + 20),
                text,
                BODY,
                14,
                Font::Label,
                DT_SINGLELINE,
            );
        }
        draw_text(
            dc,
            box_at(490, 229, 817, 249),
            &format!("League profile · {}", self.profile),
            MUTED,
            14,
            Font::Body,
            DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        draw_text(
            dc,
            box_at(222, 566, 817, 588),
            "Save both wanted-base fields blank to clear the goal for this play style.",
            MUTED,
            14,
            Font::Body,
            DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }

    pub(super) fn render(
        &mut self,
        item: Option<Arc<ItemSnapshot>>,
        baseline: Option<(Arc<ItemSnapshot>, &'static str, &'static str)>,
    ) {
        let same = match (&item, &self.item) {
            (Some(new), Some(previous)) => Arc::ptr_eq(new, previous),
            (None, None) => true,
            _ => false,
        };
        if !same {
            label(self.price, "");
            self.item = item;
        }
        let plan = self.plans.get(&self.key);
        let mode = plan.map_or(Mode::Trade, |plan| plan.mode);
        let baseline = baseline
            .as_ref()
            .map(|(item, set, slot)| Baseline { item, set, slot });
        let report = item_decision::report(
            self.item.as_deref(),
            baseline,
            mode,
            plan.and_then(|plan| plan.goal()),
            &window_text(self.price),
            self.full_release,
        )
        .replace('\n', "\r\n");
        if window_text(self.report) != report {
            label(self.report, &report);
        }
        unsafe {
            EnableWindow(
                self.price,
                i32::from(mode == Mode::Trade && self.item.is_some()),
            )
        };
    }

    pub(super) fn command(
        &mut self,
        id: u16,
        notification: u32,
    ) -> Option<io::Result<&'static str>> {
        match (id, notification) {
            (DECISION | DETAILS, BN_CLICKED) => {
                self.opened = id == DECISION;
                Some(Ok(""))
            }
            (MODE, CBN_SELCHANGE) => {
                let mode = if unsafe { SendMessageW(self.mode, CB_GETCURSEL, 0, 0) } == 1 {
                    Mode::Ssf
                } else {
                    Mode::Trade
                };
                let result = self
                    .plans
                    .change(self.path.as_deref(), &self.key, |plan| plan.mode = mode);
                self.populate();
                Some(result.map(|()| "Showing the wanted base for the selected play style."))
            }
            (SAVE, BN_CLICKED) => {
                let result = Goal::parse(&window_text(self.base), &window_text(self.level))
                    .and_then(|goal| {
                        let has_goal = goal.is_some();
                        self.plans
                            .change(self.path.as_deref(), &self.key, |plan| plan.set_goal(goal))?;
                        Ok(if has_goal {
                            "Wanted base saved for this league profile and play style."
                        } else {
                            "Wanted base cleared."
                        })
                    });
                Some(result)
            }
            (PRICE, EN_CHANGE) => Some(Ok("")),
            _ => None,
        }
    }
}
