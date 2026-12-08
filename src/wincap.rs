//! Reading the pictures of a screen or a window that is being recorded (Windows).
//!
//! Windows hands the pictures over through Windows.Graphics.Capture, as textures of the
//! graphics card: a thread of its own asks for the newest one as often as a picture may be
//! written, copies it into memory and passes it on. The mouse pointer is left out of the
//! pictures where the system can do that (Windows 10 from version 2004 on): the same thread
//! asks where it is and what it looks like, so that the recording draws it itself and knows
//! where it is in every picture.
//!
//! What is recorded is chosen in the program's own window before the recording starts, from
//! the screens and the windows listed here; the system shows no dialog of its own.

use crate::screen::{Look, OnEnd, OnFrame, Pointer, Raw, What};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use windows::Graphics::Capture::{Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext,
    ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::core::Interface;
use windows_sys::Win32::Foundation::{LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, MONITORINFO};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, EnumWindows, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetCursorInfo, GetWindow, GetWindowLongW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow,
    IsWindowVisible, MONITORINFOF_PRIMARY, WS_EX_TOOLWINDOW,
};

/// A picture is read from the graphics card no sooner than this after the one before it:
/// as often as the recording takes one in (see `record::MIN_GAP`).
const GAP: Duration = Duration::from_millis(900 / crate::record::FPS);
/// How often the thread looks for a new picture and asks where the pointer is.
const TICK: Duration = Duration::from_millis(4);
/// The pictures as they are asked for: four bytes a pixel, blue first.
const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;

/// Whether this Windows can hand over the pictures of a screen (Windows 10 from version
/// 1903 on).
pub fn supported() -> bool {
    GraphicsCaptureSession::IsSupported().unwrap_or(false)
}

// ------------------------------------------------------------ what can be recorded

/// A screen or a window the user can choose to record.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub what: What,
    /// The title of a window; empty for a screen.
    pub title: String,
    /// How large it is, in pixels.
    pub size: [u32; 2],
    /// The screen that has the task bar.
    pub main: bool,
}

/// Its place on the desktop: left, top, right and bottom, in pixels.
type Place = (i32, i32, i32, i32);

fn monitor_place(monitor: isize) -> Option<(Place, bool)> {
    let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<MONITORINFO>() as u32;
    let r = (unsafe { GetMonitorInfoW(monitor as _, &mut info) } != 0).then_some(info.rcMonitor)?;
    Some(((r.left, r.top, r.right, r.bottom), info.dwFlags & MONITORINFOF_PRIMARY != 0))
}

/// The place of a window as it is seen, without the unseen edges it is resized by.
fn window_place(window: isize) -> Option<Place> {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let got = unsafe { DwmGetWindowAttribute(window as _, DWMWA_EXTENDED_FRAME_BOUNDS as u32, &mut r as *mut RECT as *mut _, size_of::<RECT>() as u32) };
    (got >= 0).then_some((r.left, r.top, r.right, r.bottom))
}

fn size_of_place((left, top, right, bottom): Place) -> Option<[u32; 2]> {
    (right > left && bottom > top).then(|| [(right - left) as u32, (bottom - top) as u32])
}

/// The screens, the main one first and the others from left to right.
pub fn screens() -> Vec<Choice> {
    unsafe extern "system" fn each(monitor: windows_sys::Win32::Graphics::Gdi::HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> i32 {
        unsafe { (*(list as *mut Vec<isize>)).push(monitor as isize) };
        1
    }
    let mut handles: Vec<isize> = Vec::new();
    unsafe { EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(each), &mut handles as *mut Vec<isize> as LPARAM) };
    let mut found: Vec<(Place, Choice)> = handles
        .into_iter()
        .filter_map(|h| {
            let (place, main) = monitor_place(h)?;
            Some((place, Choice { what: What::Screen(h), title: String::new(), size: size_of_place(place)?, main }))
        })
        .collect();
    found.sort_by_key(|(place, c)| (!c.main, place.0, place.1));
    found.into_iter().map(|(_, c)| c).collect()
}

/// The windows that can be recorded, those in front first: the ones the task bar shows, but
/// not this program's own and not the minimised ones, of which the system hands over no
/// pictures.
pub fn windows() -> Vec<Choice> {
    unsafe extern "system" fn each(window: windows_sys::Win32::Foundation::HWND, list: LPARAM) -> i32 {
        unsafe { (*(list as *mut Vec<isize>)).push(window as isize) };
        1
    }
    let mut handles: Vec<isize> = Vec::new();
    unsafe { EnumWindows(Some(each), &mut handles as *mut Vec<isize> as LPARAM) };
    handles.into_iter().filter_map(window_choice).collect()
}

fn window_choice(handle: isize) -> Option<Choice> {
    let window = handle as windows_sys::Win32::Foundation::HWND;
    unsafe {
        if IsWindowVisible(window) == 0 || IsIconic(window) != 0 || !GetWindow(window, GW_OWNER).is_null() {
            return None;
        }
        if GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0 {
            return None;
        }
        // a window of another desktop, or of a program that is asleep, is there but not seen
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(window, DWMWA_CLOAKED as u32, &mut cloaked as *mut u32 as *mut _, 4) >= 0 && cloaked != 0 {
            return None;
        }
        let mut process = 0u32;
        GetWindowThreadProcessId(window, &mut process);
        if process == std::process::id() {
            return None;
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(window, class.as_mut_ptr(), class.len() as i32).max(0) as usize;
        // the desktop itself is a window too
        if matches!(String::from_utf16_lossy(&class[..n]).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") {
            return None;
        }
        let len = GetWindowTextLengthW(window);
        if len <= 0 {
            return None;
        }
        let mut text = vec![0u16; len as usize + 1];
        let n = GetWindowTextW(window, text.as_mut_ptr(), text.len() as i32).max(0) as usize;
        let title = String::from_utf16_lossy(&text[..n]).trim().to_string();
        if title.is_empty() {
            return None;
        }
        Some(Choice { what: What::Window(handle), title, size: size_of_place(window_place(handle)?)?, main: false })
    }
}

/// A small picture of what a screen shows now, `width` pixels wide.
pub fn screen_picture(what: What, width: u32) -> Option<image::RgbaImage> {
    let What::Screen(handle) = what else { return None };
    let ((left, top, ..), _) = monitor_place(handle)?;
    // the library that takes screenshots knows the screens by where they are
    let monitor = xcap::Monitor::all().ok()?.into_iter().find(|m| m.x().ok() == Some(left) && m.y().ok() == Some(top))?;
    let shot = monitor.capture_image().ok()?;
    let (w, h) = (shot.width(), shot.height());
    let shot = image::RgbaImage::from_raw(w, h, shot.into_raw())?;
    let high = (h as u64 * width as u64 / w.max(1) as u64).max(1) as u32;
    Some(image::imageops::thumbnail(&shot, width, high))
}

/// The icon of a window, as its program gives it; None for a window that has none.
pub fn icon(what: What) -> Option<image::RgbaImage> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GCLP_HICON, GCLP_HICONSM, GetClassLongPtrW, ICON_BIG, ICON_SMALL, ICON_SMALL2, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_GETICON};
    let What::Window(handle) = what else { return None };
    let window = handle as windows_sys::Win32::Foundation::HWND;
    let mut found = 0usize;
    for kind in [ICON_BIG, ICON_SMALL2, ICON_SMALL] {
        // a program that does not answer is not waited for
        let answered = unsafe { SendMessageTimeoutW(window, WM_GETICON, kind as usize, 0, SMTO_ABORTIFHUNG, 100, &mut found) };
        if answered != 0 && found != 0 {
            break;
        }
        found = 0;
    }
    if found == 0 {
        found = unsafe { GetClassLongPtrW(window, GCLP_HICON) };
    }
    if found == 0 {
        found = unsafe { GetClassLongPtrW(window, GCLP_HICONSM) };
    }
    (found != 0).then(|| crate::capture::pointer_look(found as _)).flatten().map(|(image, _)| image)
}

/// Where what is recorded lies on the desktop now; None when it is gone (the window was
/// closed, the screen taken away).
fn place(what: What) -> Option<Place> {
    match what {
        What::Screen(h) => monitor_place(h).map(|(place, _)| place),
        What::Window(h) => (unsafe { IsWindow(h as _) } != 0).then(|| window_place(h)).flatten(),
    }
}

// ------------------------------------------------------------ the mouse pointer

/// Asks the system where the pointer is and what it looks like. The look of a pointer is
/// made once and kept: the system has a handful of them, and gives the same one again.
#[derive(Default)]
struct PointerReader {
    looks: Vec<(isize, Arc<Look>)>,
}

impl PointerReader {
    /// The pointer on a picture of what lies at `place` on the desktop.
    fn read(&mut self, place: Place) -> Option<Pointer> {
        let mut info: CURSORINFO = unsafe { std::mem::zeroed() };
        info.cbSize = size_of::<CURSORINFO>() as u32;
        if unsafe { GetCursorInfo(&mut info) } == 0 {
            return None;
        }
        let POINT { x, y } = info.ptScreenPos;
        let inside = x >= place.0 && x < place.2 && y >= place.1 && y < place.3;
        let shown = inside && info.flags & CURSOR_SHOWING != 0 && !info.hCursor.is_null();
        let look = if shown { self.look(info.hCursor as isize) } else { Arc::default() };
        Some(Pointer { shown, x: x - place.0, y: y - place.1, look })
    }

    fn look(&mut self, cursor: isize) -> Arc<Look> {
        if let Some((_, look)) = self.looks.iter().find(|(c, _)| *c == cursor) {
            return look.clone();
        }
        // a pointer whose look cannot be read is not drawn, but where it is is still known
        let look = Arc::new(crate::capture::pointer_look(cursor as _).map(|(image, hot)| premultiplied(&image, hot)).unwrap_or_default());
        if self.looks.len() >= 32 {
            self.looks.clear();
        }
        self.looks.push((cursor, look.clone()));
        look
    }
}

/// The look of a pointer from a picture of it whose colours are not yet multiplied by how
/// much of a pixel they cover.
fn premultiplied(image: &image::RgbaImage, hot: (i32, i32)) -> Look {
    let mut rgba = image.as_raw().clone();
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3] as u32;
        for c in &mut px[..3] {
            *c = ((*c as u32 * a + 127) / 255) as u8;
        }
    }
    Look { rgba, width: image.width() as usize, height: image.height() as usize, hot }
}

/// Whether two pointers are the same to the eye: nothing new to tell of.
fn same(a: &Pointer, b: &Pointer) -> bool {
    a.shown == b.shown && (!a.shown || ((a.x, a.y) == (b.x, b.y) && Arc::ptr_eq(&a.look, &b.look)))
}

// ------------------------------------------------------------ the pictures

/// A screen or a window whose pictures are being read. Dropping it ends the reading.
pub struct Capture {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    go: Option<mpsc::Sender<(OnFrame, OnEnd)>>,
    /// The pictures come without the mouse pointer, which is told of beside them.
    pub apart: bool,
}

impl Capture {
    /// Gets ready to read the pictures of `what`. They start to come with `start`.
    pub fn open(what: What) -> Result<Capture, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let (ready, is_ready) = mpsc::channel();
        let (go, gone) = mpsc::channel::<(OnFrame, OnEnd)>();
        let off = stop.clone();
        let thread = std::thread::Builder::new()
            .name("capture".into())
            .spawn(move || {
                let session = match Session::new(what) {
                    Ok(session) => {
                        let _ = ready.send(Ok(session.apart));
                        session
                    }
                    Err(e) => {
                        let _ = ready.send(Err(e));
                        return;
                    }
                };
                // nobody to give the pictures to: the capture was given up
                let Ok((on_frame, on_end)) = gone.recv() else { return };
                session.run(on_frame, on_end, &off);
            })
            .map_err(|e| e.to_string())?;
        let apart = is_ready.recv_timeout(Duration::from_secs(15)).map_err(|_| "the system did not answer".to_string())??;
        Ok(Capture { stop, thread: Some(thread), go: Some(go), apart })
    }

    /// Starts to pass the pictures on. `on_end` is called once if they end by themselves.
    pub fn start(&mut self, on_frame: OnFrame, on_end: OnEnd) {
        if let Some(go) = self.go.take() {
            let _ = go.send((on_frame, on_end));
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.go = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The capture as the system knows it. It lives on the thread that reads the pictures.
struct Session {
    what: What,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    direct: IDirect3DDevice,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    /// The size the pictures are asked for at.
    size: SizeInt32,
    apart: bool,
    /// The texture a picture is copied into to be read, and its size.
    staging: Option<(ID3D11Texture2D, u32, u32)>,
}

fn said(e: windows::core::Error) -> String {
    let text = e.message();
    if text.is_empty() { format!("{:#010x}", e.code().0) } else { text }
}

/// A device of the graphics card to copy the pictures with; drawn by the processor where
/// there is no card to do it.
fn device() -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    let make = |driver: D3D_DRIVER_TYPE| {
        let (mut device, mut context) = (None, None);
        unsafe { D3D11CreateDevice(None, driver, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context)) }.map_err(said)?;
        device.zip(context).ok_or_else(|| "no graphics device".to_string())
    };
    make(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| make(D3D_DRIVER_TYPE_WARP))
}

impl Session {
    fn new(what: What) -> Result<Session, String> {
        // this thread talks to the system's capture by itself; said twice, it does no harm
        let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
        if !supported() {
            return Err("this version of Windows cannot hand over the pictures of a screen".into());
        }
        let (device, context) = device()?;
        let dxgi: IDXGIDevice = device.cast().map_err(said)?;
        let direct: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }.and_then(|d| d.cast()).map_err(said)?;
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().map_err(said)?;
        let item: GraphicsCaptureItem = match what {
            What::Screen(h) => unsafe { interop.CreateForMonitor(HMONITOR(h as _)) },
            What::Window(h) => unsafe { interop.CreateForWindow(HWND(h as _)) },
        }
        .map_err(said)?;
        let size = item.Size().map_err(said)?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&direct, FORMAT, 2, size).map_err(said)?;
        let session = pool.CreateCaptureSession(&item).map_err(said)?;
        // an older Windows draws the pointer into the pictures and cannot be told not to
        let apart = session.SetIsCursorCaptureEnabled(false).is_ok();
        // the yellow frame around what is recorded; Windows 10 always draws it
        let _ = session.SetIsBorderRequired(false);
        session.StartCapture().map_err(said)?;
        Ok(Session { what, device, context, direct, pool, session, size, apart, staging: None })
    }

    /// Passes the pictures on until `stop` is set, or until what is recorded is gone.
    fn run(mut self, mut on_frame: OnFrame, mut on_end: OnEnd, stop: &AtomicBool) {
        let mut pointers = PointerReader::default();
        let mut told: Option<Pointer> = None;
        // the newest picture that has come, until it may be read
        let mut waiting: Option<Direct3D11CaptureFrame> = None;
        let mut read: Option<Instant> = None;
        let why = loop {
            if stop.load(Ordering::Relaxed) {
                break None;
            }
            let Some(place) = place(self.what) else { break None };
            while let Ok(frame) = self.pool.TryGetNextFrame() {
                waiting = Some(frame);
            }
            let pointer = if self.apart { pointers.read(place) } else { None };
            let moved = match (&pointer, &told) {
                (Some(now), Some(before)) => !same(now, before),
                (Some(_), None) => true,
                _ => false,
            };
            if waiting.is_some() && read.is_none_or(|at| at.elapsed() >= GAP) {
                let frame = waiting.take();
                let result = frame.as_ref().map_or(Ok(()), |frame| self.read(frame, &mut |raw| on_frame(Some(raw), pointer.as_ref())));
                if let Err(e) = result {
                    break Some(e);
                }
                read = Some(Instant::now());
                told = pointer;
            } else if moved {
                on_frame(None, pointer.as_ref());
                told = pointer;
            }
            std::thread::sleep(TICK);
        };
        let _ = self.session.Close();
        let _ = self.pool.Close();
        if !stop.load(Ordering::Relaxed) {
            on_end(why);
        }
    }

    /// Copies a picture from the graphics card into memory and gives it to `give`.
    fn read(&mut self, frame: &Direct3D11CaptureFrame, give: &mut dyn FnMut(&Raw)) -> Result<(), String> {
        let content = frame.ContentSize().map_err(said)?;
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface().and_then(|s| s.cast()).map_err(said)?;
        let texture: ID3D11Texture2D = unsafe { access.GetInterface() }.map_err(said)?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut desc) };
        if !self.staging.as_ref().is_some_and(|(_, w, h)| (*w, *h) == (desc.Width, desc.Height)) {
            let like = D3D11_TEXTURE2D_DESC {
                Width: desc.Width,
                Height: desc.Height,
                MipLevels: 1,
                ArraySize: 1,
                Format: desc.Format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut made = None;
            unsafe { self.device.CreateTexture2D(&like, None, Some(&mut made)) }.map_err(said)?;
            self.staging = made.map(|t| (t, desc.Width, desc.Height));
        }
        let Some((staging, ..)) = &self.staging else { return Err("no memory for the picture".into()) };
        // a window that got smaller fills only a corner of its pictures until they are asked
        // for at its new size
        let (width, height) = ((content.Width.max(0) as u32).min(desc.Width) as usize, (content.Height.max(0) as u32).min(desc.Height) as usize);
        if width >= 2 && height >= 2 {
            unsafe {
                self.context.CopyResource(staging, &texture);
                let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                self.context.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut map)).map_err(said)?;
                let stride = map.RowPitch as usize;
                if !map.pData.is_null() && stride >= width * 4 {
                    let data = std::slice::from_raw_parts(map.pData as *const u8, stride * (height - 1) + width * 4);
                    give(&Raw { data, width, height, stride, bgr: true });
                }
                self.context.Unmap(staging, 0);
            }
        }
        // the window has another size now: its pictures are asked for at that size from here on
        if (content.Width, content.Height) != (self.size.Width, self.size.Height) && content.Width > 0 && content.Height > 0 {
            self.size = content;
            self.pool.Recreate(&self.direct, FORMAT, 2, content).map_err(said)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Saves a small picture of every screen of this computer and the icon of every window
    /// there is to record into the folder `SKRINCHIK_TEST_OUT`, to be looked at:
    /// `cargo test wincap -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn the_screens_and_windows_of_this_computer_have_looks() {
        let Ok(out) = std::env::var("SKRINCHIK_TEST_OUT") else { return };
        let out = std::path::PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        for (n, screen) in screens().iter().enumerate() {
            let picture = screen_picture(screen.what, 480);
            println!("screen {}: {:?} {}", n + 1, screen.size, picture.as_ref().map_or("no picture".into(), |p| format!("{}x{}", p.width(), p.height())));
            if let Some(p) = picture {
                p.save(out.join(format!("screen-{}.png", n + 1))).unwrap();
            }
        }
        for (n, window) in windows().iter().enumerate() {
            let look = icon(window.what);
            println!("window {n}: {} {}", window.title.chars().take(40).collect::<String>(), look.as_ref().map_or("no icon".into(), |p| format!("{}x{}", p.width(), p.height())));
            if let Some(p) = look {
                p.save(out.join(format!("window-{n}.png"))).unwrap();
            }
        }
    }

    #[test]
    fn the_colours_of_a_pointer_are_multiplied_by_how_much_they_cover() {
        let image = image::RgbaImage::from_raw(3, 1, vec![255, 100, 0, 255, 255, 100, 0, 128, 255, 100, 0, 0]).unwrap();
        let look = premultiplied(&image, (1, 0));
        assert_eq!(look.rgba, [255, 100, 0, 255, 128, 50, 0, 128, 0, 0, 0, 0]);
        assert_eq!((look.width, look.height, look.hot), (3, 1, (1, 0)));
    }

    #[test]
    fn a_pointer_that_stays_where_it_is_is_not_told_of_again() {
        let look = Arc::new(Look::default());
        let at = |x, shown| Pointer { shown, x, y: 5, look: look.clone() };
        assert!(same(&at(3, true), &at(3, true)));
        assert!(!same(&at(3, true), &at(4, true)));
        assert!(!same(&at(3, true), &at(3, false)));
        // away from the picture it is nowhere, wherever it is
        assert!(same(&at(3, false), &at(9, false)));
        // another look in the same place
        assert!(!same(&at(3, true), &Pointer { shown: true, x: 3, y: 5, look: Arc::new(Look::default()) }));
    }

    #[test]
    fn there_is_a_main_screen_and_it_comes_first() {
        let screens = screens();
        // a machine that runs the tests without a desktop has none
        if let Some(first) = screens.first() {
            assert!(first.main && first.size[0] > 0 && first.size[1] > 0 && first.title.is_empty());
            assert_eq!(screens.iter().filter(|s| s.main).count(), 1);
        }
        // none of the windows is this program's own, and each has a name
        assert!(windows().iter().all(|w| !w.title.is_empty() && matches!(w.what, What::Window(_))));
    }

    /// Reads pictures of the main screen for a second, as a recording would:
    /// `cargo test wincap -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn pictures_of_the_main_screen_come() {
        let screen = screens().into_iter().next().expect("a screen");
        let mut capture = Capture::open(screen.what).unwrap();
        let (tx, rx) = mpsc::channel();
        let ended = tx.clone();
        capture.start(
            Box::new(move |raw, pointer| {
                let _ = tx.send((raw.map(|r| (r.width, r.height, r.stride, r.data.len())), pointer.map(|p| (p.shown, p.x, p.y, p.look.width))));
            }),
            Box::new(move |why| {
                let _ = ended.send((None, why.map(|_| (false, -1, -1, 0))));
            }),
        );
        let until = Instant::now() + Duration::from_secs(1);
        let mut pictures = 0;
        while let Ok((raw, pointer)) = rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
            if let Some((w, h, stride, len)) = raw {
                assert_eq!([w as u32, h as u32], screen.size);
                assert!(stride >= w * 4 && len >= stride * (h - 1) + w * 4);
                pictures += 1;
            }
            if pictures == 1 {
                println!("{raw:?}, the pointer apart: {}, {pointer:?}", capture.apart);
            }
        }
        drop(capture);
        println!("{pictures} pictures in a second");
        assert!(pictures >= 1);
    }
}
