use std::{io, mem::size_of};

use windows_sys::Win32::{
    Foundation::{GlobalFree, HWND},
    System::{
        DataExchange::{
            CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
        },
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
    },
};

use crate::item_inspection::MAX_ITEM_UNITS;

const UNICODE_TEXT: u32 = 13;

pub struct Clipboard;

impl Clipboard {
    pub fn open(window: HWND) -> Option<Self> {
        if unsafe { OpenClipboard(window) } != 0 {
            Some(Self)
        } else {
            None
        }
    }

    pub fn unicode_text(&self) -> Option<String> {
        unsafe {
            let buffer = GetClipboardData(UNICODE_TEXT);
            if buffer.is_null() {
                return None;
            }
            let length = (GlobalSize(buffer) / size_of::<u16>()).min(MAX_ITEM_UNITS + 1);
            if length == 0 {
                return None;
            }
            let ptr = GlobalLock(buffer).cast::<u16>();
            if ptr.is_null() {
                return None;
            }
            let units = std::slice::from_raw_parts(ptr, length);
            let text = units
                .iter()
                .position(|&unit| unit == 0)
                .and_then(|end| String::from_utf16(&units[..end]).ok());
            GlobalUnlock(buffer);
            text
        }
    }

    pub fn copy_unicode(window: HWND, text: &str) -> io::Result<()> {
        let units: Vec<_> = text.encode_utf16().chain([0]).collect();
        unsafe {
            let buffer = GlobalAlloc(GMEM_MOVEABLE, units.len() * size_of::<u16>());
            if buffer.is_null() {
                return Err(io::Error::last_os_error());
            }
            let copy = || {
                let ptr = GlobalLock(buffer).cast::<u16>();
                if ptr.is_null() {
                    return Err(io::Error::last_os_error());
                }
                std::ptr::copy_nonoverlapping(units.as_ptr(), ptr, units.len());
                GlobalUnlock(buffer);
                let _clipboard = Self::open(window).ok_or_else(io::Error::last_os_error)?;
                if EmptyClipboard() == 0 || SetClipboardData(UNICODE_TEXT, buffer).is_null() {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            };
            let result = copy();
            if result.is_err() {
                GlobalFree(buffer);
            }
            result
        }
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe { CloseClipboard() };
    }
}
