//! A recording in the window: its picture where a screenshot's would be, under it the time
//! line with the parts of the recording that are kept, and under that the buttons to play
//! it, to cut it in parts, to take parts out and to save what is left as a new file. Only
//! recordings made by this program are opened.

use crate::codec;
use crate::cuts::{Part, Parts};
use crate::i18n::{tr, trf};
use crate::movie::Unreadable;
use crate::player::{Player, Unopened};
use crate::record_view::free_path;
use crate::trim::{Failed, Job, trim};
use crate::widgets::*;
use egui::{Align2, Color32, CornerRadius, Id, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, pos2, vec2};
use egui_phosphor::regular as ic;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, mpsc};

/// Whether this system's version of the program plays recordings.
pub const AVAILABLE: bool = true;

#[derive(Default)]
pub struct State {
    showing: Option<Showing>,
    /// A recording to open as soon as the codec is on this computer.
    waiting: Option<PathBuf>,
}

struct Showing {
    path: PathBuf,
    /// None when the window only shows what it looks like, for the pictures of the program.
    player: Option<Player>,
    texture: Option<TextureHandle>,
    /// What the pointer holds on the time line.
    hold: Option<Hold>,
    /// Where the pointer last sent the recording, not to send it there again.
    sent: Option<u64>,
    /// What a window without a player shows: where it stands, its length, whether it plays.
    pretend: (u64, u64, bool),
    /// The step the times of the pictures are counted in: the parts start and end on it.
    grid: u64,
    /// The parts of the recording that are kept.
    parts: Parts,
    /// The part that was clicked on: the one that Delete takes out.
    picked: Option<usize>,
    saving: Option<Saving>,
}

enum Hold {
    /// The recording follows the pointer; playing was on when it was taken hold of.
    Place { playing: bool },
    /// The start of a part (or its end) follows the pointer; the parts as they were before.
    Edge { part: usize, end: bool, before: Vec<Part> },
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
/// along the recording. There is one lane now, for the parts that are kept.
const RULER: f32 = 24.0;
const LANE: f32 = 44.0;
const LANES: f32 = 1.0;
/// How near to an end of a part the pointer takes hold of that end.
const NEAR: f32 = 7.0;
/// The colour of the parts that are kept.
const KEPT: Color32 = Color32::from_rgb(0x2f, 0xb8, 0x76);
const KEPT_PICKED: Color32 = Color32::from_rgb(0x45, 0xd0, 0x8c);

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

/// The name for the file a cut of the recording `path` goes to: the same name with a word
/// that says what it is, and no second such word for a cut of a cut.
fn cut_name(path: &Path) -> String {
    let stem = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mark = trf("{} (Trimmed)", &[&""]);
    let base = stem.find(&mark).map_or(stem.as_str(), |i| &stem[..i]);
    trf("{} (Trimmed)", &[&base])
}

/// Darkens the panel at the left and keeps the pointer off it: its tools are for pictures.
/// The window can still be dragged by the top of it.
fn shield(ctx: &egui::Context, side: Rect) {
    let top = Rect::from_min_max(side.min, pos2(side.right(), side.top() + STRIP));
    let rest = Rect::from_min_max(pos2(side.left(), side.top() + STRIP), side.max);
    let dark = Color32::from_black_alpha(120);
    egui::Area::new(Id::new("video-shade-top")).order(egui::Order::Middle).fixed_pos(top.min).show(ctx, |ui| {
        let (r, resp) = ui.allocate_exact_size(top.size(), Sense::click_and_drag());
        ui.painter().rect_filled(r, CornerRadius::ZERO, dark);
        drag_window(ctx, &resp);
    });
    egui::Area::new(Id::new("video-shade")).order(egui::Order::Middle).fixed_pos(rest.min).show(ctx, |ui| {
        let (r, _) = ui.allocate_exact_size(rest.size(), Sense::click_and_drag());
        ui.painter().rect_filled(r, CornerRadius::ZERO, dark);
    });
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

impl State {
    /// A recording is on the screen.
    pub fn open(&self) -> bool {
        self.showing.is_some()
    }

    /// How much of the bottom of the window the time line and the buttons of a recording
    /// take: what is said to the user is shown above them.
    pub fn bottom(&self) -> f32 {
        if self.open() { ROW + 8.0 + RULER + LANE * LANES + 10.0 } else { 0.0 }
    }

    /// The first picture of a recording that was opened has not come yet, or what is left of
    /// it is being written.
    pub fn busy(&self) -> bool {
        self.showing.as_ref().is_some_and(|s| (s.player.is_some() && s.texture.is_none()) || s.saving.as_ref().is_some_and(|v| v.pretend.is_none()))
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
                // no part is shorter than a tenth of a second, or than one picture
                let grid = player.grid();
                let parts = Parts::whole(player.whole(), (player.scale() / 10).max(grid));
                self.showing = Some(Showing { path: path.to_path_buf(), player: Some(player), texture: None, hold: None, sent: None, pretend: (0, 0, false), grid, parts, picked: None, saving: None });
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
    /// standing still, `playing`, with parts cut out of it (`trim`) or with what is left
    /// being written (`saving`).
    pub fn show_as(&mut self, what: &str) {
        let second = PRETEND_SCALE;
        let pretend = (27 * second, 83 * second, what == "playing");
        let mut parts = Parts::whole(pretend.1, second / 10);
        let mut picked = None;
        if matches!(what, "trim" | "saving") {
            for at in [9 * second + 8100, 22 * second, 31 * second, 58 * second] {
                parts.split(at);
            }
            parts.remove(0);
            parts.remove(1);
            picked = (what == "trim").then_some(1);
        }
        let saving = (what == "saving").then(|| {
            let (tx, done) = mpsc::channel();
            let job = Arc::new(Job::default());
            job.done.store(41, Ordering::Relaxed);
            job.total.store(100, Ordering::Relaxed);
            Saving { job, done, to: PathBuf::new(), pretend: Some(tx) }
        });
        self.showing = Some(Showing { path: PathBuf::from(format!("{}.mp4", trf("Recording {}", &[&"14-05-09"]))), player: None, texture: None, hold: None, sent: None, pretend, grid: second / 30, parts, picked, saving });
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

    /// Starts writing the parts of the recording that are kept to a new file beside it.
    fn save(sh: &mut Showing, ctx: &egui::Context) -> Option<Event> {
        let player = sh.player.as_ref()?;
        player.pause();
        let to = free_path(sh.path.parent()?, &cut_name(&sh.path));
        let job = Arc::new(Job::default());
        let (tx, done) = mpsc::channel();
        let work = {
            let (from, to, job, ctx, parts) = (sh.path.clone(), to.clone(), job.clone(), ctx.clone(), sh.parts.merged());
            move || {
                let _ = tx.send(trim(&from, &to, &parts, &job).map(|_| ()));
                ctx.request_repaint();
            }
        };
        match std::thread::Builder::new().name("trim".into()).spawn(work) {
            Ok(_) => sh.saving = Some(Saving { job, done, to, pretend: None }),
            Err(e) => return Some(Event::Toast(trf("Couldn't save the recording: {}", &[&e]))),
        }
        None
    }

    /// The recording in the window `full`, beside the panel at its left that is `side` wide.
    pub fn ui(&mut self, ui: &mut Ui, full: Rect, side: f32) -> Option<Event> {
        let ctx = ui.ctx().clone();
        let mut event = self.saved(&ctx);
        let sh = self.showing.as_mut()?;
        if let Some(player) = &sh.player {
            if let Some(frame) = player.take_frame() {
                let image = egui::ColorImage::new(frame.size, frame.pixels);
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
        let (at, length, playing, scale) = match &sh.player {
            Some(p) => (p.place(), p.whole(), p.playing(), p.scale()),
            None => (sh.pretend.0, sh.pretend.1, sh.pretend.2, PRETEND_SCALE),
        };
        let size = match (&sh.player, &sh.texture) {
            (Some(p), _) => vec2(p.size().0 as f32, p.size().1 as f32),
            (None, Some(t)) => vec2(t.resolution()[0] as f32, t.resolution()[1] as f32),
            (None, None) => vec2(16.0, 9.0),
        };
        let saving = sh.saving.is_some();
        let self_bottom = ROW + 8.0 + RULER + LANE * LANES + 10.0;
        // a part starts and ends where a picture may come, so that none is left for a
        // sliver of its time
        let grid = sh.grid.max(1);
        let snap = |units: u64| ((units + grid / 2) / grid * grid).min(length);
        let cut_at = snap(at);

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
        // What was cut is not given up by a key that is pressed so easily: the button does that
        if escape {
            if saving {
                sh.saving = None;
            } else if sh.picked.take().is_none() {
                if sh.parts.cuts() {
                    event = Some(Event::Toast(tr("The cuts are not saved: the Close button gives them up").into()));
                } else {
                    close = true;
                }
            }
        }
        let saving = sh.saving.is_some();

        // the panel at the left is drawn, but its tools are for pictures
        shield(&ctx, Rect::from_min_max(full.min, pos2(full.left() + side, full.bottom())));
        let area = Rect::from_min_max(pos2(full.left() + side, full.top()), full.max);
        let painter = ui.painter().clone();
        painter.rect_filled(area, CornerRadius::ZERO, CANVAS);
        let _ = ui.interact(area, Id::new("video-area"), Sense::click());

        // the top strip: the window is dragged by it, and it names the file
        let strip = Rect::from_min_max(area.min, pos2(area.right() - BUTTONS, area.top() + STRIP));
        drag_window(&ctx, &ui.interact(strip, Id::new("video-drag"), Sense::click_and_drag()));
        let name = sh.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let title = painter.layout_no_wrap(name, bold(15.0), TEXT);
        let title_at = pos2((area.center().x - title.size().x / 2.0).max(strip.left() + 16.0), area.top() + STRIP / 2.0 - title.size().y / 2.0);
        painter.with_clip_rect(strip.shrink2(vec2(12.0, 0.0))).galley(title_at, title, TEXT);

        // from the bottom up: the row of buttons, the time line, and the picture above them
        let row_y = area.bottom() - 12.0 - 23.0;
        let band = Rect::from_min_max(pos2(area.left(), area.bottom() - self_bottom), pos2(area.right(), area.bottom() - ROW));
        painter.rect_filled(band, CornerRadius::ZERO, Color32::from_rgb(0x25, 0x25, 0x29));
        painter.hline(band.x_range(), band.top() + 0.5, Stroke::new(1.0, Color32::from_rgb(0x34, 0x34, 0x38)));
        painter.hline(band.x_range(), band.bottom() - 0.5, Stroke::new(1.0, Color32::from_rgb(0x34, 0x34, 0x38)));

        // the picture: as large as there is room for, but never larger than it was recorded
        let room = Rect::from_min_max(pos2(area.left() + 20.0, area.top() + STRIP), pos2(area.right() - 20.0, band.top() - 14.0));
        let ppp = ctx.pixels_per_point();
        let fit = (room.width() / size.x).min(room.height() / size.y).min(1.0 / ppp).max(0.0);
        let shown = Rect::from_center_size(room.center(), size * fit);
        if let Some(p) = &sh.player {
            p.set_view((shown.width() * ppp).round() as usize, (shown.height() * ppp).round() as usize);
        }
        if let Some(t) = &sh.texture {
            painter.image(t.id(), shown, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        if room.is_positive() && ui.interact(room, Id::new("video-picture"), Sense::click()).clicked() && !saving {
            toggle = true;
        }

        // the time line: the times along the top, the parts that are kept in the lane
        let line = Rect::from_min_max(pos2(band.left() + 20.0, band.top() + 8.0), pos2(band.right() - 20.0, band.bottom() - 10.0));
        let ruler = Rect::from_min_max(line.min, pos2(line.right(), line.top() + RULER));
        let lane = Rect::from_min_max(pos2(line.left(), ruler.bottom()), line.max);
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
            // what is cut out stays in sight as an empty lane; what is kept lies in it
            painter.rect_filled(lane, CornerRadius::same(8), Color32::from_rgb(0x1a, 0x1a, 0x1d));
            for (i, &(from, to)) in sh.parts.list().iter().enumerate() {
                let (a, b) = (x_of(from), x_of(to));
                let part = Rect::from_min_max(pos2(a + 1.0, lane.top() + 2.0), pos2((b - 1.0).max(a + 2.0), lane.bottom() - 2.0));
                let picked = sh.picked == Some(i);
                painter.rect_filled(part, CornerRadius::same(7), if picked { KEPT_PICKED } else { KEPT });
                if picked {
                    painter.rect_stroke(part, CornerRadius::same(7), Stroke::new(2.0, TEXT), StrokeKind::Inside);
                }
                if part.width() > 26.0 {
                    // a mark at each end: the ends can be dragged
                    for x in [part.left() + 6.0, part.right() - 6.0] {
                        painter.line_segment([pos2(x, part.center().y - 7.0), pos2(x, part.center().y + 7.0)], Stroke::new(2.0, Color32::from_black_alpha(90)));
                    }
                }
                if part.width() > 84.0 {
                    painter.with_clip_rect(part).text(pos2(part.left() + 16.0, part.center().y), Align2::LEFT_CENTER, tenths(to - from, scale), semibold(13.0), Color32::from_rgb(0x0c, 0x2a, 0x1c));
                }
            }
            // where the recording stands
            let head = x_of(at).round();
            painter.vline(head, ruler.top() + 6.0..=lane.bottom() + 3.0, Stroke::new(2.0, TEXT));
            painter.rect_filled(Rect::from_center_size(pos2(head, ruler.top() + 6.0), vec2(10.0, 12.0)), CornerRadius::same(3), TEXT);

            // the pointer: an end of a part is taken hold of near it, the recording anywhere else
            let resp = ui.interact(line.expand2(vec2(10.0, 4.0)), Id::new("video-line"), Sense::click_and_drag());
            let edge_at = |p: Pos2, parts: &Parts| -> Option<(usize, bool)> {
                if p.y < lane.top() {
                    return None;
                }
                let mut best: Option<(f32, usize, bool)> = None;
                for (i, &(from, to)) in parts.list().iter().enumerate() {
                    for (end, x) in [(false, x_of(from)), (true, x_of(to))] {
                        let d = (p.x - x).abs();
                        // where two parts touch, the pointer's side says whose end it is
                        let mine = if end { p.x <= x } else { p.x >= x };
                        if d <= NEAR && best.is_none_or(|(bd, ..)| d < bd || (d == bd && mine)) {
                            best = Some((d, i, end));
                        }
                    }
                }
                best.map(|(_, i, end)| (i, end))
            };
            if !saving && sh.hold.is_none() && resp.hover_pos().is_some_and(|p| edge_at(p, &sh.parts).is_some()) {
                ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            if resp.is_pointer_button_down_on() && !saving {
                if let Some(p) = resp.interact_pointer_pos() {
                    if sh.hold.is_none() {
                        sh.hold = Some(match edge_at(p, &sh.parts) {
                            Some((part, end)) => Hold::Edge { part, end, before: sh.parts.list().to_vec() },
                            None => Hold::Place { playing },
                        });
                    }
                    let under = time_of(p.x);
                    let to = match &sh.hold {
                        Some(Hold::Edge { part, end, .. }) => {
                            ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                            sh.parts.move_edge(*part, *end, snap(under));
                            sh.picked = Some(*part);
                            // the first picture that is kept, or the last, is the one to look at
                            let (from, to) = sh.parts.list()[*part];
                            if *end { to - 1 } else { from }
                        }
                        _ => under,
                    };
                    if sh.sent != Some(to) {
                        (sh.sent, go) = (Some(to), Some(to));
                    }
                }
            } else if let Some(hold) = sh.hold.take() {
                sh.sent = None;
                match hold {
                    Hold::Place { playing } => released = Some(playing),
                    Hold::Edge { before, .. } => sh.parts.settle(before),
                }
            }
            // a click chooses the part under it, or none
            if resp.clicked() && !saving {
                sh.picked = resp.interact_pointer_pos().filter(|p| p.y >= lane.top()).and_then(|p| sh.parts.at(time_of(p.x)));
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

        let tools = group(ui, time.right() + 16.0, 2);
        let can_split = !saving && sh.parts.clone().split(cut_at);
        if button(ui, pos2(tools.left() + 24.0, row_y), "video-split", ic::SCISSORS, can_split, tr("Cut in Two Here (S)")) {
            split = true;
        }
        let can_remove = !saving && sh.picked.is_some() && sh.parts.list().len() > 1;
        if button(ui, pos2(tools.left() + 58.0, row_y), "video-remove", ic::TRASH, can_remove, tr("Take the Part Out (Delete)")) {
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
        if button(ui, pos2(history.left() + 24.0, row_y), "video-undo", ic::ARROW_U_UP_LEFT, !saving && sh.parts.can_undo(), tr("Undo (Ctrl+Z)")) {
            undo = true;
        }
        if button(ui, pos2(history.left() + 58.0, row_y), "video-redo", ic::ARROW_U_UP_RIGHT, !saving && sh.parts.can_redo(), tr("Redo (Ctrl+Shift+Z)")) {
            redo = true;
        }
        // what is left is saved as a new recording; there is nothing to save while nothing
        // is cut out
        let cuts = sh.parts.cuts();
        let pill = Rect::from_min_max(pos2((history.left() - 13.0 - 110.0).max(tools.right() + 8.0), row_y - 17.0), pos2(history.left() - 13.0, row_y + 17.0));
        if pill.width() > 60.0 {
            if saving {
                if pill_button(ui, pill, Id::new("video-save-stop"), tr("Cancel"), None, BTN, BTN_HOVER, 17.0).clicked() {
                    sh.saving = None;
                }
            } else {
                let (fill, hover) = if cuts { (ACCENT, ACCENT_HOVER) } else { (STEP, STEP) };
                if pill_button(ui, pill, Id::new("video-save"), tr("Save"), None, fill, hover, 17.0).clicked() {
                    save = true;
                }
            }
        }

        // what was asked for is done to the parts, then to the recording
        if !saving {
            if split && sh.parts.split(cut_at) {
                sh.picked = None;
            }
            if remove && sh.picked.is_some_and(|i| sh.parts.remove(i)) {
                sh.picked = None;
            }
            if (undo && sh.parts.undo()) || (redo && sh.parts.redo()) {
                sh.picked = None;
            }
            // the picture on the screen becomes the first one of its part, or the last
            if start_here && sh.parts.start_here(cut_at) {
                sh.picked = None;
            }
            if end_here {
                let (came, next) = sh.player.as_ref().map_or((0, cut_at), |p| p.picture(cut_at));
                if sh.parts.end_here(if cut_at == came { next } else { cut_at }) {
                    sh.picked = None;
                }
            }
            if save && cuts && sh.saving.is_none() {
                event = Self::save(sh, &ctx).or(event);
            }
        }
        if let Some(player) = &sh.player {
            player.keep(&sh.parts.merged());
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
                // the time line and the clock go on between two pictures of a still screen
                let pixels = (area.width() * ctx.pixels_per_point()).max(1.0) as u64;
                ctx.request_repaint_after(std::time::Duration::from_millis((length * 1000 / scale / pixels).clamp(33, 100)));
            }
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
