use super::*;
use crate::{
    reward_catalog,
    reward_cleanup::{self, BENEFITS, Candidate, Plans, Trip},
};

pub(super) const OPEN: u16 = 720;
pub(super) const ACT: u16 = 721;
pub(super) const BENEFIT: u16 = 722;
pub(super) const TRIP: u16 = 723;
pub(super) const REPORT: u16 = 724;
pub(super) const ALTERNATIVE: u16 = 725;
pub(super) const PIN: u16 = 726;
pub(super) const CLAIM: u16 = 727;
pub(super) const PAUSE: u16 = 728;
pub(super) const CANCEL: u16 = 729;
pub(super) const BACK: u16 = 730;

pub(super) struct CleanupControls {
    path: Option<PathBuf>,
    plans: Plans,
    load_failed: bool,
    proposals: Vec<Candidate>,
    saved_title: Option<String>,
    character: Option<String>,
    act: HWND,
    benefit: HWND,
    picker: HWND,
    report: HWND,
    alternative: HWND,
    pin: HWND,
    claim: HWND,
    pause: HWND,
    cancel: HWND,
    back: HWND,
    context: HWND,
    summary: HWND,
    trip_label: HWND,
    pub(super) status: String,
}

fn selection(combo: HWND) -> Option<usize> {
    usize::try_from(unsafe { SendMessageW(combo, CB_GETCURSEL, 0, 0) }).ok()
}

impl CleanupControls {
    pub(super) fn new(
        window: HWND,
        path: Option<PathBuf>,
        groups: reward_catalog::Groups,
    ) -> io::Result<Self> {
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
        let context = control(window, w!("STATIC"), "", (222, 111, 595, 21), 0, 0)?;
        let summary = control(window, w!("STATIC"), "", (222, 139, 595, 24), 0, 0)?;
        let act = combo(ACT, (222, 174, 252, 190))?;
        combo_add(act, "All acts");
        for (title, _) in groups {
            combo_add(act, title);
        }
        let benefit = combo(BENEFIT, (487, 174, 330, 190))?;
        for title in BENEFITS {
            combo_add(benefit, title);
        }
        unsafe {
            SendMessageW(act, CB_SETCURSEL, 0, 0);
            SendMessageW(benefit, CB_SETCURSEL, 0, 0);
        }
        Ok(Self {
            path,
            plans: Plans::default(),
            load_failed: false,
            proposals: Vec::new(),
            saved_title: None,
            character: None,
            act,
            benefit,
            context,
            summary,
            trip_label: control(
                window,
                w!("STATIC"),
                "Unconfirmed rewards and saved trip",
                (222, 209, 595, 20),
                0,
                0,
            )?,
            picker: combo(TRIP, (222, 232, 595, 190))?,
            report: control(
                window,
                w!("EDIT"),
                "",
                (222, 267, 595, 193),
                REPORT,
                WS_TABSTOP | WS_VSCROLL | (ES_MULTILINE | ES_AUTOVSCROLL | ES_READONLY) as u32,
            )?,
            alternative: control(
                window,
                w!("BUTTON"),
                "Show an alternate start",
                (222, 471, 595, 28),
                ALTERNATIVE,
                WS_TABSTOP | BS_CHECKBOX as u32,
            )?,
            pin: button(PIN, "Pin trip to HUD", (222, 509, 132, 32))?,
            claim: button(CLAIM, "Record stop claimed", (363, 509, 158, 32))?,
            pause: button(PAUSE, "Defer trip", (530, 509, 126, 32))?,
            cancel: button(CANCEL, "Clear trip", (665, 509, 152, 32))?,
            back: button(BACK, "Back to Permanent Rewards", (222, 551, 211, 31))?,
            status: String::new(),
        })
    }

    pub(super) fn show(&self, visible: bool) {
        for widget in [
            self.context,
            self.summary,
            self.act,
            self.benefit,
            self.trip_label,
            self.picker,
            self.report,
            self.alternative,
            self.pin,
            self.claim,
            self.pause,
            self.cancel,
            self.back,
        ] {
            set_visible(widget, visible);
        }
    }

    pub(super) fn first(&self, has_character: bool) -> HWND {
        if has_character { self.act } else { self.back }
    }

    pub(super) fn open(&mut self) {
        self.character = None;
        self.status.clear();
        if let Some(path) = &self.path {
            match Plans::load(path) {
                Ok(plans) => {
                    self.plans = plans;
                    self.load_failed = false;
                }
                Err(error) => {
                    self.load_failed = true;
                    self.status = format!("Could not read saved cleanup trips. {error}");
                }
            }
        }
    }

    fn saved(&self) -> Option<&Trip> {
        self.plans.get(self.character.as_deref()?)
    }

    fn saved_selected(&self) -> bool {
        self.saved().is_some() && selection(self.picker) == Some(0)
    }

    fn draft(&self) -> Option<Trip> {
        let index = selection(self.picker)?.checked_sub(usize::from(self.saved().is_some()))?;
        let alternative = unsafe { SendMessageW(self.alternative, BM_GETCHECK, 0, 0) != 0 };
        Some(Trip::from_candidate(
            self.proposals.get(index)?,
            alternative,
        ))
    }

    pub(super) fn render(&mut self, checklist: &Checklist, groups: reward_catalog::Groups) {
        let actor = checklist.active_name().map(str::to_owned);
        let actor_changed = self.character != actor;
        let previous = window_text(self.picker);
        self.character = actor;
        label(
            self.context,
            &self.character.as_ref().map_or_else(
                || "Choose a character in Permanent Rewards to plan a trip.".into(),
                |name| format!("Cleanup trip for {name}"),
            ),
        );
        let act = selection(self.act).and_then(|index| index.checked_sub(1));
        let benefit = selection(self.benefit).unwrap_or_default();
        let mut confirmed = 0;
        let mut unknown_choice = 0;
        let mut total = 0;
        for reward in reward_cleanup::matching(groups, act, benefit) {
            total += 1;
            if let Some(claim) = checklist.confirmation(reward.id) {
                confirmed += 1;
                unknown_choice +=
                    usize::from(!reward.choices.is_empty() && claim.benefit.is_none());
            }
        }
        label(
            self.summary,
            &format!(
                "{confirmed}/{total} confirmed in this filter · {unknown_choice} with choice unknown"
            ),
        );
        let offered = if self.character.is_some() {
            reward_cleanup::candidates(groups, act, benefit, |id| checklist.checked(id))
        } else {
            Vec::new()
        };
        let saved = self
            .saved()
            .map(|trip| format!("Saved trip · {}", trip.name));
        if actor_changed || offered != self.proposals || saved != self.saved_title {
            self.proposals = offered;
            self.saved_title = saved;
            unsafe { SendMessageW(self.picker, CB_RESETCONTENT, 0, 0) };
            let mut index = 0;
            let options = self
                .saved_title
                .as_deref()
                .into_iter()
                .chain(self.proposals.iter().map(|trip| trip.name));
            for (row, title) in options.enumerate() {
                combo_add(self.picker, title);
                if !actor_changed && title == previous {
                    index = row;
                }
            }
            unsafe { SendMessageW(self.picker, CB_SETCURSEL, index, 0) };
        }
        let saved = self.saved_selected();
        let draft = self.draft();
        let trip = if saved { self.saved() } else { draft.as_ref() };
        let next = trip.and_then(|trip| trip.pending(|id| checklist.checked(id)).next());
        let existing = self.saved();
        let can_save = self.path.is_some() && !self.load_failed;
        let pause_title = if existing.is_some_and(|trip| trip.deferred) {
            "Resume trip"
        } else {
            "Defer trip"
        };
        label(self.pause, pause_title);
        for (widget, enabled) in [
            (self.act, self.character.is_some()),
            (self.benefit, self.character.is_some()),
            (self.picker, trip.is_some()),
            (
                self.alternative,
                draft.as_ref().is_some_and(|trip| {
                    trip.stops
                        .iter()
                        .any(|id| reward_cleanup::directions(id).is_some())
                }),
            ),
            (self.pin, can_save && draft.is_some() && existing.is_none()),
            (self.claim, can_save && saved && next.is_some()),
            (self.pause, can_save && saved && next.is_some()),
            (self.cancel, can_save && saved),
        ] {
            unsafe { EnableWindow(widget, i32::from(enabled)) };
        }
        let report = match trip {
            Some(trip) => {
                let context = if self.path.is_none() {
                    "Desktop preview · Open regular Settings to pin a trip."
                } else if !saved && existing.is_some() {
                    "Open Saved trip and choose Clear trip before pinning another."
                } else if groups.len() == 6 {
                    "Acts 1–6 · Check the map marker before confirming a permanent reward."
                } else {
                    "Early Access 0.5.5 directions."
                };
                format!("{context}\r\n{}", Self::instructions(trip, checklist, saved))
            }
            None if self.character.is_none() => "Select or enter a character on the checklist. Progress and trips are saved for that character.".into(),
            None => "No unconfirmed rewards match these filters. Try All acts and All benefits to check the rest of the campaign.".into(),
        };
        if window_text(self.report) != report {
            label(self.report, &report);
        }
    }

    fn instructions(trip: &Trip, checklist: &Checklist, saved: bool) -> String {
        let next = trip
            .pending(|id| checklist.checked(id))
            .next()
            .map(|(index, _)| index);
        let mut sections = Vec::new();
        sections.push(
            if !saved {
                "Preview · Pin this trip to keep the next stop on the HUD."
            } else if next.is_none() {
                "Trip complete · Your previous guide is restored."
            } else if trip.deferred {
                "Deferred · Resume this trip whenever you are ready."
            } else {
                "Pinned · The HUD shows the first unconfirmed stop."
            }
            .to_owned(),
        );
        for (index, reward) in trip
            .stops
            .iter()
            .enumerate()
            .filter_map(|(index, id)| Some((index, reward_catalog::by_id(id)?)))
        {
            let state = match checklist.confirmation(reward.id) {
                Some(receipt) if !reward.choices.is_empty() => {
                    let benefit = reward
                        .choices
                        .iter()
                        .find(|choice| Some(choice.id) == receipt.benefit)
                        .map_or("Choice unknown", |choice| choice.title);
                    format!("{} · {benefit}", receipt.source.label())
                }
                Some(receipt) => receipt.source.label().to_owned(),
                None if next == Some(index) => "Next stop".into(),
                None => "Unconfirmed".into(),
            };
            let mut lines = vec![
                format!("{}. {} · {state}", index + 1, reward.source),
                reward.effect.into(),
            ];
            if !checklist.checked(reward.id) {
                if let Some(route) = reward_cleanup::directions(reward.id) {
                    if trip.via_alternative {
                        lines.push(format!("Alternate start · {}", route.alternative));
                    } else {
                        lines.push(format!(
                            "Waypoint · {}. Unlock status unknown. {}",
                            route.waypoint, route.alternative
                        ));
                    }
                    lines.push(route.claim.into());
                } else {
                    lines.push("Waypoint route unverified. Open the act map, locate this reward, and choose an unlocked waypoint.".into());
                }
            }
            sections.push(lines.join("\r\n"));
        }
        sections.push("If the log is incomplete, inspect the reward marker on the act map and check your inventory for an unused quest item. Record the stop only after the permanent effect applies. Use Permanent Rewards to record a choice.".into());
        sections.join("\r\n\r\n")
    }

    fn write(&mut self, name: &str, trip: Option<Trip>) -> io::Result<()> {
        let mut plans = self.plans.clone();
        plans.set(name, trip);
        if let Some(path) = &self.path {
            plans.save(path)?;
        }
        self.plans = plans;
        Ok(())
    }

    pub(super) fn command(
        &mut self,
        checklist: &mut Checklist,
        id: u16,
        notification: u32,
    ) -> Option<()> {
        match (id, notification) {
            (ACT | BENEFIT | TRIP, CBN_SELCHANGE) => return Some(()),
            (ALTERNATIVE, BN_CLICKED) => {
                let checked = unsafe { SendMessageW(self.alternative, BM_GETCHECK, 0, 0) } != 0;
                unsafe { SendMessageW(self.alternative, BM_SETCHECK, usize::from(!checked), 0) };
                return Some(());
            }
            (PIN | CLAIM | PAUSE | CANCEL, BN_CLICKED) => {}
            _ => return None,
        }
        if self.path.is_none() || self.load_failed {
            return None;
        }
        let name = self.character.clone()?;
        let result = match id {
            PIN if self.saved().is_none() => {
                let draft = self.draft()?;
                self.write(&name, Some(draft)).map(|()| {
                    unsafe { SendMessageW(self.picker, CB_SETCURSEL, usize::MAX, 0) };
                    "Trip pinned. Open the campaign HUD to follow it."
                })
            }
            CLAIM if self.saved_selected() => {
                let (_, next) = self.saved()?.pending(|id| checklist.checked(id)).next()?;
                checklist
                    .toggle(next.id)
                    .map(|()| "Stop recorded for this character.")
            }
            PAUSE if self.saved_selected() => {
                let mut trip = self.saved()?.clone();
                trip.deferred = !trip.deferred;
                let message = if trip.deferred {
                    "Trip deferred and saved."
                } else {
                    "Trip resumed on the HUD."
                };
                self.write(&name, Some(trip)).map(|()| message)
            }
            CANCEL if self.saved_selected() => self
                .write(&name, None)
                .map(|()| "Trip cleared. Reward confirmations were kept."),
            _ => return None,
        };
        self.status = match result {
            Ok(message) => message.into(),
            Err(error) => format!("Could not save the cleanup change. {error}"),
        };
        Some(())
    }
}

pub(super) fn button(id: u16) -> bool {
    matches!(id, OPEN | PIN | CLAIM | PAUSE | CANCEL | BACK)
}
