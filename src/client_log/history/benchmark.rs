use super::{
    super::{ClientLog, reward_history},
    *,
};
use crate::guide::{Guide, Tracker};
use std::{
    fs::{self, OpenOptions},
    io::{BufWriter, Write},
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::FILETIME,
    System::Threading::{GetCurrentProcess, GetProcessIoCounters, GetProcessTimes, IO_COUNTERS},
};

const AREA: &str = "2026/12/05 19:31:05 123 567 [DEBUG Client 42] Generating level 4 area \"G1_2\"";
const LEVEL: &str =
    "2026/12/05 19:31:06 123 567 [INFO Client 42] : Fixture_Ranger (Ranger) is now level 4";
const RECEIPT: &str = "2026/12/05 19:31:07 123 567 [INFO Client 42] : You have received +10% to [Resistances|Cold Resistance].";
const NOISE: &str = "2026/12/05 19:31:08 123 567 [INFO Client 42] @From Fixture_Sender: synthetic text for I/O measurement";

fn noise(writer: &mut impl Write, lines: usize) -> io::Result<()> {
    for _ in 0..lines {
        writeln!(writer, "{NOISE}")?;
    }
    Ok(())
}

struct Fixture(PathBuf);

impl Fixture {
    fn new(lines: usize) -> io::Result<Self> {
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let fixture = Self(std::env::temp_dir().join(format!("overlay-log-bench-{id}.log")));
        let mut writer = BufWriter::new(File::create(&fixture.0)?);
        for name in ["Fixture_Ranger", "Fixture_Monk", "Fixture_Warrior"] {
            writeln!(
                writer,
                "{AREA}\n{}\n{RECEIPT}",
                LEVEL.replace("Fixture_Ranger", name)
            )?;
            noise(&mut writer, lines / 3)?;
        }
        writeln!(writer, "{LEVEL}\n{AREA}")?;
        writer.flush()?;
        Ok(fixture)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
        let _ = fs::remove_file(self.0.with_extension("json"));
    }
}

fn counters() -> (u64, u64, u64) {
    let process = unsafe { GetCurrentProcess() };
    let (mut creation, mut exit, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    let mut io = IO_COUNTERS::default();
    unsafe {
        assert_ne!(
            GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user),
            0
        );
        assert_ne!(GetProcessIoCounters(process, &mut io), 0);
    }
    let ticks =
        |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    (
        ticks(kernel) + ticks(user),
        io.ReadTransferCount,
        io.ReadOperationCount,
    )
}

fn measure<T>(phase: &str, action: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    let before = counters();
    let start = Instant::now();
    let result = action()?;
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    let after = counters();
    println!(
        "{phase},{ms:.3},{:.3},{},{}",
        (after.0 - before.0) as f64 / 10_000.0,
        after.1 - before.1,
        after.2 - before.2
    );
    Ok(result)
}

#[test]
#[ignore = "generates and scans a 35.7 MB synthetic log for Windows I/O measurements"]
fn windows_client_log_budget() -> io::Result<()> {
    println!("case,elapsed_ms,process_cpu_ms,read_bytes,read_operations");
    for (case, lines) in [("fresh", 30), ("large", 350_000)] {
        let fixture = Fixture::new(lines)?;
        println!("{case} fixture bytes: {}", fs::metadata(&fixture.0)?.len());
        let cache = fixture.0.with_extension("json");
        let mut live = ClientLog::new(fixture.0.clone());
        let mut tracker = measure(&format!("{case}/startup guide and tracker"), || {
            Ok(Tracker::new(
                Guide::load(None).expect("bundled guide"),
                None,
            ))
        })?;
        measure(&format!("{case}/initial objective"), || {
            tracker.apply_log(live.poll()?);
            assert_eq!(tracker.zone.as_deref(), Some("G1_2"));
            assert!(!tracker.guide.pages[tracker.page].steps.is_empty());
            Ok(())
        })?;
        let original = measure(&format!("{case}/original full scan"), || {
            reward_history(&fixture.0)
        })?;
        let mut index = HistoryIndex::new(Some(&cache));
        measure(&format!("{case}/cold backfill"), || {
            index.poll(&fixture.0, &|_| Ok(()))
        })?;
        assert!(index.receipts == original);
        measure(&format!("{case}/write checkpoint"), || {
            index.checkpoint(&cache)
        })?;
        index = measure(&format!("{case}/relaunch backfill"), || {
            let mut index = HistoryIndex::new(Some(&cache));
            index.poll(&fixture.0, &|_| Ok(()))?;
            Ok(index)
        })?;
        assert!(index.receipts == original);
        measure(&format!("{case}/idle poll"), || {
            index.poll(&fixture.0, &|_| Ok(()))
        })?;
        let mut writer = BufWriter::new(OpenOptions::new().append(true).open(&fixture.0)?);
        writeln!(
            writer,
            "{}\n{RECEIPT}",
            LEVEL.replace("Fixture_Ranger", "Fixture_Append")
        )?;
        noise(&mut writer, 3_000)?;
        writer.flush()?;
        let live_update = measure(&format!("{case}/append live poll"), || live.poll())?;
        assert!(!live_update.replay);
        assert!(live_update.events.iter().any(|event| matches!(event, super::super::Event::Character(name, _) if name == "Fixture_Append")));
        measure(&format!("{case}/append catch-up"), || {
            index.poll(&fixture.0, &|_| Ok(()))
        })?;
        let appended = measure(&format!("{case}/append reference"), || {
            reward_history(&fixture.0)
        })?;
        assert_eq!(appended.characters().count(), 4);
        assert!(appended == index.receipts);
    }
    Ok(())
}
