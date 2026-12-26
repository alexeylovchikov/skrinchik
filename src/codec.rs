//! The H.264 encoder of recordings: the OpenH264 library that Cisco provides.
//!
//! The library is not part of Skrinchik and is never packed with it. The program downloads
//! it from Cisco's server when the user asks for it, checks it against a known checksum and
//! loads it for a recording; the user can remove it again in the preferences. That is what
//! Cisco's licence for the library asks for, and what makes Cisco the one who answers for the
//! patents on H.264.

use crate::models::{DownloadError, Progress};
use std::path::PathBuf;

/// The words Cisco's licence asks to be shown where the user controls the library.
pub const NOTICE: &str = "OpenH264 Video Codec provided by Cisco Systems, Inc.";
/// Cisco's licence for the library, as published at openh264.org.
pub const LICENSE: &str = include_str!("../assets/licenses/OpenH264-BINARY-LICENSE.txt");
/// The largest picture the encoder takes, along its longer and its shorter side.
pub const MAX_SIDES: (usize, usize) = (3840, 2160);

/// A library as Cisco publishes it, packed with bzip2 under the same name.
struct Blob {
    name: &'static str,
    packed: u64,
    size: u64,
    sha256: &'static str,
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const BLOB: Option<Blob> = Some(Blob { name: "libopenh264-2.7.0-linux64.8.so", packed: 628_667, size: 1_701_040, sha256: "1522f873a482923c5ec018a4415e1866898197528828c50f90fd300c94620df3" });
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const BLOB: Option<Blob> = Some(Blob { name: "libopenh264-2.7.0-linux-arm64.8.so", packed: 629_040, size: 1_505_912, sha256: "9ac664b0154fd0868491c2a904397b8a05779874c0603b8b1f16ad15de1ffd82" });
#[cfg(all(windows, target_arch = "x86_64"))]
const BLOB: Option<Blob> = Some(Blob { name: "openh264-2.7.0-win64.dll", packed: 456_237, size: 975_352, sha256: "0ef5e7f3b38753b15c13afa0418d4d7805fa228e6adfd3e425bbf758cff1c288" });
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const BLOB: Option<Blob> = Some(Blob { name: "libopenh264-2.7.0-mac-arm64.dylib", packed: 467_536, size: 1_208_304, sha256: "2e1ae3cd10c08328ca03a1f304fd2a1a2a7e5658c6d5a8582101a963f7995ef0" });
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
const BLOB: Option<Blob> = Some(Blob { name: "libopenh264-2.7.0-mac-x64.dylib", packed: 545_598, size: 1_398_128, sha256: "31d38bcbe9348e9b44ca38dd08fa1e2af79ffce6521276449ef05e3cd39136f4" });
#[cfg(not(any(all(any(target_os = "linux", target_os = "macos"), any(target_arch = "x86_64", target_arch = "aarch64")), all(windows, target_arch = "x86_64"))))]
const BLOB: Option<Blob> = None;

/// Whether Cisco publishes a library for this kind of computer.
pub fn available() -> bool {
    BLOB.is_some()
}

/// How much is downloaded.
pub fn download_size() -> u64 {
    BLOB.as_ref().map_or(0, |b| b.packed)
}

fn url(blob: &Blob) -> String {
    format!("https://ciscobinary.openh264.org/{}.bz2", blob.name)
}

/// Where the library is kept: `codecs` in the program's data folder.
pub fn path() -> Option<PathBuf> {
    Some(crate::models::data_dir()?.join("codecs").join(BLOB.as_ref()?.name))
}

pub fn installed() -> bool {
    path().is_some_and(|p| p.is_file())
}

fn sha256_hex(data: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// What was downloaded, unpacked: the library, if it is the very one that is expected.
fn unpack(packed: &[u8], blob: &Blob) -> Result<Vec<u8>, DownloadError> {
    use std::io::Read;
    let mut lib = Vec::with_capacity(blob.size as usize);
    // one byte more than expected is enough to see that it is not the expected file
    bzip2::read::BzDecoder::new(packed).take(blob.size + 1).read_to_end(&mut lib).map_err(|_| DownloadError::Damaged)?;
    if lib.len() as u64 != blob.size || sha256_hex(&lib) != blob.sha256 {
        return Err(DownloadError::Damaged);
    }
    Ok(lib)
}

/// Downloads the library from Cisco. It takes its place only after its length and checksum
/// have been found right; nothing is left behind on failure.
pub fn download(progress: &Progress) -> Result<(), DownloadError> {
    let disk = |e: std::io::Error| DownloadError::Disk(e.to_string());
    let (Some(blob), Some(path)) = (BLOB.as_ref(), path()) else { return Err(DownloadError::Disk("no place for the library".into())) };
    let mut packed = Vec::with_capacity(blob.packed as usize);
    let got = crate::models::receive(&url(blob), blob.packed, progress, &mut |data| {
        packed.extend_from_slice(data);
        Ok(())
    })?;
    if got != blob.packed {
        return Err(DownloadError::Network("the connection closed early".into()));
    }
    let lib = unpack(&packed, blob)?;
    let dir = path.parent().unwrap_or(&path);
    std::fs::create_dir_all(dir).map_err(disk)?;
    let part = dir.join(format!("{}.{}.part", blob.name, std::process::id()));
    let res = std::fs::write(&part, &lib).and_then(|()| std::fs::rename(&part, &path)).map_err(disk);
    if res.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    res
}

/// Removes the library from the disk. One that is loaded stays in use until the program closes.
pub fn remove() -> std::io::Result<()> {
    match path().map(std::fs::remove_file) {
        Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

// ------------------------------------------------------------ pictures for the encoder

/// A picture as the encoder takes it: brightness for every pixel, then the two colour
/// planes at half the size each way.
#[derive(Default)]
pub struct Yuv {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl Yuv {
    fn planes(&self) -> (&[u8], &[u8], &[u8]) {
        let (y, c) = (self.width * self.height, self.width / 2 * (self.height / 2));
        (&self.data[..y], &self.data[y..y + c], &self.data[y + c..y + 2 * c])
    }
}

/// The size a screen of `width` by `height` is recorded at, and by how much it is made
/// smaller for that (1 or 2). Sides are even, as the encoder needs them; a screen larger
/// than the encoder takes is halved.
pub fn target(width: usize, height: usize) -> (usize, usize, usize) {
    let fits = |w: usize, h: usize| w.max(h) <= MAX_SIDES.0 && w.min(h) <= MAX_SIDES.1;
    let scale = if fits(width, height) { 1 } else { 2 };
    let (mut w, mut h) = (width / scale & !1, height / scale & !1);
    // larger still: what does not fit is cut off at the right and at the bottom
    if !fits(w, h) {
        let (long, short) = MAX_SIDES;
        (w, h) = if w >= h { (w.min(long), h.min(short)) } else { (w.min(short), h.min(long)) };
    }
    (w.max(2), h.max(2), scale)
}

/// Converts a picture of four bytes a pixel into `out`, `to.0` by `to.1` pixels, made
/// smaller `to.2` times. A picture of another size than that keeps its top left corner in
/// place: what does not fit is cut off, what is missing stays black (a window being recorded
/// can change its size, a recording cannot).
pub fn convert(data: &[u8], width: usize, height: usize, stride: usize, bgr: bool, to: (usize, usize, usize), out: &mut Yuv) {
    let (tw, th, scale) = to;
    let (y_len, c_len) = (tw * th, tw / 2 * (th / 2));
    out.width = tw;
    out.height = th;
    out.data.resize(y_len + 2 * c_len, 0);
    // a larger screen is first halved, each pixel the mean of four
    let halved;
    let (data, width, height, stride) = if scale == 2 {
        let (w, h) = (width / 2, height / 2);
        let mut small = vec![0u8; w * h * 4];
        for y in 0..h {
            let (a, b) = (&data[2 * y * stride..], &data[(2 * y + 1) * stride..]);
            let row = &mut small[y * w * 4..(y + 1) * w * 4];
            for x in 0..w {
                for k in 0..3 {
                    let i = 8 * x + k;
                    row[4 * x + k] = ((a[i] as u32 + a[i + 4] as u32 + b[i] as u32 + b[i + 4] as u32 + 2) / 4) as u8;
                }
            }
        }
        halved = small;
        (&halved[..], w, h, w * 4)
    } else {
        (data, width, height, stride)
    };
    let (cw, ch) = (width.min(tw) & !1, height.min(th) & !1);
    let (ys, cs) = out.data.split_at_mut(y_len);
    let (us, vs) = cs.split_at_mut(c_len);
    if cw < tw || ch < th {
        ys.fill(16);
        us.fill(128);
        vs.fill(128);
    }
    let (ri, bi) = if bgr { (2, 0) } else { (0, 2) };
    // the colours of HD video (BT.709) in the narrow range, in sixteen-bit fixed point
    let luma = |r: i32, g: i32, b: i32| ((11967 * r + 40253 * g + 4064 * b + (16 << 16) + 32768) >> 16) as u8;
    for y in (0..ch).step_by(2) {
        let (top, bottom) = (&data[y * stride..y * stride + cw * 4], &data[(y + 1) * stride..(y + 1) * stride + cw * 4]);
        let (y0, y1) = ys[y * tw..].split_at_mut(tw);
        let c = y / 2 * (tw / 2);
        for x in (0..cw).step_by(2) {
            let (mut sr, mut sg, mut sb) = (0, 0, 0);
            for (row, dst) in [(top, &mut *y0), (bottom, &mut *y1)] {
                for dx in 0..2 {
                    let p = &row[(x + dx) * 4..(x + dx) * 4 + 4];
                    let (r, g, b) = (p[ri] as i32, p[1] as i32, p[bi] as i32);
                    dst[x + dx] = luma(r, g, b);
                    sr += r;
                    sg += g;
                    sb += b;
                }
            }
            // the colour of four pixels together: their mean
            us[c + x / 2] = ((-6596 * sr - 22188 * sg + 28784 * sb + (128 << 18) + (1 << 17)) >> 18) as u8;
            vs[c + x / 2] = ((28784 * sr - 26144 * sg - 2640 * sb + (128 << 18) + (1 << 17)) >> 18) as u8;
        }
    }
}

// ------------------------------------------------------------ encoding

/// An encoded picture: its NAL units, each with its length in four bytes in front.
pub struct Packet {
    pub data: Vec<u8>,
    pub key: bool,
}

pub struct Encoder {
    inner: openh264::encoder::Encoder,
    sets: (Vec<u8>, Vec<u8>),
}

impl Encoder {
    /// An encoder for pictures of this size, about `fps` of them a second. Fails if the
    /// library is not installed, or is not the one that was downloaded.
    pub fn new(width: usize, height: usize, fps: f32) -> Result<Encoder, String> {
        use openh264::encoder::{BitRate, EncoderConfig, FrameRate, QpRange, RateControlMode, SpsPpsStrategy, UsageType, VuiConfig};
        let path = path().filter(|p| p.is_file()).ok_or_else(|| crate::i18n::tr("The H.264 codec is not installed").to_string())?;
        // the library is loaded only if its checksum is one of those Cisco published
        let api = openh264::OpenH264API::from_blob_path(&path).map_err(|e| e.to_string())?;
        // Enough for a screen full of small text that changes all at once, and far more than
        // a screen needs most of the time: what does not change takes next to nothing.
        let bitrate = ((width * height) as u32).saturating_mul(4).clamp(1_500_000, 24_000_000);
        let config = EncoderConfig::new()
            .usage_type(UsageType::ScreenContentRealTime)
            .rate_control_mode(RateControlMode::Quality)
            .bitrate(BitRate::from_bps(bitrate))
            .max_frame_rate(FrameRate::from_hz(fps))
            // every picture given is encoded: the times of the pictures are the recorder's
            .skip_frames(false)
            // not there for pictures of a screen: the encoder only warns and turns them off
            .background_detection(false)
            .adaptive_quantization(false)
            .qp(QpRange::new(16, 36))
            .sps_pps_strategy(SpsPpsStrategy::ConstantId)
            .vui(VuiConfig::bt709());
        let inner = openh264::encoder::Encoder::with_api_config(api, config).map_err(|e| e.to_string())?;
        Ok(Encoder { inner, sets: (Vec::new(), Vec::new()) })
    }

    /// Encodes a picture shown at `millis` from the start; `key` asks for a picture that
    /// playing can start from. `None` if the encoder left the picture out.
    pub fn encode(&mut self, yuv: &Yuv, millis: u64, key: bool) -> Result<Option<Packet>, String> {
        use openh264::formats::YUVSlices;
        if key {
            self.inner.force_intra_frame();
        }
        let (w, h) = (yuv.width, yuv.height);
        let source = YUVSlices::new(yuv.planes(), (w, h), (w, w / 2, w / 2));
        let stream = self.inner.encode_at(&source, openh264::Timestamp::from_millis(millis)).map_err(|e| e.to_string())?;
        let mut packet = Packet { data: Vec::new(), key: false };
        for l in 0..stream.num_layers() {
            let Some(layer) = stream.layer(l) else { continue };
            for n in 0..layer.nal_count() {
                let Some(nal) = layer.nal_unit(n).map(strip_start_code).filter(|n| !n.is_empty()) else { continue };
                match nal[0] & 0x1f {
                    // the two parameter sets go into the heading of the file, not among the pictures
                    7 => self.sets.0 = nal.to_vec(),
                    8 => self.sets.1 = nal.to_vec(),
                    kind => {
                        packet.key |= kind == 5;
                        packet.data.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                        packet.data.extend_from_slice(nal);
                    }
                }
            }
        }
        Ok((!packet.data.is_empty()).then_some(packet))
    }

    /// The parameter sets of the stream, once the first picture has been encoded.
    pub fn parameter_sets(&self) -> Option<(&[u8], &[u8])> {
        (!self.sets.0.is_empty() && !self.sets.1.is_empty()).then_some((&self.sets.0, &self.sets.1))
    }
}

/// A NAL unit without the zeros and the one that mark its start in a stream.
fn strip_start_code(nal: &[u8]) -> &[u8] {
    match nal {
        [0, 0, 0, 1, rest @ ..] | [0, 0, 1, rest @ ..] => rest,
        other => other,
    }
}

// ------------------------------------------------------------ decoding

/// What marks the start of a NAL unit in a stream.
const START: [u8; 4] = [0, 0, 0, 1];

/// Adds NAL units that come with their lengths in four bytes to `out` as a stream; false if
/// the lengths do not add up to the bytes there are.
fn to_stream(mut data: &[u8], out: &mut Vec<u8>) -> bool {
    while !data.is_empty() {
        let Some((len, rest)) = data.split_first_chunk::<4>() else { return false };
        let Some((nal, rest)) = rest.split_at_checked(u32::from_be_bytes(*len) as usize) else { return false };
        out.extend_from_slice(&START);
        out.extend_from_slice(nal);
        data = rest;
    }
    true
}

/// Decodes the pictures of a recording, one after another.
pub struct Decoder {
    inner: openh264::decoder::Decoder,
    /// The two parameter sets as a stream: they go in front of every key picture.
    sets: Vec<u8>,
    stream: Vec<u8>,
}

impl Decoder {
    /// A decoder for a stream with these parameter sets. Fails if the library is not
    /// installed, or is not the one that was downloaded.
    pub fn new(sps: &[u8], pps: &[u8]) -> Result<Decoder, String> {
        let path = path().filter(|p| p.is_file()).ok_or_else(|| crate::i18n::tr("The H.264 codec is not installed").to_string())?;
        let api = openh264::OpenH264API::from_blob_path(&path).map_err(|e| e.to_string())?;
        let inner = openh264::decoder::Decoder::with_api_config(api, openh264::decoder::DecoderConfig::new()).map_err(|e| e.to_string())?;
        let sets = [&START[..], sps, &START[..], pps].concat();
        Ok(Decoder { inner, sets, stream: Vec::new() })
    }

    /// Decodes the next picture: its NAL units, each with its length in four bytes. Decoding
    /// may start, or start again somewhere else, at any picture that is a `key` one. `None`
    /// if the library gave no picture for these bytes.
    pub fn decode(&mut self, data: &[u8], key: bool) -> Result<Option<Decoded<'_>>, String> {
        self.stream.clear();
        if key {
            self.stream.extend_from_slice(&self.sets);
        }
        if !to_stream(data, &mut self.stream) {
            return Err("a picture with wrong lengths".into());
        }
        Ok(self.inner.decode(&self.stream).map_err(|e| e.to_string())?.map(Decoded))
    }
}

/// A decoded picture, there until the next one is decoded.
pub struct Decoded<'a>(openh264::decoder::DecodedYUV<'a>);

impl Decoded<'_> {
    /// Its three planes, if the library described them rightly.
    pub fn planes(&self) -> Option<Planes<'_>> {
        use openh264::formats::YUVSource;
        let ((width, height), (stride, stride_c, _)) = (self.0.dimensions(), self.0.strides());
        Planes::new(width, height, (self.0.y(), stride), (self.0.u(), self.0.v(), stride_c))
    }
}

/// A picture as the decoder gives it: brightness for every pixel and two colour planes at
/// half the size each way, in rows that may be longer than the picture.
#[derive(Clone, Copy)]
pub struct Planes<'a> {
    pub width: usize,
    pub height: usize,
    y: &'a [u8],
    u: &'a [u8],
    v: &'a [u8],
    stride: usize,
    stride_c: usize,
}

/// One pixel from the narrow range of HD video (BT.709) to the colours of the screen.
#[inline(always)]
fn rgb(y: i32, u: i32, v: i32) -> egui::Color32 {
    let c = (y - 16) * 76309 + 32768;
    let (d, e) = (u - 128, v - 128);
    let r = (c + 117489 * e) >> 16;
    let g = (c - 13975 * d - 34925 * e) >> 16;
    let b = (c + 138438 * d) >> 16;
    egui::Color32::from_rgb(r.clamp(0, 255) as u8, g.clamp(0, 255) as u8, b.clamp(0, 255) as u8)
}

impl<'a> Planes<'a> {
    /// `None` unless every plane holds all the rows it is said to hold.
    pub fn new(width: usize, height: usize, (y, stride): (&'a [u8], usize), (u, v, stride_c): (&'a [u8], &'a [u8], usize)) -> Option<Planes<'a>> {
        let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
        let holds = |plane: &[u8], stride: usize, w: usize, h: usize| stride >= w && h > 0 && w > 0 && plane.len() >= stride * (h - 1) + w;
        (holds(y, stride, width, height) && holds(u, stride_c, cw, ch) && holds(v, stride_c, cw, ch)).then_some(Planes { width, height, y, u, v, stride, stride_c })
    }

    /// Copies the picture into `out` as the encoder takes it, rows no longer than the picture.
    pub fn copy_to(&self, out: &mut Yuv) {
        let (w, h) = (self.width & !1, self.height & !1);
        (out.width, out.height) = (w, h);
        out.data.clear();
        out.data.reserve(w * h * 3 / 2);
        for row in 0..h {
            out.data.extend_from_slice(&self.y[row * self.stride..][..w]);
        }
        for plane in [self.u, self.v] {
            for row in 0..h / 2 {
                out.data.extend_from_slice(&plane[row * self.stride_c..][..w / 2]);
            }
        }
    }

    /// By how much the picture is made smaller (1, 2 or 4 times each way) to be shown in a
    /// place `wide` by `high` pixels without losing anything that could be seen there.
    pub fn scale_for(width: usize, height: usize, wide: usize, high: usize) -> usize {
        [4, 2].into_iter().find(|by| width / by >= wide && height / by >= high).unwrap_or(1)
    }

    /// Paints the picture, made `by` times smaller each way (1, 2 or 4), into `out` in the
    /// colours of the screen; the size of what is painted.
    pub fn paint(&self, by: usize, out: &mut Vec<egui::Color32>) -> (usize, usize) {
        let by = if matches!(by, 2 | 4) { by } else { 1 };
        let (w, h) = (self.width / by, self.height / by);
        out.clear();
        out.resize(w * h, egui::Color32::BLACK);
        if w == 0 || h == 0 {
            return (w, h);
        }
        // a large picture is painted by a few threads, each its own band of rows
        let threads = (w * h / 500_000).clamp(1, 4).min(std::thread::available_parallelism().map_or(1, |n| n.get()));
        let band = h.div_ceil(threads);
        std::thread::scope(|scope| {
            let mut bands = out.chunks_mut(band * w).enumerate();
            let first = bands.next();
            for (i, rows) in bands {
                scope.spawn(move || self.paint_rows(by, i * band, w, rows));
            }
            if let Some((_, rows)) = first {
                self.paint_rows(by, 0, w, rows);
            }
        });
        (w, h)
    }

    /// Paints the rows of the smaller picture from `first` on that `out` has room for.
    fn paint_rows(&self, by: usize, first: usize, w: usize, out: &mut [egui::Color32]) {
        for (row, line) in out.chunks_exact_mut(w).enumerate() {
            let row = first + row;
            match by {
                1 => {
                    let y = &self.y[row * self.stride..][..w];
                    let u = &self.u[row / 2 * self.stride_c..][..w.div_ceil(2)];
                    let v = &self.v[row / 2 * self.stride_c..][..w.div_ceil(2)];
                    for (x, px) in line.iter_mut().enumerate() {
                        *px = rgb(y[x] as i32, u[x / 2] as i32, v[x / 2] as i32);
                    }
                }
                2 => {
                    // four pixels of brightness share one of colour: their mean and that one
                    let a = &self.y[row * 2 * self.stride..][..w * 2];
                    let b = &self.y[(row * 2 + 1) * self.stride..][..w * 2];
                    let u = &self.u[row * self.stride_c..][..w];
                    let v = &self.v[row * self.stride_c..][..w];
                    for (x, px) in line.iter_mut().enumerate() {
                        let y = (a[x * 2] as i32 + a[x * 2 + 1] as i32 + b[x * 2] as i32 + b[x * 2 + 1] as i32 + 2) >> 2;
                        *px = rgb(y, u[x] as i32, v[x] as i32);
                    }
                }
                _ => {
                    for (x, px) in line.iter_mut().enumerate() {
                        let mut y = 8;
                        for r in 0..4 {
                            let l = &self.y[(row * 4 + r) * self.stride + x * 4..][..4];
                            y += l[0] as i32 + l[1] as i32 + l[2] as i32 + l[3] as i32;
                        }
                        let (mut u, mut v) = (2, 2);
                        for r in 0..2 {
                            let at = (row * 2 + r) * self.stride_c + x * 2;
                            u += self.u[at] as i32 + self.u[at + 1] as i32;
                            v += self.v[at] as i32 + self.v[at + 1] as i32;
                        }
                        *px = rgb(y >> 4, u >> 2, v >> 2);
                    }
                }
            }
        }
    }
}

impl Yuv {
    /// The picture as the decoder would give it.
    pub fn as_planes(&self) -> Option<Planes<'_>> {
        let (y, u, v) = self.planes();
        Planes::new(self.width, self.height, (y, self.width), (u, v, self.width / 2))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_is_recorded_at_an_even_size_the_encoder_takes() {
        assert_eq!(target(1920, 1080), (1920, 1080, 1));
        assert_eq!(target(1367, 769), (1366, 768, 1));
        assert_eq!(target(3840, 2160), (3840, 2160, 1));
        // a portrait screen
        assert_eq!(target(2160, 3840), (2160, 3840, 1));
        // larger than the encoder takes: halved
        assert_eq!(target(5120, 2880), (2560, 1440, 2));
        assert_eq!(target(3841, 2160), (1920, 1080, 2));
        // too large even when halved: cut
        assert_eq!(target(10240, 2880), (3840, 1440, 2));
        assert_eq!(target(1, 1), (2, 2, 1));
    }

    fn solid(w: usize, h: usize, px: [u8; 4]) -> Vec<u8> {
        px.iter().copied().cycle().take(w * h * 4).collect()
    }

    #[test]
    fn colours_are_converted_in_the_narrow_range() {
        let mut out = Yuv::default();
        for (px, bgr, want) in [
            ([255, 255, 255, 255], true, (235, 128, 128)),
            ([0, 0, 0, 255], true, (16, 128, 128)),
            // pure red, given in both orders of bytes
            ([0, 0, 255, 255], true, (63, 102, 240)),
            ([255, 0, 0, 255], false, (63, 102, 240)),
            ([255, 0, 0, 255], true, (32, 240, 118)),
        ] {
            convert(&solid(4, 4, px), 4, 4, 16, bgr, (4, 4, 1), &mut out);
            let (y, u, v) = out.planes();
            assert_eq!((y.len(), u.len(), v.len()), (16, 4, 4));
            assert!(y.iter().all(|p| *p == want.0) && u.iter().all(|p| *p == want.1) && v.iter().all(|p| *p == want.2), "{px:?}: {} {} {}", y[0], u[0], v[0]);
        }
    }

    #[test]
    fn rows_longer_than_the_picture_are_skipped_over() {
        // 2 by 2 pixels in rows of three: the third is not part of the picture
        let mut data = Vec::new();
        for _ in 0..2 {
            data.extend_from_slice(&[255, 255, 255, 0, 255, 255, 255, 0, 0, 0, 0, 0]);
        }
        let mut out = Yuv::default();
        convert(&data, 2, 2, 12, true, (2, 2, 1), &mut out);
        assert_eq!(out.data, [235, 235, 235, 235, 128, 128]);
    }

    #[test]
    fn a_picture_of_another_size_keeps_its_corner() {
        let mut out = Yuv::default();
        // smaller than the recording: black to the right and below
        convert(&solid(2, 2, [255, 255, 255, 255]), 2, 2, 8, true, (4, 4, 1), &mut out);
        assert_eq!(&out.data[..16], &[235, 235, 16, 16, 235, 235, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16]);
        assert_eq!(&out.data[16..], &[128; 8]);
        // larger: cut
        convert(&solid(8, 6, [255, 255, 255, 255]), 8, 6, 32, true, (4, 4, 1), &mut out);
        assert_eq!(&out.data[..16], &[235; 16]);
    }

    #[test]
    fn a_large_screen_is_halved() {
        // two white and two black pixels in every block of four make grey
        let mut data = Vec::new();
        for _ in 0..4 {
            data.extend_from_slice(&[255, 255, 255, 0, 0, 0, 0, 0, 255, 255, 255, 0, 0, 0, 0, 0]);
        }
        let mut out = Yuv::default();
        convert(&data, 4, 4, 16, true, (2, 2, 2), &mut out);
        assert_eq!((out.width, out.height), (2, 2));
        assert_eq!(out.data, [126, 126, 126, 126, 128, 128]);
    }

    #[test]
    fn only_the_expected_library_is_accepted() {
        use std::io::Write;
        let lib = b"not a library, but what the test expects".to_vec();
        let blob = Blob { name: "test", packed: 0, size: lib.len() as u64, sha256: Box::leak(sha256_hex(&lib).into_boxed_str()) };
        let pack = |data: &[u8]| {
            let mut enc = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
            enc.write_all(data).unwrap();
            enc.finish().unwrap()
        };
        assert_eq!(unpack(&pack(&lib), &blob), Ok(lib.clone()));
        // changed, longer, cut short, not packed at all
        let mut other = lib.clone();
        other[0] ^= 1;
        assert_eq!(unpack(&pack(&other), &blob), Err(DownloadError::Damaged));
        other.extend_from_slice(&lib);
        assert_eq!(unpack(&pack(&other), &blob), Err(DownloadError::Damaged));
        assert_eq!(unpack(&pack(&lib[..10]), &blob), Err(DownloadError::Damaged));
        assert_eq!(unpack(&lib, &blob), Err(DownloadError::Damaged));
    }

    #[test]
    fn start_codes_are_taken_off() {
        assert_eq!(strip_start_code(&[0, 0, 0, 1, 0x67, 1]), &[0x67, 1]);
        assert_eq!(strip_start_code(&[0, 0, 1, 0x68]), &[0x68]);
        assert_eq!(strip_start_code(&[0x65, 0, 0, 1]), &[0x65, 0, 0, 1]);
    }

    /// Encodes with the real library: `SKRINCHIK_DATA_DIR=<folder with codecs/> cargo test
    /// codec -- --ignored`.
    #[test]
    #[ignore]
    fn the_library_encodes_pictures() {
        let mut enc = Encoder::new(320, 240, 30.0).unwrap();
        let mut yuv = Yuv::default();
        let mut keys = 0;
        for i in 0..10u8 {
            convert(&solid(320, 240, [i * 20, 80, 200, 255]), 320, 240, 1280, true, (320, 240, 1), &mut yuv);
            let p = enc.encode(&yuv, i as u64 * 33, i == 5).unwrap().expect("a picture");
            assert_eq!(p.key, i == 0 || i == 5, "picture {i}");
            keys += p.key as u32;
            // the first NAL unit fills the packet or is followed by another
            let len = u32::from_be_bytes(p.data[..4].try_into().unwrap()) as usize;
            assert!(len + 4 <= p.data.len());
        }
        assert_eq!(keys, 2);
        let (sps, pps) = enc.parameter_sets().unwrap();
        assert_eq!((sps[0] & 0x1f, pps[0] & 0x1f), (7, 8));
    }

    #[test]
    fn lengths_in_front_of_nal_units_become_start_codes() {
        let mut out = vec![9];
        assert!(to_stream(&[0, 0, 0, 2, 0x65, 1, 0, 0, 0, 1, 0x41], &mut out));
        assert_eq!(out, [9, 0, 0, 0, 1, 0x65, 1, 0, 0, 0, 1, 0x41]);
        // a length that runs past the end, and a length that is not whole
        assert!(!to_stream(&[0, 0, 0, 3, 0x65, 1], &mut Vec::new()));
        assert!(!to_stream(&[0, 0, 0, 1, 0x65, 0, 0], &mut Vec::new()));
        assert!(to_stream(&[], &mut Vec::new()));
    }

    #[test]
    fn a_picture_comes_back_in_the_colours_it_was_recorded_in() {
        let near = |a: egui::Color32, b: [u8; 3]| a.to_array()[..3].iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 2);
        for bgr in [[0u8, 0, 0], [255, 255, 255], [0x2b, 0x6f, 0xd6], [0xf6, 0xd3, 0x40], [30, 200, 90], [128, 128, 128]] {
            let mut yuv = Yuv::default();
            convert(&solid(64, 48, [bgr[0], bgr[1], bgr[2], 255]), 64, 48, 256, true, (64, 48, 1), &mut yuv);
            let planes = yuv.as_planes().unwrap();
            let mut out = Vec::new();
            for (by, size) in [(1, (64, 48)), (2, (32, 24)), (4, (16, 12))] {
                assert_eq!(planes.paint(by, &mut out), size);
                assert_eq!(out.len(), size.0 * size.1);
                assert!(out.iter().all(|c| near(*c, [bgr[2], bgr[1], bgr[0]]) && c.a() == 255), "{bgr:?} by {by}: {:?}", out[0]);
            }
        }
    }

    #[test]
    fn a_smaller_picture_is_the_mean_of_the_pixels_it_stands_for() {
        // black and white columns one pixel wide: grey when halved
        let mut data = solid(64, 48, [0, 0, 0, 255]);
        for px in data.chunks_exact_mut(4).step_by(2) {
            px.copy_from_slice(&[255, 255, 255, 255]);
        }
        let mut yuv = Yuv::default();
        convert(&data, 64, 48, 256, true, (64, 48, 1), &mut yuv);
        let mut out = Vec::new();
        let planes = yuv.as_planes().unwrap();
        planes.paint(1, &mut out);
        assert!(out[0].r() > 250 && out[1].r() < 5);
        for by in [2, 4] {
            planes.paint(by, &mut out);
            assert!(out.iter().all(|c| c.r().abs_diff(128) <= 3 && c.g().abs_diff(128) <= 3), "by {by}: {:?}", out[0]);
        }
    }

    #[test]
    fn planes_that_are_shorter_than_they_say_are_refused() {
        let (y, c) = (vec![0u8; 64 * 48], vec![0u8; 32 * 24]);
        assert!(Planes::new(64, 48, (&y, 64), (&c, &c, 32)).is_some());
        assert!(Planes::new(64, 48, (&y[..64 * 48 - 1], 64), (&c, &c, 32)).is_none());
        assert!(Planes::new(64, 50, (&y, 64), (&c, &c, 32)).is_none());
        assert!(Planes::new(64, 48, (&y, 64), (&c[..32 * 23], &c, 32)).is_none());
        assert!(Planes::new(64, 48, (&y, 60), (&c, &c, 32)).is_none());
        assert!(Planes::new(0, 0, (&y, 64), (&c, &c, 32)).is_none());
        // rows longer than the picture, and a picture with odd sides
        let wide = vec![0u8; 80 * 48];
        let p = Planes::new(63, 47, (&wide, 80), (&c, &c, 32)).unwrap();
        let mut out = Vec::new();
        assert_eq!((p.paint(1, &mut out), p.paint(2, &mut out), p.paint(4, &mut out)), ((63, 47), (31, 23), (15, 11)));
    }

    #[test]
    fn a_decoded_picture_is_handed_to_the_encoder_without_its_spare_bytes() {
        // rows of 12 bytes for a picture 8 wide, each plane filled with its own number
        let (y, u, v) = (vec![1u8; 12 * 6], vec![2u8; 6 * 3], vec![3u8; 6 * 3]);
        let mut out = Yuv::default();
        Planes::new(8, 6, (&y, 12), (&u, &v, 6)).unwrap().copy_to(&mut out);
        assert_eq!((out.width, out.height, out.data.len()), (8, 6, 48 + 12 + 12));
        assert!(out.data[..48].iter().all(|b| *b == 1) && out.data[48..60].iter().all(|b| *b == 2) && out.data[60..].iter().all(|b| *b == 3));
        let back = out.as_planes().unwrap();
        assert_eq!((back.width, back.height), (8, 6));
    }

    #[test]
    fn a_picture_is_made_smaller_only_when_nothing_is_lost() {
        assert_eq!(Planes::scale_for(3840, 2160, 1920, 1080), 2);
        assert_eq!(Planes::scale_for(3840, 2160, 960, 540), 4);
        assert_eq!(Planes::scale_for(3840, 2160, 1921, 1080), 1);
        assert_eq!(Planes::scale_for(1280, 800, 1280, 800), 1);
        assert_eq!(Planes::scale_for(640, 360, 0, 0), 4);
    }

    /// A picture of `w` by `h` with stripes that move with `n` and a block of noise.
    fn moving(w: usize, h: usize, n: usize, noise: bool) -> Vec<u8> {
        let mut data = vec![0u8; w * h * 4];
        let mut seed = (n as u32).wrapping_mul(2654435761).wrapping_add(1);
        for y in 0..h {
            for x in 0..w {
                let px = if noise && y < h / 2 {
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

    /// Decodes with the real library what it encoded, and says how long each step takes:
    /// `SKRINCHIK_DATA_DIR=<folder with codecs/> cargo test codec -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn the_library_decodes_what_it_encoded() {
        for (w, h, noise) in [(640, 360, false), (1920, 1080, false), (1920, 1080, true), (3840, 2160, false), (3840, 2160, true)] {
            let mut enc = Encoder::new(w, h, 30.0).unwrap();
            let (mut yuv, mut packets) = (Yuv::default(), Vec::new());
            for n in 0..12 {
                convert(&moving(w, h, n, noise), w, h, w * 4, true, (w, h, 1), &mut yuv);
                packets.push(enc.encode(&yuv, n as u64 * 33, n == 6).unwrap().expect("a picture"));
            }
            let (sps, pps) = enc.parameter_sets().unwrap();
            let mut dec = Decoder::new(sps, pps).unwrap();
            let (mut out, mut decode, mut paint) = (Vec::new(), std::time::Duration::ZERO, [std::time::Duration::ZERO; 3]);
            // every picture given comes out at once, and the first one of the second half too
            // when decoding starts there
            for (n, p) in packets.iter().enumerate().chain(packets.iter().enumerate().skip(6)) {
                let t = std::time::Instant::now();
                let picture = dec.decode(&p.data, p.key).unwrap().unwrap_or_else(|| panic!("no picture {n}"));
                decode += t.elapsed();
                let planes = picture.planes().unwrap();
                assert_eq!((planes.width, planes.height), (w, h));
                for (i, by) in [1, 2, 4].into_iter().enumerate() {
                    let t = std::time::Instant::now();
                    planes.paint(by, &mut out);
                    paint[i] += t.elapsed();
                }
                // the stripes are where they were drawn: the picture is the one that was asked for
                planes.paint(1, &mut out);
                let source = moving(w, h, n, noise);
                for x in [10, w / 3, w / 2 + 7, w - 20] {
                    let (got, want) = (out[(h - 10) * w + x], &source[((h - 10) * w + x) * 4..][..3]);
                    let near = |a: u8, b: u8| a.abs_diff(b) <= 24;
                    // not at the edge of a stripe, where the encoder smears
                    if (x + n * 8) % 64 >= 6 && (x + n * 8) % 64 < 58 {
                        assert!(near(got.r(), want[2]) && near(got.g(), want[1]) && near(got.b(), want[0]), "{w}x{h} picture {n} at {x}: {got:?} for {want:?}");
                    }
                }
            }
            let per = |d: std::time::Duration| d.as_secs_f64() * 1000.0 / 18.0;
            println!("{w}x{h}{}: decode {:.1} ms, paint {:.1} / {:.1} / {:.1} ms a picture", if noise { " noise" } else { "" }, per(decode), per(paint[0]), per(paint[1]), per(paint[2]));
        }
    }
}
