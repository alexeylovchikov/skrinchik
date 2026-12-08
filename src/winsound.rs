//! The sound of a recording on Windows: what the computer plays and what the microphone
//! hears, read through WASAPI.
//!
//! Each source is read on a thread of its own, from the device Windows plays through or
//! listens with by default at the moment the recording starts, or from the microphone that
//! was chosen from the list of them (`microphones`). Windows is asked for the sound
//! in the form the recording keeps it in (48000 samples a second, left and right, as
//! fractions), and does the conversion from what the device really runs at. The sound of the
//! system is read "in a loop" from the device that plays it, which hands over nothing while
//! nothing plays; the line the samples go into makes silence of that (see `sound`).

use crate::sound::{CHANNELS, Line, RATE};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, STGM_READ};
use windows::core::HSTRING;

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

/// The microphones that are plugged in and turned on, as the system lists them.
pub fn microphones() -> Vec<Microphone> {
    // on a thread of its own, whatever the calling thread has agreed with the system about
    std::thread::spawn(|| unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let found = listed().unwrap_or_default();
        if com {
            CoUninitialize();
        }
        found
    })
    .join()
    .unwrap_or_default()
}

unsafe fn listed() -> windows::core::Result<Vec<Microphone>> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let all = devices.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        let mut found = Vec::new();
        for n in 0..all.GetCount()? {
            // a device that goes away while the list is made is left out
            let Ok(device) = all.Item(n) else { continue };
            let Ok(id) = device.GetId() else { continue };
            let text = id.to_string().unwrap_or_default();
            CoTaskMemFree(Some(id.0 as *const _));
            let name = device.OpenPropertyStore(STGM_READ).and_then(|store| store.GetValue(&PKEY_Device_FriendlyName)).map(|v| v.to_string()).unwrap_or_default();
            if !text.is_empty() {
                found.push(Microphone { name: if name.is_empty() { text.clone() } else { name }, id: text });
            }
        }
        Ok(found)
    }
}

/// Sources of sound that are being read. Dropping it ends the reading.
pub struct Capture {
    stop: Arc<AtomicBool>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// How long a source is waited for to open.
const OPENING: Duration = Duration::from_secs(5);
/// How often what has come is fetched: the system hands the sound over in pieces of about
/// a hundredth of a second.
const EVERY: Duration = Duration::from_millis(8);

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
        match (thread, opened.recv_timeout(OPENING)) {
            (Ok(t), Ok(Ok(()))) => {
                threads.push(t);
                lines.push(line);
            }
            (Ok(t), Ok(Err(why))) => {
                let _ = t.join();
                failed.push((source, why));
            }
            // a device that does not answer is left to itself: the thread ends when it does
            (Ok(_), Err(_)) => failed.push((source, "the device did not answer".into())),
            (Err(e), _) => failed.push((source, e.to_string())),
        }
    }
    (Capture { stop, threads }, lines, failed)
}

/// Reads one source into `line` until `stop` is set, having said through `opened` whether
/// it could be opened.
fn read(source: &Source, line: &Line, stop: &AtomicBool, opened: &mpsc::Sender<Result<(), String>>) {
    unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        match start(source) {
            Ok((client, capture)) => {
                let _ = opened.send(Ok(()));
                while !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(EVERY);
                    // a device that was unplugged: the line stays silent from here on
                    if fetch(&capture, |samples, now| line.push(samples, now)).is_err() {
                        break;
                    }
                }
                let _ = client.Stop();
            }
            Err(e) => {
                let _ = opened.send(Err(e.message()));
            }
        }
        if com {
            CoUninitialize();
        }
    }
}

/// Opens the device of `source` and starts its stream.
unsafe fn start(source: &Source) -> windows::core::Result<(IAudioClient, IAudioCaptureClient)> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = match source {
            Source::System => devices.GetDefaultAudioEndpoint(eRender, eConsole)?,
            // a microphone that was chosen and is not there any more: the one there is
            Source::Microphone(Some(id)) => match devices.GetDevice(&HSTRING::from(id.as_str())) {
                Ok(device) => device,
                Err(_) => devices.GetDefaultAudioEndpoint(eCapture, eConsole)?,
            },
            Source::Microphone(None) => devices.GetDefaultAudioEndpoint(eCapture, eConsole)?,
        };
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        // 32-bit fractions, left and right
        let bytes = (CHANNELS * 4) as u16;
        let format = WAVEFORMATEX { wFormatTag: 3, nChannels: CHANNELS as u16, nSamplesPerSec: RATE as u32, nAvgBytesPerSec: RATE as u32 * bytes as u32, nBlockAlign: bytes, wBitsPerSample: 32, cbSize: 0 };
        let mut flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        if *source == Source::System {
            flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
        }
        // room for a fifth of a second, in units of a ten-millionth
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 2_000_000, 0, &format, None)?;
        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        Ok((client, capture))
    }
}

/// Hands everything the system has ready to `each`, piece by piece, with the moment the
/// piece ended at.
unsafe fn fetch(capture: &IAudioCaptureClient, mut each: impl FnMut(&[f32], Instant)) -> windows::core::Result<()> {
    unsafe {
        let mut silence = Vec::new();
        while capture.GetNextPacketSize()? > 0 {
            let (mut data, mut frames, mut flags) = (std::ptr::null_mut::<u8>(), 0u32, 0u32);
            capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
            let now = Instant::now();
            let n = frames as usize * CHANNELS;
            if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                silence.resize(n, 0.0f32);
                each(&silence, now);
            } else {
                // the buffer is the system's own and laid out for samples of four bytes
                each(std::slice::from_raw_parts(data as *const f32, n), now);
            }
            capture.ReleaseBuffer(frames)?;
        }
        Ok(())
    }
}

/// How much sound one bar of a wave stands for: a thirtieth of a second.
const BAR: usize = RATE as usize / 30;
/// How many bars of a wave are kept: more than a window shows of them.
const BARS: usize = 400;

/// Makes the bars of a wave of sound as it comes: the loudest sample of each stretch of
/// [`BAR`] samples, as a height between nothing and one.
#[derive(Default)]
struct Bars {
    loudest: f32,
    had: usize,
}

impl Bars {
    /// Takes in samples of the left and the right channel in turn, and hands over each bar
    /// that they fill.
    fn take(&mut self, samples: &[f32], mut bar: impl FnMut(f32)) {
        for both in samples.chunks_exact(CHANNELS) {
            self.loudest = both.iter().fold(self.loudest, |m, s| m.max(s.abs()));
            self.had += 1;
            if self.had == BAR {
                bar(height(self.loudest));
                *self = Bars::default();
            }
        }
    }
}

use crate::sound::height;

/// The system's objects for sound can be used on this thread for as long as it is held.
/// Whatever was made with them has to be gone before it is dropped.
pub struct Com(bool);

impl Com {
    pub fn new() -> Com {
        Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// The device Windows plays sound through by default, being played to: what is handed to
/// it is heard a moment later. It is used only on the thread that opened it, which holds a
/// [`Com`] for longer than it.
pub struct Speaker {
    client: IAudioClient,
    render: IAudioRenderClient,
    /// How many samples (of each channel) the system keeps room for.
    room: u64,
    /// How many samples it takes from the moment one is played on to the moment it is
    /// heard, beside those that wait their turn, as the system says.
    pub latency: u64,
    going: bool,
}

impl Speaker {
    /// Opens the device, still silent: the first sound handed over starts it.
    pub fn open() -> Result<Speaker, String> {
        unsafe {
            let made = || -> windows::core::Result<Speaker> {
                let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                let client: IAudioClient = devices.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)?;
                let bytes = (CHANNELS * 4) as u16;
                let format = WAVEFORMATEX { wFormatTag: 3, nChannels: CHANNELS as u16, nSamplesPerSec: RATE as u32, nAvgBytesPerSec: RATE as u32 * bytes as u32, nBlockAlign: bytes, wBitsPerSample: 32, cbSize: 0 };
                // room for a fifth of a second, in units of a ten-millionth
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, 2_000_000, 0, &format, None)?;
                let room = client.GetBufferSize()? as u64;
                let latency = client.GetStreamLatency().map_or(0, |t| t.max(0) as u64 * RATE / 10_000_000);
                let render: IAudioRenderClient = client.GetService()?;
                Ok(Speaker { client, render, room, latency, going: false })
            };
            made().map_err(|e| e.message())
        }
    }

    /// How many samples (of each channel) were handed over and are not played yet.
    pub fn waiting(&self) -> u64 {
        unsafe { self.client.GetCurrentPadding() }.map_or(0, |n| n as u64)
    }

    /// How many more samples there is room for now.
    pub fn free(&self) -> u64 {
        self.room.saturating_sub(self.waiting())
    }

    /// Hands sound over to be heard after what waits: samples of the left and the right
    /// channel in turn, no more than there is room for.
    pub fn play(&mut self, pcm: &[f32]) -> Result<(), String> {
        let frames = (pcm.len() / CHANNELS).min(self.free() as usize);
        if frames > 0 {
            unsafe {
                let data = self.render.GetBuffer(frames as u32).map_err(|e| e.message())?;
                // the buffer is the system's own, laid out for as many samples of four bytes
                std::ptr::copy_nonoverlapping(pcm.as_ptr(), data as *mut f32, frames * CHANNELS);
                self.render.ReleaseBuffer(frames as u32, 0).map_err(|e| e.message())?;
            }
        }
        if !self.going {
            unsafe { self.client.Start() }.map_err(|e| e.message())?;
            self.going = true;
        }
        Ok(())
    }

    /// Falls silent at once, and forgets what waits to be heard.
    pub fn hush(&mut self) {
        if self.going {
            unsafe {
                let _ = self.client.Stop();
                let _ = self.client.Reset();
            }
            self.going = false;
        }
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.hush();
    }
}

#[derive(Default)]
struct Wave {
    /// The bars heard so far, the newest last, no more than [`BARS`] of them.
    bars: std::collections::VecDeque<f32>,
    /// Why nothing is heard, when the microphone did not open or went away.
    problem: Option<String>,
}

/// A microphone that is listened to only to show how loud what it hears is, before a
/// recording: nothing of the sound is kept. Dropping it ends the listening.
pub struct Meter {
    /// The microphone listened to: the one with this name of `microphones`, or the one the
    /// system listens with by default.
    pub of: Option<String>,
    wave: Arc<std::sync::Mutex<Wave>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Meter {
    fn drop(&mut self) {
        // the thread is not waited for: a device that does not answer would hold the window
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Meter {
    /// The last `count` bars at most, the newest last, each between nothing and one.
    pub fn bars(&self, count: usize) -> Vec<f32> {
        let wave = self.wave.lock().unwrap_or_else(|e| e.into_inner());
        wave.bars.iter().skip(wave.bars.len().saturating_sub(count)).copied().collect()
    }

    /// Why the microphone is not heard, if it is not.
    pub fn problem(&self) -> Option<String> {
        self.wave.lock().unwrap_or_else(|e| e.into_inner()).problem.clone()
    }

    /// A meter that listens to nothing and shows a wave that was made up, as of somebody
    /// speaking: for a picture of the window.
    pub fn pretend(of: Option<String>) -> Meter {
        let bars = (0..BARS).map(|n| n as f32).map(|n| (0.12 + 0.75 * (n * 0.37).sin().abs() * (n * 0.045).sin().powi(2)).min(1.0)).collect();
        Meter { of, wave: Arc::new(std::sync::Mutex::new(Wave { bars, problem: None })), stop: Arc::default() }
    }
}

/// Starts listening to a microphone (see [`Meter::of`]), and calls `wake` whenever there is
/// more of its wave to show, or a word about why there is none.
pub fn listen(of: Option<String>, wake: impl Fn() + Send + 'static) -> Meter {
    let meter = Meter { of: of.clone(), wave: Arc::default(), stop: Arc::default() };
    let (wave, stop) = (meter.wave.clone(), meter.stop.clone());
    let say = |wave: &std::sync::Mutex<Wave>, why: String| wave.lock().unwrap_or_else(|e| e.into_inner()).problem = Some(why);
    let thread = std::thread::Builder::new().name("microphone".into()).spawn(move || unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        match start(&Source::Microphone(of)) {
            Ok((client, capture)) => {
                let mut bars = Bars::default();
                while !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(EVERY);
                    let mut more = false;
                    let got = fetch(&capture, |samples, _| {
                        bars.take(samples, |bar| {
                            let mut wave = wave.lock().unwrap_or_else(|e| e.into_inner());
                            if wave.bars.len() == BARS {
                                wave.bars.pop_front();
                            }
                            wave.bars.push_back(bar);
                            more = true;
                        })
                    });
                    // a microphone that was unplugged
                    if let Err(e) = got {
                        say(&wave, e.message());
                        wake();
                        break;
                    }
                    if more {
                        wake();
                    }
                }
                let _ = client.Stop();
            }
            Err(e) => {
                say(&wave, e.message());
                wake();
            }
        }
        if com {
            CoUninitialize();
        }
    });
    if let Err(e) = thread {
        say(&meter.wave, e.to_string());
    }
    meter
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_of_a_wave_is_as_tall_as_its_loudest_sample_is_loud() {
        assert_eq!(height(0.0), 0.0);
        assert_eq!(height(0.0005), 0.0);
        assert!((height(0.01) - 1.0 / 3.0).abs() < 1e-5);
        assert!((height(0.1) - 2.0 / 3.0).abs() < 1e-5);
        assert_eq!(height(1.0), 1.0);
        assert_eq!(height(3.0), 1.0);
    }

    #[test]
    fn sound_becomes_thirty_bars_a_second_however_it_is_cut_into_pieces() {
        // a second of silence with one loud sample in the right channel, a third of a
        // second in
        let mut sound = vec![0.0f32; RATE as usize * CHANNELS];
        sound[(10 * BAR + 7) * CHANNELS + 1] = -0.1;
        for piece in [sound.len(), 480 * CHANNELS, 441 * CHANNELS, 2 * CHANNELS] {
            let (mut bars, mut made) = (Bars::default(), Vec::new());
            for samples in sound.chunks(piece) {
                bars.take(samples, |bar| made.push(bar));
            }
            assert_eq!(made.len(), 30, "in pieces of {piece}");
            for (n, bar) in made.iter().enumerate() {
                let tall = if n == 10 { 2.0 / 3.0 } else { 0.0 };
                assert!((bar - tall).abs() < 1e-5, "bar {n} in pieces of {piece}");
            }
        }
    }

    #[test]
    fn a_pretend_meter_has_a_wave_to_show_and_nothing_to_say() {
        let meter = Meter::pretend(Some("2".into()));
        assert_eq!(meter.of.as_deref(), Some("2"));
        assert_eq!(meter.problem(), None);
        let bars = meter.bars(90);
        assert_eq!(bars.len(), 90);
        assert!(bars.iter().all(|b| (0.0..=1.0).contains(b)));
        assert!(bars.iter().any(|b| *b > 0.5) && bars.iter().any(|b| *b < 0.2));
        // the newest are the last
        assert_eq!(meter.bars(3), bars[87..]);
    }

    /// Listens to the microphone of this computer for a second and prints its wave:
    /// `cargo test winsound -- --ignored --nocapture`.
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
    /// `cargo test winsound -- --ignored --nocapture`. Says what opened and how loud what
    /// came was (play something meanwhile to hear of more than the microphone); a computer
    /// without a microphone opens only the first.
    #[test]
    #[ignore]
    fn the_sound_of_this_computer_is_read() {
        let found = microphones();
        for m in &found {
            println!("a microphone: {} ({})", m.name, m.id);
        }
        // the first of the microphones is opened by its name as well, as one that was chosen
        let mut sources = vec![Source::System, Source::Microphone(None)];
        sources.extend(found.first().map(|m| Source::Microphone(Some(m.id.clone()))));
        let (capture, lines, failed) = open(&sources);
        println!("{} of {} sources opened", lines.len(), sources.len());
        for (source, why) in &failed {
            println!("{source:?} did not open: {why}");
        }
        assert!(!lines.is_empty(), "no source of sound opened");
        let mut mixer = crate::sound::Mixer::new(lines).unwrap();
        let t0 = Instant::now();
        mixer.begin(t0);
        std::thread::sleep(Duration::from_millis(1200));
        let (mut dec, mut pcm, mut packets, mut bytes) = (crate::sound::Decoder::new().unwrap(), Vec::new(), 0, 0);
        let mut all = Vec::new();
        mixer.run(t0 + Duration::from_secs(1), |p, _| all.push(p.to_vec())).unwrap();
        for p in &all {
            packets += 1;
            bytes += p.len();
            dec.decode(p, &mut pcm).unwrap();
        }
        drop(capture);
        let peak = pcm.iter().fold(0f32, |m, s| m.max(s.abs()));
        println!("{packets} packets, {bytes} bytes, the loudest sample {peak:.4}");
        assert_eq!(packets, 50);
    }
}
