//! The sound of a recording: what the computer plays and what the microphone hears, mixed
//! into one track and packed with Opus.
//!
//! Each source of sound is a [`Line`] that the system fills on a thread of its own (see
//! `winsound`, `macsound` and `linsound`). A [`Mixer`] takes the lines apart into pieces of a fiftieth of a second, in
//! step with the clock the pictures are timed by, adds them up and hands each piece to the
//! Opus encoder; the packets go into the file beside the pictures (see `mp4`). Opus is free
//! of patent fees, and its library (libopus) is compiled into the program.
//!
//! A source that sends nothing for a while (Windows hands over no sound of the system while
//! nothing plays) is silent for that while: what comes later is put where the clock says it
//! belongs, not right after what came before.

use crate::models::{read_setting, write_setting};
use opusic_sys as opus;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Samples a second, as the sound track counts time.
pub const RATE: u64 = crate::mp4::SOUND_RATE as u64;
/// Left and right.
pub const CHANNELS: usize = 2;
/// Samples in one packet: a fiftieth of a second.
pub const FRAME: usize = 960;
/// Bits a second of the packed sound: enough for speech and music in a screen recording.
const BITRATE: i32 = 96_000;
/// How far the mixer stays behind the clock, so that what the system hands over a moment
/// late is there when its piece is made.
pub const BEHIND: Duration = Duration::from_millis(150);
/// A source that falls further behind the clock than this has left something out: the gap
/// is filled with silence.
const GAP: u64 = RATE * 30 / 1000;

const SYSTEM: &str = "record_system_sound";
const MICROPHONE: &str = "record_microphone";
const DEVICE: &str = "record_microphone_device";

/// What sound goes into a recording, as the user chose it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Choice {
    /// What the computer plays.
    pub system: bool,
    pub microphone: bool,
    /// Which microphone, by the name the system knows the device by; none for the one the
    /// system listens with by default.
    pub device: Option<String>,
}

impl Choice {
    /// The choice made in the preferences: the sound of the system and the microphone unless
    /// they were turned off, and the microphone the system has by default unless another
    /// was chosen.
    pub fn load() -> Choice {
        let flag = |key: &str| read_setting(key).is_none_or(|v| v != "off");
        Choice { system: flag(SYSTEM), microphone: flag(MICROPHONE), device: read_setting(DEVICE).filter(|d| !d.is_empty()) }
    }

    pub fn save(&self) {
        let on = |b: bool| if b { "on" } else { "off" };
        let _ = write_setting(SYSTEM, on(self.system));
        let _ = write_setting(MICROPHONE, on(self.microphone));
        let _ = write_setting(DEVICE, self.device.as_deref().unwrap_or(""));
    }

    pub fn any(&self) -> bool {
        self.system || self.microphone
    }
}

/// How tall a bar of a wave of sound is for a sample this loud, from nothing to one. The ear
/// hears loudness in ratios, so the height goes by them as well: a thousandth of the loudest
/// there can be is nothing, and each time the sound is ten times louder the bar grows by a
/// third.
pub fn height(loudest: f32) -> f32 {
    if loudest <= 0.0 { 0.0 } else { (1.0 + loudest.log10() / 3.0).clamp(0.0, 1.0) }
}

fn problem(code: i32) -> String {
    // the library's own words for the number
    let text = unsafe { std::ffi::CStr::from_ptr(opus::opus_strerror(code)) };
    text.to_string_lossy().into_owned()
}

/// Packs sound with Opus: pieces of [`FRAME`] samples for each of [`CHANNELS`] channels.
pub struct Encoder {
    st: *mut opus::OpusEncoder,
    out: Vec<u8>,
}

// the encoder is only ever used by the thread that holds it
unsafe impl Send for Encoder {}

impl Encoder {
    pub fn new() -> Result<Encoder, String> {
        let mut err = 0;
        let st = unsafe { opus::opus_encoder_create(RATE as i32, CHANNELS as i32, opus::OPUS_APPLICATION_AUDIO, &mut err) };
        if st.is_null() || err != opus::OPUS_OK {
            return Err(problem(err));
        }
        unsafe { opus::opus_encoder_ctl(st, opus::OPUS_SET_BITRATE_REQUEST, BITRATE) };
        Ok(Encoder { st, out: vec![0; 4000] })
    }

    /// How many samples the encoder puts out before the sound itself begins; a player
    /// leaves them out.
    pub fn pre_skip(&self) -> u16 {
        let mut ahead: i32 = 0;
        unsafe { opus::opus_encoder_ctl(self.st, opus::OPUS_GET_LOOKAHEAD_REQUEST, &mut ahead as *mut i32) };
        ahead.clamp(0, u16::MAX as i32) as u16
    }

    /// Packs one piece: [`FRAME`] samples of each channel, left and right in turn.
    pub fn encode(&mut self, pcm: &[f32]) -> Result<&[u8], String> {
        if pcm.len() != FRAME * CHANNELS {
            return Err("a piece of sound of the wrong length".into());
        }
        let n = unsafe { opus::opus_encode_float(self.st, pcm.as_ptr(), FRAME as i32, self.out.as_mut_ptr(), self.out.len() as i32) };
        if n < 0 {
            return Err(problem(n));
        }
        Ok(&self.out[..n as usize])
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe { opus::opus_encoder_destroy(self.st) };
    }
}

/// Unpacks the packets of a sound track again.
pub struct Decoder {
    st: *mut opus::OpusDecoder,
}

unsafe impl Send for Decoder {}

impl Decoder {
    pub fn new() -> Result<Decoder, String> {
        let mut err = 0;
        let st = unsafe { opus::opus_decoder_create(RATE as i32, CHANNELS as i32, &mut err) };
        if st.is_null() || err != opus::OPUS_OK {
            return Err(problem(err));
        }
        Ok(Decoder { st })
    }

    /// The sound of one packet, added to the end of `pcm`: left and right in turn.
    pub fn decode(&mut self, packet: &[u8], pcm: &mut Vec<f32>) -> Result<(), String> {
        // a packet holds at most 120 thousandths of a second
        const MOST: usize = 5760;
        let at = pcm.len();
        pcm.resize(at + MOST * CHANNELS, 0.0);
        let n = unsafe { opus::opus_decode_float(self.st, packet.as_ptr(), packet.len() as i32, pcm[at..].as_mut_ptr(), MOST as i32, 0) };
        if n < 0 {
            pcm.truncate(at);
            return Err(problem(n));
        }
        pcm.truncate(at + n as usize * CHANNELS);
        Ok(())
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { opus::opus_decoder_destroy(self.st) };
    }
}

#[derive(Default)]
struct Flow {
    /// When the recording started: sound that came before is not taken in.
    begin: Option<Instant>,
    /// How many samples (of each channel) were taken in since then, silence put in for gaps
    /// counted.
    written: u64,
    /// Those of them the mixer has not had yet, left and right in turn.
    queue: VecDeque<f32>,
}

/// One source of sound on its way to the mixer. The system fills it on its own thread.
#[derive(Clone, Default)]
pub struct Line(Arc<Mutex<Flow>>);

impl Line {
    fn lock(&self) -> MutexGuard<'_, Flow> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Takes in sound that ended at `now`: samples of the left and the right channel in turn,
    /// [`RATE`] a second.
    pub fn push(&self, samples: &[f32], now: Instant) {
        let mut f = self.lock();
        let Some(begin) = f.begin else { return };
        let n = (samples.len() / CHANNELS) as u64;
        let end = (now.saturating_duration_since(begin).as_micros() * RATE as u128 / 1_000_000) as u64;
        if n == 0 || end == 0 {
            return;
        }
        // nothing came for a while: what comes now is heard where the clock says it belongs
        let start = end.saturating_sub(n);
        if f.written + GAP < start {
            let gap = (start - f.written) as usize;
            f.queue.extend(std::iter::repeat_n(0.0, gap * CHANNELS));
            f.written = start;
        }
        // a source that runs more than a second ahead of the clock is not kept up with
        if f.written > end + RATE {
            return;
        }
        f.queue.extend(samples[..n as usize * CHANNELS].iter().copied());
        f.written += n;
    }

    fn begin(&self, at: Instant) {
        *self.lock() = Flow { begin: Some(at), ..Default::default() };
    }

    /// Adds the piece of sound number `piece` to `out`. What has not come by now is silence.
    fn add(&self, piece: u64, out: &mut [f32]) {
        let mut f = self.lock();
        let until = (piece + 1) * FRAME as u64;
        if f.written < until {
            let gap = (until - f.written) as usize;
            f.queue.extend(std::iter::repeat_n(0.0, gap * CHANNELS));
            f.written = until;
        }
        for (o, s) in out.iter_mut().zip(f.queue.drain(..FRAME * CHANNELS)) {
            *o += s;
        }
    }
}

/// A quiet tone that comes from nowhere in the system, as the sound of a computer would
/// come, until `off` is set: for checks that have no sound to record.
pub fn tone(off: Arc<AtomicBool>) -> Line {
    tone_at(off, 440.0)
}

/// The same with a tone this high, in vibrations a second.
pub fn tone_at(off: Arc<AtomicBool>, hz: f32) -> Line {
    let line = Line::default();
    let into = line.clone();
    std::thread::spawn(move || {
        let (begin, mut sent) = (Instant::now(), 0u64);
        while !off.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(10));
            let now = Instant::now();
            let due = (now.duration_since(begin).as_micros() * RATE as u128 / 1_000_000) as u64;
            // the tone is the same every second, so the count of samples may start over
            let piece: Vec<f32> = (sent..due).flat_map(|i| [((i % RATE) as f32 * hz * std::f32::consts::TAU / RATE as f32).sin() * 0.2; CHANNELS]).collect();
            sent = due;
            into.push(&piece, now);
        }
    });
    line
}

/// Makes one sound of several lines and packs it, piece by piece, as time goes on.
pub struct Mixer {
    lines: Vec<Line>,
    encoder: Encoder,
    begin: Option<Instant>,
    /// How many pieces are made so far.
    done: u64,
    piece: Vec<f32>,
}

impl Mixer {
    pub fn new(lines: Vec<Line>) -> Result<Mixer, String> {
        Ok(Mixer { lines, encoder: Encoder::new()?, begin: None, done: 0, piece: vec![0.0; FRAME * CHANNELS] })
    }

    pub fn pre_skip(&self) -> u16 {
        self.encoder.pre_skip()
    }

    /// The recording starts at `at`: the sound is counted from there.
    pub fn begin(&mut self, at: Instant) {
        self.begin = Some(at);
        self.lines.iter().for_each(|l| l.begin(at));
    }

    /// Makes the pieces of sound that end by `until` and are not made yet, and hands each
    /// packet to `each` with the number of samples it lasts.
    pub fn run(&mut self, until: Instant, mut each: impl FnMut(&[u8], u32)) -> Result<(), String> {
        let Some(begin) = self.begin else { return Ok(()) };
        let due = (until.saturating_duration_since(begin).as_micros() * RATE as u128 / 1_000_000) as u64 / FRAME as u64;
        while self.done < due {
            self.piece.fill(0.0);
            for line in &self.lines {
                line.add(self.done, &mut self.piece);
            }
            // two loud sources together may be louder than there is room for
            self.piece.iter_mut().for_each(|s| *s = s.clamp(-1.0, 1.0));
            each(self.encoder.encode(&self.piece)?, FRAME as u32);
            self.done += 1;
        }
        Ok(())
    }
}

/// What one line hands over from a moment on, as it comes: a voice said anew over a
/// recording. A sample that has not come when its time is due is silence, as in a recording.
pub struct Take {
    line: Line,
    begin: Instant,
    /// How many pieces are taken so far.
    done: u64,
    /// What is taken, left and right in turn, from the moment it began.
    pub pcm: Vec<f32>,
}

impl Take {
    /// Takes what `line` hands over from `at` on.
    pub fn new(line: Line, at: Instant) -> Take {
        line.begin(at);
        Take { line, begin: at, done: 0, pcm: Vec::new() }
    }

    /// Takes the pieces of sound that end by `until` and are not taken yet.
    pub fn run(&mut self, until: Instant) {
        let due = (until.saturating_duration_since(self.begin).as_micros() * RATE as u128 / 1_000_000) as u64 / FRAME as u64;
        while self.done < due {
            let at = self.pcm.len();
            self.pcm.resize(at + FRAME * CHANNELS, 0.0);
            self.line.add(self.done, &mut self.pcm[at..]);
            self.done += 1;
        }
    }
}

/// What a file of a voice begins with.
const VOICE: &[u8; 8] = b"SKRVOIC1";

/// Writes `pcm` (left and right in turn) to the file `path`, packed with Opus: the length,
/// the encoder's run-up and the packets, each after its size.
pub fn write_voice(path: &std::path::Path, pcm: &[f32]) -> Result<(), String> {
    let mut encoder = Encoder::new()?;
    let samples = (pcm.len() / CHANNELS) as u64;
    let mut out = Vec::with_capacity(pcm.len() / 4 + 64);
    out.extend_from_slice(VOICE);
    out.extend_from_slice(&samples.to_le_bytes());
    out.extend_from_slice(&encoder.pre_skip().to_le_bytes());
    // the run-up of the encoder and the last piece are filled up with silence
    let mut whole = pcm[..samples as usize * CHANNELS].to_vec();
    whole.resize((samples as usize + encoder.pre_skip() as usize).div_ceil(FRAME) * FRAME * CHANNELS, 0.0);
    for piece in whole.chunks_exact(FRAME * CHANNELS) {
        let packet = encoder.encode(piece)?;
        out.extend_from_slice(&(packet.len() as u16).to_le_bytes());
        out.extend_from_slice(packet);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, out).map_err(|e| e.to_string())
}

/// The sound of a file `write_voice` wrote, left and right in turn; None for any other file.
pub fn read_voice(path: &std::path::Path) -> Option<Vec<f32>> {
    let bytes = std::fs::read(path).ok()?;
    let rest = bytes.strip_prefix(VOICE.as_slice())?;
    let samples = u64::from_le_bytes(rest.get(..8)?.try_into().ok()?) as usize;
    let skip = u16::from_le_bytes(rest.get(8..10)?.try_into().ok()?) as usize;
    let (mut decoder, mut pcm, mut at) = (Decoder::new().ok()?, Vec::new(), 10);
    while at < rest.len() {
        let size = u16::from_le_bytes(rest.get(at..at + 2)?.try_into().ok()?) as usize;
        decoder.decode(rest.get(at + 2..at + 2 + size)?, &mut pcm).ok()?;
        at += 2 + size;
    }
    let pcm = pcm.get(skip * CHANNELS..)?;
    (pcm.len() >= samples * CHANNELS).then(|| pcm[..samples * CHANNELS].to_vec())
}

// ------------------------------------------------------------ the wave of a microphone

/// How much sound one bar of a wave stands for: a thirtieth of a second.
pub(crate) const BAR: usize = RATE as usize / 30;
/// How many bars of a wave are kept: more than a window shows of them.
pub(crate) const BARS: usize = 400;

/// Makes the bars of a wave of sound as it comes: the loudest sample of each stretch of
/// [`BAR`] samples, as a height between nothing and one.
#[derive(Default)]
pub(crate) struct Bars {
    loudest: f32,
    had: usize,
}

impl Bars {
    /// Takes in samples of the left and the right channel in turn, and hands over each bar
    /// that they fill.
    pub(crate) fn take(&mut self, samples: &[f32], mut bar: impl FnMut(f32)) {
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

#[derive(Default)]
pub(crate) struct Wave {
    /// The bars heard so far, the newest last, no more than [`BARS`] of them.
    pub(crate) bars: VecDeque<f32>,
    /// Why nothing is heard, when the microphone did not open or went away.
    pub(crate) problem: Option<String>,
}

/// A microphone that is listened to only to show how loud what it hears is, before a
/// recording: nothing of the sound is kept. Dropping it ends the listening.
pub struct Meter {
    /// The microphone listened to: the one with this name of `microphones`, or the one the
    /// system listens with by default.
    pub of: Option<String>,
    pub(crate) wave: Arc<Mutex<Wave>>,
    pub(crate) stop: Arc<AtomicBool>,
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
        Meter { of, wave: Arc::new(Mutex::new(Wave { bars, problem: None })), stop: Arc::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tone of `hz` for `pieces` pieces, as loud as `level`, the same left and right.
    fn tone(hz: f32, pieces: usize, level: f32) -> Vec<f32> {
        (0..pieces * FRAME).flat_map(|i| [(i as f32 * hz * std::f32::consts::TAU / RATE as f32).sin() * level; CHANNELS]).collect()
    }

    /// How loud a stretch of sound is: the root of the mean of its squares.
    fn loudness(pcm: &[f32]) -> f32 {
        (pcm.iter().map(|s| s * s).sum::<f32>() / pcm.len().max(1) as f32).sqrt()
    }

    /// How often a second the left channel goes through zero upwards.
    fn pitch(pcm: &[f32]) -> f32 {
        let left: Vec<f32> = pcm.chunks(CHANNELS).map(|c| c[0]).collect();
        let ups = left.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        ups as f32 * RATE as f32 / left.len() as f32
    }

    #[test]
    fn a_tone_packed_with_opus_comes_back_as_the_same_tone() {
        let mut enc = Encoder::new().unwrap();
        // what the encoder puts out first is its own run-up
        assert!((100..2000).contains(&enc.pre_skip()), "{}", enc.pre_skip());
        let sound = tone(440.0, 50, 0.5);
        let mut dec = Decoder::new().unwrap();
        let (mut back, mut bytes) = (Vec::new(), 0);
        for piece in sound.chunks(FRAME * CHANNELS) {
            let packet = enc.encode(piece).unwrap();
            bytes += packet.len();
            dec.decode(packet, &mut back).unwrap();
        }
        assert_eq!(back.len(), sound.len());
        // a second of sound at 96 thousand bits takes about twelve thousand bytes
        assert!((6_000..16_000).contains(&bytes), "{bytes}");
        // past the start: as loud as it went in, and the same note
        let rest = &back[10 * FRAME * CHANNELS..];
        assert!((loudness(rest) - 0.5 / 2f32.sqrt()).abs() < 0.03, "{}", loudness(rest));
        assert!((pitch(rest) - 440.0).abs() < 3.0, "{}", pitch(rest));
    }

    #[test]
    fn a_voice_kept_in_a_file_comes_back_as_long_and_as_it_was() {
        let dir = std::env::temp_dir().join(format!("skrinchik-voice-{}", std::process::id()));
        let path = dir.join("voice-1.skrv");
        // not a whole number of pieces long
        let said = tone(330.0, 30, 0.4)[..(30 * FRAME - 123) * CHANNELS].to_vec();
        write_voice(&path, &said).unwrap();
        let back = read_voice(&path).unwrap();
        assert_eq!(back.len(), said.len());
        let rest = &back[5 * FRAME * CHANNELS..];
        assert!((loudness(rest) - 0.4 / 2f32.sqrt()).abs() < 0.03, "{}", loudness(rest));
        assert!((pitch(rest) - 330.0).abs() < 3.0, "{}", pitch(rest));
        // in step: the tone is where it was, not later by the run-up of the encoder
        let at = 10 * FRAME * CHANNELS;
        let near: f32 = said[at..at + 200].iter().zip(&back[at..at + 200]).map(|(a, b)| (a - b).abs()).sum::<f32>() / 200.0;
        assert!(near < 0.05, "{near}");
        // any other file is not a voice
        std::fs::write(&path, b"SKRVOIC1 but no more").unwrap();
        assert!(read_voice(&path).is_none() && read_voice(&dir.join("none")).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_take_hands_over_what_came_in_its_time_and_silence_where_nothing_came() {
        let line = Line::default();
        let begin = Instant::now();
        let mut take = Take::new(line.clone(), begin);
        // a tenth of a second of sound that came at the end of the first tenth
        line.push(&vec![0.5; RATE as usize / 10 * CHANNELS], begin + Duration::from_millis(100));
        take.run(begin + Duration::from_millis(300));
        assert_eq!(take.pcm.len(), 15 * FRAME * CHANNELS);
        assert!(take.pcm[..5 * FRAME * CHANNELS].iter().all(|s| *s == 0.5));
        assert!(take.pcm[5 * FRAME * CHANNELS..].iter().all(|s| *s == 0.0));
    }

    #[test]
    fn a_piece_of_the_wrong_length_is_not_packed() {
        assert!(Encoder::new().unwrap().encode(&[0.0; 100]).is_err());
    }

    /// The pieces a mixer makes of `lines` up to `until`, unpacked again.
    fn mixed(mixer: &mut Mixer, until: Instant) -> Vec<f32> {
        let mut dec = Decoder::new().unwrap();
        let mut out = Vec::new();
        let mut packets = Vec::new();
        mixer.run(until, |p, n| packets.push((p.to_vec(), n))).unwrap();
        for (p, n) in packets {
            assert_eq!(n, FRAME as u32);
            dec.decode(&p, &mut out).unwrap();
        }
        out
    }

    #[test]
    fn sound_that_comes_after_a_silence_is_heard_when_it_came() {
        let line = Line::default();
        let mut mixer = Mixer::new(vec![line.clone()]).unwrap();
        let t0 = Instant::now();
        // before the recording starts nothing is taken in
        line.push(&tone(440.0, 5, 0.5), t0);
        mixer.begin(t0);
        // nothing for a second, then half a second of a tone that ends at a second and a half
        line.push(&tone(440.0, 25, 0.5), t0 + Duration::from_millis(1500));
        let out = mixed(&mut mixer, t0 + Duration::from_millis(1500));
        assert_eq!(out.len(), 75 * FRAME * CHANNELS);
        let piece = |n: usize| loudness(&out[n * FRAME * CHANNELS..][..FRAME * CHANNELS]);
        assert!(piece(20) < 0.001 && piece(45) < 0.001, "{} {}", piece(20), piece(45));
        assert!(piece(55) > 0.3 && piece(70) > 0.3, "{} {}", piece(55), piece(70));
    }

    #[test]
    fn sound_that_keeps_coming_is_not_broken_up() {
        let line = Line::default();
        let mut mixer = Mixer::new(vec![line.clone()]).unwrap();
        let t0 = Instant::now();
        mixer.begin(t0);
        // a hundredth of a second at a time, each handed over up to a hundredth late
        let sound = tone(440.0, 50, 0.5);
        for (i, part) in sound.chunks(480 * CHANNELS).enumerate() {
            let late = Duration::from_millis([0, 7, 3, 10, 1][i % 5]);
            line.push(part, t0 + Duration::from_millis(10 * (i as u64 + 1)) + late);
        }
        assert_eq!(line.lock().written, 50 * FRAME as u64, "no silence was put in");
        let out = mixed(&mut mixer, t0 + Duration::from_secs(1));
        let rest = &out[10 * FRAME * CHANNELS..];
        assert!((pitch(rest) - 440.0).abs() < 3.0, "{}", pitch(rest));
        assert!((loudness(rest) - 0.5 / 2f32.sqrt()).abs() < 0.03, "{}", loudness(rest));
    }

    #[test]
    fn two_sources_are_heard_together_and_no_louder_than_there_is_room_for() {
        let (a, b) = (Line::default(), Line::default());
        let mut mixer = Mixer::new(vec![a.clone(), b.clone()]).unwrap();
        let t0 = Instant::now();
        mixer.begin(t0);
        // one source for the whole second, the other only for its second half
        a.push(&tone(440.0, 50, 0.9), t0 + Duration::from_secs(1));
        b.push(&tone(440.0, 25, 0.9), t0 + Duration::from_secs(1));
        let out = mixed(&mut mixer, t0 + Duration::from_secs(1));
        let piece = |n: usize| &out[n * FRAME * CHANNELS..][..FRAME * CHANNELS];
        assert!((loudness(piece(15)) - 0.9 / 2f32.sqrt()).abs() < 0.05, "{}", loudness(piece(15)));
        // both at once would be 1.8 at their tops: they are cut off at 1
        assert!(loudness(piece(40)) > 0.8, "{}", loudness(piece(40)));
        assert!(piece(40).iter().all(|s| s.abs() < 1.2));
    }

    #[test]
    fn a_source_that_sends_nothing_is_silence_as_long_as_the_recording() {
        let line = Line::default();
        let mut mixer = Mixer::new(vec![line]).unwrap();
        let t0 = Instant::now();
        mixer.begin(t0);
        let out = mixed(&mut mixer, t0 + Duration::from_millis(990));
        // forty-nine whole pieces end by then
        assert_eq!(out.len(), 49 * FRAME * CHANNELS);
        assert!(loudness(&out) < 0.001);
        // asked again for the same time, nothing more is made
        assert!(mixed(&mut mixer, t0 + Duration::from_millis(990)).is_empty());
    }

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
}
