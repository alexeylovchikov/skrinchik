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

use crate::codec::{Decoder, Encoder, Yuv};
use crate::cuts::{Part, merged};
use crate::movie::{Movie, Unreadable};
use crate::mp4::{Summary, Track, Writer};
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
pub fn trim(from: &Path, to: &Path, parts: &[Part], job: &Job) -> Result<(Summary, How), Failed> {
    trim_as(from, to, parts, job, Way::Join)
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

fn trim_as(from: &Path, to: &Path, parts: &[Part], job: &Job, way: Way) -> Result<(Summary, How), Failed> {
    let tmp = unfinished(to);
    let clear = || {
        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::remove_file(tmp.with_extension("mp4.part"));
    };
    let mut done = cut(from, &tmp, parts, job, way);
    if matches!(done, Err(Stopped::Differs)) {
        // from the beginning once more: copies may be written already
        clear();
        job.done.store(0, Ordering::Relaxed);
        done = cut(from, &tmp, parts, job, Way::Encode);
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

fn cut(from: &Path, to: &Path, parts: &[Part], job: &Job, way: Way) -> Result<(Summary, How), Stopped> {
    let (movie, mut file) = Movie::open(from).map_err(|e| match e {
        Unreadable::Io(e) => Failed::Other(e.to_string()),
        Unreadable::Foreign(what) => Failed::Other(what.into()),
        Unreadable::Empty => Failed::Other("the recording holds no pictures".into()),
    })?;
    let pictures = &movie.pictures;
    // each part with its first and its last picture
    let kept: Vec<(u64, u64, usize, usize)> = merged(parts, movie.length()).into_iter().map(|(start, end)| (start, end, movie.at_time(start), movie.at_time(end - 1))).collect();
    if kept.is_empty() {
        return Err(Failed::Other("nothing is left of the recording".into()).into());
    }
    job.total.store(kept.iter().map(|k| (k.3 - k.2 + 1) as u64).sum(), Ordering::Relaxed);
    let created = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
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
    let (mut writer, mut decoder, mut encoder, mut yuv) = (None, None, None, Yuv::default());
    let (mut how, mut compared) = (How::Copied, false);
    // how long the parts written so far are: where the next one starts in the new recording
    let mut written = 0;
    for (start, end, first, last) in kept {
        // when a picture of the old recording is shown in the new one
        let time = |i: usize| written + pictures[i].time.max(start) - start;
        let mut copy_from = first;
        if !join || !pictures[first].key {
            // the pictures up to the next key picture are decoded, from the key picture
            // before them, and encoded anew; with no copies to follow, all of the part is
            let until = if join { (first + 1..=last).find(|i| pictures[*i].key).unwrap_or(last + 1) } else { last + 1 };
            how = if join { How::Joined } else { How::Encoded };
            let dec = match &mut decoder {
                Some(d) => d,
                None => decoder.insert(Decoder::new(&movie.track.sps, &movie.track.pps)?),
            };
            for i in movie.key_before(first)..until {
                read(i, &mut data)?;
                let picture = dec.decode(&data, pictures[i].key)?.ok_or_else(|| "the decoder gave no picture".to_string())?;
                if i < first {
                    continue;
                }
                let planes = picture.planes().ok_or_else(|| "the decoder gave a picture that is not whole".to_string())?;
                if (planes.width as u32, planes.height as u32) != (movie.track.width, movie.track.height) {
                    return Err(Failed::Other("the pictures are not of the size the recording says".into()).into());
                }
                planes.copy_to(&mut yuv);
                let enc = match &mut encoder {
                    Some(e) => e,
                    None => encoder.insert(Encoder::new(yuv.width, yuv.height, 30.0)?),
                };
                // a key picture to start the part with, and one where the recording had
                // one, so that going to a place in the new recording is as quick as in the old
                let packet = enc.encode(&yuv, movie.millis(time(i)), i == first || pictures[i].key)?.ok_or_else(|| "the encoder left a picture out".to_string())?;
                let (sps, pps) = enc.parameter_sets().ok_or_else(|| "the encoder gave no parameter sets".to_string())?;
                if join && !std::mem::replace(&mut compared, true) && (way == Way::Distrust || sps != movie.track.sps || pps != movie.track.pps) {
                    // copied pictures can come before and after these only if the encoder
                    // describes its stream just as the recording does
                    return Err(Stopped::Differs);
                }
                let w = match &mut writer {
                    Some(w) => w,
                    None => writer.insert(Writer::create(to, Track { sps: sps.to_vec(), pps: pps.to_vec(), created, ..movie.track.clone() })?),
                };
                w.push(&packet.data, time(i), packet.key)?;
                job.done.fetch_add(1, Ordering::Relaxed);
            }
            copy_from = until;
        }
        let w = match &mut writer {
            Some(w) => w,
            None => writer.insert(Writer::create(to, Track { created, ..movie.track.clone() })?),
        };
        for i in copy_from..=last {
            read(i, &mut data)?;
            w.push(&data, time(i), pictures[i].key)?;
            job.done.fetch_add(1, Ordering::Relaxed);
        }
        written += end - start;
    }
    let summary = writer.take().ok_or_else(|| "nothing was written".to_string())?.finish(written)?;
    Ok((summary, how))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::tests::{END, KEY_EVERY, TICKS, grey, record};

    /// One part of a recording, from `start` to `end`.
    fn trim_one(from: &Path, to: &Path, start: u64, end: u64, job: &Job) -> Result<(Summary, How), Failed> {
        trim(from, to, &[(start, end)], job)
    }

    fn track() -> Track {
        Track { width: 640, height: 360, timescale: 30000, sps: vec![0x67, 66, 0xc0, 31, 1, 2, 3], pps: vec![0x68, 1, 2], created: 1_800_000_000 }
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
        let (summary, how) = trim(&from, &to, &[(0, 1500), (5000, 6500), (8000, 9000)], &Job::default()).unwrap();
        assert_eq!(how, How::Copied);
        assert_eq!(listed(&to), [(1, 0, 1000, true), (2, 1000, 500, false), (4, 1500, 1000, true), (5, 2500, 500, false), (7, 3000, 1000, true)]);
        assert_eq!((summary.pictures, summary.millis), (5, 133));
        // in any order, with parts that overlap or hold nothing
        trim(&from, &to, &[(8000, 9000), (5000, 6000), (0, 1500), (5500, 6500), (700, 700), (1000, 1200)], &Job::default()).unwrap();
        assert_eq!(listed(&to).len(), 5);
        // parts that touch are one part: nothing is taken out between them
        trim(&from, &to, &[(0, 2500), (2500, 6000), (6000, 9500)], &Job::default()).unwrap();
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
        assert_eq!(trim(&from, &parts, &[(0, 1500), (5000, 7000)], &Job::default()).unwrap().1, How::Copied);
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
        assert!(matches!(trim(&from, &to, &[], &Job::default()), Err(Failed::Other(_))));
        assert!(matches!(trim(&from, &to, &[(3000, 2000), (9500, 9900)], &Job::default()), Err(Failed::Other(_))));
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

    /// The pictures of a recording made by `record`: which grey each one shows, its time in
    /// thirtieths of a second (times a thousand), its duration and whether it is a key one.
    fn watched(path: &Path) -> Vec<(u8, u64, u32, bool)> {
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
                (out[h / 2 * w + w / 2].r(), p.time, p.duration, p.key)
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
                let (summary, how) = trim_as(&from, &to, &units(parts), &Job::default(), way).unwrap();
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
        trim(&from, &to, &units(&[(1, 70)]), &Job::default()).unwrap();
        let whole = watched(&to);
        for parts in [vec![(1, 35), (35, 70)], vec![(40, 70), (1, 35), (30, 50)], vec![(1, 2), (2, 36), (36, 37), (37, 70)]] {
            assert_eq!(trim(&from, &to, &units(&parts), &Job::default()).unwrap().1, How::Joined);
            assert_eq!(watched(&to), whole, "{parts:?}");
        }
        // a cut of a cut: of the third to the seventh picture and the tenth to the last, the
        // fourth to the sixth and the last three
        trim(&from, &to, &units(&[(2, 36), (67, 72)]), &Job::default()).unwrap();
        let again = from.with_file_name("again.mp4");
        let (_, how) = trim(&to, &again, &units(&[(1, 33), (36, 39)]), &Job::default()).unwrap();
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

    /// Writes the parts of the file `SKRINCHIK_TEST_MOVIE` given in thousandths of a second
    /// as `SKRINCHIK_TEST_CUT=start,end;start,end` into `SKRINCHIK_TEST_OUT`, to be looked
    /// at with another program.
    #[test]
    #[ignore]
    fn cuts_a_file() {
        let Ok(movie) = std::env::var("SKRINCHIK_TEST_MOVIE") else { return };
        let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
        let (source, _) = Movie::open(Path::new(&movie)).unwrap();
        let parts: Vec<Part> = var("SKRINCHIK_TEST_CUT").split(';').map(|p| p.split_once(',').unwrap()).map(|(a, b)| (source.units(a.parse().unwrap()), source.units(b.parse().unwrap()))).collect();
        let way = match (std::env::var_os("SKRINCHIK_TEST_ENCODE_ALL"), std::env::var_os("SKRINCHIK_TEST_DISTRUST")) {
            (Some(_), _) => Way::Encode,
            (None, Some(_)) => Way::Distrust,
            (None, None) => Way::Join,
        };
        let (summary, how) = trim_as(Path::new(&movie), Path::new(&var("SKRINCHIK_TEST_OUT")), &parts, &Job::default(), way).unwrap();
        println!("cut: {how:?}, {} pictures, {} ms, {} bytes", summary.pictures, summary.millis, summary.bytes);
    }
}
