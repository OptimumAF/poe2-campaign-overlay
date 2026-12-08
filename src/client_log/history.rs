use super::{Observations, RewardSession, WINDOW_BYTES, event};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    os::windows::{fs::MetadataExt, io::AsRawHandle},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
};

const SAMPLE_BYTES: u64 = 64;
const CACHE_VERSION: u32 = 1;
const POLL_INTERVAL: Duration = Duration::from_millis(350);
const CHECKPOINT_INTERVAL: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct FileId {
    volume: u32,
    index: u64,
    created: u64,
}

impl FileId {
    pub(crate) fn read(file: &File) -> io::Result<Self> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            volume: info.dwVolumeSerialNumber,
            index: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
            created: (u64::from(info.ftCreationTime.dwHighDateTime) << 32)
                | u64::from(info.ftCreationTime.dwLowDateTime),
        })
    }
}

#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
struct Stamp {
    len: u64,
    modified: u64,
}

impl Stamp {
    fn read(file: &File) -> io::Result<Self> {
        let metadata = file.metadata()?;
        Ok(Self {
            len: metadata.len(),
            modified: metadata.last_write_time(),
        })
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct Cursor {
    offset: u64,
    dropping_line: bool,
    session: RewardSession,
}

#[derive(Clone, Deserialize, Serialize)]
struct Position {
    stamp: Stamp,
    fingerprint: u64,
    cursor: Cursor,
}

impl Position {
    fn continues_in(&self, file: &mut File, stamp: Stamp) -> io::Result<bool> {
        Ok(self.cursor.offset <= self.stamp.len
            && (stamp.len > self.stamp.len || stamp == self.stamp)
            && fingerprint(file, self.stamp.len)? == self.fingerprint)
    }
}

#[derive(Deserialize, Serialize)]
struct Checkpoint {
    version: u32,
    source: FileId,
    position: Position,
    receipts: Observations,
}

// Guard append-only assumptions without saving raw prefix or suffix bytes.
fn fingerprint(file: &mut File, len: u64) -> io::Result<u64> {
    let size = SAMPLE_BYTES.min(len) as usize;
    let mut sample = [0; SAMPLE_BYTES as usize];
    let mut hash = 0xcbf29ce484222325_u64;
    for offset in [0, len - size as u64] {
        file.seek(SeekFrom::Start(offset))?;
        file.read_exact(&mut sample[..size])?;
        for &byte in &sample[..size] {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    }
    Ok(hash)
}

struct TrackedFile {
    id: FileId,
    file: File,
    position: Option<Position>,
}

impl TrackedFile {
    fn refresh(&mut self, work: &impl Fn(u64) -> io::Result<()>) -> io::Result<Observations> {
        let stamp = Stamp::read(&self.file)?;
        if self
            .position
            .as_ref()
            .is_some_and(|position| position.stamp == stamp)
        {
            return Ok(Observations::default());
        }
        let mut cursor = match &self.position {
            Some(position) if position.continues_in(&mut self.file, stamp)? => {
                position.cursor.clone()
            }
            _ => Cursor::default(),
        };
        work(stamp.len - cursor.offset)?;
        let expected = fingerprint(&mut self.file, stamp.len)?;
        let receipts = scan(&mut self.file, &mut cursor, stamp.len, work)?;
        let after = Stamp::read(&self.file)?;
        if after.len < stamp.len
            || (after.len == stamp.len && after.modified != stamp.modified)
            || fingerprint(&mut self.file, stamp.len)? != expected
        {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Log changed during reward scan",
            ));
        }
        self.position = Some(Position {
            stamp,
            fingerprint: expected,
            cursor,
        });
        Ok(receipts)
    }
}

fn scan(
    file: &mut File,
    cursor: &mut Cursor,
    len: u64,
    work: &impl Fn(u64) -> io::Result<()>,
) -> io::Result<Observations> {
    file.seek(SeekFrom::Start(cursor.offset))?;
    let mut reader = BufReader::with_capacity(256 * 1024, file.take(len - cursor.offset));
    let mut receipts = Observations::default();
    let mut line = Vec::new();
    let mut next_check = cursor.offset;
    loop {
        if cursor.offset >= next_check {
            work(0)?;
            next_check = cursor.offset + 256 * 1024;
        }
        let count = reader
            .by_ref()
            .take(WINDOW_BYTES + 1)
            .read_until(b'\n', &mut line)? as u64;
        if count == 0 {
            break;
        }
        let complete = line.ends_with(b"\n");
        if complete {
            if !cursor.dropping_line
                && count <= WINDOW_BYTES
                && let Some(event) = event(&line)
            {
                cursor.session.observe(&event, &mut receipts);
            }
            cursor.dropping_line = false;
        } else if count > WINDOW_BYTES || cursor.dropping_line {
            cursor.dropping_line = true;
        } else {
            // Leave the final partial record on disk to read with the next append.
            break;
        }
        cursor.offset += count;
        line.clear();
    }
    Ok(receipts)
}

struct HistoryIndex {
    current: Option<TrackedFile>,
    saved: Option<Checkpoint>,
    receipts: Observations,
}

impl HistoryIndex {
    fn new(cache: Option<&Path>) -> Self {
        Self {
            current: None,
            saved: cache
                .and_then(|path| crate::storage::read::<Checkpoint>(path).ok().flatten())
                .filter(|saved| saved.version == CACHE_VERSION),
            receipts: Observations::default(),
        }
    }

    fn poll(&mut self, path: &Path, work: &impl Fn(u64) -> io::Result<()>) -> io::Result<()> {
        work(0)?;
        let opened = File::open(path).and_then(|file| Ok((FileId::read(&file)?, file)));
        if let Some(current) = &mut self.current {
            // Windows keeps a renamed file readable through its original handle. Drain
            // any late receipts before switching to the file now at the watched path.
            self.receipts.merge(current.refresh(work)?);
            if opened.as_ref().is_ok_and(|(id, _)| id == &current.id) {
                return Ok(());
            }
        }
        let (id, mut file) = opened?;
        let stamp = Stamp::read(&file)?;
        let mut position = None;
        if let Some(saved) = self.saved.take()
            && saved.source == id
            && saved.position.continues_in(&mut file, stamp)?
        {
            self.receipts.merge(saved.receipts);
            position = Some(saved.position);
        }
        self.current = Some(TrackedFile { id, file, position });
        let current = self.current.as_mut().expect("newly opened log");
        self.receipts.merge(current.refresh(work)?);
        Ok(())
    }

    fn checkpoint(&self, path: &Path) -> io::Result<()> {
        if let Some(current) = &self.current
            && let Some(position) = &current.position
        {
            crate::storage::write(
                path,
                &Checkpoint {
                    version: CACHE_VERSION,
                    source: current.id,
                    position: position.clone(),
                    receipts: self.receipts.clone(),
                },
            )?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum HistoryStatus {
    Checking,
    Current,
    Unavailable,
}

pub(crate) struct HistoryUpdate {
    pub status: HistoryStatus,
    pub receipts: Option<Observations>,
}

pub(crate) struct RewardHistory {
    updates: Receiver<HistoryUpdate>,
    stop: Sender<()>,
    cancelled: Arc<AtomicBool>,
}

impl RewardHistory {
    pub fn start(path: PathBuf, cache: Option<PathBuf>) -> io::Result<Self> {
        let (sender, updates) = mpsc::channel();
        let (stop, stopped) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = Arc::clone(&cancelled);
        thread::Builder::new()
            .name("reward-history".into())
            .spawn(move || {
                let mut index = HistoryIndex::new(cache.as_deref());
                let mut reported = Observations::default();
                let mut status = HistoryStatus::Checking;
                let mut checkpointed = None;
                let mut saved_at = Instant::now();
                loop {
                    let checking = std::cell::Cell::new(false);
                    let work = |bytes| {
                        if worker_cancelled.load(Ordering::Relaxed) {
                            return Err(io::ErrorKind::Interrupted.into());
                        }
                        if bytes > WINDOW_BYTES
                            && status != HistoryStatus::Checking
                            && !checking.replace(true)
                        {
                            let _ = sender.send(HistoryUpdate {
                                status: HistoryStatus::Checking,
                                receipts: None,
                            });
                        }
                        Ok(())
                    };
                    let result = index.poll(&path, &work);
                    if worker_cancelled.load(Ordering::Relaxed) {
                        break;
                    }
                    let next = match &result {
                        Ok(()) => HistoryStatus::Current,
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                            HistoryStatus::Checking
                        }
                        Err(_) => HistoryStatus::Unavailable,
                    };
                    let changed = index.receipts != reported;
                    if next != status || changed || checking.get() {
                        status = next;
                        let receipts = changed.then(|| {
                            reported = index.receipts.clone();
                            reported.clone()
                        });
                        if sender.send(HistoryUpdate { status, receipts }).is_err() {
                            break;
                        }
                    }
                    let position = index.current.as_ref().and_then(|current| {
                        current
                            .position
                            .as_ref()
                            .map(|position| (current.id, position.stamp))
                    });
                    if result.is_ok()
                        && position != checkpointed
                        && (checkpointed.is_none()
                            || changed
                            || saved_at.elapsed() >= CHECKPOINT_INTERVAL)
                        && let Some(cache) = &cache
                    {
                        if index.checkpoint(cache).is_ok() {
                            checkpointed = position;
                        }
                        saved_at = Instant::now();
                    }
                    if stopped.recv_timeout(POLL_INTERVAL) != Err(RecvTimeoutError::Timeout) {
                        break;
                    }
                }
            })?;
        Ok(Self {
            updates,
            stop,
            cancelled,
        })
    }

    pub fn updates(&self) -> impl Iterator<Item = HistoryUpdate> + '_ {
        self.updates.try_iter()
    }
}

impl Drop for RewardHistory {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        let _ = self.stop.send(());
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod benchmark;
