use std::{
    cmp::Ordering,
    collections::BTreeMap,
    fmt::{self, Write},
    fs::File,
    io::{self, Read},
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use crate::item_inspection::ItemSnapshot;

pub const FACT_LIMIT: usize = 2048;
pub const EMPTY_FACTS: &str =
    "BaseType: ?\nClass: ?\nRarity: ?\nAreaLevel: ?\nItemLevel: ?\nIdentified: ?";
const FILTER_LIMIT: u64 = 8 * 1024 * 1024;
const IMPORT_LIMIT: usize = 64;
const DEPTH_LIMIT: usize = 16;
const TRACE_LIMIT: usize = 120;
const BLOCK_LIMIT: usize = 20_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Count,
    Rarity,
    Flag,
}

fn field_kind(key: &str) -> Option<Kind> {
    Some(match key {
        "BaseType" | "Class" => Kind::Text,
        "AreaLevel"
        | "ItemLevel"
        | "DropLevel"
        | "StackSize"
        | "Quality"
        | "Sockets"
        | "WaystoneTier"
        | "GemLevel"
        | "Width"
        | "Height"
        | "BaseArmour"
        | "BaseEvasion"
        | "BaseEnergyShield"
        | "BaseDefencePercentile"
        | "UnidentifiedItemTier" => Kind::Count,
        "Rarity" => Kind::Rarity,
        "Identified" | "Corrupted" | "Mirrored" | "AlwaysShow" | "HasImplicitMod"
        | "AnyEnchantment" | "HasVaalUniqueMod" | "IsVaalUnique" | "TwiceCorrupted" => Kind::Flag,
        _ => return None,
    })
}

fn rarity(value: &str) -> Option<u8> {
    ["normal", "magic", "rare", "unique"]
        .iter()
        .position(|name| value.eq_ignore_ascii_case(name))
        .map(|i| i as u8)
}

fn flag(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn valid_value(kind: Kind, value: &str) -> bool {
    match kind {
        Kind::Text => !value.trim().is_empty(),
        Kind::Count => value.parse::<u32>().is_ok(),
        Kind::Rarity => rarity(value).is_some(),
        Kind::Flag => flag(value).is_some(),
    }
}

#[derive(Default)]
pub struct Facts(BTreeMap<String, String>);

impl Facts {
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.encode_utf16().take(FACT_LIMIT + 1).count() > FACT_LIMIT {
            return Err("Item facts are too long.".into());
        }
        let mut map = BTreeMap::new();
        for (i, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let n = i + 1;
            let (key, value) = line.split_once(':').ok_or_else(|| {
                format!("Item facts line {n}. Use a field name followed by a colon.")
            })?;
            let (key, value) = (key.trim(), value.trim());
            let kind = field_kind(key)
                .ok_or_else(|| format!("Item facts line {n}. Unsupported field {key}."))?;
            if !matches!(value, "" | "?") && !valid_value(kind, value) {
                return Err(format!("Item facts line {n}. Invalid value for {key}."));
            }
            if map.insert(key.into(), value.into()).is_some() {
                return Err(format!(
                    "Item facts line {n}. {key} has already been entered."
                ));
            }
        }
        Ok(Self(map))
    }

    pub fn matches_copied_identity(&self, item: &ItemSnapshot) -> bool {
        [
            (
                "BaseType",
                item.base.as_ref().map_or("?", |base| base.value.as_str()),
            ),
            ("Class", &item.class.value),
            ("Rarity", &item.rarity.value),
        ]
        .into_iter()
        .all(|(key, expected)| {
            self.0
                .get(key)
                .is_some_and(|value| value.eq_ignore_ascii_case(expected))
        })
    }
}

pub fn facts_from_copy(item: &ItemSnapshot) -> String {
    let mut out = String::new();
    let base = item.base.as_ref().map_or("?", |base| base.value.as_str());
    let _ = writeln!(
        out,
        "BaseType: {base}\nClass: {}\nRarity: {}\nAreaLevel: ?",
        item.class.value, item.rarity.value
    );
    if let Some(field) = &item.item_level {
        let _ = writeln!(out, "ItemLevel: {}", field.value);
    }
    if let Some(field) = &item.waystone_tier {
        let _ = writeln!(out, "WaystoneTier: {}", field.value);
    }
    out.push_str("Identified: ?\nCorrupted: ?\nSockets: ?\nQuality: ?");
    out
}

#[derive(Debug, PartialEq, Eq)]
struct At {
    file: Arc<PathBuf>,
    line: usize,
}

impl fmt::Display for At {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}:{}", self.file.display(), self.line)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operator {
    Default,
    Equal,
    Exact,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}

impl Operator {
    fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "=" => Self::Equal,
            "==" => Self::Exact,
            "!" | "!=" => Self::NotEqual,
            "<" => Self::Less,
            "<=" => Self::LessEqual,
            ">" => Self::Greater,
            ">=" => Self::GreaterEqual,
            _ => return None,
        })
    }

    fn test(self, order: Ordering) -> bool {
        match self {
            Self::Default | Self::Equal | Self::Exact => order.is_eq(),
            Self::NotEqual => order.is_ne(),
            Self::Less => order.is_lt(),
            Self::LessEqual => order.is_le(),
            Self::Greater => order.is_gt(),
            Self::GreaterEqual => order.is_ge(),
        }
    }
}

struct Condition {
    at: At,
    text: String,
    check: Check,
}
enum Check {
    Field {
        key: String,
        kind: Kind,
        op: Operator,
        values: Vec<String>,
    },
    Unknown(&'static str),
    GameOnly,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Truth {
    Yes,
    No,
    Unknown,
}

impl Condition {
    fn test(&self, facts: &Facts) -> (Truth, String) {
        let Check::Field {
            key,
            kind,
            op,
            values,
        } = &self.check
        else {
            let reason = match self.check {
                Check::Unknown(reason) => reason,
                Check::GameOnly => {
                    "Requires modifier names known in the ground state. Copied affixes cannot establish this."
                }
                Check::Field { .. } => unreachable!(),
            };
            return (Truth::Unknown, reason.into());
        };
        let Some(value) = facts.0.get(key).filter(|v| !matches!(v.as_str(), "" | "?")) else {
            return (Truth::Unknown, format!("{key} is unknown for this drop"));
        };
        let matches = match kind {
            Kind::Text => {
                let lower = value.to_lowercase();
                values.iter().any(|wanted| {
                    if *op == Operator::Exact {
                        lower == *wanted
                    } else {
                        lower.contains(wanted)
                    }
                })
            }
            Kind::Count => op.test(
                value
                    .parse::<u32>()
                    .unwrap()
                    .cmp(&values[0].parse().unwrap()),
            ),
            Kind::Rarity => values
                .iter()
                .any(|wanted| op.test(rarity(value).cmp(&rarity(wanted)))),
            Kind::Flag => op.test(flag(value).cmp(&flag(&values[0]))),
        };
        (
            if matches { Truth::Yes } else { Truth::No },
            format!("entered {value}"),
        )
    }
}

const FIELDS: usize = 11;
const LABELS: [&str; FIELDS] = [
    "Visibility",
    "Text colour",
    "Border colour",
    "Background colour",
    "Font size",
    "Minimap icon",
    "Light beam",
    "Built-in alert",
    "Custom alert",
    "Drop sound",
    "Drop sound if alert",
];
const DEFAULTS: [&str; FIELDS] = [
    "Shown",
    "Game default",
    "Game default",
    "Game default",
    "Game default",
    "Game default",
    "Game default",
    "Game default",
    "Game default",
    "Game default",
    "Game default",
];

struct Action {
    field: usize,
    value: Option<String>,
    at: At,
    malformed: bool,
}
struct Block {
    at: At,
    visibility: &'static str,
    conditions: Vec<Condition>,
    actions: Vec<Action>,
    continues: bool,
    unrecognized: bool,
}

enum Entry {
    Block(Block),
    Note(At, String),
    Gap(At, String),
}

#[derive(Clone, Copy)]
enum Value<'a> {
    Fixed {
        value: &'a str,
        at: Option<&'a At>,
        mixed_origin: bool,
    },
    Unknown,
}
type State<'a> = [Value<'a>; FIELDS];

impl<'a> Value<'a> {
    fn known(value: &'a str, at: Option<&'a At>) -> Self {
        Self::Fixed {
            value,
            at,
            mixed_origin: false,
        }
    }

    fn merge(self, other: Self) -> Self {
        match (self, other) {
            (
                Self::Fixed {
                    value,
                    at,
                    mixed_origin,
                },
                Self::Fixed {
                    value: other,
                    at: other_at,
                    mixed_origin: other_mixed,
                },
            ) if value == other => {
                let mixed_origin = mixed_origin || other_mixed || at != other_at;
                Self::Fixed {
                    value,
                    at: if mixed_origin { None } else { at },
                    mixed_origin,
                }
            }
            _ => Self::Unknown,
        }
    }
}

fn join<'a>(left: &mut Option<State<'a>>, right: State<'a>) {
    *left = Some(match *left {
        Some(state) => std::array::from_fn(|i| state[i].merge(right[i])),
        None => right,
    });
}

pub struct Filter(Vec<Entry>);

struct LoadedFilter {
    filter: Filter,
    expanded: Option<Expanded>,
    folder: PathBuf,
    imports: usize,
}

#[cfg(windows)]
pub struct FilterSnapshot {
    pub filter: Filter,
    pub text: String,
    pub revision: String,
    pub source_dir: PathBuf,
    pub imports: usize,
    pub custom_sound: bool,
}

#[derive(Default)]
struct Expanded {
    text: String,
    versions: Vec<String>,
    custom_sound: bool,
}

impl Filter {
    pub fn load(selected: &Path) -> io::Result<Self> {
        Self::load_source(selected, false).map(|loaded| loaded.filter)
    }

    #[cfg(windows)]
    pub fn snapshot(selected: &Path) -> io::Result<FilterSnapshot> {
        let loaded = Self::load_source(selected, true)?;
        let expanded = loaded.expanded.expect("snapshot collecting enabled");
        let revision = crate::storage::fingerprint(expanded.versions.join("\n").as_bytes())?;
        Ok(FilterSnapshot {
            filter: loaded.filter,
            text: expanded.text,
            revision,
            source_dir: loaded.folder,
            imports: loaded.imports,
            custom_sound: expanded.custom_sound,
        })
    }

    fn load_source(selected: &Path, expand: bool) -> io::Result<LoadedFilter> {
        if !filter_extension(selected) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Choose a .filter file.",
            ));
        }
        // The picker supplies a local file. Network shares and device paths can
        // block file reads, and the tracer does not need them.
        if !local_path(selected) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Choose a local .filter file.",
            ));
        }
        let primary = selected.canonicalize()?;
        let root = primary.parent().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "Filter directory missing.")
        })?;
        let mut loader = Loader {
            root,
            parents: Vec::new(),
            entries: Vec::new(),
            bytes: FILTER_LIMIT,
            imports: 0,
            expanded: expand.then(Expanded::default),
        };
        loader.read(primary.clone())?;
        Ok(LoadedFilter {
            filter: Self(loader.entries),
            expanded: loader.expanded,
            folder: root.to_owned(),
            imports: loader.imports,
        })
    }

    #[cfg(windows)]
    pub fn generated_rules(text: &str) -> Self {
        let root = Path::new("");
        let mut loader = Loader {
            root,
            parents: Vec::new(),
            entries: Vec::new(),
            bytes: FILTER_LIMIT,
            imports: 0,
            expanded: None,
        };
        loader.parse_text(&Arc::new(PathBuf::from("Wanted base rules")), text);
        Self(loader.entries)
    }

    #[cfg(windows)]
    pub fn issues(&self) -> Vec<String> {
        self.0
            .iter()
            .filter_map(|entry| match entry {
                Entry::Gap(at, reason) => Some(format!("{at} · {reason}")),
                Entry::Block(block) => {
                    if let Some(condition) = block.conditions.iter().find_map(|condition| {
                        if let Check::Unknown(reason) = condition.check {
                            Some(format!("{} · {} · {reason}", condition.at, condition.text))
                        } else {
                            None
                        }
                    }) {
                        Some(condition)
                    } else {
                        block
                            .actions
                            .iter()
                            .find(|action| action.malformed)
                            .map(|action| {
                                format!("{} · Unsupported {}", action.at, LABELS[action.field])
                            })
                    }
                }
                _ => None,
            })
            .take(8)
            .collect()
    }

    #[cfg(windows)]
    pub fn summary(&self, prefix: Option<&Self>, facts: &Facts) -> String {
        let entries = prefix
            .into_iter()
            .flat_map(|prefix| &prefix.0)
            .chain(&self.0);
        Self::trace_entries(entries, facts, false)
    }

    pub fn trace(&self, facts: &Facts) -> String {
        Self::trace_entries(self.0.iter(), facts, true)
    }

    fn trace_entries<'a>(
        entries: impl Iterator<Item = &'a Entry>,
        facts: &Facts,
        include_log: bool,
    ) -> String {
        let mut running = Some(DEFAULTS.map(|text| Value::known(text, None)));
        let mut stopped = None;
        let mut log = TraceLog::default();
        let mut first_gap = None;
        for entry in entries {
            let Some(state) = running else { break };
            match entry {
                Entry::Note(at, note) => {
                    if include_log {
                        log.record(true, format!("{at} · {note}"));
                    }
                }
                Entry::Gap(at, reason) => {
                    first_gap.get_or_insert((at, reason));
                    if include_log {
                        log.record(true, format!("{at} · Unresolved · {reason}"));
                    }
                    let unknown = [Value::Unknown; FIELDS];
                    running = Some(unknown);
                    join(&mut stopped, unknown);
                }
                Entry::Block(block) => {
                    let (truth, reasons) = block.test(facts);
                    let verb = match truth {
                        Truth::Yes => "Matched",
                        Truth::No => "Skipped",
                        Truth::Unknown => "Possible match",
                    };
                    let flow = if block.continues { " · Continue" } else { "" };
                    if include_log {
                        log.record(
                            truth != Truth::No,
                            format!("{} · {verb} {}{flow}", block.at, block.visibility),
                        );
                        for reason in reasons.lines().filter(|line| !line.is_empty()) {
                            log.record(truth != Truth::No, reason.into());
                        }
                    }
                    if truth == Truth::No {
                        continue;
                    }
                    let mut matched = if block.unrecognized {
                        [Value::Unknown; FIELDS]
                    } else {
                        state
                    };
                    matched[0] = Value::known(block.visibility, Some(&block.at));
                    for action in &block.actions {
                        if !block.unrecognized {
                            matched[action.field] =
                                action.value.as_deref().map_or(Value::Unknown, |value| {
                                    Value::known(value, Some(&action.at))
                                });
                        }
                        if include_log {
                            log.record(
                                true,
                                format!(
                                    "  {} · {} · {}",
                                    action.at,
                                    LABELS[action.field],
                                    action.value.as_deref().unwrap_or("Unknown")
                                ),
                            );
                        }
                    }
                    if truth == Truth::Yes {
                        running = None;
                    }
                    if block.continues {
                        join(&mut running, matched);
                    } else {
                        join(&mut stopped, matched);
                    }
                }
            }
        }
        if let Some(state) = running {
            join(&mut stopped, state);
        }
        let state = stopped.unwrap_or([Value::Unknown; FIELDS]);
        let mut result = String::new();
        for (label, setting) in LABELS.iter().zip(state) {
            let _ = write!(result, "{label} · ");
            match setting {
                Value::Fixed {
                    value,
                    at,
                    mixed_origin,
                } => {
                    result.push_str(value);
                    if let Some(at) = at {
                        let _ = write!(result, " · {at}");
                    }
                    if mixed_origin {
                        result.push_str(" · source depends on missing facts");
                    } else if at.is_none() && *label == "Visibility" {
                        result.push_str(" · filter default");
                    }
                }
                Value::Unknown => result.push_str("Unknown"),
            }
            result.push('\n');
            if *label == "Visibility"
                && let Some((at, reason)) = first_gap
            {
                let _ = writeln!(result, "Check filter · {at} · {reason}");
                result.push_str("Fix the reported rule or import, or choose another filter. Then trace again.\n\n");
            }
        }
        if include_log {
            result.push_str("\nRule order · evaluated using the given drop facts\n");
            log.write(&mut result);
        }
        result
    }
}

#[derive(Default)]
struct TraceLog {
    rows: Vec<String>,
    skipped: usize,
    omitted: usize,
}

impl TraceLog {
    fn record(&mut self, important: bool, text: String) {
        if self.rows.len() == TRACE_LIMIT || !important && self.skipped >= 60 {
            self.omitted += 1;
            return;
        }
        self.skipped += usize::from(!important);
        self.rows.push(text.chars().take(240).collect());
    }

    fn write(self, out: &mut String) {
        for row in self.rows {
            let _ = writeln!(out, "{row}");
        }
        if self.omitted != 0 {
            let _ = writeln!(
                out,
                "{} more trace entries omitted. Final settings above include every evaluated block.",
                self.omitted
            );
        }
    }
}

impl Block {
    fn test(&self, facts: &Facts) -> (Truth, String) {
        let mut lines = String::new();
        let mut verdict = Truth::Yes;
        for cond in &self.conditions {
            let (truth, detail) = cond.test(facts);
            if truth == Truth::No {
                return (
                    Truth::No,
                    format!("\n  {} · {} · {detail}", cond.at, cond.text),
                );
            }
            if truth == Truth::Unknown {
                verdict = Truth::Unknown;
            }
            if lines.len() < 640 || truth == Truth::Unknown && lines.len() < 1024 {
                let _ = writeln!(lines, "  {} · {} · {detail}", cond.at, cond.text);
            }
        }
        (verdict, lines)
    }
}

struct Loader<'a> {
    root: &'a Path,
    parents: Vec<PathBuf>,
    entries: Vec<Entry>,
    bytes: u64,
    imports: usize,
    expanded: Option<Expanded>,
}

impl Loader<'_> {
    fn read(&mut self, path: PathBuf) -> io::Result<()> {
        if !local_path(&path) || !path.starts_with(self.root) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Import is outside the selected local filter folder.",
            ));
        }
        if self.parents.contains(&path) || self.parents.len() == DEPTH_LIMIT {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Cyclic import or import depth exceeded.",
            ));
        }
        let file = File::open(&path)?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Expected a regular filter file.",
            ));
        }
        let mut text = String::new();
        file.take(self.bytes + 1).read_to_string(&mut text)?;
        if text.len() as u64 > self.bytes {
            self.bytes = 0;
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Expanded filter exceeds 8 MiB.",
            ));
        }
        self.bytes -= text.len() as u64;
        let name = Arc::new(path.strip_prefix(self.root).unwrap_or(&path).to_owned());
        #[cfg(windows)]
        if let Some(expanded) = &mut self.expanded {
            expanded
                .versions
                .push(crate::storage::fingerprint(text.as_bytes())?);
        }
        self.parents.push(path);
        self.parse_text(&name, &text);
        self.parents.pop();
        Ok(())
    }

    fn parse_text(&mut self, name: &Arc<PathBuf>, text: &str) {
        let mut block = None;
        for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let at = At {
                file: Arc::clone(name),
                line: index + 1,
            };
            if self.entries.len() >= BLOCK_LIMIT {
                block = None;
                self.entries.push(Entry::Gap(
                    at,
                    "Remaining filter exceeds the trace block limit.".into(),
                ));
                break;
            }
            if line.len() > 64 * 1024 {
                block = None;
                self.entries
                    .push(Entry::Gap(at, "Filter line exceeds 64 KiB.".into()));
                continue;
            }
            let parsed = tokens(line);
            if let Some(expanded) = &mut self.expanded {
                match parsed
                    .as_deref()
                    .ok()
                    .and_then(|tokens| tokens.first())
                    .map(String::as_str)
                {
                    Some("Import") => expanded.text.push_str("# Import expanded below\n"),
                    command => {
                        expanded.custom_sound |= matches!(
                            command,
                            Some("CustomAlertSound" | "CustomAlertSoundOptional")
                        ) && parsed
                            .as_deref()
                            .ok()
                            .and_then(|tokens| tokens.get(1))
                            .is_none_or(|arg| arg != "None");
                        expanded.text.push_str(line);
                        expanded.text.push('\n');
                    }
                }
            }
            let tokens = match parsed {
                Ok(tokens) if tokens.is_empty() => continue,
                Ok(tokens) => tokens,
                Err(reason) => {
                    block = None;
                    self.entries.push(Entry::Gap(at, reason.into()));
                    continue;
                }
            };
            let args = &tokens[1..];
            match tokens[0].as_str() {
                "Show" | "Hide" | "Minimal" | "Import" => {
                    self.flush(&mut block);
                    match tokens[0].as_str() {
                        "Import" => self.import(at, args),
                        action @ ("Show" | "Hide") if args.is_empty() => {
                            let visibility = if action == "Show" { "Shown" } else { "Hidden" };
                            block = Some(Block {
                                at,
                                visibility,
                                conditions: Vec::new(),
                                actions: Vec::new(),
                                continues: false,
                                unrecognized: false,
                            });
                        }
                        _ => self.entries.push(Entry::Gap(
                            at,
                            "Unsupported block header for standard PoE 2 filters.".into(),
                        )),
                    }
                }
                _ => match &mut block {
                    Some(block) => parse_line(block, at, &tokens),
                    None => self.entries.push(Entry::Gap(
                        at,
                        "Unrecognized syntax outside a Show or Hide block.".into(),
                    )),
                },
            }
        }
        self.flush(&mut block);
    }

    fn flush(&mut self, block: &mut Option<Block>) {
        if let Some(block) = block.take() {
            self.entries.push(Entry::Block(block));
        }
    }

    fn import(&mut self, at: At, args: &[String]) {
        let (relative, optional) = match args {
            [name] => (Path::new(name), false),
            [name, option] if option == "Optional" => (Path::new(name), true),
            _ => {
                self.entries
                    .push(Entry::Gap(at, "Invalid Import syntax.".into()));
                return;
            }
        };
        if self.imports >= IMPORT_LIMIT {
            self.entries
                .push(Entry::Gap(at, "More than 64 imports.".into()));
            return;
        }
        self.imports += 1;
        if !filter_extension(relative)
            || relative.to_string_lossy().contains(':')
            || relative
                .components()
                .any(|c| !matches!(c, Component::Normal(_)))
        {
            self.entries.push(Entry::Gap(
                at,
                "Import must name a .filter inside the selected filter folder.".into(),
            ));
            return;
        }
        let path = match self.root.join(relative).canonicalize() {
            Ok(path) => path,
            Err(error) => {
                self.entries
                    .push(if optional && error.kind() == io::ErrorKind::NotFound {
                        Entry::Note(
                            at,
                            format!("Optional import absent · {}", relative.display()),
                        )
                    } else {
                        Entry::Gap(
                            at,
                            format!(
                                "Import unavailable · {} · {}",
                                relative.display(),
                                error.kind()
                            ),
                        )
                    });
                return;
            }
        };
        let index = self.entries.len();
        match self.read(path) {
            Ok(()) => self.entries.insert(
                index,
                Entry::Note(at, format!("Import · {}", relative.display())),
            ),
            Err(error) => self.entries.insert(
                index,
                Entry::Gap(
                    at,
                    format!("Import unavailable · {} · {error}", relative.display()),
                ),
            ),
        }
    }
}

pub fn filter_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("filter"))
}

pub fn local_path(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::path::Prefix;
        matches!(path.components().next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    }
    #[cfg(not(windows))]
    {
        path.is_absolute()
    }
}

fn parse_line(block: &mut Block, at: At, tokens: &[String]) {
    let key = tokens[0].as_str();
    let args = &tokens[1..];
    if key == "Continue" && args.is_empty() {
        block.continues = true;
        return;
    }
    if let Some((field, value)) = style(key, args) {
        let custom_sound = field == 8
            && matches!(args.len(), 1 | 2)
            && !args[0].trim().is_empty()
            && args
                .get(1)
                .is_none_or(|volume| volume.parse::<u16>().is_ok_and(|value| value <= 300));
        let malformed = value.is_none() && !custom_sound;
        block.actions.push(Action {
            field,
            value,
            at,
            malformed,
        });
        return;
    }
    let mut check = if matches!(key, "HasExplicitMod" | "HasEnchantment") {
        if named_condition(args) {
            Check::GameOnly
        } else {
            Check::Unknown("Unsupported modifier condition operands.")
        }
    } else if let Some(kind) = field_kind(key) {
        condition(key, kind, args).unwrap_or(Check::Unknown("Unsupported condition operands."))
    } else {
        block.unrecognized = true;
        Check::Unknown("Unsupported keyword. The block may affect the result.")
    };
    if matches!(key, "BaseType" | "Class") {
        for previous in block
            .conditions
            .iter_mut()
            .filter(|prior| prior.text.split_whitespace().next() == Some(key))
        {
            previous.check = Check::Unknown(
                "Multiple lines for the same text field are outside this evaluator.",
            );
            check = Check::Unknown(
                "Multiple lines for the same text field are outside this evaluator.",
            );
        }
    }
    block.conditions.push(Condition {
        at,
        text: tokens.join(" "),
        check,
    });
}

fn named_condition(args: &[String]) -> bool {
    let Some(first) = args.first() else {
        return false;
    };
    let names = if let Some(op) = [">=", "<=", "==", "=", ">", "<", "!="]
        .into_iter()
        .find(|op| first.starts_with(op))
    {
        let count = &first[op.len()..];
        if count.is_empty() {
            if args
                .get(1)
                .is_none_or(|value| value.parse::<u32>().is_err())
            {
                return false;
            }
            &args[2..]
        } else {
            if count.parse::<u32>().is_err() {
                return false;
            }
            &args[1..]
        }
    } else {
        args
    };
    !names.is_empty() && names.iter().all(|name| !name.trim().is_empty())
}

fn condition(key: &str, kind: Kind, args: &[String]) -> Option<Check> {
    let mut values: Vec<_> = args.iter().map(String::as_str).collect();
    let first = *values.first()?;
    let mut op = Operator::Default;
    if let Some(prefix) = ["==", "!=", "<=", ">=", "=", "!", "<", ">"]
        .into_iter()
        .find(|prefix| first.starts_with(prefix))
    {
        op = Operator::parse(prefix)?;
        let suffix = &first[prefix.len()..];
        if suffix.is_empty() {
            values.remove(0);
        } else {
            values[0] = suffix;
        }
    }
    let list = kind == Kind::Text
        || kind == Kind::Rarity
            && matches!(op, Operator::Default | Operator::Equal | Operator::Exact);
    if values.is_empty()
        || !list && values.len() != 1
        || !values.iter().all(|v| valid_value(kind, v))
    {
        return None;
    }
    if kind == Kind::Text && !matches!(op, Operator::Default | Operator::Equal | Operator::Exact)
        || kind == Kind::Flag
            && !matches!(
                op,
                Operator::Default | Operator::Equal | Operator::Exact | Operator::NotEqual
            )
    {
        return None;
    }
    Some(Check::Field {
        key: key.into(),
        kind,
        op,
        values: values.iter().map(|v| v.to_lowercase()).collect(),
    })
}

fn style(key: &str, args: &[String]) -> Option<(usize, Option<String>)> {
    let words = |count| args.len() == count && args.iter().all(|v| !v.trim().is_empty());
    let joined = || args.join(" ");
    let none = |word: &str| words(1) && args[0].eq_ignore_ascii_case(word);
    let number = |index: usize, max: u16| {
        args.get(index)
            .and_then(|v| v.parse::<u16>().ok())
            .is_some_and(|n| n <= max)
    };
    let colours = [
        "Red", "Green", "Blue", "Brown", "White", "Yellow", "Cyan", "Grey", "Orange", "Pink",
        "Purple",
    ];
    let is_colour = |index| {
        args.get(index)
            .is_some_and(|value: &String| colours.contains(&value.as_str()))
    };
    let colour = |default_alpha| {
        if matches!(args.len(), 3 | 4) && (0..args.len()).all(|i| number(i, 255)) {
            let alpha = args.get(3).map_or(default_alpha, String::as_str);
            Some(format!("{} {} {} {alpha}", args[0], args[1], args[2]))
        } else {
            None
        }
    };
    let setting = match key {
        "SetTextColor" => (1, colour("255")),
        "SetBorderColor" => (2, colour("255")),
        "SetBackgroundColor" => (3, colour("240")),
        "SetFontSize" => (
            4,
            (words(1) && number(0, 45) && args[0] != "0").then(joined),
        ),
        "MinimapIcon" => (
            5,
            (none("-1")
                || words(3)
                    && number(0, 2)
                    && is_colour(1)
                    && [
                        "Circle",
                        "Diamond",
                        "Hexagon",
                        "Square",
                        "Star",
                        "Triangle",
                        "Cross",
                        "Moon",
                        "Raindrop",
                        "Kite",
                        "Pentagon",
                        "UpsideDownHouse",
                    ]
                    .contains(&args[2].as_str()))
            .then(joined),
        ),
        "PlayEffect" => (
            6,
            (none("None")
                || matches!(args.len(), 1 | 2)
                    && is_colour(0)
                    && (args.len() == 1 || args[1] == "Temp"))
                .then(joined),
        ),
        "PlayAlertSound" | "PlayAlertSoundPositional" => {
            let valid = none("None")
                || matches!(args.len(), 1 | 2)
                    && (number(0, 16) && args[0] != "0"
                        || [
                            "ShAlchemy",
                            "ShBlessed",
                            "ShChaos",
                            "ShDivine",
                            "ShExalted",
                            "ShFusing",
                            "ShGeneral",
                            "ShMirror",
                            "ShRegal",
                            "ShVaal",
                        ]
                        .contains(&args[0].as_str()))
                    && (args.len() == 1 || number(1, 300));
            (
                7,
                valid.then(|| {
                    if none("None") {
                        "None".into()
                    } else {
                        format!(
                            "#{id}, volume {volume}{position}",
                            id = args[0],
                            volume = args.get(1).map_or("50", String::as_str),
                            position = if key.ends_with("Positional") {
                                " (positional)"
                            } else {
                                ""
                            }
                        )
                    }
                }),
            )
        }
        "CustomAlertSound" | "CustomAlertSoundOptional" => (
            8,
            if none("None") && key == "CustomAlertSound" {
                Some("None".into())
            } else {
                None
            },
        ),
        "DisableDropSound" => (
            9,
            (args.is_empty() || none("True")).then(|| "Disabled".into()),
        ),
        "EnableDropSound" => (9, args.is_empty().then(|| "Enabled".into())),
        "DisableDropSoundIfAlertSound" => (
            10,
            args.is_empty()
                .then(|| "Disabled when an alert plays".into()),
        ),
        "EnableDropSoundIfAlertSound" => (
            10,
            args.is_empty()
                .then(|| "Enabled when an alert plays".into()),
        ),
        _ => return None,
    };
    Some(setting)
}

fn tokens(line: &str) -> Result<Vec<String>, &'static str> {
    let mut words = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '#' {
            break;
        }
        if c.is_whitespace() {
            continue;
        }
        if c == '"' {
            let mut word = String::new();
            loop {
                match chars.next() {
                    Some('"') => break,
                    Some(c) => word.push(c),
                    None => return Err("Missing closing quote."),
                }
            }
            if word.is_empty()
                || chars
                    .peek()
                    .is_some_and(|c| !c.is_whitespace() && *c != '#')
            {
                return Err("Malformed quoted value.");
            }
            words.push(word);
        } else {
            let mut word = String::from(c);
            while let Some(c) = chars.next_if(|c| !c.is_whitespace() && *c != '#') {
                if c == '"' {
                    return Err("Separate quoted values with spaces.");
                }
                word.push(c);
            }
            words.push(word);
        }
    }
    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    const BOW: &str = "Class: Bows\nBaseType: Test Dualstring Bow\nRarity: Rare";

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let epoch = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir =
                std::env::temp_dir().join(format!("poe2-trace-{}-{epoch}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }

        fn main(&self, text: &str) -> Filter {
            let path = self.0.join("fixture.filter");
            fs::write(&path, text).unwrap();
            Filter::load(&path).unwrap()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            for name in ["fixture.filter", "exceptions.filter"] {
                let _ = fs::remove_file(self.0.join(name));
            }
            let _ = fs::remove_dir(&self.0);
        }
    }

    #[test]
    fn area_boundary_and_early_matching_exception_explain_visibility() {
        let fixture = Fixture::new();
        let rules = fixture.main("Show\n BaseType == \"Test Dualstring Bow\"\n ItemLevel >=82\n SetFontSize 45\nHide\n Class \"Bows\"\n AreaLevel >= 70\nShow");
        let check = |extra| rules.trace(&Facts::parse(&format!("{BOW}\n{extra}")).unwrap());
        let lower = check("AreaLevel: 69\nItemLevel: 70");
        assert!(lower.starts_with("Visibility · Shown · fixture.filter:8"));
        let hidden = check("AreaLevel: 70\nItemLevel: 70");
        assert!(hidden.starts_with("Visibility · Hidden · fixture.filter:5"));
        assert!(hidden.contains("fixture.filter:7 · AreaLevel >= 70 · entered 70"));
        let exception = check("AreaLevel: 80\nItemLevel: 82");
        assert!(exception.starts_with("Visibility · Shown · fixture.filter:1"));
        assert!(exception.contains("Font size · 45 · fixture.filter:4"));
        assert!(!exception.contains("Matched Hidden"));
        let unknown = check("AreaLevel: ?\nItemLevel: 70");
        assert!(unknown.starts_with("Visibility · Unknown"));
        assert!(unknown.contains("AreaLevel is unknown for this drop"));
    }

    #[test]
    fn continued_actions_carry_forward_by_channel_and_later_actions_replace_them() {
        let fixture = Fixture::new();
        let rules = fixture.main("Hide\n Rarity >= Magic\n SetTextColor 10 20 30\n SetBackgroundColor 20 25 30\n PlayEffect Orange Temp\n Continue\nShow\n BaseType == \"Test Dualstring Bow\"\n SetTextColor 50 60 70 225\n PlayEffect None\n MinimapIcon 1 Cyan Diamond");
        let report = rules.trace(&Facts::parse(BOW).unwrap());
        assert!(report.starts_with("Visibility · Shown · fixture.filter:7"));
        assert!(report.contains("Text colour · 50 60 70 225 · fixture.filter:9"));
        assert!(report.contains("Background colour · 20 25 30 240 · fixture.filter:4"));
        assert!(report.contains("Light beam · None · fixture.filter:10"));
        assert!(report.contains("Minimap icon · 1 Cyan Diamond · fixture.filter:11"));
        assert!(report.contains("Matched Hidden · Continue"));
    }

    #[test]
    fn unknown_branch_can_leave_visibility_known_and_styling_unknown() {
        let fixture = Fixture::new();
        let rules = fixture.main(
            "Show\n Identified True\n SetFontSize 45\n Continue\nShow\n SetBorderColor 20 40 60",
        );
        let report = rules.trace(&Facts::parse(BOW).unwrap());
        assert!(report.starts_with("Visibility · Shown · fixture.filter:5"));
        assert!(report.contains("Font size · Unknown"));
        assert!(report.contains("Border colour · 20 40 60 255 · fixture.filter:6"));
        assert!(report.contains("Identified is unknown for this drop"));
        let rules = fixture.main("Show\n Identified True\n SetFontSize 45");
        let report = rules.trace(&Facts::parse(BOW).unwrap());
        assert!(report.starts_with("Visibility · Shown · source depends on missing facts"));
        assert!(report.contains("Font size · Unknown"));
    }

    #[test]
    fn processes_local_imports_in_order_and_reports_optional_and_required_absences() {
        let fixture = Fixture::new();
        fs::write(
            fixture.0.join("exceptions.filter"),
            "Show\n BaseType \"Test Dualstring\"\n SetFontSize 42\n Continue",
        )
        .unwrap();
        let facts = Facts::parse(BOW).unwrap();
        let rules = fixture.main(
            "Import \"absent.filter\" Optional\nImport \"exceptions.filter\"\nHide\n Class Bows",
        );
        let result = rules.trace(&facts);
        assert!(result.starts_with("Visibility · Hidden · fixture.filter:3"));
        assert!(result.contains("Font size · 42 · exceptions.filter:3"));
        assert!(result.contains("fixture.filter:1 · Optional import absent"));
        assert!(result.contains("fixture.filter:2 · Import · exceptions.filter"));
        let unknown = fixture.main("Import \"absent.filter\"\nHide").trace(&facts);
        assert!(unknown.starts_with("Visibility · Unknown"));
        assert!(
            unknown
                .lines()
                .nth(1)
                .unwrap_or_default()
                .contains("Import unavailable · absent.filter")
        );
        let blocked = fixture
            .main("Import \"../outside.filter\" Optional\nHide")
            .trace(&facts);
        assert!(blocked.starts_with("Visibility · Unknown"));
        assert!(blocked.contains("inside the selected filter folder"));
        let cyclic = fixture
            .main("Import \"fixture.filter\" Optional\nShow")
            .trace(&facts);
        assert!(cyclic.contains("Cyclic import"));
        assert!(cyclic.starts_with("Visibility · Unknown"));
    }

    #[test]
    fn does_not_infer_ground_identification_or_affixes_from_a_copied_item() {
        let fixture = Fixture::new();
        let snapshot = ItemSnapshot::parse("Item Class: Bows\nRarity: Rare\nTest Bow Name\nTest Dualstring Bow\n--------\nItem Level: 82\n--------\n{ Suffix Modifier \"of the Test\" (Tier: 2) }\n+20 to Dexterity").unwrap();
        let copy = facts_from_copy(&snapshot);
        assert!(copy.contains("Identified: ?"));
        assert!(!copy.contains("of the Test"));
        let rules =
            fixture.main("Show\n Identified True\n HasExplicitMod >=1 \"of the Test\"\nHide");
        let unknown = rules.trace(&Facts::parse(&copy).unwrap());
        assert!(unknown.starts_with("Visibility · Unknown"));
        assert!(unknown.contains("Copied affixes cannot establish this"));
        let unidentified = copy.replace("Identified: ?", "Identified: False");
        let hidden = rules.trace(&Facts::parse(&unidentified).unwrap());
        assert!(hidden.starts_with("Visibility · Hidden · fixture.filter:4"));
    }

    #[test]
    fn leaves_unsupported_syntax_uncertain_unless_another_condition_fails() {
        let fixture = Fixture::new();
        let facts = Facts::parse(BOW).unwrap();
        let result = fixture
            .main("Show\n FutureField True\n BaseType == \"Test Dualstring Bow\"\nHide")
            .trace(&facts);
        assert!(result.starts_with("Visibility · Unknown"));
        assert!(result.contains("Unsupported keyword"));
        let mismatch = fixture
            .main("Show\n FutureField True\n BaseType == \"Other Bow\"\nHide")
            .trace(&facts);
        assert!(mismatch.starts_with("Visibility · Hidden"));
        let malformed = fixture
            .main("Show\n BaseType == \"no closing quote\nHide")
            .trace(&facts);
        assert!(malformed.starts_with("Visibility · Unknown"));
        assert!(malformed.contains("Missing closing quote"));
        let comment = tokens("BaseType == \"Test #1 Bow\" # comment").unwrap();
        assert_eq!(comment, ["BaseType", "==", "Test #1 Bow"]);
        assert!(Facts::parse("AreaLevel: unknown\nAreaLevel: 52").is_err());
    }
}
