//! The sound of a recording on macOS: what the computer plays and what the microphone
//! hears, and the sound of a recording that is played back.
//!
//! What the computer plays comes from ScreenCaptureKit (macOS 13 and later), which needs only
//! the permission the pictures need as well. The microphone is read and the speaker played to
//! through the audio queues of the system (AudioToolbox), which convert between the form the
//! recording keeps sound in (48000 samples a second, as fractions) and what the device runs
//! at. The user is asked by the system before a microphone is heard for the first time.

use crate::sound::{BARS, Bars, CHANNELS, Line, Meter, RATE, Wave};
use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, Bool, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send, sel};
use objc2_core_audio_types::{AudioBuffer, AudioBufferList};
use objc2_core_foundation::{CFRetained, CFString};
use objc2_core_media::{CMBlockBuffer, CMSampleBuffer, CMTime};
use objc2_foundation::{NSArray, NSError, NSObject, NSString};
use objc2_screen_capture_kit::*;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::ptr::{NonNull, null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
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
    /// What the system knows the device by; it stays the same from one start to the next.
    pub id: String,
    /// What the user knows it by.
    pub name: String,
}

// ------------------------------------------------------------ the system's own calls

/// How sound is laid out, as Core Audio describes it.
#[repr(C)]
#[derive(Clone, Copy)]
struct Format {
    rate: f64,
    id: u32,
    flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels: u32,
    bits: u32,
    reserved: u32,
}

impl Format {
    /// Fractions of 32 bits, the channels in turn.
    fn of(channels: usize) -> Format {
        let bytes = channels as u32 * 4;
        // 1: fractions, 8: packed
        Format { rate: RATE as f64, id: code(b"lpcm"), flags: 1 | 8, bytes_per_packet: bytes, frames_per_packet: 1, bytes_per_frame: bytes, channels: channels as u32, bits: 32, reserved: 0 }
    }
}

/// A piece of sound on its way to or from a queue.
#[repr(C)]
struct Piece {
    capacity: u32,
    data: *mut c_void,
    size: u32,
    user: *mut c_void,
    packet_capacity: u32,
    packets: *mut c_void,
    packet_count: u32,
}

/// Which property of a device is asked for.
#[repr(C)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

type Queue = *mut c_void;
type Heard = extern "C" fn(*mut c_void, Queue, *mut Piece, *const c_void, u32, *const c_void);
type Played = extern "C" fn(*mut c_void, Queue, *mut Piece);

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioQueueNewInput(format: *const Format, each: Heard, user: *mut c_void, run_loop: *const c_void, mode: *const c_void, flags: u32, out: *mut Queue) -> i32;
    fn AudioQueueNewOutput(format: *const Format, each: Played, user: *mut c_void, run_loop: *const c_void, mode: *const c_void, flags: u32, out: *mut Queue) -> i32;
    fn AudioQueueAllocateBuffer(queue: Queue, size: u32, out: *mut *mut Piece) -> i32;
    fn AudioQueueEnqueueBuffer(queue: Queue, piece: *mut Piece, packets: u32, descriptions: *const c_void) -> i32;
    fn AudioQueueSetProperty(queue: Queue, id: u32, data: *const c_void, size: u32) -> i32;
    fn AudioQueueStart(queue: Queue, at: *const c_void) -> i32;
    fn AudioQueueStop(queue: Queue, at_once: u8) -> i32;
    fn AudioQueueDispose(queue: Queue, at_once: u8) -> i32;
}

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyDataSize(object: u32, address: *const Address, size: u32, qualifier: *const c_void, out: *mut u32) -> i32;
    fn AudioObjectGetPropertyData(object: u32, address: *const Address, size: u32, qualifier: *const c_void, len: *mut u32, out: *mut c_void) -> i32;
}

// asks whether the program may listen to a microphone
#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {
    static AVMediaTypeAudio: &'static NSString;
}

/// Core Audio names things by numbers that spell four letters.
const fn code(letters: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*letters)
}

/// What went wrong, by the number the system gives for it.
fn failed(status: i32) -> String {
    let letters = status.to_be_bytes();
    if letters.iter().all(|b| b.is_ascii_graphic()) { format!("Core Audio: {}", String::from_utf8_lossy(&letters)) } else { format!("Core Audio: {status}") }
}

fn check(status: i32) -> Result<(), String> {
    if status == 0 { Ok(()) } else { Err(failed(status)) }
}

// ------------------------------------------------------------ the devices

/// The system itself, among the objects of Core Audio.
const SYSTEM: u32 = 1;
const GLOBAL: u32 = code(b"glob");
const INPUT: u32 = code(b"inpt");
const OUTPUT: u32 = code(b"outp");

fn property_size(object: u32, selector: &[u8; 4], scope: u32) -> usize {
    let mut size = 0u32;
    let got = unsafe { AudioObjectGetPropertyDataSize(object, &Address { selector: code(selector), scope, element: 0 }, 0, null(), &mut size) };
    if got == 0 { size as usize } else { 0 }
}

/// A property that is a number.
fn property(object: u32, selector: &[u8; 4], scope: u32) -> Option<u32> {
    let (mut v, mut size) = (0u32, 4u32);
    let got = unsafe { AudioObjectGetPropertyData(object, &Address { selector: code(selector), scope, element: 0 }, 0, null(), &mut size, (&mut v as *mut u32).cast()) };
    (got == 0 && size == 4).then_some(v)
}

/// A property that is a text.
fn property_text(object: u32, selector: &[u8; 4]) -> Option<String> {
    let (mut v, mut size) = (null_mut::<CFString>(), size_of::<*mut CFString>() as u32);
    let got = unsafe { AudioObjectGetPropertyData(object, &Address { selector: code(selector), scope: GLOBAL, element: 0 }, 0, null(), &mut size, (&mut v as *mut *mut CFString).cast()) };
    if got != 0 {
        return None;
    }
    // the text is handed over to be let go of here
    NonNull::new(v).map(|v| unsafe { CFRetained::from_raw(v) }.to_string())
}

/// The microphones that are plugged in, as the system lists them.
pub fn microphones() -> Vec<Microphone> {
    let mut devices = vec![0u32; property_size(SYSTEM, b"dev#", GLOBAL) / 4];
    let mut size = (devices.len() * 4) as u32;
    let address = Address { selector: code(b"dev#"), scope: GLOBAL, element: 0 };
    if devices.is_empty() || unsafe { AudioObjectGetPropertyData(SYSTEM, &address, 0, null(), &mut size, devices.as_mut_ptr().cast()) } != 0 {
        return Vec::new();
    }
    devices.truncate(size as usize / 4);
    devices
        .into_iter()
        // a device that hears has streams of input; some are there only for other programs
        .filter(|d| property_size(*d, b"stm#", INPUT) > 0 && property(*d, b"hidn", GLOBAL) != Some(1))
        .filter_map(|d| {
            let id = property_text(d, b"uid ")?;
            Some(Microphone { name: property_text(d, b"lnam").filter(|n| !n.is_empty()).unwrap_or_else(|| id.clone()), id })
        })
        .collect()
}

/// Whether the user lets the program listen to a microphone. The system asks the user the
/// first time; the answer is waited for.
fn allowed() -> Result<(), String> {
    let refused = || Err(crate::i18n::tr("allow Skrinchik in System Settings → Privacy & Security → Microphone").to_string());
    let Some(device) = AnyClass::get(c"AVCaptureDevice") else { return Ok(()) };
    let status: isize = unsafe { msg_send![device, authorizationStatusForMediaType: AVMediaTypeAudio] };
    match status {
        // not asked yet
        0 => {
            let (tx, rx) = mpsc::sync_channel(1);
            let answer = RcBlock::new(move |yes: Bool| {
                let _ = tx.try_send(yes.as_bool());
            });
            let _: () = unsafe { msg_send![device, requestAccessForMediaType: AVMediaTypeAudio, completionHandler: &*answer] };
            if rx.recv_timeout(Duration::from_secs(60)).unwrap_or(false) { Ok(()) } else { refused() }
        }
        3 => Ok(()),
        _ => refused(),
    }
}

// ------------------------------------------------------------ the microphone

/// Samples in a piece of sound on its way: a hundredth of a second.
const PIECE: usize = RATE as usize / 100;

/// A microphone being listened to. Dropping it ends that.
struct Ear {
    queue: Queue,
    /// What the system calls with every piece; it lives until the queue is gone.
    each: *mut Each,
}

struct Each {
    take: Box<dyn FnMut(&[f32], Instant) + Send>,
    /// Both channels of a piece, which comes as one.
    both: Vec<f32>,
}

extern "C" fn heard(user: *mut c_void, queue: Queue, piece: *mut Piece, _: *const c_void, _: u32, _: *const c_void) {
    let now = Instant::now();
    unsafe {
        let each = &mut *(user as *mut Each);
        let samples = std::slice::from_raw_parts((*piece).data as *const f32, (*piece).size as usize / 4);
        each.both.clear();
        each.both.extend(samples.iter().flat_map(|s| [*s; CHANNELS]));
        (each.take)(&each.both, now);
        AudioQueueEnqueueBuffer(queue, piece, 0, null());
    }
}

// used by one thread at a time; the system lets any thread end a queue
unsafe impl Send for Ear {}

impl Ear {
    /// Listens to a microphone, and hands what it hears to `take` on a thread of the system.
    fn open(of: Option<&str>, take: Box<dyn FnMut(&[f32], Instant) + Send>) -> Result<Ear, String> {
        allowed()?;
        // there may be no microphone at all
        if property(SYSTEM, b"dIn ", GLOBAL).is_none_or(|d| d == 0) {
            return Err(crate::i18n::tr("there is no microphone").into());
        }
        let each = Box::into_raw(Box::new(Each { take, both: Vec::new() }));
        let mut ear = Ear { queue: null_mut(), each };
        unsafe {
            check(AudioQueueNewInput(&Format::of(1), heard, each.cast(), null(), null(), 0, &mut ear.queue))?;
            // a microphone that was chosen and is not there any more: the one there is
            if let Some(id) = of.filter(|id| microphones().iter().any(|m| m.id == *id)) {
                let id = CFString::from_str(id);
                let id: *const CFString = &*id;
                check(AudioQueueSetProperty(ear.queue, code(b"aqcd"), (&id as *const *const CFString).cast(), size_of::<*const CFString>() as u32))?;
            }
            for _ in 0..8 {
                let mut piece = null_mut();
                check(AudioQueueAllocateBuffer(ear.queue, (PIECE * 4) as u32, &mut piece))?;
                check(AudioQueueEnqueueBuffer(ear.queue, piece, 0, null()))?;
            }
            check(AudioQueueStart(ear.queue, null()))?;
        }
        Ok(ear)
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        unsafe {
            if !self.queue.is_null() {
                // both wait until the system calls nothing any more
                AudioQueueStop(self.queue, 1);
                AudioQueueDispose(self.queue, 1);
            }
            drop(Box::from_raw(self.each));
        }
    }
}

// ------------------------------------------------------------ the sound of the computer

define_class!(
    // what ScreenCaptureKit hands the sound to
    #[unsafe(super(NSObject))]
    #[ivars = Line]
    struct Output;

    unsafe impl NSObjectProtocol for Output {}

    unsafe impl SCStreamOutput for Output {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn output(&self, _stream: &SCStream, sample: &CMSampleBuffer, kind: SCStreamOutputType) {
            if kind == SCStreamOutputType::Audio {
                let now = Instant::now();
                if let Some(samples) = samples_of(sample) {
                    self.ivars().push(&samples, now);
                }
            }
        }
    }
);

/// The samples the system hands over, left and right in turn.
fn samples_of(sample: &CMSampleBuffer) -> Option<Vec<f32>> {
    /// The list as the system fills it in, with room for a buffer for each channel.
    #[repr(C)]
    struct Two {
        list: AudioBufferList,
        _second: AudioBuffer,
    }
    unsafe {
        let mut two: Two = std::mem::zeroed();
        let mut block: *mut CMBlockBuffer = null_mut();
        let got = sample.audio_buffer_list_with_retained_block_buffer(null_mut(), &mut two.list, size_of::<Two>(), None, None, 0, &mut block);
        // it holds the memory of the samples until it is let go of
        let _block = NonNull::new(block).map(|b| CFRetained::from_raw(b));
        if got != 0 {
            return None;
        }
        let first = (&raw const two.list.mBuffers).cast::<AudioBuffer>();
        let channel = |n: usize| {
            let b = &*first.add(n);
            (!b.mData.is_null()).then(|| (std::slice::from_raw_parts(b.mData as *const f32, b.mDataByteSize as usize / 4), b.mNumberChannels as usize))
        };
        match two.list.mNumberBuffers {
            1 => channel(0).map(|(s, n)| in_turn(s, s, n.max(1))),
            2 => {
                let ((left, _), (right, _)) = (channel(0)?, channel(1)?);
                Some(in_turn(left, right, 1))
            }
            _ => None,
        }
    }
}

/// Left and right in turn, of two channels that lie apart (`step` is 1), or of one buffer
/// given twice in which `step` channels already are in turn.
fn in_turn(left: &[f32], right: &[f32], step: usize) -> Vec<f32> {
    let second = usize::from(step > 1);
    left.chunks_exact(step).zip(right.chunks_exact(step)).flat_map(|(l, r)| [l[0], r[second]]).collect()
}

/// The sound the computer plays, being read. Dropping it ends the reading.
struct Loop {
    stream: Retained<SCStream>,
    _output: Retained<Output>,
}

// used by one thread at a time; the system lets any thread end a stream
unsafe impl Send for Loop {}

impl Loop {
    fn open(line: Line) -> Result<Loop, String> {
        let how = unsafe { SCStreamConfiguration::new() };
        if !how.respondsToSelector(sel!(setCapturesAudio:)) {
            return Err(crate::i18n::tr("this takes macOS 13 or later").into());
        }
        if let Some(why) = crate::maccap::refused() {
            return Err(why);
        }
        let content = crate::maccap::shareable()?;
        let output = Output::alloc().set_ivars(line);
        let output: Retained<Output> = unsafe { msg_send![super(output), init] };
        let stream = unsafe {
            let screen = content.displays().firstObject().ok_or("the system gave no list of screens")?;
            let filter = SCContentFilter::initWithDisplay_excludingWindows(SCContentFilter::alloc(), &screen, &NSArray::new());
            // sound comes only beside pictures: they are as small and as few as can be
            how.setWidth(2);
            how.setHeight(2);
            how.setMinimumFrameInterval(CMTime::new(1, 1));
            how.setCapturesAudio(true);
            how.setSampleRate(RATE as isize);
            how.setChannelCount(CHANNELS as isize);
            let stream = SCStream::initWithFilter_configuration_delegate(SCStream::alloc(), &filter, &how, None);
            let queue = DispatchQueue::new("skrinchik.sound", None);
            for kind in [SCStreamOutputType::Audio, SCStreamOutputType::Screen] {
                stream.addStreamOutput_type_sampleHandlerQueue_error(ProtocolObject::from_ref(&*output), kind, Some(&queue)).map_err(|e| e.localizedDescription().to_string())?;
            }
            stream
        };
        let (tx, rx) = mpsc::sync_channel(1);
        let started = RcBlock::new(move |error: *mut NSError| {
            let _ = tx.try_send(unsafe { error.as_ref() }.map(|e| e.localizedDescription().to_string()));
        });
        unsafe { stream.startCaptureWithCompletionHandler(Some(&started)) };
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(None) => Ok(Loop { stream, _output: output }),
            Ok(Some(why)) => Err(why),
            Err(_) => {
                crate::maccap::stop(&stream);
                Err("the device did not answer".into())
            }
        }
    }
}

impl Drop for Loop {
    fn drop(&mut self) {
        crate::maccap::stop(&self.stream);
    }
}

// ------------------------------------------------------------ for a recording

/// Sources of sound that are being read. Dropping it ends the reading.
#[derive(Default)]
pub struct Capture {
    _ears: Vec<Ear>,
    _loops: Vec<Loop>,
}

/// Starts reading `sources`. Gives what keeps the reading going, a line for each source that
/// opened, and for each that did not, why.
pub fn open(sources: &[Source]) -> (Capture, Vec<Line>, Vec<(Source, String)>) {
    let (mut capture, mut lines, mut failed) = (Capture::default(), Vec::new(), Vec::new());
    for source in sources {
        let line = Line::default();
        let into = line.clone();
        let opened = match source {
            Source::System => Loop::open(into).map(|l| capture._loops.push(l)),
            Source::Microphone(of) => Ear::open(of.as_deref(), Box::new(move |samples, now| into.push(samples, now))).map(|e| capture._ears.push(e)),
        };
        match opened {
            Ok(()) => lines.push(line),
            Err(why) => failed.push((source.clone(), why)),
        }
    }
    (capture, lines, failed)
}

/// Starts listening to a microphone (see [`Meter::of`]), and calls `wake` whenever there is
/// more of its wave to show, or a word about why there is none.
pub fn listen(of: Option<String>, wake: impl Fn() + Send + 'static) -> Meter {
    fn lock(wave: &Mutex<Wave>) -> MutexGuard<'_, Wave> {
        wave.lock().unwrap_or_else(|e| e.into_inner())
    }
    let meter = Meter { of: of.clone(), wave: Arc::default(), stop: Arc::default() };
    let (wave, stop) = (meter.wave.clone(), meter.stop.clone());
    let thread = std::thread::Builder::new().name("microphone".into()).spawn(move || {
        let more = Arc::new(AtomicBool::new(false));
        let (mut bars, into, news) = (Bars::default(), wave.clone(), more.clone());
        let ear = Ear::open(
            of.as_deref(),
            Box::new(move |samples, _| {
                bars.take(samples, |bar| {
                    let mut wave = lock(&into);
                    if wave.bars.len() == BARS {
                        wave.bars.pop_front();
                    }
                    wave.bars.push_back(bar);
                    news.store(true, Ordering::Relaxed);
                })
            }),
        );
        match ear {
            Ok(_ear) => {
                while !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(8));
                    if more.swap(false, Ordering::Relaxed) {
                        wake();
                    }
                }
            }
            Err(why) => {
                lock(&wave).problem = Some(why);
                wake();
            }
        }
    });
    if let Err(e) = thread {
        lock(&meter.wave).problem = Some(e.to_string());
    }
    meter
}

// ------------------------------------------------------------ playing back

/// Nothing has to be agreed with macOS before sound is used on a thread; on Windows it has.
pub struct Com;

impl Com {
    pub fn new() -> Com {
        Com
    }
}

/// How many pieces the system holds at a time.
const PIECES: usize = 3;
/// How many samples may wait their turn: a fifth of a second.
const ROOM: u64 = RATE / 5;

/// What waits to be played, left and right in turn.
#[derive(Default)]
struct Waiting {
    samples: VecDeque<f32>,
    /// Pieces that were played are filled anew.
    going: bool,
}

fn waiting(w: &Mutex<Waiting>) -> MutexGuard<'_, Waiting> {
    w.lock().unwrap_or_else(|e| e.into_inner())
}

/// Fills a piece with what waits, and with silence where nothing does.
unsafe fn fill(w: &mut Waiting, piece: *mut Piece) {
    unsafe {
        let out = std::slice::from_raw_parts_mut((*piece).data as *mut f32, PIECE * CHANNELS);
        out.iter_mut().for_each(|s| *s = w.samples.pop_front().unwrap_or(0.0));
        (*piece).size = (PIECE * CHANNELS * 4) as u32;
    }
}

extern "C" fn played(user: *mut c_void, queue: Queue, piece: *mut Piece) {
    unsafe {
        let mut w = waiting(&*(user as *const Mutex<Waiting>));
        if w.going {
            fill(&mut w, piece);
            drop(w);
            AudioQueueEnqueueBuffer(queue, piece, 0, null());
        }
    }
}

/// The device the system plays sound through by default, being played to: what is handed to
/// it is heard a moment later.
pub struct Speaker {
    queue: Queue,
    pieces: Vec<*mut Piece>,
    /// Shared with the system's thread, which holds no count of it: it is let go of only
    /// after the queue is gone.
    waiting: Arc<Mutex<Waiting>>,
    /// How many samples it takes from the moment one is played on to the moment it is
    /// heard, beside those that wait their turn.
    pub latency: u64,
}

impl Speaker {
    /// Opens the device, still silent: the first sound handed over starts it.
    pub fn open() -> Result<Speaker, String> {
        let device = property(SYSTEM, b"dOut", GLOBAL).filter(|d| *d != 0).ok_or("there is no device to play through")?;
        // what the device itself says it takes, in samples at its own pace
        let own: u32 = [b"ltnc", b"saft", b"fsiz"].iter().filter_map(|s| property(device, s, OUTPUT)).sum();
        let mut speaker = Speaker { queue: null_mut(), pieces: Vec::new(), waiting: Arc::default(), latency: (PIECES * PIECE) as u64 + own.min(RATE as u32) as u64 };
        unsafe {
            check(AudioQueueNewOutput(&Format::of(CHANNELS), played, Arc::as_ptr(&speaker.waiting) as *mut c_void, null(), null(), 0, &mut speaker.queue))?;
            for _ in 0..PIECES {
                let mut piece = null_mut();
                check(AudioQueueAllocateBuffer(speaker.queue, (PIECE * CHANNELS * 4) as u32, &mut piece))?;
                speaker.pieces.push(piece);
            }
        }
        Ok(speaker)
    }

    /// How many samples (of each channel) were handed over and are not played yet.
    pub fn waiting(&self) -> u64 {
        (waiting(&self.waiting).samples.len() / CHANNELS) as u64
    }

    /// How many more samples there is room for now.
    pub fn free(&self) -> u64 {
        ROOM.saturating_sub(self.waiting())
    }

    /// Hands sound over to be heard after what waits: samples of the left and the right
    /// channel in turn, no more than there is room for.
    pub fn play(&mut self, pcm: &[f32]) -> Result<(), String> {
        let count = (pcm.len() / CHANNELS).min(self.free() as usize) * CHANNELS;
        let mut w = waiting(&self.waiting);
        w.samples.extend(&pcm[..count]);
        if w.going {
            return Ok(());
        }
        w.going = true;
        for piece in &self.pieces {
            unsafe {
                fill(&mut w, *piece);
                check(AudioQueueEnqueueBuffer(self.queue, *piece, 0, null()))?;
            }
        }
        drop(w);
        check(unsafe { AudioQueueStart(self.queue, null()) })
    }

    /// Falls silent at once, and forgets what waits to be heard.
    pub fn hush(&mut self) {
        let was = {
            let mut w = waiting(&self.waiting);
            w.samples.clear();
            std::mem::take(&mut w.going)
        };
        if was {
            // gives every piece back before it returns
            unsafe { AudioQueueStop(self.queue, 1) };
        }
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.hush();
        if !self.queue.is_null() {
            unsafe { AudioQueueDispose(self.queue, 1) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_channels_are_put_in_turn_however_they_come() {
        assert_eq!(in_turn(&[1.0, 2.0], &[3.0, 4.0], 1), [1.0, 3.0, 2.0, 4.0]);
        let mixed = [1.0, 3.0, 2.0, 4.0];
        assert_eq!(in_turn(&mixed, &mixed, 2), mixed);
        // a single channel is heard on both sides
        assert_eq!(in_turn(&[1.0, 2.0], &[1.0, 2.0], 1), [1.0, 1.0, 2.0, 2.0]);
    }

    #[test]
    fn what_goes_wrong_is_named_as_core_audio_names_it() {
        assert_eq!(failed(i32::from_be_bytes(*b"!dev")), "Core Audio: !dev");
        assert_eq!(failed(-50), "Core Audio: -50");
    }

    /// Plays silence through this computer's speaker for a moment, and lists its
    /// microphones, listening to none: `cargo test macsound -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn the_speaker_of_this_computer_takes_sound_at_its_pace() {
        println!("microphones: {:?}", microphones());
        let mut speaker = Speaker::open().unwrap();
        println!("latency {} samples", speaker.latency);
        let began = Instant::now();
        let mut given = 0;
        while began.elapsed() < Duration::from_secs(1) {
            let n = speaker.free();
            speaker.play(&vec![0.0; n as usize * CHANNELS]).unwrap();
            given += n;
            std::thread::sleep(Duration::from_millis(5));
        }
        let taken = given - speaker.waiting();
        println!("{taken} samples in {:?}", began.elapsed());
        assert!((RATE * 9 / 10..=RATE * 12 / 10).contains(&taken));
        speaker.hush();
        assert_eq!(speaker.waiting(), 0);
        // and once more after it fell silent
        speaker.play(&[0.0; 960]).unwrap();
    }
}
