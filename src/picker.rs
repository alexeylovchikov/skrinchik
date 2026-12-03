//! The screen picker shown on Windows after a screen capture, where the system has no picker
//! of its own: the captured screen is shown frozen over the whole monitor, and the user
//! chooses an area of it, the whole screen or one window.

use crate::capture::{Pointer, WindowArea};
use crate::widgets::*;
use egui::{Color32, CornerRadius, CursorIcon, Id, Key, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, Ui, Vec2, pos2, vec2};
use egui_phosphor::regular as ic;
use image::RgbaImage;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Selection,
    Screen,
    Window,
}

pub enum Outcome {
    Take(RgbaImage),
    Cancel,
}

/// What the pointer is doing to the selection, in pixels of the captured image.
#[derive(Clone, Copy)]
enum Drag {
    /// A new selection or a corner being moved: the corner that stays where it is.
    Anchor(Pos2),
    /// The whole selection: where the pointer grabbed it, from its top-left corner.
    Move(Vec2),
}

pub struct Picker {
    image: RgbaImage,
    windows: Vec<WindowArea>,
    tex: Option<TextureHandle>,
    mode: Mode,
    /// The selected area, in pixels of the captured image.
    sel: Rect,
    /// The selection before the current drag, brought back when the drag makes it too small.
    sel_before: Rect,
    drag: Option<Drag>,
    window: Option<usize>,
    pointer: Option<Pointer>,
    pointer_tex: Option<TextureHandle>,
    /// Whether the mouse pointer is drawn into the screenshot.
    pub show_pointer: bool,
}

const PANEL: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x2e);
const MODE_HOVER: Color32 = Color32::from_rgb(0x3a, 0x3a, 0x3e);
const MODE_ON: Color32 = Color32::from_rgb(0x4a, 0x4a, 0x4e);
const MIN_SEL: f32 = 4.0;

impl Picker {
    pub fn new(image: RgbaImage, windows: Vec<WindowArea>, pointer: Option<Pointer>, show_pointer: bool) -> Self {
        let (w, h) = (image.width() as f32, image.height() as f32);
        // starts with the middle of the screen selected, half its width and height
        let sel = Rect::from_center_size(pos2(w / 2.0, h / 2.0), vec2(w / 2.0, h / 2.0)).round();
        let window = (!windows.is_empty()).then_some(0);
        Picker { image, windows, tex: None, mode: Mode::Selection, sel, sel_before: sel, drag: None, window, pointer, pointer_tex: None, show_pointer }
    }

    fn image_rect(&self) -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(self.image.width() as f32, self.image.height() as f32))
    }

    fn window_rect(&self, i: usize) -> Rect {
        let a = &self.windows[i];
        Rect::from_min_size(pos2(a.x as f32, a.y as f32), vec2(a.w as f32, a.h as f32))
    }

    /// The part of the image the capture button takes, in its pixels.
    fn area(&self) -> Option<Rect> {
        match self.mode {
            Mode::Selection => Some(self.sel),
            Mode::Screen => Some(self.image_rect()),
            Mode::Window => self.window.map(|i| self.window_rect(i)),
        }
    }

    fn take(&self) -> Option<Outcome> {
        let a = self.area()?.intersect(self.image_rect());
        let (x0, y0) = (a.left().floor().max(0.0) as u32, a.top().floor().max(0.0) as u32);
        let (x1, y1) = (a.right().ceil() as u32, a.bottom().ceil() as u32);
        let (x1, y1) = (x1.min(self.image.width()), y1.min(self.image.height()));
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let mut shot = image::imageops::crop_imm(&self.image, x0, y0, x1 - x0, y1 - y0).to_image();
        if let Some(p) = self.pointer.as_ref().filter(|_| self.show_pointer) {
            image::imageops::overlay(&mut shot, &p.image, p.x as i64 - x0 as i64, p.y as i64 - y0 as i64);
        }
        Some(Outcome::Take(shot))
    }

    /// Draws the picker over the whole window; returns what the user decided, once they have.
    pub fn ui(&mut self, ui: &mut Ui) -> Option<Outcome> {
        let ctx = ui.ctx().clone();
        let full = ui.max_rect();
        let (iw, ih) = (self.image.width() as f32, self.image.height() as f32);
        let tex = self.tex.get_or_insert_with(|| {
            let img = egui::ColorImage::from_rgba_unmultiplied([self.image.width() as usize, self.image.height() as usize], self.image.as_raw());
            ctx.load_texture("picker-screen", img, egui::TextureOptions::LINEAR)
        });
        ui.painter().image(tex.id(), full, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);

        // image pixels <-> window points; the window covers the monitor, so this is the
        // monitor's own scale, and it stays right while the window is still becoming full-screen
        let (sx, sy) = (full.width() / iw, full.height() / ih);
        let to_screen = |r: Rect| Rect::from_min_max(pos2(full.left() + r.left() * sx, full.top() + r.top() * sy), pos2(full.left() + r.right() * sx, full.top() + r.bottom() * sy));
        let to_image = |p: Pos2| pos2(((p.x - full.left()) / sx).clamp(0.0, iw), ((p.y - full.top()) / sy).clamp(0.0, ih));

        if let Some(p) = self.pointer.as_ref().filter(|_| self.show_pointer) {
            let ptex = self.pointer_tex.get_or_insert_with(|| {
                let img = egui::ColorImage::from_rgba_unmultiplied([p.image.width() as usize, p.image.height() as usize], p.image.as_raw());
                ctx.load_texture("picker-pointer", img, egui::TextureOptions::LINEAR)
            });
            let r = Rect::from_min_size(pos2(p.x as f32, p.y as f32), vec2(p.image.width() as f32, p.image.height() as f32));
            ui.painter().image(ptex.id(), to_screen(r), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        }
        if ctx.input(|i| i.key_pressed(Key::P)) && self.pointer.is_some() {
            self.show_pointer = !self.show_pointer;
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            return Some(Outcome::Cancel);
        }
        if ctx.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space)) {
            if let Some(o) = self.take() {
                return Some(o);
            }
        }

        let pointer = ctx.input(|i| i.pointer.interact_pos());
        let bg = ui.interact(full, Id::new("picker-bg"), Sense::click_and_drag());
        let mut hovered_window = None;
        let mut outcome = None;

        match self.mode {
            Mode::Selection => {
                let s = to_screen(self.sel);
                let body = ui.interact(s, Id::new("picker-sel"), Sense::click_and_drag());
                let corners = [s.left_top(), s.right_top(), s.right_bottom(), s.left_bottom()];
                let corners_img = [self.sel.left_top(), self.sel.right_top(), self.sel.right_bottom(), self.sel.left_bottom()];
                let mut corner_started = None;
                for (i, c) in corners.iter().enumerate() {
                    let r = ui.interact(Rect::from_center_size(*c, Vec2::splat(26.0)), Id::new(("picker-corner", i)), Sense::drag());
                    let icon = if i % 2 == 0 { CursorIcon::ResizeNwSe } else { CursorIcon::ResizeNeSw };
                    if r.hovered() || r.dragged() {
                        ctx.set_cursor_icon(icon);
                    }
                    if r.drag_started() {
                        corner_started = Some(corners_img[(i + 2) % 4]);
                    }
                }
                if body.hovered() {
                    ctx.set_cursor_icon(CursorIcon::Move);
                } else if bg.hovered() {
                    ctx.set_cursor_icon(CursorIcon::Crosshair);
                }
                if body.double_clicked() {
                    outcome = self.take();
                }

                if let Some(anchor) = corner_started {
                    self.sel_before = self.sel;
                    self.drag = Some(Drag::Anchor(anchor));
                } else if body.drag_started() {
                    if let Some(p) = pointer {
                        self.sel_before = self.sel;
                        self.drag = Some(Drag::Move(to_image(p) - self.sel.min));
                    }
                } else if bg.drag_started() {
                    if let Some(p) = ctx.input(|i| i.pointer.press_origin()) {
                        self.sel_before = self.sel;
                        self.drag = Some(Drag::Anchor(to_image(p)));
                    }
                }
                if let (Some(d), Some(p)) = (self.drag, pointer) {
                    let p = to_image(p);
                    self.sel = match d {
                        Drag::Anchor(a) => Rect::from_two_pos(a, p).round(),
                        Drag::Move(off) => {
                            let size = self.sel.size();
                            let min = pos2((p.x - off.x).clamp(0.0, iw - size.x), (p.y - off.y).clamp(0.0, ih - size.y));
                            Rect::from_min_size(min, size).round()
                        }
                    };
                }
                if self.drag.is_some() && !ctx.input(|i| i.pointer.primary_down()) {
                    self.drag = None;
                    if self.sel.width() < MIN_SEL || self.sel.height() < MIN_SEL {
                        self.sel = self.sel_before;
                    }
                }
            }
            Mode::Screen => {
                if bg.double_clicked() {
                    outcome = self.take();
                }
            }
            Mode::Window => {
                if let Some(p) = pointer {
                    let p = to_image(p);
                    hovered_window = (0..self.windows.len()).find(|&i| self.window_rect(i).contains(p));
                }
                if hovered_window.is_some() {
                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                }
                if bg.clicked() && hovered_window.is_some() {
                    self.window = hovered_window;
                }
                if bg.double_clicked() && hovered_window.is_some() {
                    outcome = self.take();
                }
            }
        }

        // the screen is dimmed outside the chosen area
        let painter = ui.painter();
        let shade = Color32::from_black_alpha(140);
        match self.area().map(to_screen) {
            Some(a) => {
                let a = a.intersect(full);
                for r in [
                    Rect::from_min_max(full.min, pos2(full.right(), a.top())),
                    Rect::from_min_max(pos2(full.left(), a.bottom()), full.max),
                    Rect::from_min_max(pos2(full.left(), a.top()), pos2(a.left(), a.bottom())),
                    Rect::from_min_max(pos2(a.right(), a.top()), pos2(full.right(), a.bottom())),
                ] {
                    if r.is_positive() {
                        painter.rect_filled(r, CornerRadius::ZERO, shade);
                    }
                }
                painter.rect_stroke(a, CornerRadius::ZERO, Stroke::new(2.0, Color32::WHITE), StrokeKind::Inside);
                if self.mode == Mode::Selection {
                    for c in [a.left_top(), a.right_top(), a.right_bottom(), a.left_bottom()] {
                        painter.circle_filled(c, 9.0, Color32::WHITE);
                    }
                }
                // the size of what will be taken
                if self.mode != Mode::Screen || self.drag.is_some() {
                    let area = self.area().unwrap_or(Rect::NOTHING);
                    let text = format!("{} × {}", area.width().round() as i32, area.height().round() as i32);
                    let galley = painter.layout_no_wrap(text, regular(13.0), TEXT);
                    let size = galley.size() + vec2(16.0, 8.0);
                    let mut at = pos2(a.left(), a.top() - size.y - 8.0);
                    if at.y < full.top() + 4.0 {
                        at.y = a.top() + 8.0;
                        at.x = a.left() + 8.0;
                    }
                    let pill = Rect::from_min_size(at, size);
                    painter.rect_filled(pill, CornerRadius::same(6), Color32::from_black_alpha(190));
                    painter.galley(pill.min + vec2(8.0, 4.0), galley, TEXT);
                }
            }
            None => {
                painter.rect_filled(full, CornerRadius::ZERO, shade);
            }
        }
        if let Some(h) = hovered_window.filter(|h| Some(*h) != self.window) {
            painter.rect_stroke(to_screen(self.window_rect(h)).intersect(full), CornerRadius::ZERO, Stroke::new(2.0, ACCENT), StrokeKind::Inside);
        }

        // while the selection is being drawn or moved, the panel fades out of the way, so what
        // is underneath it can be seen
        let opacity = ui.ctx().animate_value_with_time(Id::new("picker-panel-opacity"), if self.drag.is_some() { 0.12 } else { 1.0 }, 0.15);
        if let Some(o) = ui.scope(|ui| {
            ui.multiply_opacity(opacity);
            self.panel_ui(ui, full)
        }).inner {
            return Some(o);
        }
        outcome
    }

    /// The panel at the bottom: the three modes, the capture button and the close button.
    fn panel_ui(&mut self, ui: &mut Ui, full: Rect) -> Option<Outcome> {
        let ctx = ui.ctx().clone();
        let (pad, gap, mode_w, mode_h) = (14.0, 8.0, 92.0, 76.0);
        let size = vec2(pad * 2.0 + mode_w * 3.0 + gap * 2.0, pad * 2.0 + mode_h + 12.0 + 56.0);
        let panel = Rect::from_min_size(pos2(full.center().x - size.x / 2.0, full.bottom() - 48.0 - size.y), size);
        // blocks the pointer from the selection underneath
        ui.interact(panel, Id::new("picker-panel"), Sense::click_and_drag());
        let painter = ui.painter();
        painter.rect_filled(panel.expand(1.0), CornerRadius::same(19), Color32::from_black_alpha(90));
        painter.rect_filled(panel, CornerRadius::same(18), PANEL);

        let modes = [(Mode::Selection, ic::SELECTION, "Selection"), (Mode::Screen, ic::MONITOR, "Screen"), (Mode::Window, ic::APP_WINDOW, "Window")];
        for (i, (mode, glyph, label)) in modes.into_iter().enumerate() {
            let r = Rect::from_min_size(panel.min + vec2(pad + i as f32 * (mode_w + gap), pad), vec2(mode_w, mode_h));
            let resp = ui.interact(r, Id::new(("picker-mode", i)), Sense::click());
            let on = self.mode == mode;
            let fill = if on {
                MODE_ON
            } else if resp.hovered() {
                MODE_HOVER
            } else {
                Color32::TRANSPARENT
            };
            ui.painter().rect_filled(r, CornerRadius::same(12), fill);
            let color = if on { TEXT } else { Color32::from_gray(0xd8) };
            icon(ui, r.center() - vec2(0.0, 11.0), glyph, 28.0, color);
            ui.painter().text(r.center() + vec2(0.0, 22.0), egui::Align2::CENTER_CENTER, label, regular(13.0), color);
            if resp.clicked() {
                self.mode = mode;
                self.drag = None;
            }
        }

        let shutter_c = pos2(panel.center().x, panel.bottom() - pad - 28.0);
        let shutter = ui.interact(Rect::from_center_size(shutter_c, Vec2::splat(56.0)), Id::new("picker-take"), Sense::click());
        let enabled = self.area().is_some();
        let ring = if enabled { Color32::WHITE } else { DIM };
        ui.painter().circle_stroke(shutter_c, 26.0, Stroke::new(3.0, ring));
        let inner = if !enabled {
            DIM
        } else if shutter.is_pointer_button_down_on() {
            Color32::from_gray(0xb8)
        } else if shutter.hovered() {
            Color32::from_gray(0xe4)
        } else {
            Color32::WHITE
        };
        ui.painter().circle_filled(shutter_c, 21.0, inner);
        if shutter.hovered() {
            ctx.set_cursor_icon(CursorIcon::PointingHand);
        }

        // the mouse pointer on or off, at the right of the capture button
        if self.pointer.is_some() {
            let c = pos2(panel.right() - pad - 46.0, shutter_c.y);
            let resp = ui.interact(Rect::from_center_size(c, Vec2::splat(40.0)), Id::new("picker-pointer"), Sense::click()).on_hover_text("Show Pointer (P)");
            let fill = match (self.show_pointer, resp.hovered()) {
                (true, _) => Color32::from_gray(0xe8),
                (false, true) => MODE_ON,
                (false, false) => MODE_HOVER,
            };
            ui.painter().circle_filled(c, 20.0, fill);
            icon(ui, c, ic::CURSOR, 20.0, if self.show_pointer { PANEL } else { TEXT });
            if resp.clicked() {
                self.show_pointer = !self.show_pointer;
            }
        }

        let close_c = pos2(panel.right() - 4.0, panel.top() + 4.0);
        let close = ui.interact(Rect::from_center_size(close_c, Vec2::splat(38.0)), Id::new("picker-close"), Sense::click());
        let fill = if close.hovered() { Color32::from_rgb(0x4a, 0x4a, 0x4e) } else { Color32::from_rgb(0x3a, 0x3a, 0x3e) };
        ui.painter().circle_filled(close_c, 18.0, fill);
        icon(ui, close_c, ic::X, 18.0, TEXT);

        if close.clicked() {
            return Some(Outcome::Cancel);
        }
        if shutter.clicked() {
            return self.take();
        }
        None
    }
}
