use std::collections::BTreeSet;

use super::*;
use crate::{
    craft_check::{ResultText as CraftResult, SAMPLE as CRAFT_SAMPLE, Settings as CraftSettings},
    smart_rolling::{self, Catalog, Entry, Field, Selection},
};

const BUILD_REGEX: u16 = 400;
pub(super) const ADVANCED_REGEX: u16 = 401;
pub(super) const FIND_ENTRY: u16 = 402;
pub(super) const CATEGORY: u16 = 403;
pub(super) const ITEM_CLASS: u16 = 404;
pub(super) const CATALOG_LIST: u16 = 405;
pub(super) const SELECTED_LIST: u16 = 406;
pub(super) const TOGGLE_ENTRY: u16 = 407;
const REMOVE_ENTRY: u16 = 408;
const MATCH_ALL: u16 = 409;
pub(super) const MINIMUM_ROLL: u16 = 410;
const CUSTOM_LINE: u16 = 411;
const ADD_CUSTOM: u16 = 412;
pub(super) const PASTE_PREVIEW: u16 = 413;
pub(super) const COPY_SEARCH: u16 = 414;
pub(super) const BUDGET: u16 = 415;
const CATALOG_SOURCE: u16 = 416;
const CUSTOM_FIELD: u16 = 417;
const GAME_DESTINATION: u16 = 418;
pub(super) const ADVANCED_RESULT: u16 = 419;
const PREVIEW_BANNER: u16 = 420;
const CUSTOM_FIELDS: [(&str, Field); 5] = [
    ("Tooltip line", Field::Tooltip),
    ("Unique name", Field::Unique),
    ("Base type", Field::Base),
    ("Mod line", Field::Modifier),
    ("Item property", Field::Property),
];

pub(super) struct CraftControls {
    pub(super) name: HWND,
    review: HWND,
    advanced_result: HWND,
    advanced_result_title: HWND,
    advanced: bool,
    pattern: HWND,
    enabled: HWND,
    confetti: HWND,
    sample: HWND,
    banner: HWND,
    paste: HWND,
    save: HWND,
    builder_tab: HWND,
    advanced_tab: HWND,
    search: HWND,
    category: HWND,
    class: HWND,
    entries: HWND,
    selected: HWND,
    toggle: HWND,
    remove: HWND,
    all: HWND,
    minimum: HWND,
    custom: HWND,
    custom_field: HWND,
    add_custom: HWND,
    copy_search: HWND,
    game_destination: HWND,
    budget: HWND,
    source: HWND,
    catalog: Result<Catalog, io::Error>,
    categories: Vec<String>,
    classes: Vec<String>,
    rows: Vec<usize>,
    selection: Selection,
    preview: Option<(Arc<ItemSnapshot>, &'static str)>,
}

impl CraftControls {
    pub(super) fn new(window: HWND) -> io::Result<Self> {
        let edit = |id, bounds| {
            control(
                window,
                w!("EDIT"),
                "",
                bounds,
                id,
                WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
            )
        };
        let button = |id, title, bounds| {
            control(
                window,
                w!("BUTTON"),
                title,
                bounds,
                id,
                WS_TABSTOP | BS_OWNERDRAW as u32,
            )
        };
        let checkbox = |id, title, bounds| {
            control(
                window,
                w!("BUTTON"),
                title,
                bounds,
                id,
                WS_TABSTOP | BS_AUTOCHECKBOX as u32,
            )
        };
        let list = |id, bounds| {
            control(
                window,
                w!("LISTBOX"),
                "",
                bounds,
                id,
                WS_TABSTOP | WS_BORDER | WS_VSCROLL | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32,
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
        let text = |id, bounds| control(window, w!("STATIC"), "", bounds, id, 0);
        let name = edit(CRAFT_NAME, (222, 174, 280, 27))?;
        let pattern = edit(CRAFT_REGEX, (222, 248, 595, 27))?;
        let enabled = checkbox(CRAFT_ENABLE, "Enable in-game hotkeys", (524, 159, 293, 24))?;
        let confetti = checkbox(
            CRAFT_CONFETTI,
            "Play confetti on a match",
            (524, 183, 293, 24),
        )?;
        let search = edit(FIND_ENTRY, (276, 236, 196, 26))?;
        let custom = edit(CUSTOM_LINE, (368, 446, 285, 26))?;
        let minimum = edit(MINIMUM_ROLL, (728, 412, 89, 26))?;
        let report = |id, bounds| {
            control(
                window,
                w!("EDIT"),
                "",
                bounds,
                id,
                WS_TABSTOP
                    | WS_BORDER
                    | WS_VSCROLL
                    | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
            )
        };
        let review = report(CRAFT_REVIEW, (222, 541, 595, 58))?;
        let advanced_result = report(ADVANCED_RESULT, (222, 333, 595, 138))?;
        let advanced_result_title = control(
            window,
            w!("STATIC"),
            "Preview result",
            (222, 311, 595, 20),
            0,
            0,
        )?;
        for (field, limit) in [
            (name, 48),
            (pattern, smart_rolling::OVERLAY_LIMIT),
            (search, smart_rolling::ENTRY_LIMIT),
            (custom, smart_rolling::ENTRY_LIMIT),
            (minimum, 24),
        ] {
            unsafe { SendMessageW(field, EM_SETLIMITTEXT, limit, 0) };
        }
        let mut controls = Self {
            name,
            pattern,
            enabled,
            confetti,
            search,
            custom,
            minimum,
            review,
            advanced_result,
            advanced_result_title,
            advanced: false,
            builder_tab: button(BUILD_REGEX, "Build regex", (222, 114, 141, 32))?,
            advanced_tab: button(ADVANCED_REGEX, "Advanced regex", (372, 114, 158, 32))?,
            sample: button(CRAFT_PREVIEW, "Preview sample", (222, 507, 137, 31))?,
            banner: button(PREVIEW_BANNER, "Preview Check banner", (636, 40, 181, 30))?,
            paste: button(PASTE_PREVIEW, "Preview clipboard", (366, 507, 140, 31))?,
            copy_search: button(COPY_SEARCH, "Copy game search", (513, 507, 151, 31))?,
            save: button(CRAFT_SAVE, "Save target", (671, 507, 146, 31))?,
            custom_field: combo(CUSTOM_FIELD, (222, 446, 137, 180))?,
            category: combo(CATEGORY, (481, 236, 160, 220))?,
            class: combo(ITEM_CLASS, (650, 236, 167, 220))?,
            entries: list(CATALOG_LIST, (222, 284, 294, 121))?,
            selected: list(SELECTED_LIST, (524, 284, 293, 121))?,
            toggle: button(TOGGLE_ENTRY, "Add / remove entry", (222, 412, 158, 26))?,
            remove: button(REMOVE_ENTRY, "Remove", (524, 412, 82, 26))?,
            all: checkbox(MATCH_ALL, "Match all", (390, 412, 126, 26))?,
            add_custom: button(ADD_CUSTOM, "Add exact line", (662, 446, 155, 26))?,
            game_destination: combo(GAME_DESTINATION, (638, 475, 179, 95))?,
            budget: text(BUDGET, (222, 481, 409, 25))?,
            source: text(CATALOG_SOURCE, (222, 211, 595, 23))?,
            catalog: Catalog::bundled(),
            categories: Vec::new(),
            classes: Vec::new(),
            rows: Vec::new(),
            selection: Selection::default(),
            preview: None,
        };
        controls.set_filters();
        combo_add(controls.game_destination, "Stash search (250)");
        combo_add(controls.game_destination, "Compatibility (50)");
        unsafe { SendMessageW(controls.game_destination, CB_SETCURSEL, 0, 0) };
        for (title, _) in CUSTOM_FIELDS {
            combo_add(controls.custom_field, title);
        }
        unsafe { SendMessageW(controls.custom_field, CB_SETCURSEL, 0, 0) };
        for (handle, hint) in [
            (controls.search, "Search mods, items, or properties"),
            (controls.custom, "Paste or type one exact tooltip line"),
        ] {
            let hint = wide(hint);
            unsafe {
                SendMessageW(handle, EM_SETCUEBANNER, 1, hint.as_ptr() as LPARAM);
            }
        }
        for handle in [
            controls.builder_tab,
            controls.advanced_tab,
            controls.name,
            controls.enabled,
            controls.confetti,
            controls.pattern,
            controls.advanced_result,
            controls.search,
            controls.category,
            controls.class,
            controls.entries,
            controls.selected,
            controls.toggle,
            controls.all,
            controls.remove,
            controls.minimum,
            controls.custom_field,
            controls.custom,
            controls.add_custom,
            controls.game_destination,
            controls.sample,
            controls.paste,
            controls.copy_search,
            controls.save,
            controls.review,
            controls.banner,
        ] {
            unsafe {
                SetWindowPos(
                    handle,
                    HWND_BOTTOM,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
                );
            }
        }
        Ok(controls)
    }

    fn set_filters(&mut self) {
        let Ok(catalog) = &self.catalog else {
            return;
        };
        for (field, empty, options) in [
            (self.category, "All categories", &mut self.categories),
            (self.class, "All item classes", &mut self.classes),
        ] {
            let values = catalog
                .entries
                .iter()
                .map(|entry| {
                    if field == self.class {
                        &entry.class
                    } else {
                        &entry.category
                    }
                })
                .filter(|value| !value.is_empty())
                .cloned()
                .collect::<BTreeSet<_>>();
            options.extend(values);
            combo_add(field, empty);
            for option in options {
                combo_add(field, option);
            }
            unsafe { SendMessageW(field, CB_SETCURSEL, 0, 0) };
        }
    }

    pub(super) fn show(&self, visible: bool) {
        for handle in [
            self.name,
            self.enabled,
            self.confetti,
            self.sample,
            self.banner,
            self.paste,
            self.save,
            self.builder_tab,
            self.advanced_tab,
            self.budget,
        ] {
            set_visible(handle, visible);
        }
        set_visible(self.pattern, visible && self.advanced);
        set_visible(self.advanced_result, visible && self.advanced);
        set_visible(self.advanced_result_title, visible && self.advanced);
        set_visible(self.review, visible && !self.advanced);
        for handle in [
            self.search,
            self.category,
            self.class,
            self.entries,
            self.selected,
            self.toggle,
            self.remove,
            self.all,
            self.minimum,
            self.custom,
            self.add_custom,
            self.copy_search,
            self.source,
            self.custom_field,
            self.game_destination,
        ] {
            set_visible(handle, visible && !self.advanced);
        }
    }

    pub(super) fn values(&self) -> CraftSettings {
        CraftSettings {
            name: window_text(self.name),
            pattern: if self.advanced {
                window_text(self.pattern)
            } else {
                String::new()
            },
            enabled: checked(self.enabled),
            confetti: checked(self.confetti),
            selection: (!self.advanced).then(|| self.selection.clone()),
        }
    }

    pub(super) fn read(&mut self, path: Option<&std::path::Path>) {
        let saved = path.map(CraftSettings::load).transpose();
        let error = saved
            .as_ref()
            .err()
            .map(|error| format!("Could not read Smart Rolling settings. {error}"));
        let settings = saved.ok().flatten().unwrap_or_default();
        self.advanced = settings.selection.is_none() && !settings.pattern.is_empty();
        self.selection = settings.selection.unwrap_or_default();
        self.preview = None;
        label(self.name, &settings.name);
        label(self.pattern, &settings.pattern);
        label(self.search, "");
        label(self.custom, "");
        unsafe {
            SendMessageW(self.category, CB_SETCURSEL, 0, 0);
            SendMessageW(self.custom_field, CB_SETCURSEL, 0, 0);
            SendMessageW(self.class, CB_SETCURSEL, 0, 0);
            SendMessageW(self.enabled, BM_SETCHECK, usize::from(settings.enabled), 0);
            SendMessageW(
                self.confetti,
                BM_SETCHECK,
                usize::from(settings.confetti),
                0,
            );
            SendMessageW(self.all, BM_SETCHECK, usize::from(self.selection.all), 0);
            EnableWindow(self.enabled, i32::from(path.is_some()));
            EnableWindow(self.save, i32::from(path.is_some()));
        }
        self.render_list(None, Some(0));
        self.update_output();
        if let Some(error) = error {
            self.show_review(&error);
        }
    }

    pub(super) fn is_advanced(&self) -> bool {
        self.advanced
    }

    pub(super) fn button_title(&self, id: u16) -> Option<(&'static str, bool)> {
        Some(match id {
            BUILD_REGEX => ("Build regex", !self.advanced),
            ADVANCED_REGEX => ("Advanced regex", self.advanced),
            PREVIEW_BANNER => ("Preview Check banner", false),
            TOGGLE_ENTRY => ("Add / remove entry", false),
            REMOVE_ENTRY => ("Remove", false),
            ADD_CUSTOM => ("Add exact line", false),
            PASTE_PREVIEW => ("Preview clipboard", false),
            COPY_SEARCH => ("Copy game search", false),
            _ => return None,
        })
    }

    pub(super) fn list_action(&self, handle: HWND) -> Option<u16> {
        if handle == self.entries {
            Some(TOGGLE_ENTRY)
        } else if handle == self.selected {
            Some(REMOVE_ENTRY)
        } else {
            None
        }
    }

    pub(super) fn command(
        &mut self,
        window: HWND,
        id: u16,
        notification: u32,
        path: Option<&std::path::Path>,
    ) -> Option<()> {
        match (id, notification) {
            (BUILD_REGEX | ADVANCED_REGEX, BN_CLICKED) => {
                self.advanced = id == ADVANCED_REGEX;
                self.show(true);
                unsafe { InvalidateRect(window, null(), 0) };
            }
            (FIND_ENTRY, EN_CHANGE) | (CATEGORY | ITEM_CLASS, CBN_SELCHANGE) => {
                self.render_catalog(None);
                return Some(());
            }
            (CATALOG_LIST, LBN_SELCHANGE) => {
                unsafe {
                    EnableWindow(self.toggle, i32::from(self.catalog_index().is_some()));
                    InvalidateRect(self.toggle, null(), 0);
                }
                return Some(());
            }
            (SELECTED_LIST, LBN_SELCHANGE) => {
                self.render_minimum();
                return Some(());
            }
            (CATALOG_LIST, LBN_DBLCLK) | (TOGGLE_ENTRY, BN_CLICKED) => {
                let index = self.catalog_index()?;
                let entry = self.catalog.as_ref().ok()?.entries.get(index)?.clone();
                if let Err(error) = self.selection.toggle(entry.clone()) {
                    self.show_review(&error.to_string());
                    return Some(());
                }
                let selected = self
                    .selection
                    .picks
                    .iter()
                    .position(|pick| pick.entry == entry);
                self.render_list(Some(index), selected.or_else(|| list_index(self.selected)));
            }
            (SELECTED_LIST, LBN_DBLCLK) | (REMOVE_ENTRY, BN_CLICKED) => {
                let index = list_index(self.selected)?;
                if index >= self.selection.picks.len() {
                    return None;
                }
                self.selection.picks.remove(index);
                self.render_list(self.catalog_index(), Some(index));
            }
            (MATCH_ALL, BN_CLICKED) => self.selection.all = checked(self.all),
            (MINIMUM_ROLL, EN_CHANGE) => {
                if let Some(pick) =
                    list_index(self.selected).and_then(|index| self.selection.picks.get_mut(index))
                    && pick.entry.supports_minimum()
                {
                    pick.minimum = window_text(self.minimum);
                }
            }
            (CRAFT_REGEX, EN_CHANGE) | (GAME_DESTINATION, CBN_SELCHANGE) => {}
            (ADD_CUSTOM, BN_CLICKED) => {
                let index = unsafe { SendMessageW(self.custom_field, CB_GETCURSEL, 0, 0) };
                let field = CUSTOM_FIELDS.get(index as usize)?.1;
                let entry = match Entry::custom(field, &window_text(self.custom)) {
                    Ok(entry) => entry,
                    Err(error) => {
                        self.show_review(&error.to_string());
                        return Some(());
                    }
                };
                if let Err(error) = self.selection.add(entry.clone()) {
                    self.show_review(&error.to_string());
                    return Some(());
                }
                label(self.custom, "");
                let index = self
                    .selection
                    .picks
                    .iter()
                    .position(|pick| pick.entry == entry);
                self.render_list(self.catalog_index(), index);
            }
            (CRAFT_PREVIEW | PASTE_PREVIEW, BN_CLICKED) => {
                let text = if id == CRAFT_PREVIEW {
                    Some(CRAFT_SAMPLE.to_owned())
                } else {
                    ItemClipboard::open(window).and_then(|clipboard| clipboard.unicode_text())
                };
                let Some(text) = text else {
                    self.show_review("Copy one item in the English PoE 2 client, then try again.");
                    return Some(());
                };
                match ItemSnapshot::parse(&text) {
                    Ok(item) => {
                        self.preview = Some((
                            Arc::new(item),
                            if id == CRAFT_PREVIEW {
                                "Sample"
                            } else {
                                "Clipboard item"
                            },
                        ))
                    }
                    Err(error) => {
                        self.show_review(&error.to_string());
                        return Some(());
                    }
                }
            }
            (PREVIEW_BANNER, BN_CLICKED) => {
                let result = self.preview_banner(window);
                if let Err(error) = result {
                    self.show_review(&error);
                }
                return Some(());
            }
            (COPY_SEARCH, BN_CLICKED) if !self.advanced => {
                if let Ok(search) = self.selection.game_search()
                    && smart_rolling::game_size(&search) <= self.game_limit()
                {
                    let result = ItemClipboard::copy_unicode(window, &search);
                    self.show_review(&match result {
                        Ok(()) => {
                            format!("Copied. Paste into the selected PoE 2 search box.\r\n{search}")
                        }
                        Err(error) => format!("Could not copy the game search. {error}"),
                    });
                }
                return Some(());
            }
            (CRAFT_SAVE, BN_CLICKED) => {
                let path = path?;
                let draft = self.values();
                let status = match draft.save(path) {
                    Ok(()) => {
                        crate::craft_window::settings_changed();
                        if draft.enabled {
                            "Target saved. Hotkeys enabled in the game.".into()
                        } else {
                            "Target saved. In-game hotkeys are off.".into()
                        }
                    }
                    Err(error) => format!("Could not save the target. {error}"),
                };
                self.show_review(&status);
                return Some(());
            }
            _ => return None,
        }
        self.update_output();
        Some(())
    }

    pub(super) fn preview_inspected(&mut self, item: Arc<ItemSnapshot>) {
        self.preview = Some((item, "Inspected item"));
        self.update_output();
    }

    pub(super) fn clear_preview(&mut self) {
        self.preview = None;
        self.show_review("");
    }

    fn show_review(&self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        for control in [self.review, self.advanced_result] {
            label(control, &text);
        }
    }

    fn preview_banner(&self, window: HWND) -> Result<(), String> {
        let mut draft = self.values();
        if draft.name.trim().is_empty() {
            draft.name = "Draft target".into();
        }
        let target = draft.target().map_err(|error| {
            format!("Set a valid crafting target, then preview the banner again. {error}")
        })?;
        let sample;
        let (item, source) = if let Some((item, source)) = &self.preview {
            (item.as_ref(), *source)
        } else {
            sample = ItemSnapshot::parse(CRAFT_SAMPLE).map_err(|error| error.to_string())?;
            (&sample, "Sample")
        };
        let context = format!("{source} · {}", target.name);
        let result = target.inspect_item(item);
        let verdict = match &result {
            CraftResult::Miss => "No match.".into(),
            CraftResult::Match(text) => format!("Matched {text}"),
        };
        crate::craft_window::preview(window, context.clone(), result, draft.confetti)
            .map_err(|error| format!("Could not show the Check banner. {error}"))?;
        self.show_review(&format!(
            "{context}\r\n{verdict}\r\nBanner closes after five seconds."
        ));
        Ok(())
    }

    fn render_list(&mut self, catalog_index: Option<usize>, selected: Option<usize>) {
        self.render_catalog(catalog_index);
        unsafe { SendMessageW(self.selected, LB_RESETCONTENT, 0, 0) };
        for pick in &self.selection.picks {
            list_add(self.selected, &pick.entry.name);
        }
        if let Some(index) = selected.and_then(|index| {
            self.selection
                .picks
                .len()
                .checked_sub(1)
                .map(|last| index.min(last))
        }) {
            unsafe { SendMessageW(self.selected, LB_SETCURSEL, index, 0) };
        }
        self.render_minimum();
    }

    fn render_catalog(&mut self, focus: Option<usize>) {
        self.rows.clear();
        unsafe { SendMessageW(self.entries, LB_RESETCONTENT, 0, 0) };
        let Ok(catalog) = &self.catalog else {
            label(
                self.source,
                "Catalog unavailable. You can still add an exact line or use Advanced regex.",
            );
            unsafe { EnableWindow(self.toggle, 0) };
            return;
        };
        label(
            self.source,
            &format!(
                "{} · {} · {}",
                catalog.version, catalog.source, catalog.coverage
            ),
        );
        let category = combo_index(self.category).and_then(|index| self.categories.get(index));
        let class = combo_index(self.class).and_then(|index| self.classes.get(index));
        let search = window_text(self.search).to_lowercase();
        for (index, entry) in catalog.entries.iter().enumerate() {
            if category.is_some_and(|category| entry.category != *category)
                || class.is_some_and(|class| !entry.class.is_empty() && entry.class != *class)
                || !search.split_whitespace().all(|part| {
                    [&entry.name, &entry.template, &entry.category, &entry.class]
                        .iter()
                        .any(|field| field.to_lowercase().contains(part))
                })
            {
                continue;
            }
            let picked = self.selection.picks.iter().any(|pick| pick.entry == *entry);
            list_add(
                self.entries,
                &format!("{} {}", if picked { "☑" } else { "☐" }, entry.name),
            );
            let row = self.rows.len();
            self.rows.push(index);
            if focus == Some(index) {
                unsafe { SendMessageW(self.entries, LB_SETCURSEL, row, 0) };
            }
        }
        unsafe {
            EnableWindow(self.toggle, i32::from(self.catalog_index().is_some()));
            InvalidateRect(self.toggle, null(), 0);
        }
    }

    fn render_minimum(&self) {
        let pick = list_index(self.selected).and_then(|index| self.selection.picks.get(index));
        label(self.minimum, pick.map_or("", |pick| pick.minimum.as_str()));
        unsafe {
            EnableWindow(self.remove, i32::from(pick.is_some()));
            InvalidateRect(self.remove, null(), 0);
            EnableWindow(
                self.minimum,
                i32::from(pick.is_some_and(|pick| pick.entry.supports_minimum())),
            );
        }
    }

    fn catalog_index(&self) -> Option<usize> {
        self.rows.get(list_index(self.entries)?).copied()
    }

    fn game_limit(&self) -> usize {
        if unsafe { SendMessageW(self.game_destination, CB_GETCURSEL, 0, 0) } == 0 {
            smart_rolling::STASH_GAME_LIMIT
        } else {
            smart_rolling::COMPAT_GAME_LIMIT
        }
    }

    fn update_output(&self) {
        let output = if self.advanced {
            label(
                self.budget,
                &format!(
                    "Overlay  {}/{} UTF-8 bytes",
                    window_text(self.pattern).len(),
                    smart_rolling::OVERLAY_LIMIT
                ),
            );
            String::new()
        } else {
            let expressions = self.selection.expressions();
            let size = expressions
                .as_ref()
                .map_or(0, |rules| smart_rolling::overlay_size(rules));
            let search = self.selection.game_search();
            let used = search
                .as_ref()
                .ok()
                .map(|search| smart_rolling::game_size(search));
            let game = used.map_or_else(
                || "Game  unavailable".into(),
                |used| format!("Game  {used}/{} characters", self.game_limit()),
            );
            label(
                self.budget,
                &format!(
                    "{} selected    ·    Overlay  {size}/{} bytes    ·    {game}",
                    self.selection.picks.len(),
                    smart_rolling::OVERLAY_LIMIT
                ),
            );
            unsafe {
                EnableWindow(
                    self.copy_search,
                    i32::from(used.is_some_and(|used| used <= self.game_limit())),
                );
                InvalidateRect(self.copy_search, null(), 0);
            };
            let game_output = match search {
                Ok(search) if smart_rolling::game_size(&search) <= self.game_limit() => {
                    format!("Game search  {search}")
                }
                Ok(search) => format!(
                    "Game search is {} characters over the selected limit. Remove an entry to copy.",
                    smart_rolling::game_size(&search) - self.game_limit()
                ),
                Err(error) => error.to_string(),
            };
            match expressions {
                Ok(rules) => format!(
                    "{game_output}\r\n\r\nOverlay patterns (one per entry)\r\n{}",
                    rules.join("\r\n")
                ),
                Err(_) => game_output,
            }
        };

        if let Some((item, source)) = &self.preview {
            let mut draft = self.values();
            if !self.advanced && draft.name.trim().is_empty() {
                draft.name = "Draft target".into();
            }
            let status = draft.target().map_or_else(
                |error| format!("Invalid target. {error}"),
                |target| match target.inspect_item(item) {
                    CraftResult::Miss if *source == "Sample" => "No match in this sample.".into(),
                    CraftResult::Miss => "No match on this item.".into(),
                    CraftResult::Match(text) => format!("Match — {}", text.replace('\n', "\r\n")),
                },
            );
            self.show_review(&format!(
                "{source} — {status}\r\n{output}\r\n\r\n{}",
                item.raw().replace('\n', "\r\n")
            ));
        } else if self.advanced {
            self.show_review("Preview a sample or a copied item to see the exact match.");
        } else {
            self.show_review(&output);
        }
    }
}

fn checked(control: HWND) -> bool {
    unsafe { SendMessageW(control, BM_GETCHECK, 0, 0) != 0 }
}

fn list_index(control: HWND) -> Option<usize> {
    usize::try_from(unsafe { SendMessageW(control, LB_GETCURSEL, 0, 0) }).ok()
}

fn combo_index(control: HWND) -> Option<usize> {
    usize::try_from(unsafe { SendMessageW(control, CB_GETCURSEL, 0, 0) })
        .ok()?
        .checked_sub(1)
}

fn list_add(control: HWND, text: &str) {
    let value = wide(text);
    unsafe { SendMessageW(control, LB_ADDSTRING, 0, value.as_ptr() as LPARAM) };
}
