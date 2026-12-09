use std::{io, path::PathBuf, sync::Arc};

use super::*;
use crate::{
    item_inspection::ItemKind,
    waystone_check::{Items, MAX_RULE_TEXT, Profiles, Rules},
};

const PASTE_WAYSTONE: u16 = 220;
const PASTE_TABLET: u16 = 221;
pub(super) const REMOVE_TABLET: u16 = 222;
const CLEAR_ITEMS: u16 = 223;
pub(super) const SELECT_PROFILE: u16 = 224;
pub(super) const PROFILE_NAME: u16 = 225;
pub(super) const SAVE_PROFILE: u16 = 226;
pub(super) const EDIT_RULES: u16 = 227;
pub(super) const REVIEW: u16 = 228;
pub(super) const CHOOSE_SEARCH_RULE: u16 = 229;
const COPY_SEARCH: u16 = 230;
pub(super) const SEARCH_PREVIEW: u16 = 231;
pub(super) const CHECK: u16 = 232;

type Button = (u16, &'static str, (i32, i32, i32, i32));
const BUTTONS: [Button; 7] = [
    (PASTE_WAYSTONE, "Paste Waystone", (222, 152, 137, 30)),
    (PASTE_TABLET, "Add Tablet", (367, 152, 112, 30)),
    (REMOVE_TABLET, "Remove last Tablet", (487, 152, 176, 30)),
    (CLEAR_ITEMS, "Clear items", (672, 152, 145, 30)),
    (SAVE_PROFILE, "Save profile", (603, 195, 117, 30)),
    (CHECK, "Check", (728, 195, 89, 30)),
    (COPY_SEARCH, "Copy search", (688, 528, 129, 30)),
];

pub(super) fn button_title(id: u16) -> Option<&'static str> {
    BUTTONS
        .iter()
        .find_map(|(code, title, _)| (*code == id).then_some(*title))
}

pub(super) struct WaystoneControls {
    pub(super) status: String,
    items: Items,
    profiles: Profiles,
    path: Option<PathBuf>,
    window: HWND,
    profile_list: HWND,
    name: HWND,
    editor: HWND,
    review: HWND,
    search_rule: HWND,
    search_preview: HWND,
    headings: [HWND; 4],
    buttons: [HWND; BUTTONS.len()],
    search: Option<String>,
    active_rules: Option<Rules>,
}

impl WaystoneControls {
    pub(super) fn new(window: HWND, path: Option<PathBuf>) -> io::Result<Self> {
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
        let profile_list = combo(SELECT_PROFILE, (222, 197, 191, 205))?;
        let name = control(
            window,
            w!("EDIT"),
            "",
            (420, 197, 176, 27),
            PROFILE_NAME,
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
        )?;
        unsafe { SendMessageW(name, EM_SETLIMITTEXT, 80, 0) };
        let pane = |id, bounds, readonly| {
            let readonly = if readonly { ES_READONLY } else { 0 };
            control(
                window,
                w!("EDIT"),
                "",
                bounds,
                id,
                WS_TABSTOP
                    | WS_BORDER
                    | WS_VSCROLL
                    | (ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN | readonly) as u32,
            )
        };
        let editor = pane(EDIT_RULES, (222, 252, 291, 263), false)?;
        unsafe { SendMessageW(editor, EM_SETLIMITTEXT, MAX_RULE_TEXT, 0) };
        let review = pane(REVIEW, (524, 252, 293, 263), true)?;
        let search_rule = combo(CHOOSE_SEARCH_RULE, (222, 530, 457, 190))?;
        let search_preview = control(
            window,
            w!("EDIT"),
            "",
            (222, 563, 595, 23),
            SEARCH_PREVIEW,
            WS_TABSTOP | WS_BORDER | (ES_AUTOHSCROLL | ES_READONLY) as u32,
        )?;
        let heading = |text, bounds| control(window, w!("STATIC"), text, bounds, 0, 0);
        let headings = [
            heading(
                "Rules · avoid:, caution: or desirable:",
                (222, 233, 291, 18),
            )?,
            heading("Result", (524, 233, 293, 18))?,
            heading("Saved profile", (222, 181, 191, 16))?,
            heading("Profile name", (420, 181, 176, 16))?,
        ];
        let (profiles, status) = match Profiles::load(path.as_deref()) {
            Ok(profiles) => (profiles, String::new()),
            Err(error) => (
                Profiles::default(),
                format!("Could not read saved profiles. {error}"),
            ),
        };
        let mut controls = Self {
            status,
            items: Items::default(),
            profiles,
            path,
            window,
            profile_list,
            name,
            editor,
            review,
            search_rule,
            search_preview,
            headings,
            buttons,
            search: None,
            active_rules: None,
        };
        for handle in buttons[..4].iter().copied().chain([
            profile_list,
            name,
            editor,
            buttons[5],
            buttons[4],
            review,
            search_rule,
            search_preview,
            buttons[6],
        ]) {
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
        controls.reload_profiles(None);
        controls.load_selection();
        Ok(controls)
    }

    pub(super) fn first(&self) -> HWND {
        self.buttons[0]
    }

    pub(super) fn source_item(&self) -> Option<Arc<ItemSnapshot>> {
        self.items.source_item()
    }

    pub(super) fn pin_summary(&self) -> Option<String> {
        self.active_rules.as_ref()?;
        let item = self.items.source_item()?;
        let report = window_text(self.review);
        Some(format!("{} · {}", report.lines().next()?, item.name.value))
    }

    pub(super) fn show(&self, visible: bool) {
        for handle in self.headings.into_iter().chain(self.buttons).chain([
            self.profile_list,
            self.name,
            self.editor,
            self.review,
            self.search_rule,
            self.search_preview,
        ]) {
            set_visible(handle, visible);
        }
        let (waystone, tablets) = self.items.input_count();
        unsafe {
            EnableWindow(self.buttons[2], i32::from(tablets != 0));
            EnableWindow(self.buttons[3], i32::from(waystone || tablets != 0));
            EnableWindow(self.buttons[6], i32::from(self.search.is_some()));
        }
    }

    pub(super) fn paste(&mut self, kind: ItemKind, read: impl FnOnce() -> Option<String>) {
        let result = self.items.paste(kind, read);
        self.apply_paste(kind, result);
    }

    pub(super) fn add_snapshot(&mut self, item: Arc<ItemSnapshot>) {
        let kind = item.kind;
        let result = self.items.add(item);
        self.apply_paste(kind, result);
    }

    fn apply_paste(&mut self, kind: ItemKind, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.render();
                self.status = if self.active_rules.is_none() {
                    "Item added. Fix the rules shown in Result, then select Check.".into()
                } else if kind == ItemKind::Tablet {
                    "Tablet added to the check.".into()
                } else {
                    "Waystone checked using the rules in the editor.".into()
                };
            }
            Err(error) if self.items.source_item().is_some() => {
                self.status = format!("{error} Previous items kept.");
            }
            Err(error) => self.status = error,
        }
    }

    pub(super) fn command(&mut self, id: u16, notification: u32) -> Option<()> {
        match (id, notification) {
            (SELECT_PROFILE, CBN_SELCHANGE) => {
                self.status.clear();
                self.load_selection();
            }
            (CHOOSE_SEARCH_RULE, CBN_SELCHANGE) => self.update_search(),
            (EDIT_RULES | PROFILE_NAME, EN_CHANGE) => {
                self.status = "Select Check to apply edits, or Save profile to keep them.".into();
                label(
                    self.review,
                    "Rules changed. Select Check to update the result.",
                );
                self.active_rules = None;
                unsafe { SendMessageW(self.search_rule, CB_RESETCONTENT, 0, 0) };
                self.update_search();
            }
            (PASTE_WAYSTONE | PASTE_TABLET, BN_CLICKED) => {
                let kind = if id == PASTE_WAYSTONE {
                    ItemKind::Waystone
                } else {
                    ItemKind::Tablet
                };
                let window = self.window;
                self.paste(kind, || ItemClipboard::open(window)?.unicode_text());
            }
            (REMOVE_TABLET, BN_CLICKED) => {
                self.items.remove_last();
                self.status.clear();
                self.render();
            }
            (CLEAR_ITEMS, BN_CLICKED) => {
                self.items = Items::default();
                self.status.clear();
                self.render();
            }
            (CHECK, BN_CLICKED) => {
                self.status.clear();
                self.render();
            }
            (SAVE_PROFILE, BN_CLICKED) => {
                let name = window_text(self.name);
                let draft = window_text(self.editor);
                self.status = match self
                    .profiles
                    .save_profile(self.path.as_deref(), &name, &draft)
                {
                    Ok(()) => {
                        self.reload_profiles(Some(name.trim()));
                        self.load_selection();
                        if self.path.is_some() {
                            "Profile saved.".into()
                        } else {
                            "Profile saved for this session.".into()
                        }
                    }
                    Err(error) => error.to_string(),
                };
            }
            (COPY_SEARCH, BN_CLICKED) => {
                let search = self.search.as_deref()?;
                self.status = match ItemClipboard::copy_unicode(self.window, search) {
                    Ok(()) => "Copied. Paste into stash search to highlight matching items.".into(),
                    Err(error) => format!("Could not copy the search. {error}"),
                };
            }
            _ => return None,
        }
        Some(())
    }

    fn reload_profiles(&self, select: Option<&str>) {
        unsafe { SendMessageW(self.profile_list, CB_RESETCONTENT, 0, 0) };
        let mut index = 0;
        for (i, name) in self.profiles.list().enumerate() {
            combo_add(self.profile_list, name);
            if Some(name) == select {
                index = i;
            }
        }
        unsafe { SendMessageW(self.profile_list, CB_SETCURSEL, index, 0) };
    }

    fn load_selection(&mut self) {
        let selection = selection(self.profile_list)
            .and_then(|index| self.profiles.list().nth(index))
            .unwrap_or("");
        let rules = self.profiles.rules(selection).unwrap_or("");
        label(self.name, selection);
        label(
            self.editor,
            &rules.replace("\r\n", "\n").replace('\n', "\r\n"),
        );
        self.render();
    }

    fn render(&mut self) {
        let (waystone, tablets) = self.items.input_count();
        let tablet_label = if tablets == 1 { "Tablet" } else { "Tablets" };
        let title = match (waystone, tablets) {
            (false, 0) => "Result".into(),
            (true, 0) => "Result · Waystone".into(),
            (false, count) => format!("Result · {count} {tablet_label}"),
            (true, count) => format!("Result · Waystone + {count} {tablet_label}"),
        };
        label(self.headings[1], &title);
        let prior = selection(self.search_rule).unwrap_or(0);
        unsafe { SendMessageW(self.search_rule, CB_RESETCONTENT, 0, 0) };
        let name = window_text(self.name);
        let name = if name.trim().is_empty() {
            "Unsaved profile"
        } else {
            name.trim()
        };
        let report = match Rules::parse(&window_text(self.editor)) {
            Ok(rules) => {
                for choice in rules.labels() {
                    combo_add(self.search_rule, &choice);
                }
                let count = unsafe { SendMessageW(self.search_rule, CB_GETCOUNT, 0, 0) } as usize;
                unsafe {
                    SendMessageW(
                        self.search_rule,
                        CB_SETCURSEL,
                        prior.min(count.saturating_sub(1)),
                        0,
                    )
                };
                let report = self.items.report(name, &rules);
                self.active_rules = Some(rules);
                report
            }
            Err(error) => {
                self.active_rules = None;
                error
            }
        };
        label(self.review, &report.replace('\n', "\r\n"));
        self.update_search();
    }

    fn update_search(&mut self) {
        let search = self
            .active_rules
            .as_ref()
            .zip(selection(self.search_rule))
            .map_or(
                Err("Select Check and choose a rule to preview a stash search."),
                |(rules, index)| rules.stash_search(index),
            );
        let display = match &search {
            Ok(text) => format!(
                "{text}  ·  {} / 50 characters  ·  highlights matching items",
                text.len()
            ),
            Err(error) => (*error).to_owned(),
        };
        label(self.search_preview, &display);
        self.search = search.ok();
    }
}

fn selection(control: HWND) -> Option<usize> {
    usize::try_from(unsafe { SendMessageW(control, CB_GETCURSEL, 0, 0) }).ok()
}
