//! The sound of a recording on Linux: what the computer plays and what the microphone
//! hears, read through the sound server of the desktop, and the sound of a recording played
//! back to it.
//!
//! The server is spoken to through the PulseAudio library, which a desktop of today uses to
//! reach PipeWire (its PulseAudio side) as well as PulseAudio itself. The library is loaded
//! when sound is first needed and is not linked into the program, as PipeWire is not (see
//! `pipewire`): the program starts and records pictures on a system without it.
//!
//! Each source is read on a thread of its own, from the source the server listens with by
//! default when the recording starts, or from the microphone that was chosen from the list of
//! them (`microphones`). What the computer plays is read from the "monitor" of the device it
//! plays through. The server is asked for the sound in the form the recording keeps it in
//! (48000 samples a second, left and right, as fractions) and converts what the device really
//! runs at. Nothing here waits on the server without a limit: every thread looks at what has
//! come now and then, and stops when it is told to.

use crate::sound::{BARS, Bars, CHANNELS, Line, Meter, RATE, Wave};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

/// Which sound a line carries.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Source {
    /// What the computer plays.
    System,
    /// What a microphone hears: the one with this name of `microphones`, or the one the
    /// system listens with by default.
    Microphone(Option<String>),
}

/// A microphone there is to choose.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Microphone {
    /// What the server knows the source by; it stays the same from one start to the next.
    pub id: String,
    /// What the user knows it by.
    pub name: String,
}

type Ptr = *mut c_void;

struct Api {
    _lib: libloading::Library,
    mainloop_new: unsafe extern "C" fn() -> Ptr,
    mainloop_free: unsafe extern "C" fn(Ptr),
    mainloop_get_api: unsafe extern "C" fn(Ptr) -> Ptr,
    mainloop_iterate: unsafe extern "C" fn(Ptr, c_int, *mut c_int) -> c_int,
    context_new: unsafe extern "C" fn(Ptr, *const c_char) -> Ptr,
    context_connect: unsafe extern "C" fn(Ptr, *const c_char, c_int, Ptr) -> c_int,
    context_get_state: unsafe extern "C" fn(Ptr) -> c_int,
    context_errno: unsafe extern "C" fn(Ptr) -> c_int,
    context_disconnect: unsafe extern "C" fn(Ptr),
    context_unref: unsafe extern "C" fn(Ptr),
    context_get_source_info_list: unsafe extern "C" fn(Ptr, SourceListed, Ptr) -> Ptr,
    operation_get_state: unsafe extern "C" fn(Ptr) -> c_int,
    operation_unref: unsafe extern "C" fn(Ptr),
    stream_new: unsafe extern "C" fn(Ptr, *const c_char, *const Spec, Ptr) -> Ptr,
    stream_connect_record: unsafe extern "C" fn(Ptr, *const c_char, *const Attr, c_int) -> c_int,
    stream_connect_playback: unsafe extern "C" fn(Ptr, *const c_char, *const Attr, c_int, Ptr, Ptr) -> c_int,
    stream_get_state: unsafe extern "C" fn(Ptr) -> c_int,
    stream_peek: unsafe extern "C" fn(Ptr, *mut *const c_void, *mut usize) -> c_int,
    stream_drop: unsafe extern "C" fn(Ptr) -> c_int,
    stream_writable_size: unsafe extern "C" fn(Ptr) -> usize,
    stream_write: unsafe extern "C" fn(Ptr, *const c_void, usize, Ptr, i64, c_int) -> c_int,
    stream_get_latency: unsafe extern "C" fn(Ptr, *mut u64, *mut c_int) -> c_int,
    stream_get_timing_info: unsafe extern "C" fn(Ptr) -> *const Timing,
    stream_flush: unsafe extern "C" fn(Ptr, Ptr, Ptr) -> Ptr,
    stream_disconnect: unsafe extern "C" fn(Ptr) -> c_int,
    stream_unref: unsafe extern "C" fn(Ptr),
    strerror: unsafe extern "C" fn(c_int) -> *const c_char,
}

// Only addresses of functions of a library that stays loaded.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

/// The library, loaded once and kept for as long as the program runs.
fn api() -> Result<&'static Api, String> {
    static API: OnceLock<Result<Api, String>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let lib = libloading::Library::new("libpulse.so.0").map_err(|e| e.to_string())?;
        macro_rules! sym {
            ($name:literal) => {
                *lib.get(concat!($name, "\0").as_bytes()).map_err(|e| e.to_string())?
            };
        }
        Ok(Api {
            mainloop_new: sym!("pa_mainloop_new"),
            mainloop_free: sym!("pa_mainloop_free"),
            mainloop_get_api: sym!("pa_mainloop_get_api"),
            mainloop_iterate: sym!("pa_mainloop_iterate"),
            context_new: sym!("pa_context_new"),
            context_connect: sym!("pa_context_connect"),
            context_get_state: sym!("pa_context_get_state"),
            context_errno: sym!("pa_context_errno"),
            context_disconnect: sym!("pa_context_disconnect"),
            context_unref: sym!("pa_context_unref"),
            context_get_source_info_list: sym!("pa_context_get_source_info_list"),
            operation_get_state: sym!("pa_operation_get_state"),
            operation_unref: sym!("pa_operation_unref"),
            stream_new: sym!("pa_stream_new"),
            stream_connect_record: sym!("pa_stream_connect_record"),
            stream_connect_playback: sym!("pa_stream_connect_playback"),
            stream_get_state: sym!("pa_stream_get_state"),
            stream_peek: sym!("pa_stream_peek"),
            stream_drop: sym!("pa_stream_drop"),
            stream_writable_size: sym!("pa_stream_writable_size"),
            stream_write: sym!("pa_stream_write"),
            stream_get_latency: sym!("pa_stream_get_latency"),
            stream_get_timing_info: sym!("pa_stream_get_timing_info"),
            stream_flush: sym!("pa_stream_flush"),
            stream_disconnect: sym!("pa_stream_disconnect"),
            stream_unref: sym!("pa_stream_unref"),
            strerror: sym!("pa_strerror"),
            _lib: lib,
        })
    })
    .as_ref()
    .map_err(|e| e.clone())
}

// ------------------------------------------------------------ the library's structures

/// `pa_sample_spec`.
#[repr(C)]
struct Spec {
    format: c_int,
    rate: u32,
    channels: u8,
}

/// `pa_buffer_attr`: sizes in bytes; all ones leaves one to the server.
#[repr(C)]
#[derive(Clone, Copy)]
struct Attr {
    maxlength: u32,
    tlength: u32,
    prebuf: u32,
    minreq: u32,
    fragsize: u32,
}

/// The start of `pa_timing_info`: the rest is not read here.
#[repr(C)]
struct Timing {
    timestamp: [i64; 2],
    synchronized_clocks: c_int,
    /// How long the device takes to make heard what it was handed, in millionths of a second.
    sink_usec: u64,
    source_usec: u64,
    /// How long the sound takes on its way to the server.
    transport_usec: u64,
}

/// The start of `pa_source_info`: the rest is not read here.
#[repr(C)]
struct SourceInfo {
    name: *const c_char,
    index: u32,
    description: *const c_char,
}

type SourceListed = unsafe extern "C" fn(Ptr, *const SourceInfo, c_int, Ptr);

// ------------------------------------------------------------ the numbers of its interface

/// Fractions of four bytes, the lowest byte first (`PA_SAMPLE_FLOAT32LE`).
const FLOAT32LE: c_int = 5;
const CONTEXT_NOAUTOSPAWN: c_int = 1;
const CONTEXT_READY: c_int = 4;
const CONTEXT_FAILED: c_int = 5;
const CONTEXT_TERMINATED: c_int = 6;
const STREAM_READY: c_int = 2;
const STREAM_FAILED: c_int = 3;
const STREAM_TERMINATED: c_int = 4;
const STREAM_INTERPOLATE_TIMING: c_int = 0x2;
const STREAM_AUTO_TIMING_UPDATE: c_int = 0x8;
const STREAM_ADJUST_LATENCY: c_int = 0x2000;
const OPERATION_RUNNING: c_int = 0;
const UNSET: u32 = u32::MAX;
/// The source a recording program gets what the default device plays from.
const DEFAULT_MONITOR: &str = "@DEFAULT_MONITOR@";

/// Bytes of one sample of each channel.
const BYTES: usize = CHANNELS * 4;

/// How long the server is waited for to answer, or a source to open.
const OPENING: Duration = Duration::from_secs(5);
/// How long the list of microphones is waited for: it is made while the window waits.
const LISTING: Duration = Duration::from_secs(2);
/// How often what has come is fetched.
const EVERY: Duration = Duration::from_millis(8);
/// How much sound the server hands over at a time: a hundredth of a second.
const PIECE: u32 = (RATE as usize / 100 * BYTES) as u32;

fn spec() -> Spec {
    Spec { format: FLOAT32LE, rate: RATE as u32, channels: CHANNELS as u8 }
}

/// A connection to the sound server, with the loop its answers come through. It is used
/// only on the thread that made it, which turns the loop now and then.
struct Server {
    api: &'static Api,
    main: Ptr,
    context: Ptr,
}

impl Server {
    /// Connects, waiting at most `within` for the server to be ready.
    fn connect(within: Duration) -> Result<Server, String> {
        let api = api()?;
        unsafe {
            let main = (api.mainloop_new)();
            if main.is_null() {
                return Err("the sound library did not start".into());
            }
            let name = CString::new(crate::APP_NAME).unwrap_or_default();
            let context = (api.context_new)((api.mainloop_get_api)(main), name.as_ptr());
            if context.is_null() {
                (api.mainloop_free)(main);
                return Err("the sound library did not start".into());
            }
            let server = Server { api, main, context };
            // a server is not started for the program: the desktop has one or there is none
            if (api.context_connect)(context, std::ptr::null(), CONTEXT_NOAUTOSPAWN, std::ptr::null_mut()) < 0 {
                return Err(server.why());
            }
            let until = Instant::now() + within;
            loop {
                server.turn();
                match (api.context_get_state)(context) {
                    CONTEXT_READY => return Ok(server),
                    CONTEXT_FAILED | CONTEXT_TERMINATED => return Err(server.why()),
                    _ if Instant::now() > until => return Err("the sound server did not answer".into()),
                    _ => std::thread::sleep(Duration::from_millis(2)),
                }
            }
        }
    }

    /// Lets the library do what has come to be done, without waiting for anything.
    fn turn(&self) {
        // a server that keeps sending is not followed for ever in one turn
        for _ in 0..64 {
            if unsafe { (self.api.mainloop_iterate)(self.main, 0, std::ptr::null_mut()) } <= 0 {
                break;
            }
        }
    }

    /// The server's own words for what went wrong last.
    fn why(&self) -> String {
        unsafe {
            let text = (self.api.strerror)((self.api.context_errno)(self.context));
            if text.is_null() { "the sound server refused".into() } else { CStr::from_ptr(text).to_string_lossy().into_owned() }
        }
    }

    /// Opens a stream of sound from the source `device` (its name; none for the default
    /// one), or to the default device when `play`, and waits for it to start.
    fn stream(&self, name: &str, device: Option<&str>, play: bool) -> Result<Stream, String> {
        let api = self.api;
        unsafe {
            let title = CString::new(name).unwrap_or_default();
            let raw = (api.stream_new)(self.context, title.as_ptr(), &spec(), std::ptr::null_mut());
            if raw.is_null() {
                return Err(self.why());
            }
            let stream = Stream { api, raw };
            let device = device.map(|d| CString::new(d).unwrap_or_default());
            let device = device.as_ref().map_or(std::ptr::null(), |d| d.as_ptr());
            let connected = if play {
                // room for a fifth of a second, started as soon as a hundredth is there
                let attr = Attr { maxlength: UNSET, tlength: PIECE * 20, prebuf: PIECE, minreq: UNSET, fragsize: UNSET };
                (api.stream_connect_playback)(raw, device, &attr, STREAM_INTERPOLATE_TIMING | STREAM_AUTO_TIMING_UPDATE, std::ptr::null_mut(), std::ptr::null_mut())
            } else {
                // handed over in small pieces, so that each is timed close to when it was heard
                let attr = Attr { maxlength: UNSET, tlength: UNSET, prebuf: UNSET, minreq: UNSET, fragsize: PIECE };
                (api.stream_connect_record)(raw, device, &attr, STREAM_ADJUST_LATENCY)
            };
            if connected < 0 {
                return Err(self.why());
            }
            let until = Instant::now() + OPENING;
            loop {
                self.turn();
                match (api.stream_get_state)(raw) {
                    STREAM_READY => return Ok(stream),
                    STREAM_FAILED | STREAM_TERMINATED => return Err(self.why()),
                    _ if Instant::now() > until => return Err("the device did not answer".into()),
                    _ => std::thread::sleep(Duration::from_millis(2)),
                }
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        unsafe {
            (self.api.context_disconnect)(self.context);
            (self.api.context_unref)(self.context);
            (self.api.mainloop_free)(self.main);
        }
    }
}

/// A stream of sound of a [`Server`], which has to outlive it.
struct Stream {
    api: &'static Api,
    raw: Ptr,
}

impl Stream {
    fn going(&self) -> bool {
        unsafe { (self.api.stream_get_state)(self.raw) == STREAM_READY }
    }

    /// Hands everything the server has ready to `each`, piece by piece, with the moment the
    /// piece was taken at. Says when the stream is over.
    fn fetch(&self, server: &Server, mut each: impl FnMut(&[f32], Instant)) -> Result<(), String> {
        let api = self.api;
        server.turn();
        if !self.going() {
            return Err(server.why());
        }
        let mut samples = Vec::new();
        loop {
            let (mut data, mut bytes) = (std::ptr::null::<c_void>(), 0usize);
            if unsafe { (api.stream_peek)(self.raw, &mut data, &mut bytes) } < 0 {
                return Err(server.why());
            }
            if bytes == 0 {
                return Ok(());
            }
            let now = Instant::now();
            samples.clear();
            if data.is_null() {
                // a hole: the server has nothing for this stretch
                samples.resize(bytes / 4, 0.0f32);
            } else {
                // the server's own memory, whose place is not promised to suit fractions
                let raw = unsafe { std::slice::from_raw_parts(data as *const u8, bytes) };
                samples.extend(raw.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])));
            }
            unsafe { (api.stream_drop)(self.raw) };
            samples.truncate(samples.len() / CHANNELS * CHANNELS);
            each(&samples, now);
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        unsafe {
            (self.api.stream_disconnect)(self.raw);
            (self.api.stream_unref)(self.raw);
        }
    }
}

/// The name of the source to open for `source`.
fn device(source: &Source) -> Option<&str> {
    match source {
        Source::System => Some(DEFAULT_MONITOR),
        Source::Microphone(name) => name.as_deref(),
    }
}

/// Opens the stream of `source` on `server`: a microphone that was chosen and is not there
/// any more gives way to the one there is.
fn open_source(server: &Server, source: &Source) -> Result<Stream, String> {
    let name = match source {
        Source::System => "Sound of the computer",
        Source::Microphone(_) => "Microphone",
    };
    match server.stream(name, device(source), false) {
        Err(_) if matches!(source, Source::Microphone(Some(_))) => server.stream(name, None, false),
        other => other,
    }
}

// ------------------------------------------------------------ the microphones

unsafe extern "C" fn source_listed(_context: Ptr, info: *const SourceInfo, eol: c_int, data: Ptr) {
    if eol != 0 || info.is_null() || data.is_null() {
        return;
    }
    let found = unsafe { &mut *(data as *mut Vec<Microphone>) };
    let text = |p: *const c_char| if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() };
    let (id, name) = unsafe { (text((*info).name), text((*info).description)) };
    if let Some(m) = microphone(id, name) {
        found.push(m);
    }
}

/// A source of the server as a microphone to choose: the monitor of a device that plays
/// (what the computer plays) is not one.
fn microphone(id: String, name: String) -> Option<Microphone> {
    if id.is_empty() || id.ends_with(".monitor") {
        return None;
    }
    Some(Microphone { name: if name.is_empty() { id.clone() } else { name }, id })
}

/// The microphones that are plugged in and turned on, as the server lists them; none when
/// there is no server to ask.
pub fn microphones() -> Vec<Microphone> {
    let Ok(server) = Server::connect(LISTING) else { return Vec::new() };
    let api = server.api;
    let mut found: Vec<Microphone> = Vec::new();
    unsafe {
        let op = (api.context_get_source_info_list)(server.context, source_listed, &mut found as *mut Vec<Microphone> as Ptr);
        if op.is_null() {
            return Vec::new();
        }
        let until = Instant::now() + LISTING;
        while (api.operation_get_state)(op) == OPERATION_RUNNING && Instant::now() < until {
            server.turn();
            std::thread::sleep(Duration::from_millis(2));
        }
        // the list is filled only while the loop is turned, which it is no more
        (api.operation_unref)(op);
    }
    found
}

// ------------------------------------------------------------ reading sound for a recording

/// Sources of sound that are being read. Dropping it ends the reading.
pub struct Capture {
    stop: Arc<AtomicBool>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // none of them waits on the server for longer than a moment
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// Starts reading `sources`. Gives what keeps the reading going, a line for each source that
/// opened, and for each that did not, why.
pub fn open(sources: &[Source]) -> (Capture, Vec<Line>, Vec<(Source, String)>) {
    let stop = Arc::new(AtomicBool::new(false));
    let (mut threads, mut lines, mut failed) = (Vec::new(), Vec::new(), Vec::new());
    for source in sources {
        let (line, stop, (tx, opened)) = (Line::default(), stop.clone(), mpsc::channel());
        let (into, source) = (line.clone(), source.clone());
        let of = source.clone();
        let thread = std::thread::Builder::new().name("sound".into()).spawn(move || read(&of, &into, &stop, &tx));
        match (thread, opened.recv_timeout(OPENING * 2 + Duration::from_secs(1))) {
            (Ok(t), Ok(Ok(()))) => {
                threads.push(t);
                lines.push(line);
            }
            (Ok(t), Ok(Err(why))) => {
                let _ = t.join();
                failed.push((source, why));
            }
            // the thread gives up on its own a moment later
            (Ok(_), Err(_)) => failed.push((source, "the device did not answer".into())),
            (Err(e), _) => failed.push((source, e.to_string())),
        }
    }
    (Capture { stop, threads }, lines, failed)
}

/// Reads one source into `line` until `stop` is set, having said through `opened` whether
/// it could be opened.
fn read(source: &Source, line: &Line, stop: &AtomicBool, opened: &mpsc::Sender<Result<(), String>>) {
    let server = match Server::connect(OPENING) {
        Ok(s) => s,
        Err(e) => {
            let _ = opened.send(Err(e));
            return;
        }
    };
    let stream = match open_source(&server, source) {
        Ok(s) => s,
        Err(e) => {
            let _ = opened.send(Err(e));
            return;
        }
    };
    let _ = opened.send(Ok(()));
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(EVERY);
        // a device that was unplugged: the line stays silent from here on
        if stream.fetch(&server, |samples, now| line.push(samples, now)).is_err() {
            break;
        }
    }
}

// ------------------------------------------------------------ a microphone listened to

/// Starts listening to a microphone (see [`Meter::of`]), and calls `wake` whenever there is
/// more of its wave to show, or a word about why there is none.
pub fn listen(of: Option<String>, wake: impl Fn() + Send + 'static) -> Meter {
    let meter = Meter { of: of.clone(), wave: Arc::default(), stop: Arc::default() };
    let (wave, stop) = (meter.wave.clone(), meter.stop.clone());
    let say = |wave: &Mutex<Wave>, why: String| wave.lock().unwrap_or_else(|e| e.into_inner()).problem = Some(why);
    let thread = std::thread::Builder::new().name("microphone".into()).spawn(move || {
        let opened = Server::connect(OPENING).and_then(|server| {
            let stream = open_source(&server, &Source::Microphone(of))?;
            let mut bars = Bars::default();
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(EVERY);
                let mut more = false;
                // a microphone that was unplugged
                stream.fetch(&server, |samples, _| {
                    bars.take(samples, |bar| {
                        let mut wave = wave.lock().unwrap_or_else(|e| e.into_inner());
                        if wave.bars.len() == BARS {
                            wave.bars.pop_front();
                        }
                        wave.bars.push_back(bar);
                        more = true;
                    })
                })?;
                if more {
                    wake();
                }
            }
            Ok(())
        });
        if let Err(why) = opened {
            say(&wave, why);
            wake();
        }
    });
    if let Err(e) = thread {
        say(&meter.wave, e.to_string());
    }
    meter
}

// ------------------------------------------------------------ playing a recording

/// Nothing has to be set up on a thread before sound is played on Linux; Windows has its
/// objects for sound.
pub struct Com;

impl Com {
    pub fn new() -> Com {
        Com
    }
}

/// The device the server plays sound through by default, being played to: what is handed
/// to it is heard a moment later. It is used only on the thread that opened it.
pub struct Speaker {
    // closed in this order: the stream, then the connection it was made on
    stream: Stream,
    server: Server,
    /// How many samples it takes from the moment one is played on to the moment it is
    /// heard, beside those that wait their turn, as the server says.
    pub latency: u64,
}

impl Speaker {
    /// Opens the device, still silent: the first sound handed over starts it.
    pub fn open() -> Result<Speaker, String> {
        let server = Server::connect(OPENING)?;
        let stream = server.stream("Recording", None, true)?;
        Ok(Speaker { stream, server, latency: 0 })
    }

    /// How many more samples there is room for now.
    pub fn free(&self) -> u64 {
        self.server.turn();
        match unsafe { (self.server.api.stream_writable_size)(self.stream.raw) } {
            usize::MAX => 0,
            n => (n / BYTES) as u64,
        }
    }

    /// How many samples (of each channel) were handed over and are not heard yet: the
    /// server knows of them only a moment after it began to play.
    fn unheard(&self) -> u64 {
        self.server.turn();
        let (mut micros, mut negative) = (0u64, 0);
        if unsafe { (self.server.api.stream_get_latency)(self.stream.raw, &mut micros, &mut negative) } < 0 || negative != 0 {
            return 0;
        }
        micros * RATE / 1_000_000
    }

    /// How many samples (of each channel) were handed over and are not played yet.
    pub fn waiting(&self) -> u64 {
        self.unheard().saturating_sub(self.latency)
    }

    /// Hands sound over to be heard after what waits: samples of the left and the right
    /// channel in turn, no more than there is room for.
    pub fn play(&mut self, pcm: &[f32]) -> Result<(), String> {
        if !self.stream.going() {
            return Err(self.server.why());
        }
        let frames = (pcm.len() / CHANNELS).min(self.free() as usize);
        if frames > 0 {
            let bytes: Vec<u8> = pcm[..frames * CHANNELS].iter().flat_map(|s| s.to_le_bytes()).collect();
            // the library copies the sound before this returns
            if unsafe { (self.server.api.stream_write)(self.stream.raw, bytes.as_ptr() as *const c_void, bytes.len(), std::ptr::null_mut(), 0, 0) } < 0 {
                return Err(self.server.why());
            }
        }
        // the way from the server to the ear, as the server last told it
        let timing = unsafe { (self.server.api.stream_get_timing_info)(self.stream.raw) };
        if !timing.is_null() {
            let micros = unsafe { (*timing).sink_usec + (*timing).transport_usec };
            self.latency = (micros * RATE / 1_000_000).min(RATE / 4);
        }
        Ok(())
    }

    /// Falls silent at once, and forgets what waits to be heard.
    pub fn hush(&mut self) {
        unsafe {
            let op = (self.server.api.stream_flush)(self.stream.raw, std::ptr::null_mut(), std::ptr::null_mut());
            if !op.is_null() {
                (self.server.api.operation_unref)(op);
            }
        }
        self.server.turn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_monitor_of_a_device_that_plays_is_no_microphone() {
        let m = |id: &str, name: &str| microphone(id.into(), name.into());
        assert_eq!(m("alsa_output.pci-0000_00_1f.3.analog-stereo.monitor", "Monitor of Built-in Audio"), None);
        assert_eq!(m("", "Nameless"), None);
        let mic = m("alsa_input.usb-Blue_Yeti-00.analog-stereo", "Yeti Stereo Microphone").unwrap();
        assert_eq!((mic.id.as_str(), mic.name.as_str()), ("alsa_input.usb-Blue_Yeti-00.analog-stereo", "Yeti Stereo Microphone"));
        // a source without a description is shown by its name
        assert_eq!(m("bluez_input.headset", "").unwrap().name, "bluez_input.headset");
    }

    #[test]
    fn the_sound_is_asked_for_as_the_recording_keeps_it() {
        // a hundredth of a second of left and right, four bytes each
        assert_eq!(PIECE, 480 * 8);
        assert_eq!(std::mem::size_of::<Spec>(), 12);
        assert_eq!(std::mem::size_of::<Attr>(), 20);
        assert_eq!(device(&Source::System), Some(DEFAULT_MONITOR));
        assert_eq!(device(&Source::Microphone(None)), None);
        assert_eq!(device(&Source::Microphone(Some("mic".into()))), Some("mic"));
    }

    /// Listens to the microphone of this computer for a second and prints its wave:
    /// `cargo test linsound -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn the_microphone_of_this_computer_is_listened_to() {
        let (tx, woken) = mpsc::channel();
        let meter = listen(None, move || {
            let _ = tx.send(());
        });
        std::thread::sleep(Duration::from_millis(1200));
        assert_eq!(meter.problem(), None);
        let bars = meter.bars(BARS);
        println!("{} bars, woken {} times: {}", bars.len(), woken.try_iter().count(), bars.iter().map(|b| format!("{b:.2}")).collect::<Vec<_>>().join(" "));
        assert!((25..=40).contains(&bars.len()), "{} bars in 1.2 seconds", bars.len());
    }

    /// Reads the sound of the system and the microphone of this computer for a second:
    /// `cargo test linsound -- --ignored --nocapture`. Says what opened, how far apart the
    /// pieces came and how loud what came was (play something meanwhile to hear of more than
    /// the microphone).
    #[test]
    #[ignore]
    fn the_sound_of_this_computer_is_read() {
        let found = microphones();
        for m in &found {
            println!("a microphone: {} ({})", m.name, m.id);
        }
        // a microphone that is not there gives way to the default one
        let mut sources = vec![Source::System, Source::Microphone(None), Source::Microphone(Some("no-such-microphone".into()))];
        sources.extend(found.first().map(|m| Source::Microphone(Some(m.id.clone()))));
        let (capture, lines, failed) = open(&sources);
        println!("{} of {} sources opened", lines.len(), sources.len());
        for (source, why) in &failed {
            println!("{source:?} did not open: {why}");
        }
        assert!(failed.is_empty(), "{failed:?}");
        let mut mixer = crate::sound::Mixer::new(lines).unwrap();
        let t0 = Instant::now();
        mixer.begin(t0);
        std::thread::sleep(Duration::from_millis(1200));
        let (mut dec, mut pcm, mut all) = (crate::sound::Decoder::new().unwrap(), Vec::new(), Vec::new());
        mixer.run(t0 + Duration::from_secs(1), |p, _| all.push(p.to_vec())).unwrap();
        for p in &all {
            dec.decode(p, &mut pcm).unwrap();
        }
        drop(capture);
        let peak = pcm.iter().fold(0f32, |m, s| m.max(s.abs()));
        println!("{} packets, the loudest sample {peak:.4}", all.len());
        assert_eq!(all.len(), 50);
    }

    /// How often a source of this computer hands its sound over: the pieces have to be
    /// much shorter than the mixer stays behind the clock.
    #[test]
    #[ignore]
    fn the_sound_comes_in_small_pieces() {
        let server = Server::connect(OPENING).unwrap();
        for source in [Source::System, Source::Microphone(None)] {
            let stream = open_source(&server, &source).unwrap();
            let (t0, mut last, mut longest, mut count) = (Instant::now(), None::<Instant>, Duration::ZERO, 0);
            while t0.elapsed() < Duration::from_secs(1) {
                std::thread::sleep(EVERY);
                stream
                    .fetch(&server, |samples, now| {
                        count += samples.len() / CHANNELS;
                        if let Some(l) = last {
                            longest = longest.max(now - l);
                        }
                        last = Some(now);
                    })
                    .unwrap();
            }
            println!("{source:?}: {count} samples, the longest wait between pieces {longest:?}");
            assert!(longest < crate::sound::BEHIND / 2, "{source:?}: {longest:?}");
        }
    }

    /// Plays a tone of a second out loud through the default device, as a recording is
    /// played: `cargo test linsound -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn a_tone_is_played() {
        let mut speaker = Speaker::open().unwrap();
        let (t0, mut sent) = (Instant::now(), 0usize);
        while t0.elapsed() < Duration::from_secs(1) {
            let count = (RATE * 60 / 1000 + speaker.latency).saturating_sub(speaker.waiting()).min(speaker.free()) as usize;
            let pcm: Vec<f32> = (sent..sent + count).flat_map(|i| [(i as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin() * 0.1; CHANNELS]).collect();
            speaker.play(&pcm).unwrap();
            sent += count;
            std::thread::sleep(Duration::from_millis(10));
        }
        println!("{sent} samples handed over in a second, {} waiting, latency {}", speaker.waiting(), speaker.latency);
        assert!((RATE as usize * 9 / 10..RATE as usize * 13 / 10).contains(&sent), "{sent}");
        speaker.hush();
    }
}
