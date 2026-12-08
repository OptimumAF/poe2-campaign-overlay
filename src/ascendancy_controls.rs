use super::*;
use crate::ascendancy::{self, Change, LATER, Progress, Stage, TOTALS, Trial};

pub(super) const TRIAL: u16 = 747;
pub(super) const REPORT: u16 = 748;
pub(super) const ADVANCE: u16 = 749;
pub(super) const FAIL: u16 = 750;
pub(super) const DEFER: u16 = 751;
pub(super) const TOTAL: u16 = 752;
pub(super) const CORRECT: u16 = 753;
pub(super) const LATER_TIERS: u16 = 754;
pub(super) const BUTTONS: [u16; 5] = [ADVANCE, FAIL, DEFER, CORRECT, LATER_TIERS];

pub(super) struct AscendancyControls {
    profile: Option<PathBuf>,
    actor: String,
    progress: Progress,
    draft_total: Option<u8>,
    later: bool,
    read_error: bool,
    status: String,
    context: HWND,
    path: HWND,
    report: HWND,
    advance: HWND,
    fail: HWND,
    defer: HWND,
    total_label: HWND,
    total: HWND,
    correct: HWND,
    tiers: HWND,
    helper: HWND,
}

impl AscendancyControls {
    pub(super) fn new(window: HWND, profile: Option<PathBuf>) -> io::Result<Self> {
        let text = |title, rect| control(window, w!("STATIC"), title, rect, 0, 0);
        let combo = |id, rect| {
            control(
                window,
                w!("COMBOBOX"),
                "",
                rect,
                id,
                WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
            )
        };
        let button = |id, title, rect| {
            control(
                window,
                w!("BUTTON"),
                title,
                rect,
                id,
                WS_TABSTOP | BS_OWNERDRAW as u32,
            )
        };
        let path = combo(TRIAL, (359, 200, 458, 124))?;
        combo_add(path, "Choose a trial");
        for trial in Trial::ALL {
            combo_add(path, trial.title());
        }
        Ok(Self {
            profile,
            actor: String::new(),
            progress: Progress::default(),
            draft_total: None,
            later: false,
            read_error: false,
            status: String::new(),
            context: text("", (222, 173, 595, 22))?,
            path,
            report: control(
                window,
                w!("EDIT"),
                "",
                (222, 240, 595, 182),
                REPORT,
                WS_TABSTOP | WS_VSCROLL | (ES_MULTILINE | ES_AUTOVSCROLL | ES_READONLY) as u32,
            )?,
            advance: button(ADVANCE, "I have the token", (222, 432, 215, 33))?,
            fail: button(FAIL, "Failed attempt", (449, 432, 159, 33))?,
            defer: button(DEFER, "Defer trial", (620, 432, 197, 33))?,
            total_label: text(
                "Point total in the Passive Skill Tree (spent and unspent)",
                (222, 483, 595, 22),
            )?,
            total: {
                let total = combo(TOTAL, (222, 508, 157, 164))?;
                for choice in [
                    "Unknown", "0 points", "2 points", "4 points", "6 points", "8 points",
                ] {
                    combo_add(total, choice);
                }
                total
            },
            correct: button(CORRECT, "Correct total", (390, 505, 134, 32))?,
            tiers: button(LATER_TIERS, "Later trial tiers", (620, 505, 197, 32))?,
            helper: text("", (222, 547, 595, 43))?,
        })
    }

    fn supported(&self) -> bool {
        self.profile
            .as_deref()
            .is_some_and(|path| !is_full_release(path))
    }

    pub(super) fn first(&self, selector: HWND) -> HWND {
        if self.actor.is_empty() || self.read_error || !self.supported() {
            selector
        } else {
            self.path
        }
    }

    pub(super) fn close_details(&mut self) {
        self.later = false;
    }

    pub(super) fn status(&self) -> &str {
        if self.status.is_empty() {
            "Trial progress is local to the selected character. Early Access 0.5.5."
        } else {
            &self.status
        }
    }

    pub(super) fn sync(&mut self, actor: &str) -> bool {
        let changed = self.actor != actor;
        if changed {
            self.actor = actor.to_owned();
            self.close_details();
            self.status.clear();
        }
        let saved = match self
            .profile
            .as_deref()
            .filter(|_| self.supported() && !actor.is_empty())
        {
            Some(path) => ascendancy::load(path, actor),
            None => Ok(Progress::default()),
        };
        match saved {
            Ok(progress) => {
                let update = changed || self.read_error || self.progress != progress;
                if update {
                    self.progress = progress;
                    self.draft_total = progress.points;
                    if self.read_error {
                        self.status.clear();
                    }
                }
                self.read_error = false;
                update
            }
            Err(error) => {
                let update = changed || !self.read_error;
                self.read_error = true;
                self.progress = Progress::default();
                self.draft_total = None;
                self.status = format!("Could not read Ascendancy progress. {error}");
                update
            }
        }
    }

    pub(super) fn title(&self, id: u16) -> &'static str {
        match id {
            ADVANCE => match self.progress.stage() {
                Stage::Token => "Trial started",
                Stage::Attempting => "Record altar claim",
                Stage::Retry => "Token ready again",
                Stage::Claimed => "Claim recorded",
                Stage::Seeking => "I have the token",
            },
            FAIL => "Failed attempt",
            DEFER if self.progress.deferred => "Resume trial",
            DEFER => "Defer trial",
            CORRECT => "Correct total",
            LATER_TIERS if self.later => "Back to campaign trial",
            _ => "Later trial tiers",
        }
    }

    pub(super) fn show(&self, visible: bool) {
        let supported = self.supported();
        for handle in [self.context, self.report] {
            set_visible(handle, visible);
        }
        for handle in [
            self.path,
            self.advance,
            self.fail,
            self.defer,
            self.total_label,
            self.total,
            self.correct,
            self.tiers,
            self.helper,
        ] {
            set_visible(handle, visible && supported);
        }
        if !visible {
            return;
        }
        let controls_enabled = supported && !self.actor.is_empty() && !self.read_error;
        let can_attempt = controls_enabled && self.progress.can_attempt() && !self.later;
        let attempting = self.progress.stage() == Stage::Attempting;
        let running = can_attempt && !self.progress.deferred;
        let recorded_trial = self
            .progress
            .trial
            .map_or(0, |trial| if trial == Trial::Sekhemas { 1 } else { 2 });
        let draft_total = TOTALS
            .iter()
            .position(|&total| total == self.draft_total)
            .unwrap_or_default();
        for (handle, index) in [(self.path, recorded_trial), (self.total, draft_total)] {
            unsafe {
                if SendMessageW(handle, CB_GETCURSEL, 0, 0) != index as isize {
                    SendMessageW(handle, CB_SETCURSEL, index, 0);
                }
            }
        }
        for (handle, enabled) in [
            (self.path, controls_enabled && !self.later),
            (self.advance, running),
            (self.fail, running && attempting),
            (self.defer, can_attempt),
            (self.total, controls_enabled),
            (self.correct, controls_enabled),
            (self.tiers, supported),
        ] {
            unsafe { EnableWindow(handle, i32::from(enabled)) };
        }
        for (handle, id) in [
            (self.advance, ADVANCE),
            (self.defer, DEFER),
            (self.tiers, LATER_TIERS),
        ] {
            let title = self.title(id);
            if window_text(handle) != title {
                label(handle, title);
                unsafe { InvalidateRect(handle, null(), 0) };
            }
        }
        let context = if self.actor.is_empty() {
            "Choose a character to save trial progress.".into()
        } else if let Some(points) = self.progress.points {
            format!("{}  ·  {} of 8 points recorded", self.actor, points)
        } else {
            format!("{}  ·  Point total unknown", self.actor)
        };
        label(self.context, &context);
        let report = if !supported {
            if self.profile.is_none() {
                "The desktop preview uses temporary guide progress. Open the installed overlay to use the character tracker.".into()
            } else {
                "Campaign trial requirements are reviewed for Early Access 0.5.5. Check the token and quest in your current edition.".into()
            }
        } else if self.read_error {
            "The saved trial progress could not be opened. Check the file and reopen Settings to retry.".into()
        } else if self.later {
            LATER.into()
        } else if self.actor.is_empty() {
            "Type a character name above and choose Use character, or open the overlay while playing that character.".into()
        } else {
            self.progress.report()
        };
        if window_text(self.report) != report {
            label(self.report, &report);
        }
        label(
            self.helper,
            if attempting && !self.later {
                "After the altar grants points, select your new total and choose Record altar claim. Choose Failed attempt if the run ended before the grant."
            } else {
                "Points change when you record an altar claim or correct the total."
            },
        );
    }

    pub(super) fn command(&mut self, id: u16, notification: u32) -> Option<()> {
        if !self.supported() {
            return None;
        }
        if (id, notification) == (LATER_TIERS, BN_CLICKED) {
            self.later = !self.later;
            return Some(());
        }
        let selection =
            |handle| usize::try_from(unsafe { SendMessageW(handle, CB_GETCURSEL, 0, 0) }).ok();
        if (id, notification) == (TOTAL, CBN_SELCHANGE) {
            self.draft_total = *TOTALS.get(selection(self.total)?)?;
            return Some(());
        }
        let change = match (id, notification) {
            (TRIAL, CBN_SELCHANGE) => {
                let Some(trial) = selection(self.path)
                    .and_then(|index| index.checked_sub(1))
                    .and_then(|index| Trial::ALL.get(index))
                else {
                    return Some(());
                };
                Change::Choose(*trial)
            }
            (ADVANCE, BN_CLICKED) => Change::Advance(self.draft_total),
            (FAIL, BN_CLICKED) => Change::Fail,
            (DEFER, BN_CLICKED) => Change::ToggleDeferred,
            (CORRECT, BN_CLICKED) => Change::Correct(self.draft_total),
            _ => return None,
        };
        if !self.read_error && !self.actor.is_empty() {
            match ascendancy::edit(self.profile.as_deref()?, &self.actor, change) {
                Ok((progress, status)) => {
                    self.progress = progress;
                    self.draft_total = progress.points;
                    self.status = status.into();
                }
                Err(error) => self.status = format!("Trial progress unchanged. {error}"),
            }
        }
        Some(())
    }
}
