use std::{
    ffi::c_void,
    io,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};

use windows_sys::{Win32::Networking::WinHttp::*, w};

const ROOT: &str = "/OptimumAF/poe2-campaign-overlay/main/route-packs/";

struct Handle(*mut c_void);

impl Handle {
    fn new(value: *mut c_void) -> io::Result<Self> {
        if value.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(value))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn check(result: i32) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub fn get(file: &str, limit: usize) -> io::Result<Option<Vec<u8>>> {
    let start = Instant::now();
    let path: Vec<_> = format!("{ROOT}{file}").encode_utf16().chain([0]).collect();
    // The update service has a fixed origin. Do not attach cookies, send login
    // credentials, or follow redirects to a different host.
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("Campaign Overlay guide updates"),
            WINHTTP_ACCESS_TYPE_NO_PROXY,
            null(),
            null(),
            0,
        ))?;
        check(WinHttpSetTimeouts(session.0, 4000, 4000, 4000, 4000))?;
        let connection = Handle::new(WinHttpConnect(
            session.0,
            w!("raw.githubusercontent.com"),
            443,
            0,
        ))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            path.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let disabled =
            WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_AUTHENTICATION;
        check(WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_DISABLE_FEATURE,
            (&disabled as *const u32).cast(),
            size_of::<u32>() as u32,
        ))?;
        check(WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0))?;
        check(WinHttpReceiveResponse(request.0, null_mut()))?;
        let mut status = 0_u32;
        let mut length = size_of::<u32>() as u32;
        check(WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut status as *mut u32).cast(),
            &mut length,
            null_mut(),
        ))?;
        match status {
            404 => return Ok(None),
            200 => {}
            _ => return Err(io::Error::other(format!("GitHub returned HTTP {status}."))),
        }
        let mut bytes = Vec::new();
        let mut buffer = [0_u8; 4096];
        loop {
            if start.elapsed() > Duration::from_secs(20) {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "The GitHub download timed out.",
                ));
            }
            let mut read = 0;
            let count = buffer.len().min(limit.saturating_sub(bytes.len()) + 1);
            check(WinHttpReadData(
                request.0,
                buffer.as_mut_ptr().cast(),
                count as u32,
                &mut read,
            ))?;
            if read == 0 {
                break;
            }
            if bytes.len() + read as usize > limit {
                return Err(io::Error::other(
                    "GitHub returned a guide file larger than its size limit.",
                ));
            }
            bytes.extend_from_slice(&buffer[..read as usize]);
        }
        Ok(Some(bytes))
    }
}
