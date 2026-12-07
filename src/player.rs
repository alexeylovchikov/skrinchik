//! Playing a recording: a thread of its own reads the pictures from the file, decodes them
//! and paints the one that is due, and the window only takes what is ready.
//!
//! The clock on the wall says which picture is due. Every picture has to be decoded, because
//! each one builds on the one before it, but one that comes too late is not painted. Going
//! to another place in the recording means decoding from the key picture before it; a newer
//! wish to go somewhere takes the place of an older one between two pictures, so dragging
//! along the time line never queues up work.

use crate::codec::{self, Decoder, Planes};
use crate::cuts::{Paced, Part, rate_at};
use crate::movie::{Movie, Unreadable};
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

/// A recording that is open for playing. Dropping it ends the thread.
pub struct Player {
    movie: Arc<Movie>,
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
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
    /// Opens a recording and shows its first picture. `wake` is called from the thread
    /// whenever there is something new for the window: a picture, the end, a failure.
    pub fn open(path: &Path, wake: impl Fn() + Send + 'static) -> Result<Player, Unopened> {
        let (movie, file) = Movie::open(path).map_err(Unopened::Unreadable)?;
        if !codec::installed() {
            return Err(Unopened::NoCodec);
        }
        let decoder = Decoder::new(&movie.track.sps, &movie.track.pps).map_err(Unopened::Failed)?;
        let movie = Arc::new(movie);
        let shared = Arc::new(Shared { state: Mutex::new(State { seek: Some(0), view: (usize::MAX, usize::MAX), ..State::default() }), changed: Condvar::new() });
        let (m, s) = (movie.clone(), shared.clone());
        let thread = std::thread::Builder::new().name("player".into()).spawn(move || run(&m, file, decoder, &s, &wake)).map_err(|e| Unopened::Failed(e.to_string()))?;
        Ok(Player { movie, shared, thread: Some(thread) })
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
        match s.clock {
            // playing does not leave the stretch it is in before the thread takes it on
            Some((since, from)) => {
                let (stop, rate) = leg(&s.parts, &s.pace, from, self.movie.length()).unwrap_or((self.movie.length(), 100));
                (from + (since.elapsed().as_secs_f64() * self.movie.track.timescale as f64 * rate as f64 / 100.0) as u64).min(stop)
            }
            None => s.at,
        }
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
        // the thread looks at this between two pictures: one picture at most is waited for
        if let Some(t) = self.thread.take() {
            let _ = t.join();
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
                let at = s.at;
                let (since, from) = *s.clock.get_or_insert((now, at));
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
        let track = Track { width: 64, height: 48, timescale: 30000, sps: vec![1], pps: vec![1], created: 0 };
        let pictures = times.iter().map(|&(time, key)| crate::movie::Picture { at: 0, size: 0, time, duration: 1000, key }).collect();
        Movie { track, pictures, spots: None }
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
                let mut writer = Writer::create(path, Track { width: w as u32, height: h as u32, timescale: 30000, sps: sps.to_vec(), pps: pps.to_vec(), created: 0 }).unwrap();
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
                    Writer::create(&path, Track { width: w as u32, height: h as u32, timescale: 30000, sps: sps.to_vec(), pps: pps.to_vec(), created: 0 }).unwrap()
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
