//! Cutting the start and the end off a recording, into a new file.
//!
//! The pictures that are kept are copied as they are, which loses nothing and takes no time.
//! Only a start that does not fall on a key picture needs more: the pictures from there to
//! the next key picture cannot be decoded without the ones before them that are cut away, so
//! they are decoded and encoded anew, starting with a key picture of their own, and the copy
//! goes on from the next key picture. That is about two seconds of video at most (a little
//! more where the screen stood still). It works because
//! the encoder, given the same settings, describes its stream in the same words (the two
//! parameter sets); should they differ, as for a recording from another version of the
//! library, the whole of what is kept is encoded anew instead.
//!
//! Parts can be cut out of the middle as well: what is kept is then several parts, written
//! one after the other, each of them started in the way just told.
//!
//! The sound of a recording goes with its pictures: the packets of what is kept are copied
//! as they are, a part after a part, so the sound stays beside the pictures it was recorded
//! with to a fiftieth of a second. A stretch that is played at another pace than it was
//! recorded at has its sound made anew to last as long, without its tone going up or down
//! (see [`crate::stretch`]), and packed again.

use crate::codec::{Decoder, Encoder, Yuv};
use crate::cuts::{Followed, Paced, Part, merged, paced, rate_at};
use crate::follow::{Scene, Trail, View};
use crate::movie::{Movie, Packet, Unreadable};
use crate::mp4::{SOUND_RATE, Summary, Track, Writer};
use crate::overlay::Layer;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// How far a cut has come, and the wish to call it off.
#[derive(Default)]
pub struct Job {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub cancel: AtomicBool,
}

/// What was done to make the new file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum How {
    /// Every picture is a copy.
    Copied,
    /// The first pictures, up to a key picture, were encoded anew; the rest is a copy.
    Joined,
    /// Every picture was encoded anew.
    Encoded,
}

#[derive(Debug)]
pub enum Failed {
    Cancelled,
    Other(String),
}

impl From<String> for Failed {
    fn from(e: String) -> Self {
        Failed::Other(e)
    }
}

impl From<std::io::Error> for Failed {
    fn from(e: std::io::Error) -> Self {
        Failed::Other(e.to_string())
    }
}

/// The file a cut is written to before it has the name it is to have: a cut that is called
/// off or stopped half-way leaves nothing that looks like a finished recording. Each cut has
/// a file of its own, so one that is still being called off is not in the way of the next.
fn unfinished(to: &Path) -> PathBuf {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    to.with_extension(format!("mp4.{}-{}.tmp", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)))
}

/// Writes the `parts` of the recording `from` (each from a time up to another, in units of
/// its track), one after the other, to the new file `to`. The picture on the screen at the
/// start of a part is its first one in the new recording, and the one on the screen just
/// before its end the last. Parts that touch or overlap are one part, and their order does
/// not matter.
///
/// Each of the `notes` is a drawing that lies on the recording from a time up to another, in
/// the times of the old recording: the pictures shown in that time are written with it.
#[cfg(test)]
pub fn trim(from: &Path, to: &Path, parts: &[Part], notes: &[(Part, Layer)], job: &Job) -> Result<(Summary, How), Failed> {
    trim_as(from, to, parts, notes, job, Way::Join, &Change::default())
}

/// The same, with what is kept changed on its way (see `Change`). Where the pictures
/// themselves are changed, cut to a frame or made smaller, every one of them is encoded anew;
/// another pace only gives them other times, and what is made of the pointer changes only
/// the pictures of the parts it is made in.
pub fn trim_to(from: &Path, to: &Path, parts: &[Part], notes: &[(Part, Layer)], change: &Change, job: &Job) -> Result<(Summary, How), Failed> {
    let way = if change.crop.is_some() || change.size.is_some() { Way::Encode } else { Way::Join };
    trim_as(from, to, parts, notes, job, way, change)
}

/// What is changed in the pictures that are kept, and in their times.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    /// The frame that is kept of every picture: its left and top edge, how wide and how
    /// high it is, all even (the colour of a picture is stored for two pixels by two).
    pub crop: Option<[usize; 4]>,
    /// How large the pictures are made, after they are cut to the frame (both sides even).
    pub size: Option<[usize; 2]>,
    /// The stretches of the old recording that are played at another pace than they were
    /// recorded at: what is drawn over them goes at their pace too.
    pub pace: Vec<Paced>,
    /// The parts of the old recording in which something is made of the mouse pointer: a
    /// light shone on it, the picture shown larger around it. A recording that does not say
    /// where its pointer is stays as it is.
    pub follow: Vec<Followed>,
    /// The stretches of the old recording whose sound is muted: it fades out before each and
    /// in after it, and the pictures stay.
    pub quiet: Vec<Part>,
    /// The voices said anew over stretches of the old recording, heard there in the place
    /// of its own sound (those stretches are among `quiet`).
    pub voices: Vec<crate::player::Dubbed>,
    /// The new recording has no sound at all.
    pub silent: bool,
}

impl Change {
    /// The frame, if it is one a picture `width` by `height` has: even, not empty, inside it.
    pub fn frame(&self, width: usize, height: usize) -> Result<Option<[usize; 4]>, Failed> {
        match self.crop {
            Some([x, y, w, h]) if [x, y, w, h].iter().any(|v| v % 2 != 0) || w < 2 || h < 2 || x + w > width || y + h > height => Err(Failed::Other("the frame is not one the pictures have".into())),
            // the whole picture is no frame
            Some(frame) if frame == [0, 0, width, height] => Ok(None),
            frame => Ok(frame),
        }
    }
}

/// How the pictures of the new recording are to be made.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// Copied wherever a copy can be shown.
    Join,
    /// The same, but the encoder is taken to describe its stream in other words than the
    /// recording does, whatever it says: what is done then can be tested with this.
    Distrust,
    /// Every picture encoded anew.
    Encode,
}

/// Why writing stopped.
enum Stopped {
    Failed(Failed),
    /// The encoder describes its stream in other words than the recording does, so pictures
    /// of the two cannot follow each other: all of it has to be encoded anew.
    Differs,
}

impl<E: Into<Failed>> From<E> for Stopped {
    fn from(e: E) -> Self {
        Stopped::Failed(e.into())
    }
}

fn trim_as(from: &Path, to: &Path, parts: &[Part], notes: &[(Part, Layer)], job: &Job, way: Way, change: &Change) -> Result<(Summary, How), Failed> {
    let tmp = unfinished(to);
    let clear = || {
        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::remove_file(tmp.with_extension("mp4.part"));
    };
    let mut done = cut(from, &tmp, parts, notes, job, way, change);
    if matches!(done, Err(Stopped::Differs)) {
        // from the beginning once more: copies may be written already
        clear();
        job.done.store(0, Ordering::Relaxed);
        done = cut(from, &tmp, parts, notes, job, Way::Encode, change);
    }
    let done = done.map_err(|e| match e {
        Stopped::Failed(e) => e,
        Stopped::Differs => Failed::Other("the encoder does not keep to its own words".into()),
    });
    let done = done.and_then(|done| {
        // called off while the file was being finished, which is not stopped half-way
        if job.cancel.load(Ordering::Relaxed) {
            return Err(Failed::Cancelled);
        }
        std::fs::rename(&tmp, to).map(|()| done).map_err(Failed::from)
    });
    if done.is_err() {
        clear();
    }
    done
}

/// The pictures of the new recording that one picture of the old makes, shown from `from` up
/// to `to` (in the times of the old recording): one, or, where a note starts or ends while it
/// is on the screen, one for each stretch. Each with the time it starts at and the note that
/// lies on it.
pub(crate) fn stretches(from: u64, to: u64, notes: &[(Part, Layer)]) -> Vec<(u64, Option<usize>)> {
    let mut starts = vec![from];
    for ((start, end), _) in notes {
        starts.extend([*start, *end].into_iter().filter(|t| from < *t && *t < to));
    }
    starts.sort_unstable();
    starts.dedup();
    let mut out: Vec<(u64, Option<usize>)> = Vec::new();
    for t in starts {
        let note = notes.iter().position(|((start, end), _)| *start <= t && t < *end);
        // the end of a note where the next one starts at once changes the drawing; any
        // other time that changes nothing makes no picture
        if out.last().is_none_or(|last| last.1 != note) {
            out.push((t, note));
        }
    }
    out
}

/// What one picture of the old recording makes in the new one: shown from a time on (in the
/// times of the old recording), with a note lying on it or none, and with what is made of
/// the pointer then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Makes {
    pub at: u64,
    pub note: Option<usize>,
    pub view: View,
}

impl Makes {
    /// Something is drawn on the picture or changed in it: it cannot be a copy.
    pub fn drawn(&self) -> bool {
        self.note.is_some() || !self.view.plain()
    }
}

/// The pictures of the new recording that one picture of the old makes, shown from `from` up
/// to `to`: one for each stretch between two notes coming or going (see `stretches`), and
/// within that one for each step in which what is made of the pointer changes it under the
/// eye. A step is a thirtieth of a second of the new recording, at the pace of the old.
pub(crate) fn makes(from: u64, to: u64, notes: &[(Part, Layer)], scene: Option<&Scene>, pace: &[Paced], scale: u64) -> Vec<Makes> {
    let plain = stretches(from, to, notes);
    let Some(scene) = scene else {
        return plain.into_iter().map(|(at, note)| Makes { at, note, view: View::default() }).collect();
    };
    let step = (scale * rate_at(pace, from) as u64 / 3000).max(1);
    let mut out = Vec::new();
    for (n, &(at, note)) in plain.iter().enumerate() {
        let until = plain.get(n + 1).map_or(to, |next| next.0);
        out.extend(scene.steps(at, until, step).into_iter().map(|(at, view)| Makes { at, note, view }));
    }
    out
}

/// How many packets the encoder of sound made anew is given before it, and how many packets
/// after it are made anew as well. The decoder goes by what it was given before, so a stream
/// of packets is not simply followed by another: the encoder starts with the sound just
/// before what it makes, and the copied packets come back only once it has gone on with the
/// sound as it was recorded for a while.
const PRIME: usize = 4;

/// The sound of a stretch at another pace, made anew while it is carried over, and a little
/// of what follows it.
struct Remade<'a> {
    /// Up to where, in the times of the old recording, it has been carried over.
    at: u64,
    /// How fast the sound is made: 100 for the packets after a stretch.
    rate: u32,
    sound: crate::player::Sound<'a>,
    /// None while the sound is made as it was recorded.
    stretch: Option<crate::stretch::Stretch>,
    encoder: crate::sound::Encoder,
    /// Where the part ends, in samples of the sound: what is cut out after it is not heard in it.
    stop: u64,
    /// Up to where in the new recording the sound after a stretch is made anew, in samples.
    until: u64,
    /// It is made anew to its end, also at the pace it was recorded at: a muted stretch.
    whole: bool,
    /// A new part began: the sound goes on from another place in the old recording.
    moved: bool,
}

/// The sound of the old recording on its way into the new one.
struct Heard<'a> {
    movie: &'a Movie,
    packets: &'a [Packet],
    file: std::fs::File,
    /// The packet that is looked at next.
    next: usize,
    /// Up to where, in the times of the old recording, the sound of the part being written
    /// has been carried over.
    at: u64,
    /// Units of the pictures' track a second.
    scale: u64,
    /// A packet of silence, once one was needed.
    quiet: Vec<u8>,
    data: Vec<u8>,
    /// Where the part being written ends, in the times of the old recording.
    end: u64,
    /// The sound that is being made anew.
    remade: Option<Remade<'a>>,
    /// Up to where in the new recording the sound of this part was made anew, in samples:
    /// no packet is copied in there.
    made: u64,
    /// The stretches whose sound is muted, in the times of the old recording, each with
    /// a little more on both sides: their sound is made anew, to fade out and in.
    muted: Vec<Part>,
    /// The same stretches as they are, as the sound that is made anew counts its samples.
    hush: Vec<(u64, u64)>,
    /// The voices said anew, as the sound that is made anew counts its samples.
    voices: Vec<crate::player::Voice>,
}

impl<'a> Heard<'a> {
    /// The sound of `movie`, if it has any; `file` is the recording, to read the packets from.
    /// `quiet` are the stretches whose sound is muted.
    fn of(movie: &'a Movie, file: &std::fs::File, quiet: &[Part], voices: &[crate::player::Dubbed]) -> Result<Option<Heard<'a>>, Failed> {
        if movie.track.sound.is_none() {
            return Ok(None);
        }
        let scale = movie.track.timescale.max(1) as u64;
        // the fade, and a packet more: a copied packet ends before the fade begins
        let margin = ((crate::player::FADE + crate::sound::FRAME as u64) * scale).div_ceil(SOUND_RATE as u64);
        let muted = merged(&quiet.iter().map(|&(a, b)| (a.saturating_sub(margin), b.saturating_add(margin))).collect::<Vec<_>>(), movie.length());
        // the times of the packets count from the first sample the encoder put out
        let pre_skip = movie.track.sound.map_or(0, |s| s.pre_skip as u64);
        let sample = |units: u64| (units * SOUND_RATE as u64 / scale).saturating_sub(pre_skip);
        let hush = quiet.iter().map(|&(a, b)| (sample(a), sample(b))).collect();
        let voices = voices.iter().map(|d| (sample(d.span.0), sample(d.span.1), sample(d.at), d.pcm.clone())).collect();
        Ok(Some(Heard { movie, packets: &movie.sound, file: file.try_clone()?, next: 0, at: 0, scale, quiet: Vec::new(), data: Vec::new(), end: 0, remade: None, made: 0, muted, hush, voices }))
    }

    /// A time of the pictures' track in samples of the sound.
    fn samples(&self, units: u64) -> u64 {
        units * SOUND_RATE as u64 / self.scale
    }

    /// A part from `start` to `end` begins: its sound is carried over from there.
    fn part(&mut self, start: u64, end: u64) {
        let from = self.samples(start);
        // a packet belongs where its middle is
        self.next = self.packets.partition_point(|p| p.time + p.duration as u64 / 2 < from);
        (self.at, self.end, self.made) = (start, end, 0);
        // sound made anew goes on into the next part with the same encoder, as at a change of
        // pace: a decoder that heard one stream cannot simply be given another, and least of
        // all right after a silence
        if let Some(r) = &mut self.remade {
            (r.at, r.moved) = (start, true);
        }
    }

    /// Makes the sound that goes on from `self.at` at `rate` anew, up to the time `end` of the
    /// new recording, in samples; `stop` is where the part ends, and `here`
    /// where `self.at` is in the new recording, in samples. At the pace it was recorded at,
    /// only the few packets after a stretch made anew are.
    /// `whole` makes it anew up to `end` also at the pace it was recorded at: a muted stretch.
    fn remake(&mut self, w: &mut Writer, rate: u32, whole: bool, stop: u64, here: u64, end: u64) -> Result<(), Failed> {
        use crate::sound::{CHANNELS, FRAME};
        // the times of the packets count from the first sample the encoder put out
        let pre_skip = self.movie.track.sound.map_or(0, |s| s.pre_skip as u64);
        let (from, stop) = (self.samples(self.at).saturating_sub(pre_skip), self.samples(stop).saturating_sub(pre_skip));
        let goes_on = self.remade.take().filter(|r| r.at == self.at);
        let mut r = match goes_on {
            Some(mut r) if r.rate == rate && !r.moved => {
                // after a muted stretch the copied packets come back once enough is made anew
                if r.whole && !whole {
                    r.until = w.sound_samples() + (PRIME * FRAME) as u64;
                }
                r.whole = whole;
                r
            }
            // another pace right after, or another part: the same encoder goes on with it
            Some(mut r) => {
                // what the encoder is given next is put out a little later: it is the sound
                // for that place in the new recording, which may be a little before or after
                // `here`
                let next = (w.sound_samples() + r.encoder.pre_skip() as u64) as i64 - here as i64;
                r.sound.go((from as i64 + next * rate as i64 / 100).max(0) as u64);
                (r.rate, r.stop) = (rate, stop);
                r.stretch = (rate != 100).then(|| crate::stretch::Stretch::new(rate));
                r.until = w.sound_samples() + (PRIME * FRAME) as u64;
                (r.whole, r.moved) = (whole, false);
                r
            }
            None if rate == 100 && !whole => return Ok(()),
            None => {
                // the copied packets end where they end, a little before or after `here`:
                // the sound made anew goes on from what was heard there
                let from = (from as i64 + w.sound_samples() as i64 - here as i64).max(0) as u64;
                let mut sound = crate::player::Sound::new(self.movie, self.file.try_clone()?);
                sound.hush(self.hush.clone());
                sound.dub(self.voices.clone());
                let stretch = (rate != 100).then(|| crate::stretch::Stretch::new(rate));
                let mut r = Remade { at: self.at, rate, sound, stretch, encoder: crate::sound::Encoder::new()?, stop, until: 0, whole, moved: false };
                // the encoder puts out what it is given a little late: what it puts out
                // after the sound before the stretch is on time
                let lead = (PRIME * FRAME).saturating_sub(r.encoder.pre_skip() as usize);
                let back = from.min(lead as u64);
                r.sound.go(from - back);
                let mut first = vec![0.0; (lead - back as usize) * CHANNELS];
                first.extend(r.sound.take(back as usize, from));
                match &mut r {
                    Remade { sound, stretch: Some(stretch), .. } => first.extend(stretch.take(PRIME * FRAME - lead, |n| sound.take(n, stop))),
                    Remade { sound, .. } => first.extend(sound.take(PRIME * FRAME - lead, stop)),
                }
                for packet in first.chunks_exact(FRAME * CHANNELS) {
                    r.encoder.encode(packet)?;
                }
                r
            }
        };
        let limit = if r.stretch.is_some() || r.whole { end } else { end.min(r.until) };
        let Remade { sound, stretch, encoder, stop, .. } = &mut r;
        while w.sound_samples() + FRAME as u64 <= limit {
            let pcm = match stretch {
                Some(stretch) => stretch.take(FRAME, |n| sound.take(n, *stop)),
                None => sound.take(FRAME, *stop),
            };
            w.push_sound(encoder.encode(&pcm)?, FRAME as u32);
        }
        self.made = w.sound_samples();
        // after a stretch, the copied packets come back once enough is made anew
        if r.stretch.is_some() || r.whole || w.sound_samples() + (FRAME as u64) <= r.until {
            self.remade = Some(r);
        }
        Ok(())
    }

    /// Carries the sound of the part that starts at `start` over to `w`, up to the time
    /// `until` of the old recording; `written` is how long the parts before it take in the
    /// new one. The sound never runs more than a packet ahead of this time or behind it:
    /// what is missing is silence, and a packet too many is left out.
    fn carry(&mut self, w: &mut Writer, pace: &[Paced], written: u64, start: u64, until: u64) -> Result<(), Failed> {
        while self.at < until {
            let rate = rate_at(pace, self.at);
            // as far as the pace stays the same
            // and as far as the sound stays muted, or heard
            let edges = self.muted.iter().flat_map(|&(a, b)| [a, b]);
            let turn = pace.iter().flat_map(|&((a, b), _)| [a, b]).chain(edges).filter(|t| *t > self.at).min().map_or(self.end, |t| t.min(self.end));
            let muted = self.muted.iter().any(|&(a, b)| a <= self.at && self.at < b);
            let to = turn.min(until);
            let (from_sample, to_sample) = (self.samples(self.at), self.samples(to));
            // where this stretch begins and ends in the new recording
            let here = self.samples(written + paced(pace, start, self.at));
            let end = self.samples(written + paced(pace, start, to));
            if rate != 100 || muted || self.remade.is_some() {
                self.remake(w, rate, muted, self.end, here, end)?;
            }
            while let Some(p) = self.packets.get(self.next).filter(|p| p.time + p.duration as u64 / 2 < to_sample) {
                let middle = p.time + p.duration as u64 / 2;
                let copied = rate == 100 && !muted && self.remade.is_none() && middle >= from_sample && here + (middle - from_sample) >= self.made;
                if copied && w.sound_samples() < end {
                    self.data.resize(p.size as usize, 0);
                    self.file.seek(SeekFrom::Start(p.at))?;
                    self.file.read_exact(&mut self.data)?;
                    w.push_sound(&self.data, p.duration);
                }
                self.next += 1;
            }
            while w.sound_samples() + crate::sound::FRAME as u64 <= end {
                if self.quiet.is_empty() {
                    self.quiet = crate::sound::Encoder::new()?.encode(&[0.0; crate::sound::FRAME * crate::sound::CHANNELS])?.to_vec();
                }
                w.push_sound(&self.quiet, crate::sound::FRAME as u32);
            }
            if let Some(r) = &mut self.remade {
                r.at = to;
            }
            self.at = to;
        }
        Ok(())
    }
}

fn cut(from: &Path, to: &Path, parts: &[Part], notes: &[(Part, Layer)], job: &Job, way: Way, change: &Change) -> Result<(Summary, How), Stopped> {
    let (movie, mut file) = Movie::open(from).map_err(|e| match e {
        Unreadable::Io(e) => Failed::Other(e.to_string()),
        Unreadable::Foreign(what) => Failed::Other(what.into()),
        Unreadable::Empty => Failed::Other("the recording holds no pictures".into()),
    })?;
    let pictures = &movie.pictures;
    let (frame, size) = (change.frame(movie.track.width as usize, movie.track.height as usize)?, change.size);
    // when something of a part that starts at `start` is shown in the new recording, `at`
    // being its time in the old one and `written` how long the parts before it take: counted
    // from the start of the part at the pace of each stretch of it
    let then = |written: u64, start: u64, at: u64| written + paced(&change.pace, start, at);
    // each part with its first and its last picture
    let kept: Vec<(u64, u64, usize, usize)> = merged(parts, movie.length()).into_iter().map(|(start, end)| (start, end, movie.at_time(start), movie.at_time(end - 1))).collect();
    if kept.is_empty() {
        return Err(Failed::Other("nothing is left of the recording".into()).into());
    }
    // what is made of the pointer, if the recording says where it is
    let trail = if change.follow.is_empty() { None } else { Trail::of(&movie) };
    let scale = movie.track.timescale as u64;
    let scene = trail.as_ref().map(|t| Scene::new(t, &change.follow, frame, [movie.track.width as usize, movie.track.height as usize], scale));
    let light = scene.as_ref().and_then(|s| s.light());
    // what picture `i` makes in the part from `start` to `end`
    let shown = |i: usize, start: u64, end: u64| makes(pictures[i].time.max(start), pictures.get(i + 1).map_or(movie.length(), |p| p.time).min(end), notes, scene.as_ref(), &change.pace, scale);
    job.total.store(kept.iter().map(|&(start, end, first, last)| (first..=last).map(|i| shown(i, start, end).len() as u64).sum::<u64>()).sum(), Ordering::Relaxed);
    let created = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    // a recording made without sound has no track for it
    let track = Track { sound: if change.silent { None } else { movie.track.sound }, ..movie.track.clone() };
    let mut heard = if change.silent { None } else { Heard::of(&movie, &file, &change.quiet, &change.voices)? };
    let mut data = Vec::new();
    let mut read = |i: usize, data: &mut Vec<u8>| -> Result<(), Failed> {
        if job.cancel.load(Ordering::Relaxed) {
            return Err(Failed::Cancelled);
        }
        data.resize(pictures[i].size as usize, 0);
        file.seek(SeekFrom::Start(pictures[i].at))?;
        Ok(file.read_exact(data)?)
    };

    let join = way != Way::Encode;
    let (mut writer, mut decoder, mut encoder, mut yuv, mut framed, mut small, mut spare) = (None, None, None, Yuv::default(), Yuv::default(), Yuv::default(), Yuv::default());
    let (mut how, mut compared) = (How::Copied, false);
    // the picture the decoder was given last: the next one in line can follow it at once
    let mut decoded: Option<usize> = None;
    // how long the parts written so far are: where the next one starts in the new recording
    let mut written = 0;
    for (start, end, first, last) in kept {
        // a picture is copied only after a key picture or the copy of the picture before it;
        // the others cannot be decoded from what the new recording holds before them
        let mut encoding = false;
        // a picture encoded anew after a copy has to be a key picture: the encoder knows
        // nothing of the copies
        let mut after_copy = true;
        if let Some(h) = &mut heard {
            h.part(start, end);
        }
        for i in first..=last {
            let makes = shown(i, start, end);
            let drawn = makes.len() > 1 || makes[0].drawn();
            if i == first || pictures[i].key {
                encoding = !join || drawn || !pictures[i].key;
            } else if drawn {
                encoding = true;
            }
            if !encoding {
                let w = match &mut writer {
                    Some(w) => w,
                    None => writer.insert(Writer::create(to, Track { created, ..track.clone() })?),
                };
                read(i, &mut data)?;
                // the sound up to this picture goes before it
                if let Some(h) = &mut heard {
                    h.carry(w, &change.pace, written, start, makes[0].at)?;
                }
                w.push(&data, then(written, start, makes[0].at), pictures[i].key)?;
                job.done.fetch_add(1, Ordering::Relaxed);
                after_copy = true;
                continue;
            }
            how = if join { How::Joined } else { How::Encoded };
            let dec = match &mut decoder {
                Some(d) => d,
                None => decoder.insert(Decoder::new(&movie.track.sps, &movie.track.pps)?),
            };
            // decoded from the key picture before it, unless the decoder has just come by
            let begin = if i > 0 && decoded == Some(i - 1) { i } else { movie.key_before(i) };
            for j in begin..i {
                read(j, &mut data)?;
                dec.decode(&data, pictures[j].key)?.ok_or_else(|| "the decoder gave no picture".to_string())?;
            }
            read(i, &mut data)?;
            decoded = Some(i);
            let picture = dec.decode(&data, pictures[i].key)?.ok_or_else(|| "the decoder gave no picture".to_string())?;
            let planes = picture.planes().ok_or_else(|| "the decoder gave a picture that is not whole".to_string())?;
            if (planes.width as u32, planes.height as u32) != (movie.track.width, movie.track.height) {
                return Err(Failed::Other("the pictures are not of the size the recording says".into()).into());
            }
            for (n, Makes { at, note, view }) in makes.into_iter().enumerate() {
                if job.cancel.load(Ordering::Relaxed) {
                    return Err(Failed::Cancelled.into());
                }
                planes.copy_to(&mut yuv);
                // the pointer is in the picture, and so is the light on it; what is drawn
                // lies over that, in the picture too, and is shown larger with it
                let note = note.map(|n| &notes[n].1);
                match &scene {
                    Some(scene) => scene.apply(&view, &mut yuv, light.as_ref(), note, &mut spare),
                    None => {
                        if let Some(note) = note {
                            note.lay(&mut yuv);
                        }
                    }
                }
                // what is drawn lies where it was drawn: the frame is cut out after it
                let made = match frame {
                    Some(frame) => {
                        crate::export::crop(&yuv, frame, &mut framed);
                        &framed
                    }
                    None => &yuv,
                };
                // a smaller copy has every picture made smaller, with what is drawn on it
                let made = match size.filter(|size| *size != [made.width, made.height]) {
                    Some([w, h]) => {
                        crate::export::shrink(made, w, h, &mut small);
                        &small
                    }
                    None => made,
                };
                let enc = match &mut encoder {
                    Some(e) => e,
                    None => encoder.insert(Encoder::new(made.width, made.height, 30.0)?),
                };
                // a key picture to start the part with, and one where the recording had
                // one, so that going to a place in the new recording is as quick as in the old
                let key = n == 0 && (i == first || pictures[i].key || after_copy);
                let time = then(written, start, at);
                let packet = enc.encode(made, movie.millis(time), key)?.ok_or_else(|| "the encoder left a picture out".to_string())?;
                let (sps, pps) = enc.parameter_sets().ok_or_else(|| "the encoder gave no parameter sets".to_string())?;
                if join && !std::mem::replace(&mut compared, true) && (way == Way::Distrust || sps != movie.track.sps || pps != movie.track.pps) {
                    // copied pictures can come before and after these only if the encoder
                    // describes its stream just as the recording does
                    return Err(Stopped::Differs);
                }
                let w = match &mut writer {
                    Some(w) => w,
                    None => writer.insert(Writer::create(to, Track { sps: sps.to_vec(), pps: pps.to_vec(), created, width: made.width as u32, height: made.height as u32, ..track.clone() })?),
                };
                if let Some(h) = &mut heard {
                    h.carry(w, &change.pace, written, start, at)?;
                }
                w.push(&packet.data, time, packet.key)?;
                job.done.fetch_add(1, Ordering::Relaxed);
                after_copy = false;
            }
        }
        // the sound of the part to its end
        if let (Some(h), Some(w)) = (&mut heard, &mut writer) {
            h.carry(w, &change.pace, written, start, end)?;
        }
        written = then(written, start, end);
    }
    let summary = writer.take().ok_or_else(|| "nothing was written".to_string())?.finish(written)?;
    Ok((summary, how))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::tests::{END, KEY_EVERY, TICKS, grey, record, record_with};

    /// One part of a recording, from `start` to `end`.
    fn trim_one(from: &Path, to: &Path, start: u64, end: u64, job: &Job) -> Result<(Summary, How), Failed> {
        trim(from, to, &[(start, end)], &[], job)
    }

    fn track() -> Track {
        Track { width: 640, height: 360, timescale: 30000, sps: vec![0x67, 66, 0xc0, 31, 1, 2, 3], pps: vec![0x68, 1, 2], created: 1_800_000_000, sound: None }
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("skrinchik-trim-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("recording.mp4")
    }

    fn tidy(path: &Path) {
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Seven pictures at 0, 33, 66, 166, 200, 233 and 266 thousandths of a second, the
    /// first, fourth and seventh key ones, each filled with its number; the recording ends
    /// at 316. Finished, or left as a recording that was cut short (and so without the
    /// seventh picture).
    fn record_plain(path: &Path, finish: bool) {
        let mut w = Writer::create(path, track()).unwrap();
        for (i, (time, key)) in [(0, true), (1000, false), (2000, false), (5000, true), (6000, false), (7000, false), (8000, true)].into_iter().enumerate() {
            w.push(&vec![i as u8 + 1; 100 + i], time, key).unwrap();
        }
        if finish {
            w.finish(9500).unwrap();
        }
    }

    /// The pictures of a file: for each its number (from its bytes), time, duration and key.
    fn listed(path: &Path) -> Vec<(u8, u64, u32, bool)> {
        let (movie, mut file) = Movie::open(path).unwrap();
        movie
            .pictures
            .iter()
            .map(|p| {
                let mut data = vec![0; p.size as usize];
                file.seek(SeekFrom::Start(p.at)).unwrap();
                file.read_exact(&mut data).unwrap();
                assert!(data.iter().all(|b| *b == data[0]) && data.len() == 99 + data[0] as usize);
                (data[0], p.time, p.duration, p.key)
            })
            .collect()
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_cut_that_starts_at_a_key_picture_copies_the_pictures() {
        let from = temp("copy");
        let to = from.with_file_name("cut.mp4");
        record_plain(&from, true);
        // from the fourth picture to the middle of the sixth
        let job = Job::default();
        let (summary, how) = trim_one(&from, &to, 5010, 7500, &job).unwrap();
        assert_eq!(how, How::Copied);
        assert_eq!(listed(&to), [(4, 0, 990, true), (5, 990, 1000, false), (6, 1990, 500, false)]);
        assert_eq!((summary.pictures, summary.millis), (3, 83));
        assert_eq!((job.done.load(Ordering::Relaxed), job.total.load(Ordering::Relaxed)), (3, 3));
        // inside the time of the fourth picture to the end, and past it
        assert_eq!(trim_one(&from, &to, 5400, 999_999, &Job::default()).unwrap().1, How::Copied);
        assert_eq!(listed(&to), [(4, 0, 600, true), (5, 600, 1000, false), (6, 1600, 1000, false), (7, 2600, 1500, true)]);
        // the whole of it: the same pictures at the same times
        trim_one(&from, &to, 0, 9500, &Job::default()).unwrap();
        assert_eq!(listed(&to), listed(&from));
        // from the very time a key picture comes at, to the very time the next picture does
        assert_eq!(trim_one(&from, &to, 5000, 7000, &Job::default()).unwrap().1, How::Copied);
        assert_eq!(listed(&to), [(4, 0, 1000, true), (5, 1000, 1000, false)]);
        // one picture, and that not whole
        trim_one(&from, &to, 8400, 9000, &Job::default()).unwrap();
        assert_eq!(listed(&to), [(7, 0, 600, true)]);
        // parts out of the middle, each starting on a key picture: one after the other
        let (summary, how) = trim(&from, &to, &[(0, 1500), (5000, 6500), (8000, 9000)], &[], &Job::default()).unwrap();
        assert_eq!(how, How::Copied);
        assert_eq!(listed(&to), [(1, 0, 1000, true), (2, 1000, 500, false), (4, 1500, 1000, true), (5, 2500, 500, false), (7, 3000, 1000, true)]);
        assert_eq!((summary.pictures, summary.millis), (5, 133));
        // in any order, with parts that overlap or hold nothing
        trim(&from, &to, &[(8000, 9000), (5000, 6000), (0, 1500), (5500, 6500), (700, 700), (1000, 1200)], &[], &Job::default()).unwrap();
        assert_eq!(listed(&to).len(), 5);
        // parts that touch are one part: nothing is taken out between them
        trim(&from, &to, &[(0, 2500), (2500, 6000), (6000, 9500)], &[], &Job::default()).unwrap();
        assert_eq!(listed(&to), listed(&from));
        // the new file is a finished one, and nothing else is left beside it
        assert_eq!(&std::fs::read(&to).unwrap()[4..12], b"ftypisom");
        assert_eq!(files(to.parent().unwrap()), ["cut.mp4", "recording.mp4"]);
        tidy(&from);
    }

    #[test]
    fn a_recording_that_was_cut_short_is_cut_too() {
        let from = temp("fragments");
        let to = from.with_file_name("cut.mp4");
        record_plain(&from, false);
        assert_eq!(trim_one(&from, &to, 5100, 7200, &Job::default()).unwrap().1, How::Copied);
        assert_eq!(listed(&to), [(4, 0, 900, true), (5, 900, 1000, false), (6, 1900, 200, false)]);
        let parts = from.with_file_name("parts.mp4");
        assert_eq!(trim(&from, &parts, &[(0, 1500), (5000, 7000)], &[], &Job::default()).unwrap().1, How::Copied);
        assert_eq!(listed(&parts), [(1, 0, 1000, true), (2, 1000, 500, false), (4, 1500, 1000, true), (5, 2500, 1000, false)]);
        // and the cut can be cut again
        let again = from.with_file_name("again.mp4");
        trim_one(&to, &again, 0, 1200, &Job::default()).unwrap();
        assert_eq!(listed(&again), [(4, 0, 900, true), (5, 900, 300, false)]);
        tidy(&from);
    }

    #[test]
    fn a_cut_that_fails_or_is_called_off_leaves_no_file() {
        let from = temp("fails");
        let to = from.with_file_name("cut.mp4");
        record_plain(&from, true);
        // nothing between the two times
        assert!(matches!(trim_one(&from, &to, 6000, 6000, &Job::default()), Err(Failed::Other(_))));
        assert!(matches!(trim_one(&from, &to, 12_000, 15_000, &Job::default()), Err(Failed::Other(_))));
        assert!(matches!(trim(&from, &to, &[], &[], &Job::default()), Err(Failed::Other(_))));
        assert!(matches!(trim(&from, &to, &[(3000, 2000), (9500, 9900)], &[], &Job::default()), Err(Failed::Other(_))));
        // called off
        let job = Job::default();
        job.cancel.store(true, Ordering::Relaxed);
        assert!(matches!(trim_one(&from, &to, 0, 9500, &job), Err(Failed::Cancelled)));
        // not a recording, and no file at all
        assert!(matches!(trim_one(&to.with_file_name("none.mp4"), &to, 0, 3000, &Job::default()), Err(Failed::Other(_))));
        // a start between key pictures needs the codec, and the bytes of this test are no
        // video: whichever of the two stops it, nothing is left behind
        assert!(matches!(trim_one(&from, &to, 1200, 9000, &Job::default()), Err(Failed::Other(_))));
        assert_eq!(files(to.parent().unwrap()), ["recording.mp4"]);
        tidy(&from);
    }

    /// A drawing of the recording's size that fills the box from `(x0, y0)` up to `(x1, y1)`
    /// with a grey, solid.
    fn boxed(w: usize, h: usize, (x0, y0, x1, y1): (usize, usize, usize, usize), grey: u8) -> Layer {
        let mut rgba = vec![0u8; w * h * 4];
        for y in y0..y1 {
            for x in x0..x1 {
                rgba[(y * w + x) * 4..][..4].copy_from_slice(&[grey, grey, grey, 255]);
            }
        }
        Layer::new(&rgba, w, h).unwrap()
    }

    #[test]
    fn a_picture_on_the_screen_while_a_note_starts_or_ends_is_shown_in_stretches() {
        let note = |from: u64, to: u64| ((from, to), boxed(8, 8, (0, 0, 2, 2), 200));
        // no note, a note that is elsewhere, one that covers all of it
        assert_eq!(stretches(100, 200, &[]), [(100, None)]);
        assert_eq!(stretches(100, 200, &[note(0, 100), note(200, 300)]), [(100, None)]);
        assert_eq!(stretches(100, 200, &[note(50, 250)]), [(100, Some(0))]);
        assert_eq!(stretches(100, 200, &[note(100, 200)]), [(100, Some(0))]);
        // one that starts, ends, or does both while the picture is shown
        assert_eq!(stretches(100, 200, &[note(150, 900)]), [(100, None), (150, Some(0))]);
        assert_eq!(stretches(100, 200, &[note(0, 130)]), [(100, Some(0)), (130, None)]);
        assert_eq!(stretches(100, 200, &[note(120, 130)]), [(100, None), (120, Some(0)), (130, None)]);
        // two, the second where the first ends, in any order
        assert_eq!(stretches(100, 200, &[note(150, 170), note(0, 150)]), [(100, Some(1)), (150, Some(0)), (170, None)]);
    }

    #[test]
    fn a_note_on_what_is_cut_out_leaves_the_pictures_copies() {
        let from = temp("unseen");
        let to = from.with_file_name("cut.mp4");
        record_plain(&from, true);
        let notes = [((1500, 5000), boxed(640, 360, (10, 10, 50, 50), 200)), ((9500, 12_000), boxed(640, 360, (10, 10, 50, 50), 200))];
        let (_, how) = trim(&from, &to, &[(0, 1500), (5000, 6500), (8000, 9000)], &notes, &Job::default()).unwrap();
        assert_eq!(how, How::Copied);
        assert_eq!(listed(&to), [(1, 0, 1000, true), (2, 1000, 500, false), (4, 1500, 1000, true), (5, 2500, 500, false), (7, 3000, 1000, true)]);
        // one that is seen needs the codec, and the bytes of this test are no video
        std::fs::remove_file(&to).unwrap();
        let notes = [((1400, 5000), boxed(640, 360, (10, 10, 50, 50), 200))];
        assert!(matches!(trim(&from, &to, &[(0, 1500), (5000, 6500)], &notes, &Job::default()), Err(Failed::Other(_))));
        assert_eq!(files(to.parent().unwrap()), ["recording.mp4"]);
        tidy(&from);
    }

    /// The pictures of a recording made by `record`: which grey each one shows, its time in
    /// thirtieths of a second (times a thousand), its duration and whether it is a key one.
    fn watched(path: &Path) -> Vec<(u8, u64, u32, bool)> {
        watched_at(path, (0.5, 0.5))
    }

    /// The same, looking at another place of each picture than its middle: how far across
    /// and how far down, the whole being one.
    fn watched_at(path: &Path, (across, down): (f32, f32)) -> Vec<(u8, u64, u32, bool)> {
        let (movie, mut file) = Movie::open(path).unwrap();
        let mut decoder = Decoder::new(&movie.track.sps, &movie.track.pps).unwrap();
        let mut out = Vec::new();
        movie
            .pictures
            .iter()
            .map(|p| {
                let mut data = vec![0; p.size as usize];
                file.seek(SeekFrom::Start(p.at)).unwrap();
                file.read_exact(&mut data).unwrap();
                let picture = decoder.decode(&data, p.key).unwrap().expect("a picture");
                let (w, h) = picture.planes().unwrap().paint(1, &mut out);
                (out[(h as f32 * down) as usize * w + (w as f32 * across) as usize].r(), p.time, p.duration, p.key)
            })
            .collect()
    }

    /// What a cut of the recording made by `record` should show, for parts given in
    /// thirtieths of a second: which picture, when, for how long, and whether as a key one.
    fn expected(parts: &[(u64, u64)]) -> Vec<(usize, u64, u64, bool)> {
        let at = |tick: u64| TICKS.iter().rposition(|t| *t <= tick).unwrap();
        let (mut out, mut written) = (Vec::new(), 0);
        for &(start, end) in parts {
            let (first, last) = (at(start), at(end - 1));
            for i in first..=last {
                let (a, b) = (TICKS[i].max(start), TICKS.get(i + 1).copied().unwrap_or(END).min(end));
                // a key picture starts each part, and stays one where the recording had one
                out.push((i, (written + a - start) * 1000, (b - a) * 1000, i == first || i % KEY_EVERY == 0));
            }
            written += end - start;
        }
        out
    }

    /// The cuts below are made with the real library:
    /// `SKRINCHIK_DATA_DIR=<folder with codecs/> cargo test trim -- --ignored`.
    #[test]
    #[ignore]
    fn a_cut_that_starts_between_key_pictures_shows_the_same_pictures() {
        let from = temp("joined");
        let to = from.with_file_name("cut.mp4");
        record(&from, 320, 240);
        // a thirtieth of a second is a thousand units
        let units = |parts: &[(u64, u64)]| parts.iter().map(|p| (p.0 * 1000, p.1 * 1000)).collect::<Vec<_>>();
        let next = |i: usize| TICKS.get(i + 1).copied().unwrap_or(END);
        let cases: Vec<Vec<(u64, u64)>> = vec![
            // inside the second for which the fourth picture stays, to the end
            vec![(TICKS[3] + 10, END)],
            // one picture before a key picture
            vec![(TICKS[4], END)],
            vec![(TICKS[9], next(12))],
            // in the last stretch between key pictures
            vec![(TICKS[11], END - 2)],
            // start and end between the same two key pictures
            vec![(TICKS[6], next(8))],
            vec![(TICKS[1], next(3) - 20)],
            // one picture, and that not whole
            vec![(TICKS[8] + 5, next(8) - 5)],
            // the end inside the second for which the ninth picture stays
            vec![(TICKS[2], next(8) - 12)],
            vec![(TICKS[7], next(10))],
            // a start on a key picture
            vec![(TICKS[5], next(11))],
            // two parts out of the second for which one picture stays
            vec![(13, 18), (23, 28)],
            // a part that lies between two key pictures, then one that starts on one
            vec![(35, 37), (68, 71)],
            // the middle cut out in two places; only the last part starts between key pictures
            vec![(0, 2), (34, 36), (69, 75)],
            vec![(1, 3), (36, 68), (70, 75)],
            // every part starts on a key picture
            vec![(0, 2), (34, 36), (68, 75)],
        ];
        for way in [Way::Join, Way::Encode, Way::Distrust] {
            for parts in &cases {
                let name = format!("{parts:?}, way {}", way as u8);
                let (summary, how) = trim_as(&from, &to, &units(parts), &[], &Job::default(), way, &Change::default()).unwrap();
                let (got, want) = (watched(&to), expected(parts));
                let copies = want.iter().enumerate().all(|(n, w)| w.3 == (w.0 % KEY_EVERY == 0) || (n > 0 && want[n - 1].0 + 1 == w.0));
                assert_eq!(how, if way == Way::Encode { How::Encoded } else if copies { How::Copied } else if way == Way::Join { How::Joined } else { How::Encoded }, "{name}");
                assert_eq!((got.len(), summary.pictures), (want.len(), want.len()), "{name}: {got:?}");
                for ((shade, time, duration, key), (i, at, stays, is_key)) in got.iter().zip(&want) {
                    assert!(shade.abs_diff(grey(*i)) <= 6, "picture {i} of {name}: {got:?}");
                    assert_eq!((*time, *duration as u64, *key), (*at, *stays, *is_key), "picture {i} of {name}: {got:?}");
                }
                assert_eq!(summary.millis, parts.iter().map(|p| p.1 - p.0).sum::<u64>() * 1000 / 30, "{name}");
            }
        }
        // parts that touch are one part, and so are parts that overlap, in any order
        trim(&from, &to, &units(&[(1, 70)]), &[], &Job::default()).unwrap();
        let whole = watched(&to);
        for parts in [vec![(1, 35), (35, 70)], vec![(40, 70), (1, 35), (30, 50)], vec![(1, 2), (2, 36), (36, 37), (37, 70)]] {
            assert_eq!(trim(&from, &to, &units(&parts), &[], &Job::default()).unwrap().1, How::Joined);
            assert_eq!(watched(&to), whole, "{parts:?}");
        }
        // a cut of a cut: of the third to the seventh picture and the tenth to the last, the
        // fourth to the sixth and the last three
        trim(&from, &to, &units(&[(2, 36), (67, 72)]), &[], &Job::default()).unwrap();
        let again = from.with_file_name("again.mp4");
        let (_, how) = trim(&to, &again, &units(&[(1, 33), (36, 39)]), &[], &Job::default()).unwrap();
        assert_eq!(how, How::Joined);
        let got = watched(&again);
        assert_eq!(got.len(), 6, "{got:?}");
        for (p, i) in got.iter().zip([3, 4, 5, 11, 12, 13]) {
            assert!(p.0.abs_diff(grey(i)) <= 8, "picture {i}: {got:?}");
        }
        assert_eq!(got.iter().map(|p| p.3).collect::<Vec<_>>(), [true, false, true, true, false, false]);
        assert_eq!(files(to.parent().unwrap()), ["again.mp4", "cut.mp4", "recording.mp4"]);
        tidy(&from);
    }

    /// The bytes of every picture of a file, as they lie in it.
    fn stored(path: &Path) -> Vec<Vec<u8>> {
        let (movie, mut file) = Movie::open(path).unwrap();
        movie
            .pictures
            .iter()
            .map(|p| {
                let mut data = vec![0; p.size as usize];
                file.seek(SeekFrom::Start(p.at)).unwrap();
                file.read_exact(&mut data).unwrap();
                data
            })
            .collect()
    }

    /// With the real library: `SKRINCHIK_DATA_DIR=<folder with codecs/> cargo test trim -- --ignored`.
    #[test]
    #[ignore]
    fn a_drawing_lies_on_the_pictures_of_its_time_and_on_no_other() {
        let from = temp("notes");
        let to = from.with_file_name("cut.mp4");
        let (w, h) = (320, 240);
        record(&from, w, h);
        let source = stored(&from);
        // two drawings over the middle of the picture, lighter and darker than any picture
        let (light, dark) = (250u8, 5u8);
        let middle = (w / 2 - 20, h / 2 - 20, w / 2 + 20, h / 2 + 20);
        let units = |parts: &[(u64, u64)]| parts.iter().map(|p| (p.0 * 1000, p.1 * 1000)).collect::<Vec<_>>();
        // for each case: the parts, the notes (from, to, light or dark), and what is to be
        // shown: the picture, what its middle shows (none, the light or the dark drawing),
        // when and for how long (in thirtieths of a second), and whether it is a key picture
        // when copies are made
        #[allow(clippy::type_complexity)]
        let cases: Vec<(Vec<(u64, u64)>, Vec<(u64, u64, u8)>, Vec<(usize, u8, u64, u64, bool)>)> = vec![
            // on two pictures of the second stretch between key pictures: the pictures after
            // them, up to the next key picture, are encoded anew and show no trace of it
            (
                vec![(0, END)],
                vec![(34, 36, light)],
                vec![(0, 0, 0, 1, true), (1, 0, 1, 1, false), (2, 0, 2, 1, false), (3, 0, 3, 30, false), (4, 0, 33, 1, false), (5, light, 34, 1, true), (6, light, 35, 1, false), (7, 0, 36, 1, false), (8, 0, 37, 30, false), (9, 0, 67, 1, false), (10, 0, 68, 1, true), (11, 0, 69, 1, false), (12, 0, 70, 1, false), (13, 0, 71, 4, false)],
            ),
            // it comes and goes while one picture stays on the screen: that picture is
            // written three times, and the first of the three is a key picture, after copies
            (
                vec![(0, END)],
                vec![(10, 20, light)],
                vec![(0, 0, 0, 1, true), (1, 0, 1, 1, false), (2, 0, 2, 1, false), (3, 0, 3, 7, true), (3, light, 10, 10, false), (3, 0, 20, 13, false), (4, 0, 33, 1, false), (5, 0, 34, 1, true), (6, 0, 35, 1, false), (7, 0, 36, 1, false), (8, 0, 37, 30, false), (9, 0, 67, 1, false), (10, 0, 68, 1, true), (11, 0, 69, 1, false), (12, 0, 70, 1, false), (13, 0, 71, 4, false)],
            ),
            // over a piece that is cut out: it is on the last picture before the cut and on
            // the first after it
            (
                vec![(0, 35), (69, END)],
                vec![(34, 70, light)],
                vec![(0, 0, 0, 1, true), (1, 0, 1, 1, false), (2, 0, 2, 1, false), (3, 0, 3, 30, false), (4, 0, 33, 1, false), (5, light, 34, 1, true), (11, light, 35, 1, true), (12, 0, 36, 1, false), (13, 0, 37, 4, false)],
            ),
            // one where the other ends, the second from the middle of a long picture to the
            // end of the recording
            (
                vec![(2, END)],
                vec![(35, 50, light), (50, 900, dark)],
                vec![(2, 0, 0, 1, true), (3, 0, 1, 30, false), (4, 0, 31, 1, false), (5, 0, 32, 1, true), (6, light, 33, 1, true), (7, light, 34, 1, false), (8, light, 35, 13, false), (8, dark, 48, 17, false), (9, dark, 65, 1, false), (10, dark, 66, 1, true), (11, dark, 67, 1, false), (12, dark, 68, 1, false), (13, dark, 69, 4, false)],
            ),
            // only on what is cut out: every picture is a copy
            (vec![(0, 3), (68, END)], vec![(10, 60, light)], vec![(0, 0, 0, 1, true), (1, 0, 1, 1, false), (2, 0, 2, 1, false), (10, 0, 3, 1, true), (11, 0, 4, 1, false), (12, 0, 5, 1, false), (13, 0, 6, 4, false)]),
        ];
        for way in [Way::Join, Way::Encode, Way::Distrust] {
            for (parts, notes, want) in &cases {
                let name = format!("{parts:?} with {notes:?}, way {}", way as u8);
                let layers: Vec<(Part, Layer)> = notes.iter().map(|&(a, b, grey)| ((a * 1000, b * 1000), boxed(w, h, middle, grey))).collect();
                let (summary, how) = trim_as(&from, &to, &units(parts), &layers, &Job::default(), way, &Change::default()).unwrap();
                let copies = notes.len() == 1 && notes[0].0 == 10 && parts.len() == 2;
                assert_eq!(how, if way == Way::Encode { How::Encoded } else if copies { How::Copied } else if way == Way::Join { How::Joined } else { How::Encoded }, "{name}");
                // the grey of a picture is a square in its middle; the drawing leaves the sides of it free
                let (got, corner) = (watched(&to), watched_at(&to, (0.41, 0.5)));
                assert_eq!((got.len(), summary.pictures), (want.len(), want.len()), "{name}: {got:?}");
                let anew = how == How::Encoded;
                for (n, ((shade, time, duration, key), (i, drawn, at, stays, is_key))) in got.iter().zip(want).enumerate() {
                    let shows = if *drawn == 0 { grey(*i) } else { *drawn };
                    assert!(shade.abs_diff(shows) <= 8, "the middle of picture {i} of {name}: {got:?}");
                    // beside the drawing the picture is what it was
                    assert!(corner[n].0.abs_diff(grey(*i)) <= 8, "beside the drawing on picture {i} of {name}: {corner:?}");
                    // encoded anew throughout, a key picture is one that starts a part or was one
                    let first = n == 0 || (want[n - 1].0 != *i && want[n - 1].0 + 1 != *i);
                    let again = n > 0 && want[n - 1].0 == *i;
                    let is_key = if anew { !again && (first || i % KEY_EVERY == 0) } else { *is_key };
                    assert_eq!((*time, *duration as u64, *key), (at * 1000, stays * 1000, is_key), "picture {i} of {name}: {got:?}");
                }
                assert_eq!(summary.millis, parts.iter().map(|p| p.1 - p.0).sum::<u64>() * 1000 / 30, "{name}");
            }
        }
        // the pictures between two key pictures that no drawing lies on are copied byte for byte
        let layers = [((34_000, 36_000), boxed(w, h, middle, light))];
        trim(&from, &to, &[(0, END * 1000)], &layers, &Job::default()).unwrap();
        let got = stored(&to);
        for i in (0..5).chain(10..14) {
            assert_eq!(got[i], source[i], "picture {i}");
        }
        assert!((5..10).all(|i| got[i] != source[i]));
        assert_eq!(files(to.parent().unwrap()), ["cut.mp4", "recording.mp4"]);
        tidy(&from);
    }

    /// With the real library: `SKRINCHIK_DATA_DIR=<folder with codecs/> cargo test trim -- --ignored`.
    #[test]
    #[ignore]
    fn a_smaller_copy_shows_the_same_pictures_at_the_same_times() {
        let from = temp("small");
        let to = from.with_file_name("small.mp4");
        let (w, h) = (320, 240);
        record(&from, w, h);
        let light = 250u8;
        let layers = [((20_000, 70_000), boxed(w, h, (w / 2 - 20, h / 2 - 20, w / 2 + 20, h / 2 + 20), light))];
        for (size, parts) in [([160, 120], vec![(0, END)]), ([240, 180], vec![(2, 35), (69, END)]), ([106, 80], vec![(34, 70)])] {
            let name = format!("{parts:?} at {size:?}");
            let units: Vec<Part> = parts.iter().map(|p| (p.0 * 1000, p.1 * 1000)).collect();
            let (summary, how) = trim_to(&from, &to, &units, &layers, &Change { size: Some(size), ..Change::default() }, &Job::default()).unwrap();
            assert_eq!(how, How::Encoded, "{name}");
            let (movie, _) = Movie::open(&to).unwrap();
            assert_eq!([movie.track.width as usize, movie.track.height as usize], size, "{name}");
            // what the pictures show, with the note where it lies in the recording
            let mut want = Vec::new();
            let mut written = 0;
            for &(start, end) in &parts {
                for (i, at, stays, _) in expected(&[(start, end)]) {
                    let (a, b) = (at / 1000 + start, (at + stays) / 1000 + start);
                    for (from, to, drawn) in [(a, b.min(20), false), (a.max(20), b.min(70), true), (a.max(70), b, false)] {
                        if from < to {
                            want.push((i, drawn, (written + from - start) * 1000, (to - from) * 1000));
                        }
                    }
                }
                written += end - start;
            }
            let (got, beside) = (watched(&to), watched_at(&to, (0.41, 0.5)));
            assert_eq!((got.len(), summary.pictures), (want.len(), want.len()), "{name}: {got:?}");
            for (n, ((shade, time, duration, _), (i, drawn, at, stays))) in got.iter().zip(&want).enumerate() {
                assert!(shade.abs_diff(if *drawn { light } else { grey(*i) }) <= 8, "the middle of picture {i} of {name}: {got:?}");
                assert!(beside[n].0.abs_diff(grey(*i)) <= 8, "beside the drawing on picture {i} of {name}: {beside:?}");
                assert_eq!((*time, *duration as u64), (*at, *stays), "picture {i} of {name}: {got:?}");
            }
            assert!(got[0].3, "{name}");
            assert_eq!(summary.millis, parts.iter().map(|p| p.1 - p.0).sum::<u64>() * 1000 / 30, "{name}");
        }
        // a quarter of the pixels is less to keep
        let quarter = Change { size: Some([160, 120]), ..Change::default() };
        trim_to(&from, &to, &[(0, END * 1000)], &[], &quarter, &Job::default()).unwrap();
        let (small, whole) = (std::fs::metadata(&to).unwrap().len(), std::fs::metadata(&from).unwrap().len());
        assert!(small < whole, "{small} of {whole}");
        // called off, nothing is left
        let job = Job::default();
        job.cancel.store(true, Ordering::Relaxed);
        std::fs::remove_file(&to).unwrap();
        assert!(matches!(trim_to(&from, &to, &[(0, END * 1000)], &[], &quarter, &job), Err(Failed::Cancelled)));
        assert_eq!(files(to.parent().unwrap()), ["recording.mp4"]);
        tidy(&from);
    }

    /// With the real library: `SKRINCHIK_DATA_DIR=<folder with codecs/> cargo test trim -- --ignored`.
    #[test]
    #[ignore]
    fn a_frame_of_the_pictures_is_kept_with_what_is_drawn_in_it() {
        let from = temp("frame");
        let to = from.with_file_name("framed.mp4");
        let (w, h) = (320, 240);
        record(&from, w, h);
        let light = 250u8;
        let layers = [((20_000, 70_000), boxed(w, h, (w / 2 - 20, h / 2 - 20, w / 2 + 20, h / 2 + 20), light))];
        // around the middle of the picture, where the square of each picture's grey is; with
        // the frame made smaller after it; and a frame that is the whole picture
        for (crop, size, parts) in [([100, 80, 120, 80], None, vec![(0, END)]), ([100, 80, 120, 80], Some([60, 40]), vec![(2, 35), (69, END)]), ([0, 0, 320, 240], None, vec![(0, END)])] {
            let name = format!("{parts:?} in {crop:?} at {size:?}");
            let whole = crop == [0, 0, w, h];
            let units: Vec<Part> = parts.iter().map(|p| (p.0 * 1000, p.1 * 1000)).collect();
            let (summary, how) = trim_to(&from, &to, &units, &layers, &Change { crop: Some(crop), size, ..Change::default() }, &Job::default()).unwrap();
            assert_eq!(how, How::Encoded, "{name}");
            let (movie, _) = Movie::open(&to).unwrap();
            assert_eq!([movie.track.width as usize, movie.track.height as usize], size.unwrap_or([crop[2], crop[3]]), "{name}");
            let mut want = Vec::new();
            let mut written = 0;
            for &(start, end) in &parts {
                for (i, at, stays, _) in expected(&[(start, end)]) {
                    let (a, b) = (at / 1000 + start, (at + stays) / 1000 + start);
                    for (from, to, drawn) in [(a, b.min(20), false), (a.max(20), b.min(70), true), (a.max(70), b, false)] {
                        if from < to {
                            want.push((i, drawn, (written + from - start) * 1000, (to - from) * 1000));
                        }
                    }
                }
                written += end - start;
            }
            // the middle of the frame is the middle of the picture; a little in from its
            // left top corner there is a light stripe, where the whole picture has a dark one
            let (got, corner) = (watched(&to), watched_at(&to, (0.134, 0.1)));
            assert_eq!((got.len(), summary.pictures), (want.len(), want.len()), "{name}: {got:?}");
            for (n, ((shade, time, duration, _), (i, drawn, at, stays))) in got.iter().zip(&want).enumerate() {
                assert!(shade.abs_diff(if *drawn { light } else { grey(*i) }) <= 8, "the middle of picture {i} of {name}: {got:?}");
                assert!(corner[n].0.abs_diff(if whole { 0x30 } else { 0xd0 }) <= 12, "the corner of picture {i} of {name}: {corner:?}");
                assert_eq!((*time, *duration as u64), (*at, *stays), "picture {i} of {name}: {got:?}");
            }
        }
        // a frame the pictures do not have
        for crop in [[101, 80, 120, 80], [100, 80, 120, 81], [300, 80, 120, 80], [100, 200, 120, 80], [100, 80, 0, 80]] {
            assert!(matches!(trim_to(&from, &to, &[(0, END * 1000)], &[], &Change { crop: Some(crop), ..Change::default() }, &Job::default()), Err(Failed::Other(_))), "{crop:?}");
        }
        // the smallest frames there are
        std::fs::remove_file(&to).unwrap();
        for side in [2, 4, 8, 16, 32] {
            let done = trim_to(&from, &to, &[(0, END * 1000)], &[], &Change { crop: Some([160, 120, side, side]), ..Change::default() }, &Job::default());
            // the encoder takes none smaller than sixteen pixels a side, and says so
            assert_eq!(done.is_ok(), side >= 16, "{side}");
            if done.is_ok() {
                assert_eq!(watched(&to).len(), TICKS.len(), "{side}");
                std::fs::remove_file(&to).unwrap();
            }
            assert_eq!(files(to.parent().unwrap()), ["recording.mp4"], "{side}");
        }
        tidy(&from);
    }

    /// With the real library: `SKRINCHIK_DATA_DIR=<folder with codecs/> cargo test trim -- --ignored`.
    #[test]
    #[ignore]
    fn a_part_played_at_another_pace_has_its_pictures_at_other_times() {
        let from = temp("pace");
        let to = from.with_file_name("paced.mp4");
        let (w, h) = (320, 240);
        record(&from, w, h);
        let light = 250u8;
        let units = |parts: &[(u64, u64)]| parts.iter().map(|p| (p.0 * 1000, p.1 * 1000)).collect::<Vec<Part>>();
        // nothing drawn: the first part is copied twice as fast, the second, which starts
        // between two key pictures, is encoded anew and goes half as fast
        let pace = vec![((0, 35_000), 200), ((69_000, END * 1000), 50)];
        let (summary, how) = trim_to(&from, &to, &units(&[(0, 35), (69, END)]), &[], &Change { pace, ..Change::default() }, &Job::default()).unwrap();
        assert_eq!(how, How::Joined);
        let got = watched(&to);
        let want: Vec<(usize, u64, u64)> = vec![(0, 0, 500), (1, 500, 500), (2, 1000, 500), (3, 1500, 15_000), (4, 16_500, 500), (5, 17_000, 500), (11, 17_500, 2000), (12, 19_500, 2000), (13, 21_500, 8000)];
        assert_eq!(got.len(), want.len(), "{got:?}");
        for ((shade, time, duration, _), (i, at, stays)) in got.iter().zip(&want) {
            assert!(shade.abs_diff(grey(*i)) <= 8, "picture {i}: {got:?}");
            assert_eq!((*time, *duration as u64), (*at, *stays), "picture {i}: {got:?}");
        }
        assert_eq!(summary.millis, 29_500 / 30);
        // four times as fast and half as fast again, with a note that comes and goes while one
        // picture stays on the screen: no two pictures at one time, and the note for a quarter
        // of its length
        let pace = vec![((0, 34_000), 400), ((34_000, END * 1000), 150)];
        let notes = [((10_000, 20_000), boxed(w, h, (w / 2 - 20, h / 2 - 20, w / 2 + 20, h / 2 + 20), light))];
        for way in [Way::Join, Way::Encode] {
            trim_as(&from, &to, &units(&[(0, END)]), &notes, &Job::default(), way, &Change { pace: pace.clone(), ..Change::default() }).unwrap();
            let got = watched(&to);
            let then = |tick: u64| if tick <= 34 { tick * 250 } else { 8500 + ((tick - 34) as f64 * 1000.0 / 1.5).round() as u64 };
            let mut want = Vec::new();
            for (i, tick) in TICKS.into_iter().enumerate() {
                let end = TICKS.get(i + 1).copied().unwrap_or(END);
                for (a, b, drawn) in [(tick, end.min(10), false), (tick.max(10), end.min(20), true), (tick.max(20), end, false)] {
                    if a < b {
                        want.push((i, drawn, then(a), then(b) - then(a)));
                    }
                }
            }
            assert_eq!(got.len(), want.len(), "{got:?}");
            for ((shade, time, duration, _), (i, drawn, at, stays)) in got.iter().zip(&want) {
                assert!(shade.abs_diff(if *drawn { light } else { grey(*i) }) <= 8, "picture {i}: {got:?}");
                assert_eq!((*time, *duration as u64), (*at, *stays), "picture {i}: {got:?}");
            }
            assert!(got.windows(2).all(|pair| pair[0].1 < pair[1].1) && got.iter().all(|p| p.2 > 0));
            assert_eq!(got.iter().find(|p| p.0.abs_diff(light) <= 8).map(|p| (p.1, p.2)), Some((2500, 2500)));
            // the saved recording is cut again on the grid of its own times
            let (movie, _) = Movie::open(&to).unwrap();
            assert_eq!(movie.length(), 8500 + 27_333);
        }
        tidy(&from);
    }

    /// With the real library: `SKRINCHIK_DATA_DIR=<folder with codecs/> cargo test trim -- --ignored`.
    #[test]
    #[ignore]
    fn a_part_shown_larger_around_the_pointer_is_written_as_it_was_seen() {
        let from = temp("follow");
        let to = from.with_file_name("followed.mp4");
        let (w, h) = (320, 240);
        // the pointer stands in the middle of the square in the middle of every picture
        record_with(&from, w, h, Some((160, 120)));
        let whole = [(0, END * 1000)];
        // beside the square, where a stripe is: the square reaches there when the picture
        // is twice as large
        let (beside, stripe) = ((0.69, 0.5), 0xd0u8);
        assert!(watched_at(&from, beside).iter().all(|p| p.0.abs_diff(stripe) <= 8));
        let follow = vec![Followed { part: (34_000, 69_000), light: false, zoom: 200, joins: (false, false) }];
        let change = Change { follow: follow.clone(), ..Change::default() };
        let (summary, how) = trim_to(&from, &to, &whole, &[], &change, &Job::default()).unwrap();
        // what comes before the part is a copy
        assert_eq!(how, How::Joined);
        assert_eq!(summary.millis, END * 1000 / 30);
        let got = watched_at(&to, beside);
        // the picture that stands from tick 37 to tick 67 is written anew for every thirtieth
        // of a second in which it gets larger, and smaller again: half a second each
        assert!(got.len() >= TICKS.len() + 24 && got.len() <= TICKS.len() + 30, "{}: {got:?}", got.len());
        assert!(got.windows(2).all(|pair| pair[0].1 + pair[0].2 as u64 == pair[1].1) && got.iter().all(|p| p.2 > 0), "{got:?}");
        let at = |time: u64| got.iter().rfind(|p| p.1 <= time).unwrap().0;
        for (time, shade) in [(0, stripe), (33_000, stripe), (34_000, stripe), (49_000, grey(8)), (52_000, grey(8)), (68_900, stripe), (71_000, stripe)] {
            assert!(at(time).abs_diff(shade) <= 8, "at {time}: {}, not {shade}: {got:?}", at(time));
        }
        // large, it stands as one picture until it gets smaller
        let large = got.iter().find(|p| p.1 == 49_000).expect("a picture when it is large");
        assert!((5000..=6000).contains(&large.2), "{got:?}");
        // the middle of the square is where it was all the while
        assert!(watched(&to).iter().zip(&got).all(|(middle, p)| p.1 < 34_000 || p.1 >= 69_000 || middle.0.abs_diff(grey(if p.1 < 37_000 { 5 + ((p.1 - 34_000) / 1000) as usize } else if p.1 < 67_000 { 8 } else { 9 + ((p.1 - 67_000) / 1000) as usize })) <= 8));

        // a recording that does not say where its pointer is stays as it is
        let plain = from.with_file_name("plain.mp4");
        record(&plain, w, h);
        let (_, how) = trim_to(&plain, &to, &whole, &[], &change, &Job::default()).unwrap();
        assert_eq!(how, How::Copied);
        assert_eq!(watched_at(&to, beside).len(), TICKS.len());

        // with a frame that is kept and at another pace: twice as large inside the frame,
        // which the square then fills from side to side, in half the time
        let framed = Change { crop: Some([80, 60, 160, 120]), pace: vec![((0, END * 1000), 200)], follow: follow.clone(), ..Change::default() };
        let (summary, how) = trim_to(&from, &to, &whole, &[], &framed, &Job::default()).unwrap();
        assert_eq!((how, summary.millis), (How::Encoded, END * 1000 / 60));
        let (movie, _) = Movie::open(&to).unwrap();
        assert_eq!((movie.track.width, movie.track.height), (160, 120));
        let edge = watched_at(&to, (0.04, 0.5));
        let at = |time: u64| edge.iter().rfind(|p| p.1 <= time).unwrap().0;
        assert!(at(25_000).abs_diff(grey(8)) <= 8 && at(10_000).abs_diff(grey(8)) > 8 && at(36_000).abs_diff(grey(13)) > 8, "{edge:?}");
        // at twice the pace a step is twice as long: half as many pictures on the way
        assert!(edge.len() >= TICKS.len() + 10 && edge.len() <= TICKS.len() + 16, "{}: {edge:?}", edge.len());

        // the picture for the editor, and a GIF, show the same
        let image = crate::export::picture(&from, 50_000, None, None, &follow).unwrap();
        assert!(image.get_pixel(221, 120)[0].abs_diff(grey(8)) <= 8 && image.get_pixel(300, 120)[0].abs_diff(grey(8)) > 8);
        let image = crate::export::picture(&from, 20_000, None, None, &follow).unwrap();
        assert!(image.get_pixel(221, 120)[0].abs_diff(stripe) <= 8);
        let gif = from.with_file_name("followed.gif");
        crate::export::gif(&from, &gif, &whole, &[], &change, &Job::default()).unwrap();
        let plain_gif = from.with_file_name("plain.gif");
        crate::export::gif(&from, &plain_gif, &whole, &[], &Change::default(), &Job::default()).unwrap();
        let frames = |path: &Path| {
            let mut options = gif::DecodeOptions::new();
            options.set_color_output(gif::ColorOutput::RGBA);
            let mut decoder = options.read_info(std::fs::File::open(path).unwrap()).unwrap();
            let mut n = 0;
            while decoder.read_next_frame().unwrap().is_some() {
                n += 1;
            }
            n
        };
        assert!(frames(&gif) > frames(&plain_gif) + 5, "{} and {}", frames(&gif), frames(&plain_gif));
        tidy(&from);
    }

    /// Writes the parts of the file `SKRINCHIK_TEST_MOVIE` given in thousandths of a second
    /// as `SKRINCHIK_TEST_CUT=start,end;start,end` into `SKRINCHIK_TEST_OUT`, to be looked
    /// at with another program. `SKRINCHIK_TEST_NOTES=start,end,x0,y0,x1,y1,solid;...` lays
    /// a red box, `solid` of 255 solid, on the pictures of that time.
    #[test]
    #[ignore]
    fn cuts_a_file() {
        let Ok(movie) = std::env::var("SKRINCHIK_TEST_MOVIE") else { return };
        let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
        let (source, _) = Movie::open(Path::new(&movie)).unwrap();
        let parts: Vec<Part> = var("SKRINCHIK_TEST_CUT").split(';').map(|p| p.split_once(',').unwrap()).map(|(a, b)| (source.units(a.parse().unwrap()), source.units(b.parse().unwrap()))).collect();
        let notes: Vec<(Part, Layer)> = std::env::var("SKRINCHIK_TEST_NOTES")
            .unwrap_or_default()
            .split(';')
            .filter(|n| !n.is_empty())
            .map(|n| {
                let v: Vec<u64> = n.split(',').map(|v| v.parse().unwrap()).collect();
                let (w, h) = (source.track.width as usize, source.track.height as usize);
                let a = v[6] as u32;
                let mut rgba = vec![0u8; w * h * 4];
                for y in v[3] as usize..(v[5] as usize).min(h) {
                    for x in v[2] as usize..(v[4] as usize).min(w) {
                        rgba[(y * w + x) * 4..][..4].copy_from_slice(&[((0xe0 * a + 127) / 255) as u8, ((0x1b * a + 127) / 255) as u8, ((0x24 * a + 127) / 255) as u8, a as u8]);
                    }
                }
                ((source.units(v[0]), source.units(v[1])), Layer::new(&rgba, w, h).unwrap())
            })
            .collect();
        let way = match (std::env::var_os("SKRINCHIK_TEST_ENCODE_ALL"), std::env::var_os("SKRINCHIK_TEST_DISTRUST")) {
            (Some(_), _) => Way::Encode,
            (None, Some(_)) => Way::Distrust,
            (None, None) => Way::Join,
        };
        // `SKRINCHIK_TEST_CROP=x,y,w,h` keeps that frame of every picture;
        // `SKRINCHIK_TEST_SIZE` is how many hundredths of its size each way the copy is;
        // `SKRINCHIK_TEST_PACE=start,end,rate;...` plays those stretches (in thousandths of a
        // second) at that pace, in hundredths; a name that ends in `.gif` makes a GIF of it
        let numbers = |name: &str| -> Vec<Vec<u64>> { std::env::var(name).unwrap_or_default().split(';').filter(|n| !n.is_empty()).map(|n| n.split(',').map(|v| v.parse().unwrap()).collect()).collect() };
        let crop = numbers("SKRINCHIK_TEST_CROP").first().map(|v| [v[0] as usize, v[1] as usize, v[2] as usize, v[3] as usize]);
        let (w, h) = crop.map_or((source.track.width as usize, source.track.height as usize), |c| (c[2], c[3]));
        let size = numbers("SKRINCHIK_TEST_SIZE").first().map(|v| crate::export::sized(w, h, v[0] as usize));
        let pace: Vec<Paced> = numbers("SKRINCHIK_TEST_PACE").iter().map(|v| ((source.units(v[0]), source.units(v[1])), v[2] as u32)).collect();
        let change = Change { crop, size, pace, ..Change::default() };
        let out = var("SKRINCHIK_TEST_OUT");
        if out.ends_with(".gif") {
            let started = std::time::Instant::now();
            crate::export::gif(Path::new(&movie), Path::new(&out), &parts, &notes, &change, &Job::default()).unwrap();
            println!("gif: {} bytes, in {} ms", std::fs::metadata(&out).unwrap().len(), started.elapsed().as_millis());
            return;
        }
        let way = if change.crop.is_some() || change.size.is_some() { Way::Encode } else { way };
        let (summary, how) = trim_as(Path::new(&movie), Path::new(&out), &parts, &notes, &Job::default(), way, &change).unwrap();
        println!("cut: {how:?}, {} pictures, {} ms, {} bytes", summary.pictures, summary.millis, summary.bytes);
    }


    /// The recording of `record_plain` with sound beside its pictures: sixteen packets of a
    /// fiftieth of a second, each made of a byte of its own.
    fn record_heard(path: &Path) {
        let mut w = Writer::create(path, Track { sound: Some(crate::mp4::Sound { channels: 2, pre_skip: 312 }), ..track() }).unwrap();
        let mut packets = 0u8;
        // a packet lasts 600 units of the pictures' track
        let mut sound = |w: &mut Writer, until: u64| {
            while (packets as u64) * 600 < until {
                w.push_sound(&vec![packets + 1; 20 + packets as usize], 960);
                packets += 1;
            }
        };
        for (i, (time, key)) in [(0, true), (1000, false), (2000, false), (5000, true), (6000, false), (7000, false), (8000, true)].into_iter().enumerate() {
            sound(&mut w, time);
            w.push(&vec![i as u8 + 1; 100 + i], time, key).unwrap();
        }
        sound(&mut w, 9500);
        w.finish(9500).unwrap();
    }

    /// The packets of sound of a recording: the byte each is made of (none for one that was
    /// not recorded but put in as silence) and the sample it starts at.
    fn heard(path: &Path) -> Vec<(u8, u64)> {
        let (movie, mut file) = Movie::open(path).unwrap();
        movie
            .sound
            .iter()
            .map(|p| {
                let mut data = vec![0; p.size as usize];
                file.seek(SeekFrom::Start(p.at)).unwrap();
                file.read_exact(&mut data).unwrap();
                let recorded = data.iter().all(|b| *b == data[0]) && data.len() == 19 + data[0] as usize;
                (if recorded { data[0] } else { 0 }, p.time)
            })
            .collect()
    }

    #[test]
    fn the_sound_of_what_is_kept_goes_with_its_pictures() {
        let from = temp("heard");
        let to = from.with_file_name("cut.mp4");
        record_heard(&from);
        // these packets one after the other, each a fiftieth of a second after the one before
        let in_a_row = |packets: &[u8]| packets.iter().enumerate().map(|(n, p)| (*p, n as u64 * 960)).collect::<Vec<_>>();
        assert_eq!(heard(&from), in_a_row(&(1..=16).collect::<Vec<u8>>()));
        // the whole of it: the same pictures and the same sound
        trim_one(&from, &to, 0, 9500, &Job::default()).unwrap();
        assert_eq!(listed(&to), listed(&from));
        assert_eq!(heard(&to), heard(&from));
        assert_eq!(Movie::open(&to).unwrap().0.track.sound, Some(crate::mp4::Sound { channels: 2, pre_skip: 312 }));
        // from the fourth picture on: the sound that was heard from there on
        trim_one(&from, &to, 5000, 9500, &Job::default()).unwrap();
        assert_eq!(listed(&to), [(4, 0, 1000, true), (5, 1000, 1000, false), (6, 2000, 1000, false), (7, 3000, 1500, true)]);
        assert_eq!(heard(&to), in_a_row(&[9, 10, 11, 12, 13, 14, 15, 16]));
        // two parts: the sound of the first, and right after it the sound of the second
        trim(&from, &to, &[(0, 1500), (5000, 6500)], &[], &Job::default()).unwrap();
        assert_eq!(heard(&to), in_a_row(&[1, 2, 9, 10, 11]));
        // a stretch played twice as fast has its sound made anew, for the half of the time it
        let change = Change { pace: vec![((5000, 8000), 200)], ..Default::default() };
        trim_to(&from, &to, &[(0, 9500)], &[], &change, &Job::default()).unwrap();
        assert_eq!(listed(&to).iter().map(|p| p.1).collect::<Vec<_>>(), [0, 1000, 2000, 5000, 5500, 6000, 6500]);
        // takes now, and so are a few packets after it
        assert_eq!(heard(&to), in_a_row(&[1, 2, 3, 4, 5, 6, 7, 8, 0, 0, 0, 0, 0]));
        tidy(&from);
    }

    /// Three seconds: a picture every tenth of a second, a key picture every second, and a
    /// tone of 440 waves a second all along.
    fn record_tone(path: &Path) {
        use crate::sound::{CHANNELS, FRAME, RATE};
        let mut encoder = crate::sound::Encoder::new().unwrap();
        let mut w = Writer::create(path, Track { sound: Some(crate::mp4::Sound { channels: 2, pre_skip: encoder.pre_skip() }), ..track() }).unwrap();
        let mut packets = 0u64;
        for i in 0..=30u64 {
            while packets * 600 < i * 3000 {
                let pcm: Vec<f32> = (0..FRAME as u64).flat_map(|n| [0.5 * (std::f32::consts::TAU * 440.0 * (packets * FRAME as u64 + n) as f32 / RATE as f32).sin(); CHANNELS]).collect();
                w.push_sound(encoder.encode(&pcm).unwrap(), FRAME as u32);
                packets += 1;
            }
            if i < 30 {
                w.push(&[i as u8 + 1; 50], i * 3000, i % 10 == 0).unwrap();
            }
        }
        w.finish(90_000).unwrap();
    }

    /// The sound of a recording, unpacked: left and right in turn.
    fn unpacked(path: &Path) -> Vec<f32> {
        let (movie, file) = Movie::open(path).unwrap();
        let length = movie.sound.iter().map(|p| p.duration as u64).sum::<u64>();
        let mut sound = crate::player::Sound::new(&movie, file);
        sound.go(0);
        sound.take(length as usize, u64::MAX)
    }

    /// How loud the softest fiftieth of a second of a stretch is, and the loudest one, from
    /// `a` to `b` seconds.
    fn loudness(pcm: &[f32], a: f32, b: f32) -> (f32, f32) {
        use crate::sound::{CHANNELS, RATE};
        let second = |s: f32| ((s * RATE as f32) as usize * CHANNELS).min(pcm.len());
        let each = pcm[second(a)..second(b)].chunks(RATE as usize / 50 * CHANNELS).map(|c| c.iter().fold(0.0f32, |m, s| m.max(s.abs())));
        each.fold((1.0f32, 0.0f32), |(low, high), l| (low.min(l), high.max(l)))
    }

    #[test]
    fn a_muted_stretch_is_silent_and_the_sound_around_it_is_heard_as_it_was() {
        let from = temp("muted");
        let to = from.with_file_name("muted-cut.mp4");
        record_tone(&from);
        // from 1.2 s to 1.8 s muted, the pictures all kept
        let change = Change { quiet: vec![(36_000, 54_000)], ..Default::default() };
        trim_to(&from, &to, &[(0, 90_000)], &[], &change, &Job::default()).unwrap();
        let times = |path: &Path| Movie::open(path).unwrap().0.pictures.iter().map(|p| p.time).collect::<Vec<_>>();
        assert_eq!(times(&to), times(&from));
        let pcm = unpacked(&to);
        assert!(pcm.len().abs_diff(unpacked(&from).len()) <= 2 * crate::sound::FRAME * crate::sound::CHANNELS);
        assert!(loudness(&pcm, 0.05, 1.15).0 > 0.35, "{:?}", loudness(&pcm, 0.05, 1.15));
        assert!(loudness(&pcm, 1.21, 1.79).1 < 0.01, "{:?}", loudness(&pcm, 1.21, 1.79));
        assert!(loudness(&pcm, 1.85, 2.9).0 > 0.35, "{:?}", loudness(&pcm, 1.85, 2.9));
        // the same stretch muted in a part played twice as fast, from 1 s to 2 s, which is
        // half a second long now: what was from 1.2 s to 1.8 s is from 1.1 s to 1.4 s
        let change = Change { quiet: vec![(36_000, 54_000)], pace: vec![((30_000, 60_000), 200)], ..Default::default() };
        trim_to(&from, &to, &[(0, 90_000)], &[], &change, &Job::default()).unwrap();
        let pcm = unpacked(&to);
        assert!(loudness(&pcm, 0.05, 1.05).0 > 0.3, "{:?}", loudness(&pcm, 0.05, 1.05));
        assert!(loudness(&pcm, 1.13, 1.37).1 < 0.02, "{:?}", loudness(&pcm, 1.13, 1.37));
        assert!(loudness(&pcm, 1.45, 2.4).0 > 0.3, "{:?}", loudness(&pcm, 1.45, 2.4));
        // and in a part that was cut short in the middle of it: from 0 s to 1.5 s, then from 2 s
        let change = Change { quiet: vec![(36_000, 54_000)], ..Default::default() };
        trim_to(&from, &to, &[(0, 45_000), (60_000, 90_000)], &[], &change, &Job::default()).unwrap();
        let pcm = unpacked(&to);
        assert!(loudness(&pcm, 0.05, 1.15).0 > 0.35, "{:?}", loudness(&pcm, 0.05, 1.15));
        assert!(loudness(&pcm, 1.21, 1.49).1 < 0.01, "{:?}", loudness(&pcm, 1.21, 1.49));
        assert!(loudness(&pcm, 1.55, 2.4).0 > 0.35, "{:?}", loudness(&pcm, 1.55, 2.4));
        // nothing muted, but a part that ends at another pace and is followed by one at its
        // own: from 0 s to 1 s, then 1 s to 1.5 s twice as fast (a quarter of a second), then
        // from 2 s on; the sound goes on into the second part without a dip
        let change = Change { pace: vec![((30_000, 45_000), 200)], ..Default::default() };
        trim_to(&from, &to, &[(0, 45_000), (60_000, 90_000)], &[], &change, &Job::default()).unwrap();
        let pcm = unpacked(&to);
        assert!((pcm.len() / crate::sound::CHANNELS).abs_diff(crate::sound::RATE as usize * 9 / 4) <= crate::sound::FRAME, "{}", pcm.len());
        assert!(loudness(&pcm, 0.05, 2.2).0 > 0.3, "{:?}", loudness(&pcm, 0.05, 2.2));
        tidy(&from);
    }

    #[test]
    fn the_sound_that_is_played_is_silent_where_it_is_muted_and_fades_at_its_edges() {
        use crate::sound::{CHANNELS, RATE};
        let from = temp("hushed");
        record_tone(&from);
        let (movie, file) = Movie::open(&from).unwrap();
        let mut sound = crate::player::Sound::new(&movie, file);
        // from the first second to the second
        sound.hush(vec![(RATE, 2 * RATE)]);
        sound.go(0);
        let pcm = sound.take(3 * RATE as usize, u64::MAX);
        assert!(loudness(&pcm, 0.05, 0.98).0 > 0.35);
        assert!(loudness(&pcm, 1.0, 2.0).1 == 0.0);
        assert!(loudness(&pcm, 2.02, 2.95).0 > 0.35);
        // half way into the fade it is about half as loud as it was
        let fade = crate::player::FADE as usize;
        let around = |at: usize| pcm[(at - 30) * CHANNELS..(at + 30) * CHANNELS].iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let half = around(RATE as usize - fade / 2);
        assert!(half > 0.15 && half < 0.35, "{half}");
        tidy(&from);
    }

    /// How often a second the left channel goes through nought upwards, from `a` to `b`
    /// seconds.
    fn pitch(pcm: &[f32], a: f32, b: f32) -> f32 {
        use crate::sound::{CHANNELS, RATE};
        let second = |s: f32| ((s * RATE as f32) as usize * CHANNELS).min(pcm.len());
        let left: Vec<f32> = pcm[second(a)..second(b)].chunks(CHANNELS).map(|c| c[0]).collect();
        left.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32 / (b - a)
    }

    #[test]
    fn a_voice_said_anew_is_heard_in_the_place_of_the_sound_of_its_piece_also_at_another_pace() {
        use crate::sound::{CHANNELS, RATE};
        let from = temp("voiced");
        let to = from.with_file_name("voiced-cut.mp4");
        record_tone(&from);
        // a higher, softer tone said over 1.2 s to 1.8 s
        let said: Vec<f32> = (0..RATE * 6 / 10).flat_map(|n| [0.3 * (std::f32::consts::TAU * 880.0 * n as f32 / RATE as f32).sin(); CHANNELS]).collect();
        let voices = vec![crate::player::Dubbed { span: (36_000, 54_000), at: 36_000, pcm: std::sync::Arc::new(said) }];
        let change = Change { quiet: vec![(36_000, 54_000)], voices: voices.clone(), ..Default::default() };
        trim_to(&from, &to, &[(0, 90_000)], &[], &change, &Job::default()).unwrap();
        let pcm = unpacked(&to);
        assert!((pitch(&pcm, 0.1, 1.1) - 440.0).abs() < 10.0, "{}", pitch(&pcm, 0.1, 1.1));
        assert!((pitch(&pcm, 1.25, 1.75) - 880.0).abs() < 10.0, "{}", pitch(&pcm, 1.25, 1.75));
        let (low, high) = loudness(&pcm, 1.25, 1.75);
        assert!(low > 0.25 && high < 0.35, "{low} {high}");
        assert!((pitch(&pcm, 1.9, 2.9) - 440.0).abs() < 10.0, "{}", pitch(&pcm, 1.9, 2.9));
        // in a part played twice as fast, from 1 s to 2 s: the voice is from 1.1 s to 1.4 s,
        // in its own tone
        let change = Change { pace: vec![((30_000, 60_000), 200)], ..change };
        trim_to(&from, &to, &[(0, 90_000)], &[], &change, &Job::default()).unwrap();
        let pcm = unpacked(&to);
        assert!((pitch(&pcm, 1.13, 1.37) - 880.0).abs() < 25.0, "{}", pitch(&pcm, 1.13, 1.37));
        assert!(loudness(&pcm, 1.13, 1.37).0 > 0.2, "{:?}", loudness(&pcm, 1.13, 1.37));
        tidy(&from);
    }

    #[test]
    fn a_recording_saved_with_its_sound_off_has_no_sound() {
        let from = temp("silent");
        let to = from.with_file_name("silent-cut.mp4");
        record_tone(&from);
        trim_to(&from, &to, &[(0, 60_000)], &[], &Change { silent: true, ..Default::default() }, &Job::default()).unwrap();
        let (movie, _) = Movie::open(&to).unwrap();
        assert!(movie.track.sound.is_none() && movie.sound.is_empty());
        assert_eq!(movie.pictures.len(), 20);
        tidy(&from);
    }

    #[test]
    fn a_stretch_at_another_pace_is_heard_as_long_as_it_takes_in_its_own_tone() {
        use crate::sound::{CHANNELS, FRAME, RATE};
        let from = temp("tone");
        let to = from.with_file_name("paced.mp4");
        record_tone(&from);
        // most of the second second twice as fast, most of the half after it half as fast,
        // and the rest as it was, the paces changing between two packets of sound
        let change = Change { pace: vec![((30_500, 61_300), 200), ((61_300, 74_100), 50)], ..Default::default() };
        trim_to(&from, &to, &[(0, 90_000)], &[], &change, &Job::default()).unwrap();
        let (movie, file) = Movie::open(&to).unwrap();
        let length = movie.sound.iter().map(|p| p.duration as u64).sum::<u64>();
        assert!(length.abs_diff(139_840) <= FRAME as u64, "{length}");
        let mut sound = crate::player::Sound::new(&movie, file);
        sound.go(0);
        let pcm = sound.take(139_840, u64::MAX);
        // as loud as it was all along, also where the stretches meet, and as high in each
        let second = |s: f32| (s * RATE as f32) as usize * CHANNELS;
        for (a, b) in [(0.05, 1.0), (1.0, 1.5), (1.5, 2.4), (2.4, 2.87)] {
            let stretch = &pcm[second(a)..second(b)];
            let loudest = stretch.chunks(RATE as usize / 50 * CHANNELS).map(|c| c.iter().fold(0.0f32, |m, s| m.max(s.abs()))).fold(1.0f32, f32::min);
            assert!(loudest > 0.35, "from {a} s: {loudest}");
            let rose = stretch.chunks_exact(CHANNELS).map(|s| s[0]).collect::<Vec<_>>().windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32 / (b - a);
            assert!((rose - 440.0).abs() < 10.0, "from {a} s: {rose} a second");
        }
        tidy(&from);
    }
}
