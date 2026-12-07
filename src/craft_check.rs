use std::{io, path::Path};

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

use crate::{item_inspection::ItemSnapshot, smart_rolling, storage};

pub const SAMPLE: &str = "Item Class: Bows\nRarity: Rare\nStorm String\nExpert Dualstring Bow\n--------\nItem Level: 74\n--------\nAdds 8 to 22 Lightning Damage\n+21 to Dexterity\n26% increased Attack Speed";
pub const FAILED: &str = "Couldn’t verify this roll";

#[derive(Clone, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    pub confetti: bool,
    pub name: String,
    pub pattern: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<smart_rolling::Selection>,
}

impl Settings {
    pub fn load(path: &Path) -> io::Result<Self> {
        Ok(storage::read(path)?.unwrap_or_default())
    }

    pub fn target(&self) -> io::Result<Target> {
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 48 || name.chars().any(char::is_control) {
            return Err(invalid("Enter a target name of 1–48 characters."));
        }
        if let Some(selection) = &self.selection {
            return Ok(Target {
                name: name.to_owned(),
                matcher: Matcher::Builder(selection.compile()?),
            });
        }
        if self.pattern.trim().is_empty() || self.pattern.len() > smart_rolling::OVERLAY_LIMIT {
            return Err(invalid("Enter a regex of 1–2048 UTF-8 bytes."));
        }
        let regex = RegexBuilder::new(&self.pattern)
            .size_limit(1024 * 1024)
            .build()
            .map_err(io::Error::other)?;
        Ok(Target {
            name: name.to_owned(),
            matcher: Matcher::Advanced(regex),
        })
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if self.enabled
            || self.selection.is_some()
            || !self.name.trim().is_empty()
            || !self.pattern.trim().is_empty()
        {
            self.target()?;
        }
        storage::write(path, self)
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

pub struct Target {
    pub name: String,
    matcher: Matcher,
}

enum Matcher {
    Advanced(Regex),
    Builder(smart_rolling::Matcher),
}

#[derive(Debug, Eq, PartialEq)]
pub enum ResultText {
    Miss,
    Match(String),
}

impl Target {
    pub fn inspect(&self, text: &str) -> Option<ResultText> {
        let item = ItemSnapshot::parse(text).ok()?;
        Some(self.inspect_item(&item))
    }

    pub fn inspect_item(&self, item: &ItemSnapshot) -> ResultText {
        let regex = match &self.matcher {
            Matcher::Advanced(regex) => regex,
            Matcher::Builder(matcher) => {
                let lines = matcher.matching_lines(item);
                return if lines.is_empty() {
                    ResultText::Miss
                } else {
                    ResultText::Match(lines.join("\n"))
                };
            }
        };
        // Ignore zero-length hits. They provide no copied text to highlight.
        let Some(found) = regex.find_iter(item.raw()).find(|found| !found.is_empty()) else {
            return ResultText::Miss;
        };
        ResultText::Match(found.as_str().to_owned())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Game {
    pub window: usize,
    pub process: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CopyRequest {
    pub game: Game,
    pub hold: usize,
    pub sequence: u32,
    pub requested_at: u32,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Check {
    Copy,
    AlreadyChecking,
    DrainPrevious,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Clipboard {
    Ignore,
    Failed,
    Read(CopyRequest),
}

#[derive(Default)]
pub struct Gate {
    awaiting: Option<(CopyRequest, bool)>,
    reading: Option<CopyRequest>,
    ready: Option<(Game, usize, u32)>,
}

impl Gate {
    pub fn check(&mut self, request: CopyRequest) -> Check {
        self.ready = None;
        self.reading = None;
        if let Some((outstanding, active)) = self.awaiting
            && outstanding.game.process == request.game.process
        {
            return if active && outstanding.hold == request.hold {
                Check::AlreadyChecking
            } else {
                Check::DrainPrevious
            };
        }
        self.awaiting = Some((request, true));
        Check::Copy
    }

    pub fn cancel(&mut self) {
        self.ready = None;
        self.reading = None;
        if let Some((_, active)) = &mut self.awaiting {
            *active = false;
        }
    }

    pub fn copy_never_sent(&mut self) {
        self.awaiting = None;
        self.reading = None;
        self.ready = None;
    }

    pub fn clipboard(&mut self, sequence: u32, owner: Option<u32>, posted_at: u32) -> Clipboard {
        if self
            .ready
            .is_some_and(|(_, _, expected)| expected != sequence)
        {
            self.ready = None;
        }
        let Some((request, active)) = self.awaiting else {
            return Clipboard::Ignore;
        };
        // A queued update from before Check can report the clipboard's current
        // sequence. The message timestamp also has to be inside this request.
        if sequence == 0
            || sequence == request.sequence
            || (posted_at.wrapping_sub(request.requested_at) as i32) < 0
        {
            return Clipboard::Ignore;
        }
        if owner != Some(request.game.process) {
            self.cancel();
            return if active {
                Clipboard::Failed
            } else {
                Clipboard::Ignore
            };
        }
        self.awaiting = None;
        if active {
            self.reading = Some(request);
            Clipboard::Read(request)
        } else {
            Clipboard::Ignore
        }
    }

    pub fn completed(
        &mut self,
        request: CopyRequest,
        current: Game,
        hold: usize,
        sequence: u32,
    ) -> bool {
        let valid = self.reading.take() == Some(request)
            && request.game == current
            && request.hold == hold
            && sequence != 0;
        if valid {
            self.ready = Some((current, hold, sequence));
        }
        valid
    }

    pub fn roll(&mut self, current: Game, hold: usize, sequence: u32) -> bool {
        self.ready.take() == Some((current, hold, sequence))
    }

    pub fn ready(&self) -> bool {
        self.ready.is_some()
    }

    pub fn tracking_copy(&self) -> bool {
        self.awaiting.is_some() || self.ready.is_some()
    }
}

#[derive(Default)]
pub struct Press {
    down: bool,
    captured: bool,
}

impl Press {
    pub fn initially_down(&mut self, down: bool) {
        self.down = down;
        self.captured = false;
    }

    pub fn event(&mut self, down: bool, eligible: bool) -> (bool, bool) {
        if !down {
            self.down = false;
            return (false, std::mem::take(&mut self.captured));
        }
        if self.down {
            return (false, self.captured);
        }
        self.down = true;
        self.captured = eligible;
        (eligible, eligible)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: Game = Game {
        window: 1,
        process: 4,
    };

    fn target(pattern: &str) -> Target {
        Settings {
            name: "Test bow target".into(),
            pattern: pattern.into(),
            ..Settings::default()
        }
        .target()
        .unwrap()
    }

    fn request(hold: usize, sequence: u32) -> CopyRequest {
        CopyRequest {
            game: GAME,
            hold,
            sequence,
            requested_at: 400,
        }
    }

    #[test]
    fn each_completed_check_allows_one_deliberate_roll_independent_of_result() {
        for (keys, expected) in [("K", 0), ("LKK", 1), ("LLKK", 1), ("LKLK", 2)] {
            for pattern in ["Lightning Damage", "Cannot exist on the test bow"] {
                let target = target(pattern);
                let mut gate = Gate::default();
                let mut count = 0;
                let mut sequence = 10;
                for key in keys.chars() {
                    if key == 'L' {
                        let request = request(1, sequence);
                        assert_eq!(gate.check(request), Check::Copy);
                        assert!(!gate.roll(GAME, 1, sequence), "early K cannot roll");
                        sequence += 1;
                        assert_eq!(
                            gate.clipboard(sequence, Some(GAME.process), 401),
                            Clipboard::Read(request)
                        );
                        assert!(target.inspect(SAMPLE).is_some());
                        assert!(gate.completed(request, GAME, 1, sequence));
                        assert!(!gate.completed(request, GAME, 1, sequence));
                        assert_eq!(
                            gate.clipboard(sequence, Some(GAME.process), 401),
                            Clipboard::Ignore
                        );
                    } else {
                        count += usize::from(gate.roll(GAME, 1, sequence));
                    }
                }
                assert_eq!(count, expected, "{keys} with {pattern}");
            }
        }
    }

    #[test]
    fn release_focus_loss_and_unrelated_clipboard_events_cannot_rearm_a_roll() {
        let mut gate = Gate::default();
        assert_eq!(gate.check(request(1, 10)), Check::Copy);
        assert_eq!(gate.check(request(1, 10)), Check::AlreadyChecking);
        assert_eq!(
            gate.clipboard(10, Some(GAME.process), 401),
            Clipboard::Ignore
        );
        assert_eq!(
            gate.clipboard(11, Some(GAME.process), 399),
            Clipboard::Ignore
        );
        assert!(!gate.roll(GAME, 1, 11));
        gate.cancel();
        assert_eq!(gate.check(request(2, 11)), Check::DrainPrevious);
        assert_eq!(
            gate.clipboard(12, Some(GAME.process), 401),
            Clipboard::Ignore
        );
        assert!(!gate.roll(GAME, 2, 12));
        assert_eq!(gate.check(request(2, 12)), Check::Copy);
        assert_eq!(gate.clipboard(13, Some(20), 401), Clipboard::Failed);
        assert!(!gate.roll(GAME, 2, 13));
        assert_eq!(
            gate.clipboard(14, Some(GAME.process), 402),
            Clipboard::Ignore
        );
        let fresh = request(3, 14);
        assert_eq!(gate.check(fresh), Check::Copy);
        assert_eq!(
            gate.clipboard(15, Some(GAME.process), 401),
            Clipboard::Read(fresh)
        );
        assert!(!gate.completed(fresh, GAME, 4, 15));
        assert!(!gate.roll(GAME, 4, 15));
        assert!(!gate.completed(fresh, GAME, 3, 15));
        let next = request(3, 15);
        assert_eq!(gate.check(next), Check::Copy);
        assert_eq!(
            gate.clipboard(16, Some(GAME.process), 401),
            Clipboard::Read(next)
        );
        assert!(gate.completed(next, GAME, 3, 16));
        assert!(
            !gate.roll(GAME, 3, 17),
            "a clipboard change before K also invalidates a result"
        );
    }

    #[test]
    fn held_keys_and_a_press_started_outside_the_game_do_not_repeat() {
        let mut press = Press::default();
        press.initially_down(true);
        assert_eq!(press.event(true, true), (false, false));
        assert_eq!(press.event(false, true), (false, false));
        assert_eq!(press.event(true, true), (true, true));
        assert_eq!(press.event(true, true), (false, true));
        assert_eq!(press.event(false, false), (false, true));
        assert_eq!(press.event(true, false), (false, false));
        assert_eq!(press.event(true, true), (false, false));
    }

    #[test]
    fn validates_a_named_regex_and_returns_exact_nonempty_sample_text() {
        let matcher = target(r"(?mi)^.+lightning damage$|dexterity");
        let text = SAMPLE.replace('\n', "\r\n");
        let expected = Some(ResultText::Match("Adds 8 to 22 Lightning Damage".into()));
        assert_eq!(matcher.inspect(SAMPLE), expected);
        assert_eq!(matcher.inspect(&text), expected);
        assert_eq!(matcher.inspect("Adds 8 to 22 Lightning Damage"), None);
        assert_eq!(target("^").inspect(SAMPLE), Some(ResultText::Miss));
        assert_eq!(
            target("Chaos Resistance").inspect(SAMPLE),
            Some(ResultText::Miss)
        );
        assert!(
            Settings {
                name: "Example".into(),
                pattern: "[".into(),
                ..Settings::default()
            }
            .target()
            .is_err()
        );
        assert!(
            Settings {
                pattern: "Damage".into(),
                ..Settings::default()
            }
            .target()
            .is_err()
        );
    }
}
