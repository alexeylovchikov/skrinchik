//! Pictures opened from Finder on macOS: *Open With*, or dropped on the program's icon.
//!
//! macOS does not start a program with the names of the files, as other systems do: it tells
//! the program of them once it runs, or tells the one that runs already, which may be the
//! background process with nothing but its icon in the menu bar. A window takes them when it
//! is next drawn (`App::take_opened`); the background process starts the program with the
//! name of each, and from there it goes as everywhere: to the open window, or to a new one.

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::ffi::class_addMethod;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::sel;
use objc2_app_kit::{NSApplication, NSApplicationWillFinishLaunchingNotification};
use objc2_foundation::{NSArray, NSNotification, NSNotificationCenter, NSURL};
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::{Mutex, OnceLock};

/// The files the window has not taken yet, in the order they came.
static WAITING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
/// Draws the window, so that it takes them.
static WINDOW: OnceLock<egui::Context> = OnceLock::new();

/// The files among what the system asks to open.
pub fn files(urls: &NSArray<NSURL>) -> Vec<PathBuf> {
    urls.iter().filter(|u| u.isFileURL()).filter_map(|u| u.path()).map(|p| PathBuf::from(p.to_string())).collect()
}

type OpenUrls = extern "C-unwind" fn(NonNull<AnyObject>, Sel, NonNull<NSApplication>, NonNull<NSArray<NSURL>>);

extern "C-unwind" fn open_urls(_this: NonNull<AnyObject>, _cmd: Sel, _app: NonNull<NSApplication>, urls: NonNull<NSArray<NSURL>>) {
    let files = files(unsafe { urls.as_ref() });
    WAITING.lock().unwrap_or_else(|e| e.into_inner()).extend(files);
    if let Some(ctx) = WINDOW.get() {
        ctx.request_repaint();
    }
}

/// Has the window told of files. The library that opens the window keeps the one the system
/// tells things to for itself and knows nothing of files, so it is taught to before the
/// first of them can come. Called once, before the window is made.
pub fn listen() {
    let teach = RcBlock::new(|_: NonNull<NSNotification>| {
        let Some(delegate) = MainThreadMarker::new().and_then(|m| NSApplication::sharedApplication(m).delegate()) else { return };
        let told: &AnyObject = (*delegate).as_ref();
        let class: *const AnyClass = told.class();
        unsafe {
            class_addMethod(class.cast_mut(), sel!(application:openURLs:), std::mem::transmute::<OpenUrls, Imp>(open_urls), c"v@:@@".as_ptr());
            // it is asked what it can be told of when it is set
            let app = NSApplication::sharedApplication(MainThreadMarker::new_unchecked());
            app.setDelegate(None);
            app.setDelegate(Some(&delegate));
        }
    });
    let center = NSNotificationCenter::defaultCenter();
    let kept: Retained<_> = unsafe { center.addObserverForName_object_queue_usingBlock(Some(NSApplicationWillFinishLaunchingNotification), None, None, &teach) };
    // for as long as the program runs
    std::mem::forget(kept);
}

/// The files that came since this was last asked, and whether the window was started for the
/// first of them: that one is its own, whatever the user wants of other windows.
pub fn take(ctx: &egui::Context) -> (Vec<PathBuf>, bool) {
    let starts = WINDOW.set(ctx.clone()).is_ok();
    (std::mem::take(&mut *WAITING.lock().unwrap_or_else(|e| e.into_inner())), starts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_foundation::NSString;

    #[test]
    fn only_files_are_opened_whatever_their_names() {
        let file = NSURL::fileURLWithPath(&NSString::from_str("/tmp/Снимок экрана 1.png"));
        let page = NSURL::URLWithString(&NSString::from_str("https://example.com/a.png")).unwrap();
        assert_eq!(files(&NSArray::from_retained_slice(&[page, file])), [PathBuf::from("/tmp/Снимок экрана 1.png")]);
    }
}
