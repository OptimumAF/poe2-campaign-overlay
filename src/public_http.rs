use std::{
    ffi::c_void,
    io,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};

use windows_sys::{Win32::Networking::WinHttp::*, core::PCWSTR, w};

#[derive(Clone, Copy)]
pub enum Service {
    GuideUpdates,
    CurrencyExchange,
}

impl Service {
    fn host(self) -> PCWSTR {
        match self {
            Self::GuideUpdates => w!("raw.githubusercontent.com"),
            Self::CurrencyExchange => w!("web.poecdn.com"),
        }
    }
}

pub struct Response {
    pub status: u32,
    pub retry_after: Option<u64>,
    pub body: Vec<u8>,
}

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

pub fn get(service: Service, path: &str, limit: usize) -> io::Result<Response> {
    let start = Instant::now();
    let path: Vec<_> = path.encode_utf16().chain([0]).collect();
    // The two read-only services have fixed HTTPS origins. No credentials,
    // cookies, or redirects are needed.
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("PoE2 Campaign Overlay/0.2 (github.com/OptimumAF/poe2-campaign-overlay)"),
            WINHTTP_ACCESS_TYPE_NO_PROXY,
            null(),
            null(),
            0,
        ))?;
        check(WinHttpSetTimeouts(session.0, 4_000, 4_000, 4_000, 4_000))?;
        let connection = Handle::new(WinHttpConnect(session.0, service.host(), 443, 0))?;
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
        let mut retry = 0_u32;
        let mut length = size_of::<u32>() as u32;
        let retry_after = (WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_RETRY_AFTER | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut retry as *mut u32).cast(),
            &mut length,
            null_mut(),
        ) != 0)
            .then_some(u64::from(retry));
        let mut body = Vec::new();
        if status == 200 {
            let mut buffer = [0_u8; 8192];
            loop {
                if start.elapsed() > Duration::from_secs(20) {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "The download timed out.",
                    ));
                }
                let mut read = 0;
                let count = buffer.len().min(limit.saturating_sub(body.len()) + 1);
                check(WinHttpReadData(
                    request.0,
                    buffer.as_mut_ptr().cast(),
                    count as u32,
                    &mut read,
                ))?;
                if read == 0 {
                    break;
                }
                if body.len() + read as usize > limit {
                    return Err(io::Error::other(
                        "The service returned more data than expected.",
                    ));
                }
                body.extend_from_slice(&buffer[..read as usize]);
            }
        }
        Ok(Response {
            status,
            retry_after,
            body,
        })
    }
}
