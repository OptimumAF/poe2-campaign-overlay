use std::path::Path;

use super::*;
use crate::profile_backup::{self, Backup, Profile};
use windows_sys::Win32::UI::Controls::EM_SETREADONLY;

pub(super) const OPEN: u16 = 804;
pub(super) const BACK: u16 = 805;
pub(super) const LIST: u16 = 806;
const ARCHIVED: u16 = 807;
const USE: u16 = 808;
const ARCHIVE: u16 = 809;
const NEW: u16 = 810;
const BACKUP: u16 = 811;
const IMPORT: u16 = 812;
const RETURN: u16 = 813;
pub(super) const EDITION: u16 = 814;
pub(super) const LEAGUE: u16 = 815;
pub(super) const CHARACTER: u16 = 816;
pub(super) const RUN: u16 = 817;
pub(super) const NAME: u16 = 818;
const BUILD: u16 = 819;
const APPEARANCE: u16 = 820;
const SAVE: u16 = 821;
const CREATE: u16 = 822;
const RESTORE: u16 = 823;
const RESUME: u16 = 824;
const ASIDE: u16 = 825;
pub(super) const REPORT: u16 = 826;

pub(super) const BUTTONS: [u16; 13] = [
    OPEN, BACK, USE, ARCHIVE, NEW, BACKUP, IMPORT, RETURN, SAVE, CREATE, RESTORE, RESUME, ASIDE,
];

#[derive(Clone, Copy, Eq, PartialEq)]
enum View {
    List,
    Create,
    Backup,
    Restore,
}

pub(super) struct ProfileControls {
    progress: Option<PathBuf>,
    launch: HWND,
    back: HWND,
    return_to_list: HWND,
    list: HWND,
    archived: HWND,
    use_profile: HWND,
    archive: HWND,
    new: HWND,
    backup: HWND,
    import: HWND,
    resume: HWND,
    aside: HWND,
    edition: HWND,
    league: HWND,
    character: HWND,
    run: HWND,
    name: HWND,
    build: HWND,
    appearance: HWND,
    save: HWND,
    create: HWND,
    restore: HWND,
    report: HWND,
    view: View,
    entries: Vec<Profile>,
    candidate: Option<Backup>,
    pending: bool,
    show_archived: bool,
    pub(super) status: String,
}

impl ProfileControls {
    pub(super) fn new(window: HWND, progress: Option<PathBuf>) -> io::Result<Self> {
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
        let edit = |id, bounds, limit| {
            let handle = control(
                window,
                w!("EDIT"),
                "",
                bounds,
                id,
                WS_TABSTOP | ES_AUTOHSCROLL as u32,
            )?;
            unsafe { SendMessageW(handle, EM_SETLIMITTEXT, limit, 0) };
            Ok::<HWND, io::Error>(handle)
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
        let combo = |id, bounds| {
            control(
                window,
                w!("COMBOBOX"),
                "",
                bounds,
                id,
                WS_TABSTOP | CBS_DROPDOWNLIST as u32,
            )
        };
        let controls = Self {
            progress,
            launch: button(OPEN, "Campaign Profiles", (642, 110, 175, 25))?,
            back: button(BACK, "Campaign Edition", (642, 113, 175, 29))?,
            return_to_list: button(RETURN, "Back to profiles", (642, 113, 175, 29))?,
            list: combo(LIST, (222, 167, 419, 170))?,
            archived: check(ARCHIVED, "Show archived", (653, 169, 164, 28))?,
            use_profile: button(USE, "Use on next launch", (222, 205, 205, 30))?,
            archive: button(ARCHIVE, "Archive profile", (438, 205, 181, 30))?,
            new: button(NEW, "New run", (222, 259, 171, 31))?,
            backup: button(BACKUP, "Save backup", (405, 259, 176, 31))?,
            import: button(IMPORT, "Open backup", (593, 259, 224, 31))?,
            resume: button(RESUME, "Resume restore", (222, 305, 205, 30))?,
            aside: button(ASIDE, "Set aside restore", (438, 305, 181, 30))?,
            edition: combo(EDITION, (222, 169, 287, 132))?,
            league: edit(LEAGUE, (521, 169, 296, 28), 32)?,
            character: edit(CHARACTER, (222, 240, 287, 28), 40)?,
            run: edit(RUN, (521, 240, 296, 28), 32)?,
            name: edit(NAME, (222, 169, 595, 28), 64)?,
            build: check(
                BUILD,
                "Include linked build and its quest plans",
                (222, 209, 595, 23),
            )?,
            appearance: check(
                APPEARANCE,
                "Include appearance and HUD placement",
                (222, 279, 595, 24),
            )?,
            save: button(SAVE, "Save backup as…", (222, 314, 205, 30))?,
            create: button(CREATE, "Create run", (222, 314, 205, 30))?,
            restore: button(RESTORE, "Restore into new run", (222, 314, 205, 30))?,
            report: control(
                window,
                w!("EDIT"),
                "",
                (222, 360, 595, 223),
                REPORT,
                WS_TABSTOP | WS_VSCROLL | (ES_MULTILINE | ES_AUTOVSCROLL | ES_READONLY) as u32,
            )?,
            view: View::List,
            entries: Vec::new(),
            candidate: None,
            pending: false,
            show_archived: false,
            status: String::new(),
        };
        unsafe { SendMessageW(controls.list, CB_SETDROPPEDWIDTH, 595, 0) };
        for (_, text) in Edition::CHOICES {
            combo_add(controls.edition, text);
        }
        Ok(controls)
    }

    fn root(&self) -> Option<&Path> {
        self.progress.as_deref().and_then(Path::parent)
    }

    fn selected(&self) -> Option<&Profile> {
        let index = unsafe { SendMessageW(self.list, CB_GETCURSEL, 0, 0) };
        self.entries.get(usize::try_from(index).ok()?)
    }

    pub(super) fn first(&self) -> HWND {
        if self.root().is_some() {
            self.list
        } else {
            self.back
        }
    }

    pub(super) fn enter(&mut self) {
        self.view = View::List;
        self.candidate = None;
        self.status.clear();
        self.refresh_list(None);
    }

    fn refresh_list(&mut self, select: Option<&EditionSelection>) {
        let previous = select
            .cloned()
            .or_else(|| self.selected().map(|entry| entry.selection.clone()));
        let result = self
            .root()
            .map(|root| {
                Ok::<_, io::Error>((
                    profile_backup::known(root)?,
                    profile_backup::pending_target(root)?,
                ))
            })
            .transpose();
        match result {
            Ok(Some((entries, pending))) => {
                self.pending = pending.is_some();
                self.entries = entries
                    .into_iter()
                    .filter(|profile| self.show_archived || !profile.archived)
                    .collect();
            }
            Ok(None) => {
                self.pending = false;
                self.entries.clear();
            }
            Err(error) => {
                self.pending = false;
                self.entries.clear();
                self.status = format!("Could not read campaign profiles. {error}");
            }
        }
        unsafe { SendMessageW(self.list, CB_RESETCONTENT, 0, 0) };
        let mut selected = 0;
        for (index, profile) in self.entries.iter().enumerate() {
            combo_add(self.list, &profile.title());
            if previous
                .as_ref()
                .is_some_and(|previous| profile_backup::same_scope(previous, &profile.selection))
            {
                selected = index;
            }
        }
        if !self.entries.is_empty() {
            unsafe { SendMessageW(self.list, CB_SETCURSEL, selected, 0) };
        }
        self.render();
    }

    pub(super) fn show(&self, visible: bool, edition: bool) {
        set_visible(self.launch, edition);
        self.fields(visible);
    }

    fn fields(&self, visible: bool) {
        let list = visible && self.view == View::List;
        let create = visible && self.view == View::Create;
        let backup = visible && self.view == View::Backup;
        let restore = visible && self.view == View::Restore;
        for field in [
            self.list,
            self.archived,
            self.back,
            self.use_profile,
            self.archive,
            self.new,
            self.backup,
            self.import,
        ] {
            set_visible(field, list);
        }
        for field in [self.resume, self.aside] {
            set_visible(field, list && self.pending);
        }
        for field in [self.edition, self.league, self.create] {
            set_visible(field, create);
        }
        for field in [self.character, self.run] {
            set_visible(field, create || restore);
        }
        for field in [self.name, self.build, self.save] {
            set_visible(field, backup);
        }
        set_visible(self.appearance, backup || restore);
        set_visible(self.restore, restore);
        set_visible(self.return_to_list, visible && !list);
        set_visible(self.report, visible);
    }

    fn render(&self) {
        let installed = self.root().is_some();
        let selected = self.selected();
        unsafe {
            EnableWindow(self.list, i32::from(!self.entries.is_empty()));
            EnableWindow(self.archived, i32::from(installed));
            EnableWindow(
                self.use_profile,
                i32::from(selected.is_some_and(|profile| !profile.archived)),
            );
            EnableWindow(self.archive, i32::from(selected.is_some()));
            EnableWindow(self.backup, i32::from(selected.is_some()));
            EnableWindow(self.new, i32::from(installed));
            EnableWindow(self.import, i32::from(installed && !self.pending));
        }
        let archive = if selected.is_some_and(|profile| profile.archived) {
            "Unarchive profile"
        } else {
            "Archive profile"
        };
        label(self.archive, archive);
        let text = match self.view {
            View::List => {
                self.root().and_then(|root| EditionConfig::load(root).ok()).map_or_else(
                    || "Open the installed overlay to manage campaign profiles.".into(),
                    |config| {
                        let active = config.active.unwrap_or_default();
                        let pending = config.pending.map_or_else(String::new, |queued| format!("\r\nNext launch · {}", Profile { selection: queued.selection, archived: false }.title()));
                        let current = Profile { selection: active, archived: false }.title();
                        let chosen = selected.map_or_else(String::new, |profile| format!("\r\nSelected profile · {}", profile.title()));
                        let recovery = if self.pending { "\r\nAn unfinished restore is available. Resume it or set it aside before opening another backup." } else { "" };
                        format!("Active profile · {current}{chosen}{pending}{recovery}\r\n\r\nEach named run keeps its own local progress, rewards, route choices and linked build. Archive hides a run from the default list. Unarchive brings it back.")
                    }
                )
            }
            View::Create => "Create a run with a unique name and the in-game character you expect to play. After creating it, choose Use on next launch to start it. A league is optional.".into(),
            View::Backup => {
                let source = selected.map_or_else(String::new, Profile::title);
                format!("Backing up {source}\r\n\r\nIncludes campaign progress, saved rewards, route choices and local plans for this profile. Select the optional fields above to include your linked build or device-specific HUD placement. The backup contains the profile's saved character names.")
            }
            View::Restore => self.candidate.as_ref().zip(self.root()).map_or_else(String::new, |(backup, root)| {
                let (text, ready) = backup.preview(root, &window_text(self.run), &window_text(self.character), self.is_checked(self.appearance));
                unsafe { EnableWindow(self.restore, i32::from(ready)); EnableWindow(self.appearance, i32::from(backup.has_appearance())); }
                text
            }),
        };
        if window_text(self.report) != text {
            label(self.report, &text);
        }
    }

    fn is_checked(&self, control: HWND) -> bool {
        unsafe { SendMessageW(control, BM_GETCHECK, 0, 0) == 1 }
    }

    fn checked(control: HWND, checked: bool) {
        unsafe { SendMessageW(control, BM_SETCHECK, usize::from(checked), 0) };
    }

    fn change_view(&mut self, view: View, window: HWND) {
        self.view = view;
        self.fields(true);
        self.render();
        let target = match view {
            View::List => self.list,
            View::Create => self.character,
            View::Backup => self.name,
            View::Restore => self.run,
        };
        unsafe {
            SetFocus(target);
            InvalidateRect(window, null(), 0);
        }
    }

    pub(super) fn paint(&self, dc: HDC) {
        let fields: &[(&str, i32, i32, i32)] = match self.view {
            View::List => &[("Saved profiles", 222, 146, 817)],
            View::Create => &[
                ("Campaign edition", 222, 146, 509),
                ("League (optional)", 521, 146, 817),
                ("Character", 222, 218, 509),
                ("Run name", 521, 218, 817),
            ],
            View::Backup => &[("Backup name", 222, 146, 817)],
            View::Restore => &[
                ("Restore preview", 222, 146, 509),
                ("Character", 222, 218, 509),
                ("New run name", 521, 218, 817),
            ],
        };
        for &(title, left, top, right) in fields {
            draw_text(
                dc,
                box_at(left, top, right, top + 21),
                title,
                BODY,
                14,
                Font::Label,
                DT_SINGLELINE,
            );
        }
    }

    pub(super) fn command(&mut self, window: HWND, id: u16, notification: u32) -> Option<()> {
        if (id == LIST && notification == CBN_SELCHANGE)
            || (self.view == View::Restore
                && matches!(id, CHARACTER | RUN)
                && notification == EN_CHANGE)
        {
            self.render();
            return Some(());
        }
        if notification != BN_CLICKED
            || !matches!(
                id,
                ARCHIVED
                    | USE
                    | ARCHIVE
                    | NEW
                    | BACKUP
                    | IMPORT
                    | RETURN
                    | BUILD
                    | APPEARANCE
                    | SAVE
                    | CREATE
                    | RESTORE
                    | RESUME
                    | ASIDE
            )
        {
            return None;
        }
        if let Err(error) = self.act(window, id) {
            self.status = error.to_string();
        }
        self.fields(true);
        self.render();
        Some(())
    }

    fn act(&mut self, window: HWND, id: u16) -> io::Result<()> {
        let root = self
            .root()
            .ok_or_else(|| io::Error::other("Open the installed overlay to manage profiles."))?
            .to_owned();
        match id {
            ARCHIVED => {
                self.show_archived = !self.show_archived;
                Self::checked(self.archived, self.show_archived);
                self.refresh_list(None);
            }
            USE => {
                profile_backup::queue(&root, self.required_selection()?)?;
                self.status =
                    "Profile queued. Close the overlay and launch it again to switch.".into();
            }
            ARCHIVE => {
                let selected = self.required_selection()?.clone();
                let archived = !selected.archived;
                profile_backup::set_archived(&root, &selected, archived)?;
                self.status = if archived {
                    "Profile archived. Find it under Show archived."
                } else {
                    "Profile returned to the saved list."
                }
                .into();
                self.refresh_list(Some(&selected.selection));
            }
            NEW => {
                let current = EditionConfig::load(&root)?.active.unwrap_or_default();
                let edition = usize::from(current.edition == Edition::FullRelease);
                unsafe { SendMessageW(self.edition, CB_SETCURSEL, edition, 0) };
                label(self.league, &current.league);
                label(self.run, "");
                label(self.character, "");
                unsafe { SendMessageW(self.character, EM_SETREADONLY, 0, 0) };
                self.change_view(View::Create, window);
            }
            BACKUP => {
                let selected = self.required_selection()?;
                label(
                    self.name,
                    if selected.selection.run.is_empty() {
                        "Campaign backup"
                    } else {
                        &selected.selection.run
                    },
                );
                Self::checked(self.build, false);
                Self::checked(self.appearance, false);
                unsafe { EnableWindow(self.appearance, 1) };
                label(self.appearance, "Include appearance and HUD placement");
                self.change_view(View::Backup, window);
            }
            IMPORT => {
                if let Some(path) =
                    browse_file(window, "Campaign profile backups (*.json)\0*.json\0\0")
                {
                    let backup = Backup::read(&path)?;
                    let name: String = backup.source.run.chars().take(23).collect();
                    label(
                        self.run,
                        &format!(
                            "{}-restored",
                            if name.is_empty() { "campaign" } else { &name }
                        ),
                    );
                    label(self.character, &backup.source.character);
                    unsafe {
                        SendMessageW(
                            self.character,
                            EM_SETREADONLY,
                            usize::from(!backup.source.character.is_empty()),
                            0,
                        )
                    };
                    label(
                        self.appearance,
                        "Restore saved appearance and HUD placement, if included",
                    );
                    Self::checked(self.appearance, false);
                    self.candidate = Some(backup);
                    self.change_view(View::Restore, window);
                }
            }
            RETURN => {
                self.candidate = None;
                self.refresh_list(None);
                self.change_view(View::List, window);
            }
            BUILD | APPEARANCE => {
                let control = if id == BUILD {
                    self.build
                } else {
                    self.appearance
                };
                Self::checked(control, !self.is_checked(control));
            }
            SAVE => {
                let selected = self.required_selection()?;
                let name = window_text(self.name);
                if name.trim().is_empty() {
                    return Err(io::Error::other("Enter a name for the backup."));
                }
                if let Some(path) = save_local_file(
                    window,
                    "campaign-profile.json",
                    w!("Campaign profile backup (*.json)\0*.json\0\0"),
                    w!("json"),
                    w!("Save campaign profile backup"),
                )? {
                    Backup::export(
                        &root,
                        &selected.selection,
                        &name,
                        self.is_checked(self.build),
                        self.is_checked(self.appearance),
                        &path,
                    )?;
                    self.status = "Campaign profile backup saved.".into();
                }
            }
            CREATE => {
                let edition = unsafe { SendMessageW(self.edition, CB_GETCURSEL, 0, 0) };
                let edition = Edition::CHOICES
                    .get(usize::try_from(edition).unwrap_or_default())
                    .map_or(Edition::EarlyAccess, |(edition, _)| *edition);
                let selection = EditionSelection::new(
                    edition,
                    &window_text(self.league),
                    &window_text(self.character),
                    Start::Saved,
                )?
                .with_run(&window_text(self.run))?;
                profile_backup::create(&root, &selection)?;
                self.return_to_selected(
                    window,
                    &selection,
                    "Run created. Select Use on next launch to play it.",
                );
            }
            RESTORE => {
                let candidate = self
                    .candidate
                    .as_ref()
                    .ok_or_else(|| io::Error::other("Open a backup to preview it first."))?;
                let result = candidate.restore(
                    &root,
                    &window_text(self.run),
                    &window_text(self.character),
                    self.is_checked(self.appearance),
                );
                match result {
                    Ok(selection) => self.return_to_selected(
                        window,
                        &selection,
                        "Profile restored. Select Use on next launch to play it.",
                    ),
                    Err(error) if profile_backup::pending_target(&root)?.is_some() => {
                        self.refresh_list(None);
                        self.change_view(View::List, window);
                        return Err(error);
                    }
                    Err(error) => return Err(error),
                }
            }
            RESUME => {
                let selection = profile_backup::resume(&root)?;
                self.return_to_selected(window, &selection, "Profile restore completed.");
            }
            ASIDE => {
                profile_backup::set_aside(&root)?;
                self.refresh_list(None);
                self.status = "The unfinished restore was saved as a recovery copy. Choose a new run name to try again.".into();
            }
            _ => {}
        }
        Ok(())
    }

    fn required_selection(&self) -> io::Result<&Profile> {
        self.selected()
            .ok_or_else(|| io::Error::other("Choose a saved profile."))
    }

    fn return_to_selected(&mut self, window: HWND, selection: &EditionSelection, status: &str) {
        self.candidate = None;
        self.refresh_list(Some(selection));
        self.change_view(View::List, window);
        self.status = status.into();
    }
}
