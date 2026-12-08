use super::{
    super::{ClientLog, Event, reward_history},
    *,
};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    time::{SystemTime, UNIX_EPOCH},
};

const LOGIN: &str = "2026/12/05 19:31:04 ***** LOG FILE OPENING *****";
const AREA: &str = "2026/12/05 19:31:05 123 567 [DEBUG Client 42] Generating level 4 area \"G1_2\"";
const LEVEL: &str =
    "2026/12/05 19:31:06 123 567 [INFO Client 42] : Fixture_Ranger (Ranger) is now level 4";
const RECEIPT: &str = "2026/12/05 19:31:07 123 567 [INFO Client 42] : You have received +10% to [Resistances|Cold Resistance].";
const NOISE: &str = "2026/12/05 19:31:08 123 567 [INFO Client 42] @From Fixture_Sender: Fixture chat is never stored\n";

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> io::Result<Self> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let fixture = Self(std::env::temp_dir().join(format!(
            "overlay-history-test-{}-{stamp}",
            std::process::id()
        )));
        fs::create_dir(&fixture.0)?;
        Ok(fixture)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for name in ["Client.txt", "Client.old", "Other.txt", "history.json"] {
            let _ = fs::remove_file(self.path(name));
        }
        let _ = fs::remove_dir(&self.0);
    }
}

fn level(name: &str) -> String {
    LEVEL.replace("Fixture_Ranger", name)
}

fn receipt(name: &str) -> String {
    format!("{LOGIN}\n{AREA}\n{}\n{RECEIPT}\n", level(name))
}

fn append(path: &Path, text: &str) -> io::Result<()> {
    OpenOptions::new()
        .append(true)
        .open(path)?
        .write_all(text.as_bytes())
}

fn used_bytes(index: &mut HistoryIndex, path: &Path) -> io::Result<u64> {
    let processed = std::cell::Cell::new(0);
    index.poll(path, &|bytes| {
        processed.update(|total| total + bytes);
        Ok(())
    })?;
    Ok(processed.get())
}

#[test]
fn restart_checks_only_new_bytes_and_retains_session_and_partial_line() -> io::Result<()> {
    let fixture = Fixture::new()?;
    let log = fixture.path("Client.txt");
    let cache = fixture.path("history.json");
    let first = receipt("Fixture_Ranger");
    let tail = format!("{LOGIN}\n{AREA}\n{}\n", level("Fixture_Monk"));
    let split = RECEIPT.len() / 2;
    fs::write(
        &log,
        format!("{first}{}{tail}{}", NOISE.repeat(4_000), &RECEIPT[..split]),
    )?;
    let mut index = HistoryIndex::new(Some(&cache));
    assert!(used_bytes(&mut index, &log)? > WINDOW_BYTES * 2);
    assert!(index.receipts.get("fixture_monk").is_none());
    assert_eq!(used_bytes(&mut index, &log)?, 0);
    index.checkpoint(&cache)?;
    let local_json = fs::read_to_string(&cache)?;
    assert!(!local_json.contains("Client.txt"));
    assert!(!local_json.contains("Fixture chat"));
    assert!(!local_json.contains("Fixture_Sender"));
    assert!(!local_json.contains("Cold Resistance"));
    let mut index = HistoryIndex::new(Some(&cache));
    assert_eq!(used_bytes(&mut index, &log)?, 0);
    assert!(index.receipts == reward_history(&log)?);
    append(&log, &format!("{}\n", &RECEIPT[split..]))?;
    let mut index = HistoryIndex::new(Some(&cache));
    assert_eq!(used_bytes(&mut index, &log)?, RECEIPT.len() as u64 + 1);
    assert!(index.receipts == reward_history(&log)?);
    assert!(index.receipts.get("fixture_ranger").is_some());
    assert!(index.receipts.get("fixture_monk").is_some());
    Ok(())
}

#[test]
fn rotation_drains_old_handle_and_truncation_clears_session() -> io::Result<()> {
    let fixture = Fixture::new()?;
    let log = fixture.path("Client.txt");
    let old = fixture.path("Client.old");
    fs::write(&log, receipt("Fixture_Ranger"))?;
    let mut index = HistoryIndex::new(None);
    used_bytes(&mut index, &log)?;
    append(&log, &receipt("Fixture_Late"))?;
    fs::rename(&log, &old)?;
    fs::write(&log, receipt("Fixture_Monk") + &NOISE.repeat(3_000))?;
    used_bytes(&mut index, &log)?;
    let mut expected = reward_history(&old)?;
    expected.merge(reward_history(&log)?);
    assert!(index.receipts == expected);

    // This first-person line follows truncation and has no valid character yet.
    let truncated = format!("{AREA}\n{RECEIPT}\n{}", receipt("Fixture_Fresh"));
    fs::write(&log, truncated)?;
    used_bytes(&mut index, &log)?;
    expected.merge(reward_history(&log)?);
    assert!(index.receipts == expected);
    for name in [
        "fixture_ranger",
        "fixture_late",
        "fixture_monk",
        "fixture_fresh",
    ] {
        assert!(index.receipts.get(name).is_some());
    }
    Ok(())
}

#[test]
fn replacement_invalidates_persisted_cursor_even_at_the_same_length() -> io::Result<()> {
    let fixture = Fixture::new()?;
    let log = fixture.path("Client.txt");
    let cache = fixture.path("history.json");
    let first = receipt("Fixture_One");
    let second = receipt("Fixture_Two");
    assert_eq!(first.len(), second.len());
    fs::write(&log, first)?;
    let mut index = HistoryIndex::new(Some(&cache));
    used_bytes(&mut index, &log)?;
    index.checkpoint(&cache)?;
    drop(index);
    fs::write(fixture.path("Other.txt"), second)?;
    fs::rename(fixture.path("Other.txt"), &log)?;
    let mut index = HistoryIndex::new(Some(&cache));
    assert_eq!(used_bytes(&mut index, &log)?, fs::metadata(&log)?.len());
    assert!(index.receipts == reward_history(&log)?);
    assert!(index.receipts.get("fixture_one").is_none());
    assert!(index.receipts.get("fixture_two").is_some());
    Ok(())
}

#[test]
fn append_during_catch_up_passes_tail_limit_and_keeps_scoped_live_receipts() -> io::Result<()> {
    let fixture = Fixture::new()?;
    let log = fixture.path("Client.txt");
    fs::write(&log, receipt("Fixture_Previous") + &NOISE.repeat(4_000))?;
    let mut live = ClientLog::new(log.clone()).live_only();
    assert!(live.poll()?.events.is_empty());
    let burst = receipt("Fixture_Live") + &NOISE.repeat(4_000);
    let mut index = HistoryIndex::new(None);
    let appended = std::cell::Cell::new(false);
    index.poll(&log, &|bytes| {
        if bytes > 0 && !appended.replace(true) {
            append(&log, &burst)?;
        }
        Ok(())
    })?;
    assert!(index.receipts.get("fixture_live").is_none());
    assert_eq!(used_bytes(&mut index, &log)?, burst.len() as u64);
    assert!(index.receipts == reward_history(&log)?);
    let mut live_receipts = Observations::default();
    let mut session = RewardSession::default();
    for _ in 0..5 {
        let update = live.poll()?;
        assert!(!update.replay);
        for event in update.events {
            assert!(!matches!(event, Event::Character(ref name, _) if name == "Fixture_Previous"));
            session.observe(&event, &mut live_receipts);
        }
    }
    assert_eq!(live_receipts.characters().count(), 1);
    assert!(live_receipts.get("fixture_live").is_some());
    Ok(())
}

#[test]
fn changing_logs_cancels_in_progress_work_and_rejects_another_files_checkpoint() -> io::Result<()> {
    let fixture = Fixture::new()?;
    let old = fixture.path("Client.txt");
    let new = fixture.path("Other.txt");
    let cache = fixture.path("history.json");
    fs::write(&old, receipt("Fixture_Old") + &NOISE.repeat(12_000))?;
    fs::write(&new, receipt("Fixture_New"))?;
    let mut index = HistoryIndex::new(None);
    used_bytes(&mut index, &old)?;
    index.checkpoint(&cache)?;

    let cancelled = std::cell::Cell::new(0);
    let mut indexing = HistoryIndex::new(None);
    let error = indexing
        .poll(&old, &|_| {
            cancelled.update(|calls| calls + 1);
            if cancelled.get() >= 4 {
                Err(io::ErrorKind::Interrupted.into())
            } else {
                Ok(())
            }
        })
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    assert!(indexing.receipts.is_empty());

    let worker = RewardHistory::start(old, None)?;
    let token = Arc::clone(&worker.cancelled);
    drop(worker);
    assert!(token.load(Ordering::Relaxed));
    let worker = RewardHistory::start(new.clone(), Some(cache))?;
    let update = worker.updates.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(update.status, HistoryStatus::Current);
    assert!(update.receipts.unwrap() == reward_history(&new)?);
    Ok(())
}

#[test]
fn same_handle_rewrite_with_unchanged_samples_rescans_on_write_time_change() -> io::Result<()> {
    let fixture = Fixture::new()?;
    let log = fixture.path("Client.txt");
    let bookends = NOISE.repeat(3);
    let initial = format!("{bookends}{}{bookends}", receipt("Fixture_One"));
    let rewritten = format!("{bookends}{}{bookends}", receipt("Fixture_Two"));
    assert_eq!(initial.len(), rewritten.len());
    fs::write(&log, initial)?;
    let mut index = HistoryIndex::new(None);
    used_bytes(&mut index, &log)?;
    let mut expected = reward_history(&log)?;
    let previous = index.current.as_ref().unwrap();
    let previous_id = previous.id;
    let previous_sample = previous.position.as_ref().unwrap().fingerprint;
    fs::write(&log, rewritten)?;
    let writer = OpenOptions::new().write(true).open(&log)?;
    writer.set_modified(SystemTime::now() - Duration::from_secs(2))?;
    drop(writer);
    assert_eq!(used_bytes(&mut index, &log)?, fs::metadata(&log)?.len());
    let current = index.current.as_ref().unwrap();
    assert_eq!(current.id, previous_id);
    assert_eq!(
        current.position.as_ref().unwrap().fingerprint,
        previous_sample
    );
    expected.merge(reward_history(&log)?);
    assert!(index.receipts == expected);
    assert!(index.receipts.get("fixture_two").is_some());
    Ok(())
}
