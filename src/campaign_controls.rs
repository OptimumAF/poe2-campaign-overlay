use super::*;
use crate::campaign_browser::{self, ReportTarget, Snapshot};

pub(super) const QUERY: u16 = 756;
pub(super) const ACT: u16 = 757;
pub(super) const CURRENT: u16 = 758;
pub(super) const RECAP: u16 = 759;
pub(super) const REVEAL: u16 = 760;
pub(super) const RESULTS: u16 = 761;
pub(super) const DETAIL: u16 = 762;
pub(super) const REPORT: u16 = 801;
pub(super) const CORRECTION: u16 = 802;
pub(super) const COPY_REPORT: u16 = 803;

#[derive(Clone, Copy, Eq, PartialEq)]
enum View {
    Current,
    Recap,
    Results,
}

pub(super) struct BrowserControls {
    window: HWND,
    context: HWND,
    query: HWND,
    act: HWND,
    current: HWND,
    recap: HWND,
    reveal: HWND,
    count: HWND,
    results: HWND,
    detail: HWND,
    report: HWND,
    correction: HWND,
    copy_report: HWND,
    draft: Option<ReportTarget>,
    snapshot: Option<Snapshot>,
    pub(super) using_overlay: bool,
    view: View,
    revealed: bool,
    acts: Vec<u8>,
    matches: Vec<usize>,
    selected: Option<String>,
    status: String,
}

impl BrowserControls {
    pub(super) fn new(window: HWND) -> io::Result<Self> {
        let field = |class, id, rect, style| control(window, class, "", rect, id, style);
        let button = |id, text, rect| {
            control(
                window,
                w!("BUTTON"),
                text,
                rect,
                id,
                WS_TABSTOP | BS_OWNERDRAW as u32,
            )
        };
        let context = field(w!("STATIC"), 0, (222, 112, 421, 20), 0)?;
        let query = field(
            w!("EDIT"),
            QUERY,
            (222, 162, 391, 29),
            WS_TABSTOP | ES_AUTOHSCROLL as u32,
        )?;
        unsafe { SendMessageW(query, EM_SETLIMITTEXT, 128, 0) };
        let act = field(
            w!("COMBOBOX"),
            ACT,
            (629, 162, 188, 190),
            WS_TABSTOP | CBS_DROPDOWNLIST as u32,
        )?;
        let current = button(CURRENT, "Current objective", (222, 204, 171, 31))?;
        let recap = button(RECAP, "Session recap", (403, 204, 140, 31))?;
        let reveal = button(REVEAL, "Reveal guide details", (627, 204, 190, 31))?;
        let count = field(w!("STATIC"), 0, (222, 249, 595, 19), 0)?;
        let results = field(
            w!("LISTBOX"),
            RESULTS,
            (222, 272, 595, 119),
            WS_TABSTOP | WS_VSCROLL | LBS_NOTIFY as u32 | LBS_NOINTEGRALHEIGHT as u32,
        )?;
        let detail = field(
            w!("EDIT"),
            DETAIL,
            (222, 417, 595, 167),
            WS_TABSTOP | WS_VSCROLL | (ES_MULTILINE | ES_AUTOVSCROLL | ES_READONLY) as u32,
        )?;
        let report = button(REPORT, "Report this step", (630, 390, 187, 25))?;
        let copy_report = button(COPY_REPORT, "Copy report", (222, 390, 159, 25))?;
        let correction = field(
            w!("EDIT"),
            CORRECTION,
            (222, 203, 595, 175),
            WS_TABSTOP | WS_VSCROLL | (ES_MULTILINE | ES_AUTOVSCROLL) as u32,
        )?;
        unsafe { SendMessageW(correction, EM_SETLIMITTEXT, 600, 0) };
        Ok(Self {
            window,
            context,
            query,
            act,
            current,
            recap,
            reveal,
            count,
            results,
            detail,
            report,
            correction,
            copy_report,
            draft: None,
            snapshot: None,
            using_overlay: false,
            view: View::Current,
            revealed: false,
            acts: Vec::new(),
            matches: Vec::new(),
            selected: None,
            status: String::new(),
        })
    }

    pub(super) fn first(&self) -> HWND {
        if self.draft.is_some() {
            self.correction
        } else if self.masked() {
            self.reveal
        } else {
            self.query
        }
    }

    pub(super) fn load_saved(&mut self, path: Option<&std::path::Path>, actor: Option<&str>) {
        let source_changed = self.using_overlay;
        self.using_overlay = false;
        match campaign_browser::offline(path, actor) {
            Ok(snapshot) => {
                self.sync(snapshot);
                if source_changed {
                    self.render_detail();
                }
            }
            Err(error) => {
                self.snapshot = None;
                self.status = format!("Could not open saved campaign guide. {error}");
                self.render();
            }
        }
    }

    pub(super) fn enter(&mut self, path: Option<&std::path::Path>, actor: Option<&str>) {
        self.revealed = false;
        self.draft = None;
        self.view = View::Current;
        self.selected = None;
        self.load_saved(path, actor);
        self.render();
    }

    pub(super) fn sync_live(&mut self, snapshot: Snapshot) {
        let source_changed = !self.using_overlay;
        self.using_overlay = true;
        self.sync(snapshot);
        if source_changed {
            self.render_detail();
        }
    }

    fn sync(&mut self, snapshot: Snapshot) {
        if self.snapshot.as_ref() == Some(&snapshot) {
            return;
        }
        let context_changed = self.snapshot.as_ref().is_none_or(|prior| {
            prior.character != snapshot.character
                || prior.edition != snapshot.edition
                || prior.version != snapshot.version
                || prior.spoiler_light != snapshot.spoiler_light
        });
        self.snapshot = Some(snapshot);
        if context_changed {
            self.revealed = false;
            self.view = View::Current;
            self.selected = None;
        }
        self.render();
    }

    pub(super) fn status(&self) -> &str {
        &self.status
    }

    pub(super) fn reveal_title(&self) -> &'static str {
        if self.revealed {
            "Hide guide details"
        } else {
            "Reveal guide details"
        }
    }

    pub(super) fn report_title(&self) -> &'static str {
        if self.draft.is_some() {
            "Back to guide"
        } else {
            "Report this step"
        }
    }

    pub(super) fn paint(&self, dc: HDC) {
        if self.draft.is_some() {
            draw_text(
                dc,
                box_at(222, 145, 817, 171),
                "Report this step",
                BODY,
                18,
                Font::Label,
                DT_SINGLELINE,
            );
            draw_text(
                dc,
                box_at(222, 178, 817, 199),
                "Describe what you saw and what the guide should say.",
                BODY,
                14,
                Font::Body,
                DT_SINGLELINE,
            );
            return;
        }
        for (text, left) in [("Search the campaign", 222), ("Act", 629)] {
            draw_text(
                dc,
                box_at(left, 142, 817, 160),
                text,
                BODY,
                14,
                Font::Label,
                DT_SINGLELINE,
            );
        }
    }

    pub(super) fn show(&self, visible: bool) {
        for handle in [self.context, self.detail, self.report] {
            set_visible(handle, visible);
        }
        for handle in [
            self.query,
            self.act,
            self.current,
            self.recap,
            self.count,
            self.results,
        ] {
            set_visible(handle, visible && self.draft.is_none());
        }
        set_visible(self.correction, visible && self.draft.is_some());
        set_visible(self.copy_report, visible && self.draft.is_some());
        set_visible(
            self.reveal,
            visible
                && self.draft.is_none()
                && self
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.spoiler_light),
        );
    }

    fn masked(&self) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.spoiler_light)
            && !self.revealed
    }

    fn act_values(&self) -> Vec<u8> {
        self.snapshot.as_ref().map_or_else(Vec::new, |snapshot| {
            snapshot
                .entries
                .iter()
                .filter(|entry| entry.act > 0)
                .map(|entry| entry.act)
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect()
        })
    }

    fn selected_act(&self) -> Option<u8> {
        let selection = unsafe { SendMessageW(self.act, CB_GETCURSEL, 0, 0) };
        let selected = usize::try_from(selection - 1).ok()?;
        self.acts.get(selected).copied()
    }

    fn refresh_acts(&mut self) {
        let acts = self.act_values();
        if acts == self.acts && unsafe { SendMessageW(self.act, CB_GETCOUNT, 0, 0) } > 0 {
            return;
        }
        self.acts = acts;
        unsafe { SendMessageW(self.act, CB_RESETCONTENT, 0, 0) };
        combo_add(self.act, "All acts");
        for number in &self.acts {
            combo_add(self.act, &format!("Act {number}"));
        }
        unsafe { SendMessageW(self.act, CB_SETCURSEL, 0, 0) };
    }

    fn render(&mut self) {
        self.refresh_acts();
        let masked = self.masked();
        let ready = self.snapshot.is_some();
        let browsing = self.draft.is_none();
        for handle in [self.query, self.act, self.results] {
            unsafe { EnableWindow(handle, i32::from(ready && !masked && browsing)) };
        }
        for handle in [self.current, self.recap, self.reveal] {
            unsafe { EnableWindow(handle, i32::from(browsing)) };
        }
        label(
            self.context,
            &self.snapshot.as_ref().map_or_else(
                || "Campaign guide unavailable".into(),
                |snapshot| {
                    let route = if snapshot.edition == "full-release"
                        && !snapshot.version.contains("correction r")
                    {
                        "Full Release 1.0 · provisional".to_owned()
                    } else {
                        snapshot.version.clone()
                    };
                    format!(
                        "{}  ·  {route}",
                        snapshot
                            .character
                            .as_deref()
                            .unwrap_or("No character selected")
                    )
                },
            ),
        );
        let title = self.reveal_title();
        if window_text(self.reveal) != title {
            label(self.reveal, title);
            unsafe { InvalidateRect(self.reveal, null(), 0) };
        }
        if self.draft.is_some() {
            self.render_detail();
            return;
        }
        let query = window_text(self.query);
        self.matches = self.snapshot.as_ref().map_or_else(Vec::new, |snapshot| {
            snapshot.search(&query, self.selected_act(), self.revealed)
        });
        unsafe { SendMessageW(self.results, LB_RESETCONTENT, 0, 0) };
        if let Some(snapshot) = &self.snapshot {
            for index in &self.matches {
                let name = wide(&snapshot.entries[*index].caption());
                unsafe { SendMessageW(self.results, LB_ADDSTRING, 0, name.as_ptr() as LPARAM) };
            }
            if self.view == View::Results {
                let matching = self.selected.as_deref().and_then(|key| {
                    self.matches
                        .iter()
                        .position(|index| snapshot.entries[*index].key == key)
                });
                if let Some(index) = matching.or_else(|| (!self.matches.is_empty()).then_some(0)) {
                    unsafe { SendMessageW(self.results, LB_SETCURSEL, index, 0) };
                    self.selected = Some(snapshot.entries[self.matches[index]].key.clone());
                }
            }
        }
        let count = if masked {
            "Spoiler light · Reveal details to browse or search this route.".into()
        } else if !ready {
            "The campaign index needs a readable route.".into()
        } else if self.matches.is_empty() {
            "No matches".into()
        } else if query.trim().is_empty() {
            format!(
                "{} zones · Choose one to see its objectives",
                self.matches.len()
            )
        } else if self.matches.len() == 1 {
            "1 match".into()
        } else {
            format!("{} matches", self.matches.len())
        };
        label(self.count, &count);
        self.render_detail();
    }

    fn render_detail(&mut self) {
        if let Some(target) = &self.draft {
            let correction = window_text(self.correction);
            label(self.detail, &target.draft(&correction));
            self.status = "Review the draft below your correction before copying it.".into();
            unsafe { EnableWindow(self.copy_report, i32::from(!correction.trim().is_empty())) };
            return;
        }
        unsafe { EnableWindow(self.report, i32::from(self.report_target().is_some())) };
        let Some(snapshot) = &self.snapshot else {
            label(
                self.detail,
                "Reopen Campaign Guide to retry, or use Campaign Edition to select a bundled route.",
            );
            return;
        };
        let current = &snapshot.current;
        let masked = self.masked();
        self.status = if self.using_overlay {
            "The guide uses the running overlay's campaign and character.".into()
        } else {
            "Offline guide · Showing the local campaign and saved progress.".into()
        };
        let report = match self.view {
            View::Current if masked => format!(
                "Current objective · Act {}\r\n\r\n{}\r\n\r\nReveal guide details to see the area and destination.", current.act, current.masked_task
            ),
            View::Current => {
                let area = if current.act == 0 { current.area.clone() } else { format!("Act {} · {}", current.act, current.area) };
                let mut lines = vec![format!("{} · {area}", current.mode), current.task.clone()];
                if let Some(destination) = &current.destination {
                    lines.push(format!("Destination · {destination}"));
                }
                lines.join("\r\n\r\n")
            }
            View::Recap if masked => "Session recap\r\n\r\nReveal guide details to see the last confirmed objective, next destination and pending town errand.".into(),
            View::Recap => snapshot.resume.as_ref().map_or_else(
                || "No saved session for this character yet. Follow a supported area or select a saved character in Permanent Rewards.".into(),
                |resume| format!(
                    "Session recap · {}\r\n\r\nLast confirmed · {}\r\n\r\nNext destination · {}\r\n\r\nPending town errand · {}",
                    resume.character,
                    resume.last.as_deref().unwrap_or("None recorded"),
                    resume.next.as_deref().unwrap_or("Check the current objective"),
                    resume.errand.as_deref().unwrap_or("None recorded"),
                ),
            ),
            View::Results => snapshot.entries.iter().find(|entry| self.selected.as_deref() == Some(entry.key.as_str()))
                .filter(|entry| self.matches.iter().any(|index| snapshot.entries[*index].key == entry.key))
                .map_or_else(
                    || "Try a shorter name or choose All acts.".into(),
                    |entry| format!("{}\r\n\r\n{}", entry.caption(), entry.detail),
                ),
        };
        if window_text(self.detail) != report {
            label(self.detail, &report);
        }
    }

    fn report_target(&self) -> Option<ReportTarget> {
        if self.masked() {
            return None;
        }
        let snapshot = self.snapshot.as_ref()?;
        match self.view {
            View::Current => snapshot.report_target(None),
            View::Results => snapshot
                .entries
                .iter()
                .find(|entry| self.selected.as_deref() == Some(entry.key.as_str()))
                .and_then(|entry| snapshot.report_target(Some(entry))),
            View::Recap => None,
        }
    }

    fn toggle_report(&mut self) -> Option<()> {
        let closing = self.draft.is_some();
        self.draft = if closing {
            None
        } else {
            Some(self.report_target()?)
        };
        label(self.report, self.report_title());
        label(self.correction, "");
        self.render();
        self.show(true);
        unsafe {
            SetFocus(if closing {
                self.report
            } else {
                self.correction
            });
            InvalidateRect(self.window, null(), 0);
        }
        Some(())
    }

    pub(super) fn command(&mut self, id: u16, notification: u32) -> Option<()> {
        match (id, notification) {
            (REPORT, BN_CLICKED) => return self.toggle_report(),
            (CORRECTION, EN_CHANGE) if self.draft.is_some() => {
                self.render_detail();
                return Some(());
            }
            (COPY_REPORT, BN_CLICKED) if self.draft.is_some() => {
                let correction = window_text(self.correction);
                if correction.trim().is_empty() {
                    return None;
                }
                let report = self.draft.as_ref()?.draft(&correction);
                self.status = match ItemClipboard::copy_unicode(self.window, &report) {
                    Ok(()) => {
                        "Report copied. Paste it where you want to share the correction.".into()
                    }
                    Err(error) => format!("Could not copy the report. {error}"),
                };
                return Some(());
            }
            _ if self.draft.is_some() => return None,
            _ => {}
        }
        match (id, notification) {
            (CURRENT | RECAP, BN_CLICKED) => {
                self.view = if id == CURRENT {
                    View::Current
                } else {
                    View::Recap
                };
                unsafe { SendMessageW(self.results, LB_SETCURSEL, usize::MAX, 0) };
                self.selected = None;
            }
            (REVEAL, BN_CLICKED)
                if self
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.spoiler_light) =>
            {
                self.revealed = !self.revealed;
                if self.masked() && self.view == View::Results {
                    self.view = View::Current;
                }
                self.render();
                set_visible(self.reveal, true);
                unsafe { InvalidateRect(self.window, null(), 0) };
                return Some(());
            }
            (QUERY, EN_CHANGE) | (ACT, CBN_SELCHANGE) if !self.masked() => {
                self.view = View::Results;
                self.selected = None;
                self.render();
                return Some(());
            }
            (RESULTS, LBN_SELCHANGE) if !self.masked() => {
                self.view = View::Results;
                let index =
                    usize::try_from(unsafe { SendMessageW(self.results, LB_GETCURSEL, 0, 0) })
                        .ok()?;
                self.selected = self
                    .snapshot
                    .as_ref()
                    .zip(self.matches.get(index))
                    .map(|(snapshot, index)| snapshot.entries[*index].key.clone());
            }
            _ => return None,
        }
        self.render_detail();
        Some(())
    }
}
