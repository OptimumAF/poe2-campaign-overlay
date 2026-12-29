use std::{
    collections::BTreeSet,
    fs::{File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{campaign_edition::Edition, guide::Guide, storage};

const MAX_PACK: usize = 64 * 1024;
const MAX_CACHE: usize = 4 * MAX_PACK + 4096;
const MAX_INDEX: usize = 2048;
const SCHEMA: u32 = 1;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pack {
    schema: u32,
    family: String,
    edition: Edition,
    base_version: String,
    pub revision: u32,
    pub summary: String,
    pub coverage: String,
    pub objectives: Vec<Correction>,
    pub provisional: Vec<Provisional>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Correction {
    pub objective: String,
    pub text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provisional {
    pub page: String,
    pub note: String,
}

#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
enum Origin {
    GitHub,
    Offline,
}

impl Origin {
    fn caption(self) -> &'static str {
        match self {
            Self::GitHub => "Official GitHub repository",
            Self::Offline => "Local file · matched the supplied SHA-256",
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
struct SavedPack {
    source: Origin,
    content: String,
    digest: String,
}

pub struct Candidate {
    data: Pack,
    saved: SavedPack,
}

impl Candidate {
    pub fn from_file(edition: Edition, path: &Path, digest: &str) -> io::Result<Self> {
        let digest = digest.trim().to_ascii_lowercase();
        if !valid_sha(&digest) {
            return Err(invalid(
                "Paste the 64-character SHA-256 published with the pack.",
            ));
        }
        let original = read_limited(File::open(path)?, MAX_PACK)?;
        Self::checked(edition, original, digest, Origin::Offline)
    }

    fn checked(
        edition: Edition,
        bytes: Vec<u8>,
        digest: String,
        source: Origin,
    ) -> io::Result<Self> {
        let content = String::from_utf8(bytes).map_err(io::Error::other)?;
        let saved = SavedPack {
            source,
            content,
            digest,
        };
        let (data, _) = saved.validate(edition)?;
        Ok(Self { data, saved })
    }

    pub fn revision(&self) -> u32 {
        self.data.revision
    }

    pub fn preview(&self) -> String {
        let mut lines = vec![
            format!(
                "Revision {} · {}",
                self.data.revision,
                self.saved.source.caption()
            ),
            self.data.coverage.clone(),
            self.data.summary.clone(),
        ];
        for change in &self.data.objectives {
            lines.push(format!(
                "Corrected · {}\r\n{}",
                change.objective, change.text
            ));
        }
        for zone in &self.data.provisional {
            lines.push(format!("Provisional · {}\r\n{}", zone.page, zone.note));
        }
        lines.push(format!("SHA-256  {}", self.saved.digest));
        lines.join("\r\n\r\n")
    }
}

impl SavedPack {
    fn validate(&self, edition: Edition) -> io::Result<(Pack, Guide)> {
        if self.content.len() > MAX_PACK
            || storage::fingerprint(self.content.as_bytes())? != self.digest
        {
            return Err(invalid(
                "The guide pack does not match its SHA-256. Get a fresh copy.",
            ));
        }
        let pack: Pack = serde_json::from_str(&self.content)
            .map_err(|error| invalid(format!("Invalid guide pack field at {error}.")))?;
        if pack.schema != SCHEMA {
            return Err(invalid(
                "This app does not support the pack format. Check for an app update.",
            ));
        }
        if pack.family != "poe2" || pack.edition != edition {
            return Err(invalid(
                "This pack is for a different game or campaign edition.",
            ));
        }
        let mut guide = Guide::bundled(edition)?;
        if pack.base_version != guide.version {
            return Err(invalid(
                "This correction pack targets a different bundled route version.",
            ));
        }
        if pack.revision == 0
            || !text_ok(&pack.coverage, 180)
            || !text_ok(&pack.summary, 280)
            || pack.objectives.len() > 64
            || pack.provisional.len() > guide.pages.len()
            || (pack.objectives.is_empty() && pack.provisional.is_empty())
        {
            return Err(invalid(
                "Check the pack's revision, coverage, summary, and correction count.",
            ));
        }
        let mut objectives = BTreeSet::new();
        for correction in &pack.objectives {
            if !objectives.insert(&correction.objective)
                || !text_ok(&correction.text, 320)
                || !guide.replace_objective_text(&correction.objective, &correction.text)
            {
                return Err(invalid(format!(
                    "Invalid, duplicate or unknown objective in 'objectives': {}.",
                    correction.objective
                )));
            }
        }
        let mut zones = BTreeSet::new();
        for zone in &pack.provisional {
            if !zones.insert(&zone.page)
                || !text_ok(&zone.note, 180)
                || !guide.mark_provisional(&zone.page, &zone.note)
            {
                return Err(invalid(format!(
                    "Invalid, duplicate or unknown page in 'provisional': {}.",
                    zone.page
                )));
            }
        }
        guide.correction_revision = Some(pack.revision);
        Ok((pack, guide))
    }
}

fn text_ok(text: &str, max: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= max && !text.chars().any(char::is_control)
}

fn valid_sha(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn read_limited(reader: impl Read, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take((limit + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(invalid("The guide pack exceeds its size limit."));
    }
    Ok(bytes)
}

pub fn path(root: &Path, edition: Edition) -> PathBuf {
    root.join(format!("guide-updates.{}.json", slug(edition)))
}

fn slug(edition: Edition) -> &'static str {
    match edition {
        Edition::EarlyAccess => "early-access",
        Edition::FullRelease => "full-release",
    }
}

#[derive(Default, Deserialize, Serialize)]
struct Cache {
    active: Option<SavedPack>,
    previous: Option<SavedPack>,
}

impl Cache {
    fn load(path: &Path) -> io::Result<Self> {
        match File::open(path) {
            Ok(file) => serde_json::from_slice(&read_limited(file, MAX_CACHE)?)
                .map_err(|_| invalid("The saved guide update could not be read.")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    fn edit(path: &Path, apply: impl FnOnce(&mut Self) -> io::Result<()>) -> io::Result<()> {
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        let mut cache = Cache::load(path)?;
        apply(&mut cache)?;
        storage::write(path, &cache)
    }

    fn selected(&self, edition: Edition) -> Option<(&SavedPack, Pack, Guide, bool)> {
        let active = self.active.as_ref()?;
        [(active, false)]
            .into_iter()
            .chain(self.previous.as_ref().map(|previous| (previous, true)))
            .find_map(|(entry, fallback)| {
                entry
                    .validate(edition)
                    .ok()
                    .map(|(pack, guide)| (entry, pack, guide, fallback))
            })
    }
}

pub struct Local {
    pub guide: Guide,
    pub digest: Option<String>,
    pub details: String,
    pub undo_available: bool,
}

pub fn local(root: Option<&Path>, edition: Edition) -> Local {
    let edition_name = Edition::CHOICES
        .iter()
        .find(|(item, _)| *item == edition)
        .map_or("", |(_, name)| *name);
    let cache = root
        .map(|root| Cache::load(&path(root, edition)))
        .transpose();
    let message = match cache {
        Ok(Some(cache)) => {
            if let Some((entry, pack, guide, fallback)) = cache.selected(edition) {
                return Local {
                    guide,
                    digest: Some(entry.digest.clone()),
                    details: format!(
                        "{edition_name} · Revision {}\r\n{}\r\n{}\r\n{}",
                        pack.revision,
                        entry.source.caption(),
                        pack.coverage,
                        if fallback {
                            "Recovered the previous verified pack."
                        } else {
                            &pack.summary
                        }
                    ),
                    undo_available: true,
                };
            }
            if cache.active.is_some() {
                "The saved pack could not be verified. The bundled guide is active."
            } else {
                "Using the guide shipped with this app."
            }
        }
        Ok(None) => "Using the guide shipped with this app.",
        Err(_) => "The update cache could not be read. The bundled guide is active.",
    };
    Local {
        guide: Guide::bundled(edition).expect("the bundled route is validated in tests"),
        digest: None,
        details: format!("{edition_name} · Bundled\r\n{message}"),
        undo_available: false,
    }
}

pub fn activate(root: &Path, edition: Edition, candidate: &Candidate) -> io::Result<()> {
    Cache::edit(&path(root, edition), |cache| {
        let (pack, _) = candidate.saved.validate(edition)?;
        if let Some((_, active, _, _)) = cache.selected(edition)
            && pack.revision <= active.revision
        {
            return Err(invalid(
                "That revision is already installed or older than the active guide.",
            ));
        }
        cache.previous = cache
            .selected(edition)
            .map(|(saved, _, _, _)| saved.clone());
        cache.active = Some(candidate.saved.clone());
        Ok(())
    })
}

pub fn restore(root: &Path, edition: Edition, bundled: bool) -> io::Result<()> {
    Cache::edit(&path(root, edition), |cache| {
        cache.active = cache
            .previous
            .take()
            .filter(|previous| !bundled && previous.validate(edition).is_ok());
        Ok(())
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    schema: u32,
    edition: Edition,
    revision: u32,
    sha256: String,
}

fn from_publication(
    edition: Edition,
    mut get: impl FnMut(&str, usize) -> io::Result<Option<Vec<u8>>>,
) -> io::Result<Option<Candidate>> {
    let directory = slug(edition);
    let Some(index) = get(&format!("{directory}.json"), MAX_INDEX)? else {
        return Ok(None);
    };
    let index: Index = serde_json::from_slice(&index).map_err(io::Error::other)?;
    if index.schema != SCHEMA
        || index.edition != edition
        || index.revision == 0
        || !valid_sha(&index.sha256)
    {
        return Err(invalid(
            "The official guide index is incompatible or incomplete.",
        ));
    }
    let bytes =
        get(&format!("{directory}/{}.json", index.revision), MAX_PACK)?.ok_or_else(|| {
            invalid("The indexed pack is unavailable. Try checking for updates again.")
        })?;
    let candidate = Candidate::checked(
        edition,
        bytes,
        index.sha256.to_ascii_lowercase(),
        Origin::GitHub,
    )?;
    if candidate.revision() != index.revision {
        return Err(invalid(
            "The pack revision does not match the official guide index.",
        ));
    }
    Ok(Some(candidate))
}

pub fn check(edition: Edition) -> io::Result<Option<Candidate>> {
    from_publication(edition, crate::guide_updates_http::get)
}

pub struct Watch {
    root: PathBuf,
    edition: Edition,
    stamp: Option<(std::time::SystemTime, u64)>,
}

impl Watch {
    pub fn new(root: &Path, edition: Edition) -> Self {
        Self {
            root: root.to_owned(),
            edition,
            stamp: None,
        }
    }

    pub fn poll(&mut self) -> Option<Guide> {
        let stamp = std::fs::metadata(path(&self.root, self.edition))
            .ok()
            .and_then(|meta| Some((meta.modified().ok()?, meta.len())));
        if stamp == self.stamp {
            return None;
        }
        self.stamp = stamp;
        Some(local(Some(&self.root), self.edition).guide)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        campaign_browser,
        client_log::{Area, Event, Update},
        guide::Tracker,
    };
    use serde_json::{Value, json};

    fn fixture(revision: u32, text: &str) -> Value {
        json!({
            "schema": 1, "family": "poe2", "edition": Edition::EarlyAccess,
            "base_version": Guide::bundled(Edition::EarlyAccess).unwrap().version,
            "revision": revision, "summary": "Fixture correction", "coverage": "Fixture Act 1",
            "objectives": [{"objective": "pick-up-weapon", "text": text}],
            "provisional": [{"page": "riverbank", "note": "Fixture zone coverage pending."}],
        })
    }

    fn checked(data: Value) -> io::Result<Candidate> {
        let bytes = serde_json::to_vec(&data)?;
        let digest = storage::fingerprint(&bytes)?;
        Candidate::checked(Edition::EarlyAccess, bytes, digest, Origin::Offline)
    }

    #[test]
    fn published_guide_indexes_verify_and_replay_the_same_bundled_routes() -> io::Result<()> {
        let publication = Path::new(env!("CARGO_MANIFEST_DIR")).join("route-packs");
        for (edition, _) in Edition::CHOICES {
            let candidate = from_publication(edition, |name, limit| {
                match File::open(publication.join(name)) {
                    Ok(file) => Ok(Some(read_limited(file, limit)?)),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                    Err(error) => Err(error),
                }
            })?;
            let Some(candidate) = candidate else {
                assert_ne!(
                    edition,
                    Edition::EarlyAccess,
                    "the initial published edition must exist"
                );
                continue;
            };
            let (_, guide) = candidate.saved.validate(edition)?;
            let mut bundled = Tracker::new(Guide::bundled(edition)?, None);
            let mut corrected = Tracker::new(guide, None);
            let aliases: Vec<_> = bundled
                .guide
                .pages
                .iter()
                .flat_map(|page| {
                    page.areas
                        .iter()
                        .map(move |area| (area.clone(), page.id().to_owned()))
                })
                .collect();
            for (alias, page) in aliases {
                let zone = || Update {
                    replay: false,
                    events: vec![Event::Area(Area {
                        id: alias.clone(),
                        level: 5,
                    })],
                };
                bundled.apply_log(zone());
                corrected.apply_log(zone());
                assert_eq!(corrected.guide.pages[corrected.page].id(), page);
                assert_eq!(
                    corrected.guide.pages[corrected.page].id(),
                    bundled.guide.pages[bundled.page].id()
                );
                assert_eq!(
                    serde_json::to_value(corrected.progress())?,
                    serde_json::to_value(bundled.progress())?,
                    "{alias}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn keeps_active_revision_after_failed_checks_and_rolls_back_offline_without_touching_progress()
    -> io::Result<()> {
        let edition = Edition::EarlyAccess;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("guide-update-{}-{stamp}", std::process::id()));
        std::fs::create_dir(&root)?;
        let progress = root.join("progress.json");
        let mut tracker = Tracker::new(Guide::bundled(edition)?, None);
        assert!(tracker.toggle_objective(1));
        storage::write(&progress, &tracker.progress())?;
        let original = std::fs::read(&progress)?;

        let one = checked(fixture(1, "Fixture first correction."))?;
        let two = checked(fixture(2, "Fixture second correction."))?;
        activate(&root, edition, &one)?;
        activate(&root, edition, &two)?;
        assert!(activate(&root, edition, &one).is_err());
        assert!(activate(&root, Edition::FullRelease, &two).is_err());

        let offline = from_publication(edition, |_, _| {
            Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "fixture offline",
            ))
        });
        assert!(offline.is_err());
        let index =
            json!({"schema": 1, "edition": edition, "revision": 3, "sha256": "0".repeat(64)});
        let interrupted = from_publication(edition, |file, _| {
            if file == "early-access.json" {
                Ok(Some(serde_json::to_vec(&index)?))
            } else {
                Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "fixture interrupted download",
                ))
            }
        });
        assert!(interrupted.is_err());
        let changed = from_publication(edition, |file, _| {
            if file == "early-access.json" {
                Ok(Some(serde_json::to_vec(&index)?))
            } else {
                Ok(Some(serde_json::to_vec(&fixture(
                    3,
                    "Fixture altered payload.",
                ))?))
            }
        });
        assert!(changed.is_err());
        assert_eq!(
            local(Some(&root), edition).guide.correction_revision,
            Some(2)
        );

        let snapshot = campaign_browser::offline(Some(&progress), None)?;
        assert!(snapshot.current.task.contains("Fixture second correction."));
        let target = snapshot.report_target(None).unwrap();
        let report = target.draft("Fixture user correction");
        assert!(report.contains("Objective ID · pick-up-weapon"));
        assert!(report.contains("correction r2") && report.contains("g1_1"));
        assert!(!report.contains(root.to_string_lossy().as_ref()));
        let area = snapshot
            .entries
            .iter()
            .find(|item| item.key == "riverbank")
            .unwrap();
        assert!(
            area.detail
                .contains("Provisional · Fixture zone coverage pending.")
        );
        assert!(area.detail.contains("Confirmed"));

        let mut cache = Cache::load(&path(&root, edition))?;
        cache.active.as_mut().unwrap().content.push(' ');
        storage::write(&path(&root, edition), &cache)?;
        assert_eq!(
            local(Some(&root), edition).guide.correction_revision,
            Some(1)
        );

        restore(&root, edition, false)?;
        assert_eq!(
            local(Some(&root), edition).guide.correction_revision,
            Some(1)
        );
        restore(&root, edition, true)?;
        assert_eq!(local(Some(&root), edition).guide.correction_revision, None);
        assert_eq!(std::fs::read(&progress)?, original);
        std::fs::remove_file(progress)?;
        std::fs::remove_file(path(&root, edition))?;
        std::fs::remove_file(path(&root, edition).with_extension("lock"))?;
        std::fs::remove_file(path(&root, Edition::FullRelease).with_extension("lock"))?;
        std::fs::remove_dir(root)
    }

    #[test]
    fn rejects_unknown_fields_bad_ids_duplicate_edits_and_incompatible_base() {
        let valid = fixture(1, "Fixture correction.");
        let cases = [
            ("edition", json!("full_release")),
            ("base_version", json!("wrong route")),
            ("schema", json!(2)),
            ("script", json!("fixture")),
            (
                "objectives",
                json!([{"objective":"no-such-objective","text":"Fixture text."}]),
            ),
            (
                "objectives",
                json!([
                    valid["objectives"][0].clone(),
                    valid["objectives"][0].clone()
                ]),
            ),
            (
                "provisional",
                json!([{"page":"no-such-page","note":"Fixture note."}]),
            ),
        ];
        for (field, value) in cases {
            let mut case = valid.clone();
            case[field] = value;
            assert!(checked(case).is_err(), "{field}");
        }
    }
}
