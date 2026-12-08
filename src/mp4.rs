//! Writing an MP4 file with one H.264 video track and, if the recording has sound, one Opus
//! sound track.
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
    /// The sound of the recording, if it has any.
    pub sound: Option<Sound>,
}

/// Samples of sound in a second: the rate Opus works at, and how time is counted in the
/// sound track.
pub const SOUND_RATE: u32 = 48_000;

/// What the sound track is: Opus packets, each a few hundredths of a second of sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sound {
    /// One for mono, two for stereo.
    pub channels: u8,
    /// How many samples at the very start a player leaves out: what the encoder puts out
    /// before the sound itself begins.
    pub pre_skip: u16,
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
    /// Where their bytes lie in the file: a start and a length for each fragment. With sound,
    /// the bytes of a fragment are its pictures and then its sound.
    spans: Vec<(u64, u64)>,
    /// Every packet of sound written to the file so far, and those of the fragment being
    /// gathered with their bytes.
    sound: Vec<Sample>,
    sound_fragment: Vec<Sample>,
    sound_data: Vec<u8>,
    /// When the sound of the fragment being gathered starts, in samples.
    sound_time: u64,
    /// For each fragment written: how many pictures and bytes of pictures it holds, and how
    /// many packets and bytes of sound.
    parts: Vec<Part>,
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

/// What one fragment holds: its pictures first, then its sound.
#[derive(Clone, Copy)]
struct Part {
    pictures: u32,
    picture_bytes: u64,
    packets: u32,
    sound_bytes: u64,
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
        moov(&mut head, &track, &[], &[], None);
        file.write_all(&head)?;
        Ok(Writer {
            path: path.to_path_buf(),
            file,
            track,
            samples: Vec::new(),
            spans: Vec::new(),
            sound: Vec::new(),
            sound_fragment: Vec::new(),
            sound_data: Vec::new(),
            sound_time: 0,
            parts: Vec::new(),
            pos: head.len() as u64,
            fragment: Vec::new(),
            data: Vec::new(),
            fragment_time: 0,
            last: None,
            seq: 0,
            spots: None,
        })
    }

    /// Adds a packet of sound that lasts `samples` samples, after the ones added before it.
    /// It is written with the pictures of the fragment being gathered. A recording without
    /// a sound track takes none.
    pub fn push_sound(&mut self, data: &[u8], samples: u32) {
        if self.track.sound.is_some() && !data.is_empty() {
            self.sound_fragment.push(Sample { size: data.len() as u32, duration: samples.max(1), key: true });
            self.sound_data.extend_from_slice(data);
        }
    }

    /// How much sound was added so far, in samples.
    pub fn sound_samples(&self) -> u64 {
        self.sound_time + self.sound_fragment.iter().map(|s| s.duration as u64).sum::<u64>()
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
        let bytes = self.data.len() + self.sound_data.len();
        let mut out = Vec::with_capacity(bytes + 20 * self.fragment.len() + 12 * self.sound_fragment.len() + 240);
        if let Some((all, fragment)) = &mut self.spots {
            spots(&mut out, fragment);
            all.append(fragment);
        }
        let sound = self.track.sound.map(|_| (self.sound_time, &self.sound_fragment[..], self.data.len()));
        moof(&mut out, self.seq, self.fragment_time, &self.fragment, sound);
        let payload = out.len() as u64 + 8;
        out.u32(bytes as u32 + 8);
        out.extend_from_slice(b"mdat");
        out.extend_from_slice(&self.data);
        out.extend_from_slice(&self.sound_data);
        self.file.write_all(&out)?;
        self.spans.push((self.pos + payload, bytes as u64));
        self.parts.push(Part { pictures: self.fragment.len() as u32, picture_bytes: self.data.len() as u64, packets: self.sound_fragment.len() as u32, sound_bytes: self.sound_data.len() as u64 });
        self.pos += out.len() as u64;
        self.fragment_time += self.fragment.iter().map(|s| s.duration as u64).sum::<u64>();
        self.sound_time += self.sound_fragment.iter().map(|s| s.duration as u64).sum::<u64>();
        self.samples.append(&mut self.fragment);
        self.sound.append(&mut self.sound_fragment);
        self.data.clear();
        self.sound_data.clear();
        Ok(())
    }

    /// How much of the file is written so far.
    pub fn bytes(&self) -> u64 {
        self.pos + self.data.len() as u64 + self.sound_data.len() as u64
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
        let long = payload + 8 > u32::MAX as u64;
        // without sound the pictures lie one after another, as one chunk; with sound every
        // fragment is a chunk of pictures and then a chunk of sound, so that a player finds
        // the sound of a moment beside its pictures
        let chunks = |start: u64| -> (Vec<(u64, u32)>, Vec<(u64, u32)>) {
            if self.track.sound.is_none() {
                return (vec![(start, self.samples.len() as u32)], Vec::new());
            }
            let (mut at, mut pictures, mut sound) = (start, Vec::new(), Vec::new());
            for p in &self.parts {
                pictures.push((at, p.pictures));
                if p.packets > 0 {
                    sound.push((at + p.picture_bytes, p.packets));
                }
                at += p.picture_bytes + p.sound_bytes;
            }
            (pictures, sound)
        };
        // the tables are as long whatever the offsets, as long as the offsets are as wide
        let wide = before + payload + (64 << 20) > u32::MAX as u64;
        let mut probe = Vec::new();
        let (pictures, sound) = chunks(0);
        moov(&mut probe, &self.track, &self.samples, &self.sound, Some(Layout { pictures: &pictures, sound: &sound, wide }));
        let start = before + probe.len() as u64 + if long { 16 } else { 8 };
        let (pictures, sound) = chunks(start);
        moov(&mut head, &self.track, &self.samples, &self.sound, Some(Layout { pictures: &pictures, sound: &sound, wide }));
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

/// Where the chunks of the plain layout lie: for the pictures and for the sound, where each
/// chunk starts in the file and how many pictures or packets it holds.
struct Layout<'a> {
    pictures: &'a [(u64, u32)],
    sound: &'a [(u64, u32)],
    /// Offsets of eight bytes: the file is longer than four bytes can count.
    wide: bool,
}

/// The table of contents. With a layout it lists `samples` and the packets of `sound`, for
/// the plain layout; without, it only describes the tracks and says that what they hold
/// follows in fragments.
fn moov(out: &mut Vec<u8>, t: &Track, samples: &[Sample], sound: &[Sample], layout: Option<Layout<'_>>) {
    let total: u64 = samples.iter().map(|s| s.duration as u64).sum();
    let sound_total: u64 = sound.iter().map(|s| s.duration as u64).sum();
    // the sound as the pictures count time; the file is as long as the longer of the two
    let sound_long = sound_total * t.timescale as u64 / SOUND_RATE as u64;
    let whole = if t.sound.is_some() { total.max(sound_long) } else { total };
    // seconds since 1904, as the format counts them
    let created = t.created + 2_082_844_800;
    // long times take the 64-bit form of the three boxes that hold them
    let v: u8 = if whole.max(sound_total) > u32::MAX as u64 || created > u32::MAX as u64 { 1 } else { 0 };
    let times = move |out: &mut Vec<u8>, timescale: Option<u32>, track: Option<u32>, total: u64| {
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
    let dinf = |out: &mut Vec<u8>| {
        boxed(out, b"dinf", |out| {
            full(out, b"dref", 0, 0, |out| {
                out.u32(1);
                full(out, b"url ", 0, 1, |_| {});
            });
        });
    };
    let wide = layout.as_ref().is_some_and(|l| l.wide);
    boxed(out, b"moov", |out| {
        full(out, b"mvhd", v, 0, |out| {
            times(out, Some(t.timescale), None, whole);
            out.u32(0x10000);
            out.u16(0x100);
            out.zeros(10);
            MATRIX.iter().for_each(|m| out.u32(*m));
            out.zeros(24);
            // the number the next track would get
            out.u32(if t.sound.is_some() { 3 } else { 2 });
        });
        boxed(out, b"trak", |out| {
            full(out, b"tkhd", v, 3, |out| {
                times(out, None, Some(1), total);
                out.zeros(16);
                MATRIX.iter().for_each(|m| out.u32(*m));
                out.u32(t.width << 16);
                out.u32(t.height << 16);
            });
            boxed(out, b"mdia", |out| {
                full(out, b"mdhd", v, 0, |out| {
                    times(out, Some(t.timescale), None, total);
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
                    dinf(out);
                    boxed(out, b"stbl", |out| {
                        pictures_entry(out, t);
                        tables(out, samples, layout.as_ref().map(|l| l.pictures), wide);
                    });
                });
            });
        });
        if let Some(s) = &t.sound {
            boxed(out, b"trak", |out| {
                full(out, b"tkhd", v, 3, |out| {
                    times(out, None, Some(2), sound_long);
                    out.zeros(12);
                    // at its full loudness
                    out.u16(0x100);
                    out.zeros(2);
                    MATRIX.iter().for_each(|m| out.u32(*m));
                    out.zeros(8);
                });
                boxed(out, b"mdia", |out| {
                    full(out, b"mdhd", v, 0, |out| {
                        times(out, Some(SOUND_RATE), None, sound_total);
                        out.u16(0x55c4);
                        out.u16(0);
                    });
                    full(out, b"hdlr", 0, 0, |out| {
                        out.u32(0);
                        out.extend_from_slice(b"soun");
                        out.zeros(12);
                        out.extend_from_slice(b"SoundHandler\0");
                    });
                    boxed(out, b"minf", |out| {
                        full(out, b"smhd", 0, 0, |out| out.zeros(4));
                        dinf(out);
                        boxed(out, b"stbl", |out| {
                            sound_entry(out, s);
                            tables(out, sound, layout.as_ref().map(|l| l.sound), wide);
                        });
                    });
                });
            });
        }
        if layout.is_none() {
            boxed(out, b"mvex", |out| {
                for id in 1..=if t.sound.is_some() { 2 } else { 1 } {
                    full(out, b"trex", 0, 0, |out| {
                        out.u32(id);
                        out.u32(1);
                        out.zeros(12);
                    });
                }
            });
        }
    });
}

/// What the pictures are: H.264, with the parameter sets of the stream.
fn pictures_entry(out: &mut Vec<u8>, t: &Track) {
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
}

/// What the sound is: Opus, as the Opus project says it is to be put into this format.
fn sound_entry(out: &mut Vec<u8>, s: &Sound) {
    full(out, b"stsd", 0, 0, |out| {
        out.u32(1);
        boxed(out, b"Opus", |out| {
            out.zeros(6);
            out.u16(1);
            out.zeros(8);
            out.u16(s.channels as u16);
            // sixteen bits a sample, as every sound entry says whatever it holds
            out.u16(16);
            out.zeros(4);
            out.u32(SOUND_RATE << 16);
            boxed(out, b"dOps", |out| {
                out.push(0);
                out.push(s.channels);
                out.u16(s.pre_skip);
                out.u32(SOUND_RATE);
                // no change of loudness; one or two channels in their usual order
                out.u16(0);
                out.push(0);
            });
        });
    });
}

/// The tables of a track: how long each of `samples` lasts, which are key ones, how many
/// bytes each has and, in the plain layout, the `chunks` they lie in.
fn tables(out: &mut Vec<u8>, samples: &[Sample], chunks: Option<&[(u64, u32)]>, wide: bool) {
    // how long each is shown or heard, runs of the same length counted together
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
    let chunks = chunks.filter(|_| !samples.is_empty()).unwrap_or(&[]);
    // how many each chunk holds: said once for every run of chunks that hold the same number
    full(out, b"stsc", 0, 0, |out| {
        let runs: Vec<(u32, u32)> = chunks.iter().enumerate().filter(|(i, c)| *i == 0 || chunks[i - 1].1 != c.1).map(|(i, c)| (i as u32 + 1, c.1)).collect();
        out.u32(runs.len() as u32);
        for (first, holds) in runs {
            out.u32(first);
            out.u32(holds);
            out.u32(1);
        }
    });
    full(out, b"stsz", 0, 0, |out| {
        out.u32(0);
        out.u32(samples.len() as u32);
        samples.iter().for_each(|s| out.u32(s.size));
    });
    if wide && !chunks.is_empty() {
        full(out, b"co64", 0, 0, |out| {
            out.u32(chunks.len() as u32);
            chunks.iter().for_each(|c| out.u64(c.0));
        });
    } else {
        full(out, b"stco", 0, 0, |out| {
            out.u32(chunks.len() as u32);
            chunks.iter().for_each(|c| out.u32(c.0 as u32));
        });
    }
}

/// The heading of a fragment: its number, when it starts and its pictures. Their bytes follow
/// it at once, in a box of their own. With `sound` (when it starts, its packets, and how many
/// bytes of pictures lie before their bytes) the fragment has the sound of that time too.
fn moof(out: &mut Vec<u8>, seq: u32, time: u64, samples: &[Sample], sound: Option<(u64, &[Sample], usize)>) {
    let at = out.len();
    let (mut offset_at, mut sound_offset_at) = (0, 0);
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
        if let Some((time, packets, _)) = sound {
            boxed(out, b"traf", |out| {
                // every packet can be played without the ones before it
                full(out, b"tfhd", 0, 0x02_0020, |out| {
                    out.u32(2);
                    out.u32(0x0200_0000);
                });
                full(out, b"tfdt", 1, 0, |out| out.u64(time));
                // for each packet: how long it is heard and its length
                full(out, b"trun", 0, 0x301, |out| {
                    out.u32(packets.len() as u32);
                    sound_offset_at = out.len();
                    out.u32(0);
                    for s in packets {
                        out.u32(s.duration);
                        out.u32(s.size);
                    }
                });
            });
        }
    });
    // the bytes start after this heading and the eight bytes that head their own box
    let offset = (out.len() - at) as u32 + 8;
    out[offset_at..offset_at + 4].copy_from_slice(&offset.to_be_bytes());
    if let Some((_, _, before)) = sound {
        out[sound_offset_at..sound_offset_at + 4].copy_from_slice(&(offset + before as u32).to_be_bytes());
    }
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
        Track { width: 640, height: 360, timescale: 30000, sps: vec![0x67, 66, 0xc0, 31, 1, 2, 3], pps: vec![0x68, 1, 2], created: 1_800_000_000, sound: None }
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
        moov(&mut out, &track(), &[], &[], None);
        let stsd = find(&out, &["moov", "trak", "mdia", "minf", "stbl", "stsd"]);
        // past the count and the heading of the entry: the size of the pictures
        assert_eq!(&stsd[8 + 8 + 24..8 + 8 + 28], &[2, 128, 1, 104]);
        let avcc = find(&stsd[8 + 8 + 78..], &["avcC"]);
        assert_eq!(&avcc[..8], &[1, 66, 0xc0, 31, 0xff, 0xe1, 0, 7]);
        assert_eq!(&avcc[8..15], &track().sps[..]);
        assert_eq!(&avcc[15..], &[1, 0, 3, 0x68, 1, 2]);
    }

    /// The five pictures of `record` with sound: two packets of 960 samples after each.
    fn record_with_sound(path: &Path) -> Writer {
        let mut w = Writer::create(path, Track { sound: Some(Sound { channels: 2, pre_skip: 312 }), ..track() }).unwrap();
        for (i, key) in [true, false, false, true, false].into_iter().enumerate() {
            w.push(&vec![i as u8 + 1; 100 + i], i as u64 * 1000, key).unwrap();
            w.push_sound(&[0xa0 + i as u8; 40], 960);
            w.push_sound(&[0xb0 + i as u8; 41], 960);
        }
        w
    }

    /// The boxes named `name` among those of `data`.
    fn all<'a>(data: &'a [u8], name: &str) -> Vec<&'a [u8]> {
        boxes(data).into_iter().filter(|b| b.0 == name).map(|b| &data[b.1..b.2]).collect()
    }

    #[test]
    fn a_recording_with_sound_has_a_second_track_with_its_packets() {
        let path = temp("sound");
        let sum = record_with_sound(&path).finish(6000).unwrap();
        let data = std::fs::read(&path).unwrap();
        assert_eq!((sum.pictures, sum.bytes), (5, data.len() as u64));
        let moov = find(&data, &["moov"]);
        let traks = all(moov, "trak");
        assert_eq!(traks.len(), 2);
        // the next track would be the third
        let mvhd = find(moov, &["mvhd"]);
        assert_eq!(be(mvhd, mvhd.len() - 4), 3);
        let mdia = find(traks[1], &["mdia"]);
        assert_eq!(&find(mdia, &["hdlr"])[8..12], b"soun");
        // 48000 samples a second, ten packets of 960
        let mdhd = find(mdia, &["mdhd"]);
        assert_eq!((be(mdhd, 12), be(mdhd, 16)), (48000, 9600));
        let stbl = find(mdia, &["minf", "stbl"]);
        let stsd = find(stbl, &["stsd"]);
        assert_eq!(&stsd[12..16], b"Opus");
        // two channels at 48000, then what a decoder is told
        assert_eq!(&stsd[16 + 16..16 + 18], &[0, 2]);
        assert_eq!(be(stsd, 16 + 24), 48000 << 16);
        let dops = find(&stsd[16 + 28..], &["dOps"]);
        assert_eq!(dops, &[0, 2, 1, 56, 0, 0, 0xbb, 0x80, 0, 0, 0]);
        let stts = find(stbl, &["stts"]);
        assert_eq!((be(stts, 4), be(stts, 8), be(stts, 12)), (1, 10, 960));
        assert!(all(stbl, "stss").is_empty());
        // two chunks, one for each fragment: six packets with the first three pictures, four
        // with the last two
        let stsc = find(stbl, &["stsc"]);
        assert_eq!((be(stsc, 4), be(stsc, 8), be(stsc, 12), be(stsc, 20), be(stsc, 24)), (2, 1, 6, 2, 4));
        let stco = find(stbl, &["stco"]);
        assert_eq!(be(stco, 4), 2);
        let pictures = find(traks[0], &["mdia", "minf", "stbl", "stco"]);
        assert_eq!(be(pictures, 4), 2);
        // each chunk of sound lies right after the pictures of its fragment
        let (first, second) = (be(pictures, 8) as usize, be(pictures, 12) as usize);
        assert_eq!(be(stco, 8) as usize, first + 100 + 101 + 102);
        assert_eq!(&data[be(stco, 8) as usize..][..81], &[[0xa0u8; 40].as_slice(), &[0xb0; 41]].concat()[..]);
        assert_eq!(second, be(stco, 8) as usize + 3 * 81);
        assert_eq!(be(stco, 12) as usize, second + 103 + 104);
        assert_eq!(data.len(), be(stco, 12) as usize + 2 * 81);
        assert_eq!(&data[data.len() - 41..], &[0xb4u8; 41][..]);
        tidy(&path);
    }

    #[test]
    fn a_fragment_of_a_recording_with_sound_has_both() {
        let path = temp("sound-fragments");
        let w = record_with_sound(&path);
        let data = std::fs::read(&path).unwrap();
        drop(w);
        let top = boxes(&data);
        let names: Vec<&str> = top.iter().map(|b| b.0.as_str()).collect();
        assert_eq!(names, ["ftyp", "moov", "moof", "mdat"]);
        // both tracks are said to follow in fragments
        assert_eq!(all(find(&data, &["moov", "mvex"]), "trex").len(), 2);
        let moof_from = top[2].1 - 8;
        let trafs = all(find(&data, &["moof"]), "traf");
        assert_eq!(trafs.len(), 2);
        let (seen, heard) = (find(trafs[0], &["trun"]), find(trafs[1], &["trun"]));
        assert_eq!((be(find(trafs[0], &["tfhd"]), 4), be(find(trafs[1], &["tfhd"]), 4)), (1, 2));
        // three pictures, and the six packets that came before the fourth
        assert_eq!((be(seen, 4), be(heard, 4)), (3, 6));
        let first = moof_from + be(seen, 8) as usize;
        assert_eq!(&data[first..first + 100], &[1u8; 100][..]);
        let sound = moof_from + be(heard, 8) as usize;
        assert_eq!(sound, first + 100 + 101 + 102);
        assert_eq!(&data[sound..sound + 40], &[0xa0u8; 40][..]);
        assert_eq!((be(heard, 12), be(heard, 16), be(heard, 24)), (960, 40, 41));
        assert_eq!(data.len(), sound + 3 * 81);
        tidy(&path);
    }
}
