use std::{
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
};

use super::*;
use crate::guide_update::{self, Candidate};

pub(super) const OPEN: u16 = 791;
pub(super) const BACK: u16 = 792;
pub(super) const CHECK: u16 = 793;
pub(super) const SHA: u16 = 794;
pub(super) const IMPORT: u16 = 795;
pub(super) const APPLY: u16 = 796;
pub(super) const RESTORE: u16 = 797;
pub(super) const BUNDLED: u16 = 798;
pub(super) const ACTIVE: u16 = 799;
pub(super) const PREVIEW: u16 = 800;

pub(super) const BUTTONS: [(u16, &str); 7] = [
    (OPEN, "Guide updates"),
    (BACK, "Campaign Guide"),
    (CHECK, "Check GitHub"),
    (IMPORT, "Preview local pack"),
    (APPLY, "Apply revision"),
    (RESTORE, "Previous revision"),
    (BUNDLED, "Use bundled guide"),
];

pub(super) struct UpdateControls {
    launch: HWND,
    back: HWND,
    check: HWND,
    active: HWND,
    sha: HWND,
    import: HWND,
    preview: HWND,
    apply: HWND,
    restore: HWND,
    bundled: HWND,
    progress: Option<PathBuf>,
    receiver: Option<Receiver<io::Result<Option<Candidate>>>>,
    candidate: Option<Candidate>,
    installed_revision: Option<u32>,
    pub(super) status: String,
}

impl UpdateControls {
    pub(super) fn new(window: HWND, progress: Option<PathBuf>) -> io::Result<Self> {
        let button = |id, bounds| {
            let title = BUTTONS
                .iter()
                .find(|(key, _)| *key == id)
                .map_or("", |(_, title)| *title);
            control(
                window,
                w!("BUTTON"),
                title,
                bounds,
                id,
                WS_TABSTOP | BS_OWNERDRAW as u32,
            )
        };
        let report = |id, bounds| {
            control(
                window,
                w!("EDIT"),
                "",
                bounds,
                id,
                WS_TABSTOP | WS_VSCROLL | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
            )
        };
        let sha = control(
            window,
            w!("EDIT"),
            "",
            (222, 284, 421, 28),
            SHA,
            WS_TABSTOP | ES_AUTOHSCROLL as u32,
        )?;
        unsafe { SendMessageW(sha, EM_SETLIMITTEXT, 64, 0) };
        Ok(Self {
            launch: button(OPEN, (653, 107, 164, 27))?,
            back: button(BACK, (640, 113, 177, 30))?,
            check: button(CHECK, (222, 113, 177, 30))?,
            active: report(ACTIVE, (222, 169, 595, 82))?,
            sha,
            import: button(IMPORT, (654, 283, 163, 29))?,
            preview: report(PREVIEW, (222, 351, 595, 177))?,
            apply: button(APPLY, (222, 546, 177, 32))?,
            restore: button(RESTORE, (422, 546, 184, 32))?,
            bundled: button(BUNDLED, (626, 546, 191, 32))?,
            progress,
            receiver: None,
            candidate: None,
            installed_revision: None,
            status: String::new(),
        })
    }

    fn root(&self) -> Option<&Path> {
        self.progress.as_deref().and_then(Path::parent)
    }

    fn edition(&self) -> Edition {
        if self.progress.as_deref().is_some_and(is_full_release) {
            Edition::FullRelease
        } else {
            Edition::EarlyAccess
        }
    }

    pub(super) fn first(&self) -> HWND {
        if self.progress.is_some() {
            self.check
        } else {
            self.back
        }
    }

    pub(super) fn enter(&mut self) {
        if self.receiver.is_none() {
            self.status.clear();
        }
        self.render();
    }

    pub(super) fn show(&self, visible: bool, campaign: bool) {
        set_visible(self.launch, campaign);
        for handle in [
            self.back,
            self.check,
            self.active,
            self.sha,
            self.import,
            self.preview,
            self.apply,
            self.restore,
            self.bundled,
        ] {
            set_visible(handle, visible);
        }
    }

    pub(super) fn paint(&self, dc: HDC) {
        for (text, y) in [
            ("Active guide", 150),
            ("Offline pack SHA-256", 263),
            ("Update preview", 330),
        ] {
            draw_text(
                dc,
                box_at(222, y, 817, y + 19),
                text,
                BODY,
                14,
                Font::Label,
                DT_SINGLELINE,
            );
        }
    }

    fn render(&mut self) {
        let local = guide_update::local(self.root(), self.edition());
        self.installed_revision = local.guide.correction_revision;
        label(self.active, &local.details);
        let can_apply = self.root().is_some()
            && self.candidate.as_ref().is_some_and(|candidate| {
                candidate.revision() > self.installed_revision.unwrap_or_default()
            });
        unsafe {
            EnableWindow(
                self.check,
                i32::from(self.root().is_some() && self.receiver.is_none()),
            );
            EnableWindow(self.import, i32::from(self.root().is_some()));
            EnableWindow(self.sha, i32::from(self.root().is_some()));
            EnableWindow(self.apply, i32::from(can_apply));
            EnableWindow(self.restore, i32::from(local.undo_available));
            EnableWindow(self.bundled, i32::from(local.digest.is_some()));
        }
        let text = self.candidate.as_ref().map_or_else(
            || if self.root().is_some() {
                "Check the official repository for this edition, or paste a published SHA-256 and select the downloaded pack. You'll see the changes here before applying them.".into()
            } else {
                "Open the installed overlay's Settings to apply guide updates.".into()
            },
            Candidate::preview,
        );
        label(self.preview, &text);
    }

    pub(super) fn pulse(&mut self) -> bool {
        let Some(receiver) = self.receiver.as_ref() else {
            return false;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err(io::Error::other(
                "The update check stopped before finishing.",
            )),
        };
        self.receiver = None;
        match result {
            Ok(Some(candidate)) => {
                self.status = if candidate.revision() <= self.installed_revision.unwrap_or_default()
                {
                    "The active guide is up to date.".into()
                } else {
                    "Verified the published pack. Review the changes before applying.".into()
                };
                self.candidate = Some(candidate);
            }
            Ok(None) => {
                self.status = "No guide pack has been published for this edition yet.".into()
            }
            Err(error) => {
                self.status = format!(
                    "Could not check GitHub. {error} Your saved guide is available offline."
                );
            }
        }
        self.render();
        true
    }

    pub(super) fn command(&mut self, owner: HWND, id: u16, notification: u32) -> Option<()> {
        if notification != BN_CLICKED || !matches!(id, CHECK | IMPORT | APPLY | RESTORE | BUNDLED) {
            return None;
        }
        if let Err(error) = self.act(owner, id) {
            self.status = error.to_string();
        }
        self.render();
        Some(())
    }

    fn act(&mut self, owner: HWND, id: u16) -> io::Result<()> {
        let edition = self.edition();
        let root = self
            .root()
            .ok_or_else(|| io::Error::other("Open the installed overlay's Settings."))?;
        match id {
            CHECK if self.receiver.is_none() => {
                self.candidate = None;
                let (sender, receiver) = mpsc::channel();
                std::thread::Builder::new()
                    .name("guide-update-check".into())
                    .spawn(move || {
                        let _ = sender.send(guide_update::check(edition));
                    })?;
                self.receiver = Some(receiver);
                self.status = "Checking the official GitHub repository…".into();
            }
            IMPORT => {
                let checksum = window_text(self.sha);
                if checksum.trim().len() != 64
                    || !checksum.trim().bytes().all(|byte| byte.is_ascii_hexdigit())
                {
                    return Err(io::Error::other(
                        "Paste the 64-character SHA-256 published with the pack.",
                    ));
                }
                if let Some(path) = browse_file(owner, "Campaign guide pack (*.json)\0*.json\0\0") {
                    self.candidate = None;
                    self.receiver = None;
                    let candidate = Candidate::from_file(edition, &path, &checksum)?;
                    self.status = if candidate.revision()
                        <= self.installed_revision.unwrap_or_default()
                    {
                        "That revision is already installed or older than the active guide.".into()
                    } else {
                        "The file matched the supplied SHA-256. Review the changes before applying."
                            .into()
                    };
                    self.candidate = Some(candidate);
                }
            }
            APPLY => {
                let candidate = self
                    .candidate
                    .as_ref()
                    .ok_or_else(|| io::Error::other("Preview a guide pack first."))?;
                guide_update::activate(root, edition, candidate)?;
                self.candidate = None;
                self.status =
                    "Guide updated. Open Campaign Guide to review the active instructions.".into();
            }
            RESTORE | BUNDLED => {
                guide_update::restore(root, edition, id == BUNDLED)?;
                let restored = guide_update::local(Some(root), edition)
                    .guide
                    .correction_revision;
                self.candidate = None;
                self.status = match restored {
                    Some(revision) => format!("Restored verified revision {revision}."),
                    None => "Bundled guide restored.".into(),
                };
            }
            _ => {}
        }
        Ok(())
    }
}
