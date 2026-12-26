//! Playing a recording: a thread of its own reads the pictures from the file, decodes them
//! and paints the one that is due, and the window only takes what is ready.
//!
//! The clock on the wall says which picture is due. Every picture has to be decoded, because
//! each one builds on the one before it, but one that comes too late is not painted. Going
//! to another place in the recording means decoding from the key picture before it; a newer
//! wish to go somewhere takes the place of an older one between two pictures, so dragging
//! along the time line never queues up work.
//!
//! A recording with sound has two more threads: one unpacks all of its sound once to make
//! the wave that the time line shows, and the other plays the sound along with the
//! pictures. The sound goes by the same clock as the pictures, and when it is found further
//! from where the pictures are than can be heard (playing went somewhere else, or past what
//! is cut out), it is started anew from there. A stretch played at another pace is heard at
//! that pace in its own tone, made the way it is made in a saved file (see
//! [`crate::stretch`]), and is started anew where the pace changes.

use crate::codec::{self, Decoder, Planes};
use crate::cuts::{Paced, Part, rate_at};
use crate::movie::{Movie, Unreadable};
use crate::sound;
use crate::stretch::Stretch;
use egui::Color32;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// A picture ready to be shown.
pub struct Frame {
    pub size: [usize; 2],
    pub pixels: Vec<Color32>,
    /// Which picture of the recording it is.
    pub index: usize,
}

/// Why a recording was not opened.
#[derive(Debug)]
pub enum Unopened {
    /// The codec is not on this computer.
    NoCodec,
    Unreadable(Unreadable),
    Failed(String),
}

/// A voice said anew over a stretch of a recording, heard there in the place of its own
/// sound: the stretch, where the first sample of the voice is heard (both in units of the
/// track), and the voice itself, left and right in turn.
#[derive(Clone)]
pub struct Dubbed {
    pub span: Part,
    pub at: u64,
    pub pcm: Arc<Vec<f32>>,
}

impl PartialEq for Dubbed {
    /// The same stretch with the same voice: a voice is compared by where it is kept, not
    /// sample by sample.
    fn eq(&self, other: &Dubbed) -> bool {
        self.span == other.span && self.at == other.at && Arc::ptr_eq(&self.pcm, &other.pcm)
    }
}

impl std::fmt::Debug for Dubbed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Dubbed({:?} from {}, {} samples)", self.span, self.at, self.pcm.len() / sound::CHANNELS)
    }
}

/// A voice as `Sound` hears it: where it is heard from and to, where its first sample is,
/// in samples of the recording as `Sound::go` counts them, and the voice.
pub(crate) type Voice = (u64, u64, u64, Arc<Vec<f32>>);

/// When going somewhere has taken this long with nothing new on the screen, the picture it
/// has got to is shown on the way, so that a long way does not look like nothing happening.
const ON_THE_WAY: Duration = Duration::from_millis(150);
/// Playing that falls this far behind the clock goes on slower instead of in jumps.
const TOO_LATE: Duration = Duration::from_millis(500);

#[derive(Default)]
struct State {
    quit: bool,
    playing: bool,
    /// Where to go, in units of the track; the newest wish only.
    seek: Option<u64>,
    /// How many pixels wide and high the place is that the picture is shown in.
    view: (usize, usize),
    /// The newest picture, until the window takes it.
    frame: Option<Frame>,
    /// What the clock goes by while playing: at that moment the recording stood at that time.
    clock: Option<(Instant, u64)>,
    /// Where the recording stands while the clock does not go.
    at: u64,
    /// Playing came to the end of the recording.
    ended: bool,
    failed: Option<String>,
    /// The parts of the recording that playing keeps to, in units of the track and in the
    /// order of their times; what lies between them is passed over. None is all of it.
    parts: Vec<Part>,
    /// The stretches that are played at another pace than they were recorded at.
    pace: Vec<Paced>,
    /// The stretches whose sound is muted, in units of the track.
    quiet: Vec<Part>,
    /// The voices said anew over stretches of it.
    voices: Vec<Dubbed>,
}

/// The part that playing is in at a time, or comes to next: none after the last one.
fn part_from(parts: &[Part], at: u64, length: u64) -> Option<Part> {
    if parts.is_empty() {
        return (at < length).then_some((0, length));
    }
    parts.iter().map(|p| (p.0, p.1.min(length))).find(|p| at < p.1)
}

/// The stretch that playing goes through without a change, when it stands at `at` or comes
/// there next: where it ends (the part does, or another pace begins) and how fast it goes,
/// in hundredths. None after the last part.
fn leg(parts: &[Part], pace: &[Paced], at: u64, length: u64) -> Option<(u64, u32)> {
    let (start, end) = part_from(parts, at, length)?;
    let from = at.max(start);
    let turn = pace.iter().flat_map(|((a, b), _)| [*a, *b]).filter(|t| from < *t && *t < end).min();
    Some((turn.unwrap_or(end), rate_at(pace, from)))
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Where playing stands by the clock while it plays, in units of the track: it does not
/// leave the stretch it is in before the thread of the pictures takes it on.
fn place_of(s: &State, movie: &Movie) -> u64 {
    match s.clock {
        Some((since, from)) => {
            let (stop, rate) = leg(&s.parts, &s.pace, from, movie.length()).unwrap_or((movie.length(), 100));
            (from + (since.elapsed().as_secs_f64() * movie.track.timescale as f64 * rate as f64 / 100.0) as u64).min(stop)
        }
        None => s.at,
    }
}

/// What of the sound is to be heard now, while playing goes on: where it stands, where the
/// sound that goes on from there without a break ends (at the end of a part that is
/// followed by one that is cut out), in units of the track, and the pace it is heard at
/// there. None while nothing is to be heard.
fn hearing(s: &State, movie: &Movie) -> Option<(u64, u64, u32)> {
    let (_, from) = s.clock.filter(|_| s.playing)?;
    let length = movie.length();
    let (_, rate) = leg(&s.parts, &s.pace, from, length)?;
    let (_, mut stop) = part_from(&s.parts, from, length)?;
    // a part that begins right where the one before it ends goes on without a break
    while let Some((_, further)) = part_from(&s.parts, stop, length).filter(|p| p.0 <= stop && p.1 > stop) {
        stop = further;
    }
    Some((place_of(s, movie), stop, rate))
}

/// How long one point of the wave of a recording's sound is, in samples: a hundredth of a
/// second.
const POINT: u64 = sound::RATE / 100;

/// The wave of the sound of a recording: how loud each hundredth of a second of it is, from
/// nothing to one. It is made on a thread of its own, from the start on, so it may not be
/// whole yet.
#[derive(Clone)]
pub struct Wave {
    points: Arc<Mutex<Vec<f32>>>,
    /// How many units of the pictures' track make a second.
    scale: u64,
}

impl Wave {
    /// How loud each stretch between two `edges` is at its loudest, the edges given in units
    /// of the pictures' track, in their order: one height less than there are edges. What
    /// is not made yet is silent.
    pub fn heights(&self, edges: &[u64]) -> Vec<f32> {
        let points = self.points.lock().unwrap_or_else(|e| e.into_inner());
        let point = |units: u64| ((units as u128 * sound::RATE as u128 / self.scale.max(1) as u128) / POINT as u128) as usize;
        edges
            .windows(2)
            .map(|e| {
                let (a, b) = (point(e[0]), point(e[1]));
                // a stretch shorter than a point is as loud as the point it lies in
                let (a, b) = (a.min(points.len()), b.max(a + 1).min(points.len()));
                points[a..b].iter().fold(0f32, |m, h| m.max(*h))
            })
            .collect()
    }

    /// A wave that was made up, as of somebody who speaks and stops now and then, `length`
    /// units of a track of `scale` long: for a picture of the window.
    pub fn pretend(length: u64, scale: u64) -> Wave {
        let count = (length as u128 * 100 / scale.max(1) as u128) as usize;
        let points = (0..count)
            .map(|i| {
                let t = i as f32 / 100.0;
                // words come in phrases of a few seconds, with a pause between them
                let speaking = (t * 0.42).sin() + 0.35 * (t * 1.3).sin() > -0.2;
                let syllables = (t * 4.3 * std::f32::consts::TAU).sin().abs() * (0.6 + 0.4 * (t * 0.9).sin().abs());
                let grain = ((i as u32).wrapping_mul(2654435761) >> 24) as f32 / 255.0;
                if speaking { 0.35 + 0.5 * syllables + 0.08 * grain } else { 0.04 + 0.06 * grain }
            })
            .collect();
        Wave { points: Arc::new(Mutex::new(points)), scale }
    }
}

/// A recording that is open for playing. Dropping it ends the threads.
pub struct Player {
    movie: Arc<Movie>,
    shared: Arc<Shared>,
    threads: Vec<std::thread::JoinHandle<()>>,
    wave: Option<Wave>,
}

/// The picture to decode next on the way to picture `want`, when `have` is the one decoded
/// last; `None` when it is there.
fn toward(movie: &Movie, have: Option<usize>, want: usize) -> Option<usize> {
    if have == Some(want) {
        return None;
    }
    let key = movie.key_before(want);
    match have {
        // on the way already: the pictures between need no key picture again
        Some(h) if h < want && h >= key => Some(h + 1),
        _ => Some(key),
    }
}

impl Player {
    /// Opens a recording and shows its first picture. `wake` is called from the threads
    /// whenever there is something new for the window: a picture, more of the wave of the
    /// sound, the end, a failure.
    pub fn open(path: &Path, wake: impl Fn() + Send + Sync + 'static) -> Result<Player, Unopened> {
        let (movie, file) = Movie::open(path).map_err(Unopened::Unreadable)?;
        if !codec::installed() {
            return Err(Unopened::NoCodec);
        }
        let decoder = Decoder::new(&movie.track.sps, &movie.track.pps).map_err(Unopened::Failed)?;
        let movie = Arc::new(movie);
        let shared = Arc::new(Shared { state: Mutex::new(State { seek: Some(0), view: (usize::MAX, usize::MAX), ..State::default() }), changed: Condvar::new() });
        let wake = Arc::new(wake);
        let (m, s, w) = (movie.clone(), shared.clone(), wake.clone());
        let thread = std::thread::Builder::new().name("player".into()).spawn(move || run(&m, file, decoder, &s, &*w)).map_err(|e| Unopened::Failed(e.to_string()))?;
        let mut player = Player { movie, shared, threads: vec![thread], wave: None };
        // the sound is not needed to watch the pictures: what fails of it is left out
        if player.movie.track.sound.is_some() && !player.movie.sound.is_empty() {
            let wave = Wave { points: Arc::default(), scale: player.scale() };
            let (m, s, points) = (player.movie.clone(), player.shared.clone(), wave.points.clone());
            let made = File::open(path).and_then(|file| std::thread::Builder::new().name("wave".into()).spawn(move || make_wave(&m, file, &s, &points, &*wake)));
            if let Ok(thread) = made {
                player.threads.push(thread);
                player.wave = Some(wave);
            }
            {
                let (m, s) = (player.movie.clone(), player.shared.clone());
                if let Ok(thread) = File::open(path).and_then(|file| std::thread::Builder::new().name("speaker".into()).spawn(move || speak(&m, file, &s))) {
                    player.threads.push(thread);
                }
            }
        }
        Ok(player)
    }

    /// The wave of the sound of the recording, if it has sound.
    pub fn wave(&self) -> Option<Wave> {
        self.wave.clone()
    }

    /// Where the mouse pointer is in each picture, if the recording says so.
    pub fn trail(&self) -> Option<crate::follow::Trail> {
        crate::follow::Trail::of(&self.movie)
    }

    /// The size of the pictures of the recording.
    pub fn size(&self) -> (u32, u32) {
        (self.movie.track.width, self.movie.track.height)
    }

    /// The length of the recording in thousandths of a second.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn length(&self) -> u64 {
        self.movie.millis(self.movie.length())
    }

    /// Where the recording stands, in thousandths of a second.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn position(&self) -> u64 {
        self.movie.millis(self.units(&self.shared.lock()))
    }

    fn units(&self, s: &State) -> u64 {
        place_of(s, &self.movie)
    }

    /// Keeps playing to parts of the recording, given in units of the track, in the order
    /// of their times and with room between them: what lies between two parts is passed
    /// over, playing starts with the first part and stops at the end of the last. The
    /// pictures outside the parts can still be gone to. No parts play the whole recording.
    /// The stretches in `pace` are played that much faster or slower than they were recorded.
    pub fn keep(&self, parts: &[Part], pace: &[Paced]) {
        let mut s = self.shared.lock();
        if s.parts == parts && s.pace == pace {
            return;
        }
        // where playing stands is looked at anew, by the clock as it went until now: it may
        // stand where nothing is kept now, or go on at another pace
        if s.clock.is_some() {
            s.at = self.units(&s);
            s.clock = None;
        }
        (s.parts, s.pace) = (parts.to_vec(), pace.to_vec());
        self.shared.changed.notify_all();
    }

    /// Mutes the sound of these stretches of the recording, in units of the track, from what
    /// is heard next on; the pictures go on as they did.
    pub fn hush(&self, quiet: &[Part]) {
        let mut s = self.shared.lock();
        if s.quiet != quiet {
            s.quiet = quiet.to_vec();
            self.shared.changed.notify_all();
        }
    }

    /// Lets these voices said anew be heard over their stretches, from what is heard next on;
    /// the sound of the recording there is to be muted with `hush`.
    pub fn dub(&self, voices: &[Dubbed]) {
        let mut s = self.shared.lock();
        if s.voices != voices {
            s.voices = voices.to_vec();
            self.shared.changed.notify_all();
        }
    }

    /// The step the times of the pictures are counted in: every picture comes at a whole
    /// number of these, in units of the track. A recording cut at such times has no picture
    /// left that is shown for a sliver of its time only.
    pub fn grid(&self) -> u64 {
        fn gcd(a: u64, b: u64) -> u64 {
            if b == 0 { a } else { gcd(b, a % b) }
        }
        self.movie.pictures.iter().fold(self.movie.length(), |g, p| gcd(g, p.time)).max(1)
    }

    /// How many units of the track make a second. Thousandths of a second are too coarse to
    /// say where one picture ends and the next begins; the units are what the file counts in.
    pub fn scale(&self) -> u64 {
        self.movie.track.timescale.max(1) as u64
    }

    /// The length of the recording, in units of the track.
    pub fn whole(&self) -> u64 {
        self.movie.length()
    }

    /// Where the recording stands, in units of the track.
    pub fn place(&self) -> u64 {
        self.units(&self.shared.lock())
    }

    /// What the clock of playing goes by while it plays: at that moment the recording stood
    /// at that time, in units of the track. None until the first picture is due.
    pub fn clock(&self) -> Option<(Instant, u64)> {
        let s = self.shared.lock();
        s.clock.filter(|_| s.playing)
    }

    /// When the picture that is shown at a time came, and when the next one takes its place.
    pub fn picture(&self, units: u64) -> (u64, u64) {
        let i = self.movie.at_time(units.min(self.movie.length()));
        (self.movie.pictures[i].time, self.movie.pictures.get(i + 1).map_or(self.movie.length(), |p| p.time))
    }

    /// Goes to a time in units of the track; playing goes on from there if it was on.
    pub fn go_to(&self, units: u64) {
        let mut s = self.shared.lock();
        self.go(&mut s, units);
        self.shared.changed.notify_all();
    }

    pub fn playing(&self) -> bool {
        self.shared.lock().playing
    }

    /// Playing came to the end of the recording, or of the part it keeps to, and stopped there.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn ended(&self) -> bool {
        self.shared.lock().ended
    }

    /// Why playing stopped, said once.
    pub fn failure(&self) -> Option<String> {
        self.shared.lock().failed.take()
    }

    /// Plays on from where the recording stands: from the start of the next part that is
    /// kept if it stands where nothing is, and from the very start if it stands at the end.
    pub fn play(&self) {
        let mut s = self.shared.lock();
        let from = match part_from(&s.parts, s.at, self.movie.length()) {
            Some((start, _)) if !s.ended => s.at.max(start),
            _ => s.parts.first().map_or(0, |p| p.0),
        };
        if s.ended || from != s.at {
            self.go(&mut s, from);
        }
        s.playing = true;
        self.shared.changed.notify_all();
    }

    pub fn pause(&self) {
        let mut s = self.shared.lock();
        s.at = self.units(&s);
        (s.playing, s.clock) = (false, None);
        self.shared.changed.notify_all();
    }

    /// Goes to a time in thousandths of a second; playing goes on from there if it was on.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn seek(&self, millis: u64) {
        let mut s = self.shared.lock();
        self.go(&mut s, self.movie.units(millis));
        self.shared.changed.notify_all();
    }

    /// Goes `by` pictures on (or back, if negative) from the one on the screen.
    pub fn step(&self, by: i64) {
        let mut s = self.shared.lock();
        let last = self.movie.pictures.len() as i64 - 1;
        let i = (self.movie.at_time(self.units(&s)) as i64 + by).clamp(0, last.max(0)) as usize;
        self.go(&mut s, self.movie.pictures[i].time);
        self.shared.changed.notify_all();
    }

    fn go(&self, s: &mut State, units: u64) {
        let units = units.min(self.movie.length());
        (s.seek, s.at, s.clock, s.ended) = (Some(units), units, None, false);
    }

    /// Says how many pixels wide and high the place is that the picture is shown in: a large
    /// recording is painted no larger than can be seen.
    pub fn set_view(&self, wide: usize, high: usize) {
        let mut s = self.shared.lock();
        if s.view == (wide, high) {
            return;
        }
        let (w, h) = (self.movie.track.width as usize, self.movie.track.height as usize);
        // the thread sees for itself whether the picture on the screen must be painted
        // again: it only has to be woken when that may be so
        let changes = Planes::scale_for(w, h, wide, high) != Planes::scale_for(w, h, s.view.0, s.view.1);
        s.view = (wide, high);
        if changes {
            self.shared.changed.notify_all();
        }
    }

    /// The newest picture, if there is one the window has not taken yet.
    pub fn take_frame(&self) -> Option<Frame> {
        self.shared.lock().frame.take()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.lock().quit = true;
        self.shared.changed.notify_all();
        // the threads look at this between two pictures, or two pieces of sound: one
        // picture at most is waited for
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// Unpacks the sound of `movie` from `file` from start to end, and adds a point to the wave
/// for each hundredth of a second of it, until the player is closed.
fn make_wave(movie: &Movie, mut file: File, shared: &Shared, points: &Mutex<Vec<f32>>, wake: &dyn Fn()) {
    let Ok(mut decoder) = sound::Decoder::new() else { return };
    // the samples the encoder put out before the sound itself began
    let mut skip = movie.track.sound.map_or(0, |s| s.pre_skip as usize);
    let (mut data, mut pcm, mut made) = (Vec::new(), Vec::new(), Vec::new());
    let (mut loudest, mut had, mut told) = (0f32, 0u64, Instant::now());
    for (n, p) in movie.sound.iter().enumerate() {
        if n % 50 == 0 && shared.lock().quit {
            return;
        }
        pcm.clear();
        unpack(&mut file, &mut decoder, p, &mut data, &mut pcm);
        let skipped = skip.min(pcm.len() / sound::CHANNELS);
        skip -= skipped;
        for both in pcm[skipped * sound::CHANNELS..].chunks_exact(sound::CHANNELS) {
            loudest = both.iter().fold(loudest, |m, s| m.max(s.abs()));
            had += 1;
            if had == POINT {
                made.push(sound::height(loudest));
                (loudest, had) = (0.0, 0);
            }
        }
        // the window is told of more of the wave twice a second, and once it is whole
        if n + 1 == movie.sound.len() || told.elapsed() >= Duration::from_millis(500) {
            points.lock().unwrap_or_else(|e| e.into_inner()).append(&mut made);
            told = Instant::now();
            wake();
        }
    }
}

/// Adds the sound of packet `p` to `pcm`; silence as long as the packet when it cannot be
/// read or unpacked.
fn unpack(file: &mut File, decoder: &mut sound::Decoder, p: &crate::movie::Packet, data: &mut Vec<u8>, pcm: &mut Vec<f32>) {
    data.resize(p.size as usize, 0);
    let at = pcm.len();
    let read = file.seek(SeekFrom::Start(p.at)).and_then(|_| file.read_exact(data)).is_ok();
    if !read || decoder.decode(data, pcm).is_err() {
        pcm.truncate(at);
        pcm.resize(at + p.duration as usize * sound::CHANNELS, 0.0);
    }
}

/// The sound of a recording, unpacked in its order from a place on.
pub(crate) struct Sound<'a> {
    movie: &'a Movie,
    file: File,
    decoder: Option<sound::Decoder>,
    /// The packet to unpack next.
    next: usize,
    /// What is unpacked and not taken yet, left and right in turn.
    pcm: std::collections::VecDeque<f32>,
    /// The time of the first of them, in samples of the recording: below nought for those
    /// the encoder put out before the sound began.
    at: i64,
    data: Vec<u8>,
    piece: Vec<f32>,
    /// The stretches that are muted, in samples of the recording as `go` counts them.
    quiet: Vec<(u64, u64)>,
    /// The voices said anew that are heard over the sound.
    voices: Vec<Voice>,
}

/// How long the sound takes to fall silent before a muted stretch, and to come back after
/// it, in samples: long enough not to be heard as a click.
pub(crate) const FADE: u64 = sound::RATE * 6 / 1000;

/// How loud the sound is kept at sample `at`, by the muted stretches `quiet`: nothing inside
/// one, all of it further than `FADE` from them, and between the two near their edges.
fn kept_at(quiet: &[(u64, u64)], at: i64) -> f32 {
    quiet.iter().fold(1.0f32, |kept, &(a, b)| {
        let (a, b) = (a as i64, b as i64);
        let away = if at < a { a - at } else if at >= b { at - b + 1 } else { 0 };
        kept.min((away as f32 / FADE as f32).min(1.0))
    })
}

/// How many packets are unpacked before the place the sound is to start from: the decoder
/// needs a moment of what came before to make it as it was.
const PRE_ROLL: usize = 8;

impl<'a> Sound<'a> {
    pub(crate) fn new(movie: &'a Movie, file: File) -> Sound<'a> {
        Sound { movie, file, decoder: None, next: 0, pcm: Default::default(), at: 0, data: Vec::new(), piece: Vec::new(), quiet: Vec::new(), voices: Vec::new() }
    }

    /// Lets these voices be heard over their stretches, from what is taken next on. Each
    /// comes in and goes out as fast as a muted stretch does, not to be heard as a click.
    pub(crate) fn dub(&mut self, voices: Vec<Voice>) {
        self.voices = voices;
    }

    /// Mutes these stretches, in samples of the recording as `go` counts them: what is taken
    /// of them from now on is silent, and the sound fades out before each and in after it.
    pub(crate) fn hush(&mut self, quiet: Vec<(u64, u64)>) {
        self.quiet = quiet;
    }

    fn pre_skip(&self) -> i64 {
        self.movie.track.sound.map_or(0, |s| s.pre_skip as i64)
    }

    /// Goes to `to`, in samples of the recording: what is taken next starts there.
    pub(crate) fn go(&mut self, to: u64) {
        // the packets count from the first sample the encoder put out
        let packets = &self.movie.sound;
        let within = to as i64 + self.pre_skip();
        let first = packets.partition_point(|p| (p.time + p.duration as u64) as i64 <= within).saturating_sub(PRE_ROLL);
        (self.decoder, self.next) = (sound::Decoder::new().ok(), first);
        self.pcm.clear();
        self.at = packets.get(first).map_or(within, |p| p.time as i64) - self.pre_skip();
        // what comes before the place is unpacked only to be passed over
        while self.at < to as i64 && self.more() {
            let over = ((to as i64 - self.at) as usize).min(self.pcm.len() / sound::CHANNELS);
            self.pcm.drain(..over * sound::CHANNELS);
            self.at += over as i64;
        }
        self.at = self.at.max(to as i64);
    }

    /// Unpacks one more packet; false after the last one.
    fn more(&mut self) -> bool {
        let Some(p) = self.movie.sound.get(self.next) else { return false };
        self.next += 1;
        self.piece.clear();
        match &mut self.decoder {
            Some(decoder) => unpack(&mut self.file, decoder, p, &mut self.data, &mut self.piece),
            None => self.piece.resize(p.duration as usize * sound::CHANNELS, 0.0),
        }
        self.pcm.extend(self.piece.iter().copied());
        true
    }

    /// The next `count` samples (of each channel), left and right in turn; those from `end`
    /// on, in samples of the recording, and those after the last packet are silent.
    pub(crate) fn take(&mut self, count: usize, end: u64) -> Vec<f32> {
        while self.pcm.len() < count * sound::CHANNELS && self.more() {}
        let have = (self.pcm.len() / sound::CHANNELS).min(count);
        let mut out: Vec<f32> = self.pcm.drain(..have * sound::CHANNELS).collect();
        out.resize(count * sound::CHANNELS, 0.0);
        let heard = (end.min(i64::MAX as u64) as i64 - self.at).clamp(0, count as i64) as usize;
        out[heard * sound::CHANNELS..].fill(0.0);
        // only the muted stretches near what is taken make it quieter
        let (from, to) = (self.at - FADE as i64, self.at + (count + FADE as usize) as i64);
        let near: Vec<(u64, u64)> = self.quiet.iter().copied().filter(|&(a, b)| (a as i64) < to && (b as i64) > from).collect();
        if !near.is_empty() {
            for (n, both) in out.chunks_exact_mut(sound::CHANNELS).enumerate() {
                let kept = kept_at(&near, self.at + n as i64);
                both.iter_mut().for_each(|s| *s *= kept);
            }
        }
        for (a, b, first, pcm) in &self.voices {
            let (a, b, first) = (*a as i64, (*b).min(end) as i64, *first as i64);
            for t in a.max(self.at).max(first)..b.min(self.at + count as i64) {
                let Some(said) = pcm.get((t - first) as usize * sound::CHANNELS..(t - first + 1) as usize * sound::CHANNELS) else { break };
                let ramp = ((t - a + 1).min(b - t) as f32 / FADE as f32).min(1.0);
                let n = (t - self.at) as usize * sound::CHANNELS;
                for (o, v) in out[n..n + sound::CHANNELS].iter_mut().zip(said) {
                    *o = (*o + v * ramp).clamp(-1.0, 1.0);
                }
            }
        }
        self.at += count as i64;
        out
    }
}

/// A time of the pictures' track in samples of the sound.
fn samples(movie: &Movie, units: u64) -> u64 {
    (units as u128 * sound::RATE as u128 / movie.track.timescale.max(1) as u128) as u64
}

/// How far ahead of what is heard the sound is handed over: enough that a late turn of the
/// thread is not heard as a gap.
const AHEAD: u64 = sound::RATE * 60 / 1000;
/// Sound that is further than this from where the pictures are is started anew from there.
const ASTRAY: u64 = sound::RATE * 80 / 1000;
/// How often the thread of the sound looks at where playing stands.
const LOOK: Duration = Duration::from_millis(10);

/// Plays the sound of `movie` from `file` while the pictures play, until the player is
/// closed. The device is opened when playing begins, and when it cannot be, the recording
/// plays without sound until playing begins once more.
fn speak(movie: &Movie, file: File, shared: &Shared) {
    use crate::system_sound::{Com, Speaker};
    let _com = Com::new();
    let (mut speaker, mut refused): (Option<Speaker>, bool) = (None, false);
    let mut sound = Sound::new(movie, file);
    // what is handed over since the sound was last started: from where in the recording, how
    // many samples of the device, at what pace; none while nothing is handed over
    let mut fed: Option<(u64, u64, u32)> = None;
    // the sound at a pace other than the recording's
    let mut stretch: Option<Stretch> = None;
    // the muted stretches the sound was last given, and the voices said anew
    let mut quiet: Vec<Part> = Vec::new();
    let mut voices: Vec<Dubbed> = Vec::new();
    loop {
        let heard = {
            let s = shared.lock();
            if s.quit {
                return;
            }
            if s.quiet != quiet {
                quiet = s.quiet.clone();
                sound.hush(quiet.iter().map(|&(a, b)| (samples(movie, a), samples(movie, b))).collect());
            }
            if s.voices != voices {
                voices = s.voices.clone();
                sound.dub(voices.iter().map(|d| (samples(movie, d.span.0), samples(movie, d.span.1), samples(movie, d.at), d.pcm.clone())).collect());
            }
            let heard = hearing(&s, movie);
            if heard.is_none() && fed.is_none() {
                // silent: until something changes
                refused = false;
                drop(shared.changed.wait(s).unwrap_or_else(|e| e.into_inner()));
                continue;
            }
            heard
        };
        match heard {
            None => {
                if let Some(sp) = &mut speaker {
                    sp.hush();
                }
                fed = None;
            }
            Some((place, stop, rate)) => {
                if speaker.is_none() && !refused {
                    speaker = Speaker::open().ok();
                    refused = speaker.is_none();
                }
                let Some(sp) = &mut speaker else {
                    std::thread::sleep(LOOK * 10);
                    continue;
                };
                let (want, end) = (samples(movie, place), samples(movie, stop));
                // samples of the device in samples of the recording, at this pace
                let paced = |n: u64| n * rate as u64 / 100;
                // where what is heard now is in the recording, by what was handed over
                let now = fed.filter(|f| f.2 == rate).map(|(from, given, _)| (from + paced(given)).saturating_sub(paced(sp.waiting() + sp.latency)));
                if now.is_none_or(|now| now.abs_diff(want) > paced(ASTRAY).max(ASTRAY)) {
                    sp.hush();
                    let from = want + paced(sp.latency);
                    sound.go(from);
                    stretch = (rate != 100).then(|| Stretch::new(rate));
                    fed = Some((from, 0, rate));
                }
                let count = (AHEAD + sp.latency).saturating_sub(sp.waiting()).min(sp.free());
                let pcm = match &mut stretch {
                    Some(stretch) => stretch.take(count as usize, |n| sound.take(n, end)),
                    None => sound.take(count as usize, end),
                };
                if sp.play(&pcm).is_err() {
                    // the device is gone: another is looked for when playing begins anew
                    (speaker, refused, fed) = (None, true, None);
                    continue;
                }
                if let Some(f) = &mut fed {
                    f.1 += count;
                }
            }
        }
        let s = shared.lock();
        if !s.quit {
            drop(shared.changed.wait_timeout(s, LOOK).unwrap_or_else(|e| e.into_inner()));
        }
    }
}

fn run(movie: &Movie, mut file: File, mut decoder: Decoder, shared: &Shared, wake: &dyn Fn()) {
    let pictures = &movie.pictures;
    let span = |units: u64| Duration::from_secs_f64(units as f64 / movie.track.timescale.max(1) as f64);
    // the picture the decoder decoded last, the one painted last, the one a wish asks for
    let (mut have, mut shown, mut want): (Option<usize>, Option<usize>, Option<usize>) = (None, None, None);
    let (mut data, mut painted) = (Vec::new(), Instant::now());
    // how many times smaller than it is the picture on the screen was painted, or was last
    // tried to be: the place it is shown in may change while it is on its way there
    let by_for = |view: (usize, usize)| Planes::scale_for(movie.track.width as usize, movie.track.height as usize, view.0, view.1);
    let mut sized = 1;
    // when the way to the wanted picture began, and whether pictures may be shown on the way
    let (mut began, mut on_the_way) = (Instant::now(), true);
    loop {
        // what to do next is decided with the state in hand; the work is done without it
        let (i, paint, view) = {
            let mut s = shared.lock();
            loop {
                if s.quit {
                    return;
                }
                if let Some(to) = s.seek.take() {
                    // a wish that takes the place of one not yet fulfilled is the same way still
                    if want.is_none() {
                        began = Instant::now();
                    }
                    (want, on_the_way) = (Some(movie.at_time(to)), true);
                }
                if !s.playing && want.is_none() && shown.is_some() && by_for(s.view) != sized {
                    // the picture on the screen once more, in its new size, and no other
                    (want, have, on_the_way, sized) = (shown, None, false, by_for(s.view));
                }
                if let Some(w) = want {
                    match toward(movie, have, w) {
                        Some(i) => break (i, i == w || (on_the_way && painted.max(began).elapsed() >= ON_THE_WAY), s.view),
                        None => {
                            want = None;
                            continue;
                        }
                    }
                }
                if !s.playing {
                    s = shared.changed.wait(s).unwrap_or_else(|e| e.into_inner());
                    continue;
                }
                let now = Instant::now();
                if s.clock.is_none() {
                    // playing keeps to the parts: from where nothing is kept it goes on to
                    // the next part, and after the last one it is over
                    match part_from(&s.parts, s.at, movie.length()) {
                        None => {
                            (s.playing, s.ended) = (false, true);
                            drop(s);
                            wake();
                            s = shared.lock();
                            continue;
                        }
                        Some((start, _)) if s.at < start => {
                            s.at = start;
                            (want, on_the_way, began) = (Some(movie.at_time(start)), false, now);
                            continue;
                        }
                        Some(_) => {}
                    }
                }
                if s.clock.is_none() {
                    s.clock = Some((now, s.at));
                    // the sound goes by the clock: had it looked before there was one, it
                    // would sleep on
                    shared.changed.notify_all();
                }
                let (since, from) = s.clock.unwrap_or((now, s.at));
                let next = have.map_or(0, |h| h + 1);
                // the clock goes at the pace of the stretch it was started in, to its end:
                // from there it is started anew
                let (stop, rate) = leg(&s.parts, &s.pace, from, movie.length()).unwrap_or((movie.length(), 100));
                let due = |units: u64| since + span(units.saturating_sub(from)).mul_f64(100.0 / rate as f64);
                let Some(p) = pictures.get(next).filter(|p| p.time < stop) else {
                    // the last picture of the part stays for its time; what comes then is
                    // seen from where the part ends
                    let end = due(stop);
                    if now >= end {
                        (s.clock, s.at) = (None, stop);
                    } else {
                        s = shared.changed.wait_timeout(s, end - now).unwrap_or_else(|e| e.into_inner()).0;
                    }
                    continue;
                };
                let at = due(p.time);
                if now < at {
                    s = shared.changed.wait_timeout(s, at - now).unwrap_or_else(|e| e.into_inner()).0;
                    continue;
                }
                if now - at > TOO_LATE {
                    s.clock = Some((now, p.time));
                }
                // a picture whose time is over already is decoded but not painted, unless the
                // screen has stood still for long
                let over = pictures.get(next + 1).is_some_and(|n| now >= due(n.time));
                break (next, !over || painted.elapsed() >= ON_THE_WAY, s.view);
            }
        };
        let p = &pictures[i];
        data.resize(p.size as usize, 0);
        let read = file.seek(SeekFrom::Start(p.at)).and_then(|_| file.read_exact(&mut data)).map_err(|e| e.to_string());
        let frame = read.and_then(|()| {
            let Some(picture) = decoder.decode(&data, p.key)? else { return Ok(None) };
            if !paint {
                return Ok(None);
            }
            let planes = picture.planes().ok_or("the decoder gave a picture that is not whole")?;
            let by = Planes::scale_for(planes.width, planes.height, view.0, view.1);
            let mut pixels = Vec::new();
            let (w, h) = planes.paint(by, &mut pixels);
            Ok(Some(Frame { size: [w, h], pixels, index: i }))
        });
        match frame {
            Ok(frame) => {
                have = Some(i);
                if let Some(frame) = frame {
                    (shown, painted, sized) = (Some(i), Instant::now(), by_for(view));
                    shared.lock().frame = Some(frame);
                    wake();
                }
            }
            Err(why) => {
                // nothing more is tried until the user asks for something
                (have, want) = (None, None);
                let mut s = shared.lock();
                s.at = movie.pictures[i].time;
                (s.playing, s.clock, s.failed) = (false, None, Some(why));
                drop(s);
                wake();
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::codec::{Encoder, Yuv, convert};
    use crate::mp4::{Track, Writer};
    use std::path::PathBuf;
    use std::sync::mpsc;

    /// When each picture of the test recording is shown, in thirtieths of a second: the
    /// fourth and the ninth stay for a second, as on a screen that stands still.
    pub(crate) const TICKS: [u64; 14] = [0, 1, 2, 3, 33, 34, 35, 36, 37, 67, 68, 69, 70, 71];
    pub(crate) const END: u64 = 75;
    pub(crate) const KEY_EVERY: usize = 5;

    /// The grey that picture `i` is filled with.
    pub(crate) fn grey(i: usize) -> u8 {
        30 + i as u8 * 15
    }

    fn movie_of(times: &[(u64, bool)]) -> Movie {
        let track = Track { width: 64, height: 48, timescale: 30000, sps: vec![1], pps: vec![1], created: 0, sound: None };
        let pictures = times.iter().map(|&(time, key)| crate::movie::Picture { at: 0, size: 0, time, duration: 1000, key }).collect();
        Movie { track, pictures, spots: None, sound: Vec::new() }
    }

    #[test]
    fn going_somewhere_starts_at_a_key_picture_and_goes_on_from_where_it_is() {
        let m = movie_of(&[(0, true), (1000, false), (2000, false), (3000, true), (4000, false), (5000, false)]);
        // nothing decoded yet, or a picture of another stretch: from the key picture
        assert_eq!(toward(&m, None, 2), Some(0));
        assert_eq!(toward(&m, Some(1), 5), Some(3));
        assert_eq!(toward(&m, Some(5), 4), Some(3));
        assert_eq!(toward(&m, Some(4), 1), Some(0));
        // on the way already: the next picture
        assert_eq!(toward(&m, Some(0), 2), Some(1));
        assert_eq!(toward(&m, Some(3), 5), Some(4));
        assert_eq!(toward(&m, Some(2), 3), Some(3));
        // there
        assert_eq!(toward(&m, Some(4), 4), None);
        assert_eq!(toward(&m, Some(0), 0), None);
    }

    pub(crate) fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("skrinchik-player-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("recording.mp4")
    }

    /// Records the test recording: `w` by `h`, each picture with a square of its own grey in
    /// the middle of the same stripes.
    pub(crate) fn record(path: &Path, w: usize, h: usize) {
        record_with(path, w, h, None);
    }

    /// The same, the recording saying that the mouse pointer is at `pointer` in every one of
    /// its pictures, if one is given.
    pub(crate) fn record_with(path: &Path, w: usize, h: usize, pointer: Option<(i16, i16)>) {
        let mut enc = Encoder::new(w, h, 30.0).unwrap();
        let (mut yuv, mut writer) = (Yuv::default(), None);
        for (i, tick) in TICKS.into_iter().enumerate() {
            let g = grey(i);
            let mut data: Vec<u8> = [0x40, 0x90, 0xd0, 255].repeat(w * h);
            for y in 0..h {
                for x in (0..w).filter(|x| x / 16 % 2 == 0 || (x.abs_diff(w / 2) < w / 8 && y.abs_diff(h / 2) < h / 8)) {
                    let inside = x.abs_diff(w / 2) < w / 8 && y.abs_diff(h / 2) < h / 8;
                    data[(y * w + x) * 4..][..4].copy_from_slice(&if inside { [g, g, g, 255] } else { [0x30, 0x30, 0x34, 255] });
                }
            }
            convert(&data, w, h, w * 4, true, (w, h, 1), &mut yuv);
            let p = enc.encode(&yuv, tick * 1000 / 30, i % KEY_EVERY == 0).unwrap().expect("a picture");
            assert_eq!(p.key, i % KEY_EVERY == 0);
            let writer = writer.get_or_insert_with(|| {
                let (sps, pps) = enc.parameter_sets().unwrap();
                let mut writer = Writer::create(path, Track { width: w as u32, height: h as u32, timescale: 30000, sps: sps.to_vec(), pps: pps.to_vec(), created: 0, sound: None }).unwrap();
                if pointer.is_some() {
                    writer.tell_pointer();
                }
                writer
            });
            writer.push(&p.data, tick * 1000, p.key).unwrap();
            writer.pointer(pointer);
        }
        writer.unwrap().finish(END * 1000).unwrap();
    }

    struct Watched {
        player: Player,
        woken: mpsc::Receiver<()>,
        /// The picture on the screen: the last one the player gave.
        shown: std::cell::Cell<Option<usize>>,
    }

    fn open(name: &str, w: usize, h: usize) -> Watched {
        let path = temp(name);
        record(&path, w, h);
        let (tx, woken) = mpsc::channel();
        let player = Player::open(&path, move || {
            let _ = tx.send(());
        }).unwrap();
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        Watched { player, woken, shown: Default::default() }
    }

    impl Watched {
        /// The next picture the player has ready, waited for up to `secs`.
        fn next(&self, secs: f64) -> Option<Frame> {
            let until = Instant::now() + Duration::from_secs_f64(secs);
            loop {
                if let Some(f) = self.player.take_frame() {
                    // the picture is the one it says it is
                    let mid = f.pixels[f.size[1] / 2 * f.size[0] + f.size[0] / 2];
                    assert!(mid.r().abs_diff(grey(f.index)) <= 5, "picture {} is {:?}, not grey {}", f.index, mid, grey(f.index));
                    self.shown.set(Some(f.index));
                    return Some(f);
                }
                self.woken.recv_timeout(until.checked_duration_since(Instant::now())?).ok()?;
            }
        }

        /// Waits until nothing more comes: the picture on the screen is then picture `i`, and
        /// no other was shown on the way to it.
        fn settles_on(&self, i: usize) {
            let mut came = Vec::new();
            while let Some(f) = self.next(0.3) {
                came.push(f.index);
            }
            assert_eq!(self.shown.get(), Some(i));
            assert!(came.len() <= 1, "{came:?} were shown on the way to {i}");
        }
    }

    /// The four tests below play with the real library:
    /// `SKRINCHIK_DATA_DIR=<folder with codecs/> cargo test player -- --ignored`.
    #[test]
    #[ignore]
    fn the_picture_of_any_time_is_shown() {
        let w = open("seek", 320, 240);
        assert_eq!((w.player.size(), w.player.length()), ((320, 240), 2500));
        w.settles_on(0);
        // inside the second for which the fourth picture stays, at its edges, at the very
        // end and past it, back to the start
        for (millis, picture) in [(500, 3), (100, 3), (1099, 3), (1100, 4), (1234, 8), (2233, 8), (2234, 9), (2499, 13), (2500, 13), (9999, 13), (34, 1), (0, 0)] {
            w.player.seek(millis);
            w.settles_on(picture);
            assert_eq!(w.player.position(), millis.min(2500), "after going to {millis}");
            assert!(!w.player.playing() && !w.player.ended());
        }
        // picture by picture, and no further than the ends
        for (by, picture) in [(1, 1), (1, 2), (-1, 1), (-5, 0), (99, 13), (1, 13)] {
            w.player.step(by);
            w.settles_on(picture);
        }
    }

    /// The sound sleeps until there is something to hear: it is woken when the clock starts,
    /// also when it looks before the pictures have started it.
    #[test]
    #[ignore]
    fn the_sound_is_woken_when_playing_begins() {
        for _ in 0..20 {
            let w = open("woken", 320, 240);
            w.settles_on(0);
            let (movie, shared) = (w.player.movie.clone(), w.player.shared.clone());
            let (tx, asleep) = mpsc::channel();
            let sound = std::thread::spawn(move || {
                let mut s = shared.lock();
                tx.send(()).unwrap();
                while hearing(&s, &movie).is_none() {
                    let (state, late) = shared.changed.wait_timeout(s, Duration::from_millis(700)).unwrap();
                    if late.timed_out() {
                        return false;
                    }
                    s = state;
                }
                true
            });
            asleep.recv().unwrap();
            w.player.play();
            assert!(sound.join().unwrap(), "the sound sleeps on");
        }
    }

    #[test]
    #[ignore]
    fn only_the_newest_wish_to_go_somewhere_counts() {
        let w = open("newest", 320, 240);
        w.settles_on(0);
        for millis in [2400, 100, 1300, 700, 2300, 40, 1240] {
            w.player.seek(millis);
        }
        w.settles_on(8);
    }

    #[test]
    #[ignore]
    fn a_recording_plays_at_its_own_pace_to_its_end() {
        let w = open("play", 320, 240);
        w.settles_on(0);
        let started = Instant::now();
        w.player.play();
        let (mut seen, mut times) = (vec![0], vec![0.0]);
        // woken for every picture and once more when the end is reached
        while !w.player.ended() {
            match w.player.take_frame() {
                Some(f) => {
                    assert!(f.index > *seen.last().unwrap(), "picture {} after {:?}", f.index, seen);
                    seen.push(f.index);
                    times.push(started.elapsed().as_secs_f64());
                }
                None => w.woken.recv_timeout(Duration::from_secs(3)).expect("playing goes on"),
            }
        }
        let took = started.elapsed().as_secs_f64();
        assert!(w.player.ended() && !w.player.playing());
        assert_eq!(w.player.position(), 2500);
        assert!((2.45..2.8).contains(&took), "two and a half seconds took {took:.2}");
        // each picture came when it was due, the ones after a still second too
        assert!(seen.len() >= 12, "only {seen:?} were shown");
        for (i, at) in seen.iter().zip(&times).skip(1) {
            let due = TICKS[*i] as f64 / 30.0;
            assert!((due - 0.02..due + 0.25).contains(at), "picture {i} due at {due:.2} came at {at:.2}");
        }
        // playing again starts from the beginning
        w.player.play();
        assert_eq!(w.next(3.0).map(|f| f.index), Some(0));
        assert!(w.player.playing() && !w.player.ended());
        // stopped half-way, nothing more comes and the place is kept
        std::thread::sleep(Duration::from_millis(600));
        w.player.pause();
        let at = w.player.position();
        while w.next(0.3).is_some() {}
        assert!((500..900).contains(&at) && w.player.position() == at, "stopped at {at}");
        assert!(w.next(0.5).is_none());
        // and goes on from there
        w.player.play();
        let f = w.next(3.0).expect("a picture after playing on");
        assert!(f.index >= 3, "played on with picture {}", f.index);
        // closing while it plays does not wait for the recording
        let closing = Instant::now();
        drop(w);
        assert!(closing.elapsed() < Duration::from_millis(500));
    }

    #[test]
    #[ignore]
    fn playing_keeps_to_a_part_of_the_recording() {
        let w = open("part", 320, 240);
        w.settles_on(0);
        // from inside the second for which the fourth picture stays to the middle of the
        // time of the eleventh: the pictures before and after are not played
        w.player.keep(&[(18_000, 68_400)], &[]);
        assert_eq!((w.player.scale(), w.player.whole(), w.player.picture(18_000), w.player.picture(75_000)), (30_000, 75_000, (3000, 33_000), (71_000, 75_000)));
        assert_eq!(w.player.grid(), 1000);
        let played = |from_start: bool| {
            let started = Instant::now();
            w.player.play();
            let mut seen = Vec::new();
            while !w.player.ended() {
                match w.player.take_frame() {
                    Some(f) => seen.push(f.index),
                    None => w.woken.recv_timeout(Duration::from_secs(3)).expect("playing goes on"),
                }
            }
            seen.extend(w.player.take_frame().map(|f| f.index));
            let took = started.elapsed().as_secs_f64();
            assert!(!w.player.playing());
            assert_eq!(w.player.position(), 2280);
            if from_start {
                assert_eq!((seen.first(), seen.last()), (Some(&3), Some(&10)), "{seen:?}");
                assert!((1.63..1.95).contains(&took), "1.68 seconds took {took:.2}");
            }
            assert!(seen.windows(2).all(|p| p[0] < p[1]) && seen.iter().all(|i| (3..=10).contains(i)), "{seen:?}");
        };
        // from the start of the part when the recording stands before it, at its end, and
        // after it
        played(true);
        played(true);
        w.player.seek(2400);
        w.settles_on(13);
        played(true);
        // and on from where it stands inside the part
        w.player.seek(2200);
        w.settles_on(8);
        played(false);
        // the pictures outside the part can be gone to, and the whole is played again
        w.player.seek(100);
        w.settles_on(3);
        w.player.keep(&[], &[]);
        w.player.seek(2300);
        w.settles_on(11);
        w.player.play();
        assert_eq!(w.next(3.0).map(|f| f.index), Some(12));
    }

    #[test]
    fn playing_goes_through_a_stretch_at_one_pace_up_to_where_it_changes() {
        let (parts, pace) = ([(10, 50), (70, 90)], [((0, 30), 200), ((30, 40), 50), ((80, 100), 400)]);
        // inside a part: to where the pace changes, or to the end of the part
        assert_eq!(leg(&parts, &pace, 10, 100), Some((30, 200)));
        assert_eq!(leg(&parts, &pace, 30, 100), Some((40, 50)));
        assert_eq!(leg(&parts, &pace, 45, 100), Some((50, 100)));
        // where nothing is kept: the part that comes next, from its start
        assert_eq!(leg(&parts, &pace, 0, 100), Some((30, 200)));
        assert_eq!(leg(&parts, &pace, 50, 100), Some((80, 100)));
        assert_eq!(leg(&parts, &pace, 85, 100), Some((90, 400)));
        assert_eq!(leg(&parts, &pace, 90, 100), None);
        // the whole recording, at one pace or at none of its own
        assert_eq!(leg(&[], &[((0, 100), 150)], 20, 100), Some((100, 150)));
        assert_eq!((leg(&[], &[], 20, 100), leg(&[], &[], 100, 100)), (Some((100, 100)), None));
    }

    #[test]
    fn sound_is_heard_while_playing_at_the_pace_of_where_it_stands() {
        let movie = movie_of(&[(0, true), (100_000, false)]);
        let state = |at: u64, parts: &[Part], pace: &[Paced]| State { playing: true, clock: Some((Instant::now(), at)), at, parts: parts.to_vec(), pace: pace.to_vec(), ..State::default() };
        let heard = |s: &State| hearing(s, &movie).map(|(place, stop, rate)| (place / 1000, stop, rate));
        // the whole recording, to its end
        assert_eq!(heard(&state(10_000, &[], &[])), Some((10, 101_000, 100)));
        // a part followed by what is cut out, and two parts that touch
        assert_eq!(heard(&state(10_000, &[(0, 40_000), (50_000, 80_000)], &[])), Some((10, 40_000, 100)));
        assert_eq!(heard(&state(10_000, &[(0, 50_000), (50_000, 80_000), (90_000, 95_000)], &[])), Some((10, 80_000, 100)));
        // at the pace of the stretch it stands in, the sound going on past where the pace
        // changes
        assert_eq!(heard(&state(10_000, &[], &[((30_000, 60_000), 200)])), Some((10, 101_000, 100)));
        assert_eq!(heard(&state(35_000, &[], &[((30_000, 60_000), 200)])), Some((35, 101_000, 200)));
        assert_eq!(heard(&state(40_000, &[(30_000, 50_000)], &[((30_000, 60_000), 50)])), Some((40, 50_000, 50)));
        // nothing while it stands still
        assert_eq!(heard(&State { playing: false, ..state(10_000, &[], &[]) }), None);
    }

    #[test]
    fn the_wave_says_how_loud_each_stretch_is_at_its_loudest() {
        // a hundredth of a second is 300 units of a track of 30000 a second
        let wave = Wave { points: Arc::new(Mutex::new(vec![0.1, 0.5, 0.2, 0.9, 0.3])), scale: 30_000 };
        assert_eq!(wave.heights(&[0, 300, 900, 1500]), [0.1, 0.5, 0.9]);
        // a stretch shorter than a point is as loud as its point, and what is not made yet
        // is silent
        assert_eq!(wave.heights(&[1000, 1100, 1400, 3000, 6000]), [0.9, 0.9, 0.3, 0.0]);
        assert!(wave.heights(&[0]).is_empty());
        // a made-up wave is as long as it is asked to be, and goes up and down
        let pretend = Wave::pretend(30_000 * 60, 30_000);
        assert_eq!(pretend.points.lock().unwrap().len(), 6000);
        let heights = pretend.heights(&(0..=60).map(|s| s * 30_000).collect::<Vec<_>>());
        assert!(heights.iter().any(|h| *h > 0.6) && heights.iter().any(|h| *h < 0.2), "{heights:?}");
    }

    /// A recording of a second and a half of pictures, and a second of sound in it: a tone
    /// that grows louder every tenth of a second, from a tenth of the loudest there can be
    /// to all of it. Gives it with what the sound is when it is unpacked from the start.
    fn record_heard(path: &Path) -> (Movie, Vec<f32>) {
        let mut encoder = sound::Encoder::new().unwrap();
        let pre_skip = encoder.pre_skip();
        let track = Track { width: 64, height: 48, timescale: 30000, sps: vec![1], pps: vec![1], created: 0, sound: Some(crate::mp4::Sound { channels: 2, pre_skip }) };
        let mut w = Writer::create(path, track).unwrap();
        let loud = |i: usize| ((i / 4800) as f32 + 1.0) / 10.0 * (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin();
        let (mut packets, mut tone) = (0usize, (0..48_000).map(loud).collect::<Vec<f32>>());
        // the encoder's own delay is made up for at the end
        tone.resize(48_000 + pre_skip as usize + sound::FRAME, 0.0);
        for (i, time) in (0..45u64).map(|i| (i, i * 1000)) {
            w.push(&[i as u8 + 1; 20], time, i % 15 == 0).unwrap();
            // a packet lasts 600 units of the pictures' track
            while packets * 600 <= time as usize && (packets + 1) * sound::FRAME <= tone.len() {
                let both: Vec<f32> = tone[packets * sound::FRAME..][..sound::FRAME].iter().flat_map(|s| [*s, *s]).collect();
                let packet = encoder.encode(&both).unwrap().to_vec();
                w.push_sound(&packet, sound::FRAME as u32);
                packets += 1;
            }
        }
        w.finish(45_000).unwrap();
        let (movie, mut file) = Movie::open(path).unwrap();
        let (mut decoder, mut all, mut data) = (sound::Decoder::new().unwrap(), Vec::new(), Vec::new());
        for p in &movie.sound {
            unpack(&mut file, &mut decoder, p, &mut data, &mut all);
        }
        all.drain(..pre_skip as usize * sound::CHANNELS);
        (movie, all)
    }

    #[test]
    fn the_sound_is_taken_from_any_place_as_it_was_recorded() {
        let path = temp("heard");
        let (movie, all) = record_heard(&path);
        assert!(movie.sound.len() >= 50, "{} packets", movie.sound.len());
        let mut heard = Sound::new(&movie, File::open(&path).unwrap());
        // from places in the middle of a packet, at its start, at the very start; and on
        for (from, count) in [(30_000usize, 2000usize), (9600, 4000), (0, 3000), (12_345, 960), (47_000, 500)] {
            heard.go(from as u64);
            for (start, count) in [(from, count), (from + count, 700)] {
                let got = heard.take(count, u64::MAX);
                let want = &all[start * 2..(start + count) * 2];
                let off = got.iter().zip(want).fold(0f32, |m, (a, b)| m.max((a - b).abs()));
                assert!(off < 0.05, "from {start}: {off} off");
            }
        }
        // silence from the end that is given on, and after the last packet
        heard.go(20_000);
        let got = heard.take(1000, 20_400);
        assert!(got[..800].iter().any(|s| s.abs() > 0.1) && got[800..].iter().all(|s| *s == 0.0));
        heard.go(48_000);
        assert!(heard.take(5000, u64::MAX)[4000..].iter().all(|s| *s == 0.0));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_wave_of_the_sound_grows_louder_as_the_sound_does() {
        let path = temp("wave");
        let (movie, _) = record_heard(&path);
        let shared = Shared { state: Mutex::new(State::default()), changed: Condvar::new() };
        let (points, told) = (Mutex::new(Vec::new()), std::cell::Cell::new(0));
        make_wave(&movie, File::open(&path).unwrap(), &shared, &points, &|| told.set(told.get() + 1));
        let points = points.into_inner().unwrap();
        // a point for every hundredth of a second of the sound, the window told once at least
        assert!((100..=102).contains(&points.len()), "{} points", points.len());
        assert!(told.get() >= 1);
        for tenth in 0..10 {
            let want = sound::height((tenth as f32 + 1.0) / 10.0);
            let got = points[tenth * 10 + 5];
            assert!((got - want).abs() < 0.05, "the tenth {tenth} is {got}, not {want}");
        }
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Plays the recording `SKRINCHIK_TEST_HEARD` (with sound, the codec in
    /// `SKRINCHIK_DATA_DIR`) for a second and a half, out loud, and listens to what the
    /// computer plays meanwhile: the sound is heard while it plays, and not once it stands.
    #[test]
    #[ignore]
    fn the_sound_of_a_recording_is_heard_as_it_plays() {
        let Ok(movie) = std::env::var("SKRINCHIK_TEST_HEARD") else { return };
        let (tx, woken) = mpsc::channel();
        let player = Player::open(Path::new(&movie), move || {
            let _ = tx.send(());
        })
        .unwrap();
        woken.recv_timeout(Duration::from_secs(10)).expect("the first picture");
        let (capture, lines, failed) = crate::system_sound::open(&[crate::system_sound::Source::System]);
        assert!(failed.is_empty(), "{failed:?}");
        let mut mixer = sound::Mixer::new(lines).unwrap();
        let t0 = Instant::now();
        mixer.begin(t0);
        std::thread::sleep(Duration::from_millis(300));
        player.play();
        std::thread::sleep(Duration::from_millis(1500));
        player.pause();
        std::thread::sleep(Duration::from_millis(900));
        let mut packets = Vec::new();
        mixer.run(t0 + Duration::from_millis(2600), |p, _| packets.push(p.to_vec())).unwrap();
        drop(capture);
        let (mut decoder, mut pcm) = (sound::Decoder::new().unwrap(), Vec::new());
        for p in &packets {
            decoder.decode(p, &mut pcm).unwrap();
        }
        // how loud each tenth of a second was
        let tenths: Vec<f32> = pcm.chunks(4800 * 2).map(|c| (c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32).sqrt()).collect();
        println!("{}", tenths.iter().map(|t| format!("{t:.3}")).collect::<Vec<_>>().join(" "));
        let playing = &tenths[5..17];
        assert!(playing.iter().all(|t| *t > 0.01), "silent while playing: {playing:?}");
        assert!(tenths[22..].iter().all(|t| *t < 0.005), "heard after it stopped: {tenths:?}");
    }

    #[test]
    #[ignore]
    fn playing_goes_at_the_pace_of_each_stretch() {
        let w = open("pace", 320, 240);
        w.settles_on(0);
        // the first 37 thirtieths of a second four times as fast, the rest twice as fast
        let pace = [((0, 37_000), 400), ((37_000, 75_000), 200)];
        w.player.keep(&[], &pace);
        let play = || {
            let started = Instant::now();
            w.player.play();
            let (mut seen, mut places) = (Vec::new(), Vec::new());
            while !w.player.ended() {
                places.push((started.elapsed().as_secs_f64(), w.player.place()));
                match w.player.take_frame() {
                    Some(f) => seen.push(f.index),
                    None => {
                        let _ = w.woken.recv_timeout(Duration::from_millis(5));
                    }
                }
                assert!(started.elapsed() < Duration::from_secs(5), "playing does not end: {seen:?}");
            }
            seen.extend(w.player.take_frame().map(|f| f.index));
            (seen, places, started.elapsed().as_secs_f64())
        };
        let (seen, places, took) = play();
        // 9.25 and 19 thirtieths of a second
        assert!((0.93..1.25).contains(&took), "0.94 seconds took {took:.2}");
        assert_eq!((seen.last(), w.player.place()), (Some(&13), 75_000));
        assert!(seen.windows(2).all(|p| p[0] < p[1]), "{seen:?}");
        // where it stands goes on at that pace, and never back
        assert!(places.windows(2).all(|p| p[0].1 <= p[1].1));
        for (after, at) in places {
            let should = if after < 0.308 { after * 4.0 * 30_000.0 } else { 37_000.0 + (after - 0.308) * 2.0 * 30_000.0 };
            assert!((at as f64 - should.min(75_000.0)).abs() < 9000.0, "after {after:.3} s playing stood at {at}, not at {should:.0}");
        }
        // as it was recorded again, it takes its own time
        w.player.keep(&[(36_000, 75_000)], &[]);
        let (seen, _, took) = play();
        assert!((1.28..1.6).contains(&took), "1.3 seconds took {took:.2}");
        assert_eq!((seen.first(), seen.last()), (Some(&7), Some(&13)));
        // the pace changed while it plays: on from where it stands
        w.player.keep(&[], &[]);
        w.player.go_to(3000);
        w.settles_on(3);
        w.player.play();
        std::thread::sleep(Duration::from_millis(300));
        let at = w.player.place();
        w.player.keep(&[], &[((0, 75_000), 400)]);
        assert!(w.player.place().abs_diff(at) < 2000 && (11_000..14_500).contains(&at), "stood at {at}");
        let started = Instant::now();
        while !w.player.ended() {
            assert!(started.elapsed() < Duration::from_secs(5));
            let _ = w.woken.recv_timeout(Duration::from_millis(5));
        }
        // sixty-three thirtieths of a second, four times as fast
        assert!((0.48..0.8).contains(&started.elapsed().as_secs_f64()), "0.52 seconds took {:.2}", started.elapsed().as_secs_f64());
    }

    #[test]
    #[ignore]
    fn playing_passes_over_what_is_cut_out() {
        let w = open("parts", 320, 240);
        w.settles_on(0);
        // seventeen thirtieths of the second for which the fourth picture stays, twenty of
        // the one for which the ninth does, and the last four pictures
        let parts = [(3000, 20_000), (40_000, 60_000), (68_000, 72_000)];
        w.player.keep(&parts, &[]);
        let play = || {
            let started = Instant::now();
            w.player.play();
            let mut seen = Vec::new();
            while !w.player.ended() {
                // where the recording stands is never where nothing is kept
                let at = w.player.place();
                assert!(parts.iter().any(|p| p.0 <= at && at <= p.1), "playing stood at {at}");
                match w.player.take_frame() {
                    Some(f) => seen.push(f.index),
                    None => {
                        let _ = w.woken.recv_timeout(Duration::from_millis(5));
                    }
                }
                assert!(started.elapsed() < Duration::from_secs(5), "playing does not end: {seen:?}");
            }
            seen.extend(w.player.take_frame().map(|f| f.index));
            (seen, started.elapsed().as_secs_f64())
        };
        let (seen, took) = play();
        assert_eq!(seen, [3, 8, 10, 11, 12, 13]);
        assert_eq!((w.player.place(), w.player.playing()), (72_000, false));
        // forty-one thirtieths of a second, and the two ways over what is cut out
        assert!((1.36..1.7).contains(&took), "1.37 seconds took {took:.2}");
        // once more from the start of the first part; and from where nothing is kept, on
        // from the part that comes next
        assert_eq!(play().0, [3, 8, 10, 11, 12, 13]);
        w.player.go_to(30_000);
        w.settles_on(3);
        let (seen, took) = play();
        assert_eq!(seen, [8, 10, 11, 12, 13]);
        assert!((0.8..1.1).contains(&took), "0.8 seconds took {took:.2}");
        // a part taken out while it plays: playing goes on with the next one
        w.player.go_to(41_000);
        w.settles_on(8);
        w.player.play();
        std::thread::sleep(Duration::from_millis(100));
        w.player.keep(&[(3000, 20_000), (68_000, 72_000)], &[]);
        let started = Instant::now();
        while !w.player.ended() {
            let at = w.player.place();
            assert!(at >= 68_000 || started.elapsed() < Duration::from_millis(60), "playing stood at {at}");
            assert!(started.elapsed() < Duration::from_secs(5));
            let _ = w.woken.recv_timeout(Duration::from_millis(5));
        }
        assert!((0.1..0.4).contains(&started.elapsed().as_secs_f64()));
        assert_eq!(w.player.place(), 72_000);
    }

    #[test]
    #[ignore]
    fn a_large_recording_is_painted_no_larger_than_it_is_seen() {
        let w = open("view", 1280, 720);
        w.player.set_view(600, 340);
        let first = w.next(5.0).unwrap();
        // the first picture may have been painted before the size was known
        let size = if first.size == [1280, 720] { w.next(5.0).unwrap().size } else { first.size };
        assert_eq!(size, [640, 360]);
        // a long way: the picture before the last key picture
        w.player.seek(1500);
        assert_eq!(w.next(5.0).map(|f| (f.index, f.size)), Some((8, [640, 360])));
        w.player.seek(1300);
        assert!(w.next(0.3).is_none(), "the same picture is not painted twice");
        // the window grows while the recording stands still: the same picture, whole
        w.player.set_view(1000, 600);
        assert_eq!(w.next(5.0).map(|f| (f.index, f.size)), Some((8, [1280, 720])));
        w.player.set_view(1001, 600);
        assert!(w.next(0.3).is_none());
        w.player.set_view(300, 170);
        assert_eq!(w.next(5.0).map(|f| (f.index, f.size)), Some((8, [320, 180])));
    }

    /// Saves picture `SKRINCHIK_TEST_PICTURE` of the recording `SKRINCHIK_TEST_MOVIE` as the
    /// PNG file `SKRINCHIK_TEST_OUT`, to be set against what another program decodes.
    #[test]
    #[ignore]
    fn saves_a_picture_of_a_file() {
        // not asked for: the other tests that need the library are run without it
        let Ok(movie) = std::env::var("SKRINCHIK_TEST_MOVIE") else { return };
        let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
        let n: usize = var("SKRINCHIK_TEST_PICTURE").parse().unwrap();
        let (tx, woken) = mpsc::channel();
        let player = Player::open(Path::new(&movie), move || {
            let _ = tx.send(());
        }).unwrap();
        player.seek(player.movie.millis(player.movie.pictures[n].time) + 1);
        let frame = loop {
            woken.recv_timeout(Duration::from_secs(20)).expect("a picture");
            if let Some(f) = player.take_frame().filter(|f| f.index == n) {
                break f;
            }
        };
        let rgba: Vec<u8> = frame.pixels.iter().flat_map(|c| c.to_array()).collect();
        image::RgbaImage::from_raw(frame.size[0] as u32, frame.size[1] as u32, rgba).unwrap().save(var("SKRINCHIK_TEST_OUT")).unwrap();
    }

    /// A picture of `w` by `h` that changes all over from one `n` to the next: stripes that
    /// move, with noise over the upper half.
    fn moving(w: usize, h: usize, n: usize) -> Vec<u8> {
        let mut data = vec![0u8; w * h * 4];
        let mut seed = (n as u32).wrapping_mul(2654435761).wrapping_add(1);
        for y in 0..h {
            for x in 0..w {
                let px = if y < h / 2 {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    [(seed >> 24) as u8, (seed >> 16) as u8, (seed >> 8) as u8, 255]
                } else if (x + n * 8) / 64 % 2 == 0 {
                    [0xd6, 0x6f, 0x2b, 255]
                } else {
                    [(y * 255 / h) as u8, 0xd3, 0xf6, 255]
                };
                data[(y * w + x) * 4..][..4].copy_from_slice(&px);
            }
        }
        data
    }

    /// Recordings whose pictures take longer to decode than they are shown for: the worst a
    /// screen can give, at the sizes of an HD and a 4K screen.
    #[test]
    #[ignore]
    fn a_recording_too_heavy_for_the_computer_plays_slower_but_plays() {
        const PICTURES: usize = 45;
        for (w, h) in [(1920, 1080), (3840, 2160)] {
            let path = temp(&format!("heavy-{w}"));
            let mut enc = Encoder::new(w, h, 30.0).unwrap();
            let (mut yuv, mut writer) = (Yuv::default(), None);
            for n in 0..PICTURES {
                convert(&moving(w, h, n), w, h, w * 4, true, (w, h, 1), &mut yuv);
                let p = enc.encode(&yuv, n as u64 * 1000 / 30, n % 30 == 0).unwrap().expect("a picture");
                let writer = writer.get_or_insert_with(|| {
                    let (sps, pps) = enc.parameter_sets().unwrap();
                    Writer::create(&path, Track { width: w as u32, height: h as u32, timescale: 30000, sps: sps.to_vec(), pps: pps.to_vec(), created: 0, sound: None }).unwrap()
                });
                writer.push(&p.data, n as u64 * 1000, p.key).unwrap();
            }
            writer.unwrap().finish(PICTURES as u64 * 1000).unwrap();
            let (tx, woken) = mpsc::channel();
            let player = Player::open(&path, move || {
                let _ = tx.send(());
            })
            .unwrap();
            let _ = std::fs::remove_dir_all(path.parent().unwrap());
            woken.recv_timeout(Duration::from_secs(10)).expect("the first picture");
            assert_eq!(player.take_frame().map(|f| f.index), Some(0));

            let started = Instant::now();
            player.play();
            let (mut shown, mut last, mut longest) = (Vec::new(), Instant::now(), Duration::ZERO);
            while !player.ended() {
                match player.take_frame() {
                    Some(f) => {
                        assert!(shown.last().is_none_or(|l| f.index > *l), "picture {} after {shown:?}", f.index);
                        shown.push(f.index);
                        longest = longest.max(last.elapsed());
                        last = Instant::now();
                    }
                    None => woken.recv_timeout(Duration::from_secs(10)).expect("playing goes on"),
                }
            }
            let took = started.elapsed().as_secs_f64();
            println!("{w}x{h}: a second and a half played in {took:.2} s, {} of {PICTURES} pictures shown, the longest wait {} ms", shown.len(), longest.as_millis());
            // never faster than the recording, the last picture is reached, and the screen
            // never stands for long
            assert!(took >= 1.45, "{took:.2}");
            assert!(shown.len() >= 5 && longest < Duration::from_millis(700), "{shown:?}, {longest:?}");
            assert_eq!(player.position(), 1500);

            // stopping and closing in the middle of it do not wait for more than a picture
            player.play();
            std::thread::sleep(Duration::from_millis(400));
            let t = Instant::now();
            player.pause();
            assert!(t.elapsed() < Duration::from_millis(50));
            std::thread::sleep(Duration::from_millis(400));
            while player.take_frame().is_some() {}
            std::thread::sleep(Duration::from_millis(300));
            assert!(player.take_frame().is_none(), "a picture came after playing was stopped");
            player.seek(1400);
            player.play();
            std::thread::sleep(Duration::from_millis(100));
            let t = Instant::now();
            drop(player);
            assert!(t.elapsed() < Duration::from_millis(600), "closing took {:?}", t.elapsed());
        }
    }
}
