//! A recording in other forms than its own: an animated GIF, and one picture of it for the
//! editor. (A smaller copy of the recording itself is written by `trim`, with the pictures
//! made smaller here.)
//!
//! A GIF holds at most 256 colours a picture and packs its pixels without loss, so it is
//! large where a recording is small. Two things keep it in bounds. A picture of it holds only
//! the pixels that are not what the screen already shows, in the box around them, with the
//! rest left see-through; and a picture is written only when something changed, ten times a
//! second at most, the one before it staying on the screen for as long as nothing did. The
//! colours of each picture are chosen for the pixels it holds.

use crate::codec::{Decoder, Yuv};
use crate::cuts::{Part, merged, paced};
use crate::movie::{Movie, Unreadable};
use crate::overlay::Layer;
use crate::follow::{Scene, Trail};
use crate::trim::{Change, Failed, Job, makes};
use egui::Color32;
use std::borrow::Cow;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// How many pictures a second a GIF has at most.
const GIF_RATE: u64 = 10;
/// How far the colour of a pixel may be from what the screen shows (the three channels
/// added up) and still count as the same. The encoder of a recording writes a still screen
/// a little differently each time it starts anew, every two seconds, and most of that stays
/// under this; what goes over it is a picture of a few thousand bytes at such a time. More
/// would take little of that away and much of the colours that are close to each other.
const SAME: u32 = 20;

// ------------------------------------------------------------ smaller pictures

/// The size of a picture `width` by `height` made `percent` of its size each way: the sides
/// even, as an encoder needs them, and in the same proportion as near as that allows.
pub fn sized(width: usize, height: usize, percent: usize) -> [usize; 2] {
    let w = ((width * percent + 100) / 200 * 2).clamp(2, (width & !1).max(2));
    [w, ((height * w + width) / (2 * width.max(1)) * 2).clamp(2, (height & !1).max(2))]
}

/// For each pixel of a side made smaller from `from` to `to` pixels, the first of the old
/// pixels it covers and how much of it each of them is.
fn shares(from: usize, to: usize) -> Vec<(usize, Vec<f32>)> {
    let step = from as f64 / to as f64;
    (0..to)
        .map(|d| {
            let (a, b) = (d as f64 * step, (d as f64 + 1.0) * step);
            let (first, last) = (a.floor() as usize, ((b.ceil() as usize).max(a.floor() as usize + 1) - 1).min(from - 1));
            let of = (first..=last).map(|s| (((s as f64 + 1.0).min(b) - (s as f64).max(a)).max(0.0) / step) as f32).collect();
            (first, of)
        })
        .collect()
}

/// One plane of a picture made smaller: every new pixel is the mean of the old ones it
/// covers, each counted for as much of it as lies under the new one.
fn shrink_plane(src: &[u8], (sw, sh): (usize, usize), (dw, dh): (usize, usize), across: &mut Vec<f32>, out: &mut Vec<u8>) {
    if (sw, sh) == (dw, dh) {
        out.extend_from_slice(&src[..sw * sh]);
        return;
    }
    let (xs, ys) = (shares(sw, dw), shares(sh, dh));
    across.clear();
    across.reserve(dw * sh);
    for row in src.chunks_exact(sw).take(sh) {
        for (first, of) in &xs {
            across.push(of.iter().zip(&row[*first..]).map(|(part, v)| part * *v as f32).sum());
        }
    }
    for (first, of) in &ys {
        for x in 0..dw {
            let v: f32 = of.iter().enumerate().map(|(n, part)| part * across[(first + n) * dw + x]).sum();
            out.push((v + 0.5).clamp(0.0, 255.0) as u8);
        }
    }
}

/// The picture `src` made smaller, `width` by `height` pixels (both even), into `out`.
pub fn shrink(src: &Yuv, width: usize, height: usize, out: &mut Yuv) {
    let (sw, sh) = (src.width, src.height);
    let (y_len, c_len) = (sw * sh, sw / 2 * (sh / 2));
    (out.width, out.height) = (width, height);
    out.data.clear();
    if src.data.len() < y_len + 2 * c_len || sw < 2 || sh < 2 || width < 2 || height < 2 {
        out.data.resize(width * height * 3 / 2, 0);
        return;
    }
    let mut across = Vec::new();
    shrink_plane(&src.data[..y_len], (sw, sh), (width, height), &mut across, &mut out.data);
    for plane in [&src.data[y_len..y_len + c_len], &src.data[y_len + c_len..]] {
        shrink_plane(plane, (sw / 2, sh / 2), (width / 2, height / 2), &mut across, &mut out.data);
    }
}

/// The frame `[left, top, width, height]` of the picture `src` (all even, inside it), into
/// `out`.
pub fn crop(src: &Yuv, [x, y, w, h]: [usize; 4], out: &mut Yuv) {
    let (sw, sh) = (src.width, src.height);
    let (y_len, c_len) = (sw * sh, sw / 2 * (sh / 2));
    (out.width, out.height) = (w, h);
    out.data.clear();
    if src.data.len() < y_len + 2 * c_len || x + w > sw || y + h > sh {
        out.data.resize(w * h * 3 / 2, 0);
        return;
    }
    for row in src.data[..y_len].chunks_exact(sw).skip(y).take(h) {
        out.data.extend_from_slice(&row[x..x + w]);
    }
    for plane in [&src.data[y_len..y_len + c_len], &src.data[y_len + c_len..y_len + 2 * c_len]] {
        for row in plane.chunks_exact(sw / 2).skip(y / 2).take(h / 2) {
            out.data.extend_from_slice(&row[x / 2..x / 2 + w / 2]);
        }
    }
}

/// Makes the part `camera` of a picture (left, top, width, height, which need not be whole
/// pixels) fill its frame `[left, top, width, height]` (all even, inside the picture): what
/// lies in that part is shown larger, each pixel mixed from the four it falls between. The
/// rest of the picture stays as it is. `spare` is memory to work in.
pub fn zoom(yuv: &mut Yuv, camera: [f32; 4], [x, y, w, h]: [usize; 4], spare: &mut Yuv) {
    let (sw, sh) = (yuv.width, yuv.height);
    let (y_len, c_len) = (sw * sh, sw / 2 * (sh / 2));
    if yuv.data.len() < y_len + 2 * c_len || x + w > sw || y + h > sh || w < 2 || h < 2 || camera.iter().any(|v| !v.is_finite()) || camera[2] <= 0.0 || camera[3] <= 0.0 {
        return;
    }
    spare.data.clone_from(&yuv.data);
    let (ys, cs) = yuv.data.split_at_mut(y_len);
    zoom_plane(&spare.data[..y_len], (sw, sh), ys, [x, y, w, h], camera);
    let (us, vs) = cs.split_at_mut(c_len);
    let half = camera.map(|v| v / 2.0);
    zoom_plane(&spare.data[y_len..y_len + c_len], (sw / 2, sh / 2), us, [x / 2, y / 2, w / 2, h / 2], half);
    zoom_plane(&spare.data[y_len + c_len..], (sw / 2, sh / 2), vs, [x / 2, y / 2, w / 2, h / 2], half);
}

fn zoom_plane(src: &[u8], (sw, sh): (usize, usize), dst: &mut [u8], [x, y, w, h]: [usize; 4], camera: [f32; 4]) {
    // for each pixel along a side of the frame: the pixel of the picture before the place
    // it shows, and how far on from that one the place is, of 256
    let along = |n: usize, from: f32, long: f32, most: usize| -> Vec<(usize, u32)> {
        (0..n)
            .map(|i| {
                let at = (from + (i as f32 + 0.5) * long / n as f32 - 0.5).clamp(0.0, (most - 1) as f32);
                let before = (at as usize).min(most - 1);
                (before, ((at - before as f32) * 256.0) as u32)
            })
            .collect()
    };
    if sw == 0 || sh == 0 {
        return;
    }
    let (across, down) = (along(w, camera[0], camera[2], sw), along(h, camera[1], camera[3], sh));
    for (row, &(r, g)) in down.iter().enumerate() {
        let (upper, lower) = (&src[r * sw..][..sw], &src[(r + 1).min(sh - 1) * sw..][..sw]);
        let out = &mut dst[(y + row) * sw + x..][..w];
        for (o, &(c, f)) in out.iter_mut().zip(&across) {
            let next = (c + 1).min(sw - 1);
            let top = upper[c] as u32 * (256 - f) + upper[next] as u32 * f;
            let bottom = lower[c] as u32 * (256 - f) + lower[next] as u32 * f;
            *o = ((top * (256 - g) + bottom * g + (1 << 15)) >> 16) as u8;
        }
    }
}

// ------------------------------------------------------------ the pictures of a recording

fn unreadable(e: Unreadable) -> Failed {
    match e {
        Unreadable::Io(e) => Failed::Other(e.to_string()),
        Unreadable::Foreign(what) => Failed::Other(what.into()),
        Unreadable::Empty => Failed::Other("the recording holds no pictures".into()),
    }
}

/// The pictures of a recording, decoded one after the other.
struct Reel {
    movie: Movie,
    file: std::fs::File,
    decoder: Decoder,
    /// The picture the decoder was given last: the next one in line can follow it at once.
    decoded: Option<usize>,
    data: Vec<u8>,
}

impl Reel {
    fn open(from: &Path) -> Result<Reel, Failed> {
        let (movie, file) = Movie::open(from).map_err(unreadable)?;
        let decoder = Decoder::new(&movie.track.sps, &movie.track.pps)?;
        Ok(Reel { movie, file, decoder, decoded: None, data: Vec::new() })
    }

    /// Picture `i` as the encoder would take it, into `yuv`: decoded from the key picture
    /// before it, unless the decoder has just come by.
    fn picture(&mut self, i: usize, yuv: &mut Yuv, job: Option<&Job>) -> Result<(), Failed> {
        let pictures = &self.movie.pictures;
        let begin = if i > 0 && self.decoded == Some(i - 1) { i } else { self.movie.key_before(i) };
        for j in begin..=i {
            if job.is_some_and(|job| job.cancel.load(Ordering::Relaxed)) {
                return Err(Failed::Cancelled);
            }
            self.data.resize(pictures[j].size as usize, 0);
            self.file.seek(SeekFrom::Start(pictures[j].at))?;
            self.file.read_exact(&mut self.data)?;
            self.decoded = None;
            let picture = self.decoder.decode(&self.data, pictures[j].key)?.ok_or_else(|| "the decoder gave no picture".to_string())?;
            if j == i {
                let planes = picture.planes().ok_or_else(|| "the decoder gave a picture that is not whole".to_string())?;
                if (planes.width as u32, planes.height as u32) != (self.movie.track.width, self.movie.track.height) {
                    return Err(Failed::Other("the pictures are not of the size the recording says".into()));
                }
                planes.copy_to(yuv);
            }
        }
        self.decoded = Some(i);
        Ok(())
    }
}

/// The picture of the recording `from` that is on the screen at `time` (in units of its
/// track), as large as it was recorded, with `note` drawn on it; only the `frame` of it, if
/// one is given, and with what is made of the pointer in the parts `follow`.
pub fn picture(from: &Path, time: u64, note: Option<&Layer>, frame: Option<[usize; 4]>, follow: &[crate::cuts::Followed]) -> Result<image::RgbaImage, Failed> {
    let mut reel = Reel::open(from)?;
    let mut yuv = Yuv::default();
    reel.picture(reel.movie.at_time(time), &mut yuv, None)?;
    // what is drawn is in the picture: it is shown larger with it
    match Trail::of(&reel.movie).filter(|_| !follow.is_empty()) {
        Some(trail) => {
            let kept = (Change { crop: frame, ..Change::default() }).frame(yuv.width, yuv.height)?;
            let scene = Scene::new(&trail, follow, kept, [yuv.width, yuv.height], reel.movie.track.timescale as u64);
            scene.apply(&scene.view(time), &mut yuv, scene.light().as_ref(), note, &mut Yuv::default());
        }
        None => {
            if let Some(note) = note {
                note.lay(&mut yuv);
            }
        }
    }
    if let Some(frame) = (Change { crop: frame, ..Change::default() }).frame(yuv.width, yuv.height)? {
        let whole = std::mem::take(&mut yuv);
        crop(&whole, frame, &mut yuv);
    }
    let mut pixels = Vec::new();
    let (w, h) = yuv.as_planes().ok_or_else(|| "the picture is not whole".to_string())?.paint(1, &mut pixels);
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.r(), p.g(), p.b(), 255]).collect();
    image::RgbaImage::from_raw(w as u32, h as u32, bytes).ok_or_else(|| Failed::Other("the picture is not whole".into()))
}

// ------------------------------------------------------------ the colours of a picture

/// The colours a picture of a GIF is written in: at most 255 of them (one more number is
/// kept for the pixels that are left see-through), and which of them stands for each colour
/// there is. Colours are told apart by the first five bits of red, green and blue.
struct Colours {
    list: Vec<[u8; 3]>,
    of: Vec<u8>,
    // how many pixels have each colour, and their red, green and blue added up
    count: Vec<u32>,
    sum: Vec<[u32; 3]>,
    used: Vec<u16>,
}

fn bucket(c: Color32) -> usize {
    (c.r() as usize >> 3) << 10 | (c.g() as usize >> 3) << 5 | c.b() as usize >> 3
}

impl Colours {
    fn new() -> Colours {
        Colours { list: Vec::new(), of: vec![0; 1 << 15], count: vec![0; 1 << 15], sum: vec![[0; 3]; 1 << 15], used: Vec::new() }
    }

    /// Forgets the pixels counted so far.
    fn clear(&mut self) {
        for b in self.used.drain(..) {
            self.count[b as usize] = 0;
            self.sum[b as usize] = [0; 3];
        }
    }

    fn count(&mut self, c: Color32) {
        let b = bucket(c);
        if self.count[b] == 0 {
            self.used.push(b as u16);
        }
        self.count[b] += 1;
        for (sum, v) in self.sum[b].iter_mut().zip([c.r(), c.g(), c.b()]) {
            *sum += v as u32;
        }
    }

    /// Chooses at most `most` colours for the pixels that were counted: the colours there
    /// are, where they are few enough; else the box of all of them is cut in two again and
    /// again, each time the box that is longest and holds most, at the pixel in its middle,
    /// and every box is one colour, the mean of its pixels.
    fn choose(&mut self, most: usize) {
        let part = |b: u16, axis: usize| (b >> (10 - 5 * axis)) & 31;
        let mut boxes: Vec<(usize, usize)> = vec![(0, self.used.len())];
        // how long a box is along its longest side, and which side that is
        let long = |used: &[u16]| -> (u16, usize) {
            (0..3).map(|axis| (used.iter().map(|b| part(*b, axis)).max().unwrap_or(0) - used.iter().map(|b| part(*b, axis)).min().unwrap_or(0), axis)).max().unwrap_or((0, 0))
        };
        while boxes.len() < most.min(self.used.len()) {
            let score = |&(a, b): &(usize, usize)| {
                let pixels: u64 = self.used[a..b].iter().map(|u| self.count[*u as usize] as u64).sum();
                (long(&self.used[a..b]).0 as f64 + 0.5) * (pixels as f64).sqrt()
            };
            let Some(n) = (0..boxes.len()).filter(|n| boxes[*n].1 - boxes[*n].0 > 1).max_by(|x, y| score(&boxes[*x]).total_cmp(&score(&boxes[*y]))) else { break };
            let (a, b) = boxes[n];
            let axis = long(&self.used[a..b]).1;
            self.used[a..b].sort_unstable_by_key(|u| part(*u, axis));
            let half = self.used[a..b].iter().map(|u| self.count[*u as usize] as u64).sum::<u64>() / 2;
            let mut seen = 0;
            let mut cut = a + 1;
            for (i, u) in self.used[a..b].iter().enumerate() {
                seen += self.count[*u as usize] as u64;
                if seen >= half {
                    cut = (a + i + 1).clamp(a + 1, b - 1);
                    break;
                }
            }
            boxes[n] = (a, cut);
            boxes.push((cut, b));
        }
        self.list.clear();
        for (n, (a, b)) in boxes.into_iter().enumerate() {
            let (mut pixels, mut sum) = (0u64, [0u64; 3]);
            for u in &self.used[a..b] {
                pixels += self.count[*u as usize] as u64;
                for k in 0..3 {
                    sum[k] += self.sum[*u as usize][k] as u64;
                }
                self.of[*u as usize] = n as u8;
            }
            let pixels = pixels.max(1);
            self.list.push([((sum[0] + pixels / 2) / pixels) as u8, ((sum[1] + pixels / 2) / pixels) as u8, ((sum[2] + pixels / 2) / pixels) as u8]);
        }
    }
}

// ------------------------------------------------------------ the file

/// A GIF being written: what it shows now, and the picture that is on the screen until the
/// next one comes, which is written only then, when it is known for how long it stays.
struct Gif<W: Write> {
    out: gif::Encoder<W>,
    width: usize,
    height: usize,
    shown: Vec<Color32>,
    held: Option<gif::Frame<'static>>,
    /// For how many tenths of a second what is held stays on the screen.
    ticks: u64,
    colours: Colours,
    /// How many pictures were written, for the tests.
    written: usize,
}

fn gif_error(e: gif::EncodingError) -> Failed {
    Failed::Other(e.to_string())
}

impl<W: Write> Gif<W> {
    fn new(to: W, width: usize, height: usize) -> Result<Gif<W>, Failed> {
        if width == 0 || height == 0 || width > u16::MAX as usize || height > u16::MAX as usize {
            return Err(Failed::Other("a GIF cannot be of this size".into()));
        }
        let mut out = gif::Encoder::new(to, width as u16, height as u16, &[]).map_err(gif_error)?;
        out.set_repeat(gif::Repeat::Infinite).map_err(gif_error)?;
        Ok(Gif { out, width, height, shown: Vec::new(), held: None, ticks: 0, colours: Colours::new(), written: 0 })
    }

    /// The picture `pixels` is on the screen for the next `ticks` tenths of a second.
    fn show(&mut self, pixels: &[Color32], ticks: u64) -> Result<(), Failed> {
        let (w, h) = (self.width, self.height);
        if pixels.len() != w * h {
            return Err(Failed::Other("a picture of another size than the GIF".into()));
        }
        let first = self.shown.is_empty();
        let differs = |a: Color32, b: Color32| a.r().abs_diff(b.r()) as u32 + a.g().abs_diff(b.g()) as u32 + a.b().abs_diff(b.b()) as u32 > SAME;
        // the box around what is not on the screen yet
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        if first {
            (x0, y0, x1, y1) = (0, 0, w, h);
        } else {
            for (y, (now, was)) in pixels.chunks_exact(w).zip(self.shown.chunks_exact(w)).enumerate() {
                let Some(left) = (0..w).find(|x| differs(now[*x], was[*x])) else { continue };
                let right = (left..w).rev().find(|x| differs(now[*x], was[*x])).unwrap_or(left);
                (x0, x1) = (x0.min(left), x1.max(right + 1));
                (y0, y1) = (y0.min(y), y + 1);
            }
        }
        if x1 <= x0 {
            // nothing changed: what is on the screen stays there longer
            self.ticks += ticks;
            return Ok(());
        }
        self.flush()?;
        self.colours.clear();
        let changed = |i: usize| first || differs(pixels[i], self.shown[i]);
        for y in y0..y1 {
            for i in y * w + x0..y * w + x1 {
                if changed(i) {
                    self.colours.count(pixels[i]);
                }
            }
        }
        self.colours.choose(255);
        let clear = self.colours.list.len() as u8;
        let mut buffer = Vec::with_capacity((x1 - x0) * (y1 - y0));
        for y in y0..y1 {
            for i in y * w + x0..y * w + x1 {
                buffer.push(if changed(i) { self.colours.of[bucket(pixels[i])] } else { clear });
            }
        }
        if first {
            self.shown = pixels.to_vec();
        } else {
            for y in y0..y1 {
                for i in y * w + x0..y * w + x1 {
                    if differs(pixels[i], self.shown[i]) {
                        self.shown[i] = pixels[i];
                    }
                }
            }
        }
        // a table of colours has two, four, eight... of them
        let mut palette: Vec<u8> = self.colours.list.iter().flatten().copied().collect();
        let entries = (self.colours.list.len() + 1).next_power_of_two().max(2);
        palette.resize(entries * 3, 0);
        self.held = Some(gif::Frame {
            left: x0 as u16,
            top: y0 as u16,
            width: (x1 - x0) as u16,
            height: (y1 - y0) as u16,
            dispose: gif::DisposalMethod::Keep,
            transparent: (!first).then_some(clear),
            palette: Some(palette),
            buffer: Cow::Owned(buffer),
            ..Default::default()
        });
        self.ticks = ticks;
        Ok(())
    }

    /// Writes the picture that is held, now that it is known how long it is shown.
    fn flush(&mut self) -> Result<(), Failed> {
        let Some(mut frame) = self.held.take() else { return Ok(()) };
        // times are written in hundredths of a second, in sixteen bits: what stays longer
        // than that holds is followed by pictures that change nothing
        let mut left = self.ticks * (100 / GIF_RATE);
        loop {
            frame.delay = left.min(u16::MAX as u64) as u16;
            left -= frame.delay as u64;
            self.out.write_frame(&frame).map_err(gif_error)?;
            self.written += 1;
            if left == 0 {
                return Ok(());
            }
            frame = gif::Frame { width: 1, height: 1, dispose: gif::DisposalMethod::Keep, transparent: Some(0), palette: Some(vec![0; 6]), buffer: Cow::Owned(vec![0]), ..Default::default() };
        }
    }

    fn finish(mut self) -> Result<W, Failed> {
        self.flush()?;
        self.out.into_inner().map_err(gif_error)
    }
}

/// Writes the `parts` of the recording `from`, one after the other, with the `notes` drawn
/// on them (see `trim`), to the GIF `to`: its pictures cut to the frame, made the size and
/// played at the pace that `change` says. It plays over and over.
pub fn gif(from: &Path, to: &Path, parts: &[Part], notes: &[(Part, Layer)], change: &Change, job: &Job) -> Result<(), Failed> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    // under another name until it is whole, as a cut is
    let tmp = to.with_extension(format!("gif.{}-{}.tmp", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
    let done = write_gif(from, &tmp, parts, notes, change, job).and_then(|()| {
        if job.cancel.load(Ordering::Relaxed) {
            return Err(Failed::Cancelled);
        }
        std::fs::rename(&tmp, to).map_err(Failed::from)
    });
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

fn write_gif(from: &Path, to: &Path, parts: &[Part], notes: &[(Part, Layer)], change: &Change, job: &Job) -> Result<(), Failed> {
    let mut reel = Reel::open(from)?;
    let length = reel.movie.length();
    let frame = change.frame(reel.movie.track.width as usize, reel.movie.track.height as usize)?;
    let size = change.size.unwrap_or_else(|| frame.map_or([reel.movie.track.width as usize, reel.movie.track.height as usize], |f| [f[2], f[3]]));
    let kept: Vec<(u64, u64, usize, usize)> = merged(parts, length).into_iter().map(|(start, end)| (start, end, reel.movie.at_time(start), reel.movie.at_time(end - 1))).collect();
    if kept.is_empty() {
        return Err(Failed::Other("nothing is left of the recording".into()));
    }
    job.total.store(kept.iter().map(|&(_, _, first, last)| (last - first + 1) as u64).sum(), Ordering::Relaxed);
    // the times a picture of the GIF may come at: so many a second, counted from its start
    let tick = (reel.movie.track.timescale as u64 / GIF_RATE).max(1);
    let mut out = Gif::new(std::io::BufWriter::new(std::fs::File::create(to)?), size[0], size[1])?;
    let (mut whole, mut yuv, mut framed, mut small, mut spare, mut pixels) = (Yuv::default(), Yuv::default(), Yuv::default(), Yuv::default(), Yuv::default(), Vec::new());
    // what is made of the pointer, if the recording says where it is
    let trail = if change.follow.is_empty() { None } else { Trail::of(&reel.movie) };
    let scale = reel.movie.track.timescale as u64;
    let scene = trail.as_ref().map(|t| Scene::new(t, &change.follow, frame, [reel.movie.track.width as usize, reel.movie.track.height as usize], scale));
    let light = scene.as_ref().and_then(|s| s.light());
    // how long the parts written so far are: where the next one starts in the GIF
    let mut written = 0;
    for (start, end, first, last) in kept {
        for i in first..=last {
            // the picture is decoded in any case: the next one is made from it
            reel.picture(i, &mut whole, Some(job))?;
            let (from, to) = (reel.movie.pictures[i].time.max(start), reel.movie.pictures.get(i + 1).map_or(length, |p| p.time).min(end));
            let makes = makes(from, to, notes, scene.as_ref(), &change.pace, scale);
            for (n, made) in makes.iter().enumerate() {
                let (at, note) = (made.at, made.note);
                let until = makes.get(n + 1).map_or(to, |next| next.at);
                // it is seen in the GIF from the first of those times it is on the screen at
                // (at the pace of the part, counted from its start)
                let then = |at: u64| written + paced(&change.pace, start, at);
                let (a, b) = (then(at).div_ceil(tick), then(until).div_ceil(tick));
                if a >= b {
                    continue;
                }
                // what is drawn or changed is so on a copy: the picture may be shown again
                // with another note, or with the pointer made something else of
                let picture = if made.drawn() {
                    (yuv.width, yuv.height) = (whole.width, whole.height);
                    yuv.data.clone_from(&whole.data);
                    let note = note.map(|n| &notes[n].1);
                    match &scene {
                        Some(scene) => scene.apply(&made.view, &mut yuv, light.as_ref(), note, &mut spare),
                        None => {
                            if let Some(note) = note {
                                note.lay(&mut yuv);
                            }
                        }
                    }
                    &yuv
                } else {
                    &whole
                };
                let picture = match frame {
                    Some(frame) => {
                        crop(picture, frame, &mut framed);
                        &framed
                    }
                    None => picture,
                };
                let picture = if [picture.width, picture.height] == size {
                    picture
                } else {
                    shrink(picture, size[0], size[1], &mut small);
                    &small
                };
                picture.as_planes().ok_or_else(|| "the picture is not whole".to_string())?.paint(1, &mut pixels);
                out.show(&pixels, b - a)?;
            }
            job.done.fetch_add(1, Ordering::Relaxed);
        }
        written += paced(&change.pace, start, end);
    }
    out.finish()?.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture of one brightness, with no colour.
    fn flat(w: usize, h: usize, grey: u8) -> Yuv {
        let mut data = vec![grey; w * h];
        data.resize(w * h * 3 / 2, 128);
        Yuv { width: w, height: h, data }
    }

    #[test]
    fn a_smaller_size_has_even_sides_in_the_same_proportion() {
        assert_eq!(sized(1280, 720, 100), [1280, 720]);
        assert_eq!(sized(1280, 720, 75), [960, 540]);
        assert_eq!(sized(1280, 720, 50), [640, 360]);
        assert_eq!(sized(1280, 720, 33), [422, 238]);
        assert_eq!(sized(1920, 1080, 33), [634, 356]);
        // odd sides, and sizes too small to halve
        assert_eq!(sized(1281, 721, 100), [1280, 720]);
        assert_eq!(sized(2, 2, 33), [2, 2]);
        assert_eq!(sized(100, 3000, 50), [50, 1500]);
    }

    #[test]
    fn a_picture_made_smaller_is_the_mean_of_what_it_covers() {
        // what is of one colour stays so, at any size
        let mut out = Yuv::default();
        for (w, h) in [(32, 16), (48, 20), (22, 10), (64, 36), (2, 2)] {
            shrink(&flat(64, 36, 77), w, h, &mut out);
            assert_eq!((out.width, out.height, out.data.len()), (w, h, w * h * 3 / 2));
            assert!(out.data[..w * h].iter().all(|v| *v == 77) && out.data[w * h..].iter().all(|v| *v == 128), "{w}x{h}");
        }
        // at half the size each pixel is the mean of four
        let mut src = flat(8, 4, 0);
        for (i, v) in src.data[..32].iter_mut().enumerate() {
            *v = (i * 7) as u8;
        }
        shrink(&src, 4, 2, &mut out);
        for y in 0..2 {
            for x in 0..4 {
                let four: u32 = [(0, 0), (1, 0), (0, 1), (1, 1)].iter().map(|(dx, dy)| src.data[(y * 2 + dy) * 8 + x * 2 + dx] as u32).sum();
                assert_eq!(out.data[y * 4 + x] as u32, (four + 2) / 4, "at {x}, {y}");
            }
        }
        // at two thirds a pixel is made of one old pixel and half of the next
        let mut src = flat(6, 6, 0);
        src.data[..6].copy_from_slice(&[0, 60, 120, 180, 240, 30]);
        shrink(&src, 4, 4, &mut out);
        assert_eq!(out.data[..4], [13, 67, 133, 67]);
        // the same size is a copy, and a picture that is not whole makes a black one
        shrink(&src, 6, 6, &mut out);
        assert_eq!(out.data, src.data);
        shrink(&Yuv { width: 8, height: 8, data: vec![1; 10] }, 4, 4, &mut out);
        assert_eq!((out.width, out.data.len()), (4, 24));
    }

    #[test]
    fn few_colours_are_kept_as_they_are_and_many_are_shared_out() {
        let mut c = Colours::new();
        let three = [Color32::from_rgb(255, 0, 0), Color32::from_rgb(0, 200, 30), Color32::from_rgb(20, 20, 250)];
        for (n, colour) in three.iter().enumerate() {
            for _ in 0..=n * 10 {
                c.count(*colour);
            }
        }
        c.choose(255);
        assert_eq!(c.list.len(), 3);
        for colour in three {
            assert_eq!(c.list[c.of[bucket(colour)] as usize], [colour.r(), colour.g(), colour.b()]);
        }
        // more colours than there is room for: each pixel gets one near its own
        c.clear();
        let many: Vec<Color32> = (0..4000u32).map(|i| Color32::from_rgb((i * 37 % 256) as u8, (i * 91 % 256) as u8, (i * 13 % 256) as u8)).collect();
        for colour in &many {
            c.count(*colour);
        }
        c.choose(255);
        assert_eq!(c.list.len(), 255);
        let far = many.iter().map(|m| {
            let got = c.list[c.of[bucket(*m)] as usize];
            got[0].abs_diff(m.r()) as u32 + got[1].abs_diff(m.g()) as u32 + got[2].abs_diff(m.b()) as u32
        });
        let (worst, mean) = (far.clone().max().unwrap(), far.sum::<u32>() / many.len() as u32);
        assert!(worst < 120 && mean < 45, "worst {worst}, mean {mean}");
        // a picture of two colours where one has nearly all the pixels keeps the other
        c.clear();
        for _ in 0..100_000 {
            c.count(Color32::from_rgb(30, 30, 30));
        }
        c.count(Color32::from_rgb(250, 250, 250));
        c.choose(2);
        assert_eq!(c.list, [[30, 30, 30], [250, 250, 250]]);
        c.clear();
        c.choose(255);
        assert_eq!(c.list.len(), 1);
    }

    /// What a GIF shows, picture after picture: for how many thousandths of a second, and
    /// the whole screen then.
    fn played(bytes: &[u8]) -> Vec<(u32, image::RgbaImage)> {
        use image::AnimationDecoder;
        let frames = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes)).unwrap().into_frames().collect_frames().unwrap();
        frames.into_iter().map(|f| (f.delay().numer_denom_ms().0 / f.delay().numer_denom_ms().1, f.into_buffer())).collect()
    }

    #[test]
    fn a_gif_holds_a_picture_for_each_change_and_only_what_changed() {
        let (w, h) = (40, 20);
        let blue = Color32::from_rgb(20, 60, 200);
        let mut a = vec![blue; w * h];
        let mut gif = Gif::new(Vec::new(), w, h).unwrap();
        gif.show(&a, 3).unwrap();
        // the same again, and nearly the same: no picture
        gif.show(&a, 2).unwrap();
        let noisy: Vec<Color32> = a.iter().enumerate().map(|(i, c)| Color32::from_rgb(c.r() + (i % 5) as u8, c.g() - (i % 4) as u8, c.b() + (i % 3) as u8)).collect();
        gif.show(&noisy, 1).unwrap();
        // a small square changes
        for y in 5..9 {
            for x in 10..16 {
                a[y * w + x] = Color32::from_rgb(240, 240, 10);
            }
        }
        gif.show(&a, 4).unwrap();
        // and goes again
        let back = vec![blue; w * h];
        gif.show(&back, 1).unwrap();
        assert!(gif.held.as_ref().is_some_and(|f| (f.left, f.top, f.width, f.height) == (10, 5, 6, 4)));
        let bytes = gif.finish().unwrap();
        let frames = played(&bytes);
        assert_eq!(frames.iter().map(|f| f.0).collect::<Vec<_>>(), [600, 400, 100]);
        assert!(frames.iter().all(|f| f.1.dimensions() == (w as u32, h as u32)));
        let at = |n: usize, x: u32, y: u32| frames[n].1.get_pixel(x, y).0;
        assert_eq!((at(0, 12, 6), at(1, 12, 6), at(1, 9, 6), at(1, 16, 8), at(2, 12, 6)), ([20, 60, 200, 255], [240, 240, 10, 255], [20, 60, 200, 255], [20, 60, 200, 255], [20, 60, 200, 255]));
        // it plays over and over
        assert!(bytes.windows(11).any(|w| w == b"NETSCAPE2.0"));
    }

    #[test]
    fn a_picture_that_stays_longer_than_a_gif_can_say_is_followed_by_ones_that_change_nothing() {
        let grey = vec![Color32::from_gray(90); 16];
        let mut gif = Gif::new(Vec::new(), 4, 4).unwrap();
        // two hours
        gif.show(&grey, 2 * 3600 * GIF_RATE).unwrap();
        gif.show(&[Color32::WHITE; 16], 1).unwrap();
        assert_eq!(gif.written, 11);
        let frames = played(&gif.finish().unwrap());
        assert_eq!(frames.iter().map(|f| f.0 as u64).sum::<u64>(), 2 * 3600 * 1000 + 100);
        assert!(frames[..frames.len() - 1].iter().all(|f| f.1.get_pixel(2, 2).0 == [90, 90, 90, 255]));
        assert_eq!(frames.last().unwrap().1.get_pixel(2, 2).0, [255, 255, 255, 255]);
        // a size no GIF has
        assert!(Gif::new(Vec::new(), 0, 4).is_err() && Gif::new(Vec::new(), 70_000, 4).is_err());
        assert!(Gif::new(Vec::new(), 4, 4).unwrap().show(&grey[..8], 1).is_err());
    }

    fn boxed(w: usize, h: usize, (x0, y0, x1, y1): (usize, usize, usize, usize), grey: u8) -> Layer {
        let mut rgba = vec![0u8; w * h * 4];
        for y in y0..y1 {
            for x in x0..x1 {
                rgba[(y * w + x) * 4..][..4].copy_from_slice(&[grey, grey, grey, 255]);
            }
        }
        Layer::new(&rgba, w, h).unwrap()
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    /// With the real library: `SKRINCHIK_DATA_DIR=<folder with codecs/> cargo test export -- --ignored`.
    #[test]
    #[ignore]
    fn a_gif_of_a_recording_shows_what_is_kept_of_it_with_its_notes() {
        use crate::player::tests::{END, TICKS, grey, record, temp};
        let from = temp("gif");
        let to = from.with_file_name("out.gif");
        let (w, h) = (320, 240);
        record(&from, w, h);
        let light = 250u8;
        // a note from the middle of a long picture into what is cut out
        let notes = [((20_000, 70_000), boxed(w, h, (w / 2 - 20, h / 2 - 20, w / 2 + 20, h / 2 + 20), light))];
        let parts = [(0, 35), (69, END)];
        let units: Vec<Part> = parts.iter().map(|p: &(u64, u64)| (p.0 * 1000, p.1 * 1000)).collect();
        for size in [[320, 240], [160, 120], [106, 80]] {
            let job = Job::default();
            gif(&from, &to, &units, &notes, &Change { size: Some(size), ..Change::default() }, &job).unwrap();
            assert_eq!((job.done.load(Ordering::Relaxed), job.total.load(Ordering::Relaxed)), (9, 9), "{size:?}");
            let frames = played(&std::fs::read(&to).unwrap());
            // 41 thirtieths of a second are kept: fourteen tenths, the last one begun
            assert_eq!(frames.iter().map(|f| f.0).collect::<Vec<_>>(), [100, 600, 400, 100, 100, 100], "{size:?}");
            let mut tenth = 0;
            for (millis, screen) in &frames {
                assert_eq!(screen.dimensions(), (size[0] as u32, size[1] as u32));
                for _ in 0..millis / 100 {
                    // where this tenth of a second is in the recording, and which picture is there
                    let at = tenth * 3;
                    let then = if at < 35 { at } else { at - 35 + 69 };
                    let i = TICKS.iter().rposition(|t| *t <= then).unwrap();
                    let drawn = (20..70).contains(&then);
                    let see = |across: f32| screen.get_pixel((size[0] as f32 * across) as u32, size[1] as u32 / 2).0;
                    let near = |got: [u8; 4], want: u8| got[..3].iter().all(|v| v.abs_diff(want) <= 12) && got[3] == 255;
                    assert!(near(see(0.5), if drawn { light } else { grey(i) }), "the middle at tenth {tenth} of {size:?}: {:?}", see(0.5));
                    assert!(near(see(0.41), grey(i)), "beside the note at tenth {tenth} of {size:?}: {:?}", see(0.41));
                    tenth += 1;
                }
            }
            assert_eq!(tenth, 14);
            assert_eq!(files(to.parent().unwrap()), ["out.gif", "recording.mp4"]);
        }
        // called off or failed, nothing is left
        std::fs::remove_file(&to).unwrap();
        let job = Job::default();
        job.cancel.store(true, Ordering::Relaxed);
        let small = Change { size: Some([160, 120]), ..Change::default() };
        assert!(matches!(gif(&from, &to, &units, &notes, &small, &job), Err(Failed::Cancelled)));
        assert!(gif(&from, &to, &[(5, 5)], &[], &small, &Job::default()).is_err());
        assert!(gif(&from.with_file_name("none.mp4"), &to, &units, &[], &small, &Job::default()).is_err());
        assert_eq!(files(to.parent().unwrap()), ["recording.mp4"]);
        let _ = std::fs::remove_dir_all(from.parent().unwrap());
    }

    /// With the real library: `SKRINCHIK_DATA_DIR=<folder with codecs/> cargo test export -- --ignored`.
    #[test]
    #[ignore]
    fn a_gif_keeps_to_the_frame_and_the_pace_of_the_recording() {
        use crate::player::tests::{END, TICKS, grey, record, temp};
        let from = temp("gif-frame");
        let to = from.with_file_name("out.gif");
        let (w, h) = (320, 240);
        record(&from, w, h);
        let light = 250u8;
        let notes = [((40_000, 60_000), boxed(w, h, (w / 2 - 20, h / 2 - 20, w / 2 + 20, h / 2 + 20), light))];
        // the first 35 thirtieths of a second twice as fast, the rest as it was recorded
        let pace = vec![((0, 35_000), 200)];
        for (crop, size) in [(Some([100, 80, 120, 80]), None), (Some([100, 80, 120, 80]), Some([60, 40])), (None, None)] {
            let name = format!("{crop:?} at {size:?}");
            gif(&from, &to, &[(0, END * 1000)], &notes, &Change { crop, size, pace: pace.clone(), ..Change::default() }, &Job::default()).unwrap();
            let frames = played(&std::fs::read(&to).unwrap());
            // 17.5 and 40 thirtieths of a second: twenty tenths, the last one begun
            assert_eq!(frames.iter().map(|f| f.0).sum::<u32>(), 2000, "{name}");
            let [gw, gh] = size.unwrap_or(crop.map_or([w, h], |c| [c[2], c[3]]));
            let mut tenth = 0u64;
            for (millis, screen) in &frames {
                assert_eq!(screen.dimensions(), (gw as u32, gh as u32), "{name}");
                for _ in 0..millis / 100 {
                    // where this tenth of a second is in the recording, in thousandths of a
                    // thirtieth, and which picture is there
                    let at = tenth * 3000;
                    let then = if at < 17_500 { at * 2 } else { 35_000 + at - 17_500 };
                    let i = TICKS.iter().rposition(|t| *t * 1000 <= then).unwrap();
                    let drawn = (40_000..60_000).contains(&then);
                    let see = |across: f32, down: f32| screen.get_pixel((gw as f32 * across) as u32, (gh as f32 * down) as u32).0;
                    let near = |got: [u8; 4], want: u8| got[..3].iter().all(|v| v.abs_diff(want) <= 14) && got[3] == 255;
                    assert!(near(see(0.5, 0.5), if drawn { light } else { grey(i) }), "the middle at tenth {tenth} of {name}: {:?}", see(0.5, 0.5));
                    // a little in from the left top corner of the frame there is a light
                    // stripe, where the whole picture has a dark one
                    let corner = see(0.134, 0.1);
                    assert!(if crop.is_some() { corner[0] > 150 } else { corner[0] < 90 }, "the corner at tenth {tenth} of {name}: {corner:?}");
                    tenth += 1;
                }
            }
            assert_eq!(tenth, 20, "{name}");
        }
        // one picture of it, cut to the frame
        let image = picture(&from, 50_500, Some(&notes[0].1), Some([100, 80, 120, 80]), &[]).unwrap();
        assert_eq!(image.dimensions(), (120, 80));
        assert!(image.get_pixel(60, 40).0[..3].iter().all(|v| v.abs_diff(light) <= 8) && image.get_pixel(16, 8).0[0] > 150);
        let i = TICKS.iter().rposition(|t| *t <= 50).unwrap();
        assert!(image.get_pixel(25, 40).0[..3].iter().all(|v| v.abs_diff(grey(i)) <= 8), "{:?}", image.get_pixel(25, 40));
        // a frame the pictures do not have
        assert!(picture(&from, 0, None, Some([100, 80, 400, 80]), &[]).is_err());
        assert!(gif(&from, &to, &[(0, END * 1000)], &[], &Change { crop: Some([1, 0, 20, 20]), ..Change::default() }, &Job::default()).is_err());
        let _ = std::fs::remove_dir_all(from.parent().unwrap());
    }

    #[test]
    fn a_part_of_a_picture_is_made_to_fill_its_frame() {
        // brightness that grows by ten from each pixel to the next, colour by row
        let (w, h) = (16usize, 8usize);
        let mut yuv = Yuv { width: w, height: h, data: Vec::new() };
        yuv.data.extend((0..w * h).map(|i| (i % w * 10) as u8));
        yuv.data.extend((0..w * h / 4).map(|i| (i / (w / 2) * 40) as u8));
        yuv.data.extend((0..w * h / 4).map(|i| 200 - (i / (w / 2) * 40) as u8));
        let before = yuv.data.clone();
        let mut spare = Yuv::default();
        // the whole picture as its own part is the picture
        zoom(&mut yuv, [0.0, 0.0, 16.0, 8.0], [0, 0, 16, 8], &mut spare);
        assert_eq!(yuv.data, before);
        // the middle half each way, twice as large: half as steep, around the same middle
        zoom(&mut yuv, [4.0, 2.0, 8.0, 4.0], [0, 0, 16, 8], &mut spare);
        let row: Vec<u8> = yuv.data[3 * w..4 * w].to_vec();
        assert!(row.windows(2).all(|p| p[1] >= p[0] && p[1] - p[0] <= 5), "{row:?}");
        assert!(row[0].abs_diff(38) <= 1 && row[15].abs_diff(112) <= 1 && row[7].abs_diff(73) <= 1, "{row:?}");
        // the colour of the two rows in the middle, from the top to the bottom
        let us: Vec<u8> = (0..h / 2).map(|r| yuv.data[w * h + r * (w / 2)]).collect();
        assert!(us[0].abs_diff(30) <= 1 && us[3].abs_diff(90) <= 1 && us.windows(2).all(|p| p[1] >= p[0]), "{us:?}");
        // into a frame that is not the whole picture: what lies outside it stays
        yuv.data.clone_from(&before);
        zoom(&mut yuv, [8.0, 2.0, 4.0, 2.0], [4, 2, 8, 4], &mut spare);
        for y in 0..h {
            for x in 0..w {
                let inside = (4..12).contains(&x) && (2..6).contains(&y);
                if inside {
                    assert!((78..=122).contains(&yuv.data[y * w + x]), "at {x}, {y}: {}", yuv.data[y * w + x]);
                } else {
                    assert_eq!(yuv.data[y * w + x], before[y * w + x], "at {x}, {y}");
                }
            }
        }
        // a part or a frame that is not one changes nothing
        yuv.data.clone_from(&before);
        zoom(&mut yuv, [0.0, 0.0, 0.0, 4.0], [0, 0, 16, 8], &mut spare);
        zoom(&mut yuv, [0.0, 0.0, f32::NAN, 4.0], [0, 0, 16, 8], &mut spare);
        zoom(&mut yuv, [0.0, 0.0, 8.0, 4.0], [8, 0, 16, 8], &mut spare);
        assert_eq!(yuv.data, before);
    }

    #[test]
    fn a_frame_of_a_picture_is_cut_out_of_all_its_planes() {
        let (w, h) = (8, 6);
        let mut data: Vec<u8> = (0..w * h).map(|i| i as u8).collect();
        data.extend((0..w / 2 * (h / 2)).map(|i| 100 + i as u8));
        data.extend((0..w / 2 * (h / 2)).map(|i| 200 + i as u8));
        let src = Yuv { width: w, height: h, data };
        let mut out = Yuv::default();
        crop(&src, [2, 2, 4, 2], &mut out);
        assert_eq!((out.width, out.height), (4, 2));
        assert_eq!(out.data, [18, 19, 20, 21, 26, 27, 28, 29, 105, 106, 205, 206]);
        // the whole of it is a copy; one that does not fit, or of a picture that is not
        // whole, is black
        crop(&src, [0, 0, 8, 6], &mut out);
        assert_eq!(out.data, src.data);
        crop(&src, [6, 2, 4, 2], &mut out);
        assert_eq!((out.width, out.height, out.data.len(), out.data.iter().all(|v| *v == 0)), (4, 2, 12, true));
        crop(&Yuv { width: 8, height: 6, data: vec![1; 5] }, [0, 0, 4, 2], &mut out);
        assert_eq!(out.data, [0; 12]);
    }

    /// With the real library: `SKRINCHIK_DATA_DIR=<folder with codecs/> cargo test export -- --ignored`.
    #[test]
    #[ignore]
    fn a_picture_of_a_recording_is_the_one_on_the_screen_then_with_its_note() {
        use crate::player::tests::{END, TICKS, grey, record, temp};
        let from = temp("picture");
        let (w, h) = (320, 240);
        record(&from, w, h);
        let note = boxed(w, h, (w / 2 - 20, h / 2 - 20, w / 2 + 20, h / 2 + 20), 250);
        // between key pictures, on a picture that stays, on the first and on the last
        for (tick, drawn) in [(36, true), (20, false), (0, false), (END - 1, true), (69, false)] {
            let image = picture(&from, tick * 1000 + 500, drawn.then_some(&note), None, &[]).unwrap();
            assert_eq!(image.dimensions(), (w as u32, h as u32));
            let i = TICKS.iter().rposition(|t| *t <= tick).unwrap();
            let see = |x: u32| image.get_pixel(x, h as u32 / 2).0;
            let near = |got: [u8; 4], want: u8| got[..3].iter().all(|v| v.abs_diff(want) <= 8) && got[3] == 255;
            assert!(near(see(w as u32 / 2), if drawn { 250 } else { grey(i) }), "the middle at {tick}: {:?}", see(w as u32 / 2));
            assert!(near(see(131), grey(i)), "beside the note at {tick}: {:?}", see(131));
        }
        assert!(picture(&from.with_file_name("none.mp4"), 0, None, None, &[]).is_err());
        let _ = std::fs::remove_dir_all(from.parent().unwrap());
    }
}
