//! The history: every picture that is taken, pasted or opened becomes a project, kept in a
//! folder of its own under the program's data folder, and written again a moment after it is
//! changed. A project is its pictures (PNG files, each written once), `project.json` with
//! everything drawn over them and the settings of the background, and `thumb.png` for the list.
//!
//! A recording of the screen is a project too, of another kind: its folder holds no pictures
//! but `project.json`, which says where the file of the recording lies and what was done to
//! it (the parts that are kept, what is drawn over it, the frame of its pictures), and
//! `thumb.png`. The recording itself stays where it is and is never copied or deleted here.
//!
//! Each window is a process of its own and they share the folder, so there is no list file
//! for them to overwrite each other's: the list is what folders there are.

use crate::json::{self, Json};
use crate::render::{self, ASPECTS, BgMode, FontChoice, Frame, GradKind, Gradient, P, Picture, Settings, Shape};
use egui::Color32;
use image::RgbaImage;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;

/// So many of the newest projects are kept; older ones are deleted when a new one is made.
pub const KEEP: usize = 200;
/// So many of the newest projects the side panel shows; the rest are in the History window.
pub const RECENT: usize = 10;
/// The longest side of the small picture of a project.
const THUMB: u32 = 360;

pub const MANIFEST: &str = "project.json";
const THUMB_FILE: &str = "thumb.png";

// ---------------------------------------------------------------- time

/// Seconds since 1970, UTC.
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// How many seconds the clock of this place is ahead of UTC now.
pub fn local_offset() -> i64 {
    #[cfg(unix)]
    {
        let t = now() as libc::time_t;
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() { 0 } else { tm.tm_gmtoff as i64 }
    }
    #[cfg(windows)]
    {
        // year, month, day of week, day, hour, minute, second, millisecond
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetLocalTime(time: *mut [u16; 8]);
        }
        let mut t = [0u16; 8];
        unsafe { GetLocalTime(&mut t) };
        let local = days_from_civil(t[0] as i64, t[1] as i64, t[3] as i64) * 86400 + t[4] as i64 * 3600 + t[5] as i64 * 60 + t[6] as i64;
        // the two clocks are read a moment apart: time zones differ by quarters of an hour
        ((local - now() as i64) as f64 / 900.0).round() as i64 * 900
    }
    #[cfg(not(any(unix, windows)))]
    {
        0
    }
}

/// The number of the day (days since 1970) of the date `y`-`m`-`d`.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}

/// The date (year, month, day) of a day counted from 1970.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m, d)
}

/// The day, as this place counts days, that the moment `secs` is in.
fn local_day(secs: u64, offset: i64) -> i64 {
    (secs as i64 + offset).div_euclid(86400)
}

/// The day and the time of day at this place, as they are put into the name of a screenshot
/// or a recording: `2026-12-08-08-17-29`. The file it is saved to has that name, which sorts
/// by when the picture was taken and is not the name of one taken on another day.
pub fn clock(secs: u64, offset: i64) -> String {
    let t = (secs as i64 + offset).rem_euclid(86400);
    let (y, m, d) = civil_from_days(local_day(secs, offset));
    format!("{y:04}-{m:02}-{d:02}-{:02}-{:02}-{:02}", t / 3600, (t / 60) % 60, t % 60)
}

/// When a project was made, for the list: the time alone for today's, with the date before
/// it for older ones.
pub fn stamp(created: u64, now: u64, offset: i64) -> String {
    let t = (created as i64 + offset).rem_euclid(86400);
    let time = format!("{:02}:{:02}", t / 3600, (t / 60) % 60);
    if local_day(created, offset) == local_day(now, offset) {
        return time;
    }
    let (y, m, d) = civil_from_days(local_day(created, offset));
    format!("{d:02}.{m:02}.{y} {time}")
}

/// How long ago a project was made, as the History window sorts them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    Today,
    Yesterday,
    ThreeDays,
    Week,
    Month,
    Year,
    Older,
}

impl Group {
    pub const ALL: [Group; 7] = [Group::Today, Group::Yesterday, Group::ThreeDays, Group::Week, Group::Month, Group::Year, Group::Older];

    pub fn title(self) -> &'static str {
        match self {
            Group::Today => "Today",
            Group::Yesterday => "Yesterday",
            Group::ThreeDays => "Three days ago",
            Group::Week => "A week ago",
            Group::Month => "A month ago",
            Group::Year => "A year ago",
            Group::Older => "More than a year ago",
        }
    }

    /// By whole days of this place: made on today's date is today's whatever the hour.
    pub fn of(created: u64, now: u64, offset: i64) -> Group {
        match local_day(now, offset) - local_day(created, offset) {
            ..=0 => Group::Today,
            1 => Group::Yesterday,
            2..=3 => Group::ThreeDays,
            4..=7 => Group::Week,
            8..=30 => Group::Month,
            31..=365 => Group::Year,
            _ => Group::Older,
        }
    }
}

// ---------------------------------------------------------------- the folder

/// Where the projects are kept: `history` in the program's data folder, which
/// `SKRINCHIK_DATA_DIR` moves elsewhere.
pub fn root() -> Option<PathBuf> {
    crate::models::tessdata_dir().and_then(|d| d.parent().map(|p| p.join("history")))
}

/// A project in the list: the name of its folder and when it was made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub created: u64,
}

/// The name of a project's folder: when it was made, the process that made it and which of
/// that process's projects it is. Two windows never give the same.
pub fn new_id(created: u64) -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!("{created:010}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

/// When the project with this name was made, if it is the name of a project.
fn created_of(id: &str) -> Option<u64> {
    let ok = id.len() <= 64 && id.split('-').count() == 3 && id.split('-').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    ok.then(|| id.split('-').next()?.parse().ok()).flatten()
}

/// The projects in the folder, the newest first.
pub fn list(root: &Path) -> Vec<Entry> {
    let mut out: Vec<Entry> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let id = e.file_name().to_string_lossy().into_owned();
            let created = created_of(&id)?;
            e.path().join(MANIFEST).is_file().then_some(Entry { id, created })
        })
        .collect();
    out.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| b.id.cmp(&a.id)));
    out
}

/// Deletes a project with everything in it.
pub fn remove(root: &Path, id: &str) {
    if created_of(id).is_some() {
        let _ = std::fs::remove_dir_all(root.join(id));
    }
}

/// Deletes every project.
pub fn clear(root: &Path) {
    for e in list(root) {
        remove(root, &e.id);
    }
}

/// Deletes the oldest projects beyond the `keep` newest, but never those in `open`, which
/// this window shows or has put aside.
pub fn prune(root: &Path, keep: usize, open: &[&str]) {
    for e in list(root).iter().skip(keep).filter(|e| !open.contains(&e.id.as_str())) {
        remove(root, &e.id);
    }
}

/// The small picture of a project, if it has been written.
pub fn thumb(root: &Path, id: &str) -> Option<RgbaImage> {
    created_of(id)?;
    image::open(root.join(id).join(THUMB_FILE)).ok().map(|i| i.to_rgba8())
}

/// The name of a project, as its picture was called when it was opened.
pub fn name(root: &Path, id: &str) -> Option<String> {
    created_of(id)?;
    let j = json::parse(&std::fs::read_to_string(root.join(id).join(MANIFEST)).ok()?)?;
    Some(j.get("name")?.str().to_string())
}

// ---------------------------------------------------------------- a recording

/// What `project.json` says a project is when it is a recording.
const RECORDING: &str = "recording";

/// `project.json` of a recording named `name` whose file is `path`. `what` is what was done
/// to it, as the window of a recording writes and reads it.
pub fn reel_manifest(name: &str, path: &Path, what: &str) -> String {
    format!("{{\"version\":1,\"kind\":\"{RECORDING}\",\"name\":{},\"path\":{},\n\"recording\":{what}}}\n", quote(name), quote(&path.to_string_lossy()))
}

/// The file of the recording a project is of, and its `project.json`; None for a picture.
pub fn recording(root: &Path, id: &str) -> Option<(PathBuf, String)> {
    created_of(id)?;
    let text = std::fs::read_to_string(root.join(id).join(MANIFEST)).ok()?;
    let j = json::parse(&text)?;
    if j.get("kind").map(|k| k.str()) != Some(RECORDING) {
        return None;
    }
    let path = PathBuf::from(j.get("path")?.str());
    path.is_absolute().then_some((path, text))
}

/// The newest project of the recording in the file `path`, if it has one.
pub fn recording_of(root: &Path, path: &Path) -> Option<String> {
    list(root).into_iter().find(|e| recording(root, &e.id).is_some_and(|(of, _)| of == path)).map(|e| e.id)
}

/// A picture made to fit the small picture of a project.
pub fn small_of(img: &RgbaImage) -> RgbaImage {
    let k = (THUMB as f32 / img.width().max(img.height()).max(1) as f32).min(1.0);
    image::imageops::thumbnail(img, ((img.width() as f32 * k).round() as u32).max(1), ((img.height() as f32 * k).round() as u32).max(1))
}

/// One writing of a recording's project: `project.json`, when it has changed, and the small
/// picture, when there is one to give it.
pub struct Reel {
    pub dir: PathBuf,
    pub id: String,
    pub manifest: Option<String>,
    pub thumb: Option<RgbaImage>,
}

/// Writes the project of a recording into its folder.
pub fn write_reel(reel: &Reel) -> Result<(), String> {
    let err = |e: std::io::Error| e.to_string();
    std::fs::create_dir_all(&reel.dir).map_err(err)?;
    if let Some(manifest) = &reel.manifest {
        write_whole(&reel.dir.join(MANIFEST), manifest.as_bytes()).map_err(err)?;
    }
    if let Some(bytes) = reel.thumb.as_ref().and_then(|img| png(img).ok()) {
        let _ = write_whole(&reel.dir.join(THUMB_FILE), &bytes);
    }
    Ok(())
}

/// The small picture of the project is in its folder.
pub fn has_thumb(root: &Path, id: &str) -> bool {
    created_of(id).is_some() && root.join(id).join(THUMB_FILE).is_file()
}

// ---------------------------------------------------------------- a project

/// What a project holds besides its pictures.
#[derive(Clone)]
pub struct Doc {
    pub name: String,
    pub location: String,
    /// The folder the picture was opened from, if it was opened from a file.
    pub dir: Option<PathBuf>,
    pub created: u64,
    pub base: [u32; 2],
    pub crop: Option<Frame>,
    pub sheet: Color32,
    pub shapes: Vec<Shape>,
    pub settings: Settings,
}

/// A picture of a project and the file it is kept in.
#[derive(Clone)]
pub enum Blob {
    /// A picture on the sheet.
    Pic(Arc<Picture>),
    /// The picture of the background, when it is the user's own.
    Bg(Arc<RgbaImage>),
}

#[derive(Clone)]
pub struct Named {
    pub blob: Blob,
    pub file: String,
    /// The file name has just been given to this picture: whatever is in the folder under it
    /// is something else, left there, and is written over.
    pub fresh: bool,
}

/// The picture of the background: one of the program's own by its number, the user's own in
/// a file, or not kept (the background is not a picture) and left as the window has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bg {
    Keep,
    Preset(usize),
    File(String),
}

/// A file name the program gives a picture: letters and digits and `.png`, nothing that
/// could lead out of the project's folder.
fn plain(file: &str) -> bool {
    let stem = file.strip_suffix(".png").unwrap_or("");
    !stem.is_empty() && stem.len() <= 32 && stem.bytes().all(|b| b.is_ascii_alphanumeric())
}

pub(crate) fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn num(v: f32) -> String {
    if v.is_finite() { format!("{v}") } else { "0".into() }
}

fn pt(p: P) -> String {
    format!("[{},{}]", num(p[0]), num(p[1]))
}

/// A colour as it is held: its four bytes, the first three already multiplied by the fourth.
fn col(c: Color32) -> String {
    let [r, g, b, a] = c.to_array();
    format!("[{r},{g},{b},{a}]")
}

fn pts(points: &[P]) -> String {
    let flat: Vec<String> = points.iter().flat_map(|p| [num(p[0]), num(p[1])]).collect();
    format!("[{}]", flat.join(","))
}

fn mode_key(m: BgMode) -> &'static str {
    match m {
        BgMode::None => "none",
        BgMode::Solid => "solid",
        BgMode::Gradient => "gradient",
        BgMode::Image => "image",
    }
}

fn kind_key(k: GradKind) -> &'static str {
    match k {
        GradKind::Linear => "linear",
        GradKind::Radial => "radial",
        GradKind::Conic => "conic",
    }
}

fn font_key(f: FontChoice) -> &'static str {
    match f {
        FontChoice::Sans => "sans",
        FontChoice::SansBold => "sans-bold",
        FontChoice::Mono => "mono",
    }
}

/// The file a picture on the sheet is kept in.
fn file_of<'a>(names: &'a [Named], pic: &Arc<Picture>) -> &'a str {
    names.iter().find(|n| matches!(&n.blob, Blob::Pic(p) if Arc::ptr_eq(p, pic))).map(|n| n.file.as_str()).unwrap_or("")
}

pub(crate) fn shape_text(s: &Shape, names: &[Named]) -> String {
    match s {
        Shape::Pen { pts: p, color, width } => format!(r#"{{"t":"pen","pts":{},"color":{},"width":{}}}"#, pts(p), col(*color), num(*width)),
        Shape::Highlight { pts: p, color, width } => format!(r#"{{"t":"highlight","pts":{},"color":{},"width":{}}}"#, pts(p), col(*color), num(*width)),
        Shape::Line { a, b, color, width } => format!(r#"{{"t":"line","a":{},"b":{},"color":{},"width":{}}}"#, pt(*a), pt(*b), col(*color), num(*width)),
        Shape::Arrow { a, b, color, width, bend } => {
            // a straight arrow is written as it was before arrows could bend
            let bend = if bend.is_empty() { String::new() } else { format!(r#","bend":{}"#, pts(bend)) };
            format!(r#"{{"t":"arrow","a":{},"b":{},"color":{},"width":{}{}}}"#, pt(*a), pt(*b), col(*color), num(*width), bend)
        }
        Shape::Rect { a, b, color, width, fill, angle } => {
            format!(r#"{{"t":"rect","a":{},"b":{},"color":{},"width":{},"fill":{},"angle":{}}}"#, pt(*a), pt(*b), col(*color), num(*width), col(*fill), num(*angle))
        }
        Shape::Oval { a, b, color, width, fill, angle } => {
            format!(r#"{{"t":"oval","a":{},"b":{},"color":{},"width":{},"fill":{},"angle":{}}}"#, pt(*a), pt(*b), col(*color), num(*width), col(*fill), num(*angle))
        }
        Shape::Censor { a, b, block, angle } => format!(r#"{{"t":"censor","a":{},"b":{},"block":{},"angle":{}}}"#, pt(*a), pt(*b), num(*block), num(*angle)),
        Shape::Heal { pts: p, width } => format!(r#"{{"t":"heal","pts":{},"width":{}}}"#, pts(p), num(*width)),
        Shape::Text { pos, text, color, size, fill, outline, font, area, angle } => format!(
            r#"{{"t":"text","pos":{},"text":{},"color":{},"size":{},"fill":{},"outline":{},"font":"{}","area":{},"angle":{}}}"#,
            pt(*pos),
            quote(text),
            col(*color),
            num(*size),
            col(*fill),
            col(*outline),
            font_key(*font),
            pt(*area),
            num(*angle)
        ),
        Shape::Number { pos, radius, color, fill, border } => {
            format!(r#"{{"t":"number","pos":{},"radius":{},"color":{},"fill":{},"border":{}}}"#, pt(*pos), num(*radius), col(*color), col(*fill), col(*border))
        }
        Shape::Image { a, b, pic, src, angle } => format!(
            r#"{{"t":"image","a":{},"b":{},"pic":{},"src":[{},{},{},{}],"angle":{}}}"#,
            pt(*a),
            pt(*b),
            quote(file_of(names, pic)),
            num(src[0]),
            num(src[1]),
            num(src[2]),
            num(src[3]),
            num(*angle)
        ),
    }
}

/// `project.json`: everything of a project but the pixels of its pictures, which are in the
/// files `names` gives them.
pub fn manifest(doc: &Doc, names: &[Named], bg: &Bg) -> String {
    let s = &doc.settings;
    let pics: Vec<String> = names
        .iter()
        .filter_map(|n| match &n.blob {
            Blob::Pic(p) => {
                let cuts: Vec<String> = p.stored_cuts().iter().map(|c| format!("[{},{},{},{},{}]", c[0], c[1], c[2], c[3], c[4])).collect();
                Some(format!(r#"{{"file":{},"cuts":[{}]}}"#, quote(&n.file), cuts.join(",")))
            }
            Blob::Bg(_) => None,
        })
        .collect();
    let shapes: Vec<String> = doc.shapes.iter().map(|sh| shape_text(sh, names)).collect();
    let (preset, file) = match bg {
        Bg::Keep => ("null".to_string(), "null".to_string()),
        Bg::Preset(i) => (i.to_string(), "null".to_string()),
        Bg::File(f) => ("null".to_string(), quote(f)),
    };
    let crop = doc.crop.map(|c| format!("[{},{},{},{}]", c[0], c[1], c[2], c[3])).unwrap_or_else(|| "null".into());
    let dir = doc.dir.as_ref().map(|d| quote(&d.to_string_lossy())).unwrap_or_else(|| "null".into());
    format!(
        concat!(
            "{{\"version\":1,\"name\":{},\"location\":{},\"dir\":{},\"created\":{},\"base\":[{},{}],\"crop\":{},\"sheet\":{},\n",
            "\"settings\":{{\"mode\":\"{}\",\"solid\":{},\"grad\":{{\"kind\":\"{}\",\"angle\":{},\"a\":{},\"b\":{}}},",
            "\"padding\":{},\"radius\":{},\"aspect\":{},\"shadow\":{},\"auto_balance\":{},\"bg_preset\":{},\"bg_file\":{}}},\n",
            "\"pics\":[{}],\n\"shapes\":[\n{}\n]}}\n"
        ),
        quote(&doc.name),
        quote(&doc.location),
        dir,
        doc.created,
        doc.base[0],
        doc.base[1],
        crop,
        col(doc.sheet),
        mode_key(s.mode),
        col(s.solid),
        kind_key(s.grad.kind),
        num(s.grad.angle),
        col(s.grad.a),
        col(s.grad.b),
        s.padding,
        s.radius,
        quote(ASPECTS.get(s.aspect).map(|a| a.0).unwrap_or("Auto")),
        s.shadow,
        s.auto_balance,
        preset,
        file,
        pics.join(","),
        shapes.join(",\n"),
    )
}

// ---------------------------------------------------------------- reading a project

fn f32_of(j: Option<&Json>) -> Option<f32> {
    match j? {
        Json::Num(n) if n.is_finite() => Some(*n as f32),
        _ => None,
    }
}

fn int_of(j: Option<&Json>) -> Option<i32> {
    f32_of(j).map(|v| v.round() as i32)
}

fn point_of(j: Option<&Json>) -> Option<P> {
    let v = j?.items();
    (v.len() == 2).then(|| Some([f32_of(v.first())?, f32_of(v.get(1))?])).flatten()
}

fn four_of(j: Option<&Json>) -> Option<[f32; 4]> {
    let v = j?.items();
    (v.len() == 4).then(|| Some([f32_of(v.first())?, f32_of(v.get(1))?, f32_of(v.get(2))?, f32_of(v.get(3))?])).flatten()
}

fn color_of(j: Option<&Json>) -> Option<Color32> {
    let [r, g, b, a] = four_of(j)?.map(|v| v.clamp(0.0, 255.0) as u8);
    // a colour is held multiplied: no part of it is more than its alpha
    Some(Color32::from_rgba_premultiplied(r.min(a), g.min(a), b.min(a), a))
}

fn points_of(j: Option<&Json>) -> Option<Vec<P>> {
    let v = j?.items();
    v.chunks_exact(2).map(|c| Some([f32_of(c.first())?, f32_of(c.get(1))?])).collect()
}

pub(crate) fn shape_of(j: &Json, pics: &HashMap<String, Arc<Picture>>) -> Option<Shape> {
    let g = |k: &str| j.get(k);
    Some(match g("t")?.str() {
        "pen" => Shape::Pen { pts: points_of(g("pts"))?, color: color_of(g("color"))?, width: f32_of(g("width"))? },
        "highlight" => Shape::Highlight { pts: points_of(g("pts"))?, color: color_of(g("color"))?, width: f32_of(g("width"))? },
        "line" => Shape::Line { a: point_of(g("a"))?, b: point_of(g("b"))?, color: color_of(g("color"))?, width: f32_of(g("width"))? },
        "arrow" => Shape::Arrow { a: point_of(g("a"))?, b: point_of(g("b"))?, color: color_of(g("color"))?, width: f32_of(g("width"))?, bend: points_of(g("bend")).unwrap_or_default() },
        "rect" => Shape::Rect { a: point_of(g("a"))?, b: point_of(g("b"))?, color: color_of(g("color"))?, width: f32_of(g("width"))?, fill: color_of(g("fill"))?, angle: f32_of(g("angle"))? },
        "oval" => Shape::Oval { a: point_of(g("a"))?, b: point_of(g("b"))?, color: color_of(g("color"))?, width: f32_of(g("width"))?, fill: color_of(g("fill"))?, angle: f32_of(g("angle"))? },
        "censor" => Shape::Censor { a: point_of(g("a"))?, b: point_of(g("b"))?, block: f32_of(g("block"))?, angle: f32_of(g("angle"))? },
        "heal" => Shape::Heal { pts: points_of(g("pts"))?, width: f32_of(g("width"))? },
        "text" => Shape::Text {
            pos: point_of(g("pos"))?,
            text: g("text")?.str().to_string(),
            color: color_of(g("color"))?,
            size: f32_of(g("size"))?,
            fill: color_of(g("fill"))?,
            outline: color_of(g("outline"))?,
            font: FontChoice::ALL.into_iter().find(|f| font_key(*f) == g("font").map(|v| v.str()).unwrap_or("")).unwrap_or(FontChoice::Sans),
            area: point_of(g("area"))?,
            angle: f32_of(g("angle"))?,
        },
        "number" => Shape::Number { pos: point_of(g("pos"))?, radius: f32_of(g("radius"))?, color: color_of(g("color"))?, fill: color_of(g("fill"))?, border: color_of(g("border"))? },
        "image" => Shape::Image { a: point_of(g("a"))?, b: point_of(g("b"))?, pic: pics.get(g("pic")?.str())?.clone(), src: four_of(g("src"))?, angle: f32_of(g("angle"))? },
        _ => return None,
    })
}

/// A project read from its folder.
pub struct Loaded {
    pub doc: Doc,
    /// The pictures on the sheet and the files they were read from.
    pub names: Vec<Named>,
    /// The picture of the background; a picture of the user's own is in `doc.settings`.
    pub bg: Bg,
    /// The number a new picture file of the project may take: one more than any file in its
    /// folder has, whether the project still uses it or not.
    pub next: u32,
}

/// Reads a project. `settings` are the window's, for what the project does not say.
pub fn load(root: &Path, id: &str, settings: &Settings) -> Result<Loaded, String> {
    let created = created_of(id).ok_or("not a project")?;
    let dir = root.join(id);
    let text = std::fs::read_to_string(dir.join(MANIFEST)).map_err(|e| e.to_string())?;
    let j = json::parse(&text).ok_or("project.json is damaged")?;
    let damaged = || "project.json is damaged".to_string();
    if j.get("kind").is_some_and(|k| k.str() == RECORDING) {
        return Err("it is a recording, not a picture".into());
    }

    let mut pics: HashMap<String, Arc<Picture>> = HashMap::new();
    let mut names = Vec::new();
    for p in j.get("pics").map(|p| p.items()).unwrap_or(&[]) {
        let file = p.get("file").map(|f| f.str()).unwrap_or("");
        if !plain(file) || pics.contains_key(file) {
            return Err(damaged());
        }
        let cuts: Vec<[i32; 5]> = p
            .get("cuts")
            .map(|c| c.items())
            .unwrap_or(&[])
            .iter()
            .filter_map(|c| {
                let v = c.items();
                (v.len() == 5).then(|| Some([int_of(v.first())?, int_of(v.get(1))?, int_of(v.get(2))?, int_of(v.get(3))?, int_of(v.get(4))?])).flatten()
            })
            .collect();
        let img = image::open(dir.join(file)).map_err(|e| format!("{file}: {e}"))?.to_rgba8();
        let pic = Arc::new(Picture::restored(&img, &cuts));
        pics.insert(file.to_string(), pic.clone());
        names.push(Named { blob: Blob::Pic(pic), file: file.to_string(), fresh: false });
    }

    let shapes: Vec<Shape> = j.get("shapes").map(|s| s.items()).unwrap_or(&[]).iter().map(|s| shape_of(s, &pics)).collect::<Option<_>>().ok_or_else(damaged)?;
    let base = j.get("base").map(|b| b.items()).unwrap_or(&[]);
    let side = |k: usize| int_of(base.get(k)).filter(|v| (1..=render::MAX_SHEET).contains(v)).map(|v| v as u32);
    let base = [side(0).ok_or_else(damaged)?, side(1).ok_or_else(damaged)?];
    if shapes.is_empty() {
        return Err(damaged());
    }
    // a frame of nothing, or one no sheet can be, is not taken from the file
    let crop = four_of(j.get("crop")).map(|c| c.map(|v| v.round() as i32)).filter(|c| {
        let far = render::MAX_SHEET * 4;
        c[2] >= 1 && c[3] >= 1 && c[2] <= render::MAX_SHEET && c[3] <= render::MAX_SHEET && c[0].abs() <= far && c[1].abs() <= far
    });

    let mut s = settings.clone();
    let mut bg = Bg::Keep;
    if let Some(js) = j.get("settings") {
        let g = |k: &str| js.get(k);
        s.mode = [BgMode::None, BgMode::Solid, BgMode::Gradient, BgMode::Image].into_iter().find(|m| mode_key(*m) == g("mode").map(|v| v.str()).unwrap_or("")).unwrap_or(BgMode::None);
        s.solid = color_of(g("solid")).unwrap_or(s.solid);
        if let Some(gr) = g("grad") {
            s.grad = Gradient {
                kind: [GradKind::Linear, GradKind::Radial, GradKind::Conic].into_iter().find(|k| kind_key(*k) == gr.get("kind").map(|v| v.str()).unwrap_or("")).unwrap_or(s.grad.kind),
                angle: f32_of(gr.get("angle")).unwrap_or(s.grad.angle),
                a: color_of(gr.get("a")).unwrap_or(s.grad.a),
                b: color_of(gr.get("b")).unwrap_or(s.grad.b),
            };
        }
        s.padding = int_of(g("padding")).unwrap_or(s.padding).clamp(0, 100);
        s.radius = int_of(g("radius")).unwrap_or(s.radius).clamp(0, 100);
        s.shadow = int_of(g("shadow")).unwrap_or(s.shadow).clamp(0, 100);
        s.aspect = ASPECTS.iter().position(|a| a.0 == g("aspect").map(|v| v.str()).unwrap_or("")).unwrap_or(0);
        s.auto_balance = matches!(g("auto_balance"), Some(Json::Bool(true)));
        if let Some(i) = int_of(g("bg_preset")).filter(|i| *i >= 0) {
            bg = Bg::Preset(i as usize);
        } else if let Some(file) = g("bg_file").map(|f| f.str()).filter(|f| plain(f)) {
            // a background that cannot be read is not worth losing the project for
            if let Ok(img) = image::open(dir.join(file)) {
                let img = Arc::new(img.to_rgba8());
                s.bg_image = Some(img.clone());
                names.push(Named { blob: Blob::Bg(img), file: file.to_string(), fresh: false });
                bg = Bg::File(file.to_string());
            }
        }
    }

    let text_of = |k: &str| j.get(k).map(|v| v.str().to_string()).unwrap_or_default();
    let doc = Doc {
        name: text_of("name"),
        location: text_of("location"),
        dir: j.get("dir").map(|d| d.str()).filter(|d| !d.is_empty()).map(PathBuf::from).filter(|d| d.is_absolute()),
        created,
        base,
        crop,
        sheet: color_of(j.get("sheet")).unwrap_or(Color32::WHITE),
        shapes,
        settings: s,
    };
    let in_folder = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned());
    let next = names.iter().map(|n| n.file.clone()).chain(in_folder).filter_map(|f| number_of(&f)).max().map_or(0, |n| n + 1);
    Ok(Loaded { doc, names, bg, next })
}

/// The number in the name of a picture file: 12 of `p12.png`.
fn number_of(file: &str) -> Option<u32> {
    plain(file).then(|| file.trim_end_matches(".png").get(1..)?.parse().ok()).flatten()
}

// ---------------------------------------------------------------- writing a project

/// One writing of a project: its folder, `project.json`, every picture it has (those not yet
/// in the folder are written) and what the small picture is drawn from.
pub struct Job {
    pub dir: PathBuf,
    pub id: String,
    pub manifest: String,
    pub names: Vec<Named>,
    pub doc: Doc,
}

/// Writes `bytes` under a name of its own first, so that a file is either whole or not there.
fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let part = path.with_extension("part");
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, path)
}

fn png(img: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// The small picture of a project: the picture as it would be saved, made to fit.
fn small(doc: &Doc) -> RgbaImage {
    let [w, h] = doc.base;
    let frame = doc.crop.unwrap_or([0, 0, w as i32, h as i32]);
    let (img, _) = render::render(&doc.shapes, frame, doc.sheet, &doc.settings);
    let k = (THUMB as f32 / img.width().max(img.height()).max(1) as f32).min(1.0);
    image::imageops::thumbnail(&img, ((img.width() as f32 * k).round() as u32).max(1), ((img.height() as f32 * k).round() as u32).max(1))
}

/// Writes a project into its folder.
pub fn write(job: &Job) -> Result<(), String> {
    let err = |e: std::io::Error| e.to_string();
    std::fs::create_dir_all(&job.dir).map_err(err)?;
    for n in &job.names {
        let path = job.dir.join(&n.file);
        if !plain(&n.file) || (path.is_file() && !n.fresh) {
            continue;
        }
        // gone first: should the writing fail, the next one finds no file and tries again
        let _ = std::fs::remove_file(&path);
        let bytes = match &n.blob {
            Blob::Pic(p) => png(&p.stored().0)?,
            Blob::Bg(img) => png(img)?,
        };
        write_whole(&path, &bytes).map_err(err)?;
    }
    write_whole(&job.dir.join(MANIFEST), job.manifest.as_bytes()).map_err(err)?;
    // the list shows the project without its small picture until there is one
    if let Ok(bytes) = png(&small(&job.doc)) {
        let _ = write_whole(&job.dir.join(THUMB_FILE), &bytes);
    }
    // pictures the project no longer has, and what an interrupted writing left
    for e in std::fs::read_dir(&job.dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let ours = name == MANIFEST || name == THUMB_FILE || job.names.iter().any(|n| n.file == name);
        if !ours && (plain(&name) || name.ends_with(".part")) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    Ok(())
}

enum Msg {
    Save(Box<Job>),
    Keep(Box<Reel>),
    Flush(mpsc::Sender<()>),
}

/// Writes projects on a thread of its own: a large screenshot takes a while to pack.
pub struct Saver {
    tx: mpsc::Sender<Msg>,
    done: mpsc::Receiver<(String, Result<(), String>)>,
}

impl Saver {
    /// `wake` is called after each writing, for the window to show what has changed.
    pub fn new(wake: impl Fn() + Send + 'static) -> Saver {
        let (tx, rx) = mpsc::channel::<Msg>();
        let (done_tx, done) = mpsc::channel();
        std::thread::spawn(move || {
            for msg in rx {
                match msg {
                    Msg::Save(job) => {
                        let _ = done_tx.send((job.id.clone(), write(&job)));
                        wake();
                    }
                    Msg::Keep(reel) => {
                        let _ = done_tx.send((reel.id.clone(), write_reel(&reel)));
                        wake();
                    }
                    Msg::Flush(ack) => {
                        let _ = ack.send(());
                    }
                }
            }
        });
        Saver { tx, done }
    }

    pub fn save(&self, job: Job) {
        let _ = self.tx.send(Msg::Save(Box::new(job)));
    }

    /// Hands the project of a recording over to be written.
    pub fn keep(&self, reel: Reel) {
        let _ = self.tx.send(Msg::Keep(Box::new(reel)));
    }

    /// Waits until everything handed over so far is written.
    pub fn flush(&self) {
        let (ack, wait) = mpsc::channel();
        if self.tx.send(Msg::Flush(ack)).is_ok() {
            let _ = wait.recv();
        }
    }

    /// The projects written since the last call, and how each writing went.
    pub fn finished(&self) -> Vec<(String, Result<(), String>)> {
        self.done.try_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("skrinchik-test-{}-history-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn picture(w: u32, h: u32) -> Arc<Picture> {
        Arc::new(Picture::whole(&RgbaImage::from_fn(w, h, |x, y| Rgba([(x * 7) as u8, (y * 5) as u8, 90, 255]))))
    }

    /// A project with a shape of every kind, the screenshot and a second picture on it.
    fn sample(created: u64) -> (Doc, Vec<Named>) {
        let (base, over) = (picture(64, 40), picture(16, 16));
        let red = Color32::from_rgb(0xe0, 0x1b, 0x24);
        let clear = Color32::from_rgba_unmultiplied(246, 211, 45, 102);
        let shapes = vec![
            Shape::Image { a: [0.0, 0.0], b: [64.0, 40.0], pic: base.clone(), src: [0.0, 0.0, 64.0, 40.0], angle: 0.0 },
            Shape::Pen { pts: vec![[1.5, 2.25], [3.0, 4.0], [10.125, 7.0]], color: red, width: 8.0 },
            Shape::Highlight { pts: vec![[5.0, 30.0], [40.0, 30.0]], color: clear, width: 24.0 },
            Shape::Line { a: [1.0, 2.0], b: [30.0, 4.0], color: red, width: 5.0 },
            Shape::Arrow { a: [45.0, 5.0], b: [60.0, 30.0], color: red, width: 5.0, bend: vec![] },
            Shape::Rect { a: [3.0, 8.0], b: [50.0, 20.0], color: red, width: 4.0, fill: Color32::TRANSPARENT, angle: 45.0 },
            Shape::Oval { a: [5.0, 4.0], b: [20.0, 30.0], color: red, width: 4.0, fill: clear, angle: -20.5 },
            Shape::Censor { a: [6.0, 1.0], b: [20.0, 15.0], block: 12.0, angle: 30.0 },
            Shape::Heal { pts: vec![[2.0, 2.0], [9.0, 9.0]], width: 10.0 },
            Shape::Text { pos: [12.0, 8.0], text: "Строка \"в кавычках\"\nвторая\t\\ 😀".into(), color: Color32::BLACK, size: 30.0, fill: Color32::WHITE, outline: red, font: FontChoice::Mono, area: [22.0, 15.0], angle: -30.0 },
            Shape::Number { pos: [9.0, 5.0], radius: 18.0, color: Color32::BLACK, fill: red, border: Color32::TRANSPARENT },
            Shape::Image { a: [30.0, 10.0], b: [46.0, 26.0], pic: over.clone(), src: [2.0, 2.0, 14.0, 12.0], angle: 25.0 },
            Shape::Image { a: [40.0, 10.0], b: [56.0, 26.0], pic: over.clone(), src: [0.0, 0.0, 16.0, 16.0], angle: 0.0 },
            Shape::Arrow { a: [5.0, 35.0], b: [60.0, 2.0], color: red, width: 4.0, bend: vec![[20.5, 10.0], [40.0, 38.25]] },
        ];
        let mut settings = Settings::default();
        settings.mode = BgMode::Gradient;
        settings.grad = Gradient { kind: GradKind::Conic, angle: 33.5, a: red, b: clear };
        settings.padding = 12;
        settings.radius = 7;
        settings.aspect = 2;
        settings.shadow = 9;
        settings.auto_balance = true;
        let doc = Doc { name: "Снимок \"1\"".into(), location: "Screenshot".into(), dir: None, created, base: [64, 40], crop: Some([-4, 2, 50, 30]), sheet: Color32::WHITE, shapes, settings };
        let names = vec![Named { blob: Blob::Pic(base), file: "p0.png".into(), fresh: false }, Named { blob: Blob::Pic(over), file: "p1.png".into(), fresh: false }];
        (doc, names)
    }

    fn save(root: &Path, id: &str, doc: &Doc, names: &[Named], bg: &Bg) {
        write(&Job { dir: root.join(id), id: id.into(), manifest: manifest(doc, names, bg), names: names.to_vec(), doc: doc.clone() }).unwrap();
    }

    #[test]
    fn a_project_comes_back_from_its_folder_as_it_was_written() {
        let root = temp("round");
        let (doc, names) = sample(1_765_000_000);
        let id = "1765000000-1-0";
        save(&root, id, &doc, &names, &Bg::Preset(2));
        let got = load(&root, id, &Settings::default()).unwrap();
        // written again from what was read, it is the same text: nothing was lost or changed
        assert_eq!(manifest(&got.doc, &got.names, &got.bg), manifest(&doc, &names, &Bg::Preset(2)));
        assert_eq!(got.bg, Bg::Preset(2));
        assert_eq!((got.doc.base, got.doc.crop, got.doc.created), ([64, 40], Some([-4, 2, 50, 30]), 1_765_000_000));
        assert_eq!(got.doc.shapes.len(), doc.shapes.len());
        // the two objects made of one picture are one picture again
        let pic = |s: &Shape| match s {
            Shape::Image { pic, .. } => pic.clone(),
            _ => panic!("not a picture"),
        };
        assert!(Arc::ptr_eq(&pic(&got.doc.shapes[11]), &pic(&got.doc.shapes[12])));
        assert_eq!(pic(&got.doc.shapes[0]).stored().0, pic(&doc.shapes[0]).stored().0);
        // a bent arrow keeps the points it is bent by
        assert_eq!(got.doc.shapes.last(), doc.shapes.last());
        // and it looks the same
        let frame = doc.crop.unwrap();
        assert_eq!(render::render(&got.doc.shapes, frame, got.doc.sheet, &got.doc.settings).0, render::render(&doc.shapes, frame, doc.sheet, &doc.settings).0);
        assert_eq!(name(&root, id).as_deref(), Some("Снимок \"1\""));
        let small = thumb(&root, id).unwrap();
        assert!(small.width() <= THUMB && small.height() <= THUMB && small.width() > 8);
        assert_eq!(got.next, 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_arrow_written_before_arrows_could_bend_is_read_as_a_straight_arrow() {
        let old = r#"{"t":"arrow","a":[45,5],"b":[60,30],"color":[224,27,36,255],"width":5}"#;
        let got = shape_of(&json::parse(old).unwrap(), &HashMap::new()).unwrap();
        assert_eq!(got, Shape::Arrow { a: [45.0, 5.0], b: [60.0, 30.0], color: Color32::from_rgb(224, 27, 36), width: 5.0, bend: vec![] });
        // and a straight arrow is still written without them
        assert_eq!(shape_text(&got, &[]), old);
    }

    #[test]
    fn a_picture_with_cuts_comes_back_with_its_cuts() {
        let root = temp("cuts");
        let (mut doc, _) = sample(1_765_000_000);
        doc.shapes.truncate(2);
        doc.crop = None;
        let cut = render::Cut { rows: true, from: 12.0, to: 22.0, edge: render::CutEdge::Torn };
        let (shapes, frame) = render::cut_out(&doc.shapes, [0, 0, 64, 40], &cut).unwrap();
        let pic = shapes.iter().find_map(|s| if let Shape::Image { pic, .. } = s { Some(pic.clone()) } else { None }).unwrap();
        assert!(!pic.stored_cuts().is_empty(), "the cut left its mark on the picture");
        doc.shapes = shapes;
        doc.base = [frame[2] as u32, frame[3] as u32];
        let names = vec![Named { blob: Blob::Pic(pic.clone()), file: "p0.png".into(), fresh: true }];
        let id = "1765000000-1-0";
        save(&root, id, &doc, &names, &Bg::Keep);
        let got = load(&root, id, &Settings::default()).unwrap();
        assert_eq!(manifest(&got.doc, &got.names, &got.bg), manifest(&doc, &names, &Bg::Keep));
        let back = match &got.doc.shapes[0] {
            Shape::Image { pic, .. } => pic.clone(),
            _ => panic!("not a picture"),
        };
        // the paper, the cuts and, drawn from the two, the shadows in the gaps
        assert_eq!((back.stored().0, back.stored_cuts()), (pic.stored().0, pic.stored_cuts()));
        assert_eq!(render::render(&got.doc.shapes, frame, got.doc.sheet, &got.doc.settings).0, render::render(&doc.shapes, frame, doc.sheet, &doc.settings).0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_file_left_in_the_folder_is_never_taken_for_a_new_picture() {
        let root = temp("stray");
        let (mut doc, mut names) = sample(1_765_000_000);
        let id = "1765000000-1-0";
        doc.shapes.truncate(11);
        names.truncate(1);
        save(&root, id, &doc, &names, &Bg::Keep);
        // a picture of an earlier writing that was not cleared away
        let stray = RgbaImage::from_pixel(16, 16, Rgba([9, 9, 9, 255]));
        stray.save(root.join(id).join("p1.png")).unwrap();
        stray.save(root.join(id).join("p5.png")).unwrap();
        let got = load(&root, id, &Settings::default()).unwrap();
        assert_eq!(got.next, 6, "a new picture gets a number no file in the folder has");
        // and should it get the name of such a file all the same, it is written over it
        let new = picture(16, 16);
        doc.shapes.push(Shape::Image { a: [1.0, 1.0], b: [17.0, 17.0], pic: new.clone(), src: [0.0, 0.0, 16.0, 16.0], angle: 0.0 });
        names.push(Named { blob: Blob::Pic(new.clone()), file: "p1.png".into(), fresh: true });
        save(&root, id, &doc, &names, &Bg::Keep);
        let got = load(&root, id, &Settings::default()).unwrap();
        let back = match got.doc.shapes.last() {
            Some(Shape::Image { pic, .. }) => pic.stored().0,
            _ => panic!("not a picture"),
        };
        assert_eq!(back, new.stored().0);
        assert!(!root.join(id).join("p5.png").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_picture_is_written_once_and_one_no_longer_used_is_removed() {
        let root = temp("blobs");
        let (mut doc, mut names) = sample(1_765_000_000);
        let id = "1765000000-1-0";
        save(&root, id, &doc, &names, &Bg::Keep);
        let file = root.join(id).join("p0.png");
        // a file that is there is not written again: what is in it stays
        std::fs::write(&file, b"kept").unwrap();
        save(&root, id, &doc, &names, &Bg::Keep);
        assert_eq!(std::fs::read(&file).unwrap(), b"kept");
        // the second picture is taken off the sheet: its file goes, and a leftover with it
        std::fs::write(root.join(id).join("p7.part"), b"x").unwrap();
        doc.shapes.truncate(11);
        names.truncate(1);
        save(&root, id, &doc, &names, &Bg::Keep);
        assert!(file.is_file() && !root.join(id).join("p1.png").exists() && !root.join(id).join("p7.part").exists());
        assert!(root.join(id).join(THUMB_FILE).is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_background_picture_of_the_user_is_kept_with_the_project() {
        let root = temp("bg");
        let (mut doc, mut names) = sample(1_765_000_000);
        let own = Arc::new(RgbaImage::from_pixel(8, 6, Rgba([1, 2, 3, 255])));
        doc.settings.mode = BgMode::Image;
        doc.settings.bg_image = Some(own.clone());
        names.push(Named { blob: Blob::Bg(own.clone()), file: "b2.png".into(), fresh: true });
        let id = "1765000000-1-0";
        save(&root, id, &doc, &names, &Bg::File("b2.png".into()));
        let got = load(&root, id, &Settings::default()).unwrap();
        assert_eq!(got.bg, Bg::File("b2.png".into()));
        assert_eq!(got.doc.settings.bg_image.as_deref(), Some(&*own));
        assert_eq!(got.names.len(), 3);
        assert_eq!(got.next, 3);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_damaged_project_is_refused_and_not_followed_out_of_its_folder() {
        let root = temp("bad");
        let (doc, names) = sample(1_765_000_000);
        let id = "1765000000-1-0";
        save(&root, id, &doc, &names, &Bg::Keep);
        let path = root.join(id).join(MANIFEST);
        let good = std::fs::read_to_string(&path).unwrap();
        for bad in [good.replace("\"p0.png\"", "\"../p0.png\""), good.replace("\"base\":[64,40]", "\"base\":[0,40]"), good[..good.len() / 2].to_string(), good.replace("\"t\":\"pen\"", "\"t\":\"pencil\"")] {
            std::fs::write(&path, bad).unwrap();
            assert!(load(&root, id, &Settings::default()).is_err());
        }
        // a picture that is gone
        std::fs::write(&path, &good).unwrap();
        std::fs::remove_file(root.join(id).join("p1.png")).unwrap();
        assert!(load(&root, id, &Settings::default()).is_err());
        // and a name that is not a project's
        assert!(load(&root, "../x", &Settings::default()).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_list_is_the_folders_newest_first_and_only_the_newest_are_kept() {
        let root = temp("list");
        let (doc, names) = sample(0);
        for (i, id) in ["1765000100-7-0", "1765000300-7-1", "1765000200-9-0", "1765000300-7-2"].iter().enumerate() {
            save(&root, id, &Doc { created: created_of(id).unwrap(), name: format!("n{i}"), ..doc.clone() }, &names, &Bg::Keep);
        }
        // what is not a project is not listed, and is left alone
        std::fs::create_dir_all(root.join("notes")).unwrap();
        std::fs::create_dir_all(root.join("1765000400-7-9")).unwrap();
        let ids = |root: &Path| list(root).into_iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(ids(&root), ["1765000300-7-2", "1765000300-7-1", "1765000200-9-0", "1765000100-7-0"]);
        assert_eq!(list(&root)[2].created, 1_765_000_200);
        // the oldest go, but not the one that is open
        prune(&root, 2, &["1765000100-7-0"]);
        assert_eq!(ids(&root), ["1765000300-7-2", "1765000300-7-1", "1765000100-7-0"]);
        remove(&root, "1765000300-7-1");
        remove(&root, "../notes");
        assert_eq!(ids(&root), ["1765000300-7-2", "1765000100-7-0"]);
        clear(&root);
        assert!(ids(&root).is_empty() && root.join("notes").is_dir());
        assert!(list(&root.join("nowhere")).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn new_projects_get_names_of_their_own() {
        let (a, b) = (new_id(1_765_000_000), new_id(1_765_000_000));
        assert_ne!(a, b);
        assert_eq!((created_of(&a), created_of(&b)), (Some(1_765_000_000), Some(1_765_000_000)));
        for bad in ["", "1765000000", "1765000000-1", "1765000000-1-0-0", "a-1-0", "1765000000--0", "../1-1-1", "1765000000-1-0/.."] {
            assert_eq!(created_of(bad), None, "{bad}");
        }
    }

    #[test]
    fn projects_are_sorted_by_the_days_of_this_place() {
        // 07.12.2026 08:17 at UTC+5 is 03:17 UTC
        let day = 86400;
        let offset = 5 * 3600;
        let now = (days_from_civil(2026, 12, 7) * day + 3 * 3600 + 17 * 60) as u64;
        assert_eq!(clock(now + 29, offset), "2026-12-07-08-17-29");
        // the day is the day of this place: 22:00 UTC is three in the morning of the next
        assert_eq!(clock(now + 19 * 3600, offset), "2026-12-08-03-17-00");
        let ago = |days: i64| (now as i64 - days * day) as u64;
        // made yesterday at 23:30 local time, less than nine hours ago, is yesterday's
        let late = (days_from_civil(2026, 12, 6) * day + 18 * 3600 + 30 * 60) as u64;
        assert_eq!(Group::of(late, now, offset), Group::Yesterday);
        // and at 00:10 today local time, which is still the 6th in UTC, is today's
        assert_eq!(Group::of(late + 40 * 60, now, offset), Group::Today);
        for (days, group) in [(0, Group::Today), (1, Group::Yesterday), (2, Group::ThreeDays), (3, Group::ThreeDays), (4, Group::Week), (7, Group::Week), (8, Group::Month), (30, Group::Month), (31, Group::Year), (365, Group::Year), (366, Group::Older), (4000, Group::Older)] {
            assert_eq!(Group::of(ago(days), now, offset), group, "{days} days ago");
        }
        // a clock set back: a project from the future is today's
        assert_eq!(Group::of(now + 3 * day as u64, now, offset), Group::Today);
        assert_eq!(stamp(now, now, offset), "08:17");
        assert_eq!(stamp(late, now, offset), "06.12.2026 23:30");
        assert_eq!(stamp(ago(366), now, offset), "06.12.2025 08:17");
        assert_eq!(civil_from_days(days_from_civil(2024, 2, 29)), (2024, 2, 29));
        assert_eq!(civil_from_days(0), (1970, 1, 1));
    }

    #[test]
    fn a_recording_is_a_project_that_says_where_its_file_lies() {
        let root = temp("reel");
        let film = PathBuf::from(if cfg!(windows) { "C:\\films\\Запись \"1\".mp4" } else { "/films/Запись \"1\".mp4" });
        let id = "1765000200-7-0";
        let said = reel_manifest("Запись \"1\"", &film, "{\"length\":5}");
        write_reel(&Reel { dir: root.join(id), id: id.into(), manifest: Some(said.clone()), thumb: None }).unwrap();
        // in the list with the pictures, under its name, without a small picture yet
        assert_eq!(list(&root), [Entry { id: id.into(), created: 1765000200 }]);
        assert_eq!(name(&root, id).as_deref(), Some("Запись \"1\""));
        assert!(!has_thumb(&root, id) && thumb(&root, id).is_none());
        assert_eq!(recording(&root, id), Some((film.clone(), said.clone())));
        assert_eq!(json::parse(&said).unwrap().get("recording").and_then(|r| r.get("length")), Some(&Json::Num(5.0)));
        // the small picture comes later, and leaves what the project says as it is
        let seen = RgbaImage::from_pixel(1200, 600, Rgba([9, 9, 9, 255]));
        write_reel(&Reel { dir: root.join(id), id: id.into(), manifest: None, thumb: Some(small_of(&seen)) }).unwrap();
        assert_eq!(thumb(&root, id).map(|t| t.dimensions()), Some((360, 180)));
        assert_eq!(recording(&root, id), Some((film.clone(), said)));
        // the newest project of a file is the one to open the file with
        let newer = "1765000300-7-0";
        write_reel(&Reel { dir: root.join(newer), id: newer.into(), manifest: Some(reel_manifest("x", &film, "{}")), thumb: None }).unwrap();
        assert_eq!(recording_of(&root, &film).as_deref(), Some(newer));
        assert_eq!(recording_of(&root, &film.with_file_name("other.mp4")), None);
        // it is no picture: the editor is not given a sheet of it, and a picture is no recording
        assert!(load(&root, id, &Settings::default()).is_err());
        let doc = Doc { name: "p".into(), location: String::new(), dir: None, created: 1765000400, base: [4, 4], crop: None, sheet: Color32::WHITE, shapes: vec![Shape::Line { a: [0.0, 0.0], b: [1.0, 1.0], color: Color32::RED, width: 1.0 }], settings: Settings::default() };
        let picture = "1765000400-7-0";
        write(&Job { dir: root.join(picture), id: picture.into(), manifest: manifest(&doc, &[], &Bg::Keep), names: Vec::new(), doc }).unwrap();
        assert_eq!(recording(&root, picture), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_saver_writes_on_its_own_thread_and_says_when_it_is_done() {
        let root = temp("saver");
        let (doc, names) = sample(1_765_000_000);
        let id = "1765000000-1-0";
        let saver = Saver::new(|| {});
        saver.save(Job { dir: root.join(id), id: id.into(), manifest: manifest(&doc, &names, &Bg::Keep), names: names.clone(), doc: doc.clone() });
        saver.flush();
        assert_eq!(saver.finished(), vec![(id.to_string(), Ok(()))]);
        assert!(saver.finished().is_empty());
        assert_eq!(list(&root).len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }
}
