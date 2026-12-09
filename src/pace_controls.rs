use super::*;
use crate::campaign_pace::{Level, Report, Settings, TARGETS};

pub(super) const OPEN: u16 = 763;
pub(super) const BACK: u16 = 764;
pub(super) const SHOW: u16 = 765;
pub(super) const XP: u16 = 766;
pub(super) const TARGET: u16 = 767;
pub(super) const REPORT: u16 = 768;
pub(super) const CHARACTER: u16 = 769;
pub(super) const LEVEL: u16 = 770;
pub(super) const APPLY: u16 = 771;
pub(super) const CLEAR: u16 = 772;

pub(super) struct PaceControls {
    launch: HWND,
    back: HWND,
    show: HWND,
    xp: HWND,
    target: HWND,
    context: HWND,
    report: HWND,
    name: HWND,
    level: HWND,
    apply: HWND,
    clear: HWND,
    tracked: Option<Report>,
    editor_character: Option<String>,
    observed_manual_level: Option<u8>,
    pub(super) status: String,
}

impl PaceControls {
    pub(super) fn new(window: HWND) -> io::Result<Self> {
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
        let check = |id, text, bounds| {
            control(
                window,
                w!("BUTTON"),
                text,
                bounds,
                id,
                WS_TABSTOP | BS_CHECKBOX as u32,
            )
        };
        let edit = |id, bounds| {
            control(
                window,
                w!("EDIT"),
                "",
                bounds,
                id,
                WS_TABSTOP | ES_AUTOHSCROLL as u32,
            )
        };
        let launch = button(OPEN, "Campaign Pace", (640, 304, 177, 27))?;
        let show = check(
            SHOW,
            "Show the level comparison on the HUD",
            (222, 115, 405, 27),
        )?;
        let back = button(BACK, "Overlay & Tracking", (640, 115, 177, 30))?;
        let xp = check(
            XP,
            "Estimate kill XP for PoE 2 Early Access 0.5.5",
            (222, 147, 595, 27),
        )?;
        let target = control(
            window,
            w!("COMBOBOX"),
            "",
            (422, 184, 395, 155),
            TARGET,
            WS_TABSTOP | CBS_DROPDOWNLIST as u32,
        )?;
        for (_, title) in TARGETS {
            combo_add(target, title);
        }
        let context = control(window, w!("STATIC"), "", (222, 229, 595, 20), 0, 0)?;
        let report = control(
            window,
            w!("EDIT"),
            "",
            (222, 254, 595, 151),
            REPORT,
            WS_TABSTOP
                | WS_BORDER
                | WS_VSCROLL
                | (ES_MULTILINE | ES_AUTOVSCROLL | ES_READONLY) as u32,
        )?;
        let name = edit(CHARACTER, (222, 483, 405, 28))?;
        let level = edit(LEVEL, (640, 483, 177, 28))?;
        unsafe {
            SendMessageW(name, EM_SETLIMITTEXT, 40, 0);
            SendMessageW(level, EM_SETLIMITTEXT, 3, 0);
        }
        Ok(Self {
            launch,
            back,
            show,
            xp,
            target,
            context,
            report,
            name,
            level,
            apply: button(APPLY, "Use manual level", (222, 521, 167, 32))?,
            clear: button(CLEAR, "Clear manual level", (402, 521, 170, 32))?,
            tracked: None,
            editor_character: None,
            observed_manual_level: None,
            status: String::new(),
        })
    }

    pub(super) fn first(&self) -> HWND {
        self.show
    }

    pub(super) fn selected_target(&self) -> Option<Option<u8>> {
        let index =
            usize::try_from(unsafe { SendMessageW(self.target, CB_GETCURSEL, 0, 0) }).ok()?;
        Some(TARGETS.get(index)?.0)
    }

    pub(super) fn sync(&mut self, report: Option<Report>) -> bool {
        let fresh = report.as_ref().filter(|report| !report.stale);
        let had_manual = self.observed_manual_level.is_some();
        let has_manual = fresh.is_some_and(|report| report.manual);
        let mut changed_character = false;
        if let Some(level) = fresh.and_then(|report| report.character.as_ref()) {
            changed_character = self
                .editor_character
                .as_ref()
                .is_none_or(|known| !known.eq_ignore_ascii_case(&level.character));
            if changed_character {
                if !window_text(self.name)
                    .trim()
                    .eq_ignore_ascii_case(&level.character)
                {
                    label(self.level, "");
                }
                label(self.name, &level.character);
                self.editor_character = Some(level.character.clone());
            }
            let manual = has_manual.then_some(level.number);
            if let Some(number) = manual
                && (changed_character || manual != self.observed_manual_level)
            {
                label(self.level, &number.to_string());
            }
            self.observed_manual_level = manual;
        }
        let clear_status = !self.status.is_empty()
            && (changed_character || (fresh.is_some() && had_manual && !has_manual));
        if clear_status {
            self.status.clear();
        }
        self.tracked = report;
        clear_status
    }

    pub(super) fn footer(&self) -> &str {
        if !self.status.is_empty() {
            &self.status
        } else if self.tracked.as_ref().is_none_or(|report| report.stale) {
            "Start tracking a campaign zone to apply a manual level."
        } else {
            "Use a manual level when the game log has yet to report the character’s current level."
        }
    }

    pub(super) fn manual(&self) -> io::Result<Level> {
        let number = window_text(self.level).trim().parse().unwrap_or_default();
        let level = Level {
            character: window_text(self.name).trim().to_owned(),
            number,
        };
        if !level.valid() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Enter the current character's name and a level from 1 to 100.",
            ));
        }
        Ok(level)
    }

    pub(super) fn show(&self, visible: bool, overlay: bool, settings: Settings) {
        set_visible(self.launch, overlay);
        for handle in [
            self.back,
            self.show,
            self.xp,
            self.target,
            self.context,
            self.report,
            self.name,
            self.level,
            self.apply,
            self.clear,
        ] {
            set_visible(handle, visible);
        }
        if !visible {
            return;
        }
        unsafe {
            SendMessageW(self.show, BM_SETCHECK, usize::from(settings.show), 0);
            SendMessageW(self.xp, BM_SETCHECK, usize::from(settings.estimate_055), 0);
            let index = TARGETS
                .iter()
                .position(|(target, _)| *target == settings.target)
                .unwrap_or_default();
            if SendMessageW(self.target, CB_GETCURSEL, 0, 0) != index as isize {
                SendMessageW(self.target, CB_SETCURSEL, index, 0);
            }
            EnableWindow(
                self.apply,
                i32::from(self.tracked.as_ref().is_some_and(|report| !report.stale)),
            );
            EnableWindow(
                self.clear,
                i32::from(self.tracked.as_ref().is_some_and(|report| report.manual)),
            );
        }
        let context = self
            .tracked
            .as_ref()
            .map_or("Waiting for campaign tracking", |report| {
                if report.stale {
                    "Waiting for fresh log evidence"
                } else {
                    report
                        .character
                        .as_ref()
                        .map_or("Character level pending", |level| level.character.as_str())
                }
            });
        label(self.context, context);
        let text = self.tracked.as_ref().map_or_else(
            || "Open the campaign overlay and enter a zone to compare levels.".into(),
            |report| report.details(settings),
        );
        if window_text(self.report) != text {
            label(self.report, &text);
        }
    }

    pub(super) fn paint(&self, dc: HDC) {
        for (text, bounds, color, font) in [
            (
                "Personal pace target",
                box_at(222, 187, 419, 210),
                BODY,
                Font::Label,
            ),
            (
                "Manual level for this login",
                box_at(222, 418, 817, 440),
                BODY,
                Font::Label,
            ),
            (
                "A fresh level-up or login replaces this entry.",
                box_at(222, 443, 817, 461),
                MUTED,
                Font::Body,
            ),
            (
                "Current character name",
                box_at(222, 464, 627, 483),
                BODY,
                Font::Label,
            ),
            (
                "Character level",
                box_at(640, 464, 817, 483),
                BODY,
                Font::Label,
            ),
        ] {
            draw_text(dc, bounds, text, color, 14, font, DT_SINGLELINE);
        }
    }
}
