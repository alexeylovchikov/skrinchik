//! The window a recording is watched in: its picture, a time line to go along it and the
//! buttons to play it. Only recordings made by this program are opened. The start and the
//! end of a recording can be cut off here too, into a new file beside it.

use crate::codec;
use crate::i18n::{tr, trf};
use crate::movie::Unreadable;
use crate::player::{Player, Unopened};
use crate::record_view::{clock, free_path};
use crate::trim::{Failed, Job, trim};
use crate::widgets::*;
use egui::{Align2, Color32, CornerRadius, Id, Key, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, pos2, vec2};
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
    /// The time line is held by the pointer, and playing was on when it was taken hold of.
    held: Option<bool>,
    /// Where the pointer last sent the recording, not to send it there again.
    sent: Option<u64>,
    /// What a window without a player shows: where it stands, its length, whether it plays.
    pretend: (u64, u64, bool),
    /// The start and the end are being cut off.
    cut: Option<Cut>,
    saving: Option<Saving>,
}

/// The part of a recording that is to be kept, in units of its track.
struct Cut {
    from: u64,
    to: u64,
    /// The pointer holds one of the two ends: the later one if true.
    grip: Option<bool>,
}

/// A cut that is being written to a file of its own. Dropping it calls the writing off.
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

/// `0:03.27`: a time to the hundredth of a second, to tell two pictures apart.
fn exact(units: u64, scale: u64) -> String {
    let c = units * 100 / scale.max(1);
    format!("{}:{:02}.{:02}", c / 6000, c / 100 % 60, c % 100)
}

/// The name for the file a cut of the recording `path` goes to: the same name with a word
/// that says what it is, and no second such word for a cut of a cut.
fn cut_name(path: &Path) -> String {
    let stem = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mark = trf("{} (Trimmed)", &[&""]);
    let base = stem.find(&mark).map_or(stem.as_str(), |i| &stem[..i]);
    trf("{} (Trimmed)", &[&base])
}

/// The strip at the top of the window that the recording leaves free: the window is dragged
/// by it, and its three buttons at the right stay in use, so that the window can be made
/// larger to watch.
const STRIP: f32 = 46.0;
const BUTTONS: f32 = 122.0;
/// The height of the row that is there while the ends of a recording are being cut off.
const CUT_ROW: f32 = 44.0;
/// How wide the handle at each end of the part that is kept is.
const GRIP: f32 = 8.0;
/// The colour of the frame around the part that is kept.
const KEPT: Color32 = Color32::from_rgb(0xf5, 0xc2, 0x3d);

/// Darkens the window behind the recording and keeps the pointer off what is there, all but
/// the window's own buttons.
fn backdrop(ctx: &egui::Context, full: Rect) {
    let top = Rect::from_min_max(full.min, pos2(full.right() - BUTTONS, full.top() + STRIP));
    let rest = Rect::from_min_max(pos2(full.left(), full.top() + STRIP), full.max);
    let dark = Color32::from_black_alpha(120);
    egui::Area::new(Id::new("video-shade-top")).order(egui::Order::Middle).fixed_pos(top.min).show(ctx, |ui| {
        let (r, resp) = ui.allocate_exact_size(top.size(), Sense::click_and_drag());
        ui.painter().rect_filled(r, CornerRadius::ZERO, dark);
        if resp.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if resp.double_clicked() {
            let maxed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maxed));
        }
    });
    egui::Area::new(Id::new("video-shade")).order(egui::Order::Middle).fixed_pos(rest.min).show(ctx, |ui| {
        let (r, _) = ui.allocate_exact_size(rest.size(), Sense::click_and_drag());
        ui.painter().rect_filled(r, CornerRadius::ZERO, dark);
    });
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

    /// The first picture of a recording that was opened has not come yet, or a cut of it is
    /// being written.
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
                self.showing = Some(Showing { path: path.to_path_buf(), player: Some(player), texture: None, held: None, sent: None, pretend: (0, 0, false), cut: None, saving: None });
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
    /// standing still, `playing`, with its ends being cut off (`trim`) or the cut being
    /// written (`saving`).
    pub fn show_as(&mut self, what: &str) {
        let pretend = (27 * PRETEND_SCALE, 83 * PRETEND_SCALE, what == "playing");
        let cut = matches!(what, "trim" | "saving").then_some(Cut { from: 12 * PRETEND_SCALE + 8100, to: 61 * PRETEND_SCALE, grip: None });
        let saving = (what == "saving").then(|| {
            let (tx, done) = mpsc::channel();
            let job = Arc::new(Job::default());
            job.done.store(41, Ordering::Relaxed);
            job.total.store(100, Ordering::Relaxed);
            Saving { job, done, to: PathBuf::new(), pretend: Some(tx) }
        });
        self.showing = Some(Showing { path: PathBuf::from(format!("{}.mp4", trf("Recording {}", &[&"14-05-09"]))), player: None, texture: None, held: None, sent: None, pretend, cut, saving });
    }

    /// Looks whether the cut that is being written is done: the new recording is shown then.
    fn saved(&mut self, ctx: &egui::Context) -> Option<Event> {
        let sh = self.showing.as_mut()?;
        let saving = sh.saving.as_ref()?;
        let why = match saving.done.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {
                // the bar that shows how far it is goes on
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

    /// Starts writing the part of the recording that is kept to a new file beside it.
    fn save(sh: &mut Showing, ctx: &egui::Context) -> Option<Event> {
        let (cut, player) = (sh.cut.as_ref()?, sh.player.as_ref()?);
        player.pause();
        let to = free_path(sh.path.parent()?, &cut_name(&sh.path));
        let job = Arc::new(Job::default());
        let (tx, done) = mpsc::channel();
        let work = {
            let (from, to, job, ctx, part) = (sh.path.clone(), to.clone(), job.clone(), ctx.clone(), (cut.from, cut.to));
            move || {
                let _ = tx.send(trim(&from, &to, part.0, part.1, &job).map(|_| ()));
                ctx.request_repaint();
            }
        };
        match std::thread::Builder::new().name("trim".into()).spawn(work) {
            Ok(_) => sh.saving = Some(Saving { job, done, to, pretend: None }),
            Err(e) => return Some(Event::Toast(trf("Couldn't save the recording: {}", &[&e]))),
        }
        None
    }

    pub fn ui(&mut self, ui: &mut Ui, full: Rect) -> Option<Event> {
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
        let millis = |units: u64| units * 1000 / scale;
        let size = match (&sh.player, &sh.texture) {
            (Some(p), _) => vec2(p.size().0 as f32, p.size().1 as f32),
            (None, Some(t)) => vec2(t.resolution()[0] as f32, t.resolution()[1] as f32),
            (None, None) => vec2(16.0, 9.0),
        };
        // the shortest part that can be kept: a tenth of a second
        let least = (scale / 10).clamp(1, length.max(1));
        let saving = sh.saving.is_some();

        backdrop(&ctx, full);
        let rect = Rect::from_min_max(pos2(full.left() + 20.0, full.top() + STRIP), full.max - vec2(20.0, 20.0));
        let (mut close, mut toggle, mut go): (bool, bool, Option<u64>) = (false, false, None);
        let (mut step, mut escape, mut save) = (0i64, false, false);
        if !ctx.text_edit_focused() {
            ctx.input(|i| {
                escape = i.key_pressed(Key::Escape);
                if saving {
                    return;
                }
                toggle = i.key_pressed(Key::Space);
                // a picture at a time, or five seconds with Shift
                for (key, by) in [(Key::ArrowLeft, -1i64), (Key::ArrowRight, 1)] {
                    if i.key_pressed(key) {
                        if i.modifiers.shift {
                            go = Some((at as i64 + by * 5 * scale as i64).clamp(0, length as i64) as u64);
                        } else {
                            step = by;
                        }
                    }
                }
                // to the two ends: of the part that is kept, while the ends are being cut off
                let ends = sh.cut.as_ref().map_or((0, length), |c| (c.from, c.to - 1));
                if i.key_pressed(Key::Home) {
                    go = Some(ends.0);
                }
                if i.key_pressed(Key::End) {
                    go = Some(ends.1);
                }
                if let Some(cut) = &mut sh.cut {
                    // the picture on the screen becomes the first one kept, or the last
                    if i.key_pressed(Key::I) {
                        cut.from = at.min(cut.to - least);
                    }
                    if i.key_pressed(Key::O) {
                        let (came, next) = sh.player.as_ref().map_or((0, at), |p| p.picture(at));
                        cut.to = (if at == came { next } else { at }).max(cut.from + least).min(length);
                    }
                    save = i.key_pressed(Key::Enter);
                }
            });
        }
        // Esc gives up what was begun last: the writing, the cutting, the watching
        if std::mem::take(&mut escape) {
            if saving {
                sh.saving = None;
            } else if sh.cut.take().is_none() {
                close = true;
            }
        }
        let saving = sh.saving.is_some();
        let mut released = None;
        egui::Area::new(Id::new("video")).order(egui::Order::Foreground).fixed_pos(rect.min).show(&ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(rect.size(), Sense::click());
            let painter = ui.painter().clone();
            painter.rect_filled(r, CornerRadius::same(14), Color32::from_rgb(0x24, 0x24, 0x28));
            painter.rect_stroke(r, CornerRadius::same(14), Stroke::new(1.0, Color32::from_rgb(0x44, 0x44, 0x48)), StrokeKind::Inside);

            // the name of the file and the button that closes the window
            let name = sh.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let title = painter.layout_no_wrap(name, bold(15.0), TEXT);
            let title_at = pos2(r.center().x - title.size().x.min(r.width() - 120.0) / 2.0, r.top() + 24.0 - title.size().y / 2.0);
            painter.with_clip_rect(Rect::from_min_max(pos2(r.left() + 60.0, r.top()), pos2(r.right() - 60.0, r.top() + 48.0))).galley(title_at, title, TEXT);
            if round_icon_button(ui, Rect::from_center_size(pos2(r.right() - 28.0, r.top() + 24.0), vec2(26.0, 26.0)), Id::new("video-x"), ic::X, 13.0, false, Some(Color32::from_rgb(0x3a, 0x3a, 0x3e)), true).on_hover_text(tr("Close")).clicked() {
                close = true;
            }

            // the picture: as large as there is room for, but never larger than it was
            // recorded; cutting the ends off takes a row of its own under it
            let below = if sh.cut.is_some() { 64.0 + CUT_ROW } else { 64.0 };
            let room = Rect::from_min_max(pos2(r.left() + 16.0, r.top() + 48.0), pos2(r.right() - 16.0, r.bottom() - below));
            painter.rect_filled(room, CornerRadius::same(8), Color32::from_rgb(0x12, 0x12, 0x14));
            let ppp = ctx.pixels_per_point();
            let scale_shown = (room.width() / size.x).min(room.height() / size.y).min(1.0 / ppp).max(0.0);
            let shown = Rect::from_center_size(room.center(), size * scale_shown);
            if let Some(p) = &sh.player {
                p.set_view((shown.width() * ppp).round() as usize, (shown.height() * ppp).round() as usize);
            }
            if let Some(t) = &sh.texture {
                painter.image(t.id(), shown, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            if ui.interact(room, Id::new("video-picture"), Sense::click()).clicked() && !saving {
                toggle = true;
            }

            // the row for cutting the ends off: what is kept, and the two ways out of it
            if let Some(cut) = &sh.cut {
                let y = r.bottom() - 64.0 - CUT_ROW / 2.0 + 4.0;
                let button = |n: f32| Rect::from_center_size(pos2(r.right() - 16.0 - 55.0 - 118.0 * n, y), vec2(110.0, 30.0));
                if let Some(saving) = &sh.saving {
                    let label = painter.text(pos2(r.left() + 18.0, y), Align2::LEFT_CENTER, tr("Saving the recording…"), regular(13.0), TEXT);
                    let (done, total) = (saving.job.done.load(Ordering::Relaxed), saving.job.total.load(Ordering::Relaxed));
                    let bar = Rect::from_min_max(pos2(label.right() + 16.0, y - 2.0), pos2(button(0.0).left() - 18.0, y + 2.0));
                    if bar.width() > 20.0 {
                        painter.rect_filled(bar, CornerRadius::same(2), SWITCH_OFF);
                        let part = if total > 0 { (done as f32 / total as f32).clamp(0.0, 1.0) } else { 0.0 };
                        painter.rect_filled(Rect::from_min_max(bar.min, pos2(bar.left() + bar.width() * part, bar.bottom())), CornerRadius::same(2), ACCENT);
                    }
                    if pill_button(ui, button(0.0), Id::new("video-cut-stop"), tr("Cancel"), None, BTN, BTN_HOVER, 15.0).clicked() {
                        escape = true;
                    }
                } else {
                    let label = painter.text(pos2(r.left() + 18.0, y), Align2::LEFT_CENTER, tr("Keep"), regular(13.0), DIM);
                    let part = painter.text(pos2(label.right() + 10.0, y), Align2::LEFT_CENTER, format!("{} – {}", exact(cut.from, scale), exact(cut.to, scale)), semibold(13.0), TEXT);
                    if part.right() + 90.0 < button(1.0).left() {
                        painter.text(pos2(part.right() + 14.0, y), Align2::LEFT_CENTER, exact(cut.to - cut.from, scale), regular(13.0), DIM);
                    }
                    if pill_button(ui, button(1.0), Id::new("video-cut-cancel"), tr("Cancel"), None, BTN, BTN_HOVER, 15.0).clicked() {
                        escape = true;
                    }
                    // nothing to save while nothing is cut off
                    let cuts = cut.from > 0 || cut.to < length;
                    let (fill, hover) = if cuts { (ACCENT, ACCENT_HOVER) } else { (STEP, STEP) };
                    if pill_button(ui, button(0.0), Id::new("video-cut-save"), tr("Save"), None, fill, hover, 15.0).clicked() && cuts {
                        save = true;
                    }
                }
            }

            // play or stop, the time, the time line, and the ways on from here
            let y = r.bottom() - 32.0;
            let (glyph, hint) = if playing { (ic::PAUSE, tr("Pause")) } else { (ic::PLAY, tr("Play")) };
            if round_icon_button(ui, Rect::from_center_size(pos2(r.left() + 36.0, y), vec2(36.0, 36.0)), Id::new("video-play"), glyph, 17.0, false, Some(ACCENT), !saving).on_hover_text(hint).clicked() {
                toggle = true;
            }
            let time = painter.text(pos2(r.left() + 64.0, y), Align2::LEFT_CENTER, format!("{} / {}", clock(millis(at)), clock(millis(length))), regular(13.0), TEXT);
            let buttons = [(ic::SCISSORS, tr("Trim"), "video-cut"), (ic::ARROW_SQUARE_OUT, tr("Open in Another Program"), "video-out"), (ic::FOLDER_OPEN, tr("Show in Folder"), "video-folder")];
            for (i, (glyph, hint, id)) in buttons.into_iter().enumerate() {
                let at = pos2(r.right() - 34.0 - 38.0 * (buttons.len() - 1 - i) as f32, y);
                let on = i == 0 && sh.cut.is_some();
                if !round_icon_button(ui, Rect::from_center_size(at, vec2(32.0, 32.0)), Id::new(id), glyph, 16.0, on, None, !(saving && i == 0)).on_hover_text(hint).clicked() {
                    continue;
                }
                if i == 0 {
                    // the whole recording to begin with; once more, and nothing is cut off
                    sh.cut = match sh.cut {
                        Some(_) => None,
                        None => Some(Cut { from: 0, to: length, grip: None }),
                    };
                    continue;
                }
                let target = if i == 1 { Some(sh.path.as_path()) } else { sh.path.parent() };
                if !target.is_some_and(crate::app::open_with_system) {
                    event = Some(Event::Toast(tr("Couldn't open the recording").into()));
                }
            }
            let line = Rect::from_min_max(pos2(time.right().max(r.left() + 150.0) + 18.0, y - 14.0), pos2(r.right() - 34.0 - 38.0 * (buttons.len() - 1) as f32 - 34.0, y + 14.0));
            if line.width() > 20.0 {
                // the ends of the part that is kept reach a little past the line
                let resp = ui.interact(line.expand2(vec2(GRIP + 4.0, 0.0)), Id::new("video-line"), Sense::click_and_drag());
                let x_of = |units: u64| line.left() + line.width() * if length > 0 { (units as f32 / length as f32).clamp(0.0, 1.0) } else { 0.0 };
                let knob = pos2(x_of(at), y);
                let track = Rect::from_min_max(pos2(line.left(), y - 2.0), pos2(line.right(), y + 2.0));
                match &sh.cut {
                    None => {
                        painter.rect_filled(track, CornerRadius::same(2), SWITCH_OFF);
                        painter.rect_filled(Rect::from_min_max(track.min, pos2(knob.x, track.bottom())), CornerRadius::same(2), ACCENT);
                    }
                    Some(cut) => {
                        // what is cut off is dark; what is kept stands in a frame with a
                        // handle at each end
                        let (a, b) = (x_of(cut.from), x_of(cut.to));
                        painter.rect_filled(track, CornerRadius::same(2), Color32::from_rgb(0x3a, 0x3a, 0x3e));
                        painter.rect_filled(Rect::from_min_max(pos2(a, track.top()), pos2(b, track.bottom())), CornerRadius::ZERO, SWITCH_OFF);
                        if knob.x > a {
                            painter.rect_filled(Rect::from_min_max(pos2(a, track.top()), pos2(knob.x.min(b), track.bottom())), CornerRadius::ZERO, ACCENT);
                        }
                        for top in [y - 11.0, y + 9.0] {
                            painter.rect_filled(Rect::from_min_max(pos2(a, top), pos2(b, top + 2.0)), CornerRadius::ZERO, KEPT);
                        }
                        for (end, x) in [(false, a - GRIP), (true, b)] {
                            let handle = Rect::from_min_max(pos2(x, y - 11.0), pos2(x + GRIP, y + 11.0));
                            let round = if end { CornerRadius { nw: 0, sw: 0, ne: 4, se: 4 } } else { CornerRadius { nw: 4, sw: 4, ne: 0, se: 0 } };
                            painter.rect_filled(handle, round, if cut.grip == Some(end) { Color32::WHITE } else { KEPT });
                            painter.line_segment([pos2(handle.center().x, y - 4.0), pos2(handle.center().x, y + 4.0)], Stroke::new(1.5, Color32::from_black_alpha(150)));
                        }
                    }
                }
                if sh.cut.is_some() {
                    // a thin mark, so that the handle it stands at stays in sight
                    painter.rect_filled(Rect::from_center_size(knob, vec2(3.0, 28.0)), CornerRadius::same(1), TEXT);
                } else {
                    painter.circle_filled(knob, if resp.hovered() || sh.held.is_some() { 8.0 } else { 6.5 }, TEXT);
                }
                // the recording follows the pointer for as long as the button is down, and
                // stands still meanwhile
                if resp.is_pointer_button_down_on() && !saving {
                    if let Some(p) = resp.interact_pointer_pos() {
                        if sh.held.is_none() {
                            sh.held = Some(playing);
                            // taken hold of at one of the two ends, that end follows instead
                            if let Some(cut) = &mut sh.cut {
                                let (a, b) = (x_of(cut.from) - GRIP / 2.0, x_of(cut.to) + GRIP / 2.0);
                                let near = |x: f32| (p.x - x).abs() <= GRIP / 2.0 + 5.0;
                                cut.grip = match (near(a), near(b)) {
                                    (true, true) => Some((p.x - b).abs() < (p.x - a).abs()),
                                    (true, false) => Some(false),
                                    (false, true) => Some(true),
                                    (false, false) => None,
                                };
                            }
                        }
                        let under = (((p.x - line.left()) / line.width()).clamp(0.0, 1.0) as f64 * length as f64).round() as u64;
                        let to = match &mut sh.cut {
                            Some(cut) if cut.grip == Some(false) => {
                                cut.from = under.min(cut.to - least);
                                cut.from
                            }
                            // the last picture that is kept is the one to look at
                            Some(cut) if cut.grip == Some(true) => {
                                cut.to = under.max(cut.from + least).min(length);
                                cut.to - 1
                            }
                            _ => under,
                        };
                        if sh.sent != Some(to) {
                            (sh.sent, go) = (Some(to), Some(to));
                        }
                    }
                } else if let Some(was_playing) = sh.held.take() {
                    sh.sent = None;
                    // an end that was moved leaves the recording standing at it
                    if sh.cut.as_mut().and_then(|c| c.grip.take()).is_none() {
                        released = Some(was_playing);
                    }
                }
            }
        });

        // the buttons of the row say the same as the keys
        if escape && sh.saving.is_some() {
            sh.saving = None;
        } else if escape {
            sh.cut = None;
        }
        if save && sh.saving.is_none() && sh.cut.as_ref().is_some_and(|c| c.from > 0 || c.to < length) {
            event = Self::save(sh, &ctx).or(event);
        }
        if let Some(player) = &sh.player {
            player.play_only(sh.cut.as_ref().map(|c| (c.from, c.to)));
            if (sh.held.is_some() || sh.saving.is_some()) && playing {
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
            } else if toggle && sh.held.is_none() && sh.saving.is_none() {
                if playing { player.pause() } else { player.play() }
            }
            if player.playing() {
                // the time line and the clock go on between two pictures of a still screen
                let pixels = (full.width() * ctx.pixels_per_point()).max(1.0) as u64;
                ctx.request_repaint_after(std::time::Duration::from_millis((millis(length) / pixels).clamp(33, 250)));
            }
        }
        if close {
            self.showing = None;
        }
        event
    }
}
