use std::{
    fs,
    io::{self, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Serialize, de::DeserializeOwned};

pub fn read<T: DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    read_bytes(path)?
        .map(|bytes| serde_json::from_slice(&bytes).map_err(io::Error::from))
        .transpose()
}

pub fn read_bytes(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn write<T: Serialize>(path: &Path, data: &T) -> io::Result<()> {
    write_staged(
        path,
        |file| serde_json::to_writer(file, data).map_err(io::Error::from),
        |from, to| fs::rename(from, to),
    )
}

pub fn write_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_staged(
        path,
        |file| file.write_all(bytes),
        |from, to| fs::rename(from, to),
    )
}

#[cfg(windows)]
pub fn write_new<T: Serialize>(path: &Path, data: &T) -> io::Result<()> {
    write_staged(
        path,
        |file| serde_json::to_writer(file, data).map_err(io::Error::from),
        move_new,
    )
}

#[cfg(windows)]
pub fn write_new_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_staged(path, |file| file.write_all(bytes), move_new)
}

#[cfg(windows)]
fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileW;

    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>()
    };
    let folder = to
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = to.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Destination requires a file name",
        )
    })?;
    // Canonical Windows paths retain the extended prefix for long app folders.
    let from = wide(&fs::canonicalize(from)?);
    let to = wide(&fs::canonicalize(folder)?.join(name));
    if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(windows)]
pub fn fingerprint(bytes: &[u8]) -> io::Result<String> {
    use std::{fmt::Write, ptr::null};
    use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};

    let length = u32::try_from(bytes.len()).map_err(io::Error::other)?;
    let mut digest = [0; 32];
    let result = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            null(),
            0,
            bytes.as_ptr(),
            length,
            digest.as_mut_ptr(),
            digest.len() as u32,
        )
    };
    if result < 0 {
        return Err(io::Error::other(format!(
            "Could not calculate SHA-256 ({result:#x})."
        )));
    }
    let mut checksum = String::with_capacity(64);
    for byte in digest {
        write!(checksum, "{byte:02x}").expect("a string can hold hexadecimal digits");
    }
    Ok(checksum)
}

fn write_staged(
    path: &Path,
    write: impl FnOnce(&mut fs::File) -> io::Result<()>,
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
    let written = write(&mut file).and_then(|_| file.sync_all());
    drop(file);
    if let Err(error) = written.and_then(|_| commit(&temp, path)) {
        let _ = fs::remove_file(temp);
        return Err(error);
    }
    Ok(())
}
