use super::*;
use crate::town_errands::{
    CONFIRM_MESSAGE, Confirmation, NAME_LIMIT, Scope, Search, Searches, Visit,
};

pub(super) const HAND_INS: u16 = 700;
pub(super) const CONFIRM: u16 = 701;
pub(super) const SEARCH_SCOPE: u16 = 702;
pub(super) const SAVED_SEARCH: u16 = 703;
pub(super) const SEARCH_NAME: u16 = 704;
pub(super) const SEARCH_TEXT: u16 = 705;
pub(super) const SAVE_SEARCH: u16 = 706;
pub(super) const COPY_SEARCH: u16 = 707;
pub(super) const DEFER_SEARCH: u16 = 708;
pub(super) const BACK_TO_HUD: u16 = 709;
pub(super) const REPORT: u16 = 710;
const MAX_ACT: u8 = 6;

pub(super) struct TownControls {
    window: HWND,
    path: Option<PathBuf>,
    context: HWND,
    report: HWND,
    hand_ins: HWND,
    confirm: HWND,
    next: HWND,
    scope: HWND,
    saved: HWND,
    name: HWND,
    text: HWND,
    save: HWND,
    copy: HWND,
    defer: HWND,
    back: HWND,
    character: Option<String>,
    build: Option<(String, Scope)>,
    visit: Option<Visit>,
    last_act: Option<u8>,
    records: Vec<Search>,
    pub(super) status: String,
}

impl TownControls {
    pub(super) fn new(window: HWND, path: Option<PathBuf>) -> io::Result<Self> {
        let static_text = |bounds| control(window, w!("STATIC"), "", bounds, 0, 0);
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
        let result = Self {
            window,
            path,
            context: static_text((222, 112, 594, 21))?,
            report: control(
                window,
                w!("EDIT"),
                "",
                (222, 140, 595, 119),
                REPORT,
                WS_TABSTOP | WS_VSCROLL | (ES_MULTILINE | ES_AUTOVSCROLL | ES_READONLY) as u32,
            )?,
            hand_ins: combo(HAND_INS, (222, 270, 416, 145))?,
            confirm: button(CONFIRM, "Mark hand-in done", (647, 269, 170, 28))?,
            next: static_text((222, 309, 595, 21))?,
            scope: combo(SEARCH_SCOPE, (222, 394, 204, 180))?,
            saved: combo(SAVED_SEARCH, (438, 394, 379, 170))?,
            name: edit(SEARCH_NAME, (222, 449, 203, 29))?,
            text: edit(SEARCH_TEXT, (438, 449, 379, 29))?,
            save: button(SAVE_SEARCH, "Save search", (222, 489, 117, 31))?,
            copy: button(COPY_SEARCH, "Copy saved text", (349, 489, 142, 31))?,
            defer: button(DEFER_SEARCH, "Defer", (501, 489, 112, 31))?,
            back: button(BACK_TO_HUD, "Back to HUD", (695, 555, 122, 29))?,
            character: None,
            build: None,
            visit: None,
            last_act: None,
            records: Vec::new(),
            status: String::new(),
        };
        unsafe {
            SendMessageW(result.name, EM_SETLIMITTEXT, NAME_LIMIT, 0);
            SendMessageW(
                result.text,
                EM_SETLIMITTEXT,
                crate::smart_rolling::STASH_GAME_LIMIT,
                0,
            );
        }
        result.reset_scopes(1);
        result.render_visit(None);
        Ok(result)
    }

    pub(super) fn enter(&mut self, linked: &Link, fallback: Option<&str>) {
        self.set_context(None, fallback, linked);
        self.reload_searches(None);
    }

    pub(super) fn set_context(
        &mut self,
        visit: Option<Visit>,
        character: Option<&str>,
        linked: &Link,
    ) {
        let actor = visit
            .as_ref()
            .and_then(|visit| visit.character.as_deref())
            .or(character)
            .filter(|name| crate::client_log::character_name(name));
        // Build fingerprints are calculated when the active build is supplied by the page.
        let build = linked
            .build
            .as_ref()
            .filter(|_| {
                actor.is_some_and(|name| {
                    linked.character.is_empty() || linked.character.eq_ignore_ascii_case(name)
                })
            })
            .map(|build| (build, build.name.as_str()));
        let scope_change = self.character.as_deref() != actor
            || self.build.as_ref().map(|(name, _)| name.as_str()) != build.map(|(_, name)| name);
        let act_change = visit
            .as_ref()
            .is_some_and(|visit| self.last_act != Some(visit.act));
        if scope_change {
            self.status.clear();
            self.character = actor.map(str::to_owned);
            self.build = build.and_then(|(build, name)| {
                quest_choices::build_key(build)
                    .ok()
                    .map(|key| (name.to_owned(), Scope::Build(key)))
            });
        }
        if act_change {
            self.last_act = visit.as_ref().map(|visit| visit.act);
        }
        if scope_change || act_change {
            self.reset_scopes(self.last_act.unwrap_or(1));
            self.reload_searches(None);
        }
        if self.visit != visit || scope_change {
            let prior = self.confirmation().map(|value| value.objective);
            self.visit = visit;
            self.render_visit(prior.as_deref());
        }
    }

    pub(super) fn refresh_build(&mut self, linked: &Link, fallback: Option<&str>) {
        self.build = None;
        self.enter(linked, fallback);
        self.reset_scopes(self.last_act.unwrap_or(1));
        self.reload_searches(None);
    }

    fn reset_scopes(&self, act: u8) {
        unsafe { SendMessageW(self.scope, CB_RESETCONTENT, 0, 0) };
        for act in 1..=MAX_ACT {
            combo_add(self.scope, &format!("Act {act}"));
        }
        if let Some((name, _)) = &self.build {
            combo_add(self.scope, &format!("Build · {name}"));
        }
        unsafe {
            SendMessageW(
                self.scope,
                CB_SETCURSEL,
                usize::from(act.clamp(1, MAX_ACT) - 1),
                0,
            )
        };
    }

    fn active_scope(&self) -> Option<Scope> {
        let index = unsafe { SendMessageW(self.scope, CB_GETCURSEL, 0, 0) };
        if (0..isize::from(MAX_ACT)).contains(&index) {
            return Some(Scope::Act(index as u8 + 1));
        }
        self.build.as_ref().map(|(_, scope)| scope.clone())
    }

    fn render_visit(&self, prior: Option<&str>) {
        let (context, report, next) = if let Some(visit) = &self.visit {
            let context = format!(
                "Act {} · {} · {}",
                visit.act,
                visit.title,
                visit
                    .character
                    .as_deref()
                    .unwrap_or("Shared campaign progress")
            );
            let report = if visit.errands.is_empty() {
                "No eligible hand-ins on this visit.".into()
            } else {
                visit
                    .errands
                    .iter()
                    .enumerate()
                    .map(|(index, errand)| {
                        let kind = if errand.optional { "Optional" } else { "Story" };
                        let contact = errand.contact.as_deref().unwrap_or(&visit.title);
                        format!("{}. {kind} · {contact}\r\n{}", index + 1, errand.action)
                    })
                    .collect::<Vec<_>>()
                    .join("\r\n\r\n")
            };
            let next = if let Some(next) = &visit.next {
                format!("Next destination · {next}")
            } else if visit.errands.iter().any(|errand| !errand.optional) {
                "Next · Finish the ready story hand-ins here.".into()
            } else {
                "Check the HUD for your next route step.".into()
            };
            (context, report, next)
        } else {
            let context = self.character.as_ref().map_or_else(
                || "No tracked town visit".into(),
                |name| format!("{name} · No tracked town visit"),
            );
            (context, "Enter a supported campaign town to see its outstanding hand-ins. You can prepare vendor searches here between visits.".into(), String::new())
        };
        label(self.context, &context);
        label(self.report, &report);
        label(self.next, &next);
        unsafe { SendMessageW(self.hand_ins, CB_RESETCONTENT, 0, 0) };
        label(self.back, self.back_title());
        let mut selected = 0;
        if let Some(visit) = &self.visit {
            for (index, errand) in visit.errands.iter().enumerate() {
                if prior == Some(&errand.id) {
                    selected = index;
                }
                combo_add(
                    self.hand_ins,
                    &format!(
                        "{}. {}",
                        index + 1,
                        errand.contact.as_deref().unwrap_or(&errand.action)
                    ),
                );
            }
        }
        let enabled = self
            .visit
            .as_ref()
            .is_some_and(|visit| !visit.errands.is_empty());
        if !enabled {
            combo_add(self.hand_ins, "No hand-ins available");
        }
        unsafe {
            SendMessageW(self.hand_ins, CB_SETCURSEL, selected, 0);
            EnableWindow(self.hand_ins, i32::from(enabled));
            EnableWindow(self.confirm, i32::from(enabled && self.path.is_some()));
        }
    }

    fn confirmation(&self) -> Option<Confirmation> {
        let visit = self.visit.as_ref()?;
        let index = unsafe { SendMessageW(self.hand_ins, CB_GETCURSEL, 0, 0) } as usize;
        let objective = &visit.errands.get(index)?.id;
        Some(Confirmation {
            area: visit.area.clone(),
            character: visit.character.clone(),
            objective: objective.clone(),
        })
    }

    fn confirm_selected(&mut self) -> io::Result<()> {
        let confirmation = self
            .confirmation()
            .ok_or_else(|| io::Error::other("Choose a ready hand-in."))?;
        let overlay = unsafe { FindWindowW(w!("CampaignOverlay"), null()) };
        let payload = serde_json::to_vec(&confirmation)?;
        let data = COPYDATASTRUCT {
            dwData: CONFIRM_MESSAGE,
            cbData: payload.len() as u32,
            lpData: payload.as_ptr().cast_mut().cast(),
        };
        let mut accepted = 0;
        let sent = if overlay.is_null() {
            0
        } else {
            unsafe {
                SendMessageTimeoutW(
                    overlay,
                    WM_COPYDATA,
                    self.window as usize,
                    &data as *const COPYDATASTRUCT as LPARAM,
                    SMTO_ABORTIFHUNG | SMTO_BLOCK,
                    150,
                    &mut accepted,
                )
            }
        };
        if sent == 0 || accepted == 0 {
            return Err(io::Error::other(
                "This hand-in is no longer available. Check the current town and character.",
            ));
        }
        self.status = if accepted == 2 {
            "Hand-in marked done in this session. The overlay will retry saving."
        } else {
            "Hand-in marked done for the active campaign profile."
        }
        .into();
        Ok(())
    }

    fn reload_searches(&mut self, selected_name: Option<&str>) {
        self.records.clear();
        if let (Some(path), Some(character), Some(scope)) =
            (&self.path, &self.character, self.active_scope())
        {
            match Searches::load(path) {
                Ok(searches) => self.records = searches.entries(character, &scope),
                Err(error) => self.status = format!("Could not read vendor searches. {error}"),
            }
        }
        let selected = self.records.iter().position(|search| {
            selected_name.is_some_and(|name| search.name.to_lowercase() == name.to_lowercase())
        });
        unsafe { SendMessageW(self.saved, CB_RESETCONTENT, 0, 0) };
        combo_add(self.saved, "New search");
        for search in &self.records {
            let title = if search.deferred {
                format!("Deferred · {}", search.name)
            } else {
                search.name.clone()
            };
            combo_add(self.saved, &title);
        }
        unsafe {
            SendMessageW(
                self.saved,
                CB_SETCURSEL,
                selected.map_or(0, |index| index + 1),
                0,
            )
        };
        self.render_search();
    }

    fn selected_search(&self) -> Option<&Search> {
        let index = unsafe { SendMessageW(self.saved, CB_GETCURSEL, 0, 0) };
        self.records.get(index.checked_sub(1)? as usize)
    }

    fn render_search(&self) {
        let search = self.selected_search();
        label(self.name, search.map_or("", |search| &search.name));
        label(self.text, search.map_or("", |search| &search.text));
        label(self.defer, self.defer_title());
        unsafe {
            EnableWindow(
                self.save,
                i32::from(self.path.is_some() && self.character.is_some()),
            );
            EnableWindow(
                self.copy,
                i32::from(search.is_some_and(|search| !search.deferred)),
            );
            EnableWindow(
                self.defer,
                i32::from(search.is_some() && self.path.is_some()),
            );
            InvalidateRect(self.defer, null(), 0);
        }
    }

    pub(super) fn back_title(&self) -> &'static str {
        if self.visit.is_some() {
            "Back to HUD"
        } else {
            "Close Settings"
        }
    }

    pub(super) fn defer_title(&self) -> &'static str {
        if self.selected_search().is_some_and(|search| search.deferred) {
            "Restore"
        } else {
            "Defer"
        }
    }

    fn update_searches(&mut self, id: u16) -> io::Result<()> {
        let path = self
            .path
            .as_deref()
            .ok_or_else(|| io::Error::other("Open installed Settings to save vendor searches."))?;
        let character = self
            .character
            .as_deref()
            .ok_or_else(|| io::Error::other("Choose a character in Permanent Rewards first."))?;
        let scope = self
            .active_scope()
            .ok_or_else(|| io::Error::other("Select an act or linked build."))?;
        let name = if id == SAVE_SEARCH {
            let name = window_text(self.name).trim().to_owned();
            Searches::update(path, |searches| {
                searches.save(character, scope, &name, &window_text(self.text))
            })?;
            self.status = "Vendor search saved for this character and scope.".into();
            name
        } else {
            let search = self
                .selected_search()
                .ok_or_else(|| io::Error::other("Choose a saved search."))?;
            let name = search.name.clone();
            let defer = !search.deferred;
            Searches::update(path, |searches| {
                searches.set_deferred(character, &scope, &name, defer)
            })?;
            self.status = if defer {
                "Shopping reminder deferred."
            } else {
                "Shopping reminder restored."
            }
            .into();
            name
        };
        self.reload_searches(Some(&name));
        Ok(())
    }

    pub(super) fn command(&mut self, id: u16, notification: u32) -> bool {
        let result = match (id, notification) {
            (SAVED_SEARCH, CBN_SELCHANGE) => {
                self.render_search();
                Ok(())
            }
            (SEARCH_SCOPE, CBN_SELCHANGE) => {
                self.reload_searches(None);
                Ok(())
            }
            (CONFIRM, BN_CLICKED) => self.confirm_selected(),
            (SAVE_SEARCH | DEFER_SEARCH, BN_CLICKED) => self.update_searches(id),
            (COPY_SEARCH, BN_CLICKED) => self.copy_search(ItemClipboard::copy_unicode),
            (BACK_TO_HUD, BN_CLICKED) => {
                unsafe { PostMessageW(self.window, WM_CLOSE, 0, 0) };
                Ok(())
            }
            _ => return false,
        };
        if let Err(error) = result {
            self.status = error.to_string();
        }
        true
    }

    pub(super) fn copy_search(
        &mut self,
        copy: impl FnOnce(HWND, &str) -> io::Result<()>,
    ) -> io::Result<()> {
        let search = self
            .selected_search()
            .filter(|search| !search.deferred)
            .ok_or_else(|| io::Error::other("Select an active saved search to copy."))?;
        copy(self.window, &search.text).map_err(|error| {
            io::Error::other(format!(
                "Could not copy vendor text. Try Copy saved text again. {error}"
            ))
        })?;
        self.status = "Vendor search copied. Paste it into the vendor search yourself.".into();
        Ok(())
    }

    pub(super) fn show(&self, visible: bool) {
        for widget in [
            self.context,
            self.report,
            self.hand_ins,
            self.confirm,
            self.next,
            self.scope,
            self.saved,
            self.name,
            self.text,
            self.save,
            self.copy,
            self.defer,
            self.back,
        ] {
            set_visible(widget, visible);
        }
    }

    pub(super) fn first(&self) -> HWND {
        self.report
    }

    pub(super) fn paint(&self, dc: HDC) {
        let heading = self.character.as_ref().map_or_else(
            || "Optional vendor searches".into(),
            |character| format!("Optional vendor searches · {character}"),
        );
        draw_text(
            dc,
            box_at(222, 343, 817, 369),
            &heading,
            BODY,
            18,
            Font::Label,
            DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        for (text, left, top, right, size) in [
            ("Search scope", 222, 373, 431, 13),
            ("Saved searches", 438, 373, 817, 13),
            ("Search name", 222, 429, 425, 13),
            ("Vendor search text · 50 max", 438, 429, 817, 13),
            (
                "Choose New search to add a reminder. Deferred searches stay available to restore.",
                222,
                531,
                817,
                13,
            ),
        ] {
            draw_text(
                dc,
                box_at(left, top, right, top + 23),
                text,
                if size == 18 { BODY } else { MUTED },
                size,
                Font::Label,
                DT_SINGLELINE,
            );
        }
    }
}
