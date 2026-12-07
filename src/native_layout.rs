use std::{mem::size_of, ptr::null_mut};

use windows::{
    Win32::{
        Foundation::HWND as ComHwnd,
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
        UI::Accessibility::{CLSID_AccPropServices, IAccPropServices, PROPID_ACC_NAME},
    },
    core::PCWSTR,
};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{
        DeleteObject, GetMonitorInfoW, HDC, HFONT, MM_ANISOTROPIC, MONITOR_DEFAULTTONEAREST,
        MONITORINFO, MapWindowPoints, MonitorFromRect, MonitorFromWindow, SetMapMode,
        SetViewportExtEx, SetWindowExtEx,
    },
    UI::{
        HiDpi::{
            AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT,
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
            SetThreadDpiAwarenessContext,
        },
        WindowsAndMessaging::*,
    },
};

use crate::windows::{Font, box_at, font_handle};

/// Associate custom-drawn field labels with their standard Windows controls.
pub struct AccessibleNames {
    services: Option<IAccPropServices>,
    controls: Vec<HWND>,
    apartment: bool,
}

impl AccessibleNames {
    pub fn attach(window: HWND, fields: &[(u16, &str)]) -> Self {
        let apartment = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
        let services: Option<IAccPropServices> =
            unsafe { CoCreateInstance(&CLSID_AccPropServices, None, CLSCTX_INPROC_SERVER).ok() };
        let mut controls = Vec::new();
        if let Some(services) = &services {
            for &(id, name) in fields {
                let control = unsafe { GetDlgItem(window, i32::from(id)) };
                let name: Vec<_> = name.encode_utf16().chain([0]).collect();
                if !control.is_null()
                    && unsafe {
                        services.SetHwndPropStr(
                            ComHwnd(control),
                            OBJID_CLIENT as u32,
                            0,
                            PROPID_ACC_NAME,
                            PCWSTR(name.as_ptr()),
                        )
                    }
                    .is_ok()
                {
                    controls.push(control);
                }
            }
        }
        Self {
            services,
            controls,
            apartment,
        }
    }
}

impl Drop for AccessibleNames {
    fn drop(&mut self) {
        if let Some(services) = self.services.take() {
            for control in self.controls.drain(..) {
                unsafe {
                    let _ = services.ClearHwndProps(
                        ComHwnd(control),
                        OBJID_CLIENT as u32,
                        0,
                        &[PROPID_ACC_NAME],
                    );
                }
            }
        }
        if self.apartment {
            unsafe { CoUninitialize() };
        }
    }
}

pub struct PerMonitorDpi(DPI_AWARENESS_CONTEXT);

impl PerMonitorDpi {
    pub fn enter() -> Self {
        Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}

impl Drop for PerMonitorDpi {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { SetThreadDpiAwarenessContext(self.0) };
        }
    }
}

const SCALE_UNIT: i32 = 1000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Scale(i32);

impl Scale {
    fn fit(size: (i32, i32), available: (i32, i32), dpi: i32) -> Self {
        let by_width = available.0.saturating_mul(SCALE_UNIT) / size.0;
        let by_height = available.1.saturating_mul(SCALE_UNIT) / size.1;
        Self((dpi * SCALE_UNIT / 96).min(by_width).min(by_height).max(1))
    }

    fn px(self, logical: i32) -> i32 {
        (logical * self.0 + SCALE_UNIT / 2) / SCALE_UNIT
    }
}

pub struct NativeLayout {
    size: (i32, i32),
    placements: Vec<(HWND, RECT)>,
    scale: Scale,
    font: HFONT,
}

impl NativeLayout {
    pub fn capture(window: HWND, size: (i32, i32)) -> Self {
        let mut placements = Vec::new();
        unsafe {
            let mut child = GetWindow(window, GW_CHILD);
            while !child.is_null() {
                let mut bounds = RECT::default();
                let mut class = [0_u16; 16];
                if GetWindowRect(child, &mut bounds) != 0 {
                    let height = bounds.bottom - bounds.top;
                    let class_len = GetClassNameW(child, class.as_mut_ptr(), class.len() as i32);
                    if class_len > 0
                        && String::from_utf16_lossy(&class[..class_len as usize])
                            .eq_ignore_ascii_case("ComboBox")
                    {
                        let mut dropped = RECT::default();
                        SendMessageW(
                            child,
                            CB_GETDROPPEDCONTROLRECT,
                            0,
                            &mut dropped as *mut RECT as isize,
                        );
                        bounds.bottom = bounds.top + height.max(dropped.bottom - dropped.top);
                    }
                    MapWindowPoints(null_mut(), window, (&mut bounds as *mut RECT).cast(), 2);
                    placements.push((child, bounds));
                }
                child = GetWindow(child, GW_HWNDNEXT);
            }
        }
        Self {
            size,
            placements,
            scale: Scale(SCALE_UNIT),
            font: null_mut(),
        }
    }

    pub fn fit(&mut self, window: HWND, suggested: Option<RECT>, new_dpi: Option<u32>) {
        unsafe {
            let monitor = if let Some(rect) = suggested {
                MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST)
            } else {
                MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST)
            };
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return;
            }
            let dpi = new_dpi.unwrap_or_else(|| GetDpiForWindow(window)).max(96);
            let mut frame = RECT::default();
            AdjustWindowRectExForDpi(
                &mut frame,
                GetWindowLongW(window, GWL_STYLE) as u32,
                0,
                GetWindowLongW(window, GWL_EXSTYLE) as u32,
                dpi,
            );
            let work = info.rcWork;
            let frame_width = frame.right - frame.left;
            let frame_height = frame.bottom - frame.top;
            let available = (
                (work.right - work.left - frame_width).max(1),
                (work.bottom - work.top - frame_height).max(1),
            );
            let scale = Scale::fit(self.size, available, dpi as i32);
            let width = scale.px(self.size.0) + frame_width;
            let height = scale.px(self.size.1) + frame_height;
            let origin = suggested.unwrap_or_else(|| {
                let mut rect = RECT::default();
                GetWindowRect(window, &mut rect);
                rect
            });
            SetWindowPos(
                window,
                null_mut(),
                origin
                    .left
                    .clamp(work.left, (work.right - width).max(work.left)),
                origin
                    .top
                    .clamp(work.top, (work.bottom - height).max(work.top)),
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            if self.scale == scale && !self.font.is_null() {
                return;
            }
            self.scale = scale;
            let font = font_handle(Font::Body, self.px(13).max(1));
            for &(child, bounds) in &self.placements {
                let x = self.px(bounds.left);
                let y = self.px(bounds.top);
                SetWindowPos(
                    child,
                    null_mut(),
                    x,
                    y,
                    self.px(bounds.right) - x,
                    self.px(bounds.bottom) - y,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                if !font.is_null() {
                    SendMessageW(child, WM_SETFONT, font as usize, 0);
                }
            }
            if !font.is_null() {
                if !self.font.is_null() {
                    DeleteObject(self.font);
                }
                self.font = font;
            }
        }
    }

    pub fn px(&self, value: i32) -> i32 {
        self.scale.px(value)
    }

    pub fn map(&self, dc: HDC) -> RECT {
        unsafe {
            SetMapMode(dc, MM_ANISOTROPIC);
            SetWindowExtEx(dc, SCALE_UNIT, SCALE_UNIT, null_mut());
            SetViewportExtEx(dc, self.scale.0, self.scale.0, null_mut());
        }
        box_at(0, 0, self.size.0, self.size.1)
    }
}

impl Drop for NativeLayout {
    fn drop(&mut self) {
        if !self.font.is_null() {
            unsafe { DeleteObject(self.font) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_the_entire_settings_canvas_at_normal_high_and_constrained_scaling() {
        let size = (850, 650);
        assert_eq!(Scale::fit(size, (1080, 720), 96), Scale(1000));
        assert_eq!(Scale::fit(size, (1920, 1080), 144), Scale(1500));
        for (width, height, dpi) in [(1000, 700, 192), (835, 612, 96), (1360, 970, 192)] {
            let scale = Scale::fit(size, (width, height), dpi);
            assert!(scale.px(size.0) <= width);
            assert!(scale.px(size.1) <= height);
            assert!(scale.px(592) < scale.px(606));
        }
    }
}
