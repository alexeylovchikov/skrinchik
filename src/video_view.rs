//! A recording in the window: its picture where a screenshot's would be, under it the time
//! line with the notes drawn over the recording and the parts of it that are kept, and under
//! that the buttons to play it, to cut it in parts, to take parts out and to save what is
//! left as a new file, or as a GIF, a smaller copy or one picture for the editor (`export`).
//! Only recordings made by this program are opened.
//!
//! What is drawn over the recording is drawn with the tools of the picture editor, on a clear
//! sheet of the recording's size that the editor holds in the place of a picture. Once a
//! frame the two are brought together (`exchange`): what the editor changed goes into the
//! note that is shown at that time, and when another note comes on the screen, the editor is
//! given the shapes of that one.
//!
//! What is done to a recording is kept with it in the history (`kept`, `parting`), so that
//! the recording can be opened again as it was left (`restore`); the file of the recording
//! is never changed.

use crate::codec;
use crate::cuts::{Dub, Follow, Followed, Hush, Part, Parts, RATES, Steps, ZOOMS};
use crate::follow::{LIGHT, Scene, Trail, light_radius};
use crate::history;
use crate::i18n::{tr, trf};
use crate::json::Json;
use crate::movie::Unreadable;
use crate::notes::{Held, Notes};
use crate::overlay::Layer;
use crate::player::{Dubbed, Player, Unopened, Wave};
use crate::record_view::free_path;
use crate::render::{FontChoice, Shape};
use crate::trim::{Change, Failed, Job, trim_to};
use crate::veil::Veil;
use crate::widgets::*;
use egui::{Align2, Color32, CornerRadius, Id, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, pos2, vec2};
use egui_phosphor::regular as ic;
use std::path::{Path, PathBuf};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

/// Whether this system's version of the program plays recordings.
pub const AVAILABLE: bool = true;

/// How large, in hundredths of the recording's size each way, a GIF or a smaller copy of it
/// may be made.
const EXPORT_SIZES: [usize; 4] = [100, 75, 50, 33];

/// What is made of a recording besides a recording of what is left of it. Where a file is
/// made, it is asked where it goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Export {
    /// The picture on the screen, with what is drawn over it, as a picture for the editor:
    /// it takes the place of the recording in the window.
    Frame,
    /// What is left of the recording as a GIF this large.
    Gif([usize; 2]),
    /// What is left of it as a recording with pictures this large.
    Copy([usize; 2]),
}

#[derive(Default)]
pub struct State {
    showing: Option<Showing>,
    /// A recording to open as soon as the codec is on this computer.
    waiting: Option<PathBuf>,
    /// What was done to the recording that has just left the window and was not handed over
    /// to be kept yet: which recording it was, and its `project.json`.
    parting: Option<(u64, String)>,
    /// A window of the program is over the recording: the keys are that window's.
    under: bool,
    /// The folder of the recording's project in the history, where the voices said anew
    /// over it are kept; without one they are kept in a folder of their own.
    home: Option<PathBuf>,
}

/// What is done to a recording: the parts of it that are kept and how fast each is played,
/// what is drawn over it, the frame that is kept of its pictures, and which of its sound is
/// muted.
#[derive(Clone)]
struct Edit {
    parts: Parts,
    notes: Notes,
    hush: Hush,
    /// The left and top edge of the frame, how wide and how high it is; None is all of the
    /// picture.
    crop: Option<[u32; 4]>,
}

impl Edit {
    /// The same parts at the same pace, the same notes at the same times in the same rows,
    /// the same frame.
    fn same(&self, other: &Edit) -> bool {
        self.parts == other.parts && self.notes == other.notes && self.crop == other.crop && self.hush == other.hush
    }

    /// What is done to a recording with pictures `size` large that is `length` long, as its
    /// project keeps it.
    fn text(&self, size: [u32; 2], length: u64) -> String {
        let parts: Vec<String> = self.parts.list().iter().enumerate().map(|(i, p)| format!("[{},{},{}]", p.0, p.1, self.parts.rate(i))).collect();
        // a picture laid on the sheet has no place over a recording, and none in its project
        let notes: Vec<&crate::notes::Note> = self.notes.list().iter().filter(|n| !matches!(n.shape, Shape::Image { .. })).collect();
        let notes: Vec<String> = notes
            .iter()
            .enumerate()
            .map(|(i, n)| {
                // the halves of a mark that was cut in two say which of them came first
                let origin = notes[..i].iter().position(|o| o.origin == n.origin).unwrap_or(i);
                format!("{{\"span\":[{},{}],\"row\":{},\"origin\":{origin},\"shape\":{}}}", n.span.0, n.span.1, n.row, history::shape_text(&n.shape, &[]))
            })
            .collect();
        let crop = self.crop.map_or("null".to_string(), |c| format!("[{},{},{},{}]", c[0], c[1], c[2], c[3]));
        // for each part, whether a light is shone on the pointer and how large it is shown
        let follow: Vec<String> = (0..self.parts.list().len()).map(|i| self.parts.follow(i)).map(|f| format!("[{},{}]", f.light as u8, f.zoom)).collect();
        // where the sound is cut in pieces, which of them are muted, and whether all of it is
        let cuts: Vec<String> = self.hush.cuts().iter().map(|c| c.to_string()).collect();
        let muted: Vec<&str> = self.hush.pieces().iter().map(|p| if p.1 { "1" } else { "0" }).collect();
        // and the voice said anew over each piece: the file it is in and where it starts
        let voices: Vec<String> = (0..muted.len()).map(|i| self.hush.voice(i).map_or("null".to_string(), |d| format!("{{\"file\":{},\"at\":{}}}", history::quote(&d.name), d.at))).collect();
        let sound = format!("{{\"cuts\":[{}],\"muted\":[{}],\"off\":{},\"voices\":[{}]}}", cuts.join(","), muted.join(","), self.hush.off() as u8, voices.join(","));
        format!("{{\"size\":[{},{}],\"length\":{length},\"parts\":[{}],\"follow\":[{}],\"crop\":{crop},\"sound\":{sound},\n\"notes\":[\n{}\n]}}", size[0], size[1], parts.join(","), follow.join(","), notes.join(",\n"))
    }

    /// What a project says was done to its recording, if that is a recording with pictures
    /// `size` large that is `length` long, and if all of it can be: a file that was changed
    /// since, or a project that is damaged, gives nothing.
    fn read(j: &Json, size: [u32; 2], length: u64, least: u64) -> Option<Edit> {
        let whole = |j: Option<&Json>| match j? {
            Json::Num(n) if n.is_finite() && *n >= 0.0 && n.fract() == 0.0 => Some(*n as u64),
            _ => None,
        };
        let list = |j: Option<&Json>, n: usize| -> Option<Vec<u64>> {
            let items = j?.items();
            if items.len() == n { items.iter().map(|v| whole(Some(v))).collect() } else { None }
        };
        if list(j.get("size"), 2)? != [size[0] as u64, size[1] as u64] || whole(j.get("length"))? != length {
            return None;
        }
        let parts: Vec<(u64, u64, u32)> = j.get("parts")?.items().iter().map(|p| list(Some(p), 3).map(|p| (p[0], p[1], p[2] as u32))).collect::<Option<_>>()?;
        let notes = j.get("notes")?.items().iter().map(|n| {
            let span = list(n.get("span"), 2)?;
            let shape = history::shape_of(n.get("shape")?, &Default::default())?;
            Some(((span[0], span[1]), whole(n.get("row"))? as usize, whole(n.get("origin"))? as usize, shape))
        });
        let crop = match j.get("crop") {
            None | Some(Json::Null) => None,
            given => {
                let c = list(given, 4)?.iter().map(|v| i32::try_from(*v).ok()).collect::<Option<Vec<i32>>>()?;
                framed(Some([c[0], c[1], c[2], c[3]]), size)
            }
        };
        let mut parts = Parts::kept(length, least, &parts)?;
        // a project written before anything was made of the pointer says nothing of it
        if let Some(follow) = j.get("follow") {
            let follow = follow.items();
            if follow.len() != parts.list().len() {
                return None;
            }
            for (i, f) in follow.iter().enumerate() {
                let f = list(Some(f), 2)?;
                if f[0] > 1 || !ZOOMS.iter().any(|z| *z as u64 == f[1]) {
                    return None;
                }
                parts.set_follow(i, Follow { light: f[0] == 1, zoom: f[1] as u32 });
            }
        }
        // a project written before the sound had a lane of its own says nothing of it
        let hush = match j.get("sound") {
            None => Hush::whole(length, least),
            Some(sound) => {
                let cuts = sound.get("cuts")?.items().iter().map(|c| whole(Some(c))).collect::<Option<Vec<u64>>>()?;
                let flag = |v: Option<&Json>| match whole(v)? {
                    0 => Some(false),
                    1 => Some(true),
                    _ => None,
                };
                let muted = sound.get("muted")?.items().iter().map(|m| flag(Some(m))).collect::<Option<Vec<bool>>>()?;
                // a project written before a voice could be said anew has none; a file is
                // only ever a name in the folder of the voices
                let voices = match sound.get("voices") {
                    None => Vec::new(),
                    Some(voices) => voices
                        .items()
                        .iter()
                        .map(|v| match v {
                            Json::Null => Some(None),
                            v => {
                                let name = v.get("file")?.str().to_string();
                                Some(voice_name(&name).then(|| Dub { name, at: whole(v.get("at")).unwrap_or(0) }))
                            }
                        })
                        .collect::<Option<Vec<Option<Dub>>>>()?,
                };
                Hush::kept(length, least, &cuts, &muted, flag(sound.get("off"))?, voices)?
            }
        };
        Some(Edit { parts, notes: Notes::kept(length, least, notes.collect::<Option<_>>()?)?, crop, hush })
    }
}

/// No frame is smaller than this each way: the encoder takes none under sixteen pixels, and
/// there is nothing to see in one.
const LEAST_FRAME: u32 = 32;

/// The frame the editor shows of its sheet as a frame of the pictures of a recording that is
/// `width` by `height`: inside the picture, its edges on even pixels (the colour of a picture
/// is stored for two pixels by two), no smaller than a frame may be. None is the whole.
fn framed(frame: Option<[i32; 4]>, [width, height]: [u32; 2]) -> Option<[u32; 4]> {
    let [x, y, w, h] = frame?;
    let side = |at: i32, long: i32, whole: u32| -> (u32, u32) {
        let whole = whole & !1;
        let least = LEAST_FRAME.min(whole);
        let (from, to) = ((at.max(0) as u32 + 1) & !1, ((at + long).max(0) as u32).min(whole) & !1);
        let long = to.saturating_sub(from).max(least);
        (from.min(whole - long), long)
    };
    let ((x, w), (y, h)) = (side(x, w, width), side(y, h, height));
    ([x, y, w, h] != [0, 0, width & !1, height & !1]).then_some([x, y, w, h])
}

/// What a window that only shows what it looks like asks for by itself.
#[derive(Clone, Copy, PartialEq)]
enum Ask {
    Crop,
    Speed,
    Pointer,
    Sound,
}

/// What is chosen on the time line: a note by its number, a part or a piece of the sound
/// by its place.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Pick {
    Note(u64),
    Part(usize),
    Sound(usize),
}

/// A lane of the time line: a row of notes, the parts that are kept, or the sound.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Lane {
    Row(usize),
    Parts,
    Sound,
}

struct Showing {
    /// Another number for each recording that is shown: the editor of the picture knows by it
    /// that what it holds was drawn over another one.
    serial: u64,
    path: PathBuf,
    /// How many bytes the file had when it was opened.
    weight: u64,
    /// How large the pictures of the recording are.
    size: [u32; 2],
    /// None when the window only shows what it looks like, for the pictures of the program.
    player: Option<Player>,
    texture: Option<TextureHandle>,
    /// Which picture of the recording that is.
    shown: Option<usize>,
    /// The part of the picture that was last painted over the frame, larger than it is,
    /// and that frame: left, top, width, height in pixels of the picture.
    large: Option<([f32; 4], [f32; 4])>,
    /// Where the mouse pointer is in each picture, if the recording says so: what can be
    /// made of the pointer is made from this.
    trail: Option<Trail>,
    /// How loud the sound of the recording is along it, if it has sound.
    wave: Option<Wave>,
    /// The picture on the screen, kept (not copied: the texture is made of the same one) for
    /// the colour picker to take colours from.
    pixels: Option<std::sync::Arc<egui::ColorImage>>,
    /// What the pointer holds on the time line.
    hold: Option<Hold>,
    /// Where the pointer last sent the recording, not to send it there again.
    sent: Option<u64>,
    /// How many times longer than its place the time line is drawn (1: all of it is in
    /// sight), and how far, in points, it is moved to the left then.
    line: (f64, f64),
    /// Where the recording stood when the time line was last drawn: the line goes with it
    /// when it leaves what is in sight.
    head: u64,
    /// A key sent the recording somewhere: the time line shows where, wherever it was moved.
    show: bool,
    /// How far from its left end the bar under the time line is held, while it is.
    grip: Option<f32>,
    /// What a window without a player shows: where it stands, its length, whether it plays.
    pretend: (u64, u64, bool),
    /// The step the times of the pictures are counted in: the parts start and end on it.
    grid: u64,
    /// The parts of the recording that are kept, and the notes drawn over it.
    edit: Edit,
    steps: Steps<Edit>,
    /// The part or the note that was clicked on: the one that Delete takes out.
    picked: Option<Pick>,
    /// What the editor of the picture holds now: for each of its shapes what it stands for,
    /// and the shape as it was when it was last looked at.
    out: Vec<(Held, Shape)>,
    /// The editor holds shapes of a state that is no more (after a step back, or when a note
    /// was taken out): they are not to be put into the notes, and it is given the right ones.
    stale: bool,
    /// What there was when the editor last remembered a step, until something comes of it:
    /// that is what the step goes back to.
    begun: Option<Edit>,
    /// The note whose shape was chosen on the picture when it was last looked at.
    chosen: Option<u64>,
    /// The time line chose something a moment ago: the picture is to choose the same, as
    /// soon as it is on the screen. Counted down, so that a choice that never comes there is
    /// forgotten.
    follow: u8,
    saving: Option<Saving>,
    /// What was done to the recording when it was last handed over to be kept in the
    /// history; None while nothing was.
    stored: Option<Edit>,
    /// The frame the editor was last given to show of its sheet: another one is its own.
    framed: Option<[i32; 4]>,
    /// The editor is setting the frame: the keys and most of the buttons wait for it.
    framing: bool,
    /// The window only shows what it looks like while the frame is set, or with the list of
    /// paces open: asked for once the buttons have their places.
    ask: Option<Ask>,
    /// The window only shows what it looks like with the list of what can be made of a
    /// recording open: it is asked for once the button it hangs on has its place.
    menu: bool,
    /// The voices said anew over the recording that were read from their files, by name;
    /// None for one whose file is not there or cannot be read, which is silent.
    voices: HashMap<String, Option<Arc<Vec<f32>>>>,
    /// A voice that is being said anew over a piece of the sound.
    dubbing: Option<Dubbing>,
}

/// How long the count before a voice is said anew takes.
const COUNT: Duration = Duration::from_secs(3);

/// A voice being said anew over a piece of the sound: first a count of three while the
/// microphone is opened, then the piece plays as it was recorded, without its sound, and
/// what the microphone hears is taken, until the piece ends or the user stops.
struct Dubbing {
    /// The piece, in units of the track.
    span: Part,
    /// When the count began.
    counted: Instant,
    /// The microphone being opened, on a thread of its own: opening one can take seconds.
    opening: Option<mpsc::Receiver<Result<Mic, String>>>,
    mic: Option<Mic>,
    /// What the microphone heard since playing began.
    take: Option<crate::sound::Take>,
    /// When the take began, and when playing stood at the start of the piece by the clock
    /// of the player, once it is known.
    began: Option<(Instant, Option<Instant>)>,
}

/// A microphone that is listened to; dropping it stops the listening.
struct Mic {
    line: crate::sound::Line,
    _capture: Option<crate::system_sound::Capture>,
    /// The tone that stands for a microphone in automated checks, stopped by this.
    tone: Option<Arc<AtomicBool>>,
}

impl Drop for Mic {
    fn drop(&mut self) {
        if let Some(off) = &self.tone {
            off.store(true, Ordering::Relaxed);
        }
    }
}

impl Mic {
    /// The microphone chosen in the preferences, or the system's own; with
    /// `SKRINCHIK_FAKE_CAPTURE` a tone higher than the one a pretend recording has.
    fn open() -> Result<Mic, String> {
        if std::env::var_os("SKRINCHIK_FAKE_CAPTURE").is_some() {
            let off = Arc::new(AtomicBool::new(false));
            return Ok(Mic { line: crate::sound::tone_at(off.clone(), 660.0), _capture: None, tone: Some(off) });
        }
        use crate::system_sound::Source;
        let (capture, mut lines, failed) = crate::system_sound::open(&[Source::Microphone(crate::sound::Choice::load().device)]);
        match lines.pop() {
            Some(line) => Ok(Mic { line, _capture: Some(capture), tone: None }),
            None => Err(failed.into_iter().next().map_or_else(|| "no microphone".to_string(), |(_, why)| why)),
        }
    }
}

/// Whether a voice's file name is one this program gives: a plain name, never a way to
/// another folder.
fn voice_name(name: &str) -> bool {
    !name.is_empty() && name.len() < 100 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.') && !name.starts_with('.')
}

enum Hold {
    /// The recording follows the pointer; playing was on when it was taken hold of.
    Place { playing: bool },
    /// The start of a part or of a note (or its end) follows the pointer; all as it was
    /// before.
    Edge { what: Pick, end: bool, before: Edit },
    /// A whole note follows the pointer, which took it this far after its start.
    Whole { id: u64, grip: i64, before: Edit },
}

/// What is left of a recording, being written to a file of its own. Dropping it calls the
/// writing off.
struct Saving {
    job: Arc<Job>,
    done: mpsc::Receiver<Result<(), Failed>>,
    to: PathBuf,
    /// Held by a window that only shows what saving looks like: nothing ever comes.
    pretend: Option<mpsc::Sender<Result<(), Failed>>>,
}

impl Drop for Saving {
    fn drop(&mut self) {
        self.job.cancel.store(true, Ordering::Relaxed);
    }
}

/// What a window without a player counts the time in.
const PRETEND_SCALE: u64 = 30_000;

/// The strip at the top of the window that the recording leaves free: the window is dragged
/// by it, and its three buttons at the right stay in use.
const STRIP: f32 = 46.0;
const BUTTONS: f32 = 122.0;
/// The row of buttons at the bottom, where a picture has its own.
const ROW: f32 = 58.0;
/// The time line above it: the times, under them the rows of what is drawn over the
/// recording, under those the lane of the parts of it that are kept, and under that the
/// wave of its sound, if it has sound.
const RULER: f32 = 24.0;
const NOTES: f32 = 30.0;
const LANE: f32 = 44.0;
const HEARD: f32 = 30.0;
/// The room under it for the bar that moves a time line that is longer than its place.
const BAR: f32 = 10.0;
/// How many points a picture of the recording takes on a time line that is drawn as long
/// as it gets: every picture has a mark of its own then.
const PICTURE: f32 = 12.0;
/// For how many frames the picture goes on trying to choose what the time line chose.
const FOLLOW: u8 = 30;

/// How high one row of notes is when there are `rows` of them: with more than four they
/// are made lower, so that the picture keeps its room.
fn row_height(rows: usize) -> f32 {
    if rows <= 4 { NOTES } else { (4.0 * NOTES / rows as f32).max(16.0) }
}

/// How high the whole time line is, with the room around the lanes and between them, for
/// the wave of the sound when there is one (`heard`), and for the bar under them when the
/// line is longer than its place (`bar`).
fn band(rows: usize, bar: bool, heard: bool) -> f32 {
    8.0 + RULER + rows as f32 * row_height(rows) + 5.0 + LANE + if heard { 4.0 + HEARD } else { 0.0 } + 10.0 + if bar { BAR } else { 0.0 }
}

/// Where the times of a recording are on its time line: the line takes `wide` points from
/// `left` on, the recording is `length` long, and the line is drawn `zoom` times longer
/// than its place, moved `from` points to the left.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Span {
    left: f32,
    wide: f32,
    length: u64,
    zoom: f64,
    from: f64,
}

impl Span {
    /// The line with what was last set for it, as far as that can be: no shorter than its
    /// place, no longer than `most` times it, and not moved past its ends.
    fn new(left: f32, wide: f32, length: u64, (zoom, from): (f64, f64), most: f64) -> Span {
        Span { left, wide, length, zoom: zoom.clamp(1.0, most.max(1.0)), from }.kept()
    }

    /// How long the whole line is, in points.
    fn all(&self) -> f64 {
        self.wide as f64 * self.zoom
    }

    /// How far it can be moved to the left.
    fn room(&self) -> f64 {
        (self.all() - self.wide as f64).max(0.0)
    }

    fn kept(mut self) -> Span {
        self.from = if self.from.is_finite() { self.from.clamp(0.0, self.room()) } else { 0.0 };
        self
    }

    /// Where a time is on the screen, which may be to the left or the right of the place of
    /// the line.
    fn x_of(&self, units: u64) -> f32 {
        let along = units.min(self.length) as f64 / self.length.max(1) as f64 * self.all();
        self.left + (along - self.from) as f32
    }

    /// The time at a place on the screen: that of an end of the recording beyond it.
    fn time_of(&self, x: f32) -> u64 {
        let along = ((x - self.left) as f64 + self.from) / self.all().max(1.0);
        (along.clamp(0.0, 1.0) * self.length as f64).round() as u64
    }

    /// Whether a time is in the part of the line that is in sight.
    fn sees(&self, units: u64) -> bool {
        let x = self.x_of(units);
        x >= self.left - 1.0 && x <= self.left + self.wide + 1.0
    }

    /// The line `by` times longer (or shorter), as far as `most` times its place, with the
    /// time that is at `x` on the screen staying there.
    fn longer(self, by: f64, x: f32, most: f64) -> Span {
        let x = (x - self.left).clamp(0.0, self.wide) as f64;
        let zoom = (self.zoom * by).clamp(1.0, most.max(1.0));
        Span { zoom, from: (x + self.from) * zoom / self.zoom - x, ..self }.kept()
    }

    /// The line moved so that a time is in sight: a little way in from the end it had left;
    /// near the left end of what is in sight when it went out at the right while the
    /// recording plays (`paging`), so that it has the whole place to go through again.
    fn showing(self, units: u64, paging: bool) -> Span {
        let (along, wide) = ((self.x_of(units) - self.left) as f64 + self.from, self.wide as f64);
        let edge = (wide * 0.08).min(24.0);
        let from = if along < self.from {
            along - edge
        } else if along > self.from + wide {
            if paging { along - edge } else { along - wide + edge }
        } else {
            self.from
        };
        Span { from, ..self }.kept()
    }

    /// How many times longer than its place a line `wide` points long gets: until each
    /// picture (a `grid` of the `length`) has room of its own.
    fn most(wide: f32, length: u64, grid: u64) -> f64 {
        (PICTURE as f64 * length as f64 / grid.max(1) as f64 / wide.max(1.0) as f64).max(1.0)
    }
}

/// What is drawn over a recording that is `size` large, made ready to be laid on its
/// pictures: the shapes as a picture of the recording's size, clear where nothing is drawn,
/// and the censor blocks among them, which hide the picture under them first. A censor block
/// hides what was drawn before it too, as on a screenshot.
fn note_layer(shapes: &[Shape], [w, h]: [u32; 2]) -> Option<Layer> {
    let drawn = crate::render::annotate(shapes, [0, 0, w as i32, h as i32], Color32::TRANSPARENT);
    let veils = shapes.iter().filter_map(|s| Veil::of(s, [w as usize, h as usize])).collect();
    Layer::with_veils(Layer::new(drawn.data(), drawn.width() as usize, drawn.height() as usize), veils)
}

/// The sign of the tool a shape is drawn with, for its strip on the time line.
fn glyph_of(shape: &Shape) -> &'static str {
    match shape {
        Shape::Pen { .. } => ic::PENCIL_SIMPLE,
        Shape::Highlight { .. } => ic::HIGHLIGHTER,
        Shape::Line { .. } => ic::LINE_SEGMENT,
        Shape::Arrow { .. } => ic::ARROW_UP_RIGHT,
        Shape::Rect { .. } => ic::SQUARE,
        Shape::Oval { .. } => ic::CIRCLE,
        Shape::Text { .. } => ic::TEXT_AA,
        Shape::Number { .. } => ic::NUMBER_CIRCLE_ONE,
        Shape::Censor { .. } => ic::CHECKERBOARD,
        _ => ic::IMAGE,
    }
}
/// How long a note is when it is begun, in seconds: its end is then dragged to where it is
/// to go.
const NOTE_SECONDS: u64 = 3;
/// How near to an end of a part the pointer takes hold of that end.
const NEAR: f32 = 7.0;
/// The colour of the parts that are kept.
const KEPT: Color32 = Color32::from_rgb(0x2f, 0xb8, 0x76);
const KEPT_PICKED: Color32 = Color32::from_rgb(0x45, 0xd0, 0x8c);
/// The colour of the notes.
const NOTE: Color32 = Color32::from_rgb(0x3a, 0x86, 0xe0);
const NOTE_PICKED: Color32 = Color32::from_rgb(0x5a, 0xa2, 0xf2);
/// The wave of the sound where it is heard in what is saved.
const SOUND: Color32 = Color32::from_rgb(0xa0, 0x84, 0xf0);
/// The ground of a piece of the sound that is muted.
const MUTED: Color32 = Color32::from_rgb(0x2c, 0x24, 0x2a);
/// The wave of a voice said anew, and the ground of its piece.
const VOICE: Color32 = Color32::from_rgb(0xf0, 0xb4, 0x5a);
const VOICED: Color32 = Color32::from_rgb(0x33, 0x2a, 0x1a);
/// The ground of the piece a voice is being said over now.
const TAKING: Color32 = Color32::from_rgb(0x3a, 0x1c, 0x1c);

/// How loud a voice is at its loudest from sample `from` to `to`, as high as its bar on the
/// time line is: none where it says nothing.
fn voice_height(pcm: &[f32], from: u64, to: u64) -> Option<f32> {
    let channels = crate::sound::CHANNELS as u64;
    let said = pcm.get((from * channels) as usize..((to.max(from + 1) * channels) as usize).min(pcm.len()))?;
    // every fourth sample is enough to see how loud it is
    let loudest = said.iter().step_by(4).fold(0.0f32, |m, s| m.max(s.abs()));
    Some(crate::sound::height(loudest))
}

/// `0:03.2`, or `1:02:03.2` from an hour on: a time to the tenth of a second.
/// A pace in words: `2×`, `0.5×`.
pub fn times(rate: u32) -> String {
    if rate % 100 == 0 { format!("{}×", rate / 100) } else { format!("{}×", (rate as f32 / 100.0).to_string().trim_end_matches('0')) }
}

fn tenths(units: u64, scale: u64) -> String {
    let t = units * 10 / scale.max(1);
    let (s, t) = (t / 10, t % 10);
    if s >= 3600 { format!("{}:{:02}:{:02}.{t}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}.{t}", s / 60, s % 60) }
}

/// How far apart, in seconds, the times written along a time line are, when a second takes
/// `wide` points: the smallest round step that leaves room for the words.
fn step_for(wide: f32) -> f64 {
    const STEPS: [f64; 14] = [0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0];
    STEPS.into_iter().find(|s| *s as f32 * wide >= 64.0).unwrap_or(3600.0)
}

/// A file named `name` of the kind `kind` in `dir` that is not there yet.
fn free_file(dir: &Path, name: &str, kind: &str) -> PathBuf {
    let mut path = dir.join(format!("{name}.{kind}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{name} ({n}).{kind}"));
        n += 1;
    }
    path
}

/// The first picture of the recording in the file `path`, for its small picture in the
/// history; None if it cannot be had (no codec, no recording of this program).
pub fn first_picture(path: &Path) -> Option<image::RgbaImage> {
    crate::export::picture(path, 0, None, None, &[]).ok()
}

/// The path with `.mp4` (or whatever `kind` is) after its name, whatever the name ends in.
fn with_kind(path: PathBuf, kind: &str) -> PathBuf {
    let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(format!(".{kind}"));
    path.with_file_name(name)
}

/// A number of its own for each recording that is shown.
fn serial() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The window follows the pointer that drags this, and a double click makes it as large as
/// the screen, or as it was.
fn drag_window(ctx: &egui::Context, resp: &egui::Response) {
    if resp.drag_started() {
        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if resp.double_clicked() {
        let maxed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maxed));
    }
}

pub enum Event {
    Toast(String),
    /// The recording cannot be opened before the codec is downloaded.
    NeedsCodec,
    /// The list of what can be made of the recording is asked for: its bottom right corner
    /// belongs here.
    ExportMenu,
    /// The list of the paces a part can be played at is asked for: its bottom left corner
    /// belongs here.
    SpeedMenu(Pos2),
    /// The list of what can be made of the mouse pointer in a part is asked for: its bottom
    /// left corner belongs here.
    PointerMenu(Pos2),
    /// The list of what can be done to the sound is asked for: its bottom left corner
    /// belongs here.
    SoundMenu(Pos2),
    /// The frame of the pictures is to be set, or, while it is being set, left as it was.
    Crop,
    /// What is left of the recording is to be written to a file, as a recording or as the
    /// GIF or the smaller copy that `export` names: where to is asked, with this name and
    /// this folder offered, and `save_to` is told the answer.
    SaveAs { name: String, dir: Option<PathBuf>, export: Option<Export> },
    /// A picture of the recording for the editor, with a name for it and where it is from.
    Picture { image: image::RgbaImage, name: String, from: String },
}

impl Showing {
    fn new(path: PathBuf, player: Option<Player>, size: [u32; 2], pretend: (u64, u64, bool), grid: u64, scale: u64) -> Showing {
        let length = player.as_ref().map_or(pretend.1, |p| p.whole());
        // no part and no note is shorter than a tenth of a second, or than one picture
        let least = (scale / 10).max(grid);
        let edit = Edit { parts: Parts::whole(length, least), notes: Notes::new(length, least), crop: None, hush: Hush::whole(length, least) };
        let trail = player.as_ref().and_then(|p| p.trail());
        let wave = player.as_ref().and_then(|p| p.wave());
        let weight = player.as_ref().and_then(|_| std::fs::metadata(&path).ok()).map_or(0, |m| m.len());
        Showing { serial: serial(), path, weight, size, player, texture: None, shown: None, large: None, trail, wave, pixels: None, hold: None, sent: None, line: (1.0, 0.0), head: 0, show: false, grip: None, pretend, grid, edit, steps: Steps::default(), picked: None, out: Vec::new(), stale: true, begun: None, chosen: None, follow: 0, saving: None, stored: None, menu: false, framed: None, framing: false, ask: None, voices: HashMap::new(), dubbing: None }
    }

    /// Where the recording stands, how long it is, whether it plays, and how many units of
    /// its track a second has.
    fn times(&self) -> (u64, u64, bool, u64) {
        match &self.player {
            Some(p) => (p.place(), p.whole(), p.playing(), p.scale()),
            None => (self.pretend.0, self.pretend.1, self.pretend.2, PRETEND_SCALE),
        }
    }

    /// The time of the picture on the screen, for the note that is shown with it: at the
    /// very end of the recording its last picture is still there.
    fn seen(&self) -> u64 {
        let (at, length, ..) = self.times();
        at.min(length.saturating_sub(1))
    }

    /// A part or a note starts and ends where a picture may come, so that none is left for
    /// a sliver of its time.
    fn snap(&self, units: u64) -> u64 {
        let (grid, length) = (self.grid.max(1), self.times().1);
        ((units + grid / 2) / grid * grid).min(length)
    }

    /// One step back from the last change to the parts and the notes, or (`again`) the step
    /// that was gone back from last made again. The editor of the picture is given the shapes
    /// of the note as it is then.
    fn step(&mut self, again: bool) -> bool {
        let now = self.edit.clone();
        let Some(edit) = (if again { self.steps.redo(now) } else { self.steps.undo(now) }) else { return false };
        (self.edit, self.picked, self.stale, self.begun) = (edit, None, true, None);
        true
    }

    /// In how many rows the strips of the notes are shown: one also while there is no note.
    fn rows(&self) -> usize {
        self.edit.notes.rows().max(1)
    }

    /// Chooses a part or a note on the time line, or none. The picture is to choose the
    /// same: the shape of the note, or nothing.
    fn pick(&mut self, what: Option<Pick>) {
        if self.picked != what {
            (self.picked, self.follow) = (what, FOLLOW);
        }
    }

    /// The editor of the picture holds what it is to hold with the picture on the screen.
    fn in_step(&self) -> bool {
        let wanted = self.edit.notes.wanted(self.seen());
        !self.stale && wanted.iter().eq(self.out.iter().map(|held| &held.0).filter(|held| **held != Held::Begun))
    }

    /// What the time line chose can be chosen on the picture now, and is not yet.
    fn to_follow(&self) -> bool {
        self.follow > 0
            && match self.picked {
                Some(Pick::Note(id)) => self.chosen != Some(id) && self.out.iter().any(|held| held.0 == Held::Note(id)),
                _ => self.chosen.is_some(),
            }
    }

    /// Something is cut off or out, played at another pace, drawn over the recording or left
    /// out of its pictures.
    #[cfg(test)]
    fn changed(&self) -> bool {
        self.edit.parts.cuts() || !self.edit.parts.pace().is_empty() || !self.edit.notes.is_empty() || self.edit.crop.is_some() || !self.followed().is_empty() || self.edit.hush.hushes()
    }

    /// The parts in which something is made of the mouse pointer; none in a recording that
    /// does not say where its pointer is.
    fn followed(&self) -> Vec<Followed> {
        if self.trail.is_some() { self.edit.parts.followed() } else { Vec::new() }
    }

    /// The part whose pace the button shows and sets: the one that is chosen, or else the
    /// one the recording stands in.
    fn paced_part(&self) -> Option<usize> {
        match self.picked {
            Some(Pick::Part(i)) => Some(i),
            _ => self.edit.parts.at(self.seen()),
        }
    }

    /// The piece of the sound that the button of the sound mutes: the one that is chosen, or
    /// else the one the recording stands in. None in a recording without sound.
    fn heard_piece(&self) -> Option<usize> {
        self.wave.as_ref()?;
        match self.picked {
            Some(Pick::Sound(i)) => Some(i),
            _ => self.edit.hush.at(self.seen()),
        }
    }

    /// Does something to the sound, as one step that can be gone back on, if it changes it.
    fn hush(&mut self, change: impl FnOnce(&mut Hush) -> bool) {
        if self.saving.is_some() || self.wave.is_none() {
            return;
        }
        let before = self.edit.clone();
        if change(&mut self.edit.hush) {
            self.steps.remember(before);
            self.begun = None;
        }
    }

    /// Goes on with the voice being said anew: the count, the microphone, playing and
    /// taking what is heard, until the piece is over or the user stops (`stop`) or gives
    /// it up (`give_up`). What was said is written to a file in `dir` and laid over the
    /// piece, as one step that can be gone back on.
    fn go_on_dubbing(&mut self, ctx: &egui::Context, dir: Option<&Path>, stop: bool, give_up: bool) -> Option<Event> {
        let (player, d) = (self.player.as_ref()?, self.dubbing.as_mut()?);
        let span = d.span;
        if give_up {
            self.dubbing = None;
            player.pause();
            player.go_to(span.0);
            return None;
        }
        if let Some(opening) = &d.opening {
            match opening.try_recv() {
                Ok(Ok(mic)) => (d.mic, d.opening) = (Some(mic), None),
                Ok(Err(why)) => {
                    self.dubbing = None;
                    return Some(Event::Toast(trf("Couldn't listen to the microphone: {}", &[&why])));
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.dubbing = None;
                    return Some(Event::Toast(trf("Couldn't listen to the microphone: {}", &[&"?"])));
                }
            }
        }
        ctx.request_repaint_after(Duration::from_millis(30));
        let Some(take) = &mut d.take else {
            // after the count, once the microphone listens: the piece plays as it was
            // recorded, all of it at its own pace, so that what is said lies under the
            // pictures it is said over
            if d.counted.elapsed() >= COUNT && let Some(mic) = &d.mic {
                player.keep(&[span], &[]);
                let now = Instant::now();
                player.play();
                (d.take, d.began) = (Some(crate::sound::Take::new(mic.line.clone(), now)), Some((now, None)));
            }
            return None;
        };
        let scale = player.scale();
        // the moment playing stood at the start of the piece, by the player's own clock
        if let Some((_, anchor @ None)) = &mut d.began
            && let Some((since, from)) = player.clock()
        {
            *anchor = Some(since.checked_sub(Duration::from_secs_f64(from.saturating_sub(span.0) as f64 / scale as f64)).unwrap_or(since));
        }
        let now = Instant::now();
        let over = !player.playing() || player.place() >= span.1;
        if !(stop || over) {
            take.run(now.checked_sub(crate::sound::BEHIND).unwrap_or(now));
            return None;
        }
        take.run(now);
        let Some(Dubbing { take: Some(take), began: Some((began, anchor)), .. }) = self.dubbing.take() else { return None };
        player.pause();
        player.go_to(span.0);
        // the voice from the moment the piece began to play, as long as the piece at most
        let rate = crate::sound::RATE;
        let (channels, anchor) = (crate::sound::CHANNELS, anchor.unwrap_or(began));
        let late = (anchor.saturating_duration_since(began).as_secs_f64() * rate as f64) as usize;
        let early = (began.saturating_duration_since(anchor).as_secs_f64() * rate as f64) as usize;
        let mut pcm = vec![0.0f32; early * channels];
        pcm.extend(take.pcm.get(late * channels..).unwrap_or(&[]));
        let long = ((span.1 - span.0) as u128 * rate as u128 / scale as u128) as usize;
        pcm.truncate(long * channels);
        if pcm.is_empty() {
            return None;
        }
        let name = format!("voice-{}-{}.skrv", history::now(), serial());
        let Some(dir) = dir else { return Some(Event::Toast(trf("Couldn't keep the voice: {}", &[&"no folder for data"]))) };
        if let Err(why) = crate::sound::write_voice(&dir.join(&name), &pcm) {
            return Some(Event::Toast(trf("Couldn't keep the voice: {}", &[&why])));
        }
        self.voices.insert(name.clone(), Some(Arc::new(pcm)));
        // the piece may have been changed meanwhile only by a step back: it is looked for anew
        if let Some(i) = self.edit.hush.at(span.0).filter(|i| self.edit.hush.pieces()[*i].0.0 == span.0) {
            self.hush(|h| h.set_voice(i, Some(Dub { name, at: span.0 })));
        }
        None
    }

    /// `project.json` of the recording as it is now.
    fn manifest(&self) -> String {
        let name = self.path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        history::reel_manifest(&name, &self.path, &self.edit.text(self.size, self.times().1))
    }

    /// How the pictures and their times are changed on the way to a file: the frame, the
    /// pace of the parts, and `size` if they are made smaller.
    fn change(&self, size: Option<[usize; 2]>) -> Change {
        let crop = self.edit.crop.map(|c| c.map(|v| v as usize));
        Change { crop, size, pace: self.edit.parts.pace(), follow: self.followed(), quiet: self.edit.hush.quiet(), voices: self.dubbed(), silent: self.edit.hush.off() }
    }

    /// The voices said anew over the recording that are heard, with their sound, as far as
    /// their files were read (`read_voices`).
    fn dubbed(&self) -> Vec<Dubbed> {
        let voices = self.edit.hush.voiced().into_iter();
        voices.filter_map(|(span, dub)| Some(Dubbed { span, at: dub.at, pcm: self.voices.get(&dub.name)?.clone()? })).collect()
    }

    /// Reads the files of the voices said anew that are not read yet, from `dir`.
    fn read_voices(&mut self, dir: Option<&Path>) {
        for i in 0..self.edit.hush.pieces().len() {
            let Some(name) = self.edit.hush.voice(i).map(|d| d.name.clone()) else { continue };
            if let std::collections::hash_map::Entry::Vacant(entry) = self.voices.entry(name) {
                let pcm = dir.and_then(|dir| crate::sound::read_voice(&dir.join(entry.key()))).map(Arc::new);
                entry.insert(pcm);
            }
        }
    }
}

impl State {
    /// A recording is on the screen.
    pub fn open(&self) -> bool {
        self.showing.is_some()
    }

    /// How much of the bottom of the window the time line and the buttons of a recording
    /// take: what is said to the user is shown above them.
    pub fn bottom(&self) -> f32 {
        self.showing.as_ref().map_or(0.0, |s| ROW + band(s.rows(), s.line.0 > 1.0, s.wave.is_some()))
    }

    /// How much of the top of the window the name of a recording takes.
    pub fn top(&self) -> f32 {
        if self.open() { STRIP } else { 0.0 }
    }

    /// The first picture of a recording that was opened has not come yet, or what is left of
    /// it is being written.
    pub fn busy(&self) -> bool {
        self.showing.as_ref().is_some_and(|s| (s.player.is_some() && s.texture.is_none()) || s.saving.as_ref().is_some_and(|v| v.pretend.is_none()) || (s.dubbing.is_some() && s.player.is_some()))
    }

    /// Nothing is to be drawn over the recording now: it is being written, or a voice is
    /// said anew over it.
    pub fn locked(&self) -> bool {
        self.showing.as_ref().is_some_and(|s| s.saving.is_some() || s.dubbing.is_some())
    }

    /// Which recording is on the screen: another number for each one that is shown.
    pub fn serial(&self) -> u64 {
        self.showing.as_ref().map_or(0, |s| s.serial)
    }

    /// How large the pictures of the recording are: the size of the sheet to draw on.
    pub fn size(&self) -> Option<[u32; 2]> {
        self.showing.as_ref().map(|s| s.size)
    }

    /// What the panel says of the file of the recording: where it lies, how long it is, in
    /// words, and how many bytes it has (none for one that is only shown as it looks).
    pub fn about(&self) -> Option<(&Path, String, u64)> {
        let sh = self.showing.as_ref()?;
        let (_, length, _, scale) = sh.times();
        Some((sh.path.as_path(), tenths(length, scale), sh.weight))
    }

    /// The notes on the screen are not the ones whose shapes the editor holds, or it is to
    /// choose another of them: what it has begun is to be finished first.
    pub fn leaving(&self) -> bool {
        self.showing.as_ref().is_some_and(|s| !s.in_step() || s.to_follow())
    }

    /// Stops the recording where it is: something is being drawn on its picture.
    pub fn pause(&self) {
        if let Some(p) = self.showing.as_ref().and_then(|s| s.player.as_ref()) {
            p.pause();
        }
    }

    /// Brings the editor of the picture and the notes together, once a frame. `shapes` is
    /// what the editor holds, `selected` which of them is chosen, `changed` whether they
    /// changed since the last time, and `steps` what it held before each change it
    /// remembered since then. What is drawn begins a note where the recording stands, and
    /// what is done to a shape is done to its note. Says whether the editor was given other
    /// shapes: those of the notes that are on the screen now.
    pub fn exchange(&mut self, steps: Vec<Vec<Shape>>, shapes: &mut Vec<Shape>, selected: &mut Option<usize>, changed: bool) -> bool {
        let Some(sh) = self.showing.as_mut() else { return false };
        let (seen, scale) = (sh.seen(), sh.times().3);
        // a note begins on the picture that is on the screen
        let at = sh.snap(seen).min(seen);
        if !sh.stale {
            let remembered = steps.len();
            let mut states: Vec<&[Shape]> = steps.iter().map(|s| s.as_slice()).collect();
            if changed || remembered > 0 {
                states.push(shapes.as_slice());
            }
            for (n, state) in states.into_iter().enumerate() {
                let before = sh.edit.clone();
                let took = sh.edit.notes.take(&mut sh.out, state, at, NOTE_SECONDS * scale, scale);
                if took.changed || took.other {
                    // one step back from here is where the editor last remembered one; a
                    // note that comes or goes is a step of its own in any case
                    match sh.begun.take() {
                        Some(begun) => sh.steps.remember(begun),
                        None if took.other => sh.steps.remember(before),
                        None => {}
                    }
                }
                if n < remembered {
                    sh.begun = Some(sh.edit.clone());
                }
            }
        }
        if let Some(Pick::Note(id)) = sh.picked {
            if sh.edit.notes.get(id).is_none() {
                sh.picked = None;
            }
        }
        // the shape that is chosen on the picture has its strip chosen on the time line
        let note_of = |out: &[(Held, Shape)], i: Option<usize>| match i.and_then(|i| out.get(i)) {
            Some((Held::Note(id), _)) => Some(*id),
            _ => None,
        };
        let mut chosen = if sh.stale { sh.chosen } else { note_of(&sh.out, *selected) };
        let _ = &mut chosen;
        if chosen != sh.chosen {
            match chosen {
                Some(id) => sh.picked = Some(Pick::Note(id)),
                None if sh.picked == sh.chosen.map(Pick::Note) => sh.picked = None,
                None => {}
            }
            sh.follow = 0;
        }
        let mut given = false;
        if !sh.in_step() {
            let wanted = sh.edit.notes.wanted(seen);
            *shapes = sh.edit.notes.shapes(&wanted);
            sh.out = wanted.into_iter().zip(shapes.iter().cloned()).collect();
            (sh.stale, sh.begun, given) = (false, None, true);
            // what was chosen stays chosen while it is on the screen
            *selected = chosen.and_then(|id| sh.out.iter().position(|held| held.0 == Held::Note(id)));
            chosen = note_of(&sh.out, *selected);
        }
        // and what is chosen on the time line is chosen on the picture
        sh.chosen = chosen;
        if sh.to_follow() {
            *selected = match sh.picked {
                Some(Pick::Note(id)) => sh.out.iter().position(|held| held.0 == Held::Note(id)),
                _ => None,
            };
            (sh.chosen, sh.follow) = (note_of(&sh.out, *selected), 0);
        }
        sh.follow = sh.follow.saturating_sub(1);
        given
    }

    /// Brings the frame the editor shows of its sheet and the frame that is kept of the
    /// pictures together, once a frame. A frame other than the one the editor was given is
    /// the user's: it is kept, on even pixels and inside the picture, and is a step that can
    /// be gone back on. Says whether the editor was given another frame than it had.
    pub fn crop(&mut self, frame: &mut Option<[i32; 4]>) -> bool {
        let Some(sh) = self.showing.as_mut() else { return false };
        if *frame != sh.framed {
            let theirs = framed(*frame, sh.size);
            if theirs != sh.edit.crop {
                sh.steps.remember(sh.edit.clone());
                (sh.edit.crop, sh.begun) = (theirs, None);
            }
        }
        let ours = sh.edit.crop.map(|c| c.map(|v| v as i32));
        let given = *frame != ours;
        (*frame, sh.framed) = (ours, ours);
        given
    }

    /// Save in the panel beside the recording: asks where what is left of it is to go. A
    /// recording nothing was done to is saved as it is.
    pub fn ask_save(&mut self) -> Option<Event> {
        let sh = self.showing.as_mut()?;
        (sh.player.is_some() && sh.saving.is_none() && !sh.framing).then(|| Self::ask(sh, None))
    }

    /// Gives up what is being written of the recording, or the voice being said anew.
    pub fn cancel_saving(&mut self) {
        if let Some(sh) = self.showing.as_mut() {
            sh.saving = None;
            if let (Some(d), Some(player)) = (sh.dubbing.take(), &sh.player) {
                player.pause();
                player.go_to(d.span.0);
            }
        }
    }

    /// Says whether a window of the program is over the recording: the keys are that
    /// window's then, and none of them does anything to the recording.
    pub fn under(&mut self, on: bool) {
        self.under = on;
    }

    /// Says whether the editor is setting the frame: the keys are its own then.
    pub fn framing(&mut self, on: bool) {
        if let Some(sh) = self.showing.as_mut() {
            sh.framing = on;
        }
    }

    /// How fast the part that is chosen, or else the one the recording stands in, is played.
    pub fn speed(&self) -> Option<u32> {
        let sh = self.showing.as_ref()?;
        sh.paced_part().map(|i| sh.edit.parts.rate(i))
    }

    /// The paces a part can be given.
    pub fn speeds(&self) -> &'static [u32] {
        &RATES
    }

    /// Gives that part another pace.
    pub fn set_speed(&mut self, rate: u32) {
        let Some(sh) = self.showing.as_mut() else { return };
        if sh.saving.is_some() {
            return;
        }
        let Some(i) = sh.paced_part() else { return };
        let before = sh.edit.clone();
        if sh.edit.parts.set_rate(i, rate) {
            sh.steps.remember(before);
            sh.begun = None;
        }
    }

    /// What is made of the pointer in the part that is chosen, or else in the one the
    /// recording stands in: whether a light is shone on it, and how many times larger (in
    /// hundredths) the picture is shown around it. None where nothing can be made of it:
    /// the recording does not say where its pointer is.
    pub fn pointer(&self) -> Option<(bool, u32)> {
        let sh = self.showing.as_ref()?;
        sh.trail.as_ref()?;
        sh.paced_part().map(|i| sh.edit.parts.follow(i)).map(|f| (f.light, f.zoom))
    }

    /// How many times larger a part can be shown around the pointer.
    pub fn zooms(&self) -> &'static [u32] {
        &ZOOMS
    }

    /// Makes that of the pointer in that part.
    pub fn set_pointer(&mut self, light: bool, zoom: u32) {
        let Some(sh) = self.showing.as_mut() else { return };
        if sh.saving.is_some() || sh.trail.is_none() {
            return;
        }
        let Some(i) = sh.paced_part() else { return };
        let before = sh.edit.clone();
        if sh.edit.parts.set_follow(i, Follow { light, zoom }) {
            sh.steps.remember(before);
            sh.begun = None;
        }
    }

    /// Whether the piece of the sound that is chosen, or else the one the recording stands
    /// in, is muted, and whether the whole sound is off. None in a recording without sound.
    pub fn sound(&self) -> Option<(bool, bool)> {
        let sh = self.showing.as_ref()?;
        sh.heard_piece().map(|i| (sh.edit.hush.muted(i), sh.edit.hush.off()))
    }

    /// Mutes that piece, or lets it be heard again.
    pub fn set_muted(&mut self, muted: bool) {
        let Some(sh) = self.showing.as_mut() else { return };
        let Some(i) = sh.heard_piece() else { return };
        sh.hush(|h| h.set_muted(i, muted));
    }

    /// Cuts the sound in two where the recording stands, apart from the parts of the
    /// pictures: the half from there on is chosen.
    pub fn split_sound(&mut self) {
        let Some(sh) = self.showing.as_mut() else { return };
        let at = sh.snap(sh.times().0);
        sh.hush(|h| h.split(at));
        if sh.edit.hush.cuts().contains(&at) {
            let i = sh.edit.hush.at(at);
            sh.pick(i.map(Pick::Sound));
        }
    }

    /// Says the folder of the recording's project in the history, where the voices said
    /// anew over it are kept.
    pub fn set_home(&mut self, dir: Option<PathBuf>) {
        self.home = dir;
    }

    /// Where the voices said anew over the recording are kept.
    fn voices_dir(&self) -> Option<PathBuf> {
        self.home.clone().or_else(|| crate::models::data_dir().map(|d| d.join("voices")))
    }

    /// Whether a voice can be said anew over the piece of the sound that is chosen, or else
    /// the one the recording stands in, and whether one is being said now.
    pub fn dubbing(&self) -> Option<(bool, bool)> {
        let sh = self.showing.as_ref()?;
        let can = sh.player.is_some() && sh.heard_piece().is_some() && sh.saving.is_none() && !sh.framing && !sh.edit.hush.off();
        Some((can, sh.dubbing.is_some()))
    }

    /// Whether that piece has a voice said anew.
    pub fn voiced(&self) -> bool {
        self.showing.as_ref().is_some_and(|sh| sh.heard_piece().is_some_and(|i| sh.edit.hush.voice(i).is_some()))
    }

    /// Begins to say a voice anew over that piece: a count of three, then the piece plays
    /// without its sound while the microphone is listened to.
    pub fn dub(&mut self) -> Option<Event> {
        let sh = self.showing.as_mut()?;
        Self::begin_dub(sh)
    }

    fn begin_dub(sh: &mut Showing) -> Option<Event> {
        if sh.saving.is_some() || sh.dubbing.is_some() || sh.framing {
            return None;
        }
        let i = sh.heard_piece()?;
        if sh.edit.hush.off() {
            return Some(Event::Toast(tr("Turn the sound of the recording on first").into()));
        }
        let player = sh.player.as_ref()?;
        let span = sh.edit.hush.pieces()[i].0;
        player.pause();
        player.go_to(span.0);
        let (tx, opening) = mpsc::channel();
        if let Err(e) = std::thread::Builder::new().name("microphone".into()).spawn(move || {
            let _ = tx.send(Mic::open());
        }) {
            return Some(Event::Toast(trf("Couldn't listen to the microphone: {}", &[&e])));
        }
        sh.dubbing = Some(Dubbing { span, counted: Instant::now(), opening: Some(opening), mic: None, take: None, began: None });
        sh.pick(Some(Pick::Sound(i)));
        None
    }

    /// Takes the voice said anew away from that piece: its own sound is heard there again.
    pub fn undub(&mut self) {
        let Some(sh) = self.showing.as_mut() else { return };
        let Some(i) = sh.heard_piece() else { return };
        sh.hush(|h| h.set_voice(i, None));
    }

    /// Turns the sound of the whole recording off, or on again.
    pub fn set_sound_off(&mut self, off: bool) {
        if let Some(sh) = self.showing.as_mut() {
            sh.hush(|h| h.set_off(off));
        }
    }

    /// Paints the picture of the recording into `rect`, under what is drawn over it: the
    /// whole picture, and over the frame that is kept of it what is shown there when the
    /// picture is shown larger around the pointer.
    pub fn picture(&mut self, painter: &egui::Painter, rect: Rect, ppp: f32) {
        let Some(sh) = self.showing.as_mut() else { return };
        let (size, followed) = (sh.size.map(|v| v as usize), sh.followed());
        let frame = sh.edit.crop.map(|c| c.map(|v| v as usize));
        let mut view = crate::follow::View::default();
        if let Some(trail) = sh.trail.as_ref().filter(|_| !followed.is_empty()) {
            let scene = Scene::new(trail, &followed, frame, size, sh.times().3);
            view = scene.view(sh.seen());
            // the light falls on the pointer of the picture that is on the screen
            if let Some(at) = view.light.and(sh.shown).and_then(|i| trail.time_of(i)).and_then(|t| trail.at(t)) {
                view.light = Some(at);
            }
        }
        // while the frame is being set the whole picture is to be seen as it is
        if sh.framing {
            view.camera = None;
        }
        let [left, top, wide, high] = frame.unwrap_or([0, 0, size[0], size[1]]).map(|v| v as f32);
        sh.large = view.camera.map(|c| (c, [left, top, wide, high]));
        // shown larger, it is painted from as many more pixels
        let by = view.camera.map_or(1.0, |c| wide / c[2].max(1.0));
        if let Some(p) = &sh.player {
            p.set_view((rect.width() * ppp * by).round() as usize, (rect.height() * ppp * by).round() as usize);
        }
        let Some(t) = &sh.texture else { return };
        let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(t.id(), rect, all, Color32::WHITE);
        // a pixel of the picture on the screen, and a place in the picture there
        let per = rect.width() / size[0].max(1) as f32;
        let place = |x: f32, y: f32| pos2(rect.left() + x * per, rect.top() + y * rect.height() / size[1].max(1) as f32);
        let (colour, radius) = (Color32::from_rgba_unmultiplied(LIGHT[0], LIGHT[1], LIGHT[2], LIGHT[3]), light_radius(size) * per);
        match view.camera {
            None => {
                if let Some([x, y]) = view.light {
                    painter.circle_filled(place(x, y), radius, colour);
                }
            }
            Some([x, y, w, h]) => {
                let kept = Rect::from_min_max(place(left, top), place(left + wide, top + high));
                let painter = painter.with_clip_rect(painter.clip_rect().intersect(kept));
                let part = Rect::from_min_max(pos2(x / size[0] as f32, y / size[1] as f32), pos2((x + w) / size[0] as f32, (y + h) / size[1] as f32));
                painter.image(t.id(), kept, part, Color32::WHITE);
                if let Some([lx, ly]) = view.light {
                    painter.circle_filled(pos2(kept.left() + (lx - x) * by * per, kept.top() + (ly - y) * kept.height() / h.max(1.0)), radius * by, colour);
                }
            }
        }
    }

    /// Paints the censor blocks among `shapes` over the picture of the recording on the
    /// screen: each square of one colour, the mean of the picture under it. `to_screen` is
    /// where a place of the picture is on the screen, as the editor shows it (larger with
    /// the picture, where that is shown larger around the pointer).
    pub fn veils(&self, painter: &egui::Painter, shapes: &[Shape], to_screen: &dyn Fn([f32; 2]) -> Pos2) {
        let Some(sh) = self.showing.as_ref() else { return };
        let Some(image) = sh.pixels.as_ref() else { return };
        let ([iw, ih], size) = (image.size(), sh.size.map(|v| v.max(1) as usize));
        // the picture on the screen may be made smaller or larger than the recording
        let per = [iw as f32 / size[0] as f32, ih as f32 / size[1] as f32];
        let mut mesh = egui::Mesh::default();
        for veil in shapes.iter().filter_map(|s| Veil::of(s, size)) {
            let ([x0, y0, x1, _], grid) = veil.grid(iw, ih, per);
            let mut sums = vec![[0u32; 4]; veil.squares()];
            let wide = (x1 - x0).max(1);
            for (i, square) in grid.iter().enumerate() {
                if let Some(k) = square {
                    let c = image.pixels()[(y0 + i / wide) * iw + x0 + i % wide];
                    let s = &mut sums[*k];
                    *s = [s[0] + c.r() as u32, s[1] + c.g() as u32, s[2] + c.b() as u32, s[3] + 1];
                }
            }
            // a square is two triangles of one colour, which meet those of the next without
            // a seam
            for (k, [r, g, b, n]) in sums.into_iter().enumerate().filter(|s| s.1[3] > 0) {
                let colour = Color32::from_rgb(((r + n / 2) / n) as u8, ((g + n / 2) / n) as u8, ((b + n / 2) / n) as u8);
                let first = mesh.vertices.len() as u32;
                for p in veil.corners(k) {
                    mesh.colored_vertex(to_screen(p), colour);
                }
                mesh.add_triangle(first, first + 1, first + 2);
                mesh.add_triangle(first, first + 2, first + 3);
            }
        }
        if !mesh.is_empty() {
            painter.add(egui::Shape::mesh(mesh));
        }
    }

    /// The part of the picture that was last painted over the frame that is kept of it,
    /// larger than it is, and that frame: each left, top, width and height in pixels of the
    /// picture. None while the picture is shown as it is. What is drawn over the recording
    /// is in the picture, and is shown larger with it.
    pub fn large(&self) -> Option<([f32; 4], [f32; 4])> {
        self.showing.as_ref()?.large
    }

    /// The colour of the picture at a place in it: how far across and how far down, the
    /// whole being one. Where the picture is shown larger, the one who asks knows which
    /// place of it is under the pointer (see `large`).
    pub fn colour_at(&self, across: f32, down: f32) -> Option<Color32> {
        let sh = self.showing.as_ref()?;
        let image = sh.pixels.as_ref()?;
        let [w, h] = image.size();
        let at = |part: f32, of: usize| ((part * of as f32) as usize).min(of.saturating_sub(1));
        image.pixels().get(at(down, h) * w + at(across, w)).copied()
    }

    /// The file of the recording that is on the screen; None while the window only shows
    /// what it looks like.
    pub fn path(&self) -> Option<&Path> {
        self.showing.as_ref().filter(|s| s.player.is_some()).map(|s| s.path.as_path())
    }

    /// `project.json` of the recording, if what is done to it is not what was last given
    /// out here: the first time, and after every change. Nothing while the pointer holds
    /// something on the time line, which is one change when it is let go.
    pub fn kept(&mut self) -> Option<String> {
        let sh = self.showing.as_mut()?;
        if sh.hold.is_some() || sh.stored.as_ref().is_some_and(|stored| stored.same(&sh.edit)) {
            return None;
        }
        sh.stored = Some(sh.edit.clone());
        let manifest = sh.manifest();
        // what is written must be what `restore` takes back, or it is lost the next time
        if cfg!(debug_assertions) {
            let (length, least) = (sh.times().1, (sh.times().3 / 10).max(sh.grid));
            if crate::json::parse(&manifest).and_then(|j| Edit::read(j.get("recording")?, sh.size, length, least)).is_none() {
                eprintln!("the project of {} does not read back:\n{manifest}", sh.path.display());
            }
        }
        Some(manifest)
    }

    /// What `kept` would have given of the recording that has just left the window: which
    /// recording it was, and its `project.json`.
    pub fn parting(&mut self) -> Option<(u64, String)> {
        self.parting.take()
    }

    /// Does to the recording on the screen what its project says was done to it, and says
    /// whether that could be: a project of a file that has another length or other pictures
    /// now is not taken.
    pub fn restore(&mut self, manifest: &str) -> bool {
        let Some(sh) = self.showing.as_mut() else { return false };
        let (length, scale) = (sh.times().1, sh.times().3);
        let least = (scale / 10).max(sh.grid);
        let Some(edit) = crate::json::parse(manifest).and_then(|j| Edit::read(j.get("recording")?, sh.size, length, least)) else { return false };
        (sh.edit, sh.stored) = (edit.clone(), Some(edit));
        // nothing to go back on, nothing chosen, and the editor is given what is drawn
        (sh.steps, sh.begun, sh.stale) = (Steps::default(), None, true);
        sh.pick(None);
        true
    }

    /// The picture on the screen, for the small picture of the recording in the history.
    pub fn small(&self) -> Option<image::RgbaImage> {
        let image = self.showing.as_ref()?.pixels.as_ref()?;
        let [w, h] = image.size();
        image::RgbaImage::from_raw(w as u32, h as u32, image.pixels().iter().flat_map(|c| c.to_array()).collect())
    }

    /// The recording leaves the window: what was done to it since it was last handed over
    /// to be kept is left for `parting`.
    fn leave(&mut self) {
        if let Some(sh) = self.showing.take() {
            if sh.stored.as_ref().is_some_and(|stored| !stored.same(&sh.edit)) {
                self.parting = Some((sh.serial, sh.manifest()));
            }
        }
    }

    /// Opens a recording to watch it.
    pub fn show(&mut self, ctx: &egui::Context, path: &Path) -> Option<Event> {
        // the whole way to the file: the history finds the recording by it the next time
        let whole = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let path = whole.as_path();
        let wake = {
            let ctx = ctx.clone();
            move || ctx.request_repaint()
        };
        let why = match Player::open(path, wake) {
            Ok(player) => {
                // the keys are the recording's from now on, not a field's of the panel
                ctx.memory_mut(|m| {
                    if let Some(id) = m.focused() {
                        m.surrender_focus(id);
                    }
                });
                let (size, grid, scale) = (player.size(), player.grid(), player.scale());
                self.leave();
                self.showing = Some(Showing::new(path.to_path_buf(), Some(player), [size.0, size.1], (0, 0, false), grid, scale));
                return None;
            }
            Err(Unopened::NoCodec) => {
                self.waiting = Some(path.to_path_buf());
                return Some(Event::NeedsCodec);
            }
            Err(Unopened::Unreadable(Unreadable::Foreign(what))) => {
                eprintln!("{}: {what}", path.display());
                tr("Only recordings made by Skrinchik can be opened").to_string()
            }
            Err(Unopened::Unreadable(Unreadable::Empty)) => tr("The recording holds no pictures").to_string(),
            Err(Unopened::Unreadable(Unreadable::Io(e))) => trf("Couldn't open the recording: {}", &[&e]),
            Err(Unopened::Failed(e)) => trf("Couldn't open the recording: {}", &[&e]),
        };
        Some(Event::Toast(why))
    }

    pub fn close(&mut self) {
        self.leave();
    }

    /// Opens the recording that waited for the codec, once the question about the codec
    /// (`asking`) is answered: it is opened if the codec is there now and forgotten if not.
    pub fn poll(&mut self, ctx: &egui::Context, asking: bool) -> Option<Event> {
        if asking {
            return None;
        }
        let path = self.waiting.take()?;
        if codec::installed() { self.show(ctx, &path) } else { None }
    }

    /// Shows the window as it looks with a recording in it, for a picture of the program:
    /// standing still, `playing`, with parts cut out of it (`trim`), with something drawn
    /// over it (`notes`), with what is left being written (`saving`), with the list of what
    /// can be made of it open (`export`), with the frame of its pictures being set (`crop`)
    /// or with parts at other paces and the list of paces open (`speed`).
    pub fn show_as(&mut self, what: &str) {
        let second = PRETEND_SCALE;
        let sample = crate::sample::sample_image();
        let path = PathBuf::from(format!("{}.mp4", trf("Recording {}", &[&"14-05-09"])));
        let mut sh = Showing::new(path, None, [sample.width(), sample.height()], (27 * second, 83 * second, what == "playing"), second / 30, second);
        sh.ask = match what {
            "crop" => Some(Ask::Crop),
            "speed" => Some(Ask::Speed),
            "pointer" => Some(Ask::Pointer),
            "sound-menu" => Some(Ask::Sound),
            _ => None,
        };
        if what == "pointer" {
            // a pointer that goes across the picture, with a light on it in one part and
            // the picture twice as large around it
            let (w, h) = (sample.width() as f32, sample.height() as f32);
            let spot = |i: u64| Some(((w * (0.25 + 0.5 * (i as f32 / 2490.0))) as i16, (h * (0.62 - 0.3 * (i as f32 / 2490.0))) as i16));
            sh.trail = Some(Trail::new((0..83 * 30).map(|i| i * second / 30).collect(), (0..83 * 30).map(spot).collect()));
            for at in [20 * second, 46 * second] {
                sh.edit.parts.split(at);
            }
            sh.edit.parts.set_follow(1, Follow { light: true, zoom: 200 });
            sh.edit.parts.set_follow(2, Follow { light: true, zoom: 100 });
            sh.picked = Some(Pick::Part(1));
        }
        if what == "crop" {
            let (w, h) = (sample.width(), sample.height());
            sh.edit.crop = framed(Some([(w as f32 * 0.42) as i32, (h as f32 * 0.06) as i32, (w as f32 * 0.54) as i32, (h as f32 * 0.72) as i32]), [w, h]);
        }
        if what == "speed" {
            for at in [20 * second, 46 * second] {
                sh.edit.parts.split(at);
            }
            sh.edit.parts.set_rate(1, 400);
            sh.edit.parts.set_rate(2, 50);
            sh.picked = Some(Pick::Part(1));
        }
        if matches!(what, "dub" | "dub-count") {
            // a recording with sound in two pieces, a voice said anew over the first, and
            // one being said over the second: counted down, or taken for a few seconds
            sh.wave = Some(Wave::pretend(83 * second, second));
            sh.edit.hush.split(30 * second);
            let rate = crate::sound::RATE as usize;
            let said = |seconds: usize| Arc::new((0..seconds * rate).flat_map(|n| [((n as f32 / rate as f32 * 3.0).sin().abs() * 0.3) * (n as f32 * 0.05).sin(); crate::sound::CHANNELS]).collect::<Vec<f32>>());
            sh.voices.insert("voice-1-1.skrv".into(), Some(said(20)));
            sh.edit.hush.set_voice(0, Some(Dub { name: "voice-1-1.skrv".into(), at: 4 * second }));
            sh.edit.hush.split(60 * second);
            let span = (30 * second, 60 * second);
            let take = (what == "dub").then(|| {
                let mut take = crate::sound::Take::new(Default::default(), Instant::now());
                take.pcm = said(7).to_vec();
                take
            });
            // the count stands at its start
            let counted = Instant::now().checked_add(Duration::from_secs(600)).unwrap_or_else(Instant::now);
            sh.dubbing = Some(Dubbing { span, counted, opening: None, mic: None, take, began: None });
            sh.picked = Some(Pick::Sound(1));
            sh.pretend.0 = if what == "dub" { 37 * second } else { span.0 };
        }
        if matches!(what, "sound" | "sound-menu") {
            // a recording with sound, a part of it cut out and the end played faster, and
            // its sound cut in three pieces of its own, the middle one muted and chosen
            sh.wave = Some(Wave::pretend(83 * second, second));
            for at in [22 * second, 31 * second, 64 * second] {
                sh.edit.parts.split(at);
            }
            sh.edit.parts.remove(1);
            sh.edit.parts.set_rate(2, 200);
            for at in [40 * second, 49 * second] {
                sh.edit.hush.split(at);
            }
            sh.edit.hush.set_muted(1, true);
            sh.picked = Some(Pick::Sound(1));
            sh.pretend.0 = 44 * second;
        }
        if matches!(what, "trim" | "saving") {
            for at in [9 * second + 8100, 22 * second, 31 * second, 58 * second] {
                sh.edit.parts.split(at);
            }
            sh.edit.parts.remove(0);
            sh.edit.parts.remove(1);
            sh.picked = (what == "trim").then_some(Pick::Part(1));
        }
        sh.menu = what == "export";
        if matches!(what, "notes" | "export") {
            let red = Color32::from_rgb(0xe0, 0x1b, 0x24);
            let (w, h) = (sample.width() as f32, sample.height() as f32);
            let frame = Shape::Rect { a: [w * 0.58, h * 0.12], b: [w * 0.93, h * 0.62], color: red, width: 6.0, fill: Color32::TRANSPARENT, angle: 0.0 };
            let arrow = Shape::Arrow { a: [w * 0.34, h * 0.72], b: [w * 0.56, h * 0.5], color: red, width: 8.0, bend: vec![] };
            let mark = Shape::Number { pos: [w * 0.31, h * 0.75], radius: 22.0, color: Color32::BLACK, fill: Color32::from_rgb(0xf6, 0x61, 0x51), border: Color32::TRANSPARENT };
            let text = Shape::Text { pos: [w * 0.08, h * 0.08], text: tr("Image").to_string(), color: Color32::WHITE, size: 34.0, fill: red, outline: Color32::TRANSPARENT, font: FontChoice::Sans, area: [0.0, 0.0], angle: 0.0 };
            // three that are seen together, each in a row of its own, and one later
            let picked = sh.edit.notes.put((16 * second, 38 * second), 0, frame);
            sh.edit.notes.put((22 * second, 34 * second), 1, arrow);
            sh.edit.notes.put((22 * second, 50 * second), 2, mark);
            sh.edit.notes.put((47 * second, 60 * second), 0, text);
            sh.edit.parts.split(66 * second);
            sh.edit.parts.split(72 * second);
            sh.edit.parts.remove(1);
            sh.picked = Some(Pick::Note(picked));
        }
        if what == "saving" {
            let (tx, done) = mpsc::channel();
            let job = Arc::new(Job::default());
            job.done.store(41, Ordering::Relaxed);
            job.total.store(100, Ordering::Relaxed);
            sh.saving = Some(Saving { job, done, to: PathBuf::new(), pretend: Some(tx) });
        }
        self.showing = Some(sh);
    }

    /// Looks whether what is being written is done: the file is said to be there then, and
    /// the recording stays in the window as it is, with all that was done to it, to be
    /// worked on further.
    fn saved(&mut self, ctx: &egui::Context) -> Option<Event> {
        let sh = self.showing.as_mut()?;
        let saving = sh.saving.as_ref()?;
        let why = match saving.done.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {
                // the count of how far it is goes on
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return None;
            }
            Ok(Ok(())) => {
                let name = saving.to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                sh.saving = None;
                ctx.request_repaint();
                return Some(Event::Toast(trf("Saved as {}", &[&name])));
            }
            Ok(Err(Failed::Cancelled)) => None,
            Ok(Err(Failed::Other(why))) => Some(why),
            Err(mpsc::TryRecvError::Disconnected) => Some("the work was not finished".to_string()),
        };
        sh.saving = None;
        why.map(|why| Event::Toast(trf("Couldn't save the recording: {}", &[&why])))
    }

    /// Opens the recording in the program the system has for it (`folder`: the folder it
    /// lies in), and says so if that fails.
    pub fn open_outside(&self, folder: bool) -> Option<Event> {
        let sh = self.showing.as_ref()?;
        let target = if folder { sh.path.parent() } else { Some(sh.path.as_path()) };
        (!target.is_some_and(crate::app::open_with_system)).then(|| Event::Toast(tr("Couldn't open the recording").into()))
    }

    /// How large a GIF or a smaller copy of the recording may be made: its own size first,
    /// then the smaller ones.
    pub fn export_sizes(&self) -> Vec<[usize; 2]> {
        let Some(sh) = &self.showing else { return Vec::new() };
        // of the frame that is kept of the pictures
        let [w, h] = sh.edit.crop.map_or(sh.size, |c| [c[2], c[3]]);
        let mut sizes: Vec<[usize; 2]> = EXPORT_SIZES.iter().map(|percent| crate::export::sized(w as usize, h as usize, *percent)).collect();
        sizes.dedup();
        // the encoder takes no picture under sixteen pixels a side
        let whole = sizes.first().copied();
        sizes.retain(|s| Some(*s) == whole || s[0].min(s[1]) >= 16);
        sizes
    }

    /// Makes of the recording what was chosen from the list. As it is in the window: what
    /// was cut out is not in a GIF or a copy, and what is drawn over it is.
    pub fn export(&mut self, what: Export) -> Option<Event> {
        let sh = self.showing.as_mut()?;
        if sh.saving.is_some() {
            return None;
        }
        match what {
            Export::Frame => Self::frame(sh),
            // nothing is asked where nothing can be made
            _ => sh.player.is_some().then(|| Self::ask(sh, Some(what))),
        }
    }

    /// Asks where what is left of the recording is to be written: as a recording, or as the
    /// GIF or the smaller copy that `export` names. A name that is free beside the
    /// recording is offered; for a recording that lies in the history (in the folder of
    /// its project, which is not the user's to keep files in) it is a name that is free in
    /// the folder for videos.
    fn ask(sh: &Showing, export: Option<Export>) -> Event {
        if let Some(player) = &sh.player {
            player.pause();
        }
        let dir = sh.path.parent().map(Path::to_path_buf);
        let kept = dir.as_ref().is_some_and(|d| d.join(crate::history::MANIFEST).is_file());
        let dir = if kept { crate::record_view::videos_dir() } else { dir };
        let (beside, stem) = (dir.as_deref().unwrap_or(Path::new("")), sh.path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let free = match export {
            Some(Export::Gif(_)) => free_file(beside, &stem, "gif"),
            Some(Export::Copy([w, h])) => free_path(beside, &format!("{stem} {w}x{h}")),
            // under its own name: beside the recording itself that is the name with a number
            _ => free_path(beside, &stem),
        };
        let name = free.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Event::SaveAs { name, dir, export }
    }

    /// Writes what is left of the recording, with what is drawn over it, to the file that
    /// was chosen for it: a recording, or the GIF or the smaller copy that `export` names.
    /// The recording stays in the window as it is.
    pub fn save_to(&mut self, ctx: &egui::Context, to: PathBuf, export: Option<Export>) -> Option<Event> {
        let sh = self.showing.as_mut()?;
        if sh.saving.is_some() {
            return None;
        }
        // what it is whatever name it was given
        let kind = if matches!(export, Some(Export::Gif(_))) { "gif" } else { "mp4" };
        let to = if to.extension().is_some_and(|e| e.eq_ignore_ascii_case(kind)) { to } else { with_kind(to, kind) };
        // it is read while the new file is written: the two cannot be one
        let same = |a: &Path, b: &Path| a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b);
        if same(&to, &sh.path) {
            return Some(Event::Toast(tr("Choose another name: the recording itself is read while the new file is written").into()));
        }
        Self::save(sh, ctx, export, to)
    }

    /// The picture on the screen as a picture for the editor, with the notes that are on it
    /// drawn into it. It takes the place of the recording, which is in the history with
    /// what was done to it.
    fn frame(sh: &mut Showing) -> Option<Event> {
        sh.player.as_ref()?.pause();
        let (time, [w, h]) = (sh.seen(), sh.size);
        let note = sh.edit.notes.flat().into_iter().find(|(span, _)| span.0 <= time && time < span.1).and_then(|(_, shapes)| note_layer(&shapes, [w, h]));
        match crate::export::picture(&sh.path, time, note.as_ref(), sh.edit.crop.map(|c| c.map(|v| v as usize)), &sh.followed()) {
            Ok(image) => {
                let name = |path: &Path, of: fn(&Path) -> Option<&std::ffi::OsStr>| of(path).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                // named after the recording and the time it is of
                let at = tenths(time, sh.times().3).replace([':', '.'], "-");
                Some(Event::Picture { image, name: format!("{} {at}", name(&sh.path, Path::file_stem)), from: name(&sh.path, Path::file_name) })
            }
            Err(Failed::Other(why)) => Some(Event::Toast(trf("Couldn't take the frame: {}", &[&why]))),
            Err(Failed::Cancelled) => None,
        }
    }

    /// Starts writing the parts of the recording that are kept, with what is drawn over
    /// them, to the file `to`: a recording of its own, or the GIF or the smaller copy that
    /// `export` names.
    fn save(sh: &mut Showing, ctx: &egui::Context, export: Option<Export>, to: PathBuf) -> Option<Event> {
        let player = sh.player.as_ref()?;
        player.pause();
        let job = Arc::new(Job::default());
        let (tx, done) = mpsc::channel();
        let work = {
            let (from, to, job, ctx, parts) = (sh.path.clone(), to.clone(), job.clone(), ctx.clone(), sh.edit.parts.merged());
            let change = sh.change(match export {
                Some(Export::Gif(size) | Export::Copy(size)) => Some(size),
                _ => None,
            });
            // what is seen together is drawn together: one picture for each stretch of time
            // between two notes coming or going
            let (notes, [w, h]) = (sh.edit.notes.flat(), sh.size);
            move || {
                // each as a picture of the recording's size, clear where nothing is drawn
                let layers: Vec<(Part, Layer)> = notes
                    .iter()
                    .filter_map(|(span, shapes)| Some((*span, note_layer(shapes, [w, h])?)))
                    .collect();
                let done = match export {
                    Some(Export::Gif(_)) => crate::export::gif(&from, &to, &parts, &layers, &change, &job),
                    _ => trim_to(&from, &to, &parts, &layers, &change, &job).map(|_| ()),
                };
                let _ = tx.send(done);
                ctx.request_repaint();
            }
        };
        match std::thread::Builder::new().name("trim".into()).spawn(work) {
            Ok(_) => sh.saving = Some(Saving { job, done, to, pretend: None }),
            Err(e) => return Some(Event::Toast(trf("Couldn't save the recording: {}", &[&e]))),
        }
        None
    }

    /// The time line and the buttons of the recording in the window `full`, beside the panel
    /// at its left that is `side` wide. The picture itself is painted by `picture`, under
    /// what the editor draws over it.
    pub fn ui(&mut self, ui: &mut Ui, full: Rect, side: f32) -> Option<Event> {
        let ctx = ui.ctx().clone();
        let mut event = self.saved(&ctx);
        let voices_dir = self.voices_dir();
        let sh = self.showing.as_mut()?;
        sh.read_voices(voices_dir.as_deref());
        if let Some(player) = &sh.player {
            if let Some(frame) = player.take_frame() {
                let image = std::sync::Arc::new(egui::ColorImage::new(frame.size, frame.pixels));
                sh.shown = Some(frame.index);
                sh.pixels = Some(image.clone());
                match &mut sh.texture {
                    Some(t) => t.set(image, TextureOptions::LINEAR),
                    None => sh.texture = Some(ctx.load_texture("video", image, TextureOptions::LINEAR)),
                }
            }
            if let Some(why) = player.failure() {
                event = Some(Event::Toast(trf("Couldn't play the recording: {}", &[&why])));
                // nothing to look at: the window would stay empty
                if sh.texture.is_none() {
                    self.showing = None;
                    return event;
                }
            }
        }
        if sh.player.is_none() && sh.texture.is_none() {
            let sample = crate::sample::sample_image();
            let image = egui::ColorImage::from_rgba_unmultiplied([sample.width() as usize, sample.height() as usize], sample.as_raw());
            sh.texture = Some(ctx.load_texture("video", image, TextureOptions::LINEAR));
        }
        // times are counted in the units of the recording's track, `scale` of them a second
        let (at, length, playing, scale) = sh.times();
        let saving = sh.saving.is_some();
        let (cut_at, seen) = (sh.snap(at), sh.seen());
        let grid = sh.grid.max(1);
        let snap = |units: u64| ((units + grid / 2) / grid * grid).min(length);

        // what the keys ask for
        let (mut toggle, mut go): (bool, Option<u64>) = (false, None);
        let (mut step, mut escape, mut save) = (0i64, false, false);
        let (mut split, mut remove, mut undo, mut redo) = (false, false, false, false);
        let (mut start_here, mut end_here, mut mute, mut voice) = (false, false, false, false);
        // while a voice is said anew, Space stops and Esc gives it up, and nothing else
        let dubbing = sh.dubbing.is_some();
        // while the frame of the pictures is being set, the keys are the editor's
        let framing = sh.framing;
        if !ctx.text_edit_focused() && !framing && !self.under {
            // a key with Ctrl is taken before the same key without, and with Shift before
            // without: the plainer one would answer to both
            let (plain, command, shift) = (Modifiers::NONE, Modifiers::COMMAND, Modifiers::SHIFT);
            ctx.input_mut(|i| {
                escape = i.key_pressed(Key::Escape);
                if saving {
                    return;
                }
                toggle = i.key_pressed(Key::Space);
                if dubbing {
                    return;
                }
                // five seconds with Shift, a picture at a time without
                for (key, by) in [(Key::ArrowLeft, -1i64), (Key::ArrowRight, 1)] {
                    if i.consume_key(shift, key) {
                        go = Some((at as i64 + by * 5 * scale as i64).clamp(0, length as i64) as u64);
                    } else if i.consume_key(plain, key) {
                        step = by;
                    }
                }
                if i.key_pressed(Key::Home) {
                    go = Some(0);
                }
                if i.key_pressed(Key::End) {
                    go = Some(length);
                }
                redo = i.consume_key(command | shift, Key::Z) || i.consume_key(command, Key::Y);
                undo = i.consume_key(command, Key::Z);
                save = i.consume_key(command, Key::S) || i.key_pressed(Key::Enter);
                split = i.consume_key(plain, Key::S);
                remove = i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace);
                start_here = i.consume_key(plain, Key::I);
                end_here = i.consume_key(plain, Key::O);
                mute = i.consume_key(plain, Key::M);
                voice = i.consume_key(plain, Key::V);
            });
        }
        // Esc gives up what was begun last: the writing, the choice of a part, the watching.
        // What was cut or drawn is not given up by a key that is pressed so easily: the
        // button does that
        if escape && !dubbing {
            if saving {
                sh.saving = None;
            } else if sh.picked.is_some() {
                sh.pick(None);
            }
        }
        let rows = sh.rows();
        // the bar under a time line that is longer than its place has room of its own
        let barred = sh.line.0 > 1.0;
        let heard = sh.wave.is_some();
        let (row_h, band) = (row_height(rows), band(rows, barred, heard));
        let saving = sh.saving.is_some();
        // a key that moves the recording moves the time line to where it then stands
        if go.is_some() || step != 0 || toggle {
            sh.show = true;
        }

        let area = Rect::from_min_max(pos2(full.left() + side, full.top()), full.max);
        let painter = ui.painter().clone();

        // the top strip: the window is dragged by it, and it names the file
        let strip = Rect::from_min_max(area.min, pos2(area.right() - BUTTONS, area.top() + STRIP));
        drag_window(&ctx, &ui.interact(strip, Id::new("video-drag"), Sense::click_and_drag()));
        let name = sh.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let title = painter.layout_no_wrap(name, bold(15.0), TEXT);
        let title_at = pos2((area.center().x - title.size().x / 2.0).max(strip.left() + 16.0), area.top() + STRIP / 2.0 - title.size().y / 2.0);
        painter.with_clip_rect(strip.shrink2(vec2(12.0, 0.0))).galley(title_at, title, TEXT);

        // from the bottom up: the row of buttons, and the time line above it
        let row_y = area.bottom() - 12.0 - 23.0;
        let below = Rect::from_min_max(pos2(area.left(), area.bottom() - ROW - band), area.max);
        // the time line and the row of buttons under it stand on one ground
        painter.rect_filled(below, CornerRadius::ZERO, Color32::from_rgb(0x25, 0x25, 0x29));
        let _ = ui.interact(below, Id::new("video-below"), Sense::click());
        let band = Rect::from_min_max(below.min, pos2(area.right(), area.bottom() - ROW));
        // the rows of the notes are counted from the bottom: a new one comes on top
        let row_of = |within: Rect, row: usize| Rect::from_min_max(pos2(within.left(), within.bottom() - (row + 1) as f32 * row_h), pos2(within.right(), within.bottom() - row as f32 * row_h));
        painter.hline(band.x_range(), band.top() + 0.5, Stroke::new(1.0, Color32::from_rgb(0x34, 0x34, 0x38)));

        // the time line: the times along the top, under them what is drawn over the
        // recording, and under that the parts of it that are kept
        let line = Rect::from_min_max(pos2(band.left() + 20.0, band.top() + 8.0), pos2(band.right() - 20.0, band.bottom() - 10.0 - if barred { BAR } else { 0.0 }));
        let ruler = Rect::from_min_max(line.min, pos2(line.right(), line.top() + RULER));
        let drawn = Rect::from_min_max(pos2(line.left(), ruler.bottom()), pos2(line.right(), ruler.bottom() + rows as f32 * row_h));
        let lane = Rect::from_min_max(pos2(line.left(), drawn.bottom() + 5.0), pos2(line.right(), line.bottom() - if heard { 4.0 + HEARD } else { 0.0 }));
        let heard_lane = Rect::from_min_max(pos2(line.left(), lane.bottom() + 4.0), line.max);
        let mut released = None;
        // the line can be drawn longer than its place, until every picture has a mark of its
        // own, and is moved along then. `span` is the line as it is drawn now, `next` as it
        // will be: what is asked of it here is seen from the next frame on
        let most = Span::most(line.width(), length, grid);
        let span = Span::new(line.left(), line.width(), length, sh.line, most);
        let mut next = span;
        if line.width() > 40.0 && length > 0 {
            // the wheel over the time line moves it; with Ctrl (or two fingers apart) it makes
            // the line longer or shorter around the time under the pointer
            if let Some(p) = ctx.pointer_hover_pos().filter(|p| band.contains(*p) && ui.rect_contains_pointer(band)) {
                let (wheel, by) = ctx.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
                if by != 1.0 {
                    next = next.longer(by as f64, p.x, most);
                } else if wheel != egui::Vec2::ZERO && span.zoom > 1.0 {
                    next = Span { from: next.from - (wheel.x + wheel.y) as f64, ..next }.kept();
                }
            }
            // the line goes with the recording when that leaves what is in sight (as it
            // plays, or sent by a key), unless the line was moved away from it by hand
            if at != sh.head {
                if sh.hold.is_none() && sh.grip.is_none() && (sh.show || span.sees(sh.head)) && !next.sees(at) {
                    next = next.showing(at, playing);
                }
                (sh.head, sh.show) = (at, false);
            }
            let x_of = |units: u64| span.x_of(units);
            let time_of = |x: f32| span.time_of(x);
            // only what is in the place of the line is seen of it
            let within = Rect::from_min_max(pos2(line.left(), band.top()), pos2(line.right(), band.bottom()));
            let wider = painter.with_clip_rect(within.expand2(vec2(7.0, 0.0)));
            let painter = painter.with_clip_rect(within);
            // the times, as far apart as the words need
            let (first, last) = (time_of(line.left()), time_of(line.right()));
            let every = step_for((span.all() * scale as f64 / length as f64) as f32);
            let mut n = (first as f64 / (every * scale as f64)).floor() as u64;
            loop {
                let units = (n as f64 * every * scale as f64).round() as u64;
                if units > last {
                    break;
                }
                let x = x_of(units).round();
                painter.vline(x, ruler.bottom() - 8.0..=ruler.bottom() - 2.0, Stroke::new(1.0, SWITCH_OFF));
                let words = if every < 1.0 { tenths(units, scale) } else { crate::record_view::clock(units * 1000 / scale) };
                if x + 50.0 < line.right() || units == 0 {
                    painter.text(pos2(x + 5.0, ruler.top() + 8.0), Align2::LEFT_CENTER, words, regular(11.0), DIM);
                }
                n += 1;
            }
            // and a small mark for every picture, once there is room between them
            let apart = span.all() * grid as f64 / length as f64;
            if apart >= 5.0 {
                let mut units = first / grid * grid;
                while units <= last {
                    painter.vline(x_of(units).round(), ruler.bottom() - 4.0..=ruler.bottom() - 2.0, Stroke::new(1.0, SWITCH_OFF.gamma_multiply(0.7)));
                    units += grid;
                }
            }
            // a part or a note in its lane: a strip with a mark at each end, which can be
            // dragged, and how long it is where there is room for the words
            let strip_of = |within: Rect, (from, to): Part| -> Rect {
                let (a, b) = (x_of(from), x_of(to));
                Rect::from_min_max(pos2(a + 1.0, within.top() + 2.0), pos2((b - 1.0).max(a + 2.0), within.bottom() - 2.0))
            };
            let paint_strip = |r: Rect, fill: Color32, picked: bool, glyph: Option<&str>, words: String, ink: Color32, radius: u8| {
                if r.right() < line.left() || r.left() > line.right() {
                    return;
                }
                painter.rect_filled(r, CornerRadius::same(radius), fill);
                if picked {
                    painter.rect_stroke(r, CornerRadius::same(radius), Stroke::new(2.0, TEXT), StrokeKind::Inside);
                }
                if r.width() > 26.0 {
                    let half = (r.height() / 2.0 - 6.0).min(7.0);
                    for x in [r.left() + 6.0, r.right() - 6.0] {
                        painter.line_segment([pos2(x, r.center().y - half), pos2(x, r.center().y + half)], Stroke::new(2.0, Color32::from_black_alpha(90)));
                    }
                }
                // what it is, where there is room for the sign, and for the words after it:
                // in the part of the strip that is in sight, if it starts before that
                let seen = Rect::from_min_max(pos2(r.left().max(line.left() - 12.0), r.top()), pos2(r.right().min(line.right() + 12.0), r.bottom()));
                let mut left = seen.left() + 16.0;
                if let Some(glyph) = glyph.filter(|_| seen.width() > 48.0 && seen.height() >= 18.0) {
                    painter.text(pos2(left, seen.center().y), Align2::LEFT_CENTER, glyph, icon_font(14.0), ink);
                    left += 20.0;
                }
                if seen.width() > left - seen.left() + 68.0 && seen.height() >= 18.0 {
                    painter.with_clip_rect(seen.shrink2(vec2(12.0, 0.0))).text(pos2(left, seen.center().y), Align2::LEFT_CENTER, words, semibold(13.0), ink);
                }
            };
            for row in 0..rows {
                painter.rect_filled(row_of(drawn, row).shrink2(vec2(0.0, 0.5)), CornerRadius::same(7), Color32::from_rgb(0x1a, 0x1a, 0x1d));
            }
            if sh.edit.notes.is_empty() {
                // an empty lane says what it is for
                painter.with_clip_rect(drawn).text(pos2(drawn.left() + 12.0, drawn.center().y), Align2::LEFT_CENTER, tr("Draw on the picture: what is drawn is shown from there on, as long as its strip here is"), regular(12.0), DIM);
            }
            for note in sh.edit.notes.list() {
                let picked = sh.picked == Some(Pick::Note(note.id));
                // a text is known by its words, anything else by how long it is seen
                let words = match &note.shape {
                    Shape::Text { text, .. } => text.lines().next().unwrap_or_default().to_string(),
                    _ => tenths(note.span.1 - note.span.0, scale),
                };
                paint_strip(strip_of(row_of(drawn, note.row), note.span), if picked { NOTE_PICKED } else { NOTE }, picked, Some(glyph_of(&note.shape)), words, Color32::from_rgb(0x0a, 0x1c, 0x36), 6);
            }
            // what is cut out stays in sight as an empty lane; what is kept lies in it
            painter.rect_filled(lane, CornerRadius::same(8), Color32::from_rgb(0x1a, 0x1a, 0x1d));
            for (i, &part) in sh.edit.parts.list().iter().enumerate() {
                let picked = sh.picked == Some(Pick::Part(i));
                // how long the part takes at its pace, and the pace if it is not its own
                let rate = sh.edit.parts.rate(i);
                let takes = tenths((part.1 - part.0) * 100 / rate.max(1) as u64, scale);
                let words = if rate == 100 { takes } else { format!("{} · {takes}", times(rate)) };
                // and a sign where something is made of the pointer in it
                let follow = if sh.trail.is_some() { sh.edit.parts.follow(i) } else { Follow::default() };
                let glyph = if follow.zoom > 100 { Some(ic::MAGNIFYING_GLASS_PLUS) } else if follow.light { Some(ic::CURSOR_CLICK) } else { None };
                paint_strip(strip_of(lane, part), if picked { KEPT_PICKED } else { KEPT }, picked, glyph, words, Color32::from_rgb(0x0c, 0x2a, 0x1c), 7);
            }
            // the sound: a bar for every few points of the line, as tall as the sound there
            // is loud at its loudest, standing on the middle of its lane
            // The sound is cut in pieces of its own: a muted one lies darker in its lane, with
            // its wave low and grey, and the chosen one has a frame
            if let Some(wave) = &sh.wave {
                painter.rect_filled(heard_lane, CornerRadius::same(8), Color32::from_rgb(0x1a, 0x1a, 0x1d));
                let hush = &sh.edit.hush;
                // the voices said anew that are heard, and the one being said now, with
                // where their first sample is
                let mut voices: Vec<(Part, u64, &[f32])> = sh.edit.hush.voiced().into_iter().filter_map(|(span, dub)| Some((span, dub.at, sh.voices.get(&dub.name)?.as_deref()?.as_slice()))).collect();
                let taking = sh.dubbing.as_ref().map(|d| (d.span, d.take.as_ref().map_or(&[][..], |t| t.pcm.as_slice())));
                if let Some((span, pcm)) = taking {
                    voices.retain(|v| v.0.1 <= span.0 || v.0.0 >= span.1);
                    voices.push((span, span.0, pcm));
                }
                for (i, ((from, to), muted)) in hush.pieces().into_iter().enumerate() {
                    let r = Rect::from_min_max(pos2(x_of(from), heard_lane.top()), pos2(x_of(to), heard_lane.bottom()));
                    if taking.is_some_and(|(span, _)| span == (from, to)) {
                        painter.rect_filled(r.shrink2(vec2(1.0, 1.0)), CornerRadius::same(7), TAKING);
                    } else if muted || hush.off() {
                        painter.rect_filled(r.shrink2(vec2(1.0, 1.0)), CornerRadius::same(7), MUTED);
                    } else if hush.voice(i).is_some() {
                        painter.rect_filled(r.shrink2(vec2(1.0, 1.0)), CornerRadius::same(7), VOICED);
                    }
                    if sh.picked == Some(Pick::Sound(i)) {
                        painter.rect_stroke(r.shrink2(vec2(1.0, 1.0)), CornerRadius::same(7), Stroke::new(2.0, TEXT), StrokeKind::Inside);
                    }
                }
                const COLUMN: f32 = 3.0;
                let (a, b) = (x_of(0).max(line.left()), x_of(length).min(line.right()));
                let columns = ((b - a) / COLUMN).floor().max(0.0) as usize;
                let edges: Vec<u64> = (0..=columns).map(|i| time_of(a + i as f32 * COLUMN)).collect();
                let rate = crate::sound::RATE as u128;
                let sample = |units: u64| (units as u128 * rate / scale.max(1) as u128) as u64;
                for (i, tall) in wave.heights(&edges).into_iter().enumerate() {
                    let middle = time_of(a + (i as f32 + 0.5) * COLUMN);
                    // where a voice is said anew, its own wave
                    if let Some((_, first, pcm)) = voices.iter().find(|v| v.0.0 <= middle && middle < v.0.1) {
                        let (from, to) = (edges[i].max(*first) - first, edges.get(i + 1).copied().unwrap_or(edges[i]).max(*first) - first);
                        let tall = voice_height(pcm, sample(from), sample(to)).unwrap_or(0.0) * (heard_lane.height() - 8.0);
                        let colour = if sh.edit.parts.at(middle).is_some() || taking.is_some() { VOICE } else { SWITCH_OFF };
                        painter.rect_filled(Rect::from_center_size(pos2(a + (i as f32 + 0.5) * COLUMN, heard_lane.center().y), vec2(2.0, tall.max(1.0))), CornerRadius::ZERO, colour);
                        continue;
                    }
                    // what is cut out is not heard in what is saved, and what is muted is not
                    let kept = sh.edit.parts.at(middle).is_some();
                    let muted = hush.off() || hush.at(middle).is_some_and(|i| hush.muted(i));
                    let tall = (tall * (heard_lane.height() - 8.0)) * if muted { 0.25 } else { 1.0 };
                    let colour = if muted { SWITCH_OFF.gamma_multiply(0.6) } else if kept { SOUND } else { SWITCH_OFF };
                    painter.rect_filled(Rect::from_center_size(pos2(a + (i as f32 + 0.5) * COLUMN, heard_lane.center().y), vec2(2.0, tall.max(1.0))), CornerRadius::ZERO, colour);
                }
                // the cuts, which can be dragged, and a sign on a muted piece where it has room
                for &cut in hush.cuts() {
                    let x = x_of(cut).round();
                    painter.vline(x, heard_lane.y_range(), Stroke::new(2.0, Color32::from_rgb(0x25, 0x25, 0x29)));
                    painter.rect_filled(Rect::from_center_size(pos2(x, heard_lane.center().y), vec2(4.0, 12.0)), CornerRadius::same(2), DIM);
                }
                for (i, ((from, to), muted)) in hush.pieces().into_iter().enumerate() {
                    let (l, r) = (x_of(from).max(line.left()), x_of(to).min(line.right()));
                    if (muted || hush.off()) && r - l > 34.0 {
                        painter.text(pos2(l + 16.0, heard_lane.center().y), Align2::CENTER_CENTER, ic::SPEAKER_SLASH, icon_font(14.0), DIM);
                    } else if (hush.voice(i).is_some() || taking.is_some_and(|(span, _)| span == (from, to))) && r - l > 34.0 {
                        painter.text(pos2(l + 16.0, heard_lane.center().y), Align2::CENTER_CENTER, ic::MICROPHONE, icon_font(14.0), VOICE);
                    }
                }
            }
            // where the recording stands
            let head = x_of(at).round();
            if span.sees(at) {
                wider.vline(head, ruler.top() + 6.0..=line.bottom() + 3.0, Stroke::new(2.0, TEXT));
                wider.rect_filled(Rect::from_center_size(pos2(head, ruler.top() + 6.0), vec2(10.0, 12.0)), CornerRadius::same(3), TEXT);
            }

            // the pointer: an end of a part or of a note is taken hold of near it, a note
            // by its middle, the recording anywhere else
            // while a voice is said anew the time line only shows where it is
            let resp = ui.interact(line.expand2(vec2(10.0, 4.0)), Id::new("video-line"), if dubbing { Sense::hover() } else { Sense::click_and_drag() });
            // the row of notes the pointer is in (or would be, above them all), the lane
            // of the parts (`None`), or neither: the times above them
            let row_at = |p: Pos2| ((drawn.bottom() - p.y) / row_h).floor().max(0.0) as usize;
            let lane_at = |p: Pos2| -> Option<Lane> {
                // the times only send the recording somewhere
                if p.y < drawn.top() {
                    None
                } else if p.y < drawn.bottom() + 2.5 {
                    Some(Lane::Row(row_at(p).min(rows - 1)))
                } else if !heard || p.y <= lane.bottom() + 2.0 {
                    Some(Lane::Parts)
                } else {
                    Some(Lane::Sound)
                }
            };
            let edge_at = |p: Pos2, edit: &Edit| -> Option<(Pick, bool)> {
                let spans: Vec<(Pick, Part)> = match lane_at(p)? {
                    Lane::Row(row) => edit.notes.list().iter().filter(|n| n.row == row).map(|n| (Pick::Note(n.id), n.span)).collect(),
                    Lane::Parts => edit.parts.list().iter().enumerate().map(|(i, part)| (Pick::Part(i), *part)).collect(),
                    Lane::Sound => edit.hush.pieces().iter().enumerate().map(|(i, piece)| (Pick::Sound(i), piece.0)).collect(),
                };
                let mut best: Option<(f32, Pick, bool)> = None;
                for (what, (from, to)) in spans {
                    for (end, x) in [(false, x_of(from)), (true, x_of(to))] {
                        // the sound starts and ends with the recording: only its cuts move
                        if matches!(what, Pick::Sound(_)) && (if end { to == length } else { from == 0 }) {
                            continue;
                        }
                        let d = (p.x - x).abs();
                        // where two touch, the pointer's side says whose end it is
                        let mine = if end { p.x <= x } else { p.x >= x };
                        if d <= NEAR && best.is_none_or(|(bd, ..)| d < bd || (d == bd && mine)) {
                            best = Some((d, what, end));
                        }
                    }
                }
                best.map(|(_, what, end)| (what, end))
            };
            let note_at = |p: Pos2, edit: &Edit| -> Option<u64> {
                match lane_at(p) {
                    Some(Lane::Row(row)) => edit.notes.at(row, time_of(p.x)),
                    _ => None,
                }
            };
            if !saving && sh.hold.is_none() {
                if let Some(p) = resp.hover_pos() {
                    if edge_at(p, &sh.edit).is_some() {
                        ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                    } else if note_at(p, &sh.edit).is_some() {
                        ctx.set_cursor_icon(egui::CursorIcon::Grab);
                    }
                }
            }
            if resp.is_pointer_button_down_on() && !saving {
                if let Some(p) = resp.interact_pointer_pos() {
                    if sh.hold.is_none() {
                        let hold = match (edge_at(p, &sh.edit), note_at(p, &sh.edit)) {
                            (Some((what, end)), _) => Hold::Edge { what, end, before: sh.edit.clone() },
                            (None, Some(id)) => Hold::Whole { id, grip: time_of(p.x) as i64 - sh.edit.notes.get(id).map_or(0, |n| n.span.0) as i64, before: sh.edit.clone() },
                            (None, None) => Hold::Place { playing },
                        };
                        match &hold {
                            Hold::Edge { what, .. } => sh.pick(Some(*what)),
                            Hold::Whole { id, .. } => sh.pick(Some(Pick::Note(*id))),
                            Hold::Place { .. } => {}
                        }
                        sh.hold = Some(hold);
                    }
                    // held at an end of what is in sight, the line moves on under the pointer
                    let reach = 14.0;
                    let push = if p.x < line.left() + reach { p.x - line.left() - reach } else if p.x > line.right() - reach { p.x - line.right() + reach } else { 0.0 };
                    if push != 0.0 && span.zoom > 1.0 {
                        next = Span { from: next.from + (push.clamp(-30.0, 30.0) * 0.5) as f64, ..next }.kept();
                        ctx.request_repaint();
                    }
                    let under = time_of(p.x);
                    let to = match &sh.hold {
                        Some(Hold::Edge { what, end, .. }) => {
                            ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                            let (from, to) = match *what {
                                Pick::Part(i) => {
                                    sh.edit.parts.move_edge(i, *end, snap(under));
                                    sh.edit.parts.list()[i]
                                }
                                Pick::Note(id) => {
                                    sh.edit.notes.move_edge(id, *end, snap(under));
                                    sh.edit.notes.get(id).map_or((at, at + 1), |n| n.span)
                                }
                                Pick::Sound(i) => {
                                    sh.edit.hush.move_edge(i, *end, snap(under));
                                    sh.edit.hush.pieces().get(i).map_or((at, at + 1), |p| p.0)
                                }
                            };
                            // the first picture of it, or the last, is the one to look at
                            if *end { to - 1 } else { from }
                        }
                        Some(Hold::Whole { id, grip, .. }) => {
                            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                            // along its row, or to the row the pointer is in
                            sh.edit.notes.place(*id, row_at(p), snap((under as i64 - grip).max(0) as u64));
                            // a note that is only clicked on stays where it is, and the
                            // recording goes to it only if it shows another time
                            let (from, to) = sh.edit.notes.get(*id).map_or((at, at + 1), |n| n.span);
                            if (from..to).contains(&seen) && sh.sent.is_none() { at } else { from }
                        }
                        _ => under,
                    };
                    if sh.sent != Some(to) {
                        sh.sent = Some(to);
                        if to != at {
                            go = Some(to);
                        }
                    }
                }
            } else if let Some(hold) = sh.hold.take() {
                sh.sent = None;
                match hold {
                    Hold::Place { playing } => released = Some(playing),
                    Hold::Edge { before, .. } | Hold::Whole { before, .. } => {
                        // a row that the note left empty is closed up
                        sh.edit.notes.close_rows();
                        if !before.same(&sh.edit) {
                            sh.steps.remember(before);
                            sh.begun = None;
                        }
                    }
                }
            }
            // a click in a lane chooses the part or the note under it, or none; a click on
            // the times above them only moves the recording, and what is chosen stays so
            if let Some((p, lane)) = resp.interact_pointer_pos().filter(|_| resp.clicked() && !saving).and_then(|p| Some((p, lane_at(p)?))) {
                let what = match lane {
                    Lane::Row(row) => sh.edit.notes.at(row, time_of(p.x)).map(Pick::Note),
                    Lane::Parts => sh.edit.parts.at(time_of(p.x)).map(Pick::Part),
                    Lane::Sound => sh.edit.hush.at(time_of(p.x)).map(Pick::Sound),
                };
                sh.pick(what);
            }
            // the bar under a line that is longer than its place: as long as the part of
            // the line that is in sight is of the whole, and where that part is in it
            if barred {
                // under the lowest lane: that of the sound, where there is sound
                let track = Rect::from_min_max(pos2(line.left(), line.bottom() + 5.0), pos2(line.right(), line.bottom() + 11.0));
                let long = (track.width() / span.zoom as f32).max(28.0).min(track.width());
                let free = (track.width() - long).max(1.0);
                let at_x = track.left() + if span.room() > 0.0 { (span.from / span.room()) as f32 * free } else { 0.0 };
                let thumb = Rect::from_min_max(pos2(at_x, track.top()), pos2(at_x + long, track.bottom()));
                let resp = ui.interact(track.expand2(vec2(0.0, 3.0)), Id::new("video-line-bar"), Sense::click_and_drag());
                if resp.is_pointer_button_down_on() {
                    if let Some(p) = resp.interact_pointer_pos() {
                        // taken by the bar it stays under the pointer as it was taken; a
                        // press beside the bar brings its middle there
                        let grip = *sh.grip.get_or_insert(if thumb.x_range().contains(p.x) { p.x - thumb.left() } else { long / 2.0 });
                        let part = ((p.x - grip - track.left()) / free).clamp(0.0, 1.0);
                        next = Span { from: part as f64 * span.room(), ..next }.kept();
                    }
                } else {
                    sh.grip = None;
                }
                ui.painter().rect_filled(track, CornerRadius::same(3), Color32::from_rgb(0x1a, 0x1a, 0x1d));
                let lit = sh.grip.is_some() || resp.hovered();
                ui.painter().rect_filled(thumb, CornerRadius::same(3), if lit { Color32::from_rgb(0x74, 0x74, 0x7c) } else { Color32::from_rgb(0x4c, 0x4c, 0x52) });
            } else {
                sh.grip = None;
            }
        }

        // the row of buttons: play and the time, the tools, and at the right what is done
        // with the whole recording
        let button = |ui: &mut Ui, c: Pos2, id: &str, glyph: &str, enabled: bool, tip: &str| -> bool {
            round_icon_button(ui, Rect::from_center_size(c, vec2(32.0, 32.0)), Id::new(id), glyph, 18.0, false, None, enabled).on_hover_text(tip).clicked()
        };
        let group = |ui: &mut Ui, left: f32, n: usize| -> Rect {
            let r = Rect::from_min_size(pos2(left, row_y - 23.0), vec2(14.0 + 34.0 * n as f32, 46.0));
            ui.painter().rect_filled(r, CornerRadius::same(12), PILL);
            ui.painter().rect_stroke(r, CornerRadius::same(12), Stroke::new(1.0, Color32::from_rgb(0x30, 0x30, 0x34)), StrokeKind::Inside);
            r
        };
        let words = match &sh.saving {
            Some(saving) => {
                let (done, total) = (saving.job.done.load(Ordering::Relaxed), saving.job.total.load(Ordering::Relaxed));
                format!("{} {}%", tr("Saving the recording…"), if total > 0 { (done * 100 / total).min(100) } else { 0 })
            }
            None => format!("{} / {}", tenths(at, scale), tenths(length, scale)),
        };
        let words = painter.layout_no_wrap(words, regular(13.0), TEXT);

        // the scissors and the bin act on the note that is chosen, or else on the parts
        let note = match sh.picked {
            Some(Pick::Note(id)) => Some(id),
            _ => None,
        };
        let piece = match sh.picked {
            Some(Pick::Sound(i)) => Some(i),
            _ => None,
        };
        let in_note = note.filter(|id| sh.edit.notes.get(*id).is_some_and(|n| n.span.0 <= cut_at && cut_at < n.span.1));
        // while something is written they have nothing to do, and Cancel takes their place
        let mut tools_right = area.left();
        if !saving {
            // the sound has a button of its own, where there is sound
            let tools = group(ui, area.left() + 12.0, if heard { 6 } else { 5 });
            tools_right = tools.right();
            let can_split = !framing
                && match (in_note, piece) {
                    (Some(id), _) => sh.edit.notes.splits(id, cut_at),
                    (None, Some(_)) => sh.edit.hush.clone().split(cut_at),
                    (None, None) => sh.edit.parts.clone().split(cut_at),
                };
            if button(ui, pos2(tools.left() + 24.0, row_y), "video-split", ic::SCISSORS, can_split, tr("Cut in Two Here (S)")) {
                split = true;
            }
            let can_remove = !framing
                && sh.picked.is_some_and(|what| match what {
                    Pick::Note(_) => true,
                    Pick::Part(_) => sh.edit.parts.list().len() > 1,
                    Pick::Sound(i) => !sh.edit.hush.muted(i),
                });
            let hint = if note.is_some() {
                tr("Remove the Note (Delete)")
            } else if piece.is_some() {
                tr("Mute the Piece of Sound (Delete)")
            } else {
                tr("Take the Part Out (Delete)")
            };
            if button(ui, pos2(tools.left() + 58.0, row_y), "video-remove", ic::TRASH, can_remove, hint) {
                remove = true;
            }
            // the frame that is kept of the pictures is set on the picture itself
            let crop = Rect::from_center_size(pos2(tools.left() + 92.0, row_y), vec2(32.0, 32.0));
            if round_icon_button(ui, crop, Id::new("video-crop"), ic::CROP, 18.0, framing, None, true).on_hover_text(tr("Crop")).clicked() || sh.ask == Some(Ask::Crop) {
                event = Some(Event::Crop);
            }
            // how fast the part that is chosen, or the one the recording stands in, is played
            let part = sh.paced_part();
            let rate = part.map_or(100, |i| sh.edit.parts.rate(i));
            let pace = Rect::from_center_size(pos2(tools.left() + 126.0, row_y), vec2(34.0, 32.0));
            let resp = ui.interact(pace, Id::new("video-speed"), if part.is_some() && !framing { Sense::click() } else { Sense::hover() }).on_hover_text(tr("Speed of the Part"));
            if resp.hovered() && part.is_some() && !framing {
                painter.rect_filled(pace, CornerRadius::same(16), Color32::from_white_alpha(18));
            }
            let colour = if part.is_none() || framing { DIM.gamma_multiply(0.5) } else if rate == 100 { TEXT } else { ACCENT };
            painter.text(pace.center(), Align2::CENTER_CENTER, times(rate), bold(12.5), colour);
            if resp.clicked() || (sh.ask == Some(Ask::Speed) && part.is_some()) {
                event = Some(Event::SpeedMenu(pos2(tools.left(), tools.top() - 6.0)));
            }
            // what is made of the mouse pointer in that part: a light on it, the picture
            // larger around it. Only a recording that says where its pointer is has this
            let follow = part.filter(|_| sh.trail.is_some()).map(|i| sh.edit.parts.follow(i));
            let hint = if sh.trail.is_some() { tr("Pointer: Highlight and Zoom") } else { tr("This recording does not say where the pointer is: only recordings made with this version or a later one do") };
            let pointer = Rect::from_center_size(pos2(tools.left() + 160.0, row_y), vec2(32.0, 32.0));
            let on = follow.is_some_and(|f| f != Follow::default());
            if round_icon_button(ui, pointer, Id::new("video-pointer"), ic::CURSOR_CLICK, 18.0, on, None, follow.is_some() && !framing).on_hover_text(hint).clicked() || (sh.ask == Some(Ask::Pointer) && follow.is_some()) {
                event = Some(Event::PointerMenu(pos2(tools.left(), tools.top() - 6.0)));
            }
            // which of the sound is heard: the piece that is chosen, or the one the recording
            // stands in, muted or not, and the whole sound on or off
            if heard {
                let hushed = sh.edit.hush.off() || sh.heard_piece().is_some_and(|i| sh.edit.hush.muted(i));
                let glyph = if hushed { ic::SPEAKER_SLASH } else { ic::SPEAKER_HIGH };
                let at = Rect::from_center_size(pos2(tools.left() + 194.0, row_y), vec2(32.0, 32.0));
                if round_icon_button(ui, at, Id::new("video-sound"), glyph, 18.0, sh.edit.hush.hushes(), None, !framing).on_hover_text(tr("Sound: Mute and Cut (M)")).clicked() || sh.ask == Some(Ask::Sound) {
                    event = Some(Event::SoundMenu(pos2(tools.left(), tools.top() - 6.0)));
                }
            }
            sh.ask = None;
        }

        // the time stands right after the tools, and play in the middle of the row, as far
        // as the time at its left and the steps back at its right leave it room: where the
        // row has none, the length of the recording goes first, then the time it stands at
        let words_at = tools_right + if saving { 16.0 } else { 14.0 };
        // the two glasses that draw the time line longer and shorter stand before the steps
        // back, where the row has room for them beside play (Ctrl and the wheel do the same)
        let glasses = area.right() - 12.0 - 116.0 - 8.0 - 82.0 - 10.0 - 40.0 >= tools_right + 12.0;
        let right = area.right() - 12.0 - 116.0 - if glasses { 8.0 + 82.0 } else { 0.0 } - 10.0;
        let room = right - 40.0 - 12.0 - words_at;
        let mut words = words;
        if !saving && words.size().x > room {
            words = painter.layout_no_wrap(tenths(at, scale), regular(13.0), TEXT);
            if words.size().x > room {
                words = painter.layout_no_wrap(String::new(), regular(13.0), TEXT);
            }
        }
        let after = if words.size().x > 0.0 { words_at + words.size().x + 12.0 } else { tools_right + 12.0 };
        let left = (area.center().x - 20.0).min(right - 40.0).max(after);
        let (glyph, hint) = if playing { (ic::PAUSE, tr("Pause")) } else { (ic::PLAY, tr("Play")) };
        if round_icon_button(ui, Rect::from_center_size(pos2(left + 20.0, row_y), vec2(40.0, 40.0)), Id::new("video-play"), glyph, 18.0, false, Some(ACCENT), !saving).on_hover_text(hint).clicked() {
            (toggle, sh.show) = (true, true);
        }
        painter.galley(pos2(words_at, row_y - words.size().y / 2.0), words, TEXT);

        // at the right what a picture has there: a step back, a step forward again, and the
        // bin that takes away all that is drawn. Saving and the list of what can be made of
        // the recording are in the panel at the left, where a picture has them
        let history = group(ui, area.right() - 12.0 - 116.0, 3);
        if button(ui, pos2(history.left() + 24.0, row_y), "video-undo", ic::ARROW_U_UP_LEFT, !saving && !framing && sh.steps.can_undo(), tr("Undo (Ctrl+Z)")) {
            undo = true;
        }
        if button(ui, pos2(history.left() + 58.0, row_y), "video-redo", ic::ARROW_U_UP_RIGHT, !saving && !framing && sh.steps.can_redo(), tr("Redo (Ctrl+Shift+Z)")) {
            redo = true;
        }
        let clear = button(ui, pos2(history.left() + 92.0, row_y), "video-clear", ic::TRASH, !saving && !framing && !sh.edit.notes.is_empty(), tr("Clear all annotations"));
        // beside them the time line is made longer, until every picture has its mark, and
        // shorter again: around where the recording stands, if that is in sight
        if glasses {
            let longer = group(ui, history.left() - 8.0 - 82.0, 2);
            let around = if span.sees(at) { span.x_of(at) } else { line.center().x };
            if button(ui, pos2(longer.left() + 24.0, row_y), "video-line-shorter", ic::MAGNIFYING_GLASS_MINUS, span.zoom > 1.0, tr("Time Line: Zoom Out (Ctrl+Wheel)")) {
                next = next.longer(0.5, around, most);
            }
            if button(ui, pos2(longer.left() + 58.0, row_y), "video-line-longer", ic::MAGNIFYING_GLASS_PLUS, span.zoom < most, tr("Time Line: Zoom In (Ctrl+Wheel)")) {
                next = next.longer(2.0, around, most);
            }
        }
        if (next.zoom, next.from) != sh.line {
            sh.line = (next.zoom, next.from);
            ctx.request_repaint();
        }
        // a window that only shows what it looks like opens the list by itself
        if std::mem::take(&mut sh.menu) {
            event = Some(Event::ExportMenu);
        }

        // what was asked for is done to the parts and the notes, then to the recording
        if !saving && !dubbing {
            let mute = mute && sh.wave.is_some();
            if split || remove || start_here || end_here || mute {
                let before = sh.edit.clone();
                let mut done = false;
                // a note that is cut in two stays chosen: it is the half from here on
                let mut keep = false;
                // and so does a piece of the sound
                let sound = matches!(sh.picked, Some(Pick::Sound(_)));
                if split {
                    match in_note {
                        Some(id) => keep = sh.edit.notes.split(id, cut_at),
                        None if sound => {
                            keep = sh.edit.hush.split(cut_at);
                            if keep {
                                sh.picked = sh.edit.hush.at(cut_at).map(Pick::Sound);
                            }
                        }
                        None => done |= sh.edit.parts.split(cut_at),
                    }
                    done |= keep;
                }
                // a piece of the sound is muted, or heard again: the one that is chosen, or
                // else the one the recording stands in
                if mute {
                    if let Some(i) = sh.heard_piece() {
                        let muted = sh.edit.hush.muted(i);
                        done |= sh.edit.hush.set_muted(i, !muted);
                        keep = true;
                    }
                }
                if remove {
                    match sh.picked {
                        Some(Pick::Note(id)) => {
                            // the editor holds the shape of a note that may be this one
                            if sh.edit.notes.remove(id) {
                                (done, sh.stale, keep) = (true, true, false);
                            }
                        }
                        Some(Pick::Part(i)) => done |= sh.edit.parts.remove(i),
                        // the sound of a piece is taken out, and the pictures stay
                        Some(Pick::Sound(i)) => {
                            done |= sh.edit.hush.set_muted(i, true);
                            keep = true;
                        }
                        None => {}
                    }
                }
                // the picture on the screen becomes the first one of its part, or the last
                if start_here {
                    done |= sh.edit.parts.start_here(cut_at);
                }
                if end_here {
                    let (came, next) = sh.player.as_ref().map_or((0, cut_at), |p| p.picture(cut_at));
                    done |= sh.edit.parts.end_here(if cut_at == came { next } else { cut_at });
                }
                if done {
                    sh.steps.remember(before);
                    sh.begun = None;
                    if !keep {
                        sh.pick(None);
                    }
                }
            }
            if clear {
                // every note goes, in one step that can be gone back on
                let before = sh.edit.clone();
                let all: Vec<u64> = sh.edit.notes.list().iter().map(|n| n.id).collect();
                let mut done = false;
                for id in all {
                    done |= sh.edit.notes.remove(id);
                }
                if done {
                    sh.steps.remember(before);
                    (sh.begun, sh.stale) = (None, true);
                    sh.pick(None);
                }
            }
            if undo || redo {
                sh.step(redo);
            }
            // where to is asked first; a recording nothing was done to is saved as it is
            if save && !framing && sh.saving.is_none() {
                event = Some(Self::ask(sh, None));
            }
        }
        // a voice is said anew: the keys and the buttons that play stop it, and the
        // recording goes nowhere else meanwhile
        if voice && !dubbing && let Some(e) = Self::begin_dub(sh) {
            event = Some(e);
        }
        if sh.dubbing.is_some() {
            if let Some(e) = sh.go_on_dubbing(&ctx, voices_dir.as_deref(), toggle, escape) {
                event = Some(e);
            }
            (toggle, go, step, released) = (false, None, 0, None);
        }
        // over the picture: the count, then what is going on and how it is stopped
        if let Some(d) = &sh.dubbing {
            let picture = Rect::from_min_max(pos2(area.left(), area.top() + STRIP), pos2(area.right(), band.top()));
            match &d.take {
                None => {
                    let left = COUNT.saturating_sub(d.counted.elapsed());
                    let what = if left.is_zero() { "…".to_string() } else { (left.as_secs() + 1).to_string() };
                    painter.circle_filled(picture.center(), 54.0, Color32::from_black_alpha(170));
                    painter.text(picture.center(), Align2::CENTER_CENTER, what, bold(48.0), TEXT);
                    let hint = if left.is_zero() { tr("Opening the microphone…") } else { tr("Get ready to speak. Esc gives up") };
                    painter.text(picture.center() + vec2(0.0, 76.0), Align2::CENTER_CENTER, hint, regular(14.0), TEXT);
                }
                Some(take) => {
                    let said = (take.pcm.len() / crate::sound::CHANNELS) as u64 * scale / crate::sound::RATE;
                    let words = trf("Recording the voice {}: Space stops, Esc gives up", &[&tenths(said, scale)]);
                    let galley = painter.layout_no_wrap(words, regular(13.0), TEXT);
                    let pill = Rect::from_center_size(pos2(picture.center().x, picture.top() + 24.0), vec2(galley.size().x + 44.0, 30.0));
                    painter.rect_filled(pill, CornerRadius::same(15), Color32::from_black_alpha(190));
                    let blink = (ctx.input(|i| i.time) * 2.0) as i64 % 2 == 0;
                    painter.circle_filled(pos2(pill.left() + 16.0, pill.center().y), 5.0, if blink { Color32::from_rgb(0xe5, 0x48, 0x4d) } else { Color32::from_rgb(0x70, 0x2a, 0x2c) });
                    painter.galley(pos2(pill.left() + 30.0, pill.center().y - galley.size().y / 2.0), galley, TEXT);
                }
            }
        }
        if let Some(player) = &sh.player {
            match &sh.dubbing {
                // the piece plays as it was recorded, and its own sound is not heard
                Some(d) => {
                    player.keep(&[d.span], &[]);
                    let mut quiet = sh.edit.hush.quiet();
                    quiet.push(d.span);
                    player.hush(&crate::cuts::merged(&quiet, length));
                }
                None => {
                    player.keep(&sh.edit.parts.merged(), &sh.edit.parts.pace());
                    player.hush(&sh.edit.hush.quiet());
                }
            }
            // a voice said over the piece before is not heard while it is said anew
            let mut dubbed = sh.dubbed();
            if let Some(d) = &sh.dubbing {
                dubbed.retain(|v| v.span.1 <= d.span.0 || v.span.0 >= d.span.1);
            }
            player.dub(&dubbed);
            if (sh.hold.is_some() || sh.saving.is_some()) && playing {
                player.pause();
            }
            if step != 0 {
                player.pause();
                player.step(step);
            }
            if let Some(to) = go {
                player.go_to(to);
            }
            // let go at the very end, the recording stays there and does not start over
            if released == Some(true) && player.place() < player.whole() {
                player.play();
            } else if toggle && sh.hold.is_none() && sh.saving.is_none() {
                if playing { player.pause() } else { player.play() }
            }
            if player.playing() {
                // the time line and the clock go on between two pictures of a still screen,
                // and a note comes and goes at its time
                // (a pixel of the line as it is drawn, which may be longer than its place)
                let pixels = (area.width() * ctx.pixels_per_point() * span.zoom as f32).max(1.0) as u64;
                // and the picture gets larger and moves with the pointer
                let most = if sh.edit.notes.is_empty() && sh.followed().is_empty() { 100 } else { 33 };
                ctx.request_repaint_after(std::time::Duration::from_millis((length * 1000 / scale / pixels).clamp(33, most)));
            }
        } else if let Some(to) = go {
            // a window that only shows what it looks like goes where it is sent all the same
            sh.pretend.0 = to;
        }
        event
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(n: f32) -> Shape {
        Shape::Line { a: [n, n], b: [n + 10.0, n], color: Color32::RED, width: 2.0 }
    }

    fn mark(n: f32) -> Shape {
        Shape::Number { pos: [n, n], radius: 10.0, color: Color32::BLACK, fill: Color32::WHITE, border: Color32::TRANSPARENT }
    }

    fn text(words: &str) -> Shape {
        Shape::Text { pos: [5.0, 5.0], text: words.into(), color: Color32::WHITE, size: 20.0, fill: Color32::TRANSPARENT, outline: Color32::TRANSPARENT, font: FontChoice::Sans, area: [0.0, 0.0], angle: 0.0 }
    }

    /// The editor of the picture as the window of a recording sees it: its shapes, which of
    /// them is chosen, and what it held before each step it remembered.
    #[derive(Default)]
    struct Sheet {
        shapes: Vec<Shape>,
        selected: Option<usize>,
        undo: Vec<Vec<Shape>>,
    }

    impl Sheet {
        /// One frame of the program: the editor and the notes are brought together.
        fn frame(&mut self, state: &mut State, changed: bool) -> bool {
            let steps = std::mem::take(&mut self.undo);
            state.exchange(steps, &mut self.shapes, &mut self.selected, changed)
        }

        /// What the editor does when something is drawn: it remembers a step, puts the shape
        /// on top and chooses it.
        fn draw(&mut self, state: &mut State, shape: Shape) -> bool {
            self.undo.push(self.shapes.clone());
            self.shapes.push(shape);
            self.selected = Some(self.shapes.len() - 1);
            self.frame(state, true)
        }
    }

    /// A window that shows what a recording looks like, standing at `seconds`, and the
    /// sheet of the editor as it is after the first frame: empty.
    fn window(seconds: u64) -> (State, Sheet) {
        let mut state = State::default();
        state.show_as("");
        go(&mut state, seconds);
        let mut sheet = Sheet { shapes: vec![line(99.0)], selected: Some(0), undo: Vec::new() };
        // what the editor held belongs to something else: it is not made a note of
        assert!(state.leaving());
        assert!(sheet.frame(&mut state, true));
        assert!(sheet.shapes.is_empty() && sheet.selected.is_none() && !state.leaving());
        (state, sheet)
    }

    fn go(state: &mut State, seconds: u64) {
        state.showing.as_mut().unwrap().pretend.0 = seconds * PRETEND_SCALE;
    }

    fn showing(state: &mut State) -> &mut Showing {
        state.showing.as_mut().unwrap()
    }

    /// When each note starts and ends, in seconds, and its row.
    fn strips(state: &State) -> Vec<(u64, u64, usize)> {
        state.showing.as_ref().unwrap().edit.notes.list().iter().map(|n| (n.span.0 / PRETEND_SCALE, n.span.1 / PRETEND_SCALE, n.row)).collect()
    }

    fn ids(state: &State) -> Vec<u64> {
        state.showing.as_ref().unwrap().edit.notes.list().iter().map(|n| n.id).collect()
    }

    #[test]
    fn every_shape_that_is_drawn_is_a_note_with_a_strip_of_its_own() {
        let (mut state, mut sheet) = window(10);
        // a line is drawn: a note from there on, and its strip is the one that is chosen
        assert!(!sheet.draw(&mut state, line(1.0)));
        assert_eq!(strips(&state), [(10, 13, 0)]);
        let id = ids(&state)[0];
        assert_eq!(showing(&mut state).picked, Some(Pick::Note(id)));
        assert!(showing(&mut state).changed());
        // a second one beside it: a strip in the row above, and the editor keeps its shapes
        assert!(!sheet.draw(&mut state, line(2.0)));
        assert_eq!(strips(&state), [(10, 13, 0), (10, 13, 1)]);
        assert!(!state.leaving() && sheet.shapes.len() == 2 && sheet.selected == Some(1));
        let id = ids(&state)[1];
        assert_eq!(showing(&mut state).picked, Some(Pick::Note(id)));
        // the recording goes on past them: the sheet is cleared, and nothing changes
        go(&mut state, 20);
        assert!(state.leaving());
        assert!(sheet.frame(&mut state, false));
        assert!(sheet.shapes.is_empty() && sheet.selected.is_none());
        // there something else is drawn: the first row is free again
        sheet.draw(&mut state, line(3.0));
        assert_eq!(strips(&state), [(10, 13, 0), (10, 13, 1), (20, 23, 0)]);
        // back on the first two: both are on the sheet again
        go(&mut state, 12);
        assert!(sheet.frame(&mut state, false));
        assert_eq!(sheet.shapes, [line(1.0), line(2.0)]);
        // every one is one step back, and the sheet follows
        for left in [2, 1, 0] {
            assert!(showing(&mut state).step(false));
            assert!(state.leaving());
            assert!(sheet.frame(&mut state, false));
            assert_eq!((strips(&state).len(), sheet.shapes.len()), (left, left.min(2)));
        }
        assert!(!showing(&mut state).step(false) && !showing(&mut state).changed());
        // and forward again
        for _ in 0..3 {
            assert!(showing(&mut state).step(true));
        }
        sheet.frame(&mut state, false);
        assert_eq!((strips(&state), sheet.shapes.len()), (vec![(10, 13, 0), (10, 13, 1), (20, 23, 0)], 2));
    }

    #[test]
    fn what_is_done_to_a_shape_is_one_step_however_long_it_takes() {
        let (mut state, mut sheet) = window(10);
        sheet.draw(&mut state, line(1.0));
        sheet.draw(&mut state, line(2.0));
        // the first is taken hold of: the editor remembers a step, and nothing comes of it yet
        sheet.undo.push(sheet.shapes.clone());
        assert!(!sheet.frame(&mut state, false));
        // then it is dragged, a frame at a time
        for n in [5.0, 6.0, 7.0] {
            sheet.shapes[0] = line(n);
            assert!(!sheet.frame(&mut state, true));
        }
        let list = showing(&mut state).edit.notes.list().to_vec();
        assert_eq!((list[0].shape.clone(), list[0].span.0 / PRETEND_SCALE, strips(&state).len()), (line(7.0), 10, 2));
        // one step back it is where it was
        assert!(showing(&mut state).step(false));
        sheet.frame(&mut state, false);
        assert_eq!(sheet.shapes, [line(1.0), line(2.0)]);
        // deleted on the picture, its note goes; one step back it is there again
        sheet.undo.push(sheet.shapes.clone());
        sheet.shapes.remove(0);
        assert!(!sheet.frame(&mut state, true));
        assert_eq!((strips(&state), sheet.shapes.clone()), (vec![(10, 13, 0)], vec![line(2.0)]));
        assert!(showing(&mut state).step(false));
        sheet.frame(&mut state, false);
        assert_eq!((strips(&state), sheet.shapes.clone()), (vec![(10, 13, 0), (10, 13, 1)], vec![line(1.0), line(2.0)]));
        // a strip moved on the time line is a step too, and what the editor remembered
        // before that is not gone back to in its place
        sheet.undo.push(sheet.shapes.clone());
        sheet.frame(&mut state, false);
        let id = ids(&state)[0];
        let sh = showing(&mut state);
        let before = sh.edit.clone();
        sh.edit.notes.place(id, 0, 11 * PRETEND_SCALE);
        sh.steps.remember(before);
        sh.begun = None;
        sheet.shapes[1] = line(8.0);
        sheet.frame(&mut state, true);
        assert!(showing(&mut state).step(false));
        assert_eq!(strips(&state)[0], (10, 13, 0));
    }

    #[test]
    fn a_text_that_is_only_begun_is_no_note() {
        let (mut state, mut sheet) = window(10);
        sheet.draw(&mut state, line(1.0));
        // the Text tool puts an empty text on the sheet, and the editor goes on holding it
        // for as long as nothing is written
        assert!(!sheet.draw(&mut state, text(" ")));
        for _ in 0..3 {
            assert!(!state.leaving() && !sheet.frame(&mut state, false));
        }
        assert_eq!((strips(&state).len(), sheet.shapes.len()), (1, 2));
        // given up, it leaves nothing, and no step to go back
        sheet.shapes.pop();
        sheet.selected = None;
        assert!(!sheet.frame(&mut state, true));
        assert!(showing(&mut state).step(false));
        assert!(strips(&state).is_empty() && !showing(&mut state).step(false));
        showing(&mut state).step(true);
        sheet.frame(&mut state, false);
        // written, it is a note from its first letter on, and one step back there is none
        sheet.draw(&mut state, text(""));
        sheet.shapes[1] = text("L");
        assert!(!sheet.frame(&mut state, true));
        sheet.shapes[1] = text("Look");
        assert!(!sheet.frame(&mut state, true));
        assert_eq!(strips(&state), [(10, 13, 0), (10, 13, 1)]);
        assert_eq!(showing(&mut state).edit.notes.list()[1].shape, text("Look"));
        assert!(showing(&mut state).step(false));
        sheet.frame(&mut state, false);
        assert_eq!((strips(&state), sheet.shapes.clone()), (vec![(10, 13, 0)], vec![line(1.0)]));
    }

    #[test]
    fn what_is_chosen_on_the_picture_is_chosen_on_the_time_line_and_the_other_way() {
        let (mut state, mut sheet) = window(10);
        sheet.draw(&mut state, line(1.0));
        sheet.draw(&mut state, line(2.0));
        go(&mut state, 30);
        sheet.frame(&mut state, false);
        sheet.draw(&mut state, line(3.0));
        go(&mut state, 11);
        sheet.frame(&mut state, false);
        let ids = ids(&state);
        // a shape is clicked on: its strip
        sheet.selected = Some(0);
        sheet.frame(&mut state, false);
        assert_eq!(showing(&mut state).picked, Some(Pick::Note(ids[0])));
        // another strip is clicked on: its shape, once what the editor was doing is finished
        showing(&mut state).pick(Some(Pick::Note(ids[1])));
        assert!(state.leaving());
        assert!(!sheet.frame(&mut state, false));
        assert_eq!(sheet.selected, Some(1));
        assert!(!state.leaving());
        // a part is clicked on, or nothing: no shape is chosen, so Delete is not its
        showing(&mut state).pick(Some(Pick::Part(0)));
        sheet.frame(&mut state, false);
        assert_eq!((sheet.selected, showing(&mut state).picked), (None, Some(Pick::Part(0))));
        // nothing is chosen on the picture: the part stays chosen
        sheet.frame(&mut state, false);
        assert_eq!(showing(&mut state).picked, Some(Pick::Part(0)));
        // the strip of a note that is not on the screen: chosen there when the recording
        // has gone to it
        showing(&mut state).pick(Some(Pick::Note(ids[2])));
        assert!(!sheet.frame(&mut state, false) && sheet.selected.is_none());
        go(&mut state, 31);
        assert!(sheet.frame(&mut state, false));
        assert_eq!((sheet.shapes.clone(), sheet.selected), (vec![line(3.0)], Some(0)));
        // the shape is let go of on the picture: its strip is too
        sheet.selected = None;
        sheet.frame(&mut state, false);
        assert_eq!(showing(&mut state).picked, None);
        // a choice that never comes to the screen is forgotten, and the editor left alone
        showing(&mut state).pick(Some(Pick::Note(ids[0])));
        for _ in 0..FOLLOW {
            sheet.frame(&mut state, false);
        }
        go(&mut state, 11);
        sheet.frame(&mut state, false);
        assert_eq!((sheet.shapes.len(), sheet.selected), (2, None));
        // a chosen shape stays chosen when another note comes on the screen beside it
        sheet.selected = Some(1);
        sheet.frame(&mut state, false);
        let sh = showing(&mut state);
        sh.edit.notes.place(ids[2], 2, 11 * PRETEND_SCALE);
        assert!(sheet.frame(&mut state, false));
        assert_eq!((sheet.shapes.len(), sheet.selected, showing(&mut state).picked), (3, Some(1), Some(Pick::Note(ids[1]))));
    }

    #[test]
    fn a_numbered_mark_keeps_its_number_when_the_one_before_it_is_gone() {
        let (mut state, mut sheet) = window(0);
        sheet.draw(&mut state, mark(1.0));
        go(&mut state, 2);
        sheet.frame(&mut state, false);
        sheet.draw(&mut state, mark(2.0));
        assert_eq!((strips(&state), sheet.shapes.len()), (vec![(0, 3, 0), (2, 5, 1)], 2));
        // at four seconds only the second is seen, and it is still the second on the sheet
        go(&mut state, 4);
        assert!(sheet.frame(&mut state, false));
        assert!(sheet.shapes.len() == 2 && sheet.shapes[1] == mark(2.0) && sheet.shapes[0] != mark(1.0));
        assert!(!state.leaving());
        // and in what is drawn on the pictures of the file
        let flat = showing(&mut state).edit.notes.flat();
        assert_eq!(flat.iter().map(|(span, shapes)| (span.0 / PRETEND_SCALE, span.1 / PRETEND_SCALE, shapes.len())).collect::<Vec<_>>(), [(0, 2, 2), (2, 3, 2), (3, 5, 2)]);
    }

    #[test]
    fn a_voice_is_only_ever_read_from_a_file_of_the_folder_of_the_voices() {
        assert!(voice_name("voice-1765300000-3.skrv"));
        for name in ["", ".skrv", "../voice.skrv", "/etc/passwd", "a/b", "a\\b", "voice 1.skrv"] {
            assert!(!voice_name(name), "{name}");
        }
        // a project that names a file elsewhere keeps its pieces, without that voice
        let (mut state, _) = window(0);
        let sh = showing(&mut state);
        assert!(sh.edit.hush.split(10 * PRETEND_SCALE) && sh.edit.hush.set_voice(1, Some(Dub { name: "voice-1-1.skrv".into(), at: 10 * PRETEND_SCALE })));
        let kept = state.kept().unwrap().replace("voice-1-1.skrv", "../../x");
        let (mut again, _) = window(0);
        assert!(again.restore(&kept));
        let hush = &showing(&mut again).edit.hush;
        assert!(hush.cuts() == [10 * PRETEND_SCALE] && hush.voice(1).is_none());
    }

    #[test]
    fn what_is_done_to_a_recording_is_kept_and_done_to_it_again() {
        let (mut state, mut sheet) = window(0);
        // as it was opened it is written once, and not again while nothing is done
        let first = state.kept().expect("a recording that was not kept yet");
        assert!(state.kept().is_none());
        // two marks, the first cut in two; a part cut out and one played faster; a frame
        sheet.draw(&mut state, mark(1.0));
        go(&mut state, 2);
        sheet.frame(&mut state, false);
        sheet.draw(&mut state, mark(2.0));
        sheet.draw(&mut state, text("say \"it\""));
        let sh = showing(&mut state);
        let halved = sh.edit.notes.list()[0].id;
        assert!(sh.edit.notes.split(halved, PRETEND_SCALE));
        for at in [20, 30, 50] {
            assert!(sh.edit.parts.split(at * PRETEND_SCALE));
        }
        assert!(sh.edit.parts.remove(1) && sh.edit.parts.set_rate(1, 200));
        assert!(sh.edit.parts.set_follow(0, Follow { light: true, zoom: 100 }) && sh.edit.parts.set_follow(2, Follow { light: false, zoom: 300 }));
        sh.edit.crop = framed(Some([10, 20, 301, 201]), sh.size);
        // and the sound cut in three pieces, the middle one muted
        assert!(sh.edit.hush.split(10 * PRETEND_SCALE) && sh.edit.hush.split(15 * PRETEND_SCALE) && sh.edit.hush.set_muted(1, true));
        // and a voice said anew over the last piece
        assert!(sh.edit.hush.set_voice(2, Some(Dub { name: "voice-1-2.skrv".into(), at: 15 * PRETEND_SCALE })));
        let before = sh.edit.clone();
        // nothing while the pointer holds something on the time line
        sh.hold = Some(Hold::Place { playing: false });
        assert!(state.kept().is_none());
        showing(&mut state).hold = None;
        let kept = state.kept().expect("what was done since");
        assert!(kept != first && state.kept().is_none());

        // the same recording, opened anew, is as it was left: nothing to go back on,
        // nothing to keep, and the editor is given what is drawn
        let (mut again, mut sheet) = window(0);
        assert!(again.restore(&kept));
        let sh = showing(&mut again);
        assert!(sh.edit.parts == before.parts && sh.edit.crop == before.crop && sh.edit.hush == before.hush && !sh.steps.can_undo() && sh.changed());
        let of = |e: &Edit| e.notes.list().iter().map(|n| (n.span, n.row, n.shape.clone())).collect::<Vec<_>>();
        assert_eq!(of(&sh.edit), of(&before));
        // the halves of the first mark are one mark still: the second is the second
        let origins = |e: &Edit| e.notes.list().iter().map(|n| n.origin == e.notes.list()[0].origin).collect::<Vec<_>>();
        assert_eq!(origins(&sh.edit), origins(&before));
        assert!(again.kept().is_none());
        assert!(sheet.frame(&mut again, false) && !sheet.shapes.is_empty());

        // a project that is damaged, or of a recording of another length or with other
        // pictures, leaves the recording as it was opened
        let (mut other, _) = window(0);
        // one that was written before anything was made of the pointer says nothing of it
        let (mut older, _) = window(0);
        let from = kept.find("\"follow\":").unwrap();
        let old = format!("{}{}", &kept[..from], &kept[kept[from..].find("\"crop\"").unwrap() + from..]);
        assert!(older.restore(&old));
        let sh = showing(&mut older);
        assert!(sh.edit.parts.list() == before.parts.list() && sh.edit.parts.followed().is_empty() && sh.edit.parts.rate(1) == 200);
        // and one written before the sound had a lane of its own has all of it heard
        let (mut older, _) = window(0);
        let from = kept.find("\"sound\":").unwrap();
        let old = format!("{}{}", &kept[..from], &kept[kept[from..].find("\n\"notes\"").unwrap() + from..]);
        assert!(older.restore(&old));
        assert!(!showing(&mut older).edit.hush.hushes());
        for damaged in [kept.replace("\"follow\":[[1,100],", "\"follow\":["), kept.replace("\"follow\":[[1,100]", "\"follow\":[[2,100]"), kept.replace("[0,300]", "[0,250]"), kept.replace("\"length\":", "\"length\":1"), kept.replace("\"size\":[", "\"size\":[1"), kept.replace("\"parts\":[[0,", "\"parts\":[[7,7,100],[0,"), kept.replace("\"t\":\"text\"", "\"t\":\"none\""), kept.replace("\"muted\":[0,1,0]", "\"muted\":[0,1]"), kept.replace("\"off\":0", "\"off\":2"), kept[..kept.len() / 2].to_string(), String::new()] {
            assert!(!other.restore(&damaged), "{damaged}");
            assert!(!showing(&mut other).changed());
        }
    }

    #[test]
    fn a_recording_that_leaves_the_window_leaves_what_was_not_kept_yet() {
        // nothing of a recording nobody keeps
        let (mut state, mut sheet) = window(0);
        sheet.draw(&mut state, line(1.0));
        state.close();
        assert!(state.parting().is_none());
        // nothing of one that was kept as it is
        let (mut state, mut sheet) = window(0);
        sheet.draw(&mut state, line(1.0));
        let serial = state.serial();
        let kept = state.kept().unwrap();
        state.close();
        assert!(state.parting().is_none());
        // and what was done since of one that was changed after it was kept
        let (mut state, mut sheet) = window(0);
        let serial_now = state.serial();
        assert!(state.restore(&kept) && serial_now != serial);
        sheet.frame(&mut state, false);
        go(&mut state, 5);
        sheet.frame(&mut state, false);
        sheet.draw(&mut state, line(2.0));
        state.close();
        let (of, left) = state.parting().expect("what was drawn last");
        assert!(of == serial_now && left != kept && state.parting().is_none());
        let (mut again, _) = window(0);
        assert!(again.restore(&left));
        assert_eq!(showing(&mut again).edit.notes.list().len(), 2);
    }

    #[test]
    fn what_the_editor_holds_of_a_note_that_is_gone_is_not_put_back() {
        let (mut state, mut sheet) = window(81);
        // near the end a note has the room that is there, and is seen where it is drawn
        go(&mut state, 83);
        sheet.frame(&mut state, false);
        assert!(!sheet.draw(&mut state, line(1.0)));
        assert_eq!(strips(&state), [(82, 83, 0)]);
        sheet.draw(&mut state, line(2.0));
        // a note taken out on the time line while its shape is on the sheet leaves the sheet
        let id = ids(&state)[0];
        let sh = showing(&mut state);
        assert!(sh.edit.notes.remove(id));
        sh.stale = true;
        assert!(sheet.frame(&mut state, true));
        assert_eq!((sheet.shapes.clone(), strips(&state)), (vec![line(2.0)], vec![(82, 83, 0)]));
        // another recording in the window: what the sheet holds is not laid on it
        let was = state.serial();
        state.show_as("");
        assert!(state.serial() != was && state.leaving());
        assert!(sheet.frame(&mut state, true));
        assert!(sheet.shapes.is_empty() && strips(&state).is_empty());
    }

    #[test]
    fn the_colour_picker_is_given_the_colour_of_the_picture_on_the_screen() {
        let (mut state, _) = window(1);
        assert_eq!(state.colour_at(0.5, 0.5), None);
        let pixels = (0..4 * 2).map(|i| Color32::from_gray(i as u8 * 10)).collect();
        state.showing.as_mut().unwrap().pixels = Some(std::sync::Arc::new(egui::ColorImage::new([4, 2], pixels)));
        assert_eq!(state.colour_at(0.0, 0.0), Some(Color32::from_gray(0)));
        assert_eq!(state.colour_at(0.6, 0.6), Some(Color32::from_gray(60)));
        // the far edge is the last pixel, not one past it
        assert_eq!(state.colour_at(1.0, 1.0), Some(Color32::from_gray(70)));
    }

    #[test]
    fn a_frame_set_by_the_editor_is_kept_inside_the_picture_on_even_pixels() {
        let size = [1280, 720];
        assert_eq!(framed(None, size), None);
        assert_eq!(framed(Some([0, 0, 1280, 720]), size), None);
        assert_eq!(framed(Some([100, 50, 400, 300]), size), Some([100, 50, 400, 300]));
        // odd edges go inward to even ones
        assert_eq!(framed(Some([101, 51, 400, 300]), size), Some([102, 52, 398, 298]));
        assert_eq!(framed(Some([100, 50, 401, 301]), size), Some([100, 50, 400, 300]));
        // what reaches out of the picture is cut off, and what is left of nearly all of it is all
        assert_eq!(framed(Some([-40, -30, 400, 300]), size), Some([0, 0, 360, 270]));
        assert_eq!(framed(Some([1000, 600, 900, 900]), size), Some([1000, 600, 280, 120]));
        assert_eq!(framed(Some([-5, -5, 2000, 2000]), size), None);
        // no smaller than a frame may be, and still inside
        assert_eq!(framed(Some([100, 50, 3, 3]), size), Some([100, 50, 32, 32]));
        assert_eq!(framed(Some([1275, 715, 5, 5]), size), Some([1248, 688, 32, 32]));
        assert_eq!(framed(Some([5000, 5000, 10, 10]), size), Some([1248, 688, 32, 32]));
        // a picture with an odd side, and one too small to be framed
        assert_eq!(framed(Some([0, 0, 641, 361]), [641, 361]), None);
        assert_eq!(framed(Some([2, 2, 10, 10]), [20, 20]), None);
    }

    #[test]
    fn the_frame_is_a_step_of_the_recording_and_comes_back_to_the_editor() {
        let (mut state, _) = window(5);
        let size = showing(&mut state).size;
        let mut frame = None;
        // nothing set: nothing given, nothing to save
        assert!(!state.crop(&mut frame) && frame.is_none() && !showing(&mut state).changed());
        // the editor sets one: it is the recording's, on even pixels, and a step
        frame = Some([101, 50, 400, 300]);
        assert!(state.crop(&mut frame));
        assert_eq!((frame, showing(&mut state).edit.crop), (Some([102, 50, 398, 300]), Some([102, 50, 398, 298 + 2])));
        assert!(showing(&mut state).changed() && showing(&mut state).steps.can_undo());
        // as it is, frame after frame, nothing more happens
        assert!(!state.crop(&mut frame) && !state.crop(&mut frame));
        let sizes = state.export_sizes();
        assert_eq!(sizes[0], [398, 300]);
        // a step back: the editor is given the whole picture again, and that is no new step
        assert!(showing(&mut state).step(false));
        assert!(state.crop(&mut frame) && frame.is_none());
        assert!(!showing(&mut state).steps.can_undo() && showing(&mut state).steps.can_redo());
        assert!(showing(&mut state).step(true));
        assert!(state.crop(&mut frame) && frame == Some([102, 50, 398, 300]));
        // the whole picture set again is no frame, and a step too
        frame = Some([0, 0, size[0] as i32, size[1] as i32]);
        assert!(state.crop(&mut frame) && frame.is_none() && showing(&mut state).edit.crop.is_none());
        assert!(!showing(&mut state).changed());
        assert!(showing(&mut state).step(false) && state.crop(&mut frame) && frame.is_some());
        // a tiny frame near the corner is made as large as a frame may be
        frame = Some([size[0] as i32 - 4, 0, 4, 4]);
        state.crop(&mut frame);
        assert_eq!(frame, Some([(size[0] & !1) as i32 - 32, 0, 32, 32]));
        // only its own size is offered then: a third of it is too small for the encoder
        assert_eq!(state.export_sizes(), [[32, 32], [24, 24], [16, 16]]);
    }

    #[test]
    fn a_part_is_given_a_pace_and_shows_it() {
        let (mut state, _) = window(5);
        assert_eq!((state.speed(), state.speeds().len()), (Some(100), 6));
        // the part the recording stands in, while none is chosen
        showing(&mut state).edit.parts.split(20 * PRETEND_SCALE);
        state.set_speed(200);
        assert_eq!(showing(&mut state).edit.parts.pace(), [((0, 20 * PRETEND_SCALE), 200)]);
        assert!(showing(&mut state).changed() && showing(&mut state).steps.can_undo());
        // the one that is chosen, wherever the recording stands
        showing(&mut state).picked = Some(Pick::Part(1));
        assert_eq!(state.speed(), Some(100));
        state.set_speed(50);
        assert_eq!((showing(&mut state).edit.parts.rate(0), showing(&mut state).edit.parts.rate(1), state.speed()), (200, 50, Some(50)));
        // the same pace again is no step; a step back takes the last one away
        let steps = |state: &mut State| {
            let mut n = 0;
            while showing(state).step(false) {
                n += 1;
            }
            n
        };
        state.set_speed(50);
        assert!(showing(&mut state).step(false));
        assert_eq!((showing(&mut state).edit.parts.rate(0), showing(&mut state).edit.parts.rate(1)), (200, 100));
        assert_eq!(steps(&mut state), 1);
        assert!(!showing(&mut state).changed());
        // where nothing is kept there is no part to set
        showing(&mut state).edit.parts.split(20 * PRETEND_SCALE);
        showing(&mut state).edit.parts.remove(0);
        showing(&mut state).picked = None;
        assert_eq!(state.speed(), None);
        state.set_speed(400);
        assert!(showing(&mut state).edit.parts.pace().is_empty());
        assert_eq!((times(100), times(200), times(50), times(75), times(150), times(400)), ("1×".into(), "2×".into(), "0.5×".into(), "0.75×".into(), "1.5×".into(), "4×".into()));
    }

    #[test]
    fn something_is_made_of_the_pointer_only_where_the_recording_says_where_it_is() {
        let (mut state, _) = window(0);
        // a recording that says nothing of its pointer: nothing to set, nothing to save
        assert_eq!(state.pointer(), None);
        state.set_pointer(true, 200);
        let sh = showing(&mut state);
        assert!(!sh.changed() && !sh.steps.can_undo() && sh.followed().is_empty());
        // even if its project says something was: that is of another file
        sh.edit.parts.set_follow(0, Follow { light: true, zoom: 200 });
        assert!(!sh.changed() && sh.change(None).follow.is_empty());
        sh.edit.parts.set_follow(0, Follow::default());
        // one that does
        sh.trail = Some(Trail::new(vec![0], vec![Some((5, 5))]));
        assert_eq!(state.pointer(), Some((false, 100)));
        state.set_pointer(true, 200);
        assert_eq!(state.pointer(), Some((true, 200)));
        // a size that is not offered is not taken, and what is set again is no step
        state.set_pointer(true, 170);
        state.set_pointer(true, 200);
        let sh = showing(&mut state);
        assert!(sh.changed() && sh.steps.can_undo());
        assert_eq!(sh.change(None).follow, [Followed { part: (0, 83 * PRETEND_SCALE), light: true, zoom: 200, joins: (false, false) }]);
        // it is of the part that is chosen, or of the one the recording stands in
        assert!(sh.edit.parts.split(40 * PRETEND_SCALE));
        sh.picked = Some(Pick::Part(1));
        state.set_pointer(false, 100);
        assert_eq!(state.pointer(), Some((false, 100)));
        showing(&mut state).picked = None;
        assert_eq!(state.pointer(), Some((true, 200)));
        // one step back for each change
        let sh = showing(&mut state);
        assert!(sh.step(false));
        assert_eq!(sh.followed().len(), 2);
        assert!(sh.step(false) && !sh.step(false));
        assert!(sh.followed().is_empty() && !sh.changed());
    }

    #[test]
    fn the_time_line_grows_by_a_row_for_notes_that_are_seen_together() {
        assert_eq!((row_height(1), row_height(4), band(1, false, false)), (NOTES, NOTES, 8.0 + RULER + NOTES + 5.0 + LANE + 10.0));
        assert_eq!(band(3, false, false) - band(1, false, false), 2.0 * NOTES);
        // the wave of the sound has a lane of its own
        assert_eq!(band(3, true, true) - band(3, true, false), 4.0 + HEARD);
        // with many rows they are made lower, and never too low to take hold of
        assert!(band(6, false, false) == band(4, false, false) && row_height(12) >= 16.0);
        // and the bar of a line that is longer than its place has room under them
        assert_eq!(band(2, true, false) - band(2, false, false), BAR);
        let (mut state, mut sheet) = window(10);
        let one = state.bottom();
        sheet.draw(&mut state, line(1.0));
        assert_eq!(state.bottom(), one);
        sheet.draw(&mut state, line(2.0));
        assert_eq!(state.bottom(), one + NOTES);
        // what the program shows of it has three rows
        state.show_as("notes");
        assert_eq!(showing(&mut state).rows(), 3);
    }

    #[test]
    fn the_time_line_is_drawn_longer_until_every_picture_has_its_mark() {
        // ten seconds of thirty pictures each, on a line of 600 points from 100 on
        let (length, grid) = (300_000u64, 1000u64);
        let most = Span::most(600.0, length, grid);
        assert_eq!(most, 6.0);
        let whole = Span::new(100.0, 600.0, length, (1.0, 0.0), most);
        assert_eq!((whole.x_of(0), whole.x_of(150_000), whole.x_of(length)), (100.0, 400.0, 700.0));
        assert_eq!((whole.time_of(100.0), whole.time_of(400.0), whole.time_of(900.0), whole.time_of(0.0)), (0, 150_000, length, 0));
        assert_eq!(whole.room(), 0.0);
        // twice as long around a place: the time there stays there
        let twice = whole.longer(2.0, 250.0, most);
        assert_eq!((twice.zoom, twice.from), (2.0, 150.0));
        assert_eq!((twice.time_of(250.0), twice.x_of(75_000)), (75_000, 250.0));
        assert!(twice.sees(75_000) && twice.sees(37_500) && !twice.sees(0) && !twice.sees(length));
        // as long as it gets: a picture every twelve points, and no longer
        let longest = twice.longer(100.0, 250.0, most);
        assert_eq!(longest.zoom, 6.0);
        assert_eq!(longest.time_of(250.0), 75_000);
        assert!((longest.x_of(76_000) - longest.x_of(75_000) - PICTURE).abs() < 0.01);
        // shorter again, it is not moved past its ends, and is whole at the end
        let back = longest.longer(0.25, 100.0, most);
        assert!(back.zoom == 1.5 && back.from >= 0.0 && back.from <= back.room());
        assert_eq!(longest.longer(0.01, 400.0, most), whole);
        // a recording that is short enough has every picture marked as it is
        assert_eq!(Span::most(600.0, 30_000, 1000), 1.0);
        assert_eq!(Span::new(0.0, 600.0, 30_000, (4.0, 900.0), 1.0), Span { left: 0.0, wide: 600.0, length: 30_000, zoom: 1.0, from: 0.0 });
        // what was set for a wider window is kept as far as it can be in a narrower one
        let narrow = Span::new(100.0, 300.0, length, (2.0, 550.0), Span::most(300.0, length, grid));
        assert_eq!((narrow.zoom, narrow.from), (2.0, 300.0));
    }

    #[test]
    fn the_time_line_goes_with_the_recording_when_it_leaves_what_is_in_sight() {
        let (length, most) = (300_000u64, 6.0);
        // three times as long, its first third in sight
        let line = Span::new(100.0, 600.0, length, (3.0, 0.0), most);
        assert!(line.sees(100_000) && !line.sees(101_000));
        // a time that is in sight leaves the line where it is
        assert_eq!(line.showing(50_000, true), line);
        // playing out at the right: the line turns its page, the time near the left end
        let paged = line.showing(101_000, true);
        assert!(paged.sees(101_000) && (paged.x_of(101_000) - 124.0).abs() < 0.01, "{paged:?}");
        // sent there while it stands: only as far as it needs to be in sight
        let nudged = line.showing(101_000, false);
        assert!((nudged.x_of(101_000) - 676.0).abs() < 0.01, "{nudged:?}");
        // back to the left of what is in sight, and to the very ends
        let back = paged.showing(50_000, false);
        assert!((back.x_of(50_000) - 124.0).abs() < 0.01, "{back:?}");
        assert_eq!(paged.showing(0, false).from, 0.0);
        assert_eq!(line.showing(length, true).from, line.room());
    }

    #[test]
    fn times_are_written_to_the_tenth_of_a_second() {
        assert_eq!(tenths(0, 30_000), "0:00.0");
        assert_eq!(tenths(54 * 30_000 + 29_999, 30_000), "0:54.9");
        assert_eq!(tenths(83 * 30_000, 30_000), "1:23.0");
        assert_eq!(tenths(3723 * 30_000 + 15_000, 30_000), "1:02:03.5");
    }

    #[test]
    fn the_times_along_the_line_leave_room_for_their_words() {
        // five seconds in 560 points, a minute, an hour
        assert_eq!(step_for(560.0 / 5.0), 1.0);
        assert_eq!(step_for(560.0 / 60.0), 10.0);
        assert_eq!(step_for(560.0 / 3600.0), 600.0);
        assert_eq!(step_for(2000.0), 0.1);
        assert_eq!(step_for(0.001), 3600.0);
    }

    #[test]
    fn a_gif_or_a_copy_is_offered_in_the_size_of_the_recording_and_smaller() {
        let (mut state, _) = window(5);
        let size = state.showing.as_ref().unwrap().size;
        let sizes = state.export_sizes();
        assert_eq!(sizes.len(), 4);
        assert_eq!(sizes[0], [size[0] as usize & !1, size[1] as usize & !1]);
        assert!(sizes.windows(2).all(|pair| pair[1][0] < pair[0][0] && pair[1][1] < pair[0][1]));
        assert!(sizes.iter().all(|s| s[0] % 2 == 0 && s[1] % 2 == 0));
        // a recording too small to be made smaller is offered once
        state.showing.as_mut().unwrap().size = [2, 2];
        assert_eq!(state.export_sizes(), [[2, 2]]);
        // a window that only shows what it looks like makes nothing, and none makes nothing
        let ctx = egui::Context::default();
        assert!(state.export(Export::Gif([2, 2])).is_none() && state.export(Export::Frame).is_none());
        assert!(state.save_to(&ctx, PathBuf::from("/nowhere/x"), Some(Export::Gif([2, 2]))).is_none() && state.save_to(&ctx, PathBuf::from("/nowhere/x"), None).is_none());
        assert!(state.showing.as_ref().unwrap().saving.is_none());
        state.close();
        assert!(state.export_sizes().is_empty() && state.export(Export::Copy([2, 2])).is_none());
    }

    #[test]
    fn what_is_made_of_a_recording_gets_a_name_that_is_free() {
        let dir = std::env::temp_dir().join(format!("skrinchik-export-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(free_file(&dir, "Recording 14-05-09", "gif"), dir.join("Recording 14-05-09.gif"));
        std::fs::write(dir.join("Recording 14-05-09.gif"), b"").unwrap();
        assert_eq!(free_file(&dir, "Recording 14-05-09", "gif"), dir.join("Recording 14-05-09 (2).gif"));
        std::fs::write(dir.join("Recording 14-05-09 (2).gif"), b"").unwrap();
        assert_eq!(free_file(&dir, "Recording 14-05-09", "gif"), dir.join("Recording 14-05-09 (3).gif"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
