//! A recording in the window: its picture where a screenshot's would be, under it the time
//! line with the notes drawn over the recording and the parts of it that are kept, and under
//! that the buttons to play it, to cut it in parts, to take parts out and to save what is
//! left as a new file. Only recordings made by this program are opened.
//!
//! What is drawn over the recording is drawn with the tools of the picture editor, on a clear
//! sheet of the recording's size that the editor holds in the place of a picture. Once a
//! frame the two are brought together (`exchange`): what the editor changed goes into the
//! note that is shown at that time, and when another note comes on the screen, the editor is
//! given the shapes of that one.

use crate::codec;
use crate::cuts::{Part, Parts, Steps};
use crate::i18n::{tr, trf};
use crate::movie::Unreadable;
use crate::notes::{Note, Notes};
use crate::overlay::Layer;
use crate::player::{Player, Unopened};
use crate::record_view::free_path;
use crate::render::{FontChoice, Shape};
use crate::trim::{Failed, Job, trim};
use crate::widgets::*;
use egui::{Align2, Color32, CornerRadius, Id, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, pos2, vec2};
use egui_phosphor::regular as ic;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};

/// Whether this system's version of the program plays recordings.
pub const AVAILABLE: bool = true;

#[derive(Default)]
pub struct State {
    showing: Option<Showing>,
    /// A recording to open as soon as the codec is on this computer.
    waiting: Option<PathBuf>,
}

/// What is done to a recording: the parts of it that are kept, and what is drawn over it.
#[derive(Clone)]
struct Edit {
    parts: Parts,
    notes: Notes,
}

impl Edit {
    /// The same parts and the same notes at the same times; what the notes show is not
    /// looked at.
    fn same_times(&self, other: &Edit) -> bool {
        self.parts == other.parts && self.notes.spans() == other.notes.spans()
    }
}

/// A lane of the time line.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Lane {
    Notes,
    Parts,
}

struct Showing {
    /// Another number for each recording that is shown: the editor of the picture knows by it
    /// that what it holds was drawn over another one.
    serial: u64,
    path: PathBuf,
    /// How large the pictures of the recording are.
    size: [u32; 2],
    /// None when the window only shows what it looks like, for the pictures of the program.
    player: Option<Player>,
    texture: Option<TextureHandle>,
    /// The picture on the screen, kept (not copied: the texture is made of the same one) for
    /// the colour picker to take colours from.
    pixels: Option<std::sync::Arc<egui::ColorImage>>,
    /// What the pointer holds on the time line.
    hold: Option<Hold>,
    /// Where the pointer last sent the recording, not to send it there again.
    sent: Option<u64>,
    /// What a window without a player shows: where it stands, its length, whether it plays.
    pretend: (u64, u64, bool),
    /// The step the times of the pictures are counted in: the parts start and end on it.
    grid: u64,
    /// The parts of the recording that are kept, and the notes drawn over it.
    edit: Edit,
    steps: Steps<Edit>,
    /// The part or the note that was clicked on: the one that Delete takes out.
    picked: Option<(Lane, usize)>,
    /// The note whose shapes the editor of the picture holds now.
    out: Option<usize>,
    /// The editor holds shapes of a state that is no more (after a step back, or when a note
    /// was taken out): they are not to be put into a note, and it is given the right ones.
    stale: bool,
    /// What there was before something was begun where no note is shown, until it is seen
    /// whether a note comes of it.
    begun: Option<Edit>,
    saving: Option<Saving>,
}

enum Hold {
    /// The recording follows the pointer; playing was on when it was taken hold of.
    Place { playing: bool },
    /// The start of a part or of a note (or its end) follows the pointer; all as it was
    /// before.
    Edge { lane: Lane, i: usize, end: bool, before: Edit },
    /// A whole note follows the pointer, which took it this far after its start.
    Whole { i: usize, grip: i64, before: Edit },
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
/// The time line above it: the times, and under them one lane for each thing that is laid
/// along the recording: what is drawn over it, and the parts of it that are kept.
const RULER: f32 = 24.0;
const NOTES: f32 = 30.0;
const LANE: f32 = 44.0;
/// All of it, with the room around the lanes and between them.
const BAND: f32 = 8.0 + RULER + NOTES + 5.0 + LANE + 10.0;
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

/// `0:03.2`, or `1:02:03.2` from an hour on: a time to the tenth of a second.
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

/// The name for the file a changed recording `path` goes to: the same name with a word that
/// says what it is, and no second such word when it is changed once more.
fn edited_name(path: &Path) -> String {
    let stem = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mark = trf("{} (Edited)", &[&""]);
    let base = stem.find(&mark).map_or(stem.as_str(), |i| &stem[..i]);
    trf("{} (Edited)", &[&base])
}

/// A text with nothing written in it yet: it is on the sheet only while it is being written.
fn blank(shape: &Shape) -> bool {
    matches!(shape, Shape::Text { text, .. } if text.trim().is_empty())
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
}

impl Showing {
    fn new(path: PathBuf, player: Option<Player>, size: [u32; 2], pretend: (u64, u64, bool), grid: u64, scale: u64) -> Showing {
        let length = player.as_ref().map_or(pretend.1, |p| p.whole());
        // no part and no note is shorter than a tenth of a second, or than one picture
        let least = (scale / 10).max(grid);
        let edit = Edit { parts: Parts::whole(length, least), notes: Notes::new(length, least) };
        Showing { serial: serial(), path, size, player, texture: None, pixels: None, hold: None, sent: None, pretend, grid, edit, steps: Steps::default(), picked: None, out: None, stale: true, begun: None, saving: None }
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

    /// Something is cut off or out, or drawn over the recording: there is a new recording
    /// to save.
    fn changed(&self) -> bool {
        self.edit.parts.cuts() || !self.edit.notes.is_empty()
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
        if self.open() { ROW + BAND } else { 0.0 }
    }

    /// How much of the top of the window the name of a recording takes.
    pub fn top(&self) -> f32 {
        if self.open() { STRIP } else { 0.0 }
    }

    /// The first picture of a recording that was opened has not come yet, or what is left of
    /// it is being written.
    pub fn busy(&self) -> bool {
        self.showing.as_ref().is_some_and(|s| (s.player.is_some() && s.texture.is_none()) || s.saving.as_ref().is_some_and(|v| v.pretend.is_none()))
    }

    /// Nothing is to be drawn over the recording now: it is being written.
    pub fn locked(&self) -> bool {
        self.showing.as_ref().is_some_and(|s| s.saving.is_some())
    }

    /// Which recording is on the screen: another number for each one that is shown.
    pub fn serial(&self) -> u64 {
        self.showing.as_ref().map_or(0, |s| s.serial)
    }

    /// How large the pictures of the recording are: the size of the sheet to draw on.
    pub fn size(&self) -> Option<[u32; 2]> {
        self.showing.as_ref().map(|s| s.size)
    }

    /// The note on the screen is not the one whose shapes the editor holds: they are about to
    /// be taken from it, and what it has begun with them is to be finished first.
    pub fn leaving(&self) -> bool {
        self.showing.as_ref().is_some_and(|s| s.stale || s.edit.notes.at(s.seen()) != s.out)
    }

    /// Stops the recording where it is: something is being drawn on its picture.
    pub fn pause(&self) {
        if let Some(p) = self.showing.as_ref().and_then(|s| s.player.as_ref()) {
            p.pause();
        }
    }

    /// Brings the editor of the picture and the notes together, once a frame. `shapes` is
    /// what the editor holds, `changed` whether it changed since the last time, and `steps`
    /// what it held before each change it remembered since then. They go into the note that
    /// is on the screen, or begin one where there is none. Says whether the editor was given
    /// other shapes (those of the note that is on the screen now), and what the user is to
    /// be told.
    pub fn exchange(&mut self, steps: Vec<Vec<Shape>>, shapes: &mut Vec<Shape>, changed: bool) -> (bool, Option<Event>) {
        let Some(sh) = self.showing.as_mut() else { return (false, None) };
        let (seen, scale) = (sh.seen(), sh.times().3);
        let (mut given, mut said) = (false, None);
        if !sh.stale {
            let stepped = !steps.is_empty();
            for before in steps {
                let mut was = sh.edit.clone();
                match sh.out {
                    Some(i) => {
                        was.notes.set_shapes(i, before);
                        sh.steps.remember(was);
                    }
                    // nothing is there yet to go back from
                    None => {
                        sh.begun.get_or_insert(was);
                    }
                }
            }
            if changed || stepped {
                match sh.out {
                    // a note with nothing on it is no note
                    Some(i) if shapes.is_empty() => {
                        sh.edit.notes.remove(i);
                        (sh.out, sh.picked, sh.stale) = (None, None, true);
                    }
                    Some(i) => sh.edit.notes.set_shapes(i, shapes.clone()),
                    // a text that is only begun makes no note until something is written
                    None if shapes.iter().any(|s| !blank(s)) => {
                        let before = sh.begun.take().unwrap_or_else(|| sh.edit.clone());
                        match sh.edit.notes.add(sh.snap(seen).min(seen), NOTE_SECONDS * scale, scale, shapes.clone()) {
                            Some(i) => {
                                sh.steps.remember(before);
                                sh.out = Some(i);
                            }
                            None => {
                                said = Some(Event::Toast(tr("There is no room for a note here: the next one starts at once").into()));
                                sh.stale = true;
                            }
                        }
                    }
                    None if shapes.is_empty() => sh.begun = None,
                    None => {}
                }
            }
        }
        let now = sh.edit.notes.at(seen);
        if sh.stale || now != sh.out {
            *shapes = now.map(|i| sh.edit.notes.list()[i].shapes.clone()).unwrap_or_default();
            (sh.out, sh.stale, sh.begun, given) = (now, false, None, true);
        }
        (given, said)
    }

    /// Paints the picture of the recording into `rect`, under what is drawn over it.
    pub fn picture(&mut self, painter: &egui::Painter, rect: Rect, ppp: f32) {
        let Some(sh) = self.showing.as_mut() else { return };
        if let Some(p) = &sh.player {
            p.set_view((rect.width() * ppp).round() as usize, (rect.height() * ppp).round() as usize);
        }
        if let Some(t) = &sh.texture {
            painter.image(t.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
    }

    /// The colour of the picture on the screen at a place in it: how far across and how far
    /// down, the whole being one.
    pub fn colour_at(&self, across: f32, down: f32) -> Option<Color32> {
        let image = self.showing.as_ref()?.pixels.as_ref()?;
        let [w, h] = image.size();
        let at = |part: f32, of: usize| ((part * of as f32) as usize).min(of.saturating_sub(1));
        image.pixels().get(at(down, h) * w + at(across, w)).copied()
    }

    /// Opens a recording to watch it.
    pub fn show(&mut self, ctx: &egui::Context, path: &Path) -> Option<Event> {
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
        self.showing = None;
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
    /// over it (`notes`) or with what is left being written (`saving`).
    pub fn show_as(&mut self, what: &str) {
        let second = PRETEND_SCALE;
        let sample = crate::sample::sample_image();
        let path = PathBuf::from(format!("{}.mp4", trf("Recording {}", &[&"14-05-09"])));
        let mut sh = Showing::new(path, None, [sample.width(), sample.height()], (27 * second, 83 * second, what == "playing"), second / 30, second);
        if matches!(what, "trim" | "saving") {
            for at in [9 * second + 8100, 22 * second, 31 * second, 58 * second] {
                sh.edit.parts.split(at);
            }
            sh.edit.parts.remove(0);
            sh.edit.parts.remove(1);
            sh.picked = (what == "trim").then_some((Lane::Parts, 1));
        }
        if what == "notes" {
            let red = Color32::from_rgb(0xe0, 0x1b, 0x24);
            let (w, h) = (sample.width() as f32, sample.height() as f32);
            let first = vec![
                Shape::Rect { a: [w * 0.58, h * 0.12], b: [w * 0.93, h * 0.62], color: red, width: 6.0, fill: Color32::TRANSPARENT, angle: 0.0 },
                Shape::Arrow { a: [w * 0.34, h * 0.72], b: [w * 0.56, h * 0.5], color: red, width: 8.0 },
                Shape::Number { pos: [w * 0.31, h * 0.75], radius: 22.0, color: Color32::BLACK, fill: Color32::from_rgb(0xf6, 0x61, 0x51), border: Color32::TRANSPARENT },
            ];
            let text = Shape::Text { pos: [w * 0.08, h * 0.08], text: tr("Image").to_string(), color: Color32::WHITE, size: 34.0, fill: red, outline: Color32::TRANSPARENT, font: FontChoice::Sans, area: [0.0, 0.0], angle: 0.0 };
            sh.edit.notes.put(Note { span: (20 * second, 34 * second), shapes: first });
            sh.edit.notes.put(Note { span: (47 * second, 58 * second), shapes: vec![text] });
            sh.edit.parts.split(66 * second);
            sh.edit.parts.split(72 * second);
            sh.edit.parts.remove(1);
            sh.picked = Some((Lane::Notes, 0));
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

    /// Looks whether what is being written is done: the new recording is shown then.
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
                let to = saving.to.clone();
                let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                // saved, whether or not it can be shown
                sh.saving = None;
                ctx.request_repaint();
                return self.show(ctx, &to).or(Some(Event::Toast(trf("Saved as {}", &[&name]))));
            }
            Ok(Err(Failed::Cancelled)) => None,
            Ok(Err(Failed::Other(why))) => Some(why),
            Err(mpsc::TryRecvError::Disconnected) => Some("the work was not finished".to_string()),
        };
        sh.saving = None;
        why.map(|why| Event::Toast(trf("Couldn't save the recording: {}", &[&why])))
    }

    /// Starts writing the parts of the recording that are kept, with what is drawn over
    /// them, to a new file beside it.
    fn save(sh: &mut Showing, ctx: &egui::Context) -> Option<Event> {
        let player = sh.player.as_ref()?;
        player.pause();
        let to = free_path(sh.path.parent()?, &edited_name(&sh.path));
        let job = Arc::new(Job::default());
        let (tx, done) = mpsc::channel();
        let work = {
            let (from, to, job, ctx, parts) = (sh.path.clone(), to.clone(), job.clone(), ctx.clone(), sh.edit.parts.merged());
            let (notes, [w, h]) = (sh.edit.notes.list().to_vec(), sh.size);
            move || {
                // each note as a picture of the recording's size, clear where nothing is drawn
                let layers: Vec<(Part, Layer)> = notes
                    .iter()
                    .filter_map(|n| {
                        let drawn = crate::render::annotate(&n.shapes, [0, 0, w as i32, h as i32], Color32::TRANSPARENT);
                        Some((n.span, Layer::new(drawn.data(), drawn.width() as usize, drawn.height() as usize)?))
                    })
                    .collect();
                let _ = tx.send(trim(&from, &to, &parts, &layers, &job).map(|_| ()));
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
        let sh = self.showing.as_mut()?;
        if let Some(player) = &sh.player {
            if let Some(frame) = player.take_frame() {
                let image = std::sync::Arc::new(egui::ColorImage::new(frame.size, frame.pixels));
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
        let (mut close, mut toggle, mut go): (bool, bool, Option<u64>) = (false, false, None);
        let (mut step, mut escape, mut save) = (0i64, false, false);
        let (mut split, mut remove, mut undo, mut redo) = (false, false, false, false);
        let (mut start_here, mut end_here) = (false, false);
        if !ctx.text_edit_focused() {
            // a key with Ctrl is taken before the same key without, and with Shift before
            // without: the plainer one would answer to both
            let (plain, command, shift) = (Modifiers::NONE, Modifiers::COMMAND, Modifiers::SHIFT);
            ctx.input_mut(|i| {
                escape = i.key_pressed(Key::Escape);
                if saving {
                    return;
                }
                toggle = i.key_pressed(Key::Space);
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
            });
        }
        // Esc gives up what was begun last: the writing, the choice of a part, the watching.
        // What was cut or drawn is not given up by a key that is pressed so easily: the
        // button does that
        if escape {
            if saving {
                sh.saving = None;
            } else if sh.picked.take().is_none() {
                if sh.changed() {
                    event = Some(Event::Toast(tr("The changes are not saved: the Close button gives them up").into()));
                } else {
                    close = true;
                }
            }
        }
        let saving = sh.saving.is_some();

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
        let below = Rect::from_min_max(pos2(area.left(), area.bottom() - ROW - BAND), area.max);
        painter.rect_filled(below, CornerRadius::ZERO, CANVAS);
        let _ = ui.interact(below, Id::new("video-below"), Sense::click());
        let band = Rect::from_min_max(below.min, pos2(area.right(), area.bottom() - ROW));
        painter.rect_filled(band, CornerRadius::ZERO, Color32::from_rgb(0x25, 0x25, 0x29));
        painter.hline(band.x_range(), band.top() + 0.5, Stroke::new(1.0, Color32::from_rgb(0x34, 0x34, 0x38)));
        painter.hline(band.x_range(), band.bottom() - 0.5, Stroke::new(1.0, Color32::from_rgb(0x34, 0x34, 0x38)));

        // the time line: the times along the top, under them what is drawn over the
        // recording, and under that the parts of it that are kept
        let line = Rect::from_min_max(pos2(band.left() + 20.0, band.top() + 8.0), pos2(band.right() - 20.0, band.bottom() - 10.0));
        let ruler = Rect::from_min_max(line.min, pos2(line.right(), line.top() + RULER));
        let drawn = Rect::from_min_max(pos2(line.left(), ruler.bottom()), pos2(line.right(), ruler.bottom() + NOTES));
        let lane = Rect::from_min_max(pos2(line.left(), drawn.bottom() + 5.0), line.max);
        let mut released = None;
        if line.width() > 40.0 && length > 0 {
            let x_of = |units: u64| line.left() + line.width() * (units as f32 / length as f32).clamp(0.0, 1.0);
            let time_of = |x: f32| (((x - line.left()) / line.width()).clamp(0.0, 1.0) as f64 * length as f64).round() as u64;
            // the times, as far apart as the words need
            let every = step_for(line.width() * scale as f32 / length as f32);
            let mut n = 0u64;
            loop {
                let units = (n as f64 * every * scale as f64).round() as u64;
                if units > length {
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
            // a part or a note in its lane: a strip with a mark at each end, which can be
            // dragged, and how long it is where there is room for the words
            let strip_of = |within: Rect, (from, to): Part| -> Rect {
                let (a, b) = (x_of(from), x_of(to));
                Rect::from_min_max(pos2(a + 1.0, within.top() + 2.0), pos2((b - 1.0).max(a + 2.0), within.bottom() - 2.0))
            };
            let paint_strip = |r: Rect, fill: Color32, picked: bool, words: String, ink: Color32, radius: u8| {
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
                if r.width() > 84.0 {
                    painter.with_clip_rect(r).text(pos2(r.left() + 16.0, r.center().y), Align2::LEFT_CENTER, words, semibold(13.0), ink);
                }
            };
            painter.rect_filled(drawn, CornerRadius::same(7), Color32::from_rgb(0x1a, 0x1a, 0x1d));
            if sh.edit.notes.is_empty() {
                // an empty lane says what it is for
                painter.with_clip_rect(drawn).text(pos2(drawn.left() + 12.0, drawn.center().y), Align2::LEFT_CENTER, tr("Draw on the picture: what is drawn is shown from there on, as long as its strip here is"), regular(12.0), DIM);
            }
            for (i, note) in sh.edit.notes.list().iter().enumerate() {
                let picked = sh.picked == Some((Lane::Notes, i));
                paint_strip(strip_of(drawn, note.span), if picked { NOTE_PICKED } else { NOTE }, picked, tenths(note.span.1 - note.span.0, scale), Color32::from_rgb(0x0a, 0x1c, 0x36), 6);
            }
            // what is cut out stays in sight as an empty lane; what is kept lies in it
            painter.rect_filled(lane, CornerRadius::same(8), Color32::from_rgb(0x1a, 0x1a, 0x1d));
            for (i, &part) in sh.edit.parts.list().iter().enumerate() {
                let picked = sh.picked == Some((Lane::Parts, i));
                paint_strip(strip_of(lane, part), if picked { KEPT_PICKED } else { KEPT }, picked, tenths(part.1 - part.0, scale), Color32::from_rgb(0x0c, 0x2a, 0x1c), 7);
            }
            // where the recording stands
            let head = x_of(at).round();
            painter.vline(head, ruler.top() + 6.0..=lane.bottom() + 3.0, Stroke::new(2.0, TEXT));
            painter.rect_filled(Rect::from_center_size(pos2(head, ruler.top() + 6.0), vec2(10.0, 12.0)), CornerRadius::same(3), TEXT);

            // the pointer: an end of a part or of a note is taken hold of near it, a note
            // by its middle, the recording anywhere else
            let resp = ui.interact(line.expand2(vec2(10.0, 4.0)), Id::new("video-line"), Sense::click_and_drag());
            let lane_at = |p: Pos2| -> Option<Lane> {
                if p.y < drawn.top() {
                    None
                } else if p.y < drawn.bottom() + 2.5 {
                    Some(Lane::Notes)
                } else {
                    Some(Lane::Parts)
                }
            };
            let edge_at = |p: Pos2, edit: &Edit| -> Option<(Lane, usize, bool)> {
                let lane = lane_at(p)?;
                let spans = if lane == Lane::Notes { edit.notes.spans() } else { edit.parts.list().to_vec() };
                let mut best: Option<(f32, usize, bool)> = None;
                for (i, &(from, to)) in spans.iter().enumerate() {
                    for (end, x) in [(false, x_of(from)), (true, x_of(to))] {
                        let d = (p.x - x).abs();
                        // where two touch, the pointer's side says whose end it is
                        let mine = if end { p.x <= x } else { p.x >= x };
                        if d <= NEAR && best.is_none_or(|(bd, ..)| d < bd || (d == bd && mine)) {
                            best = Some((d, i, end));
                        }
                    }
                }
                best.map(|(_, i, end)| (lane, i, end))
            };
            let note_at = |p: Pos2, edit: &Edit| -> Option<usize> { (lane_at(p) == Some(Lane::Notes)).then(|| edit.notes.at(time_of(p.x))).flatten() };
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
                        sh.hold = Some(match (edge_at(p, &sh.edit), note_at(p, &sh.edit)) {
                            (Some((lane, i, end)), _) => Hold::Edge { lane, i, end, before: sh.edit.clone() },
                            (None, Some(i)) => Hold::Whole { i, grip: time_of(p.x) as i64 - sh.edit.notes.list()[i].span.0 as i64, before: sh.edit.clone() },
                            (None, None) => Hold::Place { playing },
                        });
                    }
                    let under = time_of(p.x);
                    let to = match &sh.hold {
                        Some(Hold::Edge { lane, i, end, .. }) => {
                            ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                            sh.picked = Some((*lane, *i));
                            let (from, to) = match lane {
                                Lane::Parts => {
                                    sh.edit.parts.move_edge(*i, *end, snap(under));
                                    sh.edit.parts.list()[*i]
                                }
                                Lane::Notes => {
                                    sh.edit.notes.move_edge(*i, *end, snap(under));
                                    sh.edit.notes.list()[*i].span
                                }
                            };
                            // the first picture of it, or the last, is the one to look at
                            if *end { to - 1 } else { from }
                        }
                        Some(Hold::Whole { i, grip, .. }) => {
                            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                            sh.picked = Some((Lane::Notes, *i));
                            sh.edit.notes.shift(*i, snap((under as i64 - grip).max(0) as u64));
                            // a note that is only clicked on stays where it is, and the
                            // recording goes to it only if it shows another time
                            let (from, to) = sh.edit.notes.list()[*i].span;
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
                        if !before.same_times(&sh.edit) {
                            sh.steps.remember(before);
                        }
                    }
                }
            }
            // a click in a lane chooses the part or the note under it, or none; a click on
            // the times above them only moves the recording, and what is chosen stays so
            if let Some((p, lane)) = resp.interact_pointer_pos().filter(|_| resp.clicked() && !saving).and_then(|p| Some((p, lane_at(p)?))) {
                let i = if lane == Lane::Notes { sh.edit.notes.at(time_of(p.x)) } else { sh.edit.parts.at(time_of(p.x)) };
                sh.picked = i.map(|i| (lane, i));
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
        let (glyph, hint) = if playing { (ic::PAUSE, tr("Pause")) } else { (ic::PLAY, tr("Play")) };
        if round_icon_button(ui, Rect::from_center_size(pos2(area.left() + 13.0 + 20.0, row_y), vec2(40.0, 40.0)), Id::new("video-play"), glyph, 18.0, false, Some(ACCENT), !saving).on_hover_text(hint).clicked() {
            toggle = true;
        }
        let words = match &sh.saving {
            Some(saving) => {
                let (done, total) = (saving.job.done.load(Ordering::Relaxed), saving.job.total.load(Ordering::Relaxed));
                format!("{} {}%", tr("Saving the recording…"), if total > 0 { (done * 100 / total).min(100) } else { 0 })
            }
            None => format!("{} / {}", tenths(at, scale), tenths(length, scale)),
        };
        let time = painter.text(pos2(area.left() + 64.0, row_y), Align2::LEFT_CENTER, words, regular(13.0), TEXT);

        // the scissors and the bin act on the note that is chosen, or else on the parts
        let note = sh.picked.and_then(|(lane, i)| (lane == Lane::Notes).then_some(i));
        let in_note = note.is_some() && sh.edit.notes.at(cut_at) == note;
        let tools = group(ui, time.right() + 16.0, 2);
        let can_split = !saving && if in_note { sh.edit.notes.splits(cut_at) } else { sh.edit.parts.clone().split(cut_at) };
        if button(ui, pos2(tools.left() + 24.0, row_y), "video-split", ic::SCISSORS, can_split, tr("Cut in Two Here (S)")) {
            split = true;
        }
        let can_remove = !saving && sh.picked.is_some_and(|(lane, _)| lane == Lane::Notes || sh.edit.parts.list().len() > 1);
        let hint = if note.is_some() { tr("Remove the Note (Delete)") } else { tr("Take the Part Out (Delete)") };
        if button(ui, pos2(tools.left() + 58.0, row_y), "video-remove", ic::TRASH, can_remove, hint) {
            remove = true;
        }

        let file = group(ui, area.right() - 12.0 - 116.0, 3);
        for (i, (glyph, hint, id)) in [(ic::ARROW_SQUARE_OUT, tr("Open in Another Program"), "video-out"), (ic::FOLDER_OPEN, tr("Show in Folder"), "video-folder")].into_iter().enumerate() {
            if button(ui, pos2(file.left() + 24.0 + 34.0 * i as f32, row_y), id, glyph, true, hint) {
                let target = if i == 0 { Some(sh.path.as_path()) } else { sh.path.parent() };
                if !target.is_some_and(crate::app::open_with_system) {
                    event = Some(Event::Toast(tr("Couldn't open the recording").into()));
                }
            }
        }
        if button(ui, pos2(file.left() + 92.0, row_y), "video-x", ic::X, true, tr("Close")) {
            close = true;
        }
        let history = group(ui, file.left() - 13.0 - 82.0, 2);
        if button(ui, pos2(history.left() + 24.0, row_y), "video-undo", ic::ARROW_U_UP_LEFT, !saving && sh.steps.can_undo(), tr("Undo (Ctrl+Z)")) {
            undo = true;
        }
        if button(ui, pos2(history.left() + 58.0, row_y), "video-redo", ic::ARROW_U_UP_RIGHT, !saving && sh.steps.can_redo(), tr("Redo (Ctrl+Shift+Z)")) {
            redo = true;
        }
        // what is left is saved as a new recording; there is nothing to save while nothing
        // is cut out and nothing is drawn
        let changed = sh.changed();
        let pill = Rect::from_min_max(pos2((history.left() - 13.0 - 110.0).max(tools.right() + 8.0), row_y - 17.0), pos2(history.left() - 13.0, row_y + 17.0));
        if pill.width() > 60.0 {
            if saving {
                if pill_button(ui, pill, Id::new("video-save-stop"), tr("Cancel"), None, BTN, BTN_HOVER, 17.0).clicked() {
                    sh.saving = None;
                }
            } else {
                let (fill, hover) = if changed { (ACCENT, ACCENT_HOVER) } else { (STEP, STEP) };
                if pill_button(ui, pill, Id::new("video-save"), tr("Save"), None, fill, hover, 17.0).clicked() {
                    save = true;
                }
            }
        }

        // what was asked for is done to the parts and the notes, then to the recording
        if !saving {
            if split || remove || start_here || end_here {
                let before = sh.edit.clone();
                let mut done = false;
                if split {
                    done |= if in_note { sh.edit.notes.split(cut_at) } else { sh.edit.parts.split(cut_at) };
                }
                if remove {
                    match sh.picked {
                        Some((Lane::Notes, i)) => {
                            // the editor holds the shapes of a note that may be this one
                            if sh.edit.notes.remove(i) {
                                (done, sh.stale) = (true, true);
                            }
                        }
                        Some((Lane::Parts, i)) => done |= sh.edit.parts.remove(i),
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
                    sh.picked = None;
                }
            }
            if undo || redo {
                sh.step(redo);
            }
            if save && changed && sh.saving.is_none() {
                event = Self::save(sh, &ctx).or(event);
            }
        }
        if let Some(player) = &sh.player {
            player.keep(&sh.edit.parts.merged());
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
                let pixels = (area.width() * ctx.pixels_per_point()).max(1.0) as u64;
                let most = if sh.edit.notes.is_empty() { 100 } else { 33 };
                ctx.request_repaint_after(std::time::Duration::from_millis((length * 1000 / scale / pixels).clamp(33, most)));
            }
        } else if let Some(to) = go {
            // a window that only shows what it looks like goes where it is sent all the same
            sh.pretend.0 = to;
        }
        if close {
            self.showing = None;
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

    fn text(words: &str) -> Shape {
        Shape::Text { pos: [5.0, 5.0], text: words.into(), color: Color32::WHITE, size: 20.0, fill: Color32::TRANSPARENT, outline: Color32::TRANSPARENT, font: FontChoice::Sans, area: [0.0, 0.0], angle: 0.0 }
    }

    /// A window that shows what a recording looks like, standing at `seconds`, and the
    /// sheet of the editor as it is after the first frame: empty.
    fn window(seconds: u64) -> (State, Vec<Shape>) {
        let mut state = State::default();
        state.show_as("");
        state.showing.as_mut().unwrap().pretend.0 = seconds * PRETEND_SCALE;
        let mut sheet = vec![line(99.0)];
        // what the editor held belongs to something else: it is not made a note of
        assert!(state.leaving());
        assert!(state.exchange(Vec::new(), &mut sheet, true).0);
        assert!(sheet.is_empty() && !state.leaving());
        (state, sheet)
    }

    fn go(state: &mut State, seconds: u64) {
        state.showing.as_mut().unwrap().pretend.0 = seconds * PRETEND_SCALE;
    }

    fn spans(state: &State) -> Vec<(u64, u64)> {
        state.showing.as_ref().unwrap().edit.notes.spans().iter().map(|s| (s.0 / PRETEND_SCALE, s.1 / PRETEND_SCALE)).collect()
    }

    #[test]
    fn what_is_drawn_becomes_a_note_at_the_time_it_is_drawn_at() {
        let (mut state, mut sheet) = window(10);
        // the editor remembers the empty sheet and draws a line on it
        sheet.push(line(1.0));
        assert_eq!(state.exchange(vec![Vec::new()], &mut sheet, true).0, false);
        assert_eq!(spans(&state), [(10, 13)]);
        assert!(state.showing.as_ref().unwrap().changed());
        // a second line on the same note
        let before = sheet.clone();
        sheet.push(line(2.0));
        state.exchange(vec![before], &mut sheet, true);
        assert_eq!((spans(&state), state.showing.as_ref().unwrap().edit.notes.list()[0].shapes.len()), (vec![(10, 13)], 2));
        // the recording goes on past the note: the sheet is cleared, and nothing changes
        go(&mut state, 20);
        assert!(state.leaving());
        assert!(state.exchange(Vec::new(), &mut sheet, false).0);
        assert!(sheet.is_empty());
        // there something else is drawn: a note of its own
        sheet.push(line(3.0));
        state.exchange(vec![Vec::new()], &mut sheet, true);
        assert_eq!(spans(&state), [(10, 13), (20, 23)]);
        // back on the first: its two lines are on the sheet again
        go(&mut state, 12);
        assert!(state.exchange(Vec::new(), &mut sheet, false).0);
        assert!(matches!(sheet[..], [Shape::Line { a: [1.0, 1.0], .. }, Shape::Line { a: [2.0, 2.0], .. }]));
        // every change is one step back, and the sheet follows
        let sh = state.showing.as_mut().unwrap();
        assert!(sh.step(false));
        assert!(state.leaving());
        assert!(state.exchange(Vec::new(), &mut sheet, false).0);
        assert_eq!((spans(&state), sheet.len()), (vec![(10, 13)], 2));
        assert!(state.showing.as_mut().unwrap().step(false));
        state.exchange(Vec::new(), &mut sheet, false);
        assert_eq!((spans(&state), sheet.len()), (vec![(10, 13)], 1));
        assert!(state.showing.as_mut().unwrap().step(false));
        state.exchange(Vec::new(), &mut sheet, false);
        assert!(spans(&state).is_empty() && sheet.is_empty() && !state.showing.as_ref().unwrap().changed());
        assert!(!state.showing.as_mut().unwrap().step(false));
        // and forward again
        for _ in 0..3 {
            assert!(state.showing.as_mut().unwrap().step(true));
        }
        state.exchange(Vec::new(), &mut sheet, false);
        assert_eq!((spans(&state), sheet.len()), (vec![(10, 13), (20, 23)], 2));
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
    fn a_text_that_is_only_begun_is_no_note_and_an_emptied_note_is_none() {
        let (mut state, mut sheet) = window(10);
        // the Text tool puts an empty text on the sheet, and it is given up
        sheet.push(text(" "));
        state.exchange(vec![Vec::new()], &mut sheet, true);
        assert!(spans(&state).is_empty());
        sheet.clear();
        state.exchange(Vec::new(), &mut sheet, true);
        assert!(spans(&state).is_empty() && !state.showing.as_ref().unwrap().steps.can_undo());
        // written, it is a note, and one step back there is none
        sheet.push(text(""));
        state.exchange(vec![Vec::new()], &mut sheet, true);
        sheet[0] = text("Look");
        state.exchange(Vec::new(), &mut sheet, true);
        assert_eq!(spans(&state), [(10, 13)]);
        // the only shape of the note is taken off the sheet: the note goes with it
        let before = sheet.clone();
        sheet.clear();
        state.exchange(vec![before], &mut sheet, true);
        assert!(spans(&state).is_empty());
        let sh = state.showing.as_mut().unwrap();
        assert!(sh.step(false));
        state.exchange(Vec::new(), &mut sheet, false);
        assert!(matches!(&sheet[..], [Shape::Text { text, .. }] if text == "Look"));
        assert!(state.showing.as_mut().unwrap().step(false));
        state.exchange(Vec::new(), &mut sheet, false);
        assert!(spans(&state).is_empty() && sheet.is_empty());
    }

    #[test]
    fn a_note_begun_at_the_end_or_before_another_has_the_room_that_is_there() {
        // on the last picture: the second before the end
        let (mut state, mut sheet) = window(83);
        sheet.push(line(1.0));
        state.exchange(vec![Vec::new()], &mut sheet, true);
        assert_eq!(spans(&state), [(82, 83)]);
        // a second before that note: up to it
        go(&mut state, 81);
        state.exchange(Vec::new(), &mut sheet, false);
        sheet.push(line(2.0));
        state.exchange(vec![Vec::new()], &mut sheet, true);
        assert_eq!(spans(&state), [(81, 82), (82, 83)]);
        // a note taken out while its shapes are on the sheet leaves the sheet empty
        let sh = state.showing.as_mut().unwrap();
        assert!(sh.edit.notes.remove(0));
        sh.stale = true;
        assert!(state.exchange(Vec::new(), &mut sheet, true).0);
        assert!(sheet.is_empty());
        assert_eq!(spans(&state), [(82, 83)]);
        // another recording in the window: what the sheet holds is not laid on it
        go(&mut state, 82);
        state.exchange(Vec::new(), &mut sheet, false);
        assert_eq!(sheet.len(), 1);
        let was = state.serial();
        state.show_as("");
        assert!(state.serial() != was && state.leaving());
        assert!(state.exchange(Vec::new(), &mut sheet, true).0);
        assert!(sheet.is_empty() && spans(&state).is_empty());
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
}
