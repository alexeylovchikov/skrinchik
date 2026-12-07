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

use crate::codec::{Decoder, Encoder, Yuv};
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

/// Writes the part of the recording `from` between the times `start` and `end` (in units of
/// its track) to the new file `to`. The picture on the screen at `start` is the first one of
/// the new recording, and the one on the screen just before `end` its last.
pub fn trim(from: &Path, to: &Path, start: u64, end: u64, job: &Job) -> Result<(Summary, How), Failed> {
    trim_as(from, to, start, end, job, true)
}

/// As [`trim`]; without `join`, pictures encoded anew are never followed by copied ones.
fn trim_as(from: &Path, to: &Path, start: u64, end: u64, job: &Job, join: bool) -> Result<(Summary, How), Failed> {
    let tmp = unfinished(to);
    let done = cut(from, &tmp, start, end, job, join).and_then(|done| {
        // called off while the file was being finished, which is not stopped half-way
        if job.cancel.load(Ordering::Relaxed) {
            return Err(Failed::Cancelled);
        }
        std::fs::rename(&tmp, to).map(|()| done).map_err(Failed::from)
    });
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::remove_file(tmp.with_extension("mp4.part"));
    }
    done
}

fn cut(from: &Path, to: &Path, start: u64, end: u64, job: &Job, join: bool) -> Result<(Summary, How), Failed> {
    let (movie, mut file) = Movie::open(from).map_err(|e| match e {
        Unreadable::Io(e) => Failed::Other(e.to_string()),
        Unreadable::Foreign(what) => Failed::Other(what.into()),
        Unreadable::Empty => Failed::Other("the recording holds no pictures".into()),
    })?;
    let end = end.min(movie.length());
    if start >= end {
        return Err(Failed::Other("nothing is left of the recording".into()));
    }
    let pictures = &movie.pictures;
    let (first, last) = (movie.at_time(start), movie.at_time(end - 1));
    job.total.store((last - first + 1) as u64, Ordering::Relaxed);
    // when a picture of the old recording is shown in the new one
    let time = |i: usize| pictures[i].time.max(start) - start;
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

    let mut writer = None;
    let (mut copy_from, mut how) = (first, How::Copied);
    if !pictures[first].key {
        // the pictures up to the next key picture are decoded, from the key picture before
        // them, and encoded anew
        let mut decoder = Decoder::new(&movie.track.sps, &movie.track.pps)?;
        let (mut encoder, mut yuv) = (None, Yuv::default());
        let mut until = (first + 1..=last).find(|i| pictures[*i].key).unwrap_or(last + 1);
        how = How::Joined;
        let mut i = movie.key_before(first);
        while i < until {
            read(i, &mut data)?;
            let picture = decoder.decode(&data, pictures[i].key)?.ok_or_else(|| "the decoder gave no picture".to_string())?;
            if i >= first {
                let planes = picture.planes().ok_or_else(|| "the decoder gave a picture that is not whole".to_string())?;
                if (planes.width as u32, planes.height as u32) != (movie.track.width, movie.track.height) {
                    return Err(Failed::Other("the pictures are not of the size the recording says".into()));
                }
                planes.copy_to(&mut yuv);
                let enc = match &mut encoder {
                    Some(e) => e,
                    None => encoder.insert(Encoder::new(yuv.width, yuv.height, 30.0)?),
                };
                // a key picture where the recording had one, so that going to a place in
                // the new recording is as quick as in the old
                let packet = enc.encode(&yuv, movie.millis(time(i)), i == first || pictures[i].key)?.ok_or_else(|| "the encoder left a picture out".to_string())?;
                let w = match &mut writer {
                    Some(w) => w,
                    None => {
                        let (sps, pps) = enc.parameter_sets().ok_or_else(|| "the encoder gave no parameter sets".to_string())?;
                        // copied pictures can follow only if the encoder describes its
                        // stream just as the recording does
                        if !join || sps != movie.track.sps || pps != movie.track.pps {
                            (until, how) = (last + 1, How::Encoded);
                        }
                        let track = Track { sps: sps.to_vec(), pps: pps.to_vec(), created, ..movie.track.clone() };
                        writer.insert(Writer::create(to, track)?)
                    }
                };
                w.push(&packet.data, time(i), packet.key)?;
                job.done.fetch_add(1, Ordering::Relaxed);
            }
            i += 1;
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
    let summary = writer.take().ok_or_else(|| "nothing was written".to_string())?.finish(end - start)?;
    Ok((summary, how))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::tests::{END, KEY_EVERY, TICKS, grey, record};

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
        let (summary, how) = trim(&from, &to, 5010, 7500, &job).unwrap();
        assert_eq!(how, How::Copied);
        assert_eq!(listed(&to), [(4, 0, 990, true), (5, 990, 1000, false), (6, 1990, 500, false)]);
        assert_eq!((summary.pictures, summary.millis), (3, 83));
        assert_eq!((job.done.load(Ordering::Relaxed), job.total.load(Ordering::Relaxed)), (3, 3));
        // inside the time of the fourth picture to the end, and past it
        assert_eq!(trim(&from, &to, 5400, 999_999, &Job::default()).unwrap().1, How::Copied);
        assert_eq!(listed(&to), [(4, 0, 600, true), (5, 600, 1000, false), (6, 1600, 1000, false), (7, 2600, 1500, true)]);
        // the whole of it: the same pictures at the same times
        trim(&from, &to, 0, 9500, &Job::default()).unwrap();
        assert_eq!(listed(&to), listed(&from));
        // from the very time a key picture comes at, to the very time the next picture does
        assert_eq!(trim(&from, &to, 5000, 7000, &Job::default()).unwrap().1, How::Copied);
        assert_eq!(listed(&to), [(4, 0, 1000, true), (5, 1000, 1000, false)]);
        // one picture, and that not whole
        trim(&from, &to, 8400, 9000, &Job::default()).unwrap();
        assert_eq!(listed(&to), [(7, 0, 600, true)]);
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
        assert_eq!(trim(&from, &to, 5100, 7200, &Job::default()).unwrap().1, How::Copied);
        assert_eq!(listed(&to), [(4, 0, 900, true), (5, 900, 1000, false), (6, 1900, 200, false)]);
        // and the cut can be cut again
        let again = from.with_file_name("again.mp4");
        trim(&to, &again, 0, 1200, &Job::default()).unwrap();
        assert_eq!(listed(&again), [(4, 0, 900, true), (5, 900, 300, false)]);
        tidy(&from);
    }

    #[test]
    fn a_cut_that_fails_or_is_called_off_leaves_no_file() {
        let from = temp("fails");
        let to = from.with_file_name("cut.mp4");
        record_plain(&from, true);
        // nothing between the two times
        assert!(matches!(trim(&from, &to, 6000, 6000, &Job::default()), Err(Failed::Other(_))));
        assert!(matches!(trim(&from, &to, 12_000, 15_000, &Job::default()), Err(Failed::Other(_))));
        // called off
        let job = Job::default();
        job.cancel.store(true, Ordering::Relaxed);
        assert!(matches!(trim(&from, &to, 0, 9500, &job), Err(Failed::Cancelled)));
        // not a recording, and no file at all
        assert!(matches!(trim(&to.with_file_name("none.mp4"), &to, 0, 3000, &Job::default()), Err(Failed::Other(_))));
        // a start between key pictures needs the codec, and the bytes of this test are no
        // video: whichever of the two stops it, nothing is left behind
        assert!(matches!(trim(&from, &to, 1200, 9000, &Job::default()), Err(Failed::Other(_))));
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

    /// The cuts below are made with the real library:
    /// `SKRINCHIK_DATA_DIR=<folder with codecs/> cargo test trim -- --ignored`.
    #[test]
    #[ignore]
    fn a_cut_that_starts_between_key_pictures_shows_the_same_pictures() {
        let from = temp("joined");
        let to = from.with_file_name("cut.mp4");
        record(&from, 320, 240);
        // a thirtieth of a second is a thousand units
        let units = |tick: u64| tick * 1000;
        // from the start of picture `first` (or `into` thirtieths into its time) to the end
        // of picture `last` (or so many thirtieths before it)
        let cases: [(usize, u64, usize, u64); 9] = [
            // inside the second for which the fourth picture stays, to the end
            (3, 10, 13, 0),
            // one picture before a key picture
            (4, 0, 13, 0),
            (9, 0, 12, 0),
            // in the last stretch between key pictures
            (11, 0, 13, 2),
            // start and end between the same two key pictures
            (6, 0, 8, 0),
            (1, 0, 3, 20),
            // one picture, and that not whole
            (8, 5, 8, 5),
            // the end inside the second for which the ninth picture stays
            (2, 0, 8, 12),
            (7, 0, 10, 0),
        ];
        for join in [true, false] {
            for (first, into, last, short) in cases {
                let start = TICKS[first] + into;
                let end = TICKS.get(last + 1).copied().unwrap_or(END) - short;
                let (summary, how) = trim_as(&from, &to, units(start), units(end), &Job::default(), join).unwrap();
                let got = watched(&to);
                assert_eq!(how, if !join { How::Encoded } else { How::Joined }, "{first}+{into}..{last}-{short}");
                assert_eq!(got.len(), last - first + 1, "{first}+{into}..{last}-{short}: {got:?}");
                assert_eq!(summary.pictures, got.len());
                for (n, (shade, time, duration, key)) in got.iter().enumerate() {
                    let i = first + n;
                    let what = format!("picture {i} of {first}+{into}..{last}-{short}, join {join}: {got:?}");
                    assert!(shade.abs_diff(grey(i)) <= 6, "{what}");
                    let (from_tick, to_tick) = (TICKS[i].max(start), TICKS.get(i + 1).copied().unwrap_or(END).min(end));
                    assert_eq!((*time, *duration as u64), ((from_tick - start) * 1000, (to_tick - from_tick) * 1000), "{what}");
                    assert_eq!(*key, n == 0 || i % KEY_EVERY == 0, "{what}");
                }
                assert_eq!(summary.millis, (end - start) * 1000 / 30);
            }
        }
        // a start on a key picture needs no encoding, whatever the end
        assert_eq!(trim(&from, &to, units(TICKS[5]), units(TICKS[12]), &Job::default()).unwrap().1, How::Copied);
        assert_eq!(watched(&to).iter().map(|p| p.3).collect::<Vec<_>>(), [true, false, false, false, false, true, false]);
        // a cut of a cut
        trim(&from, &to, units(TICKS[3] + 10), units(TICKS[12]), &Job::default()).unwrap();
        let again = from.with_file_name("again.mp4");
        // its first picture stays for twenty thirtieths of a second, and the next for one
        let (_, how) = trim(&to, &again, units(20), units(9999), &Job::default()).unwrap();
        assert_eq!(how, How::Joined);
        assert_eq!(watched(&again).len(), 8);
        assert_eq!(files(to.parent().unwrap()), ["again.mp4", "cut.mp4", "recording.mp4"]);
        tidy(&from);
    }

    /// Cuts the file `SKRINCHIK_TEST_MOVIE` from and to the thousandths of a second given
    /// as `SKRINCHIK_TEST_CUT=start,end` into `SKRINCHIK_TEST_OUT`, to be looked at with
    /// another program.
    #[test]
    #[ignore]
    fn cuts_a_file() {
        let Ok(movie) = std::env::var("SKRINCHIK_TEST_MOVIE") else { return };
        let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
        let cut = var("SKRINCHIK_TEST_CUT");
        let (start, end) = cut.split_once(',').unwrap();
        let join = std::env::var_os("SKRINCHIK_TEST_ENCODE_ALL").is_none();
        let units = |millis: &str| Movie::open(Path::new(&movie)).unwrap().0.units(millis.parse().unwrap());
        let (summary, how) = trim_as(Path::new(&movie), Path::new(&var("SKRINCHIK_TEST_OUT")), units(start), units(end), &Job::default(), join).unwrap();
        println!("cut: {how:?}, {} pictures, {} ms, {} bytes", summary.pictures, summary.millis, summary.bytes);
    }
}
