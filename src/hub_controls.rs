use std::{io, path::PathBuf};

use super::*;
use crate::tool_hub::{self, Tool};

pub(super) const FIND_TOOL: u16 = 270;
pub(super) const TOOL_LIST: u16 = 271;
pub(super) const TOOL_DETAILS: u16 = 272;
pub(super) const OPEN_TOOL: u16 = 273;
pub(super) const FAVORITE_TOOL: u16 = 274;
pub(super) const PIN_RESULT: u16 = 275;
pub(super) const CLEAR_PIN: u16 = 276;
pub(super) const INSPECT_RESULT: u16 = 277;

pub(super) struct HubControls {
    path: Option<PathBuf>,
    prefs: tool_hub::Preferences,
    matches: Vec<Tool>,
    search: HWND,
    list: HWND,
    description: HWND,
    open: HWND,
    favorite: HWND,
    pin: HWND,
    clear: HWND,
    source: HWND,
    pub(super) status: String,
}

impl HubControls {
    pub(super) fn new(window: HWND, path: Option<PathBuf>) -> io::Result<Self> {
        let button = |id, text, bounds| {
            control(
                window,
                w!("BUTTON"),
                text,
                bounds,
                id,
                WS_TABSTOP | BS_OWNERDRAW as u32,
            )
        };
        let search = control(
            window,
            w!("EDIT"),
            "",
            (222, 150, 595, 31),
            FIND_TOOL,
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
        )?;
        unsafe { SendMessageW(search, EM_SETLIMITTEXT, 80, 0) };
        let list = control(
            window,
            w!("LISTBOX"),
            "",
            (222, 195, 264, 274),
            TOOL_LIST,
            WS_TABSTOP | WS_BORDER | WS_VSCROLL | LBS_NOTIFY as u32,
        )?;
        let description = control(
            window,
            w!("EDIT"),
            "",
            (501, 195, 316, 274),
            TOOL_DETAILS,
            WS_TABSTOP | WS_BORDER | WS_VSCROLL | (ES_MULTILINE | ES_READONLY) as u32,
        )?;
        let open = button(OPEN_TOOL, "Open tool", (501, 480, 137, 34))?;
        let favorite = button(FAVORITE_TOOL, "Add favorite", (646, 480, 171, 34))?;
        let source = button(INSPECT_RESULT, "Inspect source", (479, 29, 127, 32))?;
        let pin = button(PIN_RESULT, "Pin result", (614, 29, 98, 32))?;
        let clear = button(CLEAR_PIN, "Clear pin", (720, 29, 97, 32))?;
        Ok(Self {
            path,
            prefs: tool_hub::Preferences::default(),
            matches: Vec::new(),
            search,
            list,
            description,
            open,
            favorite,
            pin,
            clear,
            source,
            status: String::new(),
        })
    }

    pub(super) fn first(&self) -> HWND {
        self.search
    }

    pub(super) fn is_list(&self, handle: HWND) -> bool {
        handle == self.list
    }

    pub(super) fn show(&self, hub: bool, tool: bool, can_pin: bool, can_inspect: bool) {
        for handle in [
            self.search,
            self.list,
            self.description,
            self.open,
            self.favorite,
        ] {
            set_visible(handle, hub);
        }
        set_visible(self.pin, tool);
        set_visible(self.clear, hub || tool);
        set_visible(self.source, tool && can_inspect);
        unsafe { EnableWindow(self.pin, i32::from(can_pin)) };
    }

    pub(super) fn reload(&mut self) {
        self.status = match tool_hub::Preferences::load(self.path.as_deref()) {
            Ok(prefs) => {
                self.prefs = prefs;
                String::new()
            }
            Err(error) => format!("Could not read tool preferences. {error}"),
        };
        self.update_matches(self.selected());
    }

    pub(super) fn select_tool(&mut self, tool: Tool) {
        self.status = self
            .prefs
            .record(self.path.as_deref(), tool)
            .err()
            .map_or_else(String::new, |error| {
                format!("Could not save recently used tools. {error}")
            });
    }

    pub(super) fn command(&mut self, id: u16, notification: u32) -> Option<Option<Tool>> {
        match (id, notification) {
            (FIND_TOOL, EN_CHANGE) => self.update_matches(self.selected()),
            (TOOL_LIST, LBN_SELCHANGE) => self.update_details(),
            (TOOL_LIST, LBN_DBLCLK) | (OPEN_TOOL, BN_CLICKED) => return Some(self.selected()),
            (FAVORITE_TOOL, BN_CLICKED) => {
                let tool = self.selected()?;
                self.status = self
                    .prefs
                    .toggle_favorite(self.path.as_deref(), tool)
                    .err()
                    .map_or_else(String::new, |error| {
                        format!("Could not save favorites. {error}")
                    });
                self.update_matches(Some(tool));
            }
            _ => return None,
        }
        Some(None)
    }

    pub(super) fn button_title(&self, id: u16) -> Option<&'static str> {
        match id {
            OPEN_TOOL => Some("Open tool"),
            FAVORITE_TOOL => Some(
                if self
                    .selected()
                    .is_some_and(|tool| self.prefs.favorite(tool))
                {
                    "Remove favorite"
                } else {
                    "Add favorite"
                },
            ),
            PIN_RESULT => Some("Pin result"),
            CLEAR_PIN => Some("Clear pin"),
            INSPECT_RESULT => Some("Inspect source"),
            _ => None,
        }
    }

    fn selected(&self) -> Option<Tool> {
        let index = unsafe { SendMessageW(self.list, LB_GETCURSEL, 0, 0) };
        self.matches.get(usize::try_from(index).ok()?).copied()
    }

    fn update_matches(&mut self, selected: Option<Tool>) {
        self.matches = self.prefs.search(&window_text(self.search));
        unsafe { SendMessageW(self.list, LB_RESETCONTENT, 0, 0) };
        for &tool in &self.matches {
            let title = if self.prefs.favorite(tool) {
                format!("{} · Favorite", tool.title())
            } else if self.prefs.recent(tool) {
                format!("{} · Recent", tool.title())
            } else {
                tool.title().into()
            };
            let title = wide(&title);
            unsafe { SendMessageW(self.list, LB_ADDSTRING, 0, title.as_ptr() as LPARAM) };
        }
        if !self.matches.is_empty() {
            let index = self
                .matches
                .iter()
                .position(|&tool| Some(tool) == selected)
                .unwrap_or(0);
            unsafe { SendMessageW(self.list, LB_SETCURSEL, index, 0) };
        }
        self.update_details();
    }

    fn update_details(&self) {
        let selected = self.selected();
        let detail = selected.map_or_else(
            || "No matching tools.".into(),
            |tool| format!("{}\r\n\r\n{}", tool.title(), tool.description()),
        );
        label(self.description, &detail);
        label(
            self.favorite,
            self.button_title(FAVORITE_TOOL).unwrap_or("Add favorite"),
        );
        unsafe {
            for button in [self.open, self.favorite] {
                EnableWindow(button, i32::from(selected.is_some()));
            }
            InvalidateRect(self.favorite, null(), 0);
        }
    }
}
