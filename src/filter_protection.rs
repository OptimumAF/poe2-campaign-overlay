use std::{
    fmt::Write,
    fs::{File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    loot_filter::{Facts, Filter, FilterSnapshot, filter_extension, local_path},
    storage,
};

pub const RARITIES: [&str; 5] = ["Any rarity", "Normal", "Magic", "Rare", "Unique"];
pub const STYLE: &str = "Amber label · yellow diamond · alert #2 at 150/300";
const MAX_GOALS: usize = 8;
const MAX_VARIANT: u64 = 8 * 1024 * 1024;

const RULE_STYLE: &str = "\tSetTextColor 255 225 156 255\n\
    \tSetBorderColor 240 176 68 255\n\
    \tSetBackgroundColor 30 23 14 255\n\
    \tSetFontSize 38\n\
    \tMinimapIcon 1 Yellow Diamond\n\
    \tPlayAlertSound 2 150\n\n";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Goal {
    base: String,
    rarity: usize,
    minimum: Option<u16>,
}

impl Goal {
    pub fn new(base: &str, rarity: usize, minimum: &str) -> io::Result<Self> {
        let base = base.trim();
        if base.is_empty()
            || base.chars().count() > 120
            || base.contains(['"', '#', '\\'])
            || base.chars().any(char::is_control)
        {
            return Err(io::Error::other(
                "Enter the exact English base name, up to 120 characters.",
            ));
        }
        if rarity >= RARITIES.len() {
            return Err(io::Error::other("Choose a rarity."));
        }
        let minimum = minimum.trim();
        let minimum = if minimum.is_empty() {
            None
        } else {
            Some(
                minimum
                    .parse::<u16>()
                    .ok()
                    .filter(|value| (1..=100).contains(value))
                    .ok_or_else(|| {
                        io::Error::other(
                            "Enter a minimum item level from 1 to 100, or leave it blank.",
                        )
                    })?,
            )
        };
        Ok(Self {
            base: base.into(),
            rarity,
            minimum,
        })
    }

    pub fn fields(&self) -> (&str, usize, String) {
        (
            &self.base,
            self.rarity,
            self.minimum
                .map_or_else(String::new, |level| level.to_string()),
        )
    }

    pub fn description(&self) -> String {
        let minimum = self
            .minimum
            .map_or_else(String::new, |level| format!(" · item level {level}+"));
        format!(
            "{} · {}{minimum}",
            self.base,
            RARITIES.get(self.rarity).unwrap_or(&"Unknown rarity")
        )
    }

    fn validate(&self) -> io::Result<()> {
        let valid = Self::new(
            &self.base,
            self.rarity,
            &self.minimum.map_or_else(String::new, |n| n.to_string()),
        )?;
        if *self != valid {
            return Err(io::Error::other(
                "A saved wanted base is invalid. Remove it and add it again.",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Plan {
    pub goals: Vec<Goal>,
    pub source: Option<PathBuf>,
    pub comparison: Option<PathBuf>,
    exports: Vec<ExportRecord>,
}

impl Plan {
    pub fn load(path: Option<&Path>) -> io::Result<Self> {
        let Some(path) = path else {
            return Ok(Self::default());
        };
        if path.metadata().is_ok_and(|meta| meta.len() > 128 * 1024) {
            return Err(io::Error::other(
                "The local protection plan exceeds 128 KiB.",
            ));
        }
        Ok(storage::read(path)?.unwrap_or_default())
    }

    pub fn change(
        &mut self,
        path: Option<&Path>,
        update: impl FnOnce(&mut Plan) -> io::Result<()>,
    ) -> io::Result<()> {
        if let Some(path) = path {
            let guard = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path.with_extension("lock"))?;
            guard.lock()?;
            let mut saved = Self::load(Some(path))?;
            update(&mut saved)?;
            storage::write(path, &saved)?;
            *self = saved;
        } else {
            update(self)?;
        }
        Ok(())
    }

    pub fn add_goal(&mut self, goal: Goal) -> io::Result<()> {
        if let Some(prior) = self
            .goals
            .iter_mut()
            .find(|prior| prior.base.eq_ignore_ascii_case(&goal.base))
        {
            *prior = goal;
        } else if self.goals.len() < MAX_GOALS {
            self.goals.push(goal);
        } else {
            return Err(io::Error::other(
                "A profile can protect eight bases. Remove one before adding another.",
            ));
        }
        Ok(())
    }

    pub fn record(&mut self, exported: ExportRecord) {
        if self
            .exports
            .first()
            .is_some_and(|prior| prior.digest == exported.digest)
        {
            self.exports[0] = exported;
        } else {
            self.exports.insert(0, exported);
            self.exports.truncate(2);
        }
    }

    pub fn previous(&self) -> Option<&ExportRecord> {
        self.exports.get(1)
    }
}

pub struct Preview {
    pub report: String,
    pub export: Option<Draft>,
}

pub struct Draft {
    primary: Revision,
    comparison: Option<Revision>,
    goals: Vec<Goal>,
    text: String,
    sound_root: Option<PathBuf>,
}

struct Revision {
    path: PathBuf,
    digest: String,
    folder: PathBuf,
}

impl Revision {
    fn new(path: &Path, snap: &FilterSnapshot) -> Self {
        Self {
            path: path.to_owned(),
            digest: snap.revision.clone(),
            folder: snap.source_dir.clone(),
        }
    }

    fn check(&self) -> io::Result<()> {
        let now = Filter::snapshot(&self.path).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "Could not recheck {}. {error} Preview again after fixing the source.",
                    filename(&self.path)
                ),
            )
        })?;
        if now.revision != self.digest || now.source_dir != self.folder {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "{} or an import changed. Choose Preview / rebase, review the changes, then export.",
                    filename(&self.path),
                ),
            ));
        }
        Ok(())
    }
}

impl Draft {
    pub fn export(&self, destination: &Path, plan: &Plan) -> io::Result<ExportRecord> {
        if plan.goals != self.goals
            || plan.source.as_ref() != Some(&self.primary.path)
            || plan.comparison.as_ref() != self.comparison.as_ref().map(|item| &item.path)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "The plan changed. Preview it again before exporting.",
            ));
        }
        self.primary.check()?;
        if let Some(comparison) = &self.comparison {
            comparison.check()?;
        }
        write_variant(
            destination,
            self.text.as_bytes(),
            self.sound_root.as_deref(),
        )
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ExportRecord {
    pub path: PathBuf,
    digest: String,
    sound_root: Option<PathBuf>,
}

impl ExportRecord {
    pub fn rollback(&self, destination: &Path) -> io::Result<ExportRecord> {
        let bytes = read_variant(&self.path)?;
        if storage::fingerprint(&bytes)? != self.digest {
            return Err(io::Error::other(
                "The previous export was edited. Choose a known-good filter in game.",
            ));
        }
        write_variant(destination, &bytes, self.sound_root.as_deref())
    }
}

fn read_variant(path: &Path) -> io::Result<Vec<u8>> {
    if !local_path(path) || !filter_extension(path) {
        return Err(io::Error::other("Choose a local .filter file."));
    }
    let file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("The saved export is not a regular file."));
    }
    let mut bytes = Vec::new();
    file.take(MAX_VARIANT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_VARIANT {
        return Err(io::Error::other("The saved export exceeds the size limit."));
    }
    Ok(bytes)
}

fn write_variant(path: &Path, bytes: &[u8], sound_root: Option<&Path>) -> io::Result<ExportRecord> {
    if !local_path(path) || !filter_extension(path) {
        return Err(io::Error::other(
            "Choose a new local filename ending in .filter.",
        ));
    }
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::other("Choose a folder for the export."))?
        .canonicalize()?;
    if !local_path(&folder) {
        return Err(io::Error::other("Choose a local folder for the export."));
    }
    if sound_root.is_some_and(|root| root != folder) {
        return Err(io::Error::other(
            "Save beside the source filter to keep its custom sound paths working.",
        ));
    }
    let basename = path
        .file_name()
        .ok_or_else(|| io::Error::other("Enter a file name."))?;
    let path = folder.join(basename);
    if path.exists() {
        return Err(io::Error::other(
            "That file exists. Choose a new .filter filename.",
        ));
    }
    let digest = storage::fingerprint(bytes)?;
    storage::write_new_bytes(&path, bytes).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            io::Error::other("That file exists. Choose a new .filter filename.")
        } else {
            error
        }
    })?;
    Ok(ExportRecord {
        path,
        digest,
        sound_root: sound_root.map(Path::to_owned),
    })
}

pub fn filename(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn rules(goals: &[Goal]) -> io::Result<String> {
    if goals.is_empty() || goals.len() > MAX_GOALS {
        return Err(io::Error::other(
            "Add one to eight wanted bases before previewing.",
        ));
    }
    let mut text = String::from("# Wanted bases from PoE 2 Campaign Overlay\n");
    for goal in goals {
        goal.validate()?;
        let _ = writeln!(text, "Show\n\tBaseType == \"{}\"", goal.base);
        if goal.rarity != 0 {
            let _ = writeln!(text, "\tRarity == {}", RARITIES[goal.rarity]);
        }
        if let Some(minimum) = goal.minimum {
            let _ = writeln!(text, "\tItemLevel >= {minimum}");
        }
        text.push_str(RULE_STYLE);
    }
    Ok(text)
}

pub fn preview(plan: &Plan) -> io::Result<Preview> {
    let primary = plan
        .source
        .as_deref()
        .ok_or_else(|| io::Error::other("Choose the local filter to protect."))?;
    let added = rules(&plan.goals)?;
    let first = Filter::snapshot(primary)?;
    if first
        .text
        .starts_with("# Wanted bases from PoE 2 Campaign Overlay\n")
    {
        return Err(io::Error::other(
            "Choose the original or updated upstream filter as the base, then preview again.",
        ));
    }
    let compare = plan
        .comparison
        .as_ref()
        .map(|path| Filter::snapshot(path).map(|snap| (path, snap)))
        .transpose()?;
    let issues = first
        .filter
        .issues()
        .into_iter()
        .map(|issue| format!("{} · {issue}", filename(primary)))
        .chain(compare.iter().flat_map(|(path, other)| {
            other
                .filter
                .issues()
                .into_iter()
                .map(move |issue| format!("{} · {issue}", filename(path)))
        }))
        .collect::<Vec<_>>();
    if !issues.is_empty() {
        return Ok(Preview {
            report: format!(
                "Preview blocked · Check these directives or imports before exporting.\n\n{}\n\nChoose a supported filter or fix the reported lines, then choose Preview / rebase.",
                issues.join("\n")
            ),
            export: None,
        });
    }
    let prefix = Filter::generated_rules(&added);
    let mut report = format!(
        "Proposed change · {} exact base {} added at the top\n{}\n\n",
        plan.goals.len(),
        if plan.goals.len() == 1 {
            "rule"
        } else {
            "rules"
        },
        STYLE,
    );
    compare_variant(&mut report, primary, &first, &prefix, &plan.goals)?;
    if let Some((path, snap)) = &compare {
        compare_variant(&mut report, path, snap, &prefix, &plan.goals)?;
    }
    report.push_str("Unknown original results mean the sample lacked a ground fact needed by a rule.\n\nAdded rules (+)\n");
    for line in added.lines().filter(|line| !line.is_empty()) {
        let _ = writeln!(report, "+ {line}");
    }
    report.push_str("\nExport a new file. In PoE 2, open Options → Game → Item Filter. Select the file and reload it before relying on the result.");
    let draft = Draft {
        primary: Revision::new(primary, &first),
        comparison: compare
            .as_ref()
            .map(|(path, snap)| Revision::new(path, snap)),
        goals: plan.goals.clone(),
        text: added + &first.text,
        sound_root: first.custom_sound.then_some(first.source_dir),
    };
    if draft.text.len() as u64 > MAX_VARIANT {
        return Err(io::Error::other(
            "The generated filter exceeds the export size limit.",
        ));
    }
    Ok(Preview {
        report,
        export: Some(draft),
    })
}

fn compare_variant(
    output: &mut String,
    path: &Path,
    source: &FilterSnapshot,
    prefix: &Filter,
    goals: &[Goal],
) -> io::Result<()> {
    let _ = writeln!(
        output,
        "{} · Original → proposed\nLocal imports checked: {} · revision {}",
        filename(path),
        source.imports,
        &source.revision[..12]
    );
    if source.custom_sound {
        output.push_str(
            "Custom sound commands kept. Export beside this source if it is the base filter.\n",
        );
    }
    for goal in goals {
        let _ = writeln!(output, "{}", goal.description());
        let rarity = if goal.rarity == 0 {
            "Normal"
        } else {
            RARITIES[goal.rarity]
        };
        let levels = [20, 50, 80];
        for area in levels {
            sample(
                output,
                &source.filter,
                prefix,
                &goal.base,
                rarity,
                area,
                area >= goal.minimum.unwrap_or(1),
            )?;
        }
        if let Some(level) = goal.minimum.filter(|level| !levels.contains(level)) {
            sample(
                output,
                &source.filter,
                prefix,
                &goal.base,
                rarity,
                level,
                true,
            )?;
            if level > 1 {
                sample(
                    output,
                    &source.filter,
                    prefix,
                    &goal.base,
                    rarity,
                    level - 1,
                    false,
                )?;
            }
        }
        if goal.rarity != 0 {
            let different = if goal.rarity == 1 { "Rare" } else { "Normal" };
            let level = 80.max(goal.minimum.unwrap_or(1));
            sample(
                output,
                &source.filter,
                prefix,
                &goal.base,
                different,
                level,
                false,
            )?;
        }
    }
    let unrelated = [
        "Driftwood Wand",
        "Iron Ring",
        "Twig Focus",
        "Simple Bow",
        "Crude Bow",
        "Divine Orb",
        "Gold Ring",
        "Sapphire Ring",
        "Vaal Orb",
    ]
    .into_iter()
    .find(|name| {
        !goals
            .iter()
            .any(|goal| goal.base.eq_ignore_ascii_case(name))
    })
    .expect("sample list has more bases than the wanted limit");
    let _ = writeln!(output, "Unrelated drop check · {unrelated}");
    sample(
        output,
        &source.filter,
        prefix,
        unrelated,
        "Normal",
        80,
        false,
    )?;
    output.push('\n');
    Ok(())
}

fn sample(
    output: &mut String,
    original: &Filter,
    added: &Filter,
    base: &str,
    rarity: &str,
    area: u16,
    protected: bool,
) -> io::Result<()> {
    let item_level = area;
    let facts = Facts::parse(&format!(
        "BaseType: {base}\nRarity: {rarity}\nAreaLevel: {area}\nItemLevel: {item_level}",
    ))
    .map_err(io::Error::other)?;
    let old = original.summary(None, &facts);
    let new = original.summary(Some(added), &facts);
    let visibility = |trace: &str| match trace.lines().next().unwrap_or_default() {
        line if line.starts_with("Visibility · Shown") => "Shown",
        line if line.starts_with("Visibility · Hidden") => "Hidden",
        _ => "Unknown",
    };
    if if protected {
        visibility(&new) != "Shown"
            || !new
                .lines()
                .next()
                .is_some_and(|line| line.contains("Wanted base rules"))
    } else {
        old != new
    } {
        return Err(io::Error::other(
            "A representative drop did not match the proposed rules. Review the plan before exporting.",
        ));
    }
    let _ = writeln!(
        output,
        "  Area {area}, item {item_level}, {rarity} · {} → {}{}",
        visibility(&old),
        visibility(&new),
        if protected {
            " (wanted rule)"
        } else {
            " (unchanged)"
        },
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    struct Sandbox(PathBuf);
    impl Sandbox {
        fn new() -> io::Result<Self> {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir()
                .join(format!("protection-fixture-{}-{stamp}", std::process::id()));
            fs::create_dir(&path)?;
            Ok(Self(path))
        }

        fn fixture(&self, name: &str, text: &str) -> io::Result<PathBuf> {
            let path = self.0.join(name);
            fs::write(&path, text)?;
            Ok(path)
        }
    }
    impl Drop for Sandbox {
        fn drop(&mut self) {
            if let Ok(files) = fs::read_dir(&self.0) {
                for file in files.flatten() {
                    let path = file.path();
                    if file.file_type().is_ok_and(|entry| entry.is_file()) {
                        let _ = fs::remove_file(path);
                    } else {
                        let _ = fs::remove_dir(path);
                    }
                }
            }
            let _ = fs::remove_dir(&self.0);
        }
    }

    #[test]
    fn exports_portable_snapshot_with_imported_styles_and_exact_threshold() -> io::Result<()> {
        let sandbox = Sandbox::new()?;
        let child = "\u{feff}Show\n\tBaseType == \"Iron Ring\"\n\tSetTextColor 210 211 212\n\tPlayAlertSound 3 90\n\tDisableDropSound True\n";
        sandbox.fixture("child.filter", child)?;
        let original =
            "\u{feff}Import \"child.filter\"\r\nImport \"absent.filter\" Optional\r\nHide\r\n";
        let source = sandbox.fixture("strict.filter", original)?;
        let comparison = sandbox.fixture(
            "relaxed.filter",
            "Show\n\tAreaLevel < 55\n\tRarity Normal Magic\nHide\n",
        )?;
        let plan = Plan {
            goals: vec![Goal::new("Fixture Dagger", 1, "70")?],
            source: Some(source.clone()),
            comparison: Some(comparison.clone()),
            ..Plan::default()
        };
        let view = preview(&plan)?;
        assert!(view.report.contains("Comparison") || view.report.contains("relaxed.filter"));
        assert!(
            view.report
                .contains("Area 69, item 69, Normal · Hidden → Hidden (unchanged)")
        );
        assert!(
            view.report
                .contains("Area 70, item 70, Normal · Hidden → Shown (wanted rule)")
        );
        assert!(
            view.report
                .contains("Area 20, item 20, Normal · Shown → Shown (unchanged)")
        );
        assert!(
            view.report
                .contains("item 80, Rare · Hidden → Hidden (unchanged)")
        );
        assert!(view.report.contains("+ \tBaseType == \"Fixture Dagger\""));
        let out = sandbox.0.join("protected.filter");
        let draft = view.export.unwrap();
        assert!(draft.export(&source, &plan).is_err());
        draft.export(&out, &plan)?;
        let output = fs::read_to_string(&out)?;
        assert!(output.contains(child.trim_start_matches('\u{feff}')));
        assert!(!output.contains("Import \"child.filter\""));
        assert_eq!(fs::read_to_string(&source)?, original);
        let local = Filter::load(&out)?;
        let summary = |base: &str, rarity: &str, item: u16| {
            let facts = Facts::parse(&format!(
                "BaseType: {base}\nRarity: {rarity}\nItemLevel: {item}\nAreaLevel: 80"
            ))
            .unwrap();
            local.summary(None, &facts)
        };
        let wanted = summary("Fixture Dagger", "Normal", 70);
        assert!(wanted.starts_with("Visibility · Shown"));
        assert!(wanted.contains("255 225 156 255"));
        assert!(wanted.contains("Diamond"));
        assert!(wanted.contains("#2, volume 150"));
        assert!(summary("Fixture Dagger Replica", "Normal", 80).starts_with("Visibility · Hidden"));
        assert!(summary("Fixture Dagger", "Rare", 80).starts_with("Visibility · Hidden"));
        assert!(summary("Fixture Dagger", "Normal", 69).starts_with("Visibility · Hidden"));
        let other = summary("Iron Ring", "Normal", 80);
        assert!(other.starts_with("Visibility · Shown"));
        assert!(other.contains("210 211 212 255"));
        assert!(other.contains("Drop sound · Disabled"));
        Ok(())
    }

    #[test]
    fn checks_drift_rebases_and_rolls_back_a_verified_previous_export() -> io::Result<()> {
        let sandbox = Sandbox::new()?;
        let child_path = sandbox.fixture("local.filter", "Hide\n")?;
        let source = sandbox.fixture("strict.filter", "Import \"local.filter\"\n")?;
        let settings = sandbox.0.join("profile.json");
        let first_out = sandbox.0.join("before.filter");
        let second_out = sandbox.0.join("after.filter");
        let rollback = sandbox.0.join("rollback.filter");
        let mut plan = Plan::default();
        plan.change(Some(&settings), |plan| {
            plan.source = Some(source);
            plan.add_goal(Goal::new("Fixture Sword", 0, "")?)
        })?;
        let first = preview(&plan)?.export.unwrap();
        let record = first.export(&first_out, &plan)?;
        plan.change(Some(&settings), |plan| {
            plan.record(record);
            Ok(())
        })?;
        fs::write(&child_path, "Show\n")?;
        let error = first.export(&second_out, &plan).unwrap_err();
        assert!(error.to_string().contains("an import changed"));
        assert!(!second_out.exists());
        let second = preview(&plan)?.export.unwrap();
        let record = second.export(&second_out, &plan)?;
        plan.change(Some(&settings), |plan| {
            plan.record(record);
            Ok(())
        })?;
        let reopened = Plan::load(Some(&settings))?;
        let prior = reopened.previous().unwrap();
        prior.rollback(&rollback)?;
        assert_eq!(fs::read(&first_out)?, fs::read(&rollback)?);
        fs::write(&first_out, "Hide\n# edited copy\n")?;
        assert!(prior.rollback(&sandbox.0.join("unsafe.filter")).is_err());
        assert!(Goal::new("test\"\nHide", 1, "").is_err());
        Ok(())
    }

    #[test]
    fn structural_and_unsupported_rules_block_export_but_known_missing_facts_do_not()
    -> io::Result<()> {
        let sandbox = Sandbox::new()?;
        let source = sandbox.fixture("strict.filter", "Import \"missing.filter\"\nHide\n")?;
        let goal = Goal::new("Fixture Dagger", 0, "")?;
        let plan = Plan {
            goals: vec![goal],
            source: Some(source.clone()),
            ..Plan::default()
        };
        let missing = preview(&plan)?;
        assert!(missing.report.contains("Import unavailable"));
        assert!(missing.export.is_none());
        fs::write(&source, "Show\n  UnknownDirective True\nHide\n")?;
        let unknown = preview(&plan)?;
        assert!(unknown.report.contains("Unsupported keyword"));
        assert!(unknown.export.is_none());
        fs::write(
            &source,
            "Show\n  HasExplicitMod >=1 \"Fixture Affix\"\nHide\n",
        )?;
        let known = preview(&plan)?;
        assert!(known.report.contains("Unknown → Shown"));
        assert!(known.export.is_some());
        Ok(())
    }

    #[test]
    fn custom_sounds_keep_their_original_directory() -> io::Result<()> {
        let sandbox = Sandbox::new()?;
        let source = sandbox.fixture(
            "sounds.filter",
            "Show\n  Class \"Currency\"\n  CustomAlertSoundOptional \"local.ogg\"\nHide\n",
        )?;
        let other = sandbox.0.join("elsewhere");
        fs::create_dir(&other)?;
        let plan = Plan {
            goals: vec![Goal::new("Fixture Dagger", 0, "")?],
            source: Some(source),
            ..Plan::default()
        };
        let view = preview(&plan)?;
        assert!(view.report.contains("Custom sound commands kept"));
        let draft = view.export.unwrap();
        assert!(
            draft
                .export(&other.join("protected.filter"), &plan)
                .is_err()
        );
        let beside = sandbox.0.join("protected.filter");
        draft.export(&beside, &plan)?;
        assert!(fs::read_to_string(beside)?.contains("CustomAlertSoundOptional \"local.ogg\""));
        Ok(())
    }
}
