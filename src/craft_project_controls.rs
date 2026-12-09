use std::path::Path;

use windows_sys::Win32::UI::Controls::EM_SETREADONLY;

use super::*;
use crate::{
    craft_project::{self as project, Book, Form, Outcome, QuoteSource, Quotes},
    currency_exchange,
};

pub(super) const PROJECTS: u16 = 900;
pub(super) const NEW: u16 = 901;
pub(super) const PLAN: u16 = 902;
pub(super) const REVIEW: u16 = 903;
pub(super) const TARGET: u16 = 904;
pub(super) const BASE: u16 = 905;
pub(super) const USE_INSPECTED: u16 = 907;
pub(super) const RECIPE: u16 = 908;
pub(super) const OWNED: u16 = 909;
pub(super) const MODE: u16 = 910;
pub(super) const LEAGUE: u16 = 911;
pub(super) const UNIT: u16 = 912;
pub(super) const CAP: u16 = 913;
pub(super) const BASE_PAID: u16 = 914;
pub(super) const SOURCES: u16 = 915;
pub(super) const OFFER: u16 = 916;
pub(super) const PRICE: u16 = 917;
pub(super) const CONVERTER: u16 = 918;
pub(super) const SAVE: u16 = 919;
pub(super) const OUTCOME: u16 = 920;
pub(super) const USED: u16 = 921;
pub(super) const PAID: u16 = 922;
pub(super) const RESULT: u16 = 923;
pub(super) const RECORD: u16 = 924;
pub(super) const UNDO: u16 = 925;
pub(super) const REPORT: u16 = 926;

pub(super) const FIELD_NAMES: &[(u16, &str)] = &[
    (PROJECTS, "Saved craft project"),
    (TARGET, "Craft project target"),
    (RECIPE, "Branching recipe, one step per line"),
    (
        OWNED,
        "Materials currently owned, one quantity and material per line",
    ),
    (MODE, "SSF or trade planning"),
    (LEAGUE, "Exact Path of Exile 2 league"),
    (UNIT, "Budget currency"),
    (CAP, "Total spend cap in the budget currency"),
    (BASE_PAID, "Actual paid for the base in the budget currency"),
    (SOURCES, "Source of material estimates"),
    (OFFER, "Comparable item or listing"),
    (PRICE, "Alternative asking price in the budget currency"),
    (OUTCOME, "Attempt outcome"),
    (USED, "Materials actually used in the attempt"),
    (PAID, "Actual paid for the attempt in the budget currency"),
    (REPORT, "Craft progress, budget and attempt history"),
];

pub(super) fn button_title(id: u16) -> Option<&'static str> {
    Some(match id {
        NEW => "New",
        PLAN => "Plan & Budget",
        REVIEW => "Record & Review",
        BASE => "Paste base",
        USE_INSPECTED => "Use inspected item",
        CONVERTER => "Currency Converter",
        SAVE => "Save project",
        RESULT => "Paste result",
        RECORD => "Record attempt",
        UNDO => "Undo last attempt",
        _ => return None,
    })
}

fn selection(combo: HWND) -> Option<usize> {
    usize::try_from(unsafe { SendMessageW(combo, CB_GETCURSEL, 0, 0) }).ok()
}

fn select(combo: HWND, index: Option<usize>) {
    unsafe { SendMessageW(combo, CB_SETCURSEL, index.unwrap_or(usize::MAX), 0) };
}

fn enabled(handle: HWND, yes: bool) {
    unsafe { EnableWindow(handle, i32::from(yes)) };
}

struct PlanControls {
    target: HWND,
    paste: HWND,
    inspect: HWND,
    recipe: HWND,
    owned: HWND,
    mode: HWND,
    league: HWND,
    unit: HWND,
    cap: HWND,
    base_paid: HWND,
    source: HWND,
    offer: HWND,
    price: HWND,
    converter: HWND,
    save: HWND,
}

impl PlanControls {
    fn pricing(&self) -> [HWND; 8] {
        [
            self.league,
            self.unit,
            self.cap,
            self.base_paid,
            self.source,
            self.offer,
            self.price,
            self.converter,
        ]
    }

    fn show(&self, visible: bool, inspected: bool) {
        let trade = selection(self.mode) == Some(1);
        for handle in [
            self.target,
            self.paste,
            self.inspect,
            self.recipe,
            self.owned,
            self.mode,
            self.save,
        ] {
            set_visible(handle, visible);
        }
        for handle in self.pricing() {
            set_visible(handle, visible && trade);
        }
        enabled(self.inspect, inspected);
    }
}

struct ReviewControls {
    paste: HWND,
    outcome: HWND,
    used: HWND,
    paid: HWND,
    record: HWND,
    undo: HWND,
    report: HWND,
}

pub(super) struct ProjectControls {
    window: HWND,
    root: Option<PathBuf>,
    path: Option<PathBuf>,
    book: Book,
    quotes: Quotes,
    quote_error: Option<String>,
    load_error: Option<String>,
    initialized: bool,
    index: Option<usize>,
    editing: bool,
    dirty: bool,
    base: Option<String>,
    after: Option<String>,
    sources: Vec<QuoteSource>,
    projects: HWND,
    new: HWND,
    plan_tab: HWND,
    review_tab: HWND,
    plan: PlanControls,
    review: ReviewControls,
    pub(super) status: String,
    _accessible_names: AccessibleNames,
}

impl ProjectControls {
    pub(super) fn new(window: HWND, root: Option<PathBuf>) -> io::Result<Self> {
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
        let edit = |id, bounds, flags| {
            control(
                window,
                w!("EDIT"),
                "",
                bounds,
                id,
                WS_TABSTOP | WS_BORDER | flags,
            )
        };
        let combo = |id, bounds| {
            control(
                window,
                w!("COMBOBOX"),
                "",
                bounds,
                id,
                WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
            )
        };
        let single = ES_AUTOHSCROLL as u32;
        let multi = WS_VSCROLL | (ES_MULTILINE | ES_AUTOVSCROLL) as u32;
        let path = root
            .as_deref()
            .map(|root| paired_file(root, "craft-projects"));
        let controls = Self {
            window,
            root: root
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_path_buf),
            path,
            book: Book::default(),
            quotes: Quotes::default(),
            quote_error: None,
            load_error: None,
            initialized: false,
            index: None,
            editing: true,
            dirty: false,
            base: None,
            after: None,
            sources: Vec::new(),
            projects: combo(PROJECTS, (222, 113, 244, 184))?,
            new: button(NEW, (474, 113, 63, 30))?,
            plan_tab: button(PLAN, (545, 113, 126, 30))?,
            review_tab: button(REVIEW, (679, 113, 138, 30))?,
            plan: PlanControls {
                target: edit(TARGET, (222, 179, 300, 27), single)?,
                paste: button(BASE, (222, 252, 112, 30))?,
                inspect: button(USE_INSPECTED, (342, 252, 158, 30))?,
                recipe: edit(RECIPE, (222, 363, 300, 81), multi)?,
                owned: edit(OWNED, (222, 501, 300, 69), multi)?,
                mode: combo(MODE, (539, 179, 278, 100))?,
                league: edit(LEAGUE, (539, 231, 278, 27), single)?,
                unit: edit(UNIT, (539, 283, 278, 27), single)?,
                cap: edit(CAP, (539, 335, 130, 27), single)?,
                base_paid: edit(BASE_PAID, (678, 335, 139, 27), single)?,
                source: combo(SOURCES, (539, 387, 278, 175))?,
                offer: edit(OFFER, (539, 439, 278, 27), single)?,
                price: edit(PRICE, (539, 491, 278, 27), single)?,
                converter: button(CONVERTER, (539, 524, 174, 24))?,
                save: button(SAVE, (680, 554, 137, 30))?,
            },
            review: ReviewControls {
                paste: button(RESULT, (222, 202, 122, 30))?,
                outcome: combo(OUTCOME, (355, 202, 130, 105))?,
                used: edit(USED, (496, 179, 321, 53), multi)?,
                paid: edit(PAID, (222, 257, 242, 27), single)?,
                record: button(RECORD, (493, 254, 157, 30))?,
                undo: button(UNDO, (660, 254, 157, 30))?,
                report: edit(REPORT, (222, 313, 595, 271), multi | ES_READONLY as u32)?,
            },
            status: String::new(),
            _accessible_names: AccessibleNames::attach(window, FIELD_NAMES),
        };
        for (handle, limit) in [
            (controls.plan.target, 120),
            (controls.plan.recipe, 6000),
            (controls.plan.owned, 2700),
            (controls.plan.league, 120),
            (controls.plan.unit, 120),
            (controls.plan.cap, 32),
            (controls.plan.base_paid, 32),
            (controls.plan.offer, 120),
            (controls.plan.price, 32),
            (controls.review.used, 2700),
            (controls.review.paid, 32),
            (controls.review.report, 1_000_000),
        ] {
            unsafe { SendMessageW(handle, EM_SETLIMITTEXT, limit, 0) };
        }
        combo_add(controls.plan.mode, "SSF · Materials only");
        combo_add(controls.plan.mode, "Trade · Track a currency budget");
        combo_add(controls.review.outcome, "Success");
        combo_add(controls.review.outcome, "Retry");
        Ok(controls)
    }

    pub(super) fn enter(&mut self) {
        (self.quotes, self.quote_error) = Quotes::load(self.root.as_deref());
        if !self.initialized {
            self.initialized = true;
            match Book::load(self.path.as_deref()) {
                Ok(book) => {
                    self.index = book.active.filter(|&index| index < book.projects.len());
                    self.editing = self.index.is_none();
                    self.book = book;
                }
                Err(error) => {
                    self.load_error = Some(format!("Could not load the saved ledger. {error}"))
                }
            }
            self.reload_index();
            self.load_selection();
        } else {
            self.fill_quote_sources(self.selected_source());
            self.render();
        }
    }

    pub(super) fn first(&self) -> HWND {
        self.projects
    }

    pub(super) fn tab_selected(&self, id: u16) -> bool {
        (id == PLAN && self.editing) || (id == REVIEW && !self.editing)
    }

    fn selected(&self) -> Option<&project::Project> {
        self.index.and_then(|index| self.book.projects.get(index))
    }

    fn selected_source(&self) -> QuoteSource {
        selection(self.plan.source)
            .and_then(|index| self.sources.get(index).copied())
            .unwrap_or_default()
    }

    fn fill_quote_sources(&mut self, selected: QuoteSource) {
        self.sources = std::iter::once(QuoteSource::Manual)
            .chain(self.quotes.hours().map(QuoteSource::Exchange))
            .collect();
        if !self.sources.contains(&selected) {
            self.sources.push(selected);
        }
        unsafe { SendMessageW(self.plan.source, CB_RESETCONTENT, 0, 0) };
        for source in &self.sources {
            let caption = match *source {
                QuoteSource::Manual => "Saved manual quotes".into(),
                QuoteSource::Exchange(hour) => format!("GGG · {}", currency_exchange::utc(hour)),
            };
            combo_add(self.plan.source, &caption);
        }
        select(
            self.plan.source,
            self.sources.iter().position(|source| *source == selected),
        );
    }

    fn reload_index(&self) {
        unsafe { SendMessageW(self.projects, CB_RESETCONTENT, 0, 0) };
        combo_add(self.projects, "New craft project");
        for project in &self.book.projects {
            combo_add(self.projects, project.title());
        }
        select(self.projects, Some(self.index.map_or(0, |index| index + 1)));
    }

    fn load_selection(&mut self) {
        let form = self
            .selected()
            .map(|project| project.plan.form())
            .unwrap_or(Form {
                unit: "Exalted Orb".into(),
                ..Form::default()
            });
        self.base = (!form.base.is_empty()).then_some(form.base);
        for (handle, value) in [
            (self.plan.target, form.target),
            (self.plan.recipe, form.recipe),
            (self.plan.owned, form.owned),
            (self.plan.league, form.league),
            (self.plan.unit, form.unit),
            (self.plan.cap, form.cap),
            (self.plan.base_paid, form.base_paid),
            (self.plan.offer, form.offer),
            (self.plan.price, form.price),
        ] {
            label(handle, &value.replace('\n', "\r\n"));
        }
        select(self.plan.mode, Some(usize::from(form.trade)));
        self.fill_quote_sources(form.source);
        self.dirty = false;
        self.reset_attempt();
        self.render();
    }

    fn reset_attempt(&mut self) {
        self.after = None;
        let inputs = self
            .selected()
            .map(project::Project::default_inputs)
            .unwrap_or_default();
        let inputs = if inputs.is_empty() {
            "-".into()
        } else {
            inputs.replace('\n', "\r\n")
        };
        label(self.review.used, &inputs);
        label(self.review.paid, "");
        select(self.review.outcome, Some(0));
    }

    fn form(&self) -> Form {
        Form {
            target: window_text(self.plan.target),
            base: self.base.clone().unwrap_or_default(),
            recipe: window_text(self.plan.recipe),
            owned: window_text(self.plan.owned),
            trade: selection(self.plan.mode) == Some(1),
            league: window_text(self.plan.league),
            unit: window_text(self.plan.unit),
            cap: window_text(self.plan.cap),
            base_paid: window_text(self.plan.base_paid),
            offer: window_text(self.plan.offer),
            price: window_text(self.plan.price),
            source: self.selected_source(),
        }
    }

    fn render(&self) {
        let selected = self.selected();
        let allowed = self.path.is_some() && self.load_error.is_none();
        let has_history = selected.is_some_and(project::Project::has_attempts);
        enabled(self.plan.save, allowed);
        enabled(self.review_tab, selected.is_some());
        enabled(self.plan.paste, !has_history);
        enabled(self.plan.mode, !has_history);
        for field in [self.plan.recipe, self.plan.league, self.plan.unit] {
            unsafe { SendMessageW(field, EM_SETREADONLY, usize::from(has_history), 0) };
        }
        let active = selected.is_some_and(project::Project::active);
        for handle in [
            self.review.paste,
            self.review.outcome,
            self.review.used,
            self.review.paid,
        ] {
            enabled(handle, active && allowed);
        }
        enabled(
            self.review.record,
            active && allowed && self.after.is_some(),
        );
        enabled(self.review.undo, has_history && allowed);
        if !self.editing {
            let mut report = selected
                .map(|project| project.report(&self.quotes))
                .unwrap_or_default();
            if let Some(error) = &self.quote_error {
                report = format!("{error}\n\n{report}");
            }
            label(self.review.report, &report.replace('\n', "\r\n"));
        }
    }

    pub(super) fn show(&self, active: bool, inspected: bool) {
        for handle in [self.projects, self.new, self.plan_tab, self.review_tab] {
            set_visible(handle, active);
        }
        let history = self.selected().is_some_and(project::Project::has_attempts);
        self.plan
            .show(active && self.editing, inspected && !history);
        for handle in [
            self.review.paste,
            self.review.outcome,
            self.review.used,
            self.review.record,
            self.review.undo,
            self.review.report,
        ] {
            set_visible(handle, active && !self.editing);
        }
        let trade = self
            .selected()
            .is_some_and(|project| project.plan.is_trade());
        set_visible(self.review.paid, active && !self.editing && trade);
    }

    pub(super) fn paint(&self, dc: HDC) {
        let caption = |text: &str, x, y, right| {
            draw_text(
                dc,
                box_at(x, y, right, y + 19),
                text,
                BODY,
                14,
                Font::Label,
                DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        };
        let hint = |text: &str, x, y, right| {
            draw_text(
                dc,
                box_at(x, y, right, y + 43),
                text,
                MUTED,
                13,
                Font::Body,
                DT_WORDBREAK,
            );
        };
        if self.editing {
            caption("Target or project name", 222, 157, 522);
            caption("Starting item", 222, 210, 522);
            caption(
                &self
                    .base
                    .as_deref()
                    .map(project::item_name)
                    .unwrap_or_else(|| "Copy a base in PoE 2, then paste it here.".into()),
                222,
                230,
                522,
            );
            caption("Recipe · One step per line", 222, 294, 522);
            hint(
                "Action | materials | success | retry\nAdd affix | 1 Exalted Orb | Done | 1",
                222,
                315,
                522,
            );
            caption("Materials currently owned", 222, 456, 522);
            hint("Enter one quantity and material per line.", 222, 477, 522);
            caption("Planning mode", 539, 157, 817);
            if selection(self.plan.mode) == Some(1) {
                caption("Exact PoE 2 league", 539, 210, 817);
                caption("Budget currency", 539, 262, 817);
                caption("Total spend cap", 539, 314, 669);
                caption("Base paid", 678, 314, 817);
                caption("Source for material estimates", 539, 366, 817);
                caption("Buy alternative · Optional", 539, 418, 817);
                caption("Asking price in budget currency", 539, 470, 817);
            } else {
                hint(
                    "Compare material quantities and keep a history of the item after each attempt.",
                    539,
                    220,
                    817,
                );
                hint(
                    "Recipe branches use step numbers or Done. Separate multiple materials with commas. Use - for no materials.",
                    539,
                    288,
                    817,
                );
            }
        } else {
            let result = if self.selected().is_some_and(project::Project::active) {
                self.after
                    .as_deref()
                    .map(project::item_name)
                    .unwrap_or_else(|| "Copy the item after your attempt.".into())
            } else {
                "Recipe complete".into()
            };
            caption(&result, 222, 157, 486);
            caption("Outcome", 355, 180, 486);
            caption("Materials used · Change if needed", 496, 157, 817);
            if let Some(unit) = self
                .selected()
                .and_then(|project| project.plan.budget_unit())
            {
                caption(&format!("Actual paid · {unit}"), 222, 237, 487);
            }
            caption("Progress, budget and attempt history", 222, 291, 817);
        }
    }

    pub(super) fn footer(&self) -> String {
        if let Some(error) = &self.load_error {
            return error.clone();
        }
        if self.path.is_none() {
            return "Open a campaign profile to save craft projects.".into();
        }
        if !self.status.is_empty() {
            return self.status.clone();
        }
        if self.editing {
            "Save changes before recording attempts. Use 0 for a free base and leave the price blank if unknown.".into()
        } else if self
            .selected()
            .is_some_and(|project| project.plan.is_trade())
        {
            "Enter 0 if you paid nothing or leave it blank if unknown. Use - for no materials."
                .into()
        } else {
            "Record what you consumed. Use - for an attempt that used no materials.".into()
        }
    }

    pub(super) fn paste_item(
        &mut self,
        is_result: bool,
        read: impl FnOnce() -> Option<String>,
    ) -> io::Result<()> {
        if is_result {
            self.after = None;
        }
        let raw = read().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Copy a single item in PoE 2 first.",
            )
        })?;
        let snapshot = project::item(&raw)?;
        if is_result {
            self.after = Some(snapshot.raw().into());
        } else {
            if self.selected().is_some_and(project::Project::has_attempts) {
                return Err(io::Error::other(
                    "The starting item is fixed after an attempt. Start another project to use this base.",
                ));
            }
            self.base = Some(snapshot.raw().into());
            self.dirty = true;
        }
        Ok(())
    }

    pub(super) fn command(
        &mut self,
        id: u16,
        notification: u32,
        inspected: Option<Arc<ItemSnapshot>>,
    ) -> Option<()> {
        match (id, notification) {
            (PROJECTS, CBN_SELCHANGE) => {
                let index = selection(self.projects).and_then(|index| index.checked_sub(1));
                if index != self.index && !self.open_project(index) {
                    select(self.projects, Some(self.index.map_or(0, |index| index + 1)));
                }
                return Some(());
            }
            (MODE | SOURCES, CBN_SELCHANGE)
            | (
                TARGET | RECIPE | OWNED | LEAGUE | UNIT | CAP | BASE_PAID | OFFER | PRICE,
                EN_CHANGE,
            ) => {
                self.dirty = true;
                self.status = "Unsaved changes. Choose Save project to apply them.".into();
                return Some(());
            }
            _ => {}
        }
        if notification != BN_CLICKED {
            return None;
        }
        let result = match id {
            NEW => {
                self.open_project(None);
                return Some(());
            }
            PLAN => {
                self.editing = true;
                self.status.clear();
                self.render();
                return Some(());
            }
            REVIEW => {
                if self.dirty {
                    self.status =
                        "Save the plan before reviewing its budget or recording an attempt.".into();
                } else if self.index.is_some() {
                    self.editing = false;
                    self.status.clear();
                    self.render();
                }
                return Some(());
            }
            BASE | RESULT | USE_INSPECTED => {
                let window = self.window;
                self.paste_item(id == RESULT, || {
                    if id == USE_INSPECTED {
                        return inspected.map(|item| item.raw().into());
                    }
                    ItemClipboard::open(window)?.unicode_text()
                })
                .map(|()| {
                    if id == RESULT {
                        "Result copied. Confirm the outcome and actual materials, then record it."
                    } else {
                        "Starting item ready. Save the project to keep it."
                    }
                })
            }
            SAVE => {
                let form = self.form();
                self.book
                    .save(self.path.as_deref(), self.index, form)
                    .map(|index| {
                        self.index = Some(index);
                        self.editing = false;
                        self.reload_index();
                        self.load_selection();
                        unsafe { SetFocus(self.review_tab) };
                        "Project saved. Use Record & Review after each in-game attempt."
                    })
            }
            RECORD => {
                let index = self.index?;
                let Some(after) = self.after.as_deref() else {
                    return Some(());
                };
                let outcome = if selection(self.review.outcome) == Some(1) {
                    Outcome::Retry
                } else {
                    Outcome::Success
                };
                self.book
                    .record(
                        self.path.as_deref(),
                        index,
                        after,
                        &window_text(self.review.used),
                        &window_text(self.review.paid),
                        outcome,
                        &self.quotes,
                    )
                    .map(|()| {
                        self.reset_attempt();
                        unsafe { SetFocus(self.review.report) };
                        "Attempt saved. Copy a fresh result before recording another."
                    })
            }
            UNDO => {
                let index = self.index?;
                if !self.confirm("Remove the most recent attempt? Its recorded costs and materials will be removed, and the previous item and step will be restored.") {
                    return Some(());
                }
                self.book.undo(self.path.as_deref(), index).map(|()| {
                    self.reset_attempt();
                    unsafe { SetFocus(self.review.report) };
                    "Last attempt removed. You can now record the corrected attempt."
                })
            }
            _ => return None,
        };
        self.status = match result {
            Ok(message) => message.into(),
            Err(error) => error.to_string(),
        };
        self.render();
        Some(())
    }

    fn open_project(&mut self, index: Option<usize>) -> bool {
        if (self.dirty || self.after.is_some())
            && !self.confirm("Switch projects and discard this unsaved draft?")
        {
            return false;
        }
        self.index = index;
        self.editing = index.is_none();
        self.status.clear();
        self.reload_index();
        self.load_selection();
        true
    }

    pub(super) fn confirm_close(&self) -> bool {
        (!self.dirty && self.after.is_none())
            || self.confirm("Close Settings and discard the unsaved Craft Projects draft?")
    }

    fn confirm(&self, message: &str) -> bool {
        (unsafe {
            MessageBoxW(
                self.window,
                wide(message).as_ptr(),
                w!("Craft Projects"),
                MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
            )
        }) == IDYES
    }
}
