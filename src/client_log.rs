use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::PathBuf,
};

use crate::reward_log::{self, Observations};

#[cfg(windows)]
pub(crate) mod history;

const WINDOW_BYTES: u64 = 128 * 1024;
const ANCHOR_BYTES: u64 = 64;

#[derive(Debug, PartialEq)]
pub enum Event {
    Area(Area),
    Login,
    Character(String, u8),
    Reward {
        character: Option<String>,
        effect: &'static str,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Area {
    pub id: String,
    pub level: u16,
}

#[cfg(windows)]
impl Area {
    pub fn is_town(&self) -> bool {
        self.id.to_ascii_lowercase().ends_with("_town")
    }
}

pub struct Update {
    pub replay: bool,
    pub events: Vec<Event>,
}

fn event(line: &[u8]) -> Option<Event> {
    let line = std::str::from_utf8(line).ok()?;
    if line.as_bytes().first()?.is_ascii_digit()
        && (line.trim_end().ends_with(" ***** LOG FILE OPENING *****")
            || line.trim_end().ends_with(" ***** LOG FILE CLOSING *****"))
        && !line.contains("] ")
    {
        return Some(Event::Login);
    }
    let (prefix, payload) = line.split_once("] ")?;
    if !prefix.contains(" Client ") || !prefix.as_bytes().first()?.is_ascii_digit() {
        return None;
    }
    if payload.starts_with("*****")
        || payload
            .strip_prefix("Connected to ")
            .is_some_and(|server| server.contains(".login."))
    {
        return Some(Event::Login);
    }
    if let Some(message) = payload.strip_prefix(": ") {
        return prefix
            .contains("[INFO Client ")
            .then_some(())
            .and_then(|()| {
                level_message(line.as_bytes())
                    .map(|(name, level)| Event::Character(name.to_owned(), level))
                    .or_else(|| reward(message))
            });
    }
    let (level, after_level) = payload
        .strip_prefix("Generating level ")?
        .split_once(" area \"")?;
    let level = level.parse::<u16>().ok().filter(|level| *level > 0)?;
    let (area, _) = after_level.split_once('"')?;
    if area.is_empty() || !area.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
        return None;
    }
    Some(Event::Area(Area {
        id: area.to_owned(),
        level,
    }))
}

fn level_message(line: &[u8]) -> Option<(&str, u8)> {
    let (prefix, message) = std::str::from_utf8(line).ok()?.split_once("] : ")?;
    if !prefix.contains("[INFO Client ") || !prefix.as_bytes().first()?.is_ascii_digit() {
        return None;
    }
    let (player, level) = message.trim_end().split_once(" is now level ")?;
    let (name, class) = player.split_once(" (")?;
    if !class.ends_with(')') || !character_name(name) {
        return None;
    }
    let level = level.trim_end_matches('.').parse::<u8>().ok()?;
    (1..=100).contains(&level).then_some((name, level))
}

fn reward(message: &str) -> Option<Event> {
    let (receipt, effect) = message.trim_end().split_once(" received ")?;
    let effect = reward_log::effect(effect)?;
    let character = if receipt == "You have" {
        None
    } else {
        let name = receipt
            .strip_suffix(" has")
            .or_else(|| receipt.strip_suffix(" have"))?;
        if !character_name(name) {
            return None;
        }
        Some(name.to_owned())
    };
    Some(Event::Reward { character, effect })
}

pub(crate) fn character_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
}

#[derive(Clone, Default, serde::Deserialize, serde::Serialize)]
pub struct RewardSession {
    area: Option<String>,
    character: Option<(String, String, u8)>,
}

impl RewardSession {
    pub fn area(&self) -> Option<&str> {
        self.area.as_deref()
    }

    pub fn has_character(&self) -> bool {
        self.character.is_some()
    }

    pub fn character(&self) -> Option<&str> {
        self.character.as_ref().map(|(name, _, _)| name.as_str())
    }

    pub fn character_key(&self) -> Option<&str> {
        self.character.as_ref().map(|(_, key, _)| key.as_str())
    }

    pub fn character_level(&self) -> Option<u8> {
        self.character.as_ref().map(|(_, _, level)| *level)
    }

    pub fn observe(&mut self, event: &Event, observations: &mut Observations) -> bool {
        match event {
            Event::Area(area) => self.area = Some(area.id.clone()),
            Event::Login => *self = Self::default(),
            Event::Character(name, level) => {
                self.character = Some((name.clone(), name.to_lowercase(), *level))
            }
            Event::Reward { character, effect } => {
                // First-person grants can only reuse a name the client established
                // with its local level-up notice after the last login boundary.
                if let Some(name) = character.as_deref().or(self.character()) {
                    return observations.record(name, effect, self.area.as_deref());
                }
            }
        }
        false
    }
}

#[cfg(test)]
fn reward_history(path: &std::path::Path) -> io::Result<Observations> {
    let file = File::open(path)?;
    let length = file.metadata()?.len();
    let mut reader = BufReader::new(file.take(length));
    let mut line = Vec::new();
    let mut session = RewardSession::default();
    let mut history = Observations::default();
    while reader.read_until(b'\n', &mut line)? != 0 {
        if line.ends_with(b"\n")
            && let Some(event) = event(&line)
        {
            session.observe(&event, &mut history);
        }
        line.clear();
    }
    Ok(history)
}

pub struct ClientLog {
    pub path: PathBuf,
    live_only: bool,
    offset: u64,
    has_polled: bool,
    modified: Option<std::time::SystemTime>,
    #[cfg(windows)]
    file_id: Option<history::FileId>,
    anchor: Vec<u8>,
    pending: Vec<u8>,
    dropping_line: bool,
}

impl ClientLog {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            live_only: false,
            offset: 0,
            has_polled: false,
            modified: None,
            #[cfg(windows)]
            file_id: None,
            anchor: Vec::new(),
            pending: Vec::new(),
            dropping_line: false,
        }
    }

    pub fn live_only(mut self) -> Self {
        self.live_only = true;
        self
    }

    pub fn modified(&self) -> Option<std::time::SystemTime> {
        self.modified
    }

    pub fn poll(&mut self) -> io::Result<Update> {
        let mut file = File::open(&self.path)?;
        let metadata = file.metadata()?;
        let size = metadata.len();
        let rotated = size < self.offset || !self.anchor_matches(&mut file)?;
        #[cfg(windows)]
        let file_id = history::FileId::read(&file).ok();
        #[cfg(windows)]
        let rotated = rotated
            || self
                .file_id
                .zip(file_id)
                .is_some_and(|(old, new)| old != new);
        let replay = !self.has_polled || rotated;
        let skip_history = self.live_only && replay;
        let start = if skip_history {
            size
        } else if replay {
            size.saturating_sub(WINDOW_BYTES)
        } else {
            self.offset
        };
        let starts_mid_line = if replay && !skip_history && start > 0 {
            let mut previous = [0];
            file.seek(SeekFrom::Start(start - 1))?;
            file.read_exact(&mut previous)?;
            previous[0] != b'\n'
        } else {
            false
        };
        file.seek(SeekFrom::Start(start))?;

        let mut incoming = Vec::new();
        file.by_ref()
            .take((size - start).min(WINDOW_BYTES))
            .read_to_end(&mut incoming)?;
        let new_offset = start + incoming.len() as u64;
        let anchor_size = ANCHOR_BYTES.min(new_offset) as usize;
        let mut anchor = vec![0; anchor_size];
        file.seek(SeekFrom::Start(new_offset - anchor_size as u64))?;
        file.read_exact(&mut anchor)?;

        // Commit the cursor only after the read succeeds. A replacement file clears the area
        // until a complete zone event in the replacement establishes a new one.
        if skip_history {
            self.pending.clear();
            self.dropping_line = anchor.last().is_some_and(|&byte| byte != b'\n');
        } else if replay {
            self.pending.clear();
            self.dropping_line = starts_mid_line;
        }
        #[cfg(windows)]
        {
            self.file_id = file_id;
        }
        self.offset = new_offset;
        self.anchor = anchor;

        if self.dropping_line {
            if let Some(newline) = incoming.iter().position(|&byte| byte == b'\n') {
                incoming.drain(..=newline);
                self.dropping_line = false;
            } else {
                incoming.clear();
            }
        }
        self.pending.extend(incoming);
        self.has_polled = true;
        self.modified = metadata.modified().ok();
        let mut events: Vec<_> = rotated.then_some(Event::Login).into_iter().collect();
        if let Some(end) = self.pending.iter().rposition(|&byte| byte == b'\n') {
            for line in self.pending[..end].split(|&byte| byte == b'\n') {
                if let Some(found) = event(line) {
                    events.push(found);
                }
            }
            self.pending.drain(..=end);
        }
        if self.pending.len() > WINDOW_BYTES as usize {
            self.pending.clear();
            self.dropping_line = true;
        }
        Ok(Update { replay, events })
    }

    pub fn level_for(&self, character: &str) -> io::Result<Option<u8>> {
        let mut file = File::open(&self.path)?;
        let length = file.metadata()?.len();
        file.seek(SeekFrom::Start(length.saturating_sub(4 * 1024 * 1024)))?;
        let mut level = None;
        let mut line = Vec::new();
        let mut reader = BufReader::new(file);
        while reader.read_until(b'\n', &mut line)? != 0 {
            if let Some((name, value)) = level_message(&line)
                && name.eq_ignore_ascii_case(character)
            {
                level = Some(value);
            }
            line.clear();
        }
        Ok(level)
    }

    fn anchor_matches(&self, file: &mut File) -> io::Result<bool> {
        if self.anchor.is_empty() {
            return Ok(true);
        }
        let mut bytes = vec![0; self.anchor.len()];
        file.seek(SeekFrom::Start(self.offset - bytes.len() as u64))?;
        match file.read_exact(&mut bytes) {
            Ok(()) => Ok(bytes == self.anchor),
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        io::Write,
        time::{SystemTime, UNIX_EPOCH},
    };

    const ENTRY: &str =
        "2026/12/05 19:31:05 123 567 [DEBUG Client 42] Generating level 4 area \"G1_4\"";
    const CHAT: &str = "2026/12/05 19:31:05 123 567 [INFO Client 42] @From Player: Generating level 4 area \"G1_5\"";

    #[test]
    fn parses_real_shaped_data_and_ignores_lookalike_chat() {
        assert_eq!(
            event(ENTRY.as_bytes()),
            Some(Event::Area(crate::client_log::Area {
                id: "G1_4".into(),
                level: 4
            }))
        );
        assert_eq!(event(CHAT.as_bytes()), None);
        assert_eq!(event(b"Generating level 4 area \"G1_4\""), None);
    }

    const RECEIPT: &str = "2026/12/06 15:44:58 5575078 3ef23348 [INFO Client 42] : Ranger_One has received +10% to [Resistances|Cold Resistance].";
    const LOGIN: &str = "2026/12/06 15:49:09 5826125 4f3e4ba1 [INFO Client 42] Connected to sjc.login.pathofexile2.com in 32ms.";

    #[test]
    fn accepts_system_grants_and_rejects_chat_or_quest_text() {
        assert_eq!(
            event(format!("{RECEIPT}\r").as_bytes()),
            Some(Event::Reward {
                character: Some("Ranger_One".into()),
                effect: crate::reward_log::BEIRA_EFFECT
            })
        );
        let first_person = RECEIPT.replace("Ranger_One has", "You have");
        assert_eq!(
            event(first_person.as_bytes()),
            Some(Event::Reward {
                character: None,
                effect: crate::reward_log::BEIRA_EFFECT
            })
        );
        assert_eq!(event(LOGIN.as_bytes()), Some(Event::Login));
        for other in [
            RECEIPT.replace("Cold Resistance", "Chaos Resistance"),
            RECEIPT.replace("+10%", "+9%"),
            RECEIPT.replace("] : ", "] #Player: "),
            RECEIPT.replace("[INFO Client", "[DEBUG Client"),
            RECEIPT.replace(
                "Ranger_One has received +10% to [Resistances|Cold Resistance].",
                "You have defeated Beira.",
            ),
        ] {
            assert_eq!(event(other.as_bytes()), None);
        }
    }

    #[test]
    fn historical_grants_use_their_own_zone_and_named_recipient() -> io::Result<()> {
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("campaign-reward-history-{id}.log"));
        let spirit = RECEIPT.replace(crate::reward_log::BEIRA_EFFECT, "+30 to [Spirit|Spirit].");
        let book = RECEIPT.replace(
            crate::reward_log::BEIRA_EFFECT,
            "2 Weapon Set Passive Skill Points.",
        );
        let fire = RECEIPT.replace("Cold Resistance", "Fire Resistance");
        let unnamed_book = book.replace("Ranger_One has", "You have");
        let level =
            "2026/12/06 15:40:58 123 3ef23348 [INFO Client 42] : Monk_Two (Monk) is now level 9";
        let area = |id| ENTRY.replace("G1_4", id);
        let lines = [
            area("G1_12"),
            spirit.clone(),
            area("G3_7"),
            spirit.replace("Ranger_One", "Monk_Two"),
            area("G1_town"),
            book.clone(),
            level.into(),
            area("G2_4_1"),
            unnamed_book.clone(),
            "2026/12/06 15:49:00 ***** LOG FILE OPENING *****".into(),
            area("G1_11"),
            unnamed_book,
            area("C_G3_6_1"),
            fire.clone(),
            area("G1_2"),
            RECEIPT.replace("Ranger_One has", "You have"),
            LOGIN.into(),
            fire.replace("Ranger_One", "Monk_Two"),
            area("G1_2"),
            RECEIPT.into(),
            fire,
        ];
        fs::write(&path, lines.join("\n"))?;
        let history = reward_history(&path)?;
        fs::remove_file(path)?;
        let claimed = |name| {
            history
                .get(name)
                .unwrap()
                .claimed
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
        };
        assert_eq!(claimed("ranger_one"), ["beira", "gembloom"]);
        assert_eq!(claimed("monk_two"), ["gemrot", "kabala"]);
        Ok(())
    }

    #[test]
    fn waits_for_complete_lines_and_recovers_from_same_length_replacement() -> io::Result<()> {
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("campaign-overlay-{id}.log"));
        fs::write(&path, ENTRY)?;
        let mut log = ClientLog::new(path.clone());
        let mut writer = fs::OpenOptions::new().append(true).open(&path)?;
        let first = log.poll()?;
        assert!(first.replay);
        assert!(first.events.is_empty());
        writeln!(writer, " with seed 1\n{RECEIPT}\n{LOGIN}")?;
        let update = log.poll()?;
        assert!(!update.replay);
        assert_eq!(
            update.events,
            [
                Event::Area(crate::client_log::Area {
                    id: "G1_4".into(),
                    level: 4
                }),
                Event::Reward {
                    character: Some("Ranger_One".into()),
                    effect: crate::reward_log::BEIRA_EFFECT
                },
                Event::Login,
            ]
        );
        assert!(log.poll()?.events.is_empty());
        drop(writer);
        fs::write(
            &path,
            format!("{} with seed 2\n", ENTRY.replace("G1_4", "G1_5")),
        )?;
        let replacement = log.poll()?;
        assert!(replacement.replay);
        assert_eq!(
            replacement.events,
            [
                Event::Login,
                Event::Area(crate::client_log::Area {
                    id: "G1_5".into(),
                    level: 4
                })
            ]
        );
        fs::write(&path, "")?;
        assert_eq!(log.poll()?.events, [Event::Login]);
        fs::remove_file(path)
    }

    #[test]
    fn scoped_profile_reads_only_new_log_lines_after_opening_or_replacement() -> io::Result<()> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("campaign-new-profile-{stamp}.log"));
        fs::write(&path, format!("{ENTRY}\n{RECEIPT}"))?;
        let mut log = ClientLog::new(path.clone()).live_only();
        assert!(log.poll()?.events.is_empty());
        let mut writer = fs::OpenOptions::new().append(true).open(&path)?;
        writeln!(writer, "\n{}", ENTRY.replace("G1_4", "G1_2"))?;
        assert_eq!(
            log.poll()?.events,
            [Event::Area(crate::client_log::Area {
                id: "G1_2".into(),
                level: 4
            })]
        );
        drop(writer);
        fs::write(&path, format!("{RECEIPT}\n"))?;
        assert_eq!(log.poll()?.events, [Event::Login]);
        let mut writer = fs::OpenOptions::new().append(true).open(&path)?;
        writeln!(writer, "{ENTRY}")?;
        assert_eq!(
            log.poll()?.events,
            [Event::Area(crate::client_log::Area {
                id: "G1_4".into(),
                level: 4
            })]
        );
        drop(writer);
        fs::remove_file(path)
    }
}
