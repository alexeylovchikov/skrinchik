//! Taking a screenshot of the screen, per platform.

use image::RgbaImage;

/// A captured screen.
pub struct Capture {
    pub image: RgbaImage,
    /// Set on Windows and macOS, where the system leaves the picking to the program: the user chooses an area,
    /// the whole screen or a window of `image` in the program's own picker. These are the
    /// windows that can be chosen, topmost first.
    pub windows: Option<Vec<Area>>,
    /// The monitors on `image` (on Windows all of them, put together as they stand on the
    /// desktop), and which of them the program's window was on.
    pub monitors: Vec<Area>,
    pub home: usize,
    /// Where the top-left corner of `image` is on the desktop, in physical pixels (in points
    /// on macOS).
    pub origin: (i32, i32),
    /// How many pixels of `image` one unit of the desktop is: 1, but on macOS, which measures
    /// its desktop in points, the scale of the monitor.
    pub scale: f32,
    /// The mouse pointer as it was on the screen, if the system lets the program see it.
    pub pointer: Option<Pointer>,
}

/// The mouse pointer: its picture and where its top-left corner is on the captured image.
pub struct Pointer {
    pub image: RgbaImage,
    pub x: i32,
    pub y: i32,
}

/// A window or a monitor on the captured screen, in pixels of the captured image.
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Capture the screen (or what the system picker returns). `near` is a point in physical
/// screen pixels (in points on macOS): the monitor with that point is the one the picker starts on (on macOS the
/// only one captured). Runs on a worker thread.
pub fn capture_screen(near: Option<(i32, i32)>) -> Result<Capture, String> {
    // For automated checks: pretend to take a screenshot without any system dialog.
    if std::env::var_os("SKRINCHIK_FAKE_CAPTURE").is_some() {
        std::thread::sleep(std::time::Duration::from_millis(800));
        return Ok(Capture::plain(crate::sample::bg_preset(3)));
    }
    imp::capture(near)
}

impl Capture {
    /// A picture with nothing more to choose from.
    fn plain(image: RgbaImage) -> Self {
        let monitors = vec![Area { x: 0, y: 0, w: image.width() as i32, h: image.height() as i32 }];
        Capture { image, windows: None, monitors, home: 0, origin: (0, 0), scale: 1.0, pointer: None }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;

    fn portal() -> Result<PathBuf, String> {
        pollster::block_on(async {
            let req = ashpd::desktop::screenshot::Screenshot::request()
                .interactive(true)
                .modal(true)
                .send()
                .await
                .map_err(|e| e.to_string())?;
            let shot = req.response().map_err(|e| e.to_string())?;
            let uri = shot.uri().to_string();
            let path = uri.strip_prefix("file://").unwrap_or(&uri).to_string();
            Ok(PathBuf::from(percent_decode(&path)))
        })
    }

    fn percent_decode(s: &str) -> String {
        let b = s.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' && i + 2 < b.len() {
                if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
            out.push(b[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    fn cli(tmp: &PathBuf) -> Result<(), String> {
        let t = tmp.to_string_lossy().to_string();
        let tries: Vec<(&str, Vec<String>)> = vec![
            ("gnome-screenshot", vec!["-f".into(), t.clone()]),
            ("spectacle", vec!["-b".into(), "-n".into(), "-f".into(), "-o".into(), t.clone()]),
            ("grim", vec![t.clone()]),
            ("scrot", vec!["-o".into(), t.clone()]),
            ("import", vec!["-window".into(), "root".into(), t.clone()]),
        ];
        for (prog, args) in tries {
            if let Ok(st) = Command::new(prog).args(&args).status() {
                if st.success() && tmp.exists() {
                    return Ok(());
                }
            }
        }
        Err(crate::i18n::tr("no screenshot tool answered").into())
    }

    pub fn capture(_near: Option<(i32, i32)>) -> Result<Capture, String> {
        let path = match portal() {
            Ok(p) => p,
            Err(portal_err) => {
                let tmp = std::env::temp_dir().join(format!("skrinchik-capture-{}.png", std::process::id()));
                let _ = std::fs::remove_file(&tmp);
                cli(&tmp).map_err(|e| crate::i18n::trf("Screen capture failed ({}; {})", &[&portal_err, &e]))?;
                tmp
            }
        };
        let image = image::open(&path).map(|i| i.to_rgba8()).map_err(|e| e.to_string())?;
        Ok(Capture::plain(image))
    }
}

#[cfg(windows)]
mod imp {
    use super::*;

    pub fn capture(near: Option<(i32, i32)>) -> Result<Capture, String> {
        let monitors = xcap::Monitor::all().map_err(|e| e.to_string())?;
        // with no window to go by, the monitor with the mouse pointer
        let near = near.or_else(super::pointer::cursor);
        let at = near.and_then(|(x, y)| xcap::Monitor::from_point(x, y).ok()).and_then(|m| m.id().ok());
        let primary = monitors.iter().position(|m| m.is_primary().unwrap_or(false)).unwrap_or(0);
        let home = monitors.iter().position(|m| at.is_some() && m.id().ok() == at).unwrap_or(primary);
        // every monitor, for the picker to choose from
        let mut shots = Vec::new();
        for m in &monitors {
            let img = m.capture_image().map_err(|e| e.to_string())?;
            let (w, h) = (img.width(), img.height());
            let img = RgbaImage::from_raw(w, h, img.into_raw()).ok_or_else(|| "bad capture".to_string())?;
            shots.push((m.x().unwrap_or(0), m.y().unwrap_or(0), img));
        }
        let ox = shots.iter().map(|s| s.0).min().ok_or("no monitor found")?;
        let oy = shots.iter().map(|s| s.1).min().unwrap_or(0);
        let right = shots.iter().map(|s| s.0 + s.2.width() as i32).max().unwrap_or(0);
        let bottom = shots.iter().map(|s| s.1 + s.2.height() as i32).max().unwrap_or(0);
        let (w, h) = (right - ox, bottom - oy);
        // what no monitor shows (monitors of different sizes) stays black
        let mut image = RgbaImage::from_pixel(w as u32, h as u32, image::Rgba([0, 0, 0, 255]));
        let mut areas = Vec::new();
        for (x, y, img) in &shots {
            image::imageops::replace(&mut image, img, (x - ox) as i64, (y - oy) as i64);
            areas.push(Area { x: x - ox, y: y - oy, w: img.width() as i32, h: img.height() as i32 });
        }
        let windows = Some(windows_on(ox, oy, w, h));
        let pointer = super::pointer::grab().map(|p| Pointer { x: p.x - ox, y: p.y - oy, image: p.image });
        Ok(Capture { image, windows, monitors: areas, home, origin: (ox, oy), scale: 1.0, pointer })
    }

    /// The visible windows on the captured desktop, topmost first, other than the program's own.
    fn windows_on(mx: i32, my: i32, w: i32, h: i32) -> Vec<Area> {
        let own = std::process::id();
        let Ok(all) = xcap::Window::all() else { return Vec::new() };
        all.iter()
            .filter(|win| win.pid().map_or(true, |p| p != own) && !win.is_minimized().unwrap_or(false))
            .filter_map(|win| {
                let (x, y) = (win.x().ok()? - mx, win.y().ok()? - my);
                let (ww, wh) = (win.width().ok()? as i32, win.height().ok()? as i32);
                // clipped to the captured desktop; windows off it are left out
                let (l, t, r, b) = (x.max(0), y.max(0), (x + ww).min(w), (y + wh).min(h));
                (r - l >= 8 && b - t >= 8).then_some(Area { x: l, y: t, w: r - l, h: b - t })
            })
            .collect()
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use objc2_core_foundation::{CFDictionary, CFNumber, CFNumberType, CFString, CGPoint, CGRect};
    use objc2_core_graphics::*;
    use std::ffi::c_void;

    /// Takes the one monitor `near` is on: macOS shows a window on a single monitor at a time,
    /// so the picker could not cover more of them. With no window to go by it is the monitor
    /// with the mouse pointer.
    pub fn capture(near: Option<(i32, i32)>) -> Result<Capture, String> {
        // Without the permission macOS gives a picture of the empty desktop instead of an
        // error. Asked for it, the system shows its own question the first time.
        if !CGPreflightScreenCaptureAccess() && !CGRequestScreenCaptureAccess() {
            return Err(crate::i18n::tr("Allow Skrinchik in System Settings → Privacy & Security → Screen Recording, then start it again").into());
        }
        let monitors = xcap::Monitor::all().map_err(|e| e.to_string())?;
        let at = near.or_else(|| mouse().map(|p| (p.x as i32, p.y as i32)));
        let at = at.and_then(|(x, y)| xcap::Monitor::from_point(x, y).ok()).and_then(|m| m.id().ok());
        let m = monitors
            .iter()
            .find(|m| at.is_some() && m.id().ok() == at)
            .or_else(|| monitors.iter().find(|m| m.is_primary().unwrap_or(false)))
            .or(monitors.first())
            .ok_or("no monitor found")?;
        let img = m.capture_image().map_err(|e| e.to_string())?;
        let (w, h) = (img.width(), img.height());
        let image = RgbaImage::from_raw(w, h, img.into_raw()).ok_or_else(|| "bad capture".to_string())?;
        let origin = (m.x().unwrap_or(0), m.y().unwrap_or(0));
        let points = m.width().map_err(|e| e.to_string())?;
        if w == 0 || h == 0 || points == 0 {
            return Err("bad capture".into());
        }
        let scale = w as f32 / points as f32;
        let windows = Some(windows_on(origin, scale, (w as i32, h as i32)));
        let monitors = vec![Area { x: 0, y: 0, w: w as i32, h: h as i32 }];
        let pointer = objc2::rc::autoreleasepool(|_| pointer(origin, scale));
        Ok(Capture { image, windows, monitors, home: 0, origin, scale, pointer })
    }

    /// Where the mouse pointer is, in points from the top-left corner of the main monitor.
    fn mouse() -> Option<CGPoint> {
        CGEvent::new(None).map(|e| CGEvent::location(Some(&e)))
    }

    /// The mouse pointer, at the size it has on a monitor of this scale.
    #[allow(deprecated)]
    fn pointer(origin: (i32, i32), scale: f32) -> Option<Pointer> {
        let at = mouse()?;
        let cursor = objc2_app_kit::NSCursor::currentSystemCursor()?;
        let picture = cursor.image();
        let (size, hot) = (picture.size(), cursor.hotSpot());
        let image = image::load_from_memory(&picture.TIFFRepresentation()?.to_vec()).ok()?.to_rgba8();
        let px = |v: f64| (v * scale as f64).round() as i32;
        let (w, h) = (px(size.width), px(size.height));
        if !(1..=1024).contains(&w) || !(1..=1024).contains(&h) {
            return None;
        }
        let image = image::imageops::resize(&image, w as u32, h as u32, image::imageops::FilterType::CatmullRom);
        Some(Pointer { image, x: px(at.x - hot.x - origin.0 as f64), y: px(at.y - hot.y - origin.1 as f64) })
    }

    /// The ordinary windows on the captured monitor, topmost first, other than the program's
    /// own. The menu bar, the Dock and what else the system draws lie on layers of their own
    /// and are left out.
    fn windows_on(origin: (i32, i32), scale: f32, size: (i32, i32)) -> Vec<Area> {
        let own = std::process::id() as f64;
        let what = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
        let Some(all) = CGWindowListCopyWindowInfo(what, 0) else { return Vec::new() };
        (0..all.count())
            .filter_map(|i| {
                // the list is made of dictionaries, and lives as long as `all`
                let win = unsafe { (all.value_at_index(i) as *const CFDictionary).as_ref() }?;
                let (layer, alpha, pid) = unsafe { (number(win, kCGWindowLayer)?, number(win, kCGWindowAlpha)?, number(win, kCGWindowOwnerPID)?) };
                if layer != 0.0 || alpha <= 0.0 || pid == own {
                    return None;
                }
                let mut r = CGRect::default();
                let bounds = unsafe { (value(win, kCGWindowBounds) as *const CFDictionary).as_ref() }?;
                if !unsafe { CGRectMakeWithDictionaryRepresentation(Some(bounds), &mut r) } {
                    return None;
                }
                on_image((r.origin.x, r.origin.y, r.size.width, r.size.height), origin, scale, size)
            })
            .collect()
    }

    fn value(d: &CFDictionary, key: &CFString) -> *const c_void {
        unsafe { d.value((key as *const CFString).cast()) }
    }

    fn number(d: &CFDictionary, key: &CFString) -> Option<f64> {
        let n = unsafe { (value(d, key) as *const CFNumber).as_ref() }?;
        let mut v = 0f64;
        unsafe { n.value(CFNumberType::DoubleType, (&mut v as *mut f64).cast()) }.then_some(v)
    }

    /// A window given in points of the desktop (x, y, width, height), in pixels of the picture
    /// and clipped to it; `None` for one that is not on it.
    fn on_image((x, y, w, h): (f64, f64, f64, f64), origin: (i32, i32), scale: f32, size: (i32, i32)) -> Option<Area> {
        let px = |v: f64| (v * scale as f64).round() as i32;
        let (x, y) = (x - origin.0 as f64, y - origin.1 as f64);
        let (l, t) = (px(x).max(0), px(y).max(0));
        let (r, b) = (px(x + w).min(size.0), px(y + h).min(size.1));
        (r - l >= 8 && b - t >= 8).then_some(Area { x: l, y: t, w: r - l, h: b - t })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_window_is_found_on_the_picture_of_a_retina_monitor() {
            let at = |w| on_image(w, (1000, -200), 2.0, (2000, 1200)).map(|a| (a.x, a.y, a.w, a.h));
            assert_eq!(at((1100.0, -150.0, 300.0, 200.0)), Some((200, 100, 600, 400)));
            // partly off the monitor, and on another one
            assert_eq!(at((900.0, -300.0, 300.0, 200.0)), Some((0, 0, 400, 200)));
            assert_eq!(at((0.0, 0.0, 900.0, 600.0)), None);
        }
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod imp {
    use super::*;
    pub fn capture(_near: Option<(i32, i32)>) -> Result<Capture, String> {
        Err(crate::i18n::tr("Screen capture is not supported on this system").into())
    }
}

/// Windows: what the pointer with this handle looks like, in colours that are not multiplied
/// by how much of a pixel they cover, and where its point lies in that picture. For a
/// recording of the screen, which draws the pointer into its pictures itself.
#[cfg(windows)]
pub fn pointer_look(cursor: *mut std::ffi::c_void) -> Option<(RgbaImage, (i32, i32))> {
    pointer::look(cursor)
}

/// Windows: the picture of the mouse pointer, read from the system.
#[cfg(windows)]
mod pointer {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::null_mut;
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    /// Where the mouse pointer is, in physical screen pixels.
    pub fn cursor() -> Option<(i32, i32)> {
        let mut p = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
        (unsafe { GetCursorPos(&mut p) } != 0).then_some((p.x, p.y))
    }

    /// The pointer, with `x` and `y` its top-left corner in physical screen pixels.
    pub fn grab() -> Option<Pointer> {
        unsafe {
            let mut ci: CURSORINFO = std::mem::zeroed();
            ci.cbSize = size_of::<CURSORINFO>() as u32;
            if GetCursorInfo(&mut ci) == 0 || ci.flags & CURSOR_SHOWING == 0 || ci.hCursor.is_null() {
                return None;
            }
            let (image, (hot_x, hot_y)) = look(ci.hCursor)?;
            Some(Pointer { image, x: ci.ptScreenPos.x - hot_x, y: ci.ptScreenPos.y - hot_y })
        }
    }

    /// What this pointer looks like, and where its point lies in the picture of it.
    pub fn look(cursor: HCURSOR) -> Option<(RgbaImage, (i32, i32))> {
        unsafe {
            let mut ii: ICONINFO = std::mem::zeroed();
            if GetIconInfo(cursor, &mut ii) == 0 {
                return None;
            }
            let mut bm: BITMAP = std::mem::zeroed();
            let got = GetObjectW(ii.hbmMask, size_of::<BITMAP>() as i32, &mut bm as *mut BITMAP as *mut c_void);
            // a black-and-white pointer keeps its AND and XOR masks one above the other
            let (w, h) = (bm.bmWidth, if ii.hbmColor.is_null() { bm.bmHeight / 2 } else { bm.bmHeight });
            DeleteObject(ii.hbmMask);
            if !ii.hbmColor.is_null() {
                DeleteObject(ii.hbmColor);
            }
            if got == 0 || w <= 0 || h <= 0 || w > 512 || h > 512 {
                return None;
            }
            // Drawn once on black and once on white: the difference gives the transparency,
            // whatever kind of pointer it is.
            let black = draw(cursor, w, h, 0x00)?;
            let white = draw(cursor, w, h, 0xff)?;
            let mut image = RgbaImage::new(w as u32, h as u32);
            for (i, px) in image.pixels_mut().enumerate() {
                let (b, wh) = (&black[i * 4..i * 4 + 4], &white[i * 4..i * 4 + 4]);
                let diff = (0..3).map(|k| wh[k] as i32 - b[k] as i32).sum::<i32>() / 3;
                *px = if diff < 0 {
                    // an inverting pixel (the text cursor): shown black, as on a light background
                    image::Rgba([0, 0, 0, 255])
                } else {
                    let a = (255 - diff).clamp(0, 255);
                    let c = |k: usize| if a == 0 { 0 } else { (b[k] as i32 * 255 / a).min(255) as u8 };
                    image::Rgba([c(2), c(1), c(0), a as u8])
                };
            }
            Some((image, (ii.xHotspot as i32, ii.yHotspot as i32)))
        }
    }

    /// The pointer drawn on a plain background; its pixels as BGRA.
    unsafe fn draw(cursor: HCURSOR, w: i32, h: i32, bg: u8) -> Option<Vec<u8>> {
        unsafe {
            let screen = GetDC(null_mut());
            let dc = CreateCompatibleDC(screen);
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = w;
            bi.bmiHeader.biHeight = -h;
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            bi.bmiHeader.biCompression = BI_RGB;
            let mut bits: *mut c_void = null_mut();
            let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            let len = (w * h * 4) as usize;
            let mut out = None;
            if !bmp.is_null() && !bits.is_null() {
                let old = SelectObject(dc, bmp);
                std::ptr::write_bytes(bits as *mut u8, bg, len);
                if DrawIconEx(dc, 0, 0, cursor, w, h, 0, null_mut(), DI_NORMAL) != 0 {
                    GdiFlush();
                    out = Some(std::slice::from_raw_parts(bits as *const u8, len).to_vec());
                }
                SelectObject(dc, old);
                DeleteObject(bmp);
            }
            DeleteDC(dc);
            ReleaseDC(null_mut(), screen);
            out
        }
    }
}
