use std::{
    fs, io,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Serialize, de::DeserializeOwned};

pub fn read<T: DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    match fs::read(path) {
        Ok(text) => Ok(Some(serde_json::from_slice(&text)?)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn write<T: Serialize>(path: &Path, data: &T) -> io::Result<()> {
    write_staged(path, data, |from, to| fs::rename(from, to))
}

#[cfg(windows)]
pub fn write_new<T: Serialize>(path: &Path, data: &T) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileW;

    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>()
    };
    write_staged(path, data, |from, to| {
        let from = wide(from);
        let to = wide(to);
        if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    })
}

fn write_staged<T: Serialize>(
    path: &Path,
    data: &T,
    commit: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let temp = path.with_extension(format!("{}-{stamp}.tmp", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let written = serde_json::to_writer(&mut file, data)
        .map_err(io::Error::from)
        .and_then(|_| file.sync_all());
    drop(file);
    if let Err(error) = written.and_then(|_| commit(&temp, path)) {
        let _ = fs::remove_file(temp);
        return Err(error);
    }
    Ok(())
}
