//! Recording the screen into a video file (Linux).
//!
//! The system is asked to share a screen or a window (it shows its own dialog to choose which)
//! and hands the pictures over through PipeWire. A thread of its own turns them into H.264
//! with the OpenH264 library and writes them into an MP4 file, so a recording goes on whatever
//! the window is doing, minimised or behind other windows.

use crate::codec::{self, Yuv};
use crate::i18n::{tr, trf};
use crate::{mp4, pipewire};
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
}

impl Status {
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

/// Starts a recording into `path`. `wake` is called whenever there is news for the window.
pub fn start(path: PathBuf, wake: impl Fn() + Send + 'static) -> Recording {
    let status = Arc::new(Status::default());
    let (tx, done) = mpsc::channel();
    let st = status.clone();
    std::thread::spawn(move || {
        let outcome = run(&path, &st, &wake);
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
    picture: Option<(Yuv, Instant)>,
    /// Pictures that were encoded: their memory is used again.
    spare: Vec<Yuv>,
    /// When the last picture was taken in.
    taken: Option<Instant>,
    /// The size of the recording, set by the first picture.
    target: Option<(usize, usize, usize)>,
    /// The pictures are over, and why if something went wrong.
    ended: Option<Option<String>>,
}

impl Slot {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Takes in a picture as it comes from the system, unless it comes too soon.
    fn offer(&self, raw: &pipewire::Raw) {
        let now = Instant::now();
        let (target, mut yuv) = {
            let mut w = self.lock();
            if w.picture.is_some() || w.taken.is_some_and(|t| now.duration_since(t) < MIN_GAP) {
                return;
            }
            let target = *w.target.get_or_insert_with(|| codec::target(raw.width, raw.height));
            (target, w.spare.pop().unwrap_or_default())
        };
        codec::convert(raw.data, raw.width, raw.height, raw.stride, raw.bgr, target, &mut yuv);
        let mut w = self.lock();
        w.picture = Some((yuv, now));
        w.taken = Some(now);
        drop(w);
        self.ready.notify_one();
    }

    fn end(&self, why: Option<String>) {
        self.lock().ended.get_or_insert(why);
        self.ready.notify_one();
    }

    /// The picture that waits, waiting for one up to `wait`; and whether the pictures are over.
    fn take(&self, wait: Duration) -> (Option<(Yuv, Instant)>, Option<Option<String>>) {
        let mut w = self.lock();
        if w.picture.is_none() && w.ended.is_none() {
            w = self.ready.wait_timeout(w, wait).unwrap_or_else(|e| e.into_inner()).0;
        }
        (w.picture.take(), w.ended.clone())
    }

    fn give_back(&self, yuv: Yuv) {
        let mut w = self.lock();
        if w.spare.len() < 2 {
            w.spare.push(yuv);
        }
    }
}

// ------------------------------------------------------------ where the pictures come from

/// A screen that is being shared. Dropping it ends the sharing.
struct Source {
    stream: Option<pipewire::Stream>,
    shared: Option<Shared>,
    pattern: Option<Arc<AtomicBool>>,
}

/// The session with the system in which the screen is shared.
struct Shared {
    _proxy: ashpd::desktop::screencast::Screencast,
    session: ashpd::desktop::Session<ashpd::desktop::screencast::Screencast>,
}

impl Drop for Source {
    fn drop(&mut self) {
        // first the reader, then what it reads from
        self.stream = None;
        if let Some(s) = self.shared.take() {
            let _ = pollster::block_on(s.session.close());
        }
        if let Some(p) = &self.pattern {
            p.store(true, Ordering::Relaxed);
        }
    }
}

enum NoSource {
    Cancelled,
    Failed(String),
}

fn open_source(slot: &Arc<Slot>) -> Result<Source, NoSource> {
    // For automated checks: moving stripes in place of a screen, with no system dialog.
    if std::env::var_os("SKRINCHIK_FAKE_CAPTURE").is_some() {
        let off = Arc::new(AtomicBool::new(false));
        let (slot, off2) = (slot.clone(), off.clone());
        std::thread::spawn(move || pattern(&slot, &off2));
        return Ok(Source { stream: None, shared: None, pattern: Some(off) });
    }
    // For checks as well: a stream that is already shared, by its PipeWire node.
    let node = std::env::var("SKRINCHIK_RECORD_NODE").ok().and_then(|v| v.parse::<u32>().ok());
    let (shared, node, remote) = match node {
        Some(node) => (None, node, None),
        None => {
            let (shared, node, remote) = share()?;
            (Some(shared), node, Some(remote))
        }
    };
    let (on_frame, on_end) = (slot.clone(), slot.clone());
    let stream = pipewire::Stream::open(remote, node, Box::new(move |raw| on_frame.offer(raw)), Box::new(move |why| on_end.end(why)));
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
/// the session, the PipeWire node of the pictures and the connection to read them through.
fn share() -> Result<(Shared, u32, std::os::fd::OwnedFd), NoSource> {
    use ashpd::desktop::ResponseError;
    use ashpd::desktop::screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType};
    let res: Result<_, ashpd::Error> = pollster::block_on(async {
        let proxy = Screencast::new().await?;
        let session = proxy.create_session(Default::default()).await?;
        // what this system can share, and the mouse pointer drawn into the pictures if it can
        let kinds = proxy.available_source_types().await.unwrap_or(SourceType::MONITOR) & (SourceType::MONITOR | SourceType::WINDOW);
        let pointers = proxy.available_cursor_modes().await.unwrap_or(CursorMode::empty());
        let mut options = SelectSourcesOptions::default().set_multiple(false).set_sources(if kinds.is_empty() { SourceType::MONITOR } else { kinds });
        if pointers.contains(CursorMode::EMBEDDED) {
            options = options.set_cursor_mode(CursorMode::EMBEDDED);
        }
        proxy.select_sources(&session, options).await?.response()?;
        let streams = proxy.start(&session, None, Default::default()).await?.response()?;
        let node = streams.streams().first().map(|s| s.pipe_wire_node_id()).ok_or(ashpd::Error::NoResponse)?;
        let remote = proxy.open_pipe_wire_remote(&session, Default::default()).await?;
        Ok((Shared { _proxy: proxy, session }, node, remote))
    });
    res.map_err(|e| match e {
        ashpd::Error::Response(ResponseError::Cancelled) => NoSource::Cancelled,
        other => NoSource::Failed(trf("The system didn't share the screen: {}", &[&other])),
    })
}

/// Moving stripes, as pictures of a screen would come.
fn pattern(slot: &Slot, off: &AtomicBool) {
    let (w, h) = (640usize, 360usize);
    let mut data = vec![0u8; w * h * 4];
    let mut n = 0usize;
    while !off.load(Ordering::Relaxed) {
        for y in 0..h {
            for x in 0..w {
                let stripe = (x + n * 4) / 40 % 2 == 0;
                let p = &mut data[(y * w + x) * 4..][..4];
                p.copy_from_slice(&if stripe { [0xd6, 0x6f, 0x2b, 0xff] } else { [(y * 255 / h) as u8, 0xd3, 0xf6, 0xff] });
            }
        }
        slot.offer(&pipewire::Raw { data: &data, width: w, height: h, stride: w * 4, bgr: true });
        n += 1;
        std::thread::sleep(Duration::from_millis(1000 / FPS));
    }
}

// ------------------------------------------------------------ the recording itself

fn run(path: &Path, status: &Status, wake: &dyn Fn()) -> Outcome {
    let slot = Arc::new(Slot::default());
    let source = match open_source(&slot) {
        Ok(s) => s,
        Err(NoSource::Cancelled) => return Outcome::Cancelled,
        Err(NoSource::Failed(e)) => return Outcome::Failed(e),
    };
    status.phase.store(1, Ordering::Relaxed);
    wake();
    let mut writer = None;
    let mut end = 0;
    let problem = write(path, status, &slot, wake, &mut writer, &mut end).err();
    drop(source);
    status.phase.store(3, Ordering::Relaxed);
    wake();
    match (writer, problem) {
        (Some(w), problem) => match w.finish(end) {
            Ok(sum) => Outcome::Saved { path: path.to_path_buf(), millis: sum.millis, bytes: sum.bytes, problem },
            Err(e) => Outcome::Failed(problem.unwrap_or_else(|| trf("Couldn't save the recording: {}", &[&e]))),
        },
        (None, Some(problem)) => Outcome::Failed(problem),
        (None, None) => Outcome::Cancelled,
    }
}

/// Encodes and writes pictures until the recording is stopped or the pictures are over.
/// `writer` is the file, once there is one, and `end` the time the recording ends at.
fn write(path: &Path, status: &Status, slot: &Slot, wake: &dyn Fn(), writer: &mut Option<mp4::Writer>, end: &mut u64) -> Result<(), String> {
    let opened = Instant::now();
    let mut encoder: Option<codec::Encoder> = None;
    // the newest picture, kept to be written again while the screen stays the same
    let mut held: Option<Yuv> = None;
    let mut start: Option<Instant> = None;
    let (mut last, mut last_key, mut encoded) = (0u64, 0u64, opened);
    let tick_at = |start: Instant, at: Instant| (at.saturating_duration_since(start).as_secs_f64() * FPS as f64).round() as u64;
    let result = loop {
        if status.stop.load(Ordering::Relaxed) {
            break Ok(());
        }
        let (picture, ended) = slot.take(Duration::from_millis(100));
        let now = Instant::now();
        let at = match picture {
            Some((yuv, at)) => {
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
                let track = mp4::Track { width: yuv.width as u32, height: yuv.height as u32, timescale: TIMESCALE, sps: sps.to_vec(), pps: pps.to_vec(), created };
                let w = mp4::Writer::create(path, track).map_err(|e| trf("Couldn't write the recording: {}", &[&e]))?;
                status.phase.store(2, Ordering::Relaxed);
                wake();
                writer.insert(w)
            }
        };
        w.push(&packet.data, tick * 1000, packet.key).map_err(|e| trf("Couldn't write the recording: {}", &[&e]))?;
        if packet.key {
            last_key = tick;
        }
        (last, encoded) = (tick, now);
        status.millis.store(tick * 1000 / FPS, Ordering::Relaxed);
        status.bytes.store(w.bytes(), Ordering::Relaxed);
    };
    // the last picture is shown until the moment the recording ends
    if let Some(start) = start {
        *end = tick_at(start, Instant::now()).max(last + 1) * 1000;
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
        let raw = pipewire::Raw { data: &data, width: 4, height: 4, stride: 16, bgr: true };
        slot.offer(&raw);
        assert!(slot.lock().picture.is_some());
        // one waits already: the next is not taken, nor is one that comes right after it is fetched
        slot.offer(&raw);
        let (first, ended) = slot.take(Duration::ZERO);
        assert!(first.is_some() && ended.is_none());
        slot.offer(&raw);
        assert!(slot.take(Duration::ZERO).0.is_none());
        std::thread::sleep(MIN_GAP);
        slot.offer(&raw);
        assert!(slot.take(Duration::ZERO).0.is_some());
    }

    #[test]
    fn the_first_picture_sets_the_size_of_the_recording() {
        let slot = Slot::default();
        let big = vec![0u8; 8 * 6 * 4];
        slot.offer(&pipewire::Raw { data: &big, width: 8, height: 6, stride: 32, bgr: true });
        let (yuv, _) = slot.take(Duration::ZERO).0.unwrap();
        assert_eq!((yuv.width, yuv.height), (8, 6));
        slot.give_back(yuv);
        std::thread::sleep(MIN_GAP);
        // the window being recorded got smaller: the recording keeps its size
        let small = vec![0u8; 4 * 4 * 4];
        slot.offer(&pipewire::Raw { data: &small, width: 4, height: 4, stride: 16, bgr: true });
        let (yuv, _) = slot.take(Duration::ZERO).0.unwrap();
        assert_eq!((yuv.width, yuv.height), (8, 6));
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
    /// `SKRINCHIK_FAKE_CAPTURE` it records a screen that is already shared.
    #[test]
    #[ignore]
    fn a_recording_is_written() {
        let path = PathBuf::from(std::env::var("SKRINCHIK_TEST_OUT").expect("where to write"));
        let secs: u64 = std::env::var("SKRINCHIK_TEST_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(2);
        let rec = start(path.clone(), || {});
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
            }
            other => panic!("{other:?}"),
        }
    }
}
