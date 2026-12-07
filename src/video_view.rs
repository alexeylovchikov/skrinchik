//! The window a recording is watched in: its picture, a time line to go along it and the
//! buttons to play it. Only recordings made by this program are opened.

use crate::codec;
use crate::i18n::{tr, trf};
use crate::movie::Unreadable;
use crate::player::{Player, Unopened};
use crate::record_view::clock;
use crate::widgets::*;
use egui::{Align2, Color32, CornerRadius, Id, Key, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, pos2, vec2};
use egui_phosphor::regular as ic;
use std::path::{Path, PathBuf};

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
}

/// The strip at the top of the window that the recording leaves free: the window is dragged
/// by it, and its three buttons at the right stay in use, so that the window can be made
/// larger to watch.
const STRIP: f32 = 46.0;
const BUTTONS: f32 = 122.0;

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

    /// The first picture of a recording that was opened has not come yet.
    pub fn busy(&self) -> bool {
        self.showing.as_ref().is_some_and(|s| s.player.is_some() && s.texture.is_none())
    }

    /// Opens a recording to watch it.
    pub fn show(&mut self, ctx: &egui::Context, path: &Path) -> Option<Event> {
        let wake = {
            let ctx = ctx.clone();
            move || ctx.request_repaint()
        };
        let why = match Player::open(path, wake) {
            Ok(player) => {
                self.showing = Some(Showing { path: path.to_path_buf(), player: Some(player), texture: None, held: None, sent: None, pretend: (0, 0, false) });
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

    /// Shows the window as it looks with a recording in it, for a picture of the program.
    pub fn show_as(&mut self, what: &str) {
        let pretend = (27_000, 83_000, what == "playing");
        self.showing = Some(Showing { path: PathBuf::from(format!("{}.mp4", trf("Recording {}", &[&"14-05-09"]))), player: None, texture: None, held: None, sent: None, pretend });
    }

    pub fn ui(&mut self, ui: &mut Ui, full: Rect) -> Option<Event> {
        let sh = self.showing.as_mut()?;
        let ctx = ui.ctx().clone();
        let mut event = None;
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
        let (at, length, playing) = match &sh.player {
            Some(p) => (p.position(), p.length(), p.playing()),
            None => sh.pretend,
        };
        let size = match (&sh.player, &sh.texture) {
            (Some(p), _) => vec2(p.size().0 as f32, p.size().1 as f32),
            (None, Some(t)) => vec2(t.resolution()[0] as f32, t.resolution()[1] as f32),
            (None, None) => vec2(16.0, 9.0),
        };

        backdrop(&ctx, full);
        let rect = Rect::from_min_max(pos2(full.left() + 20.0, full.top() + STRIP), full.max - vec2(20.0, 20.0));
        let (mut close, mut toggle, mut go): (bool, bool, Option<u64>) = (false, false, None);
        let mut step = 0i64;
        if !ctx.text_edit_focused() {
            ctx.input(|i| {
                close = i.key_pressed(Key::Escape);
                toggle = i.key_pressed(Key::Space);
                // a picture at a time, or five seconds with Shift
                for (key, by) in [(Key::ArrowLeft, -1i64), (Key::ArrowRight, 1)] {
                    if i.key_pressed(key) {
                        if i.modifiers.shift {
                            go = Some((at as i64 + by * 5000).clamp(0, length as i64) as u64);
                        } else {
                            step = by;
                        }
                    }
                }
                if i.key_pressed(Key::Home) {
                    go = Some(0);
                }
                if i.key_pressed(Key::End) {
                    go = Some(length);
                }
            });
        }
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

            // the picture: as large as there is room for, but never larger than it was recorded
            let room = Rect::from_min_max(pos2(r.left() + 16.0, r.top() + 48.0), pos2(r.right() - 16.0, r.bottom() - 64.0));
            painter.rect_filled(room, CornerRadius::same(8), Color32::from_rgb(0x12, 0x12, 0x14));
            let ppp = ctx.pixels_per_point();
            let scale = (room.width() / size.x).min(room.height() / size.y).min(1.0 / ppp).max(0.0);
            let shown = Rect::from_center_size(room.center(), size * scale);
            if let Some(p) = &sh.player {
                p.set_view((shown.width() * ppp).round() as usize, (shown.height() * ppp).round() as usize);
            }
            if let Some(t) = &sh.texture {
                painter.image(t.id(), shown, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            if ui.interact(room, Id::new("video-picture"), Sense::click()).clicked() {
                toggle = true;
            }

            // play or stop, the time, the time line, and the two ways out to the system
            let y = r.bottom() - 32.0;
            let (glyph, hint) = if playing { (ic::PAUSE, tr("Pause")) } else { (ic::PLAY, tr("Play")) };
            if round_icon_button(ui, Rect::from_center_size(pos2(r.left() + 36.0, y), vec2(36.0, 36.0)), Id::new("video-play"), glyph, 17.0, false, Some(ACCENT), true).on_hover_text(hint).clicked() {
                toggle = true;
            }
            let time = painter.text(pos2(r.left() + 64.0, y), Align2::LEFT_CENTER, format!("{} / {}", clock(at), clock(length)), regular(13.0), TEXT);
            let buttons = [(ic::ARROW_SQUARE_OUT, tr("Open in Another Program"), "video-out"), (ic::FOLDER_OPEN, tr("Show in Folder"), "video-folder")];
            for (i, (glyph, hint, id)) in buttons.into_iter().enumerate() {
                let at = pos2(r.right() - 34.0 - 38.0 * (buttons.len() - 1 - i) as f32, y);
                if round_icon_button(ui, Rect::from_center_size(at, vec2(32.0, 32.0)), Id::new(id), glyph, 16.0, false, None, true).on_hover_text(hint).clicked() {
                    let target = if i == 0 { Some(sh.path.as_path()) } else { sh.path.parent() };
                    if !target.is_some_and(crate::app::open_with_system) {
                        event = Some(Event::Toast(tr("Couldn't open the recording").into()));
                    }
                }
            }
            let line = Rect::from_min_max(pos2(time.right().max(r.left() + 150.0) + 18.0, y - 14.0), pos2(r.right() - 34.0 - 38.0 - 34.0, y + 14.0));
            if line.width() > 20.0 {
                let resp = ui.interact(line, Id::new("video-line"), Sense::click_and_drag());
                let part = if length > 0 { (at as f32 / length as f32).clamp(0.0, 1.0) } else { 0.0 };
                let knob = pos2(line.left() + line.width() * part, y);
                let track = Rect::from_min_max(pos2(line.left(), y - 2.0), pos2(line.right(), y + 2.0));
                painter.rect_filled(track, CornerRadius::same(2), SWITCH_OFF);
                painter.rect_filled(Rect::from_min_max(track.min, pos2(knob.x, track.bottom())), CornerRadius::same(2), ACCENT);
                painter.circle_filled(knob, if resp.hovered() || sh.held.is_some() { 8.0 } else { 6.5 }, TEXT);
                // the recording follows the pointer for as long as the button is down, and
                // stands still meanwhile
                if resp.is_pointer_button_down_on() {
                    if sh.held.is_none() {
                        sh.held = Some(playing);
                    }
                    if let Some(p) = resp.interact_pointer_pos() {
                        let to = (((p.x - line.left()) / line.width()).clamp(0.0, 1.0) as f64 * length as f64).round() as u64;
                        if sh.sent != Some(to) {
                            (sh.sent, go) = (Some(to), Some(to));
                        }
                    }
                } else if let Some(was_playing) = sh.held.take() {
                    (sh.sent, released) = (None, Some(was_playing));
                }
            }
        });

        if let Some(player) = &sh.player {
            if sh.held.is_some() && playing {
                player.pause();
            }
            if step != 0 {
                player.pause();
                player.step(step);
            }
            if let Some(to) = go {
                player.seek(to);
            }
            // let go at the very end, the recording stays there and does not start over
            if released == Some(true) && player.position() < player.length() {
                player.play();
            } else if toggle && sh.held.is_none() {
                if playing { player.pause() } else { player.play() }
            }
            if player.playing() {
                // the time line and the clock go on between two pictures of a still screen
                let pixels = (full.width() * ctx.pixels_per_point()).max(1.0) as u64;
                ctx.request_repaint_after(std::time::Duration::from_millis((length / pixels).clamp(33, 250)));
            }
        }
        if close {
            self.showing = None;
        }
        event
    }
}
