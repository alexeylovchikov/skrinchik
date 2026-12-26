//! Reading the pictures of a screen or a window that is being recorded (macOS).
//!
//! macOS hands the pictures over through ScreenCaptureKit, on a queue of its own, whenever
//! what is recorded has changed. The mouse pointer is left out of them: a thread asks where
//! it is and what it looks like, so that the recording draws it itself and knows where it is
//! in every picture. Where the system does not say what the pointer looks like, it draws the
//! pointer into the pictures.
//!
//! What is recorded is chosen in the program's own window before the recording starts, from
//! the screens and the windows listed here. The user can also end the recording from the menu
//! bar, where the system shows that the screen is being read.

use crate::screen::{Look, OnEnd, OnFrame, Pointer, Raw, What};
use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_app_kit::{NSCursor, NSImage, NSRunningApplication};
use objc2_core_foundation::{CFDictionary, CFNumber, CFNumberType, CFString, CGPoint, CGRect};
use objc2_core_graphics::*;
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::*;
use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol};
use objc2_screen_capture_kit::*;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

/// How often the pointer is asked for.
const TICK: Duration = Duration::from_millis(8);
/// How often it is asked what the pointer looks like, which takes longer than where it is.
const LOOK: Duration = Duration::from_millis(50);
/// How long the system is waited for.
const ANSWER: Duration = Duration::from_secs(10);

/// What there is to say when the user has not let the program read the screen; the system
/// asks its own question the first time.
pub fn refused() -> Option<String> {
    let allowed = CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess();
    (!allowed).then(|| crate::i18n::tr("Allow Skrinchik in System Settings → Privacy & Security → Screen Recording, then start it again").into())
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
    /// The screen that has the menu bar.
    pub main: bool,
}

/// A screen: its number, its place on the desktop in points, pixels to a point, and whether
/// it is the main one.
struct Screen {
    id: u32,
    place: CGRect,
    scale: f64,
    main: bool,
}

fn all_screens() -> Vec<Screen> {
    let one = |m: xcap::Monitor| {
        let (x, y, w, h) = (m.x().ok()?, m.y().ok()?, m.width().ok()?, m.height().ok()?);
        let place = CGRect::new(CGPoint::new(x as f64, y as f64), objc2_core_foundation::CGSize::new(w as f64, h as f64));
        Some(Screen { id: m.id().ok()?, place, scale: (m.scale_factor().ok()? as f64).max(1.0), main: m.is_primary().unwrap_or(false) })
    };
    xcap::Monitor::all().unwrap_or_default().into_iter().filter_map(one).collect()
}

fn pixels(place: &CGRect, scale: f64) -> [u32; 2] {
    [(place.size.width * scale).round().max(0.0) as u32, (place.size.height * scale).round().max(0.0) as u32]
}

fn holds(place: &CGRect, x: f64, y: f64) -> bool {
    x >= place.origin.x && y >= place.origin.y && x < place.origin.x + place.size.width && y < place.origin.y + place.size.height
}

/// Pixels to a point where the middle of `place` is.
fn scale_at(screens: &[Screen], place: &CGRect) -> f64 {
    let (x, y) = (place.origin.x + place.size.width / 2.0, place.origin.y + place.size.height / 2.0);
    screens.iter().find(|s| holds(&s.place, x, y)).or(screens.iter().find(|s| s.main)).map_or(1.0, |s| s.scale)
}

/// The screens, the main one first and the others from left to right.
pub fn screens() -> Vec<Choice> {
    let mut all = all_screens();
    all.sort_by(|a, b| b.main.cmp(&a.main).then(a.place.origin.x.total_cmp(&b.place.origin.x)));
    all.iter().map(|s| Choice { what: What::Screen(s.id as isize), title: String::new(), size: pixels(&s.place, s.scale), main: s.main }).collect()
}

fn value(d: &CFDictionary, key: &CFString) -> *const c_void {
    unsafe { d.value((key as *const CFString).cast()) }
}

fn number(d: &CFDictionary, key: &CFString) -> Option<f64> {
    let n = unsafe { (value(d, key) as *const CFNumber).as_ref() }?;
    let mut v = 0f64;
    unsafe { n.value(CFNumberType::DoubleType, (&mut v as *mut f64).cast()) }.then_some(v)
}

fn text(d: &CFDictionary, key: &CFString) -> String {
    unsafe { (value(d, key) as *const CFString).as_ref() }.map(|s| s.to_string().trim().to_string()).unwrap_or_default()
}

fn rect(d: &CFDictionary, key: &CFString) -> Option<CGRect> {
    let bounds = unsafe { (value(d, key) as *const CFDictionary).as_ref() }?;
    let mut r = CGRect::default();
    unsafe { CGRectMakeWithDictionaryRepresentation(Some(bounds), &mut r) }.then_some(r)
}

/// Calls `each` with what the system says of every window of this list, those in front first.
fn each_window<T>(which: CGWindowListOption, window: u32, mut each: impl FnMut(&CFDictionary) -> Option<T>) -> Vec<T> {
    let Some(all) = CGWindowListCopyWindowInfo(which, window) else { return Vec::new() };
    // the list is made of dictionaries, and lives as long as `all`
    (0..all.count()).filter_map(|i| unsafe { (all.value_at_index(i) as *const CFDictionary).as_ref() }.and_then(&mut each)).collect()
}

/// The windows that can be recorded, those in front first: the ordinary ones that are on a
/// screen now, but not this program's own.
pub fn windows() -> Vec<Choice> {
    let (own, screens) = (std::process::id() as f64, all_screens());
    each_window(CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements, 0, |w| unsafe {
        if number(w, kCGWindowLayer)? != 0.0 || number(w, kCGWindowAlpha)? <= 0.0 || number(w, kCGWindowOwnerPID)? == own {
            return None;
        }
        let place = rect(w, kCGWindowBounds)?;
        // some programs keep windows of a few points that nobody sees
        if place.size.width < 40.0 || place.size.height < 40.0 {
            return None;
        }
        let title = window_title(&text(w, kCGWindowName), &text(w, kCGWindowOwnerName))?;
        Some(Choice { what: What::Window(number(w, kCGWindowNumber)? as isize), title, size: pixels(&place, scale_at(&screens, &place)), main: false })
    })
}

/// A window as the user knows it: its title and its program, whose name titles on macOS
/// leave out.
fn window_title(title: &str, program: &str) -> Option<String> {
    match (title.is_empty(), program.is_empty()) {
        (true, true) => None,
        (true, false) => Some(program.into()),
        (false, true) => Some(title.into()),
        _ if title.contains(program) => Some(title.into()),
        _ => Some(format!("{title} - {program}")),
    }
}

/// A small picture of what a screen shows now, `width` pixels wide.
pub fn screen_picture(what: What, width: u32) -> Option<image::RgbaImage> {
    let What::Screen(id) = what else { return None };
    let monitor = xcap::Monitor::all().ok()?.into_iter().find(|m| m.id().ok() == Some(id as u32))?;
    let shot = monitor.capture_image().ok()?;
    let (w, h) = (shot.width(), shot.height());
    let shot = image::RgbaImage::from_raw(w, h, shot.into_raw())?;
    let high = (h as u64 * width as u64 / w.max(1) as u64).max(1) as u32;
    Some(image::imageops::thumbnail(&shot, width, high))
}

/// The icon of the program a window belongs to.
pub fn icon(what: What) -> Option<image::RgbaImage> {
    let What::Window(id) = what else { return None };
    let pid = each_window(CGWindowListOption::OptionIncludingWindow, id as u32, |w| number(w, unsafe { kCGWindowOwnerPID })).first().copied()?;
    let mut rgba = autoreleasepool(|_| {
        let icon = NSRunningApplication::runningApplicationWithProcessIdentifier(pid as i32)?.icon()?;
        drawn(&icon, 64, 64)
    })?;
    for p in rgba.chunks_exact_mut(4).filter(|p| p[3] > 0) {
        let a = p[3] as u32;
        p[..3].iter_mut().for_each(|c| *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8);
    }
    image::RgbaImage::from_raw(64, 64, rgba)
}

/// A picture of the system drawn `w` by `h` pixels large: red, green and blue, each already
/// multiplied by the fourth byte, how much of the pixel is covered.
fn drawn(image: &NSImage, w: usize, h: usize) -> Option<Vec<u8>> {
    let mut rgba = vec![0u8; w * h * 4];
    let mut whole = CGRect::new(CGPoint::new(0.0, 0.0), objc2_core_foundation::CGSize::new(w as f64, h as f64));
    unsafe {
        // the picture nearest to this size, of those the image holds
        let picture = image.CGImageForProposedRect_context_hints(&mut whole, None, None)?;
        let space = CGColorSpace::with_name(Some(kCGColorSpaceSRGB))?;
        let context = CGBitmapContextCreate(rgba.as_mut_ptr().cast(), w, h, 8, w * 4, Some(&space), CGImageAlphaInfo::PremultipliedLast.0)?;
        CGContext::draw_image(Some(&context), CGRect::new(CGPoint::new(0.0, 0.0), objc2_core_foundation::CGSize::new(w as f64, h as f64)), Some(&picture));
    }
    Some(rgba)
}

/// Where what is recorded lies on the desktop now, in points; None when it is gone.
fn place(what: What) -> Option<CGRect> {
    match what {
        What::Screen(id) => all_screens().into_iter().find(|s| s.id == id as u32).map(|s| s.place),
        What::Window(id) => each_window(CGWindowListOption::OptionIncludingWindow, id as u32, |w| rect(w, unsafe { kCGWindowBounds })).first().copied(),
    }
}

// ------------------------------------------------------------ the mouse pointer

/// Where on the pictures what is recorded lies, in pixels: a window that has changed its
/// size is fitted into pictures of the size it had.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shown {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// The point of the desktop `at` on a picture that shows what lies at `place`.
fn on_picture(at: CGPoint, place: &CGRect, shown: &Shown) -> (i32, i32) {
    let along = |v: f64, from: f64, size: f64, to: f64, long: f64| (to + (v - from) / size.max(1.0) * long).floor() as i32;
    (along(at.x, place.origin.x, place.size.width, shown.x, shown.w), along(at.y, place.origin.y, place.size.height, shown.y, shown.h))
}

/// What the pointer looks like now, `scale` pixels to a point.
#[allow(deprecated)]
fn look(scale: f64) -> Option<Look> {
    autoreleasepool(|_| {
        let cursor = NSCursor::currentSystemCursor()?;
        let (image, hot) = (cursor.image(), cursor.hotSpot());
        let size = image.size();
        let px = |v: f64| (v * scale).round() as i32;
        let (w, h) = (px(size.width), px(size.height));
        if !(1..=512).contains(&w) || !(1..=512).contains(&h) {
            return None;
        }
        let rgba = drawn(&image, w as usize, h as usize)?;
        Some(Look { rgba, width: w as usize, height: h as usize, hot: (px(hot.x), px(hot.y)) })
    })
}

/// Whether two pointers are the same to the eye: nothing new to tell of.
fn same(a: &Pointer, b: &Pointer) -> bool {
    a.shown == b.shown && (!a.shown || ((a.x, a.y) == (b.x, b.y) && Arc::ptr_eq(&a.look, &b.look)))
}

// ------------------------------------------------------------ the pictures

/// What the queue of the pictures and the thread of the pointer share.
struct Shared {
    calls: Mutex<(Option<OnFrame>, Option<OnEnd>)>,
    pointer: Mutex<Option<Pointer>>,
    shown: Mutex<Shown>,
    stop: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    fn frame(&self, raw: Option<&Raw>, pointer: Option<&Pointer>) {
        if let Some(on_frame) = &mut lock(&self.calls).0 {
            on_frame(raw, pointer);
        }
    }

    fn end(&self, why: Option<String>) {
        let mut calls = lock(&self.calls);
        calls.0 = None;
        if let Some(mut on_end) = calls.1.take() {
            on_end(why);
        }
    }

    fn picture(&self, sample: &CMSampleBuffer) {
        // a screen that stays the same sends word of it without a picture
        let Some(buffer) = (unsafe { sample.image_buffer() }) else { return };
        if unsafe { CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags::ReadOnly) } != 0 {
            return;
        }
        let (width, height, stride) = (CVPixelBufferGetWidth(&buffer), CVPixelBufferGetHeight(&buffer), CVPixelBufferGetBytesPerRow(&buffer));
        let base = CVPixelBufferGetBaseAddress(&buffer) as *const u8;
        if !base.is_null() && width > 0 && height > 0 && stride >= width * 4 && CVPixelBufferGetPixelFormatType(&buffer) == kCVPixelFormatType_32BGRA {
            if let Some(shown) = shown_in(sample, width as f64, height as f64) {
                *lock(&self.shown) = shown;
            }
            // the memory is the system's own, and stays as it is while it is locked
            let data = unsafe { std::slice::from_raw_parts(base, stride * height) };
            let pointer = lock(&self.pointer).clone();
            self.frame(Some(&Raw { data, width, height, stride, bgr: true }), pointer.as_ref());
        }
        unsafe { CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags::ReadOnly) };
    }

    /// Tells of the pointer whenever it moves or changes its look, until the reading ends.
    fn follow_pointer(&self, what: What, scale: f64, first: Look) {
        let (mut look_now, mut looked) = (Arc::new(first), Instant::now());
        let mut lies = place(what);
        while !self.stop.load(Ordering::Relaxed) {
            std::thread::sleep(TICK);
            // a window may be moved; a screen stays where it is
            if matches!(what, What::Window(_)) {
                lies = place(what);
            }
            let Some(at) = CGEvent::new(None).map(|e| CGEvent::location(Some(&e))) else { continue };
            if looked.elapsed() >= LOOK {
                looked = Instant::now();
                if let Some(new) = look(scale).filter(|new| *new != *look_now) {
                    look_now = Arc::new(new);
                }
            }
            let now = match &lies {
                Some(lies) => {
                    let (x, y) = on_picture(at, lies, &lock(&self.shown).clone());
                    Pointer { shown: holds(lies, at.x, at.y), x, y, look: look_now.clone() }
                }
                None => Pointer::default(),
            };
            if lock(&self.pointer).as_ref().is_some_and(|old| same(old, &now)) {
                continue;
            }
            *lock(&self.pointer) = Some(now.clone());
            self.frame(None, Some(&now));
        }
    }
}

/// Where on a picture of `width` by `height` pixels the system has put what is recorded, as
/// it says beside the picture.
fn shown_in(sample: &CMSampleBuffer, width: f64, height: f64) -> Option<Shown> {
    let about = unsafe { sample.sample_attachments_array(false) }?;
    let about = unsafe { (about.count() > 0).then(|| about.value_at_index(0) as *const CFDictionary)?.as_ref() }?;
    // the names are strings of Foundation, which are those of Core Foundation as well
    let name = |n: &'static SCStreamFrameInfo| unsafe { &*(n as *const SCStreamFrameInfo as *const CFString) };
    let (r, scale) = unsafe { (rect(about, name(SCStreamFrameInfoContentRect))?, number(about, name(SCStreamFrameInfoScaleFactor))?) };
    fitting(Shown { x: r.origin.x * scale, y: r.origin.y * scale, w: r.size.width * scale, h: r.size.height * scale }, width, height)
}

/// `shown`, if it lies on a picture of this size.
fn fitting(shown: Shown, width: f64, height: f64) -> Option<Shown> {
    let fits = shown.w >= 1.0 && shown.h >= 1.0 && shown.x >= -2.0 && shown.y >= -2.0 && shown.x + shown.w <= width + 2.0 && shown.y + shown.h <= height + 2.0;
    fits.then_some(shown)
}

define_class!(
    // what ScreenCaptureKit hands the pictures to
    #[unsafe(super(NSObject))]
    #[ivars = Arc<Shared>]
    struct Output;

    unsafe impl NSObjectProtocol for Output {}

    unsafe impl SCStreamOutput for Output {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn output(&self, _stream: &SCStream, sample: &CMSampleBuffer, kind: SCStreamOutputType) {
            if kind == SCStreamOutputType::Screen {
                self.ivars().picture(sample);
            }
        }
    }

    unsafe impl SCStreamDelegate for Output {
        #[unsafe(method(stream:didStopWithError:))]
        fn stopped(&self, _stream: &SCStream, error: &NSError) {
            // the user ended it from the menu bar: nothing went wrong
            let by_user = error.code() == SCStreamErrorCode::UserStopped.0;
            self.ivars().end((!by_user).then(|| error.localizedDescription().to_string()));
        }
    }
);

/// What can be read now, as ScreenCaptureKit lists it.
pub fn shareable() -> Result<Retained<SCShareableContent>, String> {
    /// Handed from the system's queue to the thread that waits for it, and used only there.
    struct Handed(Result<Retained<SCShareableContent>, String>);
    unsafe impl Send for Handed {}
    let (tx, rx) = mpsc::sync_channel(1);
    let answer = RcBlock::new(move |content: *mut SCShareableContent, error: *mut NSError| {
        let content = unsafe { Retained::retain(content) }.ok_or_else(|| said(error).unwrap_or_else(|| "the system gave no list of screens".into()));
        let _ = tx.try_send(Handed(content));
    });
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&answer) };
    let handed: Handed = rx.recv_timeout(ANSWER).map_err(|_| "the system did not answer".to_string())?;
    handed.0
}

fn said(error: *mut NSError) -> Option<String> {
    unsafe { error.as_ref() }.map(|e| e.localizedDescription().to_string())
}

/// Ends a stream and waits until the system has ended it.
pub fn stop(stream: &SCStream) {
    let (tx, rx) = mpsc::sync_channel(1);
    let done = RcBlock::new(move |_: *mut NSError| {
        let _ = tx.try_send(());
    });
    unsafe { stream.stopCaptureWithCompletionHandler(Some(&done)) };
    let _ = rx.recv_timeout(Duration::from_secs(3));
}

/// A screen or a window whose pictures are being read. Dropping it ends the reading.
pub struct Capture {
    what: What,
    scale: f64,
    look: Option<Look>,
    shared: Arc<Shared>,
    stream: Retained<SCStream>,
    // the stream does not keep the one it tells of its end
    _output: Retained<Output>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// The pictures come without the mouse pointer, which is told of beside them.
    pub apart: bool,
}

impl Capture {
    /// Gets ready to read the pictures of `what`. They start to come with `start`.
    pub fn open(what: What) -> Result<Capture, String> {
        if let Some(why) = refused() {
            return Err(why);
        }
        let gone = || "it is not there any more".to_string();
        let lies = place(what).ok_or_else(gone)?;
        let scale = scale_at(&all_screens(), &lies);
        let [width, height] = pixels(&lies, scale);
        if width < 2 || height < 2 {
            return Err(gone());
        }
        let content = shareable()?;
        let filter = unsafe {
            match what {
                What::Screen(id) => {
                    let screen = content.displays().iter().find(|d| d.displayID() == id as u32).ok_or_else(gone)?;
                    // the program's own window is in none of the pictures, also when it is
                    // opened again for its Stop button
                    let own: Vec<_> = content.applications().iter().filter(|a| a.processID() == std::process::id() as i32).collect();
                    SCContentFilter::initWithDisplay_excludingApplications_exceptingWindows(SCContentFilter::alloc(), &screen, &NSArray::from_retained_slice(&own), &NSArray::new())
                }
                What::Window(id) => {
                    let window = content.windows().iter().find(|w| w.windowID() == id as u32).ok_or_else(gone)?;
                    SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &window)
                }
            }
        };
        let look = look(scale);
        let apart = look.is_some();
        let shared = Arc::new(Shared {
            calls: Mutex::new((None, None)),
            pointer: Mutex::new(None),
            shown: Mutex::new(Shown { x: 0.0, y: 0.0, w: width as f64, h: height as f64 }),
            stop: AtomicBool::new(false),
        });
        let output = Output::alloc().set_ivars(shared.clone());
        let output: Retained<Output> = unsafe { msg_send![super(output), init] };
        let stream = unsafe {
            let how = SCStreamConfiguration::new();
            how.setWidth(width as usize);
            how.setHeight(height as usize);
            how.setPixelFormat(kCVPixelFormatType_32BGRA);
            how.setColorSpaceName(kCGColorSpaceSRGB);
            how.setScalesToFit(true);
            how.setShowsCursor(!apart);
            how.setQueueDepth(5);
            how.setMinimumFrameInterval(CMTime::new(1, crate::record::FPS as i32));
            let stream = SCStream::initWithFilter_configuration_delegate(SCStream::alloc(), &filter, &how, Some(ProtocolObject::from_ref(&*output)));
            let queue = DispatchQueue::new("skrinchik.pictures", None);
            stream.addStreamOutput_type_sampleHandlerQueue_error(ProtocolObject::from_ref(&*output), SCStreamOutputType::Screen, Some(&queue)).map_err(|e| e.localizedDescription().to_string())?;
            stream
        };
        Ok(Capture { what, scale, look, shared, stream, _output: output, thread: None, apart })
    }

    /// Starts to pass the pictures on. `on_end` is called once if they end by themselves.
    pub fn start(&mut self, on_frame: OnFrame, on_end: OnEnd) {
        *lock(&self.shared.calls) = (Some(on_frame), Some(on_end));
        if let Some(first) = self.look.take() {
            let (shared, what, scale) = (self.shared.clone(), self.what, self.scale);
            self.thread = std::thread::Builder::new().name("pointer".into()).spawn(move || shared.follow_pointer(what, scale, first)).ok();
        }
        let shared = self.shared.clone();
        let started = RcBlock::new(move |error: *mut NSError| {
            if let Some(why) = said(error) {
                shared.end(Some(why));
            }
        });
        unsafe { self.stream.startCaptureWithCompletionHandler(Some(&started)) };
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        *lock(&self.shared.calls) = (None, None);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        stop(&self.stream);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_core_foundation::CGSize;

    fn area(x: f64, y: f64, w: f64, h: f64) -> CGRect {
        CGRect::new(CGPoint::new(x, y), CGSize::new(w, h))
    }

    #[test]
    fn the_pointer_is_found_on_the_picture_of_a_window() {
        let window = area(100.0, -200.0, 400.0, 300.0);
        // a Retina screen: two pixels to a point
        let whole = Shown { x: 0.0, y: 0.0, w: 800.0, h: 600.0 };
        assert_eq!(on_picture(CGPoint::new(100.0, -200.0), &window, &whole), (0, 0));
        assert_eq!(on_picture(CGPoint::new(300.0, -50.0), &window, &whole), (400, 300));
        // the window has grown to twice its size, and is fitted into the same pictures
        let grown = area(100.0, -200.0, 800.0, 600.0);
        assert_eq!(on_picture(CGPoint::new(500.0, 100.0), &grown, &whole), (400, 300));
        // it has become wider only: there is an empty strip above it
        let low = Shown { x: 0.0, y: 150.0, w: 800.0, h: 300.0 };
        assert_eq!(on_picture(CGPoint::new(500.0, -50.0), &area(100.0, -200.0, 800.0, 300.0), &low), (400, 300));
    }

    #[test]
    fn a_place_outside_the_picture_is_not_believed() {
        assert!(fitting(Shown { x: 0.0, y: 0.0, w: 800.0, h: 600.0 }, 800.0, 600.0).is_some());
        assert!(fitting(Shown { x: 0.0, y: 0.0, w: 1600.0, h: 1200.0 }, 800.0, 600.0).is_none());
        assert!(fitting(Shown { x: 0.0, y: 0.0, w: 0.0, h: 0.0 }, 800.0, 600.0).is_none());
    }

    #[test]
    fn a_window_is_named_by_its_title_and_its_program() {
        assert_eq!(window_title("Report", "Numbers").as_deref(), Some("Report - Numbers"));
        assert_eq!(window_title("", "Notes").as_deref(), Some("Notes"));
        assert_eq!(window_title("Notes", "Notes").as_deref(), Some("Notes"));
        assert_eq!(window_title("", ""), None);
    }

    /// The screens, the windows and the pointer of this computer: `cargo test maccap --
    /// --ignored --nocapture`.
    #[test]
    #[ignore]
    fn what_can_be_recorded_on_this_computer_is_listed() {
        for c in screens().iter().chain(&windows()) {
            println!("{c:?}, icon: {:?}", icon(c.what).map(|i| i.dimensions()));
        }
        if let (Some(to), Some(i)) = (std::env::var_os("SKRINCHIK_TEST_OUT"), windows().iter().find_map(|w| icon(w.what))) {
            i.save(to).unwrap();
        }
        println!("the pointer: {:?}", look(2.0).map(|l| (l.width, l.height, l.hot)));
        assert!(!screens().is_empty());
    }
}
