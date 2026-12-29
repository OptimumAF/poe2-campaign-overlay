use std::{
    collections::BTreeSet,
    fs::OpenOptions,
    io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{
    client_log::{Event, Update},
    route_preferences::Preset,
    storage,
};

const ACTS: [&str; 10] = [
    "Act 1", "Act 2", "Act 3", "Act 4", "Act 5", "Act 6", "Act 7", "Act 8", "Act 9", "Act 10",
];
const EA: [&str; 5] = ["Act 1", "Act 2", "Act 3", "Act 4", "Interludes"];
const EA_CUTS: [&str; 4] = ["G2_1", "G3_1", "G4_town", "P1_Town"];
const RELEASE_CUTS: [&str; 6] = [
    "G2_1",
    "G3_1",
    "G4_town",
    "G5_1",
    "G6_town",
    "G_Endgame_Town",
];
const POE1_CUTS: [&str; 10] = [
    "1_2_1",
    "1_3_1",
    "1_4_1",
    "1_5_1",
    "2_6_town",
    "2_7_town",
    "2_8_1",
    "2_9_1",
    "2_10_town",
    "2_11_endgame_town",
];
const MAX_HEARTBEAT_GAP: u64 = 5_000;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Course {
    #[default]
    EarlyAccess,
    FullRelease,
    PoeOne,
}

impl Course {
    pub const ALL: [Self; 3] = [Self::EarlyAccess, Self::FullRelease, Self::PoeOne];

    pub fn game(self) -> &'static str {
        match self {
            Self::PoeOne => "PoE 1",
            _ => "PoE 2",
        }
    }

    pub fn edition(self) -> &'static str {
        match self {
            Self::EarlyAccess => "Early Access 0.5.5",
            Self::FullRelease => "Full Release 1.0",
            Self::PoeOne => "Ten-act campaign",
        }
    }

    pub fn segments(self) -> &'static [&'static str] {
        match self {
            Self::EarlyAccess => &EA,
            Self::FullRelease => &ACTS[..6],
            Self::PoeOne => &ACTS,
        }
    }

    pub fn start_hint(self) -> &'static str {
        match self {
            Self::PoeOne => "Start when you take control on the Twilight Strand.",
            _ => "Start when you take control on the Riverbank.",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Scope {
    pub course: Course,
    pub route: String,
    pub version: String,
    pub league: String,
    pub preset: Preset,
    pub deferred: BTreeSet<String>,
}

impl Scope {
    pub fn for_guide(
        guide: &crate::guide::Guide,
        league: String,
        options: crate::route_preferences::Options,
    ) -> Self {
        let identity = guide.identity();
        Self {
            course: if *identity == crate::guide_progress::RouteIdentity::full_release() {
                Course::FullRelease
            } else {
                Course::EarlyAccess
            },
            route: format!("{}/{}", identity.family, identity.edition),
            version: guide.version.clone(),
            league,
            preset: options.preset,
            deferred: options.deferred,
        }
    }

    pub fn poe_one() -> Self {
        Self {
            course: Course::PoeOne,
            route: "poe1/ten-acts".into(),
            version: "ten-acts-v1".into(),
            league: String::new(),
            preset: Preset::Story,
            deferred: BTreeSet::new(),
        }
    }

    pub fn automatic(&self) -> bool {
        (self.course == Course::PoeOne
            && self.route == "poe1/ten-acts"
            && self.version == "ten-acts-v1")
            || (self.course == Course::FullRelease
                && self.route == "poe2/full-release"
                && self.version == crate::guide::FULL_RELEASE_VERSION)
            || (self.course == Course::EarlyAccess
                && self.route == "poe2/early-access"
                && self.version == "0.5.5 route • Acts 1–4")
    }

    fn preset_label(&self) -> &'static str {
        Preset::ALL
            .iter()
            .position(|&preset| preset == self.preset)
            .map_or("Full guide", |index| Preset::LABELS[index])
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Context {
    pub scope: Scope,
    pub character: Option<String>,
    pub ready: bool,
    #[serde(default)]
    pub in_hideout: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Policy {
    pub automatic: bool,
    pub focus: bool,
    pub hideout: bool,
    pub idle_seconds: u16,
}

impl Policy {
    fn label(self) -> String {
        format!(
            "{}; focus={}; hideout={}; idle={}s",
            if self.automatic {
                "log-assisted"
            } else {
                "manual"
            },
            self.focus,
            self.hideout,
            self.idle_seconds,
        )
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Owner {
    pub pid: u32,
    pub started_ms: u64,
}

pub fn epoch_ms(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn now_ms() -> u64 {
    epoch_ms(SystemTime::now())
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Sample {
    pub unfocused: bool,
    pub hideout: bool,
    pub idle_seconds: u16,
}

pub fn is_hideout(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    id.contains("hideout") && !id.starts_with("map") && !id.ends_with("_claim")
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
struct Pauses {
    manual: bool,
    focus: bool,
    hideout: bool,
    idle: bool,
    interrupted: bool,
}

impl Pauses {
    fn reasons(self) -> impl Iterator<Item = &'static str> {
        [
            (self.interrupted, "interrupted"),
            (self.manual, "manual"),
            (self.focus, "unfocused"),
            (self.hideout, "hideout"),
            (self.idle, "idle"),
        ]
        .into_iter()
        .filter_map(|(on, label)| on.then_some(label))
    }

    fn any(self) -> bool {
        self.reasons().next().is_some()
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
struct Totals {
    wall: u64,
    paused: u64,
    manual: u64,
    interrupted: u64,
}

impl Totals {
    fn active(self) -> u64 {
        self.wall.saturating_sub(self.paused)
    }

    fn since(self, previous: Self) -> Self {
        Self {
            wall: self.wall.saturating_sub(previous.wall),
            paused: self.paused.saturating_sub(previous.paused),
            manual: self.manual.saturating_sub(previous.manual),
            interrupted: self.interrupted.saturating_sub(previous.interrupted),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
enum Source {
    Log,
    Manual,
    Correction,
}

impl Source {
    fn label(self) -> &'static str {
        match self {
            Self::Log => "Log",
            Self::Manual => "Manual",
            Self::Correction => "Corrected",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct Split {
    at: Totals,
    source: Source,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Run {
    pub id: u64,
    pub scope: Scope,
    pub policy: Policy,
    pub character: String,
    pub slot: String,
    pub build: String,
    owner: Owner,
    last_ms: u64,
    totals: Totals,
    pauses: Pauses,
    splits: Vec<Split>,
    corrected: bool,
    interrupted: bool,
    saved: bool,
    #[serde(default)]
    manual_fallback: bool,
}

pub struct Start {
    pub scope: Scope,
    pub sample: Sample,
    pub policy: Policy,
    pub character: String,
    pub slot: String,
    pub build: String,
}

impl Run {
    pub fn finished(&self) -> bool {
        self.next_segment().is_none()
    }

    pub fn next_segment(&self) -> Option<&'static str> {
        self.scope.course.segments().get(self.splits.len()).copied()
    }

    pub fn log_assisted(&self) -> bool {
        self.policy.automatic && !self.manual_fallback
    }

    pub fn uses_game_context(&self) -> bool {
        !self.manual_fallback && (self.policy.automatic || self.policy.focus || self.policy.hideout)
    }

    fn context_matches(&self, context: Option<&Context>) -> bool {
        context.is_some_and(|context| {
            context.ready
                && context.scope == self.scope
                && context
                    .character
                    .as_deref()
                    .is_none_or(|name| name.eq_ignore_ascii_case(&self.character))
        })
    }

    pub fn has_split(&self) -> bool {
        !self.splits.is_empty()
    }

    pub fn needs_resume(&self) -> bool {
        self.pauses.manual || self.pauses.interrupted
    }

    fn state(&self) -> &'static str {
        match (self.saved, self.finished()) {
            (true, true) => "Complete",
            (true, false) => "Partial",
            (false, true) => "Ready to save",
            (false, false) => "Unfinished",
        }
    }

    fn comparable(&self, other: &Self) -> bool {
        self.scope == other.scope && self.policy == other.policy
    }

    fn eligible(&self) -> bool {
        self.saved && self.finished() && !self.corrected && !self.interrupted
    }

    fn advance(&mut self, at: u64, owner: Owner) {
        if self.finished() {
            return;
        }
        let elapsed = at.saturating_sub(self.last_ms);
        if self.owner != owner
            || (elapsed > MAX_HEARTBEAT_GAP && !self.pauses.manual)
            || at < self.last_ms
        {
            self.interrupt();
            self.owner = owner;
        }
        self.totals.wall += elapsed;
        if self.pauses.any() {
            self.totals.paused += elapsed;
        }
        if self.pauses.manual {
            self.totals.manual += elapsed;
        }
        if self.pauses.interrupted {
            self.totals.interrupted += elapsed;
        }
        self.last_ms = at;
    }

    fn interrupt(&mut self) {
        if !self.finished() {
            self.interrupted = true;
            self.pauses.interrupted = true;
        }
    }

    fn sample(&mut self, sample: Sample) {
        self.pauses.focus = !self.manual_fallback && self.policy.focus && sample.unfocused;
        self.pauses.hideout = !self.manual_fallback && self.policy.hideout && sample.hideout;
        self.pauses.idle =
            self.policy.idle_seconds > 0 && sample.idle_seconds >= self.policy.idle_seconds;
    }

    fn split(&mut self, source: Source) {
        self.splits.push(Split {
            at: self.totals,
            source,
        });
        self.corrected |= source == Source::Correction;
    }

    fn observe(&mut self, update: &Update) {
        if update.replay {
            self.interrupt();
            return;
        }
        for event in &update.events {
            match event {
                Event::Login => self.interrupt(),
                Event::Character(name, _) if !name.eq_ignore_ascii_case(&self.character) => {
                    self.interrupt();
                }
                Event::Area(area) if !self.needs_resume() => {
                    let cuts: &[&str] = match self.scope.course {
                        Course::EarlyAccess => &EA_CUTS,
                        Course::PoeOne => &POE1_CUTS,
                        Course::FullRelease => &RELEASE_CUTS,
                    };
                    let cut = cuts.iter().position(|id| area.id.eq_ignore_ascii_case(id));
                    if cut == Some(self.splits.len()) {
                        self.split(Source::Log);
                    } else if cut.is_some_and(|cut| cut > self.splits.len()) {
                        self.interrupt();
                    }
                }
                _ => {}
            }
        }
    }

    fn segment_times(&self) -> impl Iterator<Item = (&'static str, Totals, Source)> + '_ {
        let mut previous = Totals::default();
        self.scope
            .course
            .segments()
            .iter()
            .zip(&self.splits)
            .map(move |(&label, split)| {
                let time = split.at.since(previous);
                previous = split.at;
                (label, time, split.source)
            })
    }

    fn clock_state(&self, compact: bool) -> String {
        if self.saved {
            return String::new();
        }
        let reasons = if compact && self.pauses.interrupted {
            "interrupted".into()
        } else {
            self.pauses.reasons().collect::<Vec<_>>().join(", ")
        };
        let state = if self.finished() {
            "Ready to save".to_owned()
        } else if reasons.is_empty() {
            self.next_segment().unwrap_or_default().to_owned()
        } else {
            format!("Paused ({reasons})")
        };
        format!("{state}  |  ")
    }

    pub fn hud(&self) -> String {
        format!(
            "{}Active {}  |  Wall {}",
            self.clock_state(true),
            clock(self.totals.active()),
            clock(self.totals.wall)
        )
    }

    pub fn label(&self) -> String {
        format!(
            "#{} · {} · {} · {}",
            self.id,
            self.character,
            self.scope.course.game(),
            self.state()
        )
    }

    fn quality(&self) -> String {
        [
            self.corrected.then_some("Corrected"),
            self.interrupted.then_some("Interrupted"),
        ]
        .into_iter()
        .flatten()
        .map(|tag| format!(" · {tag}"))
        .collect()
    }

    fn timing_label(&self) -> String {
        let mut label = self.policy.label();
        if self.manual_fallback {
            label.push_str("; switched to manual");
        }
        label
    }

    fn policy_description(&self) -> String {
        let mut entries = vec![if self.manual_fallback {
            "Switched to manual splits".to_owned()
        } else if self.policy.automatic {
            "Log splits".to_owned()
        } else {
            "Manual splits".to_owned()
        }];
        if !self.manual_fallback && self.policy.focus {
            entries.push("Pause on focus loss".into());
        }
        if !self.manual_fallback && self.policy.hideout {
            entries.push("Exclude hideout time".into());
        }
        if self.policy.idle_seconds > 0 {
            entries.push(format!(
                "Pause after {}m idle",
                self.policy.idle_seconds / 60
            ));
        }
        entries.join(" · ")
    }

    fn report(&self, baseline: Option<&Run>) -> String {
        let mut lines = vec![
            format!(
                "{} · {}{}",
                self.label(),
                self.scope.course.edition(),
                self.quality()
            ),
            format!(
                "{} · {} · {} deferred",
                if self.scope.league.is_empty() {
                    "League unspecified"
                } else {
                    &self.scope.league
                },
                self.scope.preset_label(),
                self.scope.deferred.len(),
            ),
            self.policy_description(),
            format!(
                "{}Active {}  |  Wall {}",
                self.clock_state(false),
                exact(self.totals.active()),
                exact(self.totals.wall)
            ),
            format!(
                "Paused {}  |  Manual {}  |  Interrupted {}",
                exact(self.totals.paused),
                exact(self.totals.manual),
                exact(self.totals.interrupted),
            ),
        ];
        if !self.build.is_empty() {
            lines.push(format!("Linked build · {}", self.build));
        }
        if self.needs_resume() && !self.finished() && !self.saved {
            lines.push("Check your character and location, then resume the timer.".into());
        }
        let comparison = baseline.map(|run| run.segment_times().collect::<Vec<_>>());
        if let Some(baseline) = baseline {
            lines.push(format!("Compared with {} · active delta", baseline.label()));
        }
        for (index, (name, time, source)) in self.segment_times().enumerate() {
            let delta = comparison
                .as_ref()
                .and_then(|times| times.get(index))
                .map_or_else(String::new, |(_, baseline, _)| {
                    let active = time.active();
                    let target = baseline.active();
                    let suffix = if active > target {
                        " slower"
                    } else if active < target {
                        " faster"
                    } else {
                        " even"
                    };
                    format!("  |  {}{suffix}", exact(active.abs_diff(target)))
                });
            lines.push(format!(
                "{name}   Active {}  |  Wall {}  |  {}{delta}",
                exact(time.active()),
                exact(time.wall),
                source.label()
            ));
        }
        lines.join("\r\n")
    }
}

fn exact(ms: u64) -> String {
    format!("{}.{:03}", clock(ms), ms % 1000)
}

fn clock(ms: u64) -> String {
    let seconds = ms / 1000;
    let hours = seconds / 3600;
    if hours > 0 {
        format!("{hours}:{:02}:{:02}", seconds / 60 % 60, seconds % 60)
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}

#[derive(Clone, Copy)]
pub enum Action {
    Pause,
    Resume,
    Manual,
    Split,
    Undo,
    Save,
}

#[derive(Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Book {
    pub active: Option<Run>,
    pub history: Vec<Run>,
    next_id: u64,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

impl Book {
    pub fn path(progress: &Path) -> PathBuf {
        progress.with_file_name("campaign-runs.json")
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        Ok(storage::read(path)?.unwrap_or_default())
    }

    pub fn edit(path: &Path, change: impl FnOnce(&mut Self) -> io::Result<()>) -> io::Result<Self> {
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        let mut book = Self::load(path)?;
        let active = book.active.clone();
        let count = book.history.len();
        change(&mut book)?;
        if book.active != active || book.history.len() != count {
            storage::write(path, &book)?;
        }
        Ok(book)
    }

    pub fn start(&mut self, start: Start, at: u64, owner: Owner) -> io::Result<()> {
        if self.active.is_some() {
            return Err(invalid("Save the current run before starting another."));
        }
        let character = start.character.trim();
        if character.is_empty() {
            return Err(invalid(
                "Enter a character name or a label for this practice run.",
            ));
        }
        if start.policy.automatic && !start.scope.automatic() {
            return Err(invalid(
                "Use manual splits for this campaign or route version.",
            ));
        }
        self.next_id += 1;
        let mut run = Run {
            id: self.next_id,
            scope: start.scope,
            policy: start.policy,
            character: character.to_owned(),
            slot: start.slot,
            build: start.build,
            owner,
            last_ms: at,
            totals: Totals::default(),
            pauses: Pauses::default(),
            splits: Vec::new(),
            corrected: false,
            interrupted: false,
            saved: false,
            manual_fallback: false,
        };
        run.sample(start.sample);
        self.active = Some(run);
        Ok(())
    }

    pub fn tick(
        &mut self,
        at: u64,
        owner: Owner,
        sample: Sample,
        context: Option<&Context>,
        update: Option<&Update>,
    ) {
        let Some(run) = self.active.as_mut().filter(|run| !run.finished()) else {
            return;
        };
        let observed = update.is_some_and(|update| update.replay || !update.events.is_empty());
        let previous = run.pauses;
        run.sample(sample);
        let sampled = std::mem::replace(&mut run.pauses, previous);
        if !observed
            && previous == sampled
            && at >= run.last_ms
            && at.saturating_sub(run.last_ms) < 1000
            && owner == run.owner
        {
            return;
        }
        run.advance(at, owner);
        run.sample(sample);
        if run.uses_game_context() && !run.context_matches(context) {
            run.interrupt();
        } else if run.log_assisted()
            && let Some(update) = update
        {
            run.observe(update);
        }
    }

    pub fn act(
        &mut self,
        action: Action,
        at: u64,
        owner: Owner,
        context: Option<&Context>,
    ) -> io::Result<()> {
        let run = self
            .active
            .as_mut()
            .ok_or_else(|| invalid("Start a run first."))?;
        run.advance(at, owner);
        match action {
            Action::Pause if !run.finished() => run.pauses.manual = true,
            Action::Resume if !run.finished() => {
                if run.uses_game_context() && !run.context_matches(context) {
                    return Err(invalid(
                        "Return to the run’s character and route with a working game log, or save it as partial.",
                    ));
                }
                run.pauses.manual = false;
                run.pauses.interrupted = false;
            }
            Action::Manual if run.uses_game_context() && !run.finished() => {
                run.manual_fallback = true;
                run.pauses.focus = false;
                run.pauses.hideout = false;
                run.corrected = true;
                run.pauses.manual = false;
                run.pauses.interrupted = false;
            }
            Action::Split if !run.finished() => {
                if run.needs_resume() {
                    return Err(invalid("Resume the run before adding a split."));
                }
                let final_manual_boundary =
                    run.scope.course == Course::EarlyAccess && run.splits.len() == EA_CUTS.len();
                run.split(if run.policy.automatic && !final_manual_boundary {
                    Source::Correction
                } else {
                    Source::Manual
                });
            }
            Action::Undo if run.has_split() => {
                if run.finished() {
                    run.last_ms = at;
                    run.owner = owner;
                    run.pauses.manual = true;
                }
                run.splits.pop();
                run.corrected = true;
            }
            Action::Save => {
                let Some(mut run) = self.active.take() else {
                    unreachable!()
                };
                run.saved = true;
                self.history.push(run);
            }
            _ => {
                return Err(invalid(
                    "That action is unavailable at this point in the run.",
                ));
            }
        }
        Ok(())
    }

    pub fn run(&self, id: u64) -> Option<&Run> {
        self.active
            .iter()
            .chain(&self.history)
            .find(|run| run.id == id)
    }

    pub fn baseline(&self, run: &Run) -> impl Iterator<Item = &Run> {
        self.history
            .iter()
            .rev()
            .filter(|past| past.id != run.id && past.eligible() && past.comparable(run))
    }

    pub fn report(&self, run: &Run, comparison: Option<u64>) -> String {
        let baseline = match comparison {
            Some(id) => self.baseline(run).find(|past| past.id == id),
            None => self
                .baseline(run)
                .min_by_key(|past| (past.totals.active(), past.totals.wall)),
        };
        run.report(baseline)
    }

    pub fn csv(&self) -> String {
        let mut csv = String::from(
            "game,edition,route,version,league,preset,deferred,character,slot,build,run_id,timing_policy,segment,active_ms,elapsed_ms,paused_ms,manual_pause_ms,interrupted_ms,split_source,corrected,interrupted,status\r\n",
        );
        for run in self.history.iter().chain(&self.active) {
            for (segment, duration, source) in run
                .segment_times()
                .map(|(name, duration, source)| (name, duration, source.label()))
                .chain([("Overall", run.totals, "")])
            {
                let cells = [
                    run.scope.course.game().into(),
                    run.scope.course.edition().into(),
                    run.scope.route.clone(),
                    run.scope.version.clone(),
                    run.scope.league.clone(),
                    run.scope.preset_label().into(),
                    run.scope
                        .deferred
                        .iter()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join("|"),
                    run.character.clone(),
                    run.slot.clone(),
                    run.build.clone(),
                    run.id.to_string(),
                    format!("v1; {}", run.timing_label()),
                    segment.into(),
                    duration.active().to_string(),
                    duration.wall.to_string(),
                    duration.paused.to_string(),
                    duration.manual.to_string(),
                    duration.interrupted.to_string(),
                    source.into(),
                    run.corrected.to_string(),
                    run.interrupted.to_string(),
                    run.state().into(),
                ];
                let row = cells
                    .iter()
                    .map(|cell| csv_cell(cell))
                    .collect::<Vec<_>>()
                    .join(",");
                csv.push_str(&row);
                csv.push_str("\r\n");
            }
        }
        csv
    }
}

fn csv_cell(value: &str) -> String {
    let formula = value
        .trim_start_matches(' ')
        .starts_with(['=', '+', '-', '@', '\t', '\r', '\n']);
    let prefix = if formula { "'" } else { "" };
    format!("\"{prefix}{}\"", value.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{campaign_edition::Edition, client_log::Area, guide::Guide};

    const OWNER: Owner = Owner {
        pid: 1,
        started_ms: 1,
    };
    const RESTART: Owner = Owner {
        pid: 2,
        started_ms: 6_500,
    };

    fn scope(course: Course) -> Scope {
        let edition = if course == Course::FullRelease {
            Edition::FullRelease
        } else {
            Edition::EarlyAccess
        };
        let mut scope = Scope::for_guide(
            &Guide::bundled(edition).unwrap(),
            "Fixture League".into(),
            Default::default(),
        );
        scope.course = course;
        scope
    }

    fn start(book: &mut Book, scope: Scope, policy: Policy) {
        book.start(
            Start {
                scope,
                sample: Sample::default(),
                policy,
                character: "Éclaireur \"Test\"".into(),
                slot: "slot-a".into(),
                build: "=Fixture \"Bow\"".into(),
            },
            0,
            OWNER,
        )
        .unwrap();
    }

    fn zone(id: &str) -> Event {
        Event::Area(Area {
            id: id.into(),
            level: 20,
        })
    }

    fn update(book: &mut Book, at: u64, context: &Context, replay: bool, events: Vec<Event>) {
        book.tick(
            at,
            OWNER,
            Sample::default(),
            Some(context),
            Some(&Update { replay, events }),
        );
    }

    #[test]
    fn early_access_cuts_once_on_valid_transitions_and_finishes_interludes_manually() {
        let mut book = Book::default();
        let scope = scope(Course::EarlyAccess);
        assert!(scope.automatic());
        let context = Context {
            scope: scope.clone(),
            character: None,
            ready: true,
            in_hideout: false,
        };
        start(
            &mut book,
            scope,
            Policy {
                automatic: true,
                ..Policy::default()
            },
        );

        update(
            &mut book,
            1_000,
            &context,
            false,
            vec![zone("G1_town"), zone("G2_1"), zone("G2_1")],
        );
        assert_eq!(book.active.as_ref().unwrap().next_segment(), Some("Act 2"));
        update(
            &mut book,
            2_000,
            &context,
            false,
            vec![zone("G1_town"), zone("G2_1"), zone("G3_1")],
        );
        update(
            &mut book,
            3_000,
            &context,
            false,
            vec![
                zone("G4_town"),
                zone("P1_Town"),
                zone("P2_Town"),
                zone("HideoutFixture"),
            ],
        );
        assert_eq!(
            book.active.as_ref().unwrap().next_segment(),
            Some("Interludes")
        );

        book.act(Action::Split, 4_000, OWNER, Some(&context))
            .unwrap();
        book.tick(20_000, RESTART, Sample::default(), None, None);
        book.act(Action::Save, 20_000, RESTART, None).unwrap();
        let run = &book.history[0];
        assert!(run.eligible());
        assert!(!run.report(None).contains("Ready to save"));
        assert_eq!(run.totals.active(), 4_000);
        assert_eq!(
            run.splits
                .iter()
                .map(|split| split.source)
                .collect::<Vec<_>>(),
            [
                Source::Log,
                Source::Log,
                Source::Log,
                Source::Log,
                Source::Manual
            ]
        );
    }

    #[test]
    fn log_replay_and_skipped_transitions_pause_and_allow_an_intentional_manual_recovery() {
        let mut book = Book::default();
        let scope = scope(Course::EarlyAccess);
        let context = Context {
            scope: scope.clone(),
            character: None,
            ready: true,
            in_hideout: false,
        };
        start(
            &mut book,
            scope,
            Policy {
                automatic: true,
                ..Policy::default()
            },
        );

        update(&mut book, 1_000, &context, false, vec![zone("G2_1")]);
        update(&mut book, 2_000, &context, true, vec![zone("G3_1")]);
        assert_eq!(book.active.as_ref().unwrap().next_segment(), Some("Act 2"));
        assert!(book.active.as_ref().unwrap().needs_resume());
        assert!(book.act(Action::Resume, 2_000, OWNER, None).is_err());
        let wrong_actor = Context {
            character: Some("Fixture_Other".into()),
            ..context.clone()
        };
        assert!(
            book.act(Action::Resume, 2_000, OWNER, Some(&wrong_actor))
                .is_err()
        );
        book.act(Action::Resume, 2_000, OWNER, Some(&context))
            .unwrap();

        update(
            &mut book,
            3_000,
            &context,
            false,
            vec![zone("G4_town"), zone("G3_1")],
        );
        assert_eq!(book.active.as_ref().unwrap().next_segment(), Some("Act 2"));
        assert!(book.active.as_ref().unwrap().needs_resume());
        book.act(Action::Manual, 3_500, OWNER, None).unwrap();
        book.act(Action::Split, 4_000, OWNER, None).unwrap();
        assert_eq!(book.active.as_ref().unwrap().next_segment(), Some("Act 3"));
        update(&mut book, 4_500, &context, false, vec![zone("G4_town")]);
        book.act(Action::Undo, 5_000, OWNER, None).unwrap();
        book.act(Action::Save, 5_000, OWNER, None).unwrap();

        let run = &book.history[0];
        assert!(run.corrected && run.interrupted && !run.eligible());
        assert_eq!(run.state(), "Partial");
        assert_eq!(run.next_segment(), Some("Act 2"));
    }

    #[test]
    fn hand_timed_pause_overlap_and_restart_survive_disk_and_export_unfinished() -> io::Result<()> {
        let dir =
            std::env::temp_dir().join(format!("overlay-timer-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir(&dir)?;
        let path = Book::path(&dir.join("progress.json"));
        let scope = scope(Course::EarlyAccess);
        let context = Context {
            scope: scope.clone(),
            character: None,
            ready: true,
            in_hideout: false,
        };
        Book::edit(&path, |book| {
            start(
                book,
                scope,
                Policy {
                    focus: true,
                    hideout: true,
                    idle_seconds: 60,
                    ..Policy::default()
                },
            );
            assert!(is_hideout("HideoutFixture"));
            assert!(!is_hideout("G1_town"));
            book.tick(
                1_000,
                OWNER,
                Sample {
                    unfocused: true,
                    hideout: true,
                    idle_seconds: 120,
                },
                Some(&context),
                None,
            );
            book.tick(
                2_000,
                OWNER,
                Sample {
                    unfocused: true,
                    hideout: true,
                    idle_seconds: 120,
                },
                Some(&context),
                None,
            );
            book.tick(
                3_000,
                OWNER,
                Sample {
                    unfocused: false,
                    hideout: true,
                    idle_seconds: 0,
                },
                Some(&context),
                None,
            );
            book.act(Action::Pause, 3_500, OWNER, None)?;
            book.tick(4_000, OWNER, Sample::default(), Some(&context), None);
            book.act(Action::Resume, 4_500, OWNER, Some(&context))?;
            book.tick(5_500, OWNER, Sample::default(), Some(&context), None);
            Ok(())
        })?;
        let reopened = Book::edit(&path, |book| {
            book.tick(6_500, RESTART, Sample::default(), Some(&context), None);
            assert!(book.active.as_ref().unwrap().needs_resume());
            book.act(Action::Resume, 7_000, RESTART, Some(&context))?;
            book.act(Action::Split, 9_000, RESTART, Some(&context))
        })?;
        let run = reopened.active.as_ref().unwrap();
        assert_eq!(
            run.totals,
            Totals {
                wall: 9_000,
                paused: 5_000,
                manual: 1_000,
                interrupted: 1_500
            }
        );
        assert_eq!(run.totals.active(), 4_000);
        assert_eq!(run.splits[0].at, run.totals);
        let csv = reopened.csv();
        assert!(csv.contains("\"Éclaireur \"\"Test\"\"\",\"slot-a\",\"'=Fixture \"\"Bow\"\"\""));
        assert!(csv.contains("\"Act 1\",\"4000\",\"9000\",\"5000\",\"1000\",\"1500\",\"Manual\",\"false\",\"true\",\"Unfinished\""));
        assert!(csv.contains("\"Overall\",\"4000\",\"9000\",\"5000\",\"1000\",\"1500\",\"\",\"false\",\"true\",\"Unfinished\""));
        std::fs::remove_file(&path)?;
        std::fs::remove_file(path.with_extension("lock"))?;
        std::fs::remove_dir(dir)
    }

    #[test]
    fn full_release_follows_all_six_acts_and_ignores_interlude_entries() {
        let mut book = Book::default();
        let scope = scope(Course::FullRelease);
        assert!(scope.automatic());
        let context = Context {
            scope: scope.clone(),
            character: None,
            ready: true,
            in_hideout: false,
        };
        start(
            &mut book,
            scope,
            Policy {
                automatic: true,
                ..Policy::default()
            },
        );
        for (i, area) in [
            "G2_1",
            "G3_1",
            "G4_town",
            "G5_1",
            "G6_town",
            "G_Endgame_Town",
        ]
        .iter()
        .enumerate()
        {
            update(
                &mut book,
                1000 * (i as u64 + 1),
                &context,
                false,
                vec![zone("P1_town"), zone(area), zone(area)],
            );
            assert_eq!(book.active.as_ref().unwrap().splits.len(), i + 1);
        }
        assert!(book.active.as_ref().unwrap().next_segment().is_none());
    }

    #[test]
    fn poe_one_log_splits_per_act_and_finishes_on_karui_shores() {
        let mut book = Book::default();
        let scope = Scope::poe_one();
        let context = Context {
            scope: scope.clone(),
            character: None,
            ready: true,
            in_hideout: false,
        };
        start(
            &mut book,
            scope,
            Policy {
                automatic: true,
                ..Policy::default()
            },
        );
        let cuts = [
            "1_2_1",
            "1_3_1",
            "1_4_1",
            "1_5_1",
            "2_6_town",
            "2_7_town",
            "2_8_1",
            "2_9_1",
            "2_10_town",
            "2_11_endgame_town",
        ];
        for (index, cut) in cuts.into_iter().enumerate() {
            update(
                &mut book,
                (index as u64 + 1) * 1_000,
                &context,
                false,
                vec![zone(cut), zone("HideoutLibrary"), zone(cut)],
            );
        }
        book.act(Action::Save, 15_000, OWNER, Some(&context))
            .unwrap();
        assert_eq!(book.history[0].totals.active(), 10_000);
        assert!(book.history[0].eligible());
        assert_eq!(
            book.history[0]
                .segment_times()
                .map(|(_, time, _)| time.active())
                .collect::<Vec<_>>(),
            vec![1_000; 10]
        );
    }

    #[test]
    fn considers_only_same_course_route_and_rules_and_reports_slower_act() {
        let mut book = Book::default();
        let rules = Policy::default();
        for course in Course::ALL {
            start(&mut book, scope(course), rules);
            for (index, _) in course.segments().iter().enumerate() {
                book.act(Action::Split, (index as u64 + 1) * 2_000, OWNER, None)
                    .unwrap();
            }
            let end = course.segments().len() as u64 * 2_000;
            book.act(Action::Save, end, OWNER, None).unwrap();
            assert_eq!(book.history.last().unwrap().totals.wall, end);
        }

        start(&mut book, scope(Course::EarlyAccess), rules);
        book.act(Action::Split, 3_250, OWNER, None).unwrap();
        let run = book.active.as_ref().unwrap();
        assert_eq!(
            book.baseline(run).map(|run| run.id).collect::<Vec<_>>(),
            vec![1]
        );
        assert!(book.report(run, None).contains("00:01.250 slower"));
        assert!(!book.report(run, Some(2)).contains("Compared with"));

        let mut changed = run.clone();
        changed.scope.deferred.insert("fixture-optional".into());
        assert_eq!(book.baseline(&changed).count(), 0);
        changed.scope = run.scope.clone();
        changed.policy.idle_seconds = 60;
        assert_eq!(book.baseline(&changed).count(), 0);
    }
}
