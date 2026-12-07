use std::mem::size_of;

use windows_sys::Win32::{
    Foundation::HWND,
    System::{
        DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard},
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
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
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe { CloseClipboard() };
    }
}
