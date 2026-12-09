use windows_sys::Win32::UI::Shell::ShellExecuteW;

use super::*;
use crate::craft_eligibility::{self as eligibility, Target};

pub(super) const OPEN: u16 = 880;
pub(super) const PASTE: u16 = 881;
pub(super) const USE_INSPECTED: u16 = 882;
pub(super) const CLEAR: u16 = 883;
pub(super) const SIMULATE: u16 = 884;
pub(super) const TARGET: u16 = 885;
pub(super) const TIER: u16 = 886;
pub(super) const REPORT: u16 = 887;

pub(super) fn button_title(id: u16) -> Option<&'static str> {
    match id {
        OPEN => Some("Craft eligibility"),
        PASTE => Some("Paste item"),
        USE_INSPECTED => Some("Use inspected item"),
        CLEAR => Some("Clear"),
        SIMULATE => Some("Copy & open Craft of Exile"),
        _ => None,
    }
}

pub(super) struct EligibilityControls {
    window: HWND,
    full_release: bool,
    item: Inspection,
    open: HWND,
    paste: HWND,
    inspect: HWND,
    clear: HWND,
    simulator: HWND,
    target: HWND,
    tier: HWND,
    report: HWND,
    pub(super) status: String,
}

impl EligibilityControls {
    pub(super) fn new(window: HWND, full_release: bool) -> io::Result<Self> {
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
        let controls = Self {
            window,
            full_release,
            item: Inspection::default(),
            open: button(OPEN, (650, 194, 167, 28))?,
            paste: button(PASTE, (222, 113, 124, 30))?,
            inspect: button(USE_INSPECTED, (354, 113, 156, 30))?,
            clear: button(CLEAR, (518, 113, 71, 30))?,
            simulator: button(SIMULATE, (597, 113, 220, 30))?,
            target: combo(TARGET, (222, 183, 294, 144))?,
            tier: combo(TIER, (527, 183, 290, 231))?,
            report: control(
                window,
                w!("EDIT"),
                "",
                (222, 237, 595, 344),
                REPORT,
                WS_TABSTOP
                    | WS_BORDER
                    | WS_VSCROLL
                    | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
            )?,
            status: String::new(),
        };
        for target in Target::ALL {
            combo_add(controls.target, target.label());
        }
        unsafe { SendMessageW(controls.target, CB_SETCURSEL, 0, 0) };
        controls.reset_tiers();
        controls.render();
        Ok(controls)
    }

    pub(super) fn show(&self, active: bool, inspect: bool, has_item: bool) {
        set_visible(self.open, inspect);
        for handle in [
            self.paste,
            self.inspect,
            self.clear,
            self.simulator,
            self.target,
            self.tier,
            self.report,
        ] {
            set_visible(handle, active);
        }
        unsafe {
            EnableWindow(self.open, i32::from(has_item));
            EnableWindow(self.inspect, i32::from(has_item));
        }
    }

    pub(super) fn first(&self) -> HWND {
        self.paste
    }

    pub(super) fn source(&self) -> Option<Arc<ItemSnapshot>> {
        self.item.current()
    }

    pub(super) fn use_item(&mut self, item: Arc<ItemSnapshot>) {
        self.item.use_snapshot(item);
        self.status = "Using the inspected copy. Choose a target modifier and tier.".into();
        self.render();
    }

    pub(super) fn paint(&self, dc: HDC) {
        for (caption, x, y, right) in [
            ("Target modifier", 222, 160, 516),
            ("Target tier · T1 is strongest", 527, 160, 817),
            (
                "Eligibility, material floors and copied evidence",
                222,
                215,
                817,
            ),
        ] {
            draw_text(
                dc,
                box_at(x, y, right, y + 20),
                caption,
                BODY,
                14,
                Font::Label,
                DT_SINGLELINE,
            );
        }
    }

    fn selected(combo: HWND) -> usize {
        usize::try_from(unsafe { SendMessageW(combo, CB_GETCURSEL, 0, 0) }).unwrap_or(0)
    }

    fn target(&self) -> Target {
        Target::ALL[Self::selected(self.target)]
    }

    fn reset_tiers(&self) {
        unsafe { SendMessageW(self.tier, CB_RESETCONTENT, 0, 0) };
        combo_add(self.tier, "Any tier");
        for (index, (name, level)) in self.target().tiers().iter().enumerate() {
            combo_add(
                self.tier,
                &format!("T{} · {name} · ilvl {level}+", index + 1),
            );
        }
        unsafe { SendMessageW(self.tier, CB_SETCURSEL, 0, 0) };
    }

    fn render(&self) {
        let item = self.item.current();
        let report = eligibility::report(
            item.as_deref(),
            self.target(),
            Self::selected(self.tier).checked_sub(1),
            self.full_release,
        );
        label(self.report, &report.replace('\n', "\r\n"));
        unsafe {
            EnableWindow(self.clear, i32::from(item.is_some()));
            EnableWindow(self.simulator, i32::from(item.is_some()));
        }
    }

    pub(super) fn paste_item(&mut self, read: impl FnOnce() -> Option<String>) {
        self.status = match self.item.inspect_once(read) {
            Ok(()) => {
                self.render();
                "Item ready. Choose a target modifier and tier.".into()
            }
            Err(error) if self.item.current().is_some() => format!("{error} Previous item kept."),
            Err(error) => error.to_string(),
        };
    }

    pub(super) fn command(
        &mut self,
        id: u16,
        notification: u32,
        inspected: Option<Arc<ItemSnapshot>>,
    ) -> Option<()> {
        match (id, notification) {
            (PASTE, BN_CLICKED) => {
                let window = self.window;
                self.paste_item(|| ItemClipboard::open(window)?.unicode_text());
            }
            (USE_INSPECTED, BN_CLICKED) => self.use_item(inspected?),
            (CLEAR, BN_CLICKED) => {
                self.item.clear();
                self.status = "Item cleared. Copy an item in game to start again.".into();
                self.render();
            }
            (TARGET, CBN_SELCHANGE) => {
                self.reset_tiers();
                self.render();
            }
            (TIER, CBN_SELCHANGE) => self.render(),
            (SIMULATE, BN_CLICKED) => {
                let item = self.item.current()?;
                self.status = match ItemClipboard::copy_unicode(
                    self.window,
                    &item.raw().replace('\n', "\r\n"),
                ) {
                    Ok(()) => {
                        let result = unsafe {
                            ShellExecuteW(
                                self.window,
                                w!("open"),
                                wide(eligibility::SIMULATOR).as_ptr(),
                                null(),
                                null(),
                                SW_SHOWNORMAL,
                            )
                        };
                        if result as usize > 32 {
                            "Item copied. Choose Import an item in Craft of Exile and paste it."
                                .into()
                        } else {
                            "Item copied. Open Craft of Exile in your browser and paste it into Import an item.".into()
                        }
                    }
                    Err(error) => format!("Could not copy the item. {error}"),
                };
            }
            _ => return None,
        }
        Some(())
    }
}
