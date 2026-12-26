//! The pictures of a screen that is being recorded, as they come from the system, and what
//! it says of the mouse pointer beside them: the same on every system, whatever hands them
//! over (PipeWire on Linux, the capture of Windows, ScreenCaptureKit on macOS).

/// What of the screen is recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// What the user chooses when the system asks (Linux, where the system shows its own
    /// dialog once the recording is started).
    #[cfg(target_os = "linux")]
    Asked,
    /// A screen, by the handle or the number the system knows it by (Windows and macOS,
    /// where the program itself asks what to record).
    #[cfg(any(windows, target_os = "macos"))]
    Screen(isize),
    /// A window, by its handle or number.
    #[cfg(any(windows, target_os = "macos"))]
    Window(isize),
}

/// One picture of the screen, as it lies in the memory the system shares: valid only while
/// the function it was given to runs.
pub struct Raw<'a> {
    pub data: &'a [u8],
    pub width: usize,
    pub height: usize,
    /// Bytes from the start of one row to the start of the next.
    pub stride: usize,
    /// Four bytes a pixel: blue, green, red and one more when set, red, green, blue and one
    /// more otherwise.
    pub bgr: bool,
}

/// The mouse pointer, where the system tells of it apart from the pictures.
#[derive(Clone, Default)]
pub struct Pointer {
    /// Whether it is on the picture now.
    pub shown: bool,
    /// Where its point is (the tip of an arrow), in pixels of the picture.
    pub x: i32,
    pub y: i32,
    /// What it looks like. Another one is given when the look changes.
    pub look: std::sync::Arc<Look>,
}

/// What a pointer looks like: rows of pixels of four bytes, red, green, blue each already
/// multiplied by the fourth, how much of the pixel it covers.
#[derive(Default, PartialEq, Debug)]
pub struct Look {
    pub rgba: Vec<u8>,
    pub width: usize,
    pub height: usize,
    /// Where the point of the pointer lies in it.
    pub hot: (i32, i32),
}

/// Called with every picture, and with every move of a pointer that is told of apart from
/// them (then there may be no picture), on the thread the pictures come on: it must not take
/// long. The pointer is given from the moment the system first tells of one.
pub type OnFrame = Box<dyn FnMut(Option<&Raw>, Option<&Pointer>) + Send>;
/// Called once when the pictures are over: the screen is no longer shared (`None`) or
/// something went wrong (what the system said).
pub type OnEnd = Box<dyn FnMut(Option<String>) + Send>;
