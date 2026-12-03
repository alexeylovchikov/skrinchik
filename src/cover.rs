//! Windows: puts the program's window over the whole desktop, all the monitors, while the
//! screen picker is shown, and back where it was afterwards.
//!
//! The window library can only make a window full-screen on one monitor, so the window is
//! placed with the system's own calls, in physical pixels. When the window comes onto a
//! monitor with another scale, the window library resizes it to that scale; `keep` puts it
//! back over the desktop.

#[cfg(windows)]
mod imp {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    /// Where the window was before it covered the desktop.
    pub struct Saved {
        hwnd: HWND,
        placement: WINDOWPLACEMENT,
        maximized: bool,
    }

    fn hwnd(frame: &eframe::Frame) -> Option<HWND> {
        match frame.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get() as HWND),
            _ => None,
        }
    }

    /// `rect` is x, y, width and height in physical pixels.
    pub fn cover(frame: &eframe::Frame, rect: (i32, i32, i32, i32)) -> Option<Saved> {
        let hwnd = hwnd(frame)?;
        unsafe {
            let mut placement: WINDOWPLACEMENT = std::mem::zeroed();
            placement.length = size_of::<WINDOWPLACEMENT>() as u32;
            if GetWindowPlacement(hwnd, &mut placement) == 0 {
                return None;
            }
            let maximized = IsZoomed(hwnd) != 0;
            if maximized {
                ShowWindow(hwnd, SW_SHOWNORMAL);
            }
            place(hwnd, rect);
            SetForegroundWindow(hwnd);
            Some(Saved { hwnd, placement, maximized })
        }
    }

    /// Called every frame while the picker is shown: puts the window back over the desktop if
    /// something has moved or resized it.
    pub fn keep(saved: &Saved, rect: (i32, i32, i32, i32)) {
        unsafe {
            let mut r: RECT = std::mem::zeroed();
            if GetWindowRect(saved.hwnd, &mut r) != 0 && (r.left, r.top, r.right - r.left, r.bottom - r.top) != rect {
                place(saved.hwnd, rect);
            }
        }
    }

    pub fn restore(saved: Saved) {
        unsafe {
            SetWindowPos(saved.hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            let mut placement = saved.placement;
            placement.showCmd = if saved.maximized { SW_SHOWMAXIMIZED as u32 } else { SW_SHOWNORMAL as u32 };
            SetWindowPlacement(saved.hwnd, &placement);
        }
    }

    unsafe fn place(hwnd: HWND, (x, y, w, h): (i32, i32, i32, i32)) {
        unsafe {
            SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_SHOWWINDOW);
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub struct Saved;

    pub fn cover(_frame: &eframe::Frame, _rect: (i32, i32, i32, i32)) -> Option<Saved> {
        None
    }

    pub fn keep(_saved: &Saved, _rect: (i32, i32, i32, i32)) {}

    pub fn restore(_saved: Saved) {}
}

pub use imp::*;
