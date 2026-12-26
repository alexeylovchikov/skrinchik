//! Recording the screen into a video file.
//!
//! On Linux the system is asked to share a screen or a window (it shows its own dialog to
//! choose which) and hands the pictures over through PipeWire. On Windows the user chooses a
//! screen or a window in the program's own window, and the system hands its pictures over
//! through Windows.Graphics.Capture (see `wincap`), on macOS through ScreenCaptureKit (see `maccap`). A thread of its own turns them into H.264
//! with the OpenH264 library and writes them into an MP4 file, so a recording goes on whatever
//! the window is doing, minimised or behind other windows.

use crate::codec::{self, Yuv};
use crate::i18n::{tr, trf};
use crate::overlay::Layer;
use crate::mp4;
#[cfg(target_os = "linux")]
use crate::pipewire;
use crate::screen::{self, What};
use crate::sound;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

/// Pictures a second, at most: the screen is recorded as often as it changes, up to this.
pub const FPS: u64 = 30;
/// Time in the file is counted in thousandths of a picture.
const TIMESCALE: u32 = FPS as u32 * 1000;
/// A picture that playing can start from, at least this often (in pictures). It is also how
/// much of a recording can be lost if the program is stopped half-way.
const KEY_EVERY: u64 = 2 * FPS;
/// Pictures that come sooner than this after the last one taken are left out.
const MIN_GAP: Duration = Duration::from_millis(900 / FPS);
/// A screen that does not change is written again this often, so that the file keeps up
/// with the time.
const STILL_EVERY: Duration = Duration::from_secs(1);
/// Pictures that come this soon after the screen is shared are left out: the program's own
/// window is still getting out of the way.
const SETTLE: Duration = Duration::from_millis(700);
/// How long the first picture is waited for once the screen is shared.
const FIRST_PICTURE: Duration = Duration::from_secs(15);

/// What a recording is doing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    /// The user is choosing what to share.
    Starting,
    /// The screen is shared: the window gets out of the way before the first picture is taken.
    Settling,
    Recording,
    /// The last pictures are being written and the file put in order.
    Saving,
}

/// Shared between a recording and the window that shows it.
#[derive(Default)]
pub struct Status {
    stop: AtomicBool,
    phase: AtomicU8,
    /// How much is recorded so far.
    pub millis: AtomicU64,
    pub bytes: AtomicU64,
    /// What the user should know while the recording goes on: a sound that is not in it.
    note: Mutex<Option<String>>,
}

impl Status {
    pub fn note(&self) -> Option<String> {
        self.note.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn phase(&self) -> Phase {
        match self.phase.load(Ordering::Relaxed) {
            0 => Phase::Starting,
            1 => Phase::Settling,
            2 => Phase::Recording,
            _ => Phase::Saving,
        }
    }
}

/// How a recording ended.
#[derive(Debug)]
pub enum Outcome {
    /// The file is written. `problem` is what cut the recording short, if something did.
    Saved { path: PathBuf, millis: u64, bytes: u64, problem: Option<String> },
    /// The user did not share a screen, or stopped before anything was recorded.
    Cancelled,
    Failed(String),
}

/// A recording that is going on, on its own thread.
pub struct Recording {
    pub status: Arc<Status>,
    pub done: mpsc::Receiver<Outcome>,
}

impl Recording {
    /// Asks the recording to end; `done` says when it has.
    pub fn stop(&self) {
        self.status.stop.store(true, Ordering::Relaxed);
    }
}

/// Starts a recording of `what` into `path`, with the sound of `sound` beside the pictures.
/// `wake` is called whenever there is news for the window.
pub fn start(path: PathBuf, what: What, sound: sound::Choice, wake: impl Fn() + Send + 'static) -> Recording {
    let status = Arc::new(Status::default());
    let (tx, done) = mpsc::channel();
    let st = status.clone();
    std::thread::spawn(move || {
        let outcome = run(&path, what, sound, &st, &wake);
        let _ = tx.send(outcome);
        wake();
    });
    Recording { status, done }
}

// ------------------------------------------------------------ pictures on their way

/// Where a picture waits between the thread it comes on and the thread that encodes it. Only
/// one waits at a time: while the encoder is busy, newer pictures are left out.
#[derive(Default)]
struct Slot {
    state: Mutex<Waiting>,
    ready: Condvar,
}

#[derive(Default)]
struct Waiting {
    /// The picture, when it was taken in and where the pointer is in it.
    picture: Option<(Yuv, Instant, mp4::Spot)>,
    /// Pictures that were encoded: their memory is used again.
    spare: Vec<Yuv>,
    /// When the last picture was taken in.
    taken: Option<Instant>,
    /// The size of the recording, set by the first picture.
    target: Option<(usize, usize, usize)>,
    /// The pictures are over, and why if something went wrong.
    ended: Option<Option<String>>,
    /// The pictures come without the mouse pointer, which is told of beside them and drawn
    /// into them here: where it is in each picture is then known, and written down.
    apart: bool,
    /// The newest picture as it came, without the pointer: a pointer that moves over a
    /// screen that stays the same is drawn on it again.
    clean: Option<Yuv>,
    /// When that one came, and whether it came after the last picture was made of it.
    came: Option<Instant>,
    fresh: bool,
    /// The pointer as it was last told of, the look it is drawn with, and what of it the
    /// last picture taken in shows.
    pointer: Option<screen::Pointer>,
    sprite: Option<Sprite>,
    drawn: Option<screen::Pointer>,
}

impl Waiting {
    fn too_soon(&self, now: Instant) -> bool {
        self.picture.is_some() || self.taken.is_some_and(|t| now.duration_since(t) < MIN_GAP)
    }

    /// Whether there is something to make a picture of that the last one does not show: a
    /// newer picture of the screen, or a pointer that has moved, gone or changed its look.
    fn stale(&self) -> bool {
        self.fresh
            || match (&self.pointer, &self.drawn) {
                (Some(p), Some(d)) => p.shown != d.shown || (p.shown && ((p.x, p.y) != (d.x, d.y) || !Arc::ptr_eq(&p.look, &d.look))),
                (Some(p), None) => p.shown,
                _ => false,
            }
    }

    /// Makes the picture that waits out of the newest one that came and the pointer as it
    /// is now. Whether there was one to make it of.
    fn compose(&mut self, now: Instant) -> bool {
        let Some(clean) = self.clean.take() else { return false };
        self.fresh = false;
        if !self.apart {
            (self.picture, self.taken) = (Some((clean, now, None)), Some(now));
            return true;
        }
        let mut out = self.spare.pop().unwrap_or_default();
        (out.width, out.height) = (clean.width, clean.height);
        out.data.clear();
        out.data.extend_from_slice(&clean.data);
        self.clean = Some(clean);
        let scale = self.target.map_or(1, |t| t.2).max(1);
        let mut spot = None;
        if let Some(p) = self.pointer.as_ref().filter(|p| p.shown) {
            let (x, y) = (p.x.div_euclid(scale as i32), p.y.div_euclid(scale as i32));
            if !self.sprite.as_ref().is_some_and(|s| s.scale == scale && Arc::ptr_eq(&s.look, &p.look)) {
                self.sprite = Some(Sprite::new(&p.look, scale));
            }
            if let Some(sprite) = &mut self.sprite {
                sprite.draw(&mut out, x, y);
            }
            let near = |v: i32| v.clamp(-0x4000, 0x4000) as i16;
            spot = Some((near(x), near(y)));
        }
        self.drawn = self.pointer.clone();
        (self.picture, self.taken) = (Some((out, now, spot)), Some(now));
        true
    }
}

/// The look of the pointer made ready to be drawn into pictures of the recording.
struct Sprite {
    look: Arc<screen::Look>,
    /// How many times smaller than the screen the recording is, and the look with it.
    scale: usize,
    rgba: Vec<u8>,
    width: usize,
    height: usize,
    hot: (i32, i32),
    /// A picture holds colour once for every four pixels: the look is made ready apart for
    /// each of the four ways its corner can fall among them, when it first falls so.
    layers: [Option<Option<Layer>>; 4],
}

impl Sprite {
    fn new(look: &Arc<screen::Look>, scale: usize) -> Sprite {
        let (width, height) = (look.width.div_ceil(scale), look.height.div_ceil(scale));
        let mut rgba = vec![0u8; width * height * 4];
        // each pixel is the mean of those of the look that it stands for
        for (i, out) in rgba.chunks_exact_mut(4).enumerate() {
            let (x, y) = (i % width * scale, i / width * scale);
            let mut sum = [0usize; 4];
            for (dx, dy) in (0..scale * scale).map(|n| (n % scale, n / scale)).filter(|(dx, dy)| x + dx < look.width && y + dy < look.height) {
                for (s, v) in sum.iter_mut().zip(&look.rgba[((y + dy) * look.width + x + dx) * 4..][..4]) {
                    *s += *v as usize;
                }
            }
            for (o, s) in out.iter_mut().zip(sum) {
                *o = ((s + scale * scale / 2) / (scale * scale)) as u8;
            }
        }
        let hot = (look.hot.0.div_euclid(scale as i32), look.hot.1.div_euclid(scale as i32));
        Sprite { look: look.clone(), scale, rgba, width, height, hot, layers: [None, None, None, None] }
    }

    /// Draws the pointer with its point at `(x, y)` of the picture.
    fn draw(&mut self, yuv: &mut Yuv, x: i32, y: i32) {
        let (left, top) = (x - self.hot.0, y - self.hot.1);
        let (odd_x, odd_y) = (left.rem_euclid(2) as usize, top.rem_euclid(2) as usize);
        let (rgba, width, height) = (&self.rgba, self.width, self.height);
        let layer = self.layers[odd_y * 2 + odd_x].get_or_insert_with(|| {
            // the look on a sheet with even sides, a pixel in from the corner where it falls so
            let (w, h) = (width + 2 & !1, height + 2 & !1);
            let mut sheet = vec![0u8; w * h * 4];
            for row in 0..height {
                sheet[((row + odd_y) * w + odd_x) * 4..][..width * 4].copy_from_slice(&rgba[row * width * 4..][..width * 4]);
            }
            Layer::new(&sheet, w, h)
        });
        if let Some(layer) = layer {
            layer.lay_at(yuv, (left - odd_x as i32) as isize, (top - odd_y as i32) as isize);
        }
    }
}

impl Slot {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Takes in a picture as it comes from the system, and what the system says of the
    /// pointer beside it, unless they come too soon. A pointer that moved comes without a
    /// picture when the screen is as it was.
    ///
    /// Pictures of the screen and pictures made for the pointer are held back apart from
    /// each other: a pointer that keeps moving makes a picture as often as one may be made,
    /// and what the screen shows meanwhile must not be left out for coming "too soon" after
    /// those.
    fn offer(&self, raw: Option<&screen::Raw>, pointer: Option<&screen::Pointer>) {
        let now = Instant::now();
        let mut w = self.lock();
        if let (true, Some(p)) = (w.apart, pointer) {
            w.pointer = Some(p.clone());
        }
        // a picture of the screen is taken in as often as one may be written; where the
        // pointer is in the pictures already, only when the one before it is on its way
        let soon = if w.apart { w.came.is_some_and(|t| now.duration_since(t) < MIN_GAP) } else { w.too_soon(now) };
        if let Some(raw) = raw.filter(|_| !soon) {
            let target = *w.target.get_or_insert_with(|| codec::target(raw.width, raw.height));
            let mut yuv = w.spare.pop().unwrap_or_default();
            drop(w);
            codec::convert(raw.data, raw.width, raw.height, raw.stride, raw.bgr, target, &mut yuv);
            w = self.lock();
            if let Some(old) = w.clean.replace(yuv) {
                w.spare.push(old);
                w.spare.truncate(3);
            }
            (w.came, w.fresh) = (Some(now), true);
        }
        if w.stale() {
            // what cannot be made a picture of yet is made one a little later: see `take`,
            // which is woken to wait no longer than it has to
            if !w.too_soon(now) {
                w.compose(now);
            }
            drop(w);
            self.ready.notify_one();
        }
    }

    fn end(&self, why: Option<String>) {
        self.lock().ended.get_or_insert(why);
        self.ready.notify_one();
    }

    /// The picture that waits, waiting for one up to `wait`; and whether the pictures are over.
    fn take(&self, wait: Duration) -> (Option<(Yuv, Instant, mp4::Spot)>, Option<Option<String>>) {
        let mut w = self.lock();
        if w.picture.is_none() && w.ended.is_none() {
            // what came too soon to be made a picture of is waited for only until it may be
            let wait = match w.taken.filter(|_| w.stale()) {
                Some(t) => wait.min((t + MIN_GAP).saturating_duration_since(Instant::now())),
                None => wait,
            };
            w = self.ready.wait_timeout(w, wait).unwrap_or_else(|e| e.into_inner()).0;
        }
        // the screen or the pointer came to rest as they were told of too soon to be drawn
        let now = Instant::now();
        if w.ended.is_none() && w.stale() && !w.too_soon(now) {
            w.compose(now);
        }
        (w.picture.take(), w.ended.clone())
    }

    fn give_back(&self, yuv: Yuv) {
        let mut w = self.lock();
        if w.spare.len() < 3 {
            w.spare.push(yuv);
        }
    }
}

// ------------------------------------------------------------ where the pictures come from

/// A screen that is being shared. Dropping it ends the sharing.
struct Source {
    #[cfg(target_os = "linux")]
    stream: Option<pipewire::Stream>,
    #[cfg(target_os = "linux")]
    shared: Option<Shared>,
    #[cfg(any(windows, target_os = "macos"))]
    capture: Option<crate::system_screens::Capture>,
    pattern: Option<Arc<AtomicBool>>,
}

/// The session with the system in which the screen is shared.
#[cfg(target_os = "linux")]
struct Shared {
    _proxy: ashpd::desktop::screencast::Screencast,
    session: ashpd::desktop::Session<ashpd::desktop::screencast::Screencast>,
}

impl Drop for Source {
    fn drop(&mut self) {
        // first the reader, then what it reads from
        #[cfg(target_os = "linux")]
        {
            self.stream = None;
            if let Some(s) = self.shared.take() {
                let _ = pollster::block_on(s.session.close());
            }
        }
        #[cfg(any(windows, target_os = "macos"))]
        {
            self.capture = None;
        }
        if let Some(p) = &self.pattern {
            p.store(true, Ordering::Relaxed);
        }
    }
}

enum NoSource {
    /// The user did not share a screen when the system asked.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Cancelled,
    Failed(String),
}

impl Source {
    /// A source of pictures that come from nowhere in the system.
    fn of_pattern(off: Arc<AtomicBool>) -> Source {
        Source {
            #[cfg(target_os = "linux")]
            stream: None,
            #[cfg(target_os = "linux")]
            shared: None,
            #[cfg(any(windows, target_os = "macos"))]
            capture: None,
            pattern: Some(off),
        }
    }
}

fn open_source(slot: &Arc<Slot>, what: What) -> Result<Source, NoSource> {
    // For automated checks: moving stripes in place of a screen, with no system dialog.
    if std::env::var_os("SKRINCHIK_FAKE_CAPTURE").is_some() {
        slot.lock().apart = true;
        let off = Arc::new(AtomicBool::new(false));
        let (slot, off2) = (slot.clone(), off.clone());
        std::thread::spawn(move || pattern(&slot, &off2));
        return Ok(Source::of_pattern(off));
    }
    open_screen(slot, what)
}

/// The screen or the window the user chose in the program's window, read through the
/// capture of Windows or macOS.
#[cfg(any(windows, target_os = "macos"))]
fn open_screen(slot: &Arc<Slot>, what: What) -> Result<Source, NoSource> {
    let mut capture = crate::system_screens::Capture::open(what).map_err(|e| NoSource::Failed(trf("Couldn't read the screen: {}", &[&e])))?;
    // known before the first picture comes
    slot.lock().apart = capture.apart;
    let (on_frame, on_end) = (slot.clone(), slot.clone());
    capture.start(Box::new(move |raw, pointer| on_frame.offer(raw, pointer)), Box::new(move |why| on_end.end(why)));
    Ok(Source { capture: Some(capture), pattern: None })
}

/// What the user shares when the system asks, read from PipeWire.
#[cfg(target_os = "linux")]
fn open_screen(slot: &Arc<Slot>, _what: What) -> Result<Source, NoSource> {
    // For checks as well: a stream that is already shared, by its PipeWire node.
    let node = std::env::var("SKRINCHIK_RECORD_NODE").ok().and_then(|v| v.parse::<u32>().ok());
    let (shared, node, remote, apart) = match node {
        // such a stream has the pointer in its pictures unless it tells of it beside them
        Some(node) => (None, node, None, true),
        None => {
            let (shared, node, remote, apart) = share()?;
            (Some(shared), node, Some(remote), apart)
        }
    };
    slot.lock().apart = apart;
    let (on_frame, on_end) = (slot.clone(), slot.clone());
    let stream = pipewire::Stream::open(remote, node, Box::new(move |raw, pointer| on_frame.offer(raw, pointer)), Box::new(move |why| on_end.end(why)));
    match stream {
        Ok(stream) => Ok(Source { stream: Some(stream), shared, pattern: None }),
        Err(e) => {
            if let Some(s) = shared {
                let _ = pollster::block_on(s.session.close());
            }
            Err(NoSource::Failed(trf("Couldn't read the screen from PipeWire: {}", &[&e])))
        }
    }
}

/// Asks the system to share a screen or a window: it shows its dialog to choose which. Gives
/// the session, the PipeWire node of the pictures, the connection to read them through, and
/// whether the mouse pointer is told of beside the pictures and not drawn into them.
#[cfg(target_os = "linux")]
fn share() -> Result<(Shared, u32, std::os::fd::OwnedFd, bool), NoSource> {
    use ashpd::desktop::ResponseError;
    use ashpd::desktop::screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType};
    use ashpd::enumflags2::BitFlags;
    let res: Result<_, ashpd::Error> = pollster::block_on(async {
        let proxy = Screencast::new().await?;
        let session = proxy.create_session(Default::default()).await?;
        // what this system can share, and the mouse pointer told of beside the pictures if it
        // can do that (the program draws it then, and knows where it is), in them if not
        let kinds = proxy.available_source_types().await.unwrap_or(SourceType::Monitor.into()) & (SourceType::Monitor | SourceType::Window);
        let pointers = proxy.available_cursor_modes().await.unwrap_or(BitFlags::empty());
        let mut options = SelectSourcesOptions::default().set_multiple(false).set_sources(if kinds.is_empty() { SourceType::Monitor.into() } else { kinds });
        let apart = pointers.contains(CursorMode::Metadata);
        if apart {
            options = options.set_cursor_mode(CursorMode::Metadata);
        } else if pointers.contains(CursorMode::Embedded) {
            options = options.set_cursor_mode(CursorMode::Embedded);
        }
        proxy.select_sources(&session, options).await?.response()?;
        let streams = proxy.start(&session, None, Default::default()).await?.response()?;
        let node = streams.streams().first().map(|s| s.pipe_wire_node_id()).ok_or(ashpd::Error::NoResponse)?;
        let remote = proxy.open_pipe_wire_remote(&session, Default::default()).await?;
        Ok((Shared { _proxy: proxy, session }, node, remote, apart))
    });
    res.map_err(|e| match e {
        ashpd::Error::Response(ResponseError::Cancelled) => NoSource::Cancelled,
        other => NoSource::Failed(trf("The system didn't share the screen: {}", &[&other])),
    })
}

/// Moving stripes, as pictures of a screen would come, and a pointer that goes round over
/// them and is away for a second now and then.
fn pattern(slot: &Slot, off: &AtomicBool) {
    let (w, h) = (640usize, 360usize);
    let mut data = vec![0u8; w * h * 4];
    let mut pointer = screen::Pointer { look: Arc::new(arrow()), ..Default::default() };
    let mut n = 0usize;
    while !off.load(Ordering::Relaxed) {
        for y in 0..h {
            for x in 0..w {
                let stripe = (x + n * 4) / 40 % 2 == 0;
                let p = &mut data[(y * w + x) * 4..][..4];
                p.copy_from_slice(&if stripe { [0xd6, 0x6f, 0x2b, 0xff] } else { [(y * 255 / h) as u8, 0xd3, 0xf6, 0xff] });
            }
        }
        let t = n as f32 / FPS as f32;
        (pointer.x, pointer.y) = ((320.0 + 240.0 * (t * 1.3).cos()) as i32, (180.0 + 130.0 * (t * 0.9).sin()) as i32);
        pointer.shown = n % 240 < 210;
        slot.offer(Some(&screen::Raw { data: &data, width: w, height: h, stride: w * 4, bgr: true }), Some(&pointer));
        n += 1;
        std::thread::sleep(Duration::from_millis(1000 / FPS));
    }
}

/// A plain arrow, black with a white edge, its point in its corner.
fn arrow() -> screen::Look {
    let (width, height) = (16usize, 22usize);
    let inside = |x: i32, y: i32| x >= 0 && y < 20 && x * 10 <= y * 7;
    let mut rgba = vec![0u8; width * height * 4];
    for (i, p) in rgba.chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i % width) as i32, (i / width) as i32);
        if inside(x, y) {
            let edge = !(inside(x - 1, y) && inside(x + 1, y) && inside(x, y + 1) && inside(x + 1, y - 1));
            p.copy_from_slice(&if edge { [255; 4] } else { [0, 0, 0, 255] });
        }
    }
    screen::Look { rgba, width, height, hot: (0, 0) }
}

// ------------------------------------------------------------ the sound beside the pictures

/// The sound that goes into a recording: what reads it from the system and what makes one
/// track of it. Dropping it ends the reading.
struct Heard {
    mixer: sound::Mixer,
    _capture: Option<crate::system_sound::Capture>,
    tone: Option<Arc<AtomicBool>>,
}

impl Drop for Heard {
    fn drop(&mut self) {
        if let Some(t) = &self.tone {
            t.store(true, Ordering::Relaxed);
        }
    }
}

/// Opens the sound the user chose. Gives nothing when no sound was chosen or none could be
/// opened, and beside it what there is to say about the sound that will not be in the
/// recording.
fn open_sound(choice: sound::Choice) -> (Option<Heard>, Option<String>) {
    if !choice.any() {
        return (None, None);
    }
    let mut problems: Vec<String> = Vec::new();
    let mut tone = None;
    let mut capture = None;
    let lines: Vec<sound::Line> = if std::env::var_os("SKRINCHIK_FAKE_CAPTURE").is_some() {
        // For automated checks: a quiet tone in place of what the system would hand over.
        let off = Arc::new(AtomicBool::new(false));
        tone = Some(off.clone());
        vec![sound::tone(off)]
    } else {
        {
            use crate::system_sound::Source;
            let sources: Vec<Source> = [(choice.system, Source::System), (choice.microphone, Source::Microphone(choice.device.clone()))].into_iter().filter_map(|(on, s)| on.then_some(s)).collect();
            let (reading, lines, failed) = crate::system_sound::open(&sources);
            capture = Some(reading);
            problems.extend(failed.into_iter().map(|(source, why)| match source {
                Source::System => trf("The sound of the computer is not recorded: {}", &[&why]),
                Source::Microphone(_) => trf("The microphone is not recorded: {}", &[&why]),
            }));
            lines
        }
    };
    let heard = if lines.is_empty() {
        None
    } else {
        match sound::Mixer::new(lines) {
            Ok(mixer) => Some(Heard {
                mixer,
                _capture: capture,
                tone,
            }),
            Err(e) => {
                problems.push(trf("The sound is not recorded: {}", &[&e]));
                None
            }
        }
    };
    (heard, (!problems.is_empty()).then(|| problems.join("\n")))
}

// ------------------------------------------------------------ the recording itself

fn run(path: &Path, what: What, sound: sound::Choice, status: &Status, wake: &dyn Fn()) -> Outcome {
    let slot = Arc::new(Slot::default());
    let source = match open_source(&slot, what) {
        Ok(s) => s,
        Err(NoSource::Cancelled) => return Outcome::Cancelled,
        Err(NoSource::Failed(e)) => return Outcome::Failed(e),
    };
    let (mut heard, unheard) = open_sound(sound);
    *status.note.lock().unwrap_or_else(|e| e.into_inner()) = unheard.clone();
    status.phase.store(1, Ordering::Relaxed);
    wake();
    let mut writer = None;
    let mut end = 0;
    let problem = write(path, status, &slot, wake, &mut writer, &mut end, &mut heard).err();
    drop(source);
    drop(heard);
    status.phase.store(3, Ordering::Relaxed);
    wake();
    match (writer, problem) {
        (Some(w), problem) => match w.finish(end) {
            Ok(sum) => {
                // a sound that is not in the recording is told of once more, beside it
                let problem = match (problem, unheard) {
                    (Some(a), Some(b)) => Some(format!("{a}\n{b}")),
                    (a, b) => a.or(b),
                };
                Outcome::Saved { path: path.to_path_buf(), millis: sum.millis, bytes: sum.bytes, problem }
            }
            Err(e) => Outcome::Failed(problem.unwrap_or_else(|| trf("Couldn't save the recording: {}", &[&e]))),
        },
        (None, Some(problem)) => Outcome::Failed(problem),
        (None, None) => Outcome::Cancelled,
    }
}

/// Encodes and writes pictures, and the sound in `heard` beside them, until the recording is
/// stopped or the pictures are over. `writer` is the file, once there is one, and `end` the
/// time the recording ends at.
fn write(path: &Path, status: &Status, slot: &Slot, wake: &dyn Fn(), writer: &mut Option<mp4::Writer>, end: &mut u64, heard: &mut Option<Heard>) -> Result<(), String> {
    let opened = Instant::now();
    let mut encoder: Option<codec::Encoder> = None;
    // the newest picture, kept to be written again while the screen stays the same
    let mut held: Option<Yuv> = None;
    let mut held_spot: mp4::Spot = None;
    let mut start: Option<Instant> = None;
    let (mut last, mut last_key, mut encoded) = (0u64, 0u64, opened);
    let tick_at = |start: Instant, at: Instant| (at.saturating_duration_since(start).as_secs_f64() * FPS as f64).round() as u64;
    let result = loop {
        if status.stop.load(Ordering::Relaxed) {
            break Ok(());
        }
        // the sound that has come since the last picture, a moment behind the clock
        if let (Some(w), Some(h), Some(until)) = (writer.as_mut(), heard.as_mut(), Instant::now().checked_sub(sound::BEHIND)) {
            h.mixer.run(until, |packet, samples| w.push_sound(packet, samples)).map_err(|e| trf("Couldn't write the recording: {}", &[&e]))?;
        }
        let (picture, ended) = slot.take(Duration::from_millis(100));
        let now = Instant::now();
        let at = match picture {
            Some((yuv, at, spot)) => {
                held_spot = spot;
                if let Some(old) = held.replace(yuv) {
                    slot.give_back(old);
                }
                // the program's own window is still getting out of the way
                if at.saturating_duration_since(opened) < SETTLE {
                    continue;
                }
                at
            }
            None => match ended {
                Some(Some(why)) => break Err(trf("The recording stopped: {}", &[&why])),
                Some(None) => break Ok(()),
                // a screen that has stood still since the window went away sends nothing more
                None if held.is_some() && start.is_none() && now.duration_since(opened) >= SETTLE => now,
                None if start.is_some() && now.duration_since(encoded) >= STILL_EVERY => now,
                None if held.is_none() && now.duration_since(opened) >= FIRST_PICTURE => break Err(tr("The system shared the screen but sent no pictures").into()),
                None => continue,
            },
        };
        let Some(yuv) = &held else { continue };
        let first = start.is_none();
        let start = *start.get_or_insert(at);
        if let (true, Some(h)) = (first, heard.as_mut()) {
            // the sound is counted from the first picture, as the pictures are
            h.mixer.begin(start);
        }
        let tick = if first { 0 } else { tick_at(start, at).max(last + 1) };
        let key = first || tick - last_key >= KEY_EVERY;
        let enc = match &mut encoder {
            Some(e) => e,
            None => encoder.insert(codec::Encoder::new(yuv.width, yuv.height, FPS as f32)?),
        };
        let Some(packet) = enc.encode(yuv, tick * 1000 / FPS, key)? else { continue };
        let w = match writer {
            Some(w) => w,
            None => {
                let (sps, pps) = enc.parameter_sets().ok_or("the encoder gave no parameter sets")?;
                let created = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                let track = mp4::Track { width: yuv.width as u32, height: yuv.height as u32, timescale: TIMESCALE, sps: sps.to_vec(), pps: pps.to_vec(), created, sound: heard.as_ref().map(|h| mp4::Sound { channels: sound::CHANNELS as u8, pre_skip: h.mixer.pre_skip() }) };
                // the file is named, so that what refused it can be looked for
                let mut w = mp4::Writer::create(path, track).map_err(|e| trf("Couldn't create the file of the recording {}: {}", &[&path.display(), &e]))?;
                if slot.lock().apart {
                    w.tell_pointer();
                }
                status.phase.store(2, Ordering::Relaxed);
                wake();
                writer.insert(w)
            }
        };
        w.push(&packet.data, tick * 1000, packet.key).map_err(|e| trf("Couldn't write the recording: {}", &[&e]))?;
        w.pointer(held_spot);
        if packet.key {
            last_key = tick;
        }
        (last, encoded) = (tick, now);
        status.millis.store(tick * 1000 / FPS, Ordering::Relaxed);
        status.bytes.store(w.bytes(), Ordering::Relaxed);
    };
    // the last picture is shown until the moment the recording ends
    if let Some(start) = start {
        let now = Instant::now();
        *end = tick_at(start, now).max(last + 1) * 1000;
        // the sound goes on to the same moment
        if let (Some(w), Some(h)) = (writer.as_mut(), heard.as_mut()) {
            let _ = h.mixer.run(now, |packet, samples| w.push_sound(packet, samples));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_that_come_too_soon_are_left_out() {
        let slot = Slot::default();
        let data = vec![0u8; 4 * 4 * 4];
        let raw = Some(&screen::Raw { data: &data, width: 4, height: 4, stride: 16, bgr: true });
        slot.offer(raw, None);
        assert!(slot.lock().picture.is_some());
        // one waits already: the next is not taken, nor is one that comes right after it is fetched
        slot.offer(raw, None);
        let (first, ended) = slot.take(Duration::ZERO);
        assert!(first.is_some() && ended.is_none());
        slot.offer(raw, None);
        assert!(slot.take(Duration::ZERO).0.is_none());
        std::thread::sleep(MIN_GAP);
        slot.offer(raw, None);
        assert!(slot.take(Duration::ZERO).0.is_some());
    }

    #[test]
    fn the_first_picture_sets_the_size_of_the_recording() {
        let slot = Slot::default();
        let big = vec![0u8; 8 * 6 * 4];
        slot.offer(Some(&screen::Raw { data: &big, width: 8, height: 6, stride: 32, bgr: true }), None);
        let (yuv, ..) = slot.take(Duration::ZERO).0.unwrap();
        assert_eq!((yuv.width, yuv.height), (8, 6));
        slot.give_back(yuv);
        std::thread::sleep(MIN_GAP);
        // the window being recorded got smaller: the recording keeps its size
        let small = vec![0u8; 4 * 4 * 4];
        slot.offer(Some(&screen::Raw { data: &small, width: 4, height: 4, stride: 16, bgr: true }), None);
        let (yuv, ..) = slot.take(Duration::ZERO).0.unwrap();
        assert_eq!((yuv.width, yuv.height), (8, 6));
    }

    /// A grey screen of 16 by 12 pixels, and a pointer that is a white square of three
    /// pixels a side with its point in its middle.
    fn grey() -> Vec<u8> {
        [90u8, 90, 90, 255].repeat(16 * 12)
    }

    fn square(x: i32, y: i32, shown: bool) -> screen::Pointer {
        thread_local!(static LOOK: Arc<screen::Look> = Arc::new(screen::Look { rgba: vec![255; 3 * 3 * 4], width: 3, height: 3, hot: (1, 1) }));
        screen::Pointer { shown, x, y, look: LOOK.with(|l| l.clone()) }
    }

    /// The pixels of a picture that are white, as a box: left, top, right, bottom.
    fn white(yuv: &Yuv) -> Option<(usize, usize, usize, usize)> {
        let lit: Vec<(usize, usize)> = (0..yuv.width * yuv.height).filter(|i| yuv.data[*i] == 235).map(|i| (i % yuv.width, i / yuv.width)).collect();
        let (xs, ys) = (lit.iter().map(|p| p.0), lit.iter().map(|p| p.1));
        Some((xs.clone().min()?, ys.clone().min()?, xs.max()?, ys.max()?)).filter(|b| (b.2 - b.0 + 1) * (b.3 - b.1 + 1) == lit.len())
    }

    #[test]
    fn a_pointer_told_of_beside_the_pictures_is_drawn_into_them() {
        let slot = Slot::default();
        slot.lock().apart = true;
        let data = grey();
        let raw = Some(&screen::Raw { data: &data, width: 16, height: 12, stride: 64, bgr: true });
        slot.offer(raw, Some(&square(5, 7, true)));
        let (yuv, _, spot) = slot.take(Duration::ZERO).0.unwrap();
        assert_eq!((white(&yuv), spot), (Some((4, 6, 6, 8)), Some((5, 7))));
        slot.give_back(yuv);
        // it moves over a screen that stays the same: no picture comes, and one is made
        std::thread::sleep(MIN_GAP);
        slot.offer(None, Some(&square(10, 2, true)));
        let (yuv, _, spot) = slot.take(Duration::ZERO).0.unwrap();
        assert_eq!((white(&yuv), spot), (Some((9, 1, 11, 3)), Some((10, 2))));
        // told of again where it is: nothing new to write
        std::thread::sleep(MIN_GAP);
        slot.offer(None, Some(&square(10, 2, true)));
        assert!(slot.take(Duration::ZERO).0.is_none());
        // half over the edge it is drawn as far as the picture goes, and is where it is
        slot.offer(None, Some(&square(0, 11, true)));
        let (yuv, _, spot) = slot.take(Duration::ZERO).0.unwrap();
        assert_eq!((white(&yuv), spot), (Some((0, 10, 1, 11)), Some((0, 11))));
        // a move that comes too soon is not lost: it is drawn when it is asked for in time
        slot.offer(None, Some(&square(8, 6, true)));
        assert!(slot.take(Duration::ZERO).0.is_none());
        std::thread::sleep(MIN_GAP);
        let (yuv, _, spot) = slot.take(Duration::ZERO).0.unwrap();
        assert_eq!((white(&yuv), spot), (Some((7, 5, 9, 7)), Some((8, 6))));
        // gone from the screen: the picture as it came, and no place
        std::thread::sleep(MIN_GAP);
        slot.offer(None, Some(&square(8, 6, false)));
        let (yuv, _, spot) = slot.take(Duration::ZERO).0.unwrap();
        assert_eq!((white(&yuv), spot), (None, None));
        let mut plain = Yuv::default();
        codec::convert(&data, 16, 12, 64, true, (16, 12, 1), &mut plain);
        assert_eq!(yuv.data, plain.data);
    }

    #[test]
    fn what_the_screen_shows_is_not_left_out_for_a_pointer_that_keeps_moving() {
        let slot = Slot::default();
        slot.lock().apart = true;
        let (dark, bright) = (grey(), [200u8, 200, 200, 255].repeat(16 * 12));
        fn raw(data: &[u8]) -> screen::Raw<'_> {
            screen::Raw { data, width: 16, height: 12, stride: 64, bgr: true }
        }
        let shade = |yuv: &Yuv| yuv.data[0];
        slot.offer(Some(&raw(&dark)), Some(&square(5, 7, true)));
        let (yuv, ..) = slot.take(Duration::ZERO).0.unwrap();
        let was = shade(&yuv);
        slot.give_back(yuv);
        // the pointer moves, and a picture is made for it; right after it the screen changes
        std::thread::sleep(MIN_GAP);
        slot.offer(None, Some(&square(6, 7, true)));
        slot.offer(Some(&raw(&bright)), Some(&square(6, 7, true)));
        let (yuv, _, spot) = slot.take(Duration::ZERO).0.unwrap();
        assert_eq!((shade(&yuv), spot), (was, Some((6, 7))));
        // that change is not lost: it is written as soon as a picture may be, with nothing
        // more coming from the system, and without waiting longer than that
        let asked = Instant::now();
        let (yuv, _, spot) = slot.take(Duration::from_secs(5)).0.expect("the picture of the changed screen");
        assert!(shade(&yuv) > was + 80 && spot == Some((6, 7)) && white(&yuv) == Some((5, 6, 7, 8)));
        assert!(asked.elapsed() < Duration::from_secs(1));
        // and once only
        std::thread::sleep(MIN_GAP);
        assert!(slot.take(Duration::ZERO).0.is_none());
        // while the pointer moves on and on, the screen is still taken in as often as before
        for n in 0..6 {
            std::thread::sleep(MIN_GAP / 2);
            slot.offer(None, Some(&square(7 + n, 7, true)));
            let _ = slot.take(Duration::ZERO);
        }
        std::thread::sleep(MIN_GAP / 2);
        slot.offer(Some(&raw(&dark)), Some(&square(13, 7, true)));
        std::thread::sleep(MIN_GAP);
        let (yuv, ..) = slot.take(Duration::ZERO).0.expect("the screen as it is now");
        assert_eq!(shade(&yuv), was);
    }

    #[test]
    fn a_pointer_that_is_in_the_pictures_already_is_left_alone() {
        let slot = Slot::default();
        let data = grey();
        slot.offer(Some(&screen::Raw { data: &data, width: 16, height: 12, stride: 64, bgr: true }), Some(&square(5, 7, true)));
        let (yuv, _, spot) = slot.take(Duration::ZERO).0.unwrap();
        assert_eq!((white(&yuv), spot), (None, None));
        std::thread::sleep(MIN_GAP);
        slot.offer(None, Some(&square(9, 3, true)));
        assert!(slot.take(Duration::ZERO).0.is_none());
    }

    #[test]
    fn the_look_of_the_pointer_gets_smaller_with_the_picture() {
        let look = Arc::new(screen::Look { rgba: vec![255; 3 * 5 * 4], width: 3, height: 5, hot: (2, 3) });
        let s = Sprite::new(&look, 2);
        assert_eq!((s.width, s.height, s.hot), (2, 3, (1, 1)));
        // whole pixels where the look covers all four, half and a quarter at its edges
        let solid: Vec<u8> = s.rgba.chunks(4).map(|p| p[3]).collect();
        assert_eq!(solid, [255, 128, 255, 128, 128, 64]);
        let same = Sprite::new(&look, 1);
        assert_eq!((same.width, same.height, same.hot, &same.rgba), (3, 5, (2, 3), &look.rgba));
    }

    #[test]
    fn the_end_of_the_pictures_is_passed_on_once() {
        let slot = Slot::default();
        slot.end(None);
        slot.end(Some("later".into()));
        assert_eq!(slot.take(Duration::ZERO).1, Some(None));
    }

    /// Records moving stripes for two seconds with the real library:
    /// `SKRINCHIK_FAKE_CAPTURE=1 SKRINCHIK_DATA_DIR=<folder with codecs/> SKRINCHIK_TEST_OUT=<file.mp4>
    /// cargo test record -- --ignored`. With `SKRINCHIK_RECORD_NODE=<node>` in place of
    /// `SKRINCHIK_FAKE_CAPTURE` it records a screen that is already shared (Linux); with
    /// neither, on Windows and macOS, the main screen. `SKRINCHIK_TEST_SOUND=system,microphone` records
    /// sound beside the pictures (a tone with `SKRINCHIK_FAKE_CAPTURE`) and says how loud it is.
    #[test]
    #[ignore]
    fn a_recording_is_written() {
        let path = PathBuf::from(std::env::var("SKRINCHIK_TEST_OUT").expect("where to write"));
        let secs: u64 = std::env::var("SKRINCHIK_TEST_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(2);
        // with `SKRINCHIK_FAKE_CAPTURE` nothing of the system is asked for; without it, what
        // the system asks about on Linux and the main screen on Windows and macOS
        #[cfg(target_os = "linux")]
        let what = What::Asked;
        #[cfg(any(windows, target_os = "macos"))]
        let what = crate::system_screens::screens().first().map(|s| s.what).expect("a screen");
        let asked = std::env::var("SKRINCHIK_TEST_SOUND").unwrap_or_default();
        let sound = sound::Choice { system: asked.contains("system"), microphone: asked.contains("microphone"), device: None };
        let rec = start(path.clone(), what, sound.clone(), || {});
        // stopped after `secs`, unless the pictures are over before that
        let outcome = match rec.done.recv_timeout(Duration::from_secs(secs)) {
            Ok(outcome) => outcome,
            Err(_) => {
                assert_eq!(rec.status.phase(), Phase::Recording);
                rec.stop();
                rec.done.recv_timeout(Duration::from_secs(20)).unwrap()
            }
        };
        match outcome {
            Outcome::Saved { millis, bytes, problem, .. } => {
                println!("{millis} ms, {bytes} bytes, {problem:?}");
                assert!(millis >= 1000 && millis <= (secs + 1) * 1000);
                assert_eq!(bytes, std::fs::metadata(&path).unwrap().len());
                assert!(problem.is_none());
                if sound.any() {
                    use std::io::{Read, Seek, SeekFrom};
                    let (movie, mut file) = crate::movie::Movie::open(&path).unwrap_or_else(|_| panic!("the recording cannot be read"));
                    assert!(movie.track.sound.is_some());
                    let (mut decoder, mut pcm, mut packet) = (sound::Decoder::new().unwrap(), Vec::new(), Vec::new());
                    for p in &movie.sound {
                        packet.resize(p.size as usize, 0);
                        file.seek(SeekFrom::Start(p.at)).unwrap();
                        file.read_exact(&mut packet).unwrap();
                        decoder.decode(&packet, &mut pcm).unwrap();
                    }
                    let heard = pcm.len() as u64 * 1000 / (sound::RATE * sound::CHANNELS as u64);
                    let loudness = (pcm.iter().map(|s| s * s).sum::<f32>() / pcm.len().max(1) as f32).sqrt();
                    println!("{} packets of sound, {heard} ms, loudness {loudness:.4}", movie.sound.len());
                    // the sound lasts as long as the pictures, to a piece or two
                    assert!(heard + 100 >= millis && heard <= millis + 100, "{heard} ms of sound beside {millis} ms of pictures");
                }
            }
            other => panic!("{other:?}"),
        }
    }
}
