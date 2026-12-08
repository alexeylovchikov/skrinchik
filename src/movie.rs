//! Reading a recording back: what its track is, where each picture lies in the file and when
//! it is shown, and the same of the packets of its sound, if it has any.
//!
//! Only files written by [`crate::mp4`] are read, in both of their layouts: the plain one of
//! a finished recording and the fragments of one that was cut short. Anything else is refused
//! as a whole, never half understood. The file may be any file the user dropped on the
//! window, so every length and count in it is checked against what is really there.

use crate::mp4::{SOUND_RATE, SPOT_AWAY, SPOTS_BOX, Sound, Spot, Track};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// One picture of a recording.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picture {
    /// Where its bytes start in the file: NAL units, each with its length in four bytes.
    pub at: u64,
    pub size: u32,
    /// When it is shown, in units of the track from the start of the recording.
    pub time: u64,
    /// How long it is shown.
    pub duration: u32,
    /// Whether it can be decoded without the pictures before it.
    pub key: bool,
}

/// One packet of the sound of a recording: Opus, a few hundredths of a second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Packet {
    /// Where its bytes start in the file.
    pub at: u64,
    pub size: u32,
    /// When it starts and how long it lasts, in samples ([`SOUND_RATE`] a second).
    pub time: u64,
    pub duration: u32,
}

/// A recording that can be played.
pub struct Movie {
    /// What the pictures are and, in `track.sound`, what the sound is if there is any.
    pub track: Track,
    /// The pictures in the order they are shown, the first one a key picture.
    pub pictures: Vec<Picture>,
    /// Where the mouse pointer is in each of the pictures, if the recording says that of all
    /// of them: one for every picture.
    pub spots: Option<Vec<Spot>>,
    /// The packets of the sound in the order they are heard; none in a silent recording.
    pub sound: Vec<Packet>,
}

/// Why a file cannot be played.
#[derive(Debug)]
pub enum Unreadable {
    Io(io::Error),
    /// Not a recording of this program; the words say what gave it away, for the log.
    Foreign(&'static str),
    /// A recording that was cut short before its first pictures were written.
    Empty,
}

impl From<io::Error> for Unreadable {
    fn from(e: io::Error) -> Self {
        Unreadable::Io(e)
    }
}

/// The table of contents and the heading of a fragment are small; a box that claims more than
/// this is not ours (ten hours of pictures take about 20 MB of tables).
const MAX_HEAD: u64 = 256 << 20;
/// More pictures than a day of recording has.
const MAX_PICTURES: usize = 4_000_000;
/// More packets of sound than a day of recording has.
const MAX_PACKETS: usize = 8_000_000;
/// The largest picture the program records or shows.
const MAX_SIDE: u32 = 8192;

impl Movie {
    /// Reads what a recording holds. The file is left open for reading the pictures.
    pub fn open(path: &Path) -> Result<(Movie, File), Unreadable> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        let (mut track, mut pictures, mut at, mut first): (Option<Track>, _, _, _) = (None, Vec::new(), 0u64, true);
        let mut sound: Vec<Packet> = Vec::new();
        // where the pointer is: told before each heading, for the pictures of that heading
        let (mut spots, mut told): (Option<Vec<Spot>>, Option<Vec<Spot>>) = (Some(Vec::new()), None);
        while at + 8 <= len {
            let mut head = [0u8; 16];
            file.seek(SeekFrom::Start(at))?;
            file.read_exact(&mut head[..8])?;
            let (mut start, mut size) = (8u64, u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as u64);
            let name = [head[4], head[5], head[6], head[7]];
            if size == 1 {
                if at + 16 > len {
                    break;
                }
                file.read_exact(&mut head[8..])?;
                (start, size) = (16, u64::from_be_bytes(head[8..].try_into().unwrap_or([0; 8])));
            } else if size == 0 {
                size = len - at;
            }
            if std::mem::take(&mut first) && &name != b"ftyp" {
                return Err(Unreadable::Foreign("the file does not start as an MP4 file"));
            }
            let end = at.checked_add(size).filter(|_| size >= start).ok_or(Unreadable::Foreign("a box with a wrong length"))?;
            if matches!(&name, b"moov" | b"moof") {
                // a heading that is not whole: the recording was cut short while it was written
                if end > len {
                    break;
                }
                if size > MAX_HEAD {
                    return Err(Unreadable::Foreign("a heading too large"));
                }
                let mut body = vec![0u8; (size - start) as usize];
                file.read_exact(&mut body)?;
                let before = pictures.len();
                if &name == b"moov" {
                    if track.is_some() {
                        return Err(Unreadable::Foreign("two tables of contents"));
                    }
                    track = Some(moov(&body, &mut pictures, &mut sound).ok_or(Unreadable::Foreign("not a recording of this program"))?);
                } else {
                    let heard = track.as_ref().is_some_and(|t| t.sound.is_some());
                    moof(&body, at, &mut pictures, heard.then_some(&mut sound)).ok_or(Unreadable::Foreign("a fragment that is not of this program"))?;
                }
                if pictures.len() > MAX_PICTURES || sound.len() > MAX_PACKETS {
                    return Err(Unreadable::Foreign("too many pictures"));
                }
                // pictures that are not all told of leave the whole recording untold
                if pictures.len() > before {
                    match (&mut spots, told.take()) {
                        (Some(all), Some(list)) if list.len() == pictures.len() - before => all.extend(list),
                        _ => spots = None,
                    }
                }
            } else if &name == b"uuid" && spots.is_some() && end <= len && (start + 20..=MAX_HEAD).contains(&size) {
                let mut body = vec![0u8; (size - start) as usize];
                file.read_exact(&mut body)?;
                if body[..16] == SPOTS_BOX {
                    // two in a row, or one that is not what it says: nothing is taken from it
                    match (told.is_none(), spots_of(&body[16..])) {
                        (true, Some(list)) => told = Some(list),
                        _ => spots = None,
                    }
                }
            }
            if end > len {
                break;
            }
            at = end;
        }
        let track = track.ok_or(Unreadable::Foreign("no table of contents"))?;
        // a picture whose bytes are not all there, and all that follow it, were never finished
        let whole = pictures.iter().position(|p| p.at.checked_add(p.size as u64).is_none_or(|end| end > len)).unwrap_or(pictures.len());
        let mut spots = spots.filter(|s| s.len() == pictures.len());
        pictures.truncate(whole);
        if let Some(s) = &mut spots {
            s.truncate(whole);
        }
        // the same of the sound: what was not written whole is not there
        let heard = sound.iter().position(|p| p.at.checked_add(p.size as u64).is_none_or(|end| end > len)).unwrap_or(sound.len());
        sound.truncate(heard);
        if pictures.is_empty() {
            return Err(Unreadable::Empty);
        }
        if !pictures[0].key || pictures.windows(2).any(|w| w[1].time < w[0].time + w[0].duration as u64) {
            return Err(Unreadable::Foreign("pictures out of order"));
        }
        Ok((Movie { track, pictures, spots, sound }, file))
    }

    /// The length of the recording in units of the track.
    pub fn length(&self) -> u64 {
        self.pictures.last().map_or(0, |p| p.time + p.duration as u64)
    }

    /// Units of the track as thousandths of a second.
    pub fn millis(&self, units: u64) -> u64 {
        (units as u128 * 1000 / self.track.timescale.max(1) as u128) as u64
    }

    /// Thousandths of a second as units of the track.
    pub fn units(&self, millis: u64) -> u64 {
        (millis as u128 * self.track.timescale as u128 / 1000) as u64
    }

    /// The picture on the screen at `time`: the last one that starts no later.
    pub fn at_time(&self, time: u64) -> usize {
        self.pictures.partition_point(|p| p.time <= time).saturating_sub(1)
    }

    /// The key picture that decoding must start from to show picture `i`.
    pub fn key_before(&self, i: usize) -> usize {
        let i = i.min(self.pictures.len().saturating_sub(1));
        (0..=i).rev().find(|&k| self.pictures[k].key).unwrap_or(0)
    }
}

// ------------------------------------------------------------ boxes

/// Bytes read one after another, every step checked against what is left.
struct Cur<'a> {
    d: &'a [u8],
}

impl<'a> Cur<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.d.split_at_checked(n)?;
        self.d = rest;
        Some(head)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Option<u64> {
        Some((self.u32()? as u64) << 32 | self.u32()? as u64)
    }
    /// A count of things of `each` bytes that the bytes left really hold.
    fn count(&mut self, each: usize) -> Option<usize> {
        let n = self.u32()? as usize;
        (n.checked_mul(each)? <= self.d.len()).then_some(n)
    }
}

/// The boxes that `d` is made of, each with its name and contents.
fn boxes(d: &[u8]) -> Option<Vec<(&[u8], &[u8])>> {
    let (mut c, mut out) = (Cur { d }, Vec::new());
    while !c.d.is_empty() {
        let all = c.d.len();
        let size = c.u32()? as usize;
        let name = c.take(4)?;
        let size = match size {
            0 => all,
            1 => usize::try_from(c.u64()?).ok()?,
            n => n,
        };
        let head = all - c.d.len();
        out.push((name, c.take(size.checked_sub(head)?)?));
    }
    Some(out)
}

/// The one box named `name` among `list`; none or two of them is not what this program writes.
fn one<'a>(list: &[(&'a [u8], &'a [u8])], name: &[u8; 4]) -> Option<&'a [u8]> {
    let mut found = list.iter().filter(|b| b.0 == name);
    let first = found.next()?;
    found.next().is_none().then_some(first.1)
}

/// The contents of a box that starts with a version and flags.
fn full(d: &[u8]) -> Option<(u8, u32, Cur<'_>)> {
    let mut c = Cur { d };
    let v = c.u32()?;
    Some(((v >> 24) as u8, v & 0xff_ffff, c))
}

/// Where the pointer is in each picture of a heading, as [`crate::mp4`] writes it: a count,
/// and two numbers of sixteen bits for each.
fn spots_of(d: &[u8]) -> Option<Vec<Spot>> {
    let mut c = Cur { d };
    let n = c.count(4)?;
    if c.d.len() != n * 4 {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let (x, y) = (c.u16()? as i16, c.u16()? as i16);
        out.push((x != SPOT_AWAY && y != SPOT_AWAY).then_some((x, y)));
    }
    Some(out)
}

/// Reads the table of contents: the track of the pictures and the track of the sound if there
/// is one, with the pictures and the packets if they are listed here.
fn moov(d: &[u8], pictures: &mut Vec<Picture>, sound: &mut Vec<Packet>) -> Option<Track> {
    let top = boxes(d)?;
    let (mut track, mut heard) = (None, None);
    for trak in top.iter().filter(|b| b.0 == b"trak") {
        let mdia = boxes(one(&boxes(trak.1)?, b"mdia")?)?;
        let (_, _, mut hdlr) = full(one(&mdia, b"hdlr")?)?;
        hdlr.u32()?;
        // one track of pictures and at most one of sound: anything else is not ours
        match hdlr.take(4)? {
            b"vide" if track.is_none() => track = Some(seen(&mdia, pictures)?),
            b"soun" if heard.is_none() => heard = Some(heard_in(&mdia, sound)?),
            _ => return None,
        }
    }
    Some(Track { sound: heard, ..track? })
}

/// When a track was made, how it counts time and its tables.
#[allow(clippy::type_complexity)]
fn media<'a>(mdia: &[(&'a [u8], &'a [u8])]) -> Option<(u64, u32, Vec<(&'a [u8], &'a [u8])>)> {
    let (v, _, mut mdhd) = full(one(mdia, b"mdhd")?)?;
    let created = if v == 1 { mdhd.u64()? } else { mdhd.u32()? as u64 };
    mdhd.take(if v == 1 { 8 } else { 4 })?;
    let timescale = mdhd.u32()?;
    let stbl = boxes(one(&boxes(one(mdia, b"minf")?)?, b"stbl")?)?;
    // shown in another order than they are stored: this program writes nothing so
    if stbl.iter().any(|b| b.0 == b"ctts") {
        return None;
    }
    Some((created, timescale, stbl))
}

/// Reads the track of the pictures, and the pictures if they are listed here.
fn seen(mdia: &[(&[u8], &[u8])], pictures: &mut Vec<Picture>) -> Option<Track> {
    let (created, timescale, stbl) = media(mdia)?;
    let (_, _, mut stsd) = full(one(&stbl, b"stsd")?)?;
    if stsd.u32()? != 1 {
        return None;
    }
    let entry = boxes(stsd.d)?;
    let mut avc1 = Cur { d: one(&entry, b"avc1")? };
    avc1.take(24)?;
    let (width, height) = (avc1.u16()? as u32, avc1.u16()? as u32);
    avc1.take(50)?;
    let mut avcc = Cur { d: one(&boxes(avc1.d)?, b"avcC")? };
    let head = avcc.take(6)?;
    // one parameter set of each kind, lengths of NAL units in four bytes
    if head[0] != 1 || head[4] & 3 != 3 || head[5] & 0x1f != 1 {
        return None;
    }
    let n = avcc.u16()? as usize;
    let sps = avcc.take(n)?.to_vec();
    if avcc.u8()? != 1 {
        return None;
    }
    let n = avcc.u16()? as usize;
    let pps = avcc.take(n)?.to_vec();
    let sides = 2..=MAX_SIDE;
    if timescale == 0 || !sides.contains(&width) || !sides.contains(&height) || sps.is_empty() || pps.is_empty() {
        return None;
    }
    pictures.extend(listed(&stbl, MAX_PICTURES)?);
    Some(Track { width, height, timescale, sps, pps, created: created.saturating_sub(2_082_844_800), sound: None })
}

/// Reads the track of the sound, and its packets if they are listed here.
fn heard_in(mdia: &[(&[u8], &[u8])], sound: &mut Vec<Packet>) -> Option<Sound> {
    let (_, timescale, stbl) = media(mdia)?;
    let (_, _, mut stsd) = full(one(&stbl, b"stsd")?)?;
    if stsd.u32()? != 1 || timescale != SOUND_RATE {
        return None;
    }
    let entry = boxes(stsd.d)?;
    let mut opus = Cur { d: one(&entry, b"Opus")? };
    opus.take(28)?;
    let mut dops = Cur { d: one(&boxes(opus.d)?, b"dOps")? };
    let (version, channels, pre_skip, _rate, _gain, family) = (dops.u8()?, dops.u8()?, dops.u16()?, dops.u32()?, dops.u16()?, dops.u8()?);
    // one or two channels in their usual order, which is all this program writes
    if version != 0 || family != 0 || !(1..=2).contains(&channels) {
        return None;
    }
    sound.extend(listed(&stbl, MAX_PACKETS)?.into_iter().map(|p| Packet { at: p.at, size: p.size, time: p.time, duration: p.duration }));
    Some(Sound { channels, pre_skip })
}

/// What the tables of a track list, in the plain layout: how long each picture or packet
/// lasts, how many bytes it has, which are key ones, and where the chunks they lie in start.
/// Nothing in a recording that is written in fragments.
fn listed(stbl: &[(&[u8], &[u8])], most: usize) -> Option<Vec<Picture>> {
    let (_, _, mut stsz) = full(one(stbl, b"stsz")?)?;
    let same = stsz.u32()?;
    let total = stsz.u32()? as usize;
    if total > most || (same == 0 && total * 4 > stsz.d.len()) {
        return None;
    }
    let mut sizes = Vec::with_capacity(total);
    for _ in 0..total {
        sizes.push(if same == 0 { stsz.u32()? } else { same });
    }
    let (_, _, mut stts) = full(one(stbl, b"stts")?)?;
    let mut durations = Vec::with_capacity(total);
    for _ in 0..stts.count(8)? {
        let (n, d) = (stts.u32()? as usize, stts.u32()?);
        if n > total - durations.len() {
            return None;
        }
        durations.resize(durations.len() + n, d);
    }
    if durations.len() != total {
        return None;
    }
    let mut keys = match one(stbl, b"stss") {
        Some(d) => {
            let (_, _, mut stss) = full(d)?;
            let mut keys = vec![false; total];
            for _ in 0..stss.count(4)? {
                *keys.get_mut((stss.u32()? as usize).checked_sub(1)?)? = true;
            }
            keys
        }
        // no list of key pictures: every picture is one
        None if stbl.iter().any(|b| b.0 == b"stss") => return None,
        None => vec![true; total],
    };
    let mut chunks: Vec<u64> = Vec::new();
    match (one(stbl, b"stco"), one(stbl, b"co64")) {
        (Some(d), None) => {
            let (_, _, mut c) = full(d)?;
            for _ in 0..c.count(4)? {
                chunks.push(c.u32()? as u64);
            }
        }
        (None, Some(d)) => {
            let (_, _, mut c) = full(d)?;
            for _ in 0..c.count(8)? {
                chunks.push(c.u64()?);
            }
        }
        _ => return None,
    }
    // which chunks hold how many: runs of chunks that hold the same number
    let (_, _, mut stsc) = full(one(stbl, b"stsc")?)?;
    let mut runs = Vec::new();
    for _ in 0..stsc.count(12)? {
        let (first, per, _) = (stsc.u32()? as usize, stsc.u32()? as usize, stsc.u32()?);
        runs.push((first.checked_sub(1)?, per));
    }
    let mut out = Vec::with_capacity(total);
    let (mut i, mut time) = (0usize, 0u64);
    for (r, &(first, per)) in runs.iter().enumerate() {
        let until = runs.get(r + 1).map_or(chunks.len(), |next| next.0);
        for &start in chunks.get(first..until)? {
            let mut at = start;
            for _ in 0..per {
                let (size, duration) = (*sizes.get(i)?, durations[i]);
                out.push(Picture { at, size, time, duration, key: std::mem::take(&mut keys[i]) });
                at = at.checked_add(size as u64)?;
                time = time.checked_add(duration as u64)?;
                i += 1;
            }
        }
    }
    (i == total).then_some(out)
}

/// Reads the heading of a fragment that starts at `start` in the file, and adds its pictures
/// and, where the recording has sound, its packets of sound.
fn moof(d: &[u8], start: u64, pictures: &mut Vec<Picture>, mut sound: Option<&mut Vec<Packet>>) -> Option<()> {
    let (mut seen, mut heard) = (false, false);
    for traf in boxes(d)?.iter().filter(|b| b.0 == b"traf") {
        let (track, list) = traf_of(traf.1, start)?;
        match (track, &mut sound) {
            (1, _) if !std::mem::replace(&mut seen, true) => pictures.extend(list),
            (2, Some(sound)) if !std::mem::replace(&mut heard, true) => sound.extend(list.into_iter().map(|p| Packet { at: p.at, size: p.size, time: p.time, duration: p.duration })),
            _ => return None,
        }
    }
    seen.then_some(())
}

/// What one track has in a fragment: the number of the track and its pictures or packets.
fn traf_of(d: &[u8], start: u64) -> Option<(u32, Vec<Picture>)> {
    let traf = boxes(d)?;
    let (_, flags, mut tfhd) = full(one(&traf, b"tfhd")?)?;
    let track = tfhd.u32()?;
    // where the bytes of the pictures are counted from: this program counts from the heading
    let base = if flags & 1 != 0 { tfhd.u64()? } else { start };
    if flags & 2 != 0 {
        tfhd.u32()?;
    }
    let each_duration = if flags & 8 != 0 { Some(tfhd.u32()?) } else { None };
    let each_size = if flags & 0x10 != 0 { Some(tfhd.u32()?) } else { None };
    let each_flags = if flags & 0x20 != 0 { Some(tfhd.u32()?) } else { None };
    let (v, _, mut tfdt) = full(one(&traf, b"tfdt")?)?;
    let mut time = if v == 1 { tfdt.u64()? } else { tfdt.u32()? as u64 };
    let (_, flags, mut trun) = full(one(&traf, b"trun")?)?;
    // pictures shown in another order than they are stored: this program writes none
    if flags & 0x800 != 0 {
        return None;
    }
    let each = [0x100, 0x200, 0x400].iter().filter(|f| flags & **f != 0).count() * 4;
    let n = trun.u32()? as usize;
    let offset = if flags & 1 != 0 { trun.u32()? as i32 as i64 } else { 0 };
    let first_flags = if flags & 4 != 0 { Some(trun.u32()?) } else { None };
    if n.checked_mul(each.max(1))? > trun.d.len().max(MAX_PICTURES) || (each > 0 && n * each > trun.d.len()) {
        return None;
    }
    let mut at = base.checked_add_signed(offset)?;
    let mut out = Vec::with_capacity(n.min(1 << 16));
    for i in 0..n {
        let duration = if flags & 0x100 != 0 { trun.u32()? } else { each_duration? };
        let size = if flags & 0x200 != 0 { trun.u32()? } else { each_size? };
        let of_this = if flags & 0x400 != 0 { Some(trun.u32()?) } else { None };
        let sample = of_this.or(first_flags.filter(|_| i == 0)).or(each_flags)?;
        out.push(Picture { at, size, time, duration, key: sample & 0x1_0000 == 0 });
        at = at.checked_add(size as u64)?;
        time = time.checked_add(duration as u64)?;
    }
    Some((track, out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mp4::Writer;
    use std::path::PathBuf;

    fn track() -> Track {
        Track { width: 640, height: 360, timescale: 30000, sps: vec![0x67, 66, 0xc0, 31, 1, 2, 3], pps: vec![0x68, 1, 2], created: 1_800_000_000, sound: None }
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("skrinchik-movie-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("recording.mp4")
    }

    fn tidy(path: &Path) {
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Seven pictures, key ones the first, fourth and seventh, each filled with its number;
    /// the third stays on the screen three times as long as the others.
    fn record(path: &Path) -> Writer {
        record_with(path, true)
    }

    /// Where the pointer is in picture `i` of those: nowhere in the third.
    fn spot(i: usize) -> Spot {
        (i != 2).then_some((i as i16 * 10 - 5, i as i16 * 7))
    }

    fn record_with(path: &Path, pointer: bool) -> Writer {
        let mut w = Writer::create(path, track()).unwrap();
        if pointer {
            w.tell_pointer();
        }
        for (i, (time, key)) in [(0, true), (1000, false), (2000, false), (5000, true), (6000, false), (7000, false), (8000, true)].into_iter().enumerate() {
            w.push(&vec![i as u8 + 1; 100 + i], time, key).unwrap();
            w.pointer(spot(i));
        }
        w
    }

    fn bytes_of(file: &mut File, p: &Picture) -> Vec<u8> {
        let mut data = vec![0; p.size as usize];
        file.seek(SeekFrom::Start(p.at)).unwrap();
        file.read_exact(&mut data).unwrap();
        data
    }

    #[test]
    fn a_finished_recording_is_read_back_as_it_was_written() {
        let path = temp("plain");
        record(&path).finish(9500).unwrap();
        let (movie, mut file) = Movie::open(&path).unwrap();
        let t = &movie.track;
        assert_eq!((t.width, t.height, t.timescale, t.created), (640, 360, 30000, 1_800_000_000));
        assert_eq!((t.sps.clone(), t.pps.clone()), (track().sps, track().pps));
        let p = &movie.pictures;
        assert_eq!(p.iter().map(|p| p.time).collect::<Vec<_>>(), [0, 1000, 2000, 5000, 6000, 7000, 8000]);
        assert_eq!(p.iter().map(|p| p.duration).collect::<Vec<_>>(), [1000, 1000, 3000, 1000, 1000, 1000, 1500]);
        assert_eq!(p.iter().map(|p| p.key).collect::<Vec<_>>(), [true, false, false, true, false, false, true]);
        for (i, picture) in p.iter().enumerate() {
            assert_eq!(bytes_of(&mut file, picture), vec![i as u8 + 1; 100 + i]);
        }
        assert_eq!((movie.length(), movie.millis(movie.length())), (9500, 316));
        assert_eq!(movie.spots, Some((0..7).map(spot).collect()));
        tidy(&path);
    }

    #[test]
    fn where_the_pointer_is_is_read_only_if_every_picture_is_told_of() {
        // a recording that says nothing of the pointer, finished and cut short
        let path = temp("untold");
        drop(record_with(&path, false));
        assert_eq!(Movie::open(&path).unwrap().0.spots, None);
        record_with(&path, false).finish(9500).unwrap();
        assert_eq!(Movie::open(&path).unwrap().0.spots, None);
        // one that does: the box is found, and spoilt in a few ways
        record(&path).finish(9500).unwrap();
        let whole = std::fs::read(&path).unwrap();
        let at = whole.windows(16).position(|w| w == SPOTS_BOX).unwrap();
        let open = |data: &[u8]| {
            std::fs::write(&path, data).unwrap();
            Movie::open(&path).unwrap().0
        };
        assert!(open(&whole).spots.is_some());
        // another count than there are pictures
        let mut wrong = whole.clone();
        wrong[at + 19] = 6;
        assert_eq!(open(&wrong).spots, None);
        // another name: a box of someone else, passed over
        let mut other = whole.clone();
        other[at] ^= 1;
        let movie = open(&other);
        assert_eq!((movie.spots, movie.pictures.len()), (None, 7));
        // told twice
        let (from, to) = (at - 8, at + 16 + 4 + 7 * 4);
        let mut twice = whole[..to].to_vec();
        twice.extend_from_slice(&whole[from..to]);
        twice.extend_from_slice(&whole[to..]);
        std::fs::write(&path, &twice).unwrap();
        // the pictures now lie further on than the table says: whatever is made of that, the
        // pointer is not taken from a file that tells of it twice
        if let Ok((movie, _)) = Movie::open(&path) {
            assert_eq!(movie.spots, None);
        }
        tidy(&path);
    }

    #[test]
    fn a_recording_cut_short_is_read_up_to_its_last_whole_fragment() {
        let path = temp("fragments");
        // the program stops: the last picture and the fragment being gathered are lost
        drop(record(&path));
        let (movie, mut file) = Movie::open(&path).unwrap();
        let p = &movie.pictures;
        assert_eq!(p.iter().map(|p| p.time).collect::<Vec<_>>(), [0, 1000, 2000, 5000, 6000, 7000]);
        assert_eq!(p.iter().map(|p| p.duration).collect::<Vec<_>>(), [1000, 1000, 3000, 1000, 1000, 1000]);
        assert_eq!(p.iter().map(|p| p.key).collect::<Vec<_>>(), [true, false, false, true, false, false]);
        for (i, picture) in p.iter().enumerate() {
            assert_eq!(bytes_of(&mut file, picture), vec![i as u8 + 1; 100 + i]);
        }
        assert_eq!(movie.spots, Some((0..6).map(spot).collect()));
        tidy(&path);
    }

    #[test]
    fn a_file_cut_anywhere_is_read_or_refused_but_never_trusted() {
        for (name, finish) in [("cut-plain", true), ("cut-fragments", false)] {
            let path = temp(name);
            let w = record(&path);
            if finish {
                w.finish(9500).unwrap();
            } else {
                drop(w);
            }
            let whole = std::fs::read(&path).unwrap();
            let all = Movie::open(&path).unwrap().0.pictures.len();
            let mut most = 0;
            for n in 0..whole.len() {
                std::fs::write(&path, &whole[..n]).unwrap();
                let Ok((movie, mut file)) = Movie::open(&path) else { continue };
                // what is read is really there
                for (i, p) in movie.pictures.iter().enumerate() {
                    assert_eq!(bytes_of(&mut file, p), vec![i as u8 + 1; 100 + i], "{name} cut at {n}");
                }
                assert!(movie.pictures.len() >= most && movie.pictures.len() <= all, "{name} cut at {n}");
                // and so is what it says of the pointer: of every picture read, or of none
                assert_eq!(movie.spots, Some((0..movie.pictures.len()).map(spot).collect()), "{name} cut at {n}");
                most = movie.pictures.len();
            }
            // a recording in fragments loses only its end; a plain one cut short has pictures too
            assert!(most > 0, "{name}");
            tidy(&path);
        }
    }

    #[test]
    fn bytes_changed_anywhere_in_the_headings_never_break_the_program() {
        let path = temp("changed");
        record(&path).finish(9500).unwrap();
        let whole = std::fs::read(&path).unwrap();
        let head = whole.windows(4).position(|w| w == b"mdat").unwrap();
        for at in 0..head {
            for value in [0u8, 1, 0x7f, 0xff] {
                let mut changed = whole.clone();
                changed[at] = value;
                std::fs::write(&path, &changed).unwrap();
                if let Ok((movie, _)) = Movie::open(&path) {
                    for p in &movie.pictures {
                        assert!(p.at + p.size as u64 <= changed.len() as u64, "byte {at} as {value}");
                    }
                }
            }
        }
        tidy(&path);
    }

    #[test]
    fn other_files_are_refused() {
        let path = temp("foreign");
        for data in [&b""[..], b"\x89PNG\r\n\x1a\n0000IHDR", b"\0\0\0\x08ftyp", b"\0\0\0\x08ftyp\0\0\0\x08moov", &[0xffu8; 64]] {
            std::fs::write(&path, data).unwrap();
            assert!(matches!(Movie::open(&path), Err(Unreadable::Foreign(_))), "{data:?}");
        }
        // a recording stopped before its first fragment
        drop(Writer::create(&path, track()).unwrap());
        assert!(matches!(Movie::open(&path), Err(Unreadable::Empty)));
        assert!(matches!(Movie::open(&path.with_file_name("none.mp4")), Err(Unreadable::Io(_))));
        tidy(&path);
    }

    #[test]
    fn the_picture_on_the_screen_at_a_time_is_found() {
        let path = temp("times");
        record(&path).finish(9500).unwrap();
        let (movie, _) = Movie::open(&path).unwrap();
        // the third picture stays from 2000 to 5000
        let shown: Vec<usize> = [0, 999, 1000, 2000, 4999, 5000, 8000, 9499, 9500, 1 << 40].iter().map(|t| movie.at_time(*t)).collect();
        assert_eq!(shown, [0, 0, 1, 2, 2, 3, 6, 6, 6, 6]);
        assert_eq!([0, 2, 3, 5, 6, 99].map(|i| movie.key_before(i)), [0, 0, 3, 3, 6, 6]);
        assert_eq!((movie.units(1000), movie.millis(30000)), (30000, 1000));
        tidy(&path);
    }

    /// Lists the pictures of the file named by `SKRINCHIK_TEST_MOVIE`, to be set against what
    /// another program reads from it: `time size key` on each line.
    #[test]
    #[ignore]
    fn lists_the_pictures_of_a_file() {
        let Ok(path) = std::env::var("SKRINCHIK_TEST_MOVIE") else { return };
        let (movie, _) = Movie::open(Path::new(&path)).unwrap();
        println!("track {}x{} timescale {} length {}", movie.track.width, movie.track.height, movie.track.timescale, movie.length());
        for (i, p) in movie.pictures.iter().enumerate() {
            let spot = movie.spots.as_ref().map_or("untold".to_string(), |s| s[i].map_or("away".to_string(), |(x, y)| format!("{x},{y}")));
            println!("picture {} {} {} {} {spot}", p.time, p.duration, p.size, if p.key { "K" } else { "_" });
        }
    }

    /// The seven pictures of `record` with sound: a packet for every picture, filled with a
    /// number of its own and 960 samples long, in a track of two channels.
    fn record_with_sound(path: &Path) -> Writer {
        let mut w = Writer::create(path, Track { sound: Some(Sound { channels: 2, pre_skip: 312 }), ..track() }).unwrap();
        for (i, (time, key)) in [(0, true), (1000, false), (2000, false), (5000, true), (6000, false), (7000, false), (8000, true)].into_iter().enumerate() {
            w.push(&vec![i as u8 + 1; 100 + i], time, key).unwrap();
            w.push_sound(&vec![0x80 + i as u8; 30 + i], 960);
        }
        w
    }

    fn heard(file: &mut File, p: &Packet) -> Vec<u8> {
        bytes_of(file, &Picture { at: p.at, size: p.size, time: 0, duration: 0, key: true })
    }

    #[test]
    fn the_sound_of_a_finished_recording_is_read_back_beside_its_pictures() {
        let path = temp("sound");
        let w = record_with_sound(&path);
        assert_eq!(w.sound_samples(), 7 * 960);
        w.finish(9500).unwrap();
        let (movie, mut file) = Movie::open(&path).unwrap();
        assert_eq!(movie.track.sound, Some(Sound { channels: 2, pre_skip: 312 }));
        // the pictures are as in a recording without sound
        assert_eq!(movie.pictures.iter().map(|p| p.time).collect::<Vec<_>>(), [0, 1000, 2000, 5000, 6000, 7000, 8000]);
        for (i, picture) in movie.pictures.iter().enumerate() {
            assert_eq!(bytes_of(&mut file, picture), vec![i as u8 + 1; 100 + i]);
        }
        assert_eq!(movie.sound.iter().map(|p| (p.time, p.duration)).collect::<Vec<_>>(), (0..7).map(|i| (i * 960, 960)).collect::<Vec<_>>());
        for (i, packet) in movie.sound.iter().enumerate() {
            assert_eq!(heard(&mut file, packet), vec![0x80 + i as u8; 30 + i]);
        }
        // the sound of a fragment lies right after its pictures: three, three and one of each
        let (p, s) = (&movie.pictures, &movie.sound);
        assert_eq!(s[0].at, p[2].at + p[2].size as u64);
        assert_eq!(p[3].at, s[2].at + s[2].size as u64);
        assert_eq!(s[3].at, p[5].at + p[5].size as u64);
        assert_eq!(s[6].at, p[6].at + p[6].size as u64);
        tidy(&path);
    }

    #[test]
    fn the_sound_of_a_recording_cut_short_is_read_from_its_fragments() {
        let path = temp("sound-fragments");
        let w = record_with_sound(&path);
        // the program stops here: two fragments are written, the seventh picture is not
        let (movie, mut file) = Movie::open(&path).unwrap();
        drop(w);
        assert_eq!(movie.track.sound, Some(Sound { channels: 2, pre_skip: 312 }));
        assert_eq!(movie.pictures.len(), 6);
        // the packet of the fourth picture came before that picture closed the first fragment
        assert_eq!(movie.sound.iter().map(|p| p.time).collect::<Vec<_>>(), (0..6).map(|i| i * 960).collect::<Vec<_>>());
        for (i, packet) in movie.sound.iter().enumerate() {
            assert_eq!(heard(&mut file, packet), vec![0x80 + i as u8; 30 + i]);
        }
        for (i, picture) in movie.pictures.iter().enumerate() {
            assert_eq!(bytes_of(&mut file, picture), vec![i as u8 + 1; 100 + i]);
        }
        tidy(&path);
    }

    #[test]
    fn a_track_of_sound_that_is_not_opus_is_refused() {
        let path = temp("sound-other");
        record_with_sound(&path).finish(9500).unwrap();
        let mut data = std::fs::read(&path).unwrap();
        let at = data.windows(4).position(|w| w == b"Opus").unwrap();
        data[at..at + 4].copy_from_slice(b"mp4a");
        std::fs::write(&path, &data).unwrap();
        assert!(matches!(Movie::open(&path), Err(Unreadable::Foreign(_))));
        tidy(&path);
    }
}
