//! Small painted widgets in the style of the reference pictures.

use egui::{Align2, Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

pub const SIDEBAR: Color32 = Color32::from_rgb(0x2e, 0x2e, 0x32);
pub const CANVAS: Color32 = Color32::from_rgb(0x1d, 0x1d, 0x20);
pub const CARD: Color32 = Color32::from_rgb(0x3e, 0x3e, 0x42);
pub const BTN: Color32 = Color32::from_rgb(0x42, 0x42, 0x46);
pub const BTN_HOVER: Color32 = Color32::from_rgb(0x4c, 0x4c, 0x50);
pub const BTN_SEL: Color32 = Color32::from_rgb(0x84, 0x84, 0x86);
pub const ACCENT: Color32 = Color32::from_rgb(0x35, 0x84, 0xe4);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(0x46, 0x92, 0xec);
pub const PILL: Color32 = Color32::from_rgb(0x0a, 0x0a, 0x0b);
pub const SEP: Color32 = Color32::from_rgb(0x4d, 0x4d, 0x51);
pub const CARD_SEP: Color32 = Color32::from_rgb(0x28, 0x28, 0x2c);
pub const TEXT: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);
pub const DIM: Color32 = Color32::from_rgb(0x93, 0x93, 0x95);
pub const STEP: Color32 = Color32::from_rgb(0x52, 0x52, 0x56);
pub const SWITCH_OFF: Color32 = Color32::from_rgb(0x5b, 0x5b, 0x5e);
pub const KNOB: Color32 = Color32::from_rgb(0xd2, 0xd2, 0xd2);
pub const POPOVER: Color32 = Color32::from_rgb(0x38, 0x38, 0x3c);

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}
pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}
pub fn icon_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

pub fn icon(ui: &Ui, center: Pos2, glyph: &str, size: f32, color: Color32) {
    ui.painter().text(center, Align2::CENTER_CENTER, glyph, icon_font(size), color);
}

/// A round icon button (tool grid, header buttons).
pub fn round_icon_button(ui: &mut Ui, rect: Rect, id: egui::Id, glyph: &str, size: f32, selected: bool, bg: Option<Color32>, enabled: bool) -> Response {
    let resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    let r = rect.width().min(rect.height()) / 2.0;
    let fill = if selected {
        Some(BTN)
    } else if resp.hovered() && enabled {
        Some(Color32::from_white_alpha(18))
    } else {
        bg
    };
    if let Some(f) = fill {
        ui.painter().circle_filled(rect.center(), r, f);
    }
    let col = if enabled { TEXT } else { Color32::from_white_alpha(70) };
    icon(ui, rect.center(), glyph, size, col);
    resp
}

/// A rounded pill button with text and/or an icon.
pub fn pill_button(ui: &mut Ui, rect: Rect, id: egui::Id, label: &str, glyph: Option<&str>, fill: Color32, hover: Color32, radius: f32) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    let f = if resp.hovered() { hover } else { fill };
    ui.painter().rect_filled(rect, CornerRadius::same(radius.min(127.0) as u8), f);
    match (glyph, label.is_empty()) {
        (Some(g), true) => icon(ui, rect.center(), g, 18.0, TEXT),
        (Some(g), false) => {
            let galley = ui.painter().layout_no_wrap(label.to_string(), bold(15.0), TEXT);
            let total = 18.0 + 6.0 + galley.size().x;
            let x0 = rect.center().x - total / 2.0;
            icon(ui, pos2(x0 + 9.0, rect.center().y), g, 16.0, TEXT);
            ui.painter().galley(pos2(x0 + 24.0, rect.center().y - galley.size().y / 2.0), galley, TEXT);
        }
        (None, _) => {
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, bold(15.0), TEXT);
        }
    }
    resp
}

pub fn section_title(ui: &mut Ui, text: &str) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    ui.painter().text(pos2(rect.left(), rect.center().y + 2.0), Align2::LEFT_CENTER, text, bold(15.0), TEXT);
    rect
}

/// A rounded card with rows separated by thin lines. Returns row rects.
pub fn card_rows(ui: &mut Ui, heights: &[f32]) -> Vec<Rect> {
    let total: f32 = heights.iter().sum();
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), total), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(12), CARD);
    let mut rows = Vec::new();
    let mut y = rect.top();
    for (i, h) in heights.iter().enumerate() {
        let r = Rect::from_min_size(pos2(rect.left(), y), vec2(rect.width(), *h));
        if i > 0 {
            ui.painter().hline(rect.x_range(), y, Stroke::new(1.0, CARD_SEP));
        }
        rows.push(r);
        y += h;
    }
    rows
}

pub fn row_label(ui: &Ui, row: Rect, text: &str, enabled: bool) {
    ui.painter().text(
        pos2(row.left() + 14.0, row.center().y),
        Align2::LEFT_CENTER,
        text,
        regular(14.0),
        if enabled { TEXT } else { DIM },
    );
}

pub fn small_round(ui: &mut Ui, center: Pos2, id: egui::Id, glyph: &str, enabled: bool) -> Response {
    let rect = Rect::from_center_size(center, vec2(28.0, 28.0));
    let resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    let fill = if resp.hovered() && enabled { Color32::from_rgb(0x5e, 0x5e, 0x62) } else { STEP };
    ui.painter().circle_filled(center, 14.0, if enabled { fill } else { Color32::from_rgb(0x48, 0x48, 0x4c) });
    icon(ui, center, glyph, 14.0, if enabled { TEXT } else { DIM });
    resp
}

/// "Label ... value (-) (+)" row. Returns the new value.
pub fn stepper_row(ui: &mut Ui, row: Rect, id: &str, label: &str, value: i32, min: i32, max: i32, step: i32, enabled: bool) -> i32 {
    row_label(ui, row, label, enabled);
    let plus_c = pos2(row.right() - 30.0, row.center().y);
    let minus_c = pos2(row.right() - 70.0, row.center().y);
    ui.painter().text(
        pos2(minus_c.x - 26.0, row.center().y),
        Align2::RIGHT_CENTER,
        value.to_string(),
        regular(14.0),
        if enabled { TEXT } else { DIM },
    );
    let mut v = value;
    if small_round(ui, minus_c, egui::Id::new((id, "minus")), egui_phosphor::regular::MINUS, enabled).clicked() {
        v = (v - step).max(min);
    }
    if small_round(ui, plus_c, egui::Id::new((id, "plus")), egui_phosphor::regular::PLUS, enabled).clicked() {
        v = (v + step).min(max);
    }
    v
}

pub fn switch(ui: &mut Ui, center_right: Pos2, id: egui::Id, on: &mut bool) -> Response {
    let rect = Rect::from_min_size(pos2(center_right.x - 46.0, center_right.y - 13.0), vec2(46.0, 26.0));
    let resp = ui.interact(rect, id, Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    let t = ui.ctx().animate_bool(id, *on);
    let track = lerp_color(SWITCH_OFF, ACCENT, t);
    ui.painter().rect_filled(rect, CornerRadius::same(13), track);
    let x = egui::lerp(rect.left() + 13.0..=rect.right() - 13.0, t);
    ui.painter().circle_filled(pos2(x, rect.center().y), 10.0, if *on { TEXT } else { KNOB });
    resp
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

/// Horizontal slider with blue fill and a grey knob. Returns true when changed.
pub fn slider(ui: &mut Ui, rect: Rect, id: egui::Id, value: &mut f32, min: f32, max: f32, enabled: bool) -> bool {
    let resp = ui.interact(rect, id, if enabled { Sense::click_and_drag() } else { Sense::hover() });
    let mut changed = false;
    let track_l = rect.left() + 10.0;
    let track_r = rect.right() - 10.0;
    if enabled {
        if let Some(p) = resp.interact_pointer_pos() {
            if resp.dragged() || resp.clicked() || resp.is_pointer_button_down_on() {
                let t = ((p.x - track_l) / (track_r - track_l)).clamp(0.0, 1.0);
                let nv = min + t * (max - min);
                if (nv - *value).abs() > f32::EPSILON {
                    *value = nv;
                    changed = true;
                }
            }
        }
    }
    let t = ((*value - min) / (max - min)).clamp(0.0, 1.0);
    let y = rect.center().y;
    let kx = track_l + t * (track_r - track_l);
    let alpha = if enabled { 255 } else { 110 };
    let track_bg = Color32::from_rgba_unmultiplied(0x5b, 0x5b, 0x5e, alpha);
    let fill = Color32::from_rgba_unmultiplied(0x35, 0x84, 0xe4, alpha);
    ui.painter().line_segment([pos2(track_l, y), pos2(track_r, y)], Stroke::new(4.0, track_bg));
    ui.painter().line_segment([pos2(track_l, y), pos2(kx, y)], Stroke::new(4.0, fill));
    ui.painter().circle_filled(pos2(kx, y), 10.0, Color32::from_rgba_unmultiplied(0xd2, 0xd2, 0xd2, alpha));
    changed
}

pub fn checker(ui: &Ui, rect: Rect, cell: f32, radius: u8) {
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, CornerRadius::same(radius), Color32::from_gray(0xee));
    let nx = (rect.width() / cell).ceil() as i32;
    let ny = (rect.height() / cell).ceil() as i32;
    let mut mesh = egui::Mesh::default();
    for y in 0..ny {
        for x in 0..nx {
            if (x + y) % 2 == 0 {
                let r = Rect::from_min_size(pos2(rect.left() + x as f32 * cell, rect.top() + y as f32 * cell), Vec2::splat(cell)).intersect(rect);
                mesh.add_colored_rect(r, Color32::from_gray(0xbf));
            }
        }
    }
    if radius == 0 {
        painter.add(mesh);
    } else {
        // approximate rounding by drawing the mesh then re-covering the corners
        painter.add(mesh);
        let r = radius as f32;
        let bg = SIDEBAR;
        for (cx, cy, sx, sy) in [
            (rect.left(), rect.top(), 1.0, 1.0),
            (rect.right(), rect.top(), -1.0, 1.0),
            (rect.left(), rect.bottom(), 1.0, -1.0),
            (rect.right(), rect.bottom(), -1.0, -1.0),
        ] {
            let mut pts = vec![pos2(cx, cy)];
            for i in 0..=8 {
                let a = i as f32 / 8.0 * std::f32::consts::FRAC_PI_2;
                let ox = cx + sx * (r - r * a.cos());
                let oy = cy + sy * (r - r * a.sin());
                pts.push(pos2(ox, oy));
            }
            painter.add(egui::Shape::convex_polygon(pts, bg, Stroke::NONE));
        }
    }
}

/// A colour dot: filled circle, checkered when transparent, with a check mark when selected.
pub fn color_dot(ui: &mut Ui, center: Pos2, r: f32, id: egui::Id, color: Color32, selected: bool, enabled: bool) -> Response {
    let rect = Rect::from_center_size(center, Vec2::splat(r * 2.0 + 4.0));
    let resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    let dim = |c: Color32| if enabled { c } else { lerp_color(c, SIDEBAR, 0.55) };
    if color.a() == 0 {
        p.circle_filled(center, r, dim(Color32::from_gray(0xee)));
        for (dx, dy) in [(-0.5, -0.5), (0.5, 0.5)] {
            p.rect_filled(
                Rect::from_center_size(center + vec2(dx * r * 0.7, dy * r * 0.7), Vec2::splat(r * 0.7)),
                CornerRadius::ZERO,
                dim(Color32::from_gray(0xaa)),
            );
        }
        p.circle_stroke(center, r + 1.5, Stroke::new(3.0, SIDEBAR));
    } else {
        p.circle_filled(center, r, dim(color));
    }
    if resp.hovered() && enabled {
        p.circle_stroke(center, r + 1.0, Stroke::new(1.5, Color32::from_white_alpha(90)));
    }
    if selected {
        let lum = color.r() as f32 * 0.3 + color.g() as f32 * 0.59 + color.b() as f32 * 0.11;
        let mark = if lum > 170.0 && color.a() > 0 { Color32::BLACK } else { TEXT };
        icon(ui, center, egui_phosphor::regular::CHECK, r * 1.0, mark);
    }
    resp
}

pub fn rainbow_dot(ui: &mut Ui, center: Pos2, r: f32, id: egui::Id) -> Response {
    let rect = Rect::from_center_size(center, Vec2::splat(r * 2.0 + 4.0));
    let resp = ui.interact(rect, id, Sense::click());
    // A mesh is drawn without the smoothing that circles get, so its edge fades out over one
    // screen pixel here: an inner ring of the colours and an outer, clear one.
    let feather = 1.0 / ui.ctx().pixels_per_point();
    let mut mesh = egui::Mesh::default();
    let n = 72;
    mesh.colored_vertex(center, Color32::WHITE);
    for i in 0..=n {
        let a = i as f32 / n as f32 * std::f32::consts::TAU;
        let dir = vec2(a.cos(), a.sin());
        let c = egui::ecolor::Hsva::new(i as f32 / n as f32, 0.55, 1.0, 1.0);
        mesh.colored_vertex(center + dir * (r - feather / 2.0), Color32::from(c));
        mesh.colored_vertex(center + dir * (r + feather / 2.0), Color32::TRANSPARENT);
    }
    for i in 0..n {
        let (inner, outer, next_inner, next_outer) = (1 + 2 * i, 2 + 2 * i, 3 + 2 * i, 4 + 2 * i);
        mesh.add_triangle(0, inner, next_inner);
        mesh.add_triangle(inner, outer, next_outer);
        mesh.add_triangle(inner, next_outer, next_inner);
    }
    ui.painter().add(mesh);
    resp
}

pub fn three_dots_icon(ui: &mut Ui, center: Pos2, id: egui::Id, enabled: bool) -> Response {
    let rect = Rect::from_center_size(center, Vec2::splat(28.0));
    let resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    let col = if enabled { TEXT } else { Color32::from_white_alpha(60) };
    let p = ui.painter();
    for (dx, dy) in [(0.0, -4.0), (-4.5, 3.0), (4.5, 3.0)] {
        p.circle_stroke(center + vec2(dx, dy), 3.6, Stroke::new(1.6, col));
    }
    resp
}

pub fn outline_rect(ui: &Ui, rect: Rect, r: u8, color: Color32, w: f32) {
    ui.painter().rect_stroke(rect, CornerRadius::same(r), Stroke::new(w, color), StrokeKind::Inside);
}

/// A colour picker without see-through: the colour as `#RRGGBB` with a button that copies it
/// and one that turns the eyedropper on and off (`picking`), a square of saturation and
/// brightness and a strip of hues. Returns `true` on a change.
pub fn color_picker(ui: &mut Ui, color: &mut Color32, picking: &mut bool) -> bool {
    use egui::ecolor::HsvaGamma;
    let id = ui.id().with("color-picker");
    // wide enough for #RRGGBB in full next to the copy button
    let side = 150.0;
    // the hue is kept while the colour is a grey, which has none of its own
    let kept = ui.data(|d| d.get_temp::<(Color32, HsvaGamma)>(id)).filter(|(c, _)| c == color).map(|(_, h)| h);
    let mut hsv = kept.unwrap_or_else(|| HsvaGamma::from(*color));
    let mut changed = false;

    // the colour as text: what is typed takes effect as soon as it is a colour
    ui.horizontal(|ui| {
        let hex = format!("#{:02X}{:02X}{:02X}", color.r(), color.g(), color.b());
        let text_id = id.with("hex");
        let mut text = ui.data(|d| d.get_temp::<String>(text_id)).unwrap_or_else(|| hex.clone());
        let field = ui.add(egui::TextEdit::singleline(&mut text).font(egui::TextStyle::Monospace).desired_width(side - 72.0).char_limit(7));
        if field.changed() {
            if let Some(c) = parse_hex_color(&text) {
                hsv = HsvaGamma::from(c);
                changed = true;
            }
        }
        if field.has_focus() {
            ui.data_mut(|d| d.insert_temp(text_id, text));
        } else {
            ui.data_mut(|d| d.remove::<String>(text_id));
        }
        let copied_id = id.with("copied");
        let now = ui.input(|i| i.time);
        let copied = ui.data(|d| d.get_temp::<f64>(copied_id)).is_some_and(|t| now - t < 1.2);
        let glyph = if copied { egui_phosphor::regular::CHECK } else { egui_phosphor::regular::COPY };
        let btn = ui.add(egui::Button::new(egui::RichText::new(glyph).font(icon_font(15.0))).min_size(vec2(28.0, 24.0)));
        if btn.on_hover_text(crate::i18n::tr("Copy the colour")).clicked() {
            ui.ctx().copy_text(hex);
            ui.data_mut(|d| d.insert_temp(copied_id, now));
        }
        if copied {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
        let drop = ui.add(egui::Button::new(egui::RichText::new(egui_phosphor::regular::EYEDROPPER).font(icon_font(15.0))).min_size(vec2(28.0, 24.0)).selected(*picking));
        if drop.on_hover_text(crate::i18n::tr("Pick a colour from the picture (Esc to stop)")).clicked() {
            *picking = !*picking;
        }
    });

    // saturation from left to right, brightness from bottom to top
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::click_and_drag());
    if let Some(p) = resp.interact_pointer_pos() {
        hsv.s = ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        hsv.v = ((rect.bottom() - p.y) / rect.height()).clamp(0.0, 1.0);
        changed = true;
    }
    let n = 16;
    let mut mesh = egui::Mesh::default();
    for yi in 0..=n {
        for xi in 0..=n {
            let (s, v) = (xi as f32 / n as f32, 1.0 - yi as f32 / n as f32);
            let at = rect.min + vec2(s * rect.width(), (1.0 - v) * rect.height());
            mesh.colored_vertex(at, HsvaGamma { s, v, a: 1.0, ..hsv }.into());
        }
    }
    for yi in 0..n {
        for xi in 0..n {
            let k = yi * (n + 1) + xi;
            mesh.add_triangle(k, k + 1, k + n + 2);
            mesh.add_triangle(k, k + n + 2, k + n + 1);
        }
    }
    ui.painter().add(mesh);
    let at = pos2(rect.left() + hsv.s * rect.width(), rect.bottom() - hsv.v * rect.height());
    let picked: Color32 = HsvaGamma { a: 1.0, ..hsv }.into();
    let ring = if hsv.v > 0.6 && hsv.s < 0.5 { Color32::BLACK } else { Color32::WHITE };
    ui.painter().circle(at, 6.0, picked, Stroke::new(1.5, ring));

    // the hues
    let (bar, resp) = ui.allocate_exact_size(vec2(side, 18.0), Sense::click_and_drag());
    if let Some(p) = resp.interact_pointer_pos() {
        hsv.h = ((p.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
        changed = true;
    }
    let n = 36;
    let mut mesh = egui::Mesh::default();
    for i in 0..=n {
        let h = i as f32 / n as f32;
        let c: Color32 = HsvaGamma { h, s: 1.0, v: 1.0, a: 1.0 }.into();
        let x = bar.left() + h * bar.width();
        mesh.colored_vertex(pos2(x, bar.top()), c);
        mesh.colored_vertex(pos2(x, bar.bottom()), c);
    }
    for i in 0..n {
        let k = 2 * i;
        mesh.add_triangle(k, k + 1, k + 3);
        mesh.add_triangle(k, k + 3, k + 2);
    }
    ui.painter().add(mesh);
    let x = bar.left() + hsv.h * bar.width();
    let knob = Rect::from_center_size(pos2(x, bar.center().y), vec2(6.0, bar.height() + 4.0));
    ui.painter().rect(knob, CornerRadius::same(3), Color32::from(HsvaGamma { s: 1.0, v: 1.0, a: 1.0, ..hsv }), Stroke::new(1.5, Color32::WHITE), StrokeKind::Middle);

    if changed {
        *color = HsvaGamma { a: 1.0, ..hsv }.into();
    }
    ui.data_mut(|d| d.insert_temp(id, (*color, hsv)));
    changed
}

/// `#RRGGBB`, `RRGGBB` or `#RGB` as a colour.
pub fn parse_hex_color(text: &str) -> Option<Color32> {
    let t = text.trim().trim_start_matches('#');
    let digit = |i: usize, len: usize| u8::from_str_radix(t.get(i..i + len)?, 16).ok();
    match t.len() {
        6 => Some(Color32::from_rgb(digit(0, 2)?, digit(2, 2)?, digit(4, 2)?)),
        3 => Some(Color32::from_rgb(digit(0, 1)? * 17, digit(1, 1)? * 17, digit(2, 1)? * 17)),
        _ => None,
    }
}
