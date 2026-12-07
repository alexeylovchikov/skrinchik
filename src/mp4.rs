//! Writing an MP4 file with one H.264 video track.
//!
//! While a recording goes on, the file is written in fragments, each one whole in itself: if
//! the program or the computer stops half-way, what was written up to the last fragment still
//! plays. When the recording ends well, the file is written once more in the plain layout,
//! with the table of contents in front, which every player and every site that takes video
//! understands and can start playing at once.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// What the track is: the size of the pictures, how time is counted and the two parameter
/// sets of the H.264 stream, without start codes.
#[derive(Clone)]
pub struct Track {
    pub width: u32,
    pub height: u32,
    /// Units of time in a second.
    pub timescale: u32,
    pub sps: Vec<u8>,
    pub pps: Vec<u8>,
    /// When the recording was started, in seconds since 1970.
    pub created: u64,
}

/// Where the mouse pointer is in a picture: its point (the tip of an arrow) in pixels of the
/// picture, or nothing when it is not on the picture.
pub type Spot = Option<(i16, i16)>;

/// The name of the box that says where the pointer is in each picture of the heading that
/// follows it: a `uuid` box with these sixteen bytes, then a count and, for each picture, two
/// numbers of sixteen bits, across and down. [`SPOT_AWAY`] twice is a pointer that is not
/// there. Players pass over a box they do not know.
pub const SPOTS_BOX: [u8; 16] = [0x7b, 0xcf, 0x76, 0x2d, 0xc0, 0xda, 0x4e, 0xa9, 0xab, 0xf6, 0xc6, 0x5b, 0x24, 0x7a, 0xf0, 0xb3];
pub const SPOT_AWAY: i16 = i16::MIN;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Sample {
    size: u32,
    duration: u32,
    key: bool,
}

struct Pending {
    data: Vec<u8>,
    time: u64,
    key: bool,
    spot: Spot,
}

/// The file of a recording that is going on.
pub struct Writer {
    path: PathBuf,
    file: File,
    track: Track,
    /// Every picture written to the file so far.
    samples: Vec<Sample>,
    /// Where their bytes lie in the file: a start and a length for each fragment.
    spans: Vec<(u64, u64)>,
    /// The length of the file so far.
    pos: u64,
    /// The fragment being gathered: its pictures and their bytes.
    fragment: Vec<Sample>,
    data: Vec<u8>,
    /// When the fragment being gathered starts, counted from the start of the recording.
    fragment_time: u64,
    /// The newest picture: how long it is shown is known only when the next one comes.
    last: Option<Pending>,
    seq: u32,
    /// Where the pointer is in every picture written so far and in those of the fragment
    /// being gathered, if the file is to say that.
    spots: Option<(Vec<Spot>, Vec<Spot>)>,
}

/// What a finished recording came to.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub millis: u64,
    pub bytes: u64,
    pub pictures: usize,
}

impl Writer {
    pub fn create(path: &Path, track: Track) -> io::Result<Writer> {
        let mut file = File::create(path)?;
        let mut head = Vec::new();
        ftyp(&mut head, true);
        moov(&mut head, &track, &[], None);
        file.write_all(&head)?;
        Ok(Writer { path: path.to_path_buf(), file, track, samples: Vec::new(), spans: Vec::new(), pos: head.len() as u64, fragment: Vec::new(), data: Vec::new(), fragment_time: 0, last: None, seq: 0, spots: None })
    }

    /// Adds a picture: its NAL units, each with its length in four bytes in front, and the
    /// time it is shown at, in units of the track counted from the first picture. The first
    /// picture must be a key one; times must grow.
    pub fn push(&mut self, data: &[u8], time: u64, key: bool) -> io::Result<()> {
        if let Some(p) = self.last.take() {
            let duration = time.saturating_sub(p.time).max(1);
            self.add(p, duration);
        }
        // a fragment starts with a key picture, so that each can be played on its own
        if key && !self.fragment.is_empty() {
            self.flush()?;
        }
        self.last = Some(Pending { data: data.to_vec(), time, key, spot: None });
        Ok(())
    }

    /// Makes the file say where the pointer is in each of its pictures. It is asked for
    /// before the first picture is added.
    pub fn tell_pointer(&mut self) {
        if self.samples.is_empty() && self.fragment.is_empty() && self.last.is_none() {
            self.spots = Some((Vec::new(), Vec::new()));
        }
    }

    /// Says where the pointer is in the picture that was added last.
    pub fn pointer(&mut self, spot: Spot) {
        if let Some(p) = &mut self.last {
            p.spot = spot;
        }
    }

    fn add(&mut self, p: Pending, duration: u64) {
        if let Some((_, fragment)) = &mut self.spots {
            fragment.push(p.spot);
        }
        self.fragment.push(Sample { size: p.data.len() as u32, duration: duration.min(u32::MAX as u64) as u32, key: p.key });
        self.data.extend_from_slice(&p.data);
    }

    /// Writes the fragment being gathered to the file.
    fn flush(&mut self) -> io::Result<()> {
        if self.fragment.is_empty() {
            return Ok(());
        }
        self.seq += 1;
        let mut out = Vec::with_capacity(self.data.len() + 20 * self.fragment.len() + 160);
        if let Some((all, fragment)) = &mut self.spots {
            spots(&mut out, fragment);
            all.append(fragment);
        }
        moof(&mut out, self.seq, self.fragment_time, &self.fragment);
        let payload = out.len() as u64 + 8;
        out.u32(self.data.len() as u32 + 8);
        out.extend_from_slice(b"mdat");
        out.extend_from_slice(&self.data);
        self.file.write_all(&out)?;
        self.spans.push((self.pos + payload, self.data.len() as u64));
        self.pos += out.len() as u64;
        self.fragment_time += self.fragment.iter().map(|s| s.duration as u64).sum::<u64>();
        self.samples.append(&mut self.fragment);
        self.data.clear();
        Ok(())
    }

    /// How much of the file is written so far.
    pub fn bytes(&self) -> u64 {
        self.pos + self.data.len() as u64
    }

    /// Ends the recording at `end` (the time the last picture stops being shown) and writes
    /// the file in its plain layout. If that last step fails, for want of room on the disk
    /// say, the file stays as it was written, in fragments, and still plays.
    pub fn finish(mut self, end: u64) -> io::Result<Summary> {
        if let Some(p) = self.last.take() {
            let duration = end.saturating_sub(p.time).max(1);
            self.add(p, duration);
        }
        self.flush()?;
        if self.samples.is_empty() {
            drop(self.file);
            let _ = std::fs::remove_file(&self.path);
            return Err(io::Error::other("nothing was recorded"));
        }
        self.file.sync_all()?;
        let total: u64 = self.samples.iter().map(|s| s.duration as u64).sum();
        let millis = total * 1000 / self.track.timescale.max(1) as u64;
        let pictures = self.samples.len();
        let part = self.path.with_extension("mp4.part");
        let bytes = match self.rewrite(&part).and_then(|n| std::fs::rename(&part, &self.path).map(|()| n)) {
            Ok(n) => n,
            Err(_) => {
                let _ = std::fs::remove_file(&part);
                self.pos
            }
        };
        Ok(Summary { millis, bytes, pictures })
    }

    /// Writes the same pictures to `to` in the plain layout; its length.
    fn rewrite(&mut self, to: &Path) -> io::Result<u64> {
        let payload: u64 = self.spans.iter().map(|s| s.1).sum();
        let mut head = Vec::new();
        ftyp(&mut head, false);
        // the table of contents says where the pictures start, which depends on its own
        // length: it is built once to measure it and once more with the right number
        if let Some((all, _)) = &self.spots {
            spots(&mut head, all);
        }
        let before = head.len() as u64;
        let mut probe = Vec::new();
        moov(&mut probe, &self.track, &self.samples, Some(0));
        let long = payload + 8 > u32::MAX as u64;
        let start = before + probe.len() as u64 + if long { 16 } else { 8 };
        moov(&mut head, &self.track, &self.samples, Some(start));
        if long {
            head.u32(1);
            head.extend_from_slice(b"mdat");
            head.u64(payload + 16);
        } else {
            head.u32(payload as u32 + 8);
            head.extend_from_slice(b"mdat");
        }
        let mut out = io::BufWriter::with_capacity(1 << 20, File::create(to)?);
        out.write_all(&head)?;
        let mut from = File::open(&self.path)?;
        for &(at, len) in &self.spans {
            from.seek(SeekFrom::Start(at))?;
            if io::copy(&mut (&mut from).take(len), &mut out)? != len {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
        }
        let file = out.into_inner().map_err(|e| e.into_error())?;
        file.sync_all()?;
        Ok(head.len() as u64 + payload)
    }
}

// ------------------------------------------------------------ boxes

trait Put {
    fn u16(&mut self, v: u16);
    fn u32(&mut self, v: u32);
    fn u64(&mut self, v: u64);
    fn zeros(&mut self, n: usize);
}

impl Put for Vec<u8> {
    fn u16(&mut self, v: u16) {
        self.extend_from_slice(&v.to_be_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.extend_from_slice(&v.to_be_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.extend_from_slice(&v.to_be_bytes());
    }
    fn zeros(&mut self, n: usize) {
        self.resize(self.len() + n, 0);
    }
}

/// A box: its length, its four-letter name and what `body` writes.
fn boxed(out: &mut Vec<u8>, name: &[u8; 4], body: impl FnOnce(&mut Vec<u8>)) {
    let at = out.len();
    out.zeros(4);
    out.extend_from_slice(name);
    body(out);
    let len = (out.len() - at) as u32;
    out[at..at + 4].copy_from_slice(&len.to_be_bytes());
}

/// A box that starts with a version and flags.
fn full(out: &mut Vec<u8>, name: &[u8; 4], version: u8, flags: u32, body: impl FnOnce(&mut Vec<u8>)) {
    boxed(out, name, |out| {
        out.u32((version as u32) << 24 | flags);
        body(out);
    });
}

fn ftyp(out: &mut Vec<u8>, fragments: bool) {
    boxed(out, b"ftyp", |out| {
        let brands: &[&[u8; 4]] = if fragments { &[b"iso5", b"iso5", b"iso6", b"mp41"] } else { &[b"isom", b"isom", b"iso2", b"avc1", b"mp41"] };
        out.extend_from_slice(brands[0]);
        out.u32(0x200);
        for b in &brands[1..] {
            out.extend_from_slice(*b);
        }
    });
}

/// Where the pointer is in each picture of the heading that follows.
fn spots(out: &mut Vec<u8>, list: &[Spot]) {
    boxed(out, b"uuid", |out| {
        out.extend_from_slice(&SPOTS_BOX);
        out.u32(list.len() as u32);
        for spot in list {
            let (x, y) = spot.unwrap_or((SPOT_AWAY, SPOT_AWAY));
            out.u16(x as u16);
            out.u16(y as u16);
        }
    });
}

const MATRIX: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];

/// The table of contents. With `start` (where the bytes of the first picture lie in the file)
/// it lists `samples`, for the plain layout; without, it only describes the track and says
/// that the pictures follow in fragments.
fn moov(out: &mut Vec<u8>, t: &Track, samples: &[Sample], start: Option<u64>) {
    let total: u64 = samples.iter().map(|s| s.duration as u64).sum();
    // seconds since 1904, as the format counts them
    let created = t.created + 2_082_844_800;
    // long times take the 64-bit form of the three boxes that hold them
    let v: u8 = if total > u32::MAX as u64 || created > u32::MAX as u64 { 1 } else { 0 };
    let times = move |out: &mut Vec<u8>, timescale: Option<u32>, track: Option<u32>| {
        let put = |out: &mut Vec<u8>, x: u64| if v == 1 { out.u64(x) } else { out.u32(x as u32) };
        put(out, created);
        put(out, created);
        if let Some(ts) = timescale {
            out.u32(ts);
        }
        if let Some(id) = track {
            out.u32(id);
            out.u32(0);
        }
        put(out, total);
    };
    boxed(out, b"moov", |out| {
        full(out, b"mvhd", v, 0, |out| {
            times(out, Some(t.timescale), None);
            out.u32(0x10000);
            out.u16(0x100);
            out.zeros(10);
            MATRIX.iter().for_each(|m| out.u32(*m));
            out.zeros(24);
            out.u32(2);
        });
        boxed(out, b"trak", |out| {
            full(out, b"tkhd", v, 3, |out| {
                times(out, None, Some(1));
                out.zeros(16);
                MATRIX.iter().for_each(|m| out.u32(*m));
                out.u32(t.width << 16);
                out.u32(t.height << 16);
            });
            boxed(out, b"mdia", |out| {
                full(out, b"mdhd", v, 0, |out| {
                    times(out, Some(t.timescale), None);
                    // the language: undetermined
                    out.u16(0x55c4);
                    out.u16(0);
                });
                full(out, b"hdlr", 0, 0, |out| {
                    out.u32(0);
                    out.extend_from_slice(b"vide");
                    out.zeros(12);
                    out.extend_from_slice(b"VideoHandler\0");
                });
                boxed(out, b"minf", |out| {
                    full(out, b"vmhd", 0, 1, |out| out.zeros(8));
                    boxed(out, b"dinf", |out| {
                        full(out, b"dref", 0, 0, |out| {
                            out.u32(1);
                            full(out, b"url ", 0, 1, |_| {});
                        });
                    });
                    boxed(out, b"stbl", |out| stbl(out, t, samples, start));
                });
            });
        });
        if start.is_none() {
            boxed(out, b"mvex", |out| {
                full(out, b"trex", 0, 0, |out| {
                    out.u32(1);
                    out.u32(1);
                    out.zeros(12);
                });
            });
        }
    });
}

fn stbl(out: &mut Vec<u8>, t: &Track, samples: &[Sample], start: Option<u64>) {
    full(out, b"stsd", 0, 0, |out| {
        out.u32(1);
        boxed(out, b"avc1", |out| {
            out.zeros(6);
            out.u16(1);
            out.zeros(16);
            out.u16(t.width as u16);
            out.u16(t.height as u16);
            // 72 dots an inch both ways
            out.u32(0x48_0000);
            out.u32(0x48_0000);
            out.u32(0);
            out.u16(1);
            out.zeros(32);
            out.u16(0x18);
            out.u16(0xffff);
            boxed(out, b"avcC", |out| {
                let sps = &t.sps;
                let at = |i: usize| sps.get(i).copied().unwrap_or(0);
                out.extend_from_slice(&[1, at(1), at(2), at(3), 0xff, 0xe1]);
                out.u16(sps.len() as u16);
                out.extend_from_slice(sps);
                out.push(1);
                out.u16(t.pps.len() as u16);
                out.extend_from_slice(&t.pps);
                // the high profiles say the kind of picture once more: 4:2:0, eight bits
                if matches!(at(1), 100 | 110 | 122 | 144) {
                    out.extend_from_slice(&[0xfd, 0xf8, 0xf8, 0]);
                }
            });
            // the colours are those of HD video (BT.709), in the narrow range
            boxed(out, b"colr", |out| {
                out.extend_from_slice(b"nclx");
                out.u16(1);
                out.u16(1);
                out.u16(1);
                out.push(0);
            });
        });
    });
    // how long each picture is shown, runs of the same length counted together
    full(out, b"stts", 0, 0, |out| {
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for s in samples {
            match runs.last_mut() {
                Some((n, d)) if *d == s.duration => *n += 1,
                _ => runs.push((1, s.duration)),
            }
        }
        out.u32(runs.len() as u32);
        for (n, d) in runs {
            out.u32(n);
            out.u32(d);
        }
    });
    // the key pictures, which playing can start from
    if samples.iter().any(|s| !s.key) {
        full(out, b"stss", 0, 0, |out| {
            let keys: Vec<u32> = samples.iter().enumerate().filter(|(_, s)| s.key).map(|(i, _)| i as u32 + 1).collect();
            out.u32(keys.len() as u32);
            keys.iter().for_each(|k| out.u32(*k));
        });
    }
    // all the pictures lie one after another, as one chunk
    full(out, b"stsc", 0, 0, |out| {
        if samples.is_empty() {
            out.u32(0);
        } else {
            out.u32(1);
            out.u32(1);
            out.u32(samples.len() as u32);
            out.u32(1);
        }
    });
    full(out, b"stsz", 0, 0, |out| {
        out.u32(0);
        out.u32(samples.len() as u32);
        samples.iter().for_each(|s| out.u32(s.size));
    });
    match start {
        Some(at) if !samples.is_empty() && at > u32::MAX as u64 => full(out, b"co64", 0, 0, |out| {
            out.u32(1);
            out.u64(at);
        }),
        Some(at) if !samples.is_empty() => full(out, b"stco", 0, 0, |out| {
            out.u32(1);
            out.u32(at as u32);
        }),
        _ => full(out, b"stco", 0, 0, |out| out.u32(0)),
    }
}

/// The heading of a fragment: its number, when it starts and its pictures. Their bytes follow
/// it at once, in a box of their own.
fn moof(out: &mut Vec<u8>, seq: u32, time: u64, samples: &[Sample]) {
    let at = out.len();
    let mut offset_at = 0;
    boxed(out, b"moof", |out| {
        full(out, b"mfhd", 0, 0, |out| out.u32(seq));
        boxed(out, b"traf", |out| {
            // offsets are counted from the start of this heading
            full(out, b"tfhd", 0, 0x02_0000, |out| out.u32(1));
            full(out, b"tfdt", 1, 0, |out| out.u64(time));
            // for each picture: how long it is shown, its length, whether it is a key one
            full(out, b"trun", 0, 0x701, |out| {
                out.u32(samples.len() as u32);
                offset_at = out.len();
                out.u32(0);
                for s in samples {
                    out.u32(s.duration);
                    out.u32(s.size);
                    out.u32(if s.key { 0x0200_0000 } else { 0x0101_0000 });
                }
            });
        });
    });
    // the bytes start after this heading and the eight bytes that head their own box
    let offset = (out.len() - at) as u32 + 8;
    out[offset_at..offset_at + 4].copy_from_slice(&offset.to_be_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The boxes inside `data`, by name, each with where its contents start and end.
    fn boxes(data: &[u8]) -> Vec<(String, usize, usize)> {
        let (mut at, mut out) = (0, Vec::new());
        while at + 8 <= data.len() {
            let len = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
            assert!(len >= 8 && at + len <= data.len(), "a box of {len} bytes at {at} in {}", data.len());
            out.push((String::from_utf8_lossy(&data[at + 4..at + 8]).into_owned(), at + 8, at + len));
            at += len;
        }
        assert_eq!(at, data.len(), "bytes left over after the last box");
        out
    }

    fn find<'a>(data: &'a [u8], path: &[&str]) -> &'a [u8] {
        let mut d = data;
        for name in path {
            let (_, a, b) = boxes(d).into_iter().find(|b| b.0 == *name).unwrap_or_else(|| panic!("no {name} box"));
            d = &d[a..b];
        }
        d
    }

    fn be(d: &[u8], at: usize) -> u32 {
        u32::from_be_bytes(d[at..at + 4].try_into().unwrap())
    }

    fn track() -> Track {
        Track { width: 640, height: 360, timescale: 30000, sps: vec![0x67, 66, 0xc0, 31, 1, 2, 3], pps: vec![0x68, 1, 2], created: 1_800_000_000 }
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("skrinchik-mp4-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("recording.mp4")
    }

    fn tidy(path: &Path) {
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Five pictures, key ones first and fourth, each filled with its own number.
    fn record(path: &Path) -> Writer {
        let mut w = Writer::create(path, track()).unwrap();
        for (i, key) in [true, false, false, true, false].into_iter().enumerate() {
            w.push(&vec![i as u8 + 1; 100 + i], i as u64 * 1000, key).unwrap();
        }
        w
    }

    #[test]
    fn a_finished_recording_has_the_plain_layout() {
        let path = temp("plain");
        let sum = record(&path).finish(6000).unwrap();
        assert_eq!(sum.pictures, 5);
        // four pictures a thirtieth of a second long and the last one twice that
        assert_eq!(sum.millis, 200);
        let data = std::fs::read(&path).unwrap();
        assert_eq!(sum.bytes, data.len() as u64);
        let names: Vec<String> = boxes(&data).into_iter().map(|b| b.0).collect();
        assert_eq!(names, ["ftyp", "moov", "mdat"]);
        let stbl = find(&data, &["moov", "trak", "mdia", "minf", "stbl"]);
        let stsz = find(stbl, &["stsz"]);
        assert_eq!(be(stsz, 8), 5);
        assert_eq!((be(stsz, 12), be(stsz, 28)), (100, 104));
        // two runs of lengths: four pictures of 1000 and one of 2000
        let stts = find(stbl, &["stts"]);
        assert_eq!((be(stts, 4), be(stts, 8), be(stts, 12), be(stts, 16), be(stts, 20)), (2, 4, 1000, 1, 2000));
        let stss = find(stbl, &["stss"]);
        assert_eq!((be(stss, 4), be(stss, 8), be(stss, 12)), (2, 1, 4));
        // the pictures lie where the table says, one after another
        let start = be(find(stbl, &["stco"]), 8) as usize;
        assert_eq!(&data[start..start + 100], &[1u8; 100][..]);
        assert_eq!(&data[start + 100..start + 201], &[2u8; 101][..]);
        assert_eq!(data.len(), start + 100 + 101 + 102 + 103 + 104);
        assert_eq!(be(find(&data, &["moov", "mvhd"]), 16), 6000);
        // nothing is left beside the file
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        tidy(&path);
    }

    #[test]
    fn a_recording_cut_short_is_whole_fragments() {
        let path = temp("fragments");
        let w = record(&path);
        // the program stops here: nothing is finished, the file is as it was written
        let data = std::fs::read(&path).unwrap();
        drop(w);
        let all = boxes(&data);
        let names: Vec<&str> = all.iter().map(|b| b.0.as_str()).collect();
        // the first three pictures made a fragment when the second key picture came
        assert_eq!(names, ["ftyp", "moov", "moof", "mdat"]);
        assert!(boxes(find(&data, &["moov"])).iter().any(|b| b.0 == "mvex"));
        let (_, moof_from, _) = all[2];
        let trun = find(&data, &["moof", "traf", "trun"]);
        assert_eq!(be(trun, 4), 3);
        // the offset leads from the start of the heading to the first picture
        let first = moof_from - 8 + be(trun, 8) as usize;
        assert_eq!(&data[first..first + 100], &[1u8; 100][..]);
        assert_eq!((be(trun, 12), be(trun, 16), be(trun, 20)), (1000, 100, 0x0200_0000));
        assert_eq!(be(trun, 32), 0x0101_0000);
        assert_eq!(data.len(), first + 100 + 101 + 102);
        tidy(&path);
    }

    #[test]
    fn fragments_follow_one_another_in_time() {
        let path = temp("times");
        let mut w = record(&path);
        w.push(&[9; 50], 9000, true).unwrap();
        let data = std::fs::read(&path).unwrap();
        drop(w);
        let moofs: Vec<&[u8]> = boxes(&data).into_iter().filter(|b| b.0 == "moof").map(|b| &data[b.1..b.2]).collect();
        assert_eq!(moofs.len(), 2);
        assert_eq!(be(find(moofs[0], &["mfhd"]), 4), 1);
        assert_eq!(be(find(moofs[1], &["mfhd"]), 4), 2);
        // the second starts where the three pictures of the first end
        assert_eq!(be(find(moofs[1], &["traf", "tfdt"]), 8), 3000);
        // its last picture is shown until the next one came, five units later
        let trun = find(moofs[1], &["traf", "trun"]);
        assert_eq!((be(trun, 4), be(trun, 12), be(trun, 24)), (2, 1000, 5000));
        tidy(&path);
    }

    #[test]
    fn where_the_pointer_is_goes_before_the_heading_of_its_pictures() {
        let path = temp("pointer");
        let mut w = Writer::create(&path, track()).unwrap();
        w.tell_pointer();
        let at = [Some((10, 20)), None, Some((-3, 400)), Some((639, 359))];
        for (i, key) in [true, false, false, true, false].into_iter().enumerate() {
            w.push(&vec![i as u8 + 1; 100 + i], i as u64 * 1000, key).unwrap();
            // the last picture is told nothing of: the pointer is not there
            if let Some(spot) = at.get(i) {
                w.pointer(*spot);
            }
        }
        let list = |d: &[u8]| -> Vec<(i16, i16)> {
            assert_eq!(&d[..16], &SPOTS_BOX);
            assert_eq!(d.len(), 20 + be(d, 16) as usize * 4);
            d[20..].chunks(4).map(|c| (i16::from_be_bytes([c[0], c[1]]), i16::from_be_bytes([c[2], c[3]]))).collect()
        };
        // while it is recorded: the three pictures of the first fragment
        let data = std::fs::read(&path).unwrap();
        let names: Vec<String> = boxes(&data).into_iter().map(|b| b.0).collect();
        assert_eq!(names, ["ftyp", "moov", "uuid", "moof", "mdat"]);
        assert_eq!(list(find(&data, &["uuid"])), [(10, 20), (SPOT_AWAY, SPOT_AWAY), (-3, 400)]);
        // the offset of the fragment still leads to its first picture
        let moof_from = boxes(&data)[3].1 - 8;
        let first = moof_from + be(find(&data, &["moof", "traf", "trun"]), 8) as usize;
        assert_eq!(&data[first..first + 100], &[1u8; 100][..]);
        // when it is finished: all five, and the pictures where the table says
        let sum = w.finish(6000).unwrap();
        let data = std::fs::read(&path).unwrap();
        assert_eq!(sum.bytes, data.len() as u64);
        let names: Vec<String> = boxes(&data).into_iter().map(|b| b.0).collect();
        assert_eq!(names, ["ftyp", "uuid", "moov", "mdat"]);
        assert_eq!(list(find(&data, &["uuid"])), [(10, 20), (SPOT_AWAY, SPOT_AWAY), (-3, 400), (639, 359), (SPOT_AWAY, SPOT_AWAY)]);
        let start = be(find(&data, &["moov", "trak", "mdia", "minf", "stbl", "stco"]), 8) as usize;
        assert_eq!(&data[start..start + 100], &[1u8; 100][..]);
        assert_eq!(data.len(), start + 100 + 101 + 102 + 103 + 104);
        tidy(&path);
    }

    #[test]
    fn a_recording_with_no_pictures_leaves_no_file() {
        let path = temp("empty");
        let w = Writer::create(&path, track()).unwrap();
        assert!(w.finish(0).is_err());
        assert!(!path.exists());
        tidy(&path);
    }

    #[test]
    fn the_codec_settings_are_written_as_given() {
        let mut out = Vec::new();
        moov(&mut out, &track(), &[], None);
        let stsd = find(&out, &["moov", "trak", "mdia", "minf", "stbl", "stsd"]);
        // past the count and the heading of the entry: the size of the pictures
        assert_eq!(&stsd[8 + 8 + 24..8 + 8 + 28], &[2, 128, 1, 104]);
        let avcc = find(&stsd[8 + 8 + 78..], &["avcC"]);
        assert_eq!(&avcc[..8], &[1, 66, 0xc0, 31, 0xff, 0xe1, 0, 7]);
        assert_eq!(&avcc[8..15], &track().sps[..]);
        assert_eq!(&avcc[15..], &[1, 0, 3, 0x68, 1, 2]);
    }
}
