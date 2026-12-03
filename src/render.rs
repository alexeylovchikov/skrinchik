//! One render path: the same function draws the preview and the exported picture.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use egui::Color32;
use image::RgbaImage;
use std::sync::Arc;
use tiny_skia as sk;

pub type P = [f32; 2];

// ---------------------------------------------------------------- fonts

static INTER_REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
static INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");
static INTER_BOLD: &[u8] = include_bytes!("../assets/fonts/Inter-Bold.ttf");
static MONO: &[u8] = include_bytes!("../assets/fonts/DejaVuSansMono.ttf");

pub fn font_regular_bytes() -> &'static [u8] {
    INTER_REGULAR
}
pub fn font_semibold_bytes() -> &'static [u8] {
    INTER_SEMIBOLD
}
pub fn font_bold_bytes() -> &'static [u8] {
    INTER_BOLD
}
pub fn font_mono_bytes() -> &'static [u8] {
    MONO
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FontChoice {
    Sans,
    SansBold,
    Mono,
}

impl FontChoice {
    pub const ALL: [FontChoice; 3] = [FontChoice::Sans, FontChoice::SansBold, FontChoice::Mono];
    pub fn label(self) -> &'static str {
        match self {
            FontChoice::Sans => "Inter",
            FontChoice::SansBold => "Inter Bold",
            FontChoice::Mono => "DejaVu Mono",
        }
    }
    pub fn font(self) -> FontRef<'static> {
        let b = match self {
            FontChoice::Sans => INTER_REGULAR,
            FontChoice::SansBold => INTER_BOLD,
            FontChoice::Mono => MONO,
        };
        FontRef::try_from_slice(b).expect("bundled font")
    }
}

// ---------------------------------------------------------------- document model

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Pen,
    Text,
    Line,
    Arrow,
    Rect,
    Oval,
    Highlighter,
    Censor,
    Number,
}

impl Tool {
    pub const GRID: [Tool; 10] = [
        Tool::Select,
        Tool::Pen,
        Tool::Text,
        Tool::Line,
        Tool::Arrow,
        Tool::Rect,
        Tool::Oval,
        Tool::Highlighter,
        Tool::Censor,
        Tool::Number,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Tool::Select => "Select",
            Tool::Pen => "Pen",
            Tool::Text => "Text",
            Tool::Line => "Line",
            Tool::Arrow => "Arrow",
            Tool::Rect => "Rectangle",
            Tool::Oval => "Oval",
            Tool::Highlighter => "Highlighter",
            Tool::Censor => "Censor",
            Tool::Number => "Number",
        }
    }
    pub fn key_hint(self) -> &'static str {
        match self {
            Tool::Select => "0 / S",
            Tool::Pen => "1 / P",
            Tool::Text => "2 / T",
            Tool::Line => "3 / L",
            Tool::Arrow => "4 / A",
            Tool::Rect => "5 / R",
            Tool::Oval => "6 / O",
            Tool::Highlighter => "7 / H",
            Tool::Censor => "8 / C",
            Tool::Number => "9 / N",
        }
    }
}

#[derive(Clone, Debug)]
pub enum Shape {
    Pen { pts: Vec<P>, color: Color32, width: f32 },
    Highlight { pts: Vec<P>, color: Color32, width: f32 },
    Line { a: P, b: P, color: Color32, width: f32 },
    Arrow { a: P, b: P, color: Color32, width: f32 },
    Rect { a: P, b: P, color: Color32, width: f32, fill: Color32 },
    Oval { a: P, b: P, color: Color32, width: f32, fill: Color32 },
    Censor { a: P, b: P, block: f32 },
    Text { pos: P, text: String, color: Color32, size: f32, fill: Color32, outline: Color32, font: FontChoice },
    Number { pos: P, radius: f32, color: Color32, fill: Color32, border: Color32 },
}

impl Shape {
    pub fn bounds(&self) -> [f32; 4] {
        fn pts_bounds(pts: &[P], pad: f32) -> [f32; 4] {
            let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            for p in pts {
                b[0] = b[0].min(p[0]);
                b[1] = b[1].min(p[1]);
                b[2] = b[2].max(p[0]);
                b[3] = b[3].max(p[1]);
            }
            [b[0] - pad, b[1] - pad, b[2] + pad, b[3] + pad]
        }
        match self {
            Shape::Pen { pts, width, .. } | Shape::Highlight { pts, width, .. } => pts_bounds(pts, width / 2.0),
            Shape::Line { a, b, width, .. } | Shape::Arrow { a, b, width, .. } => pts_bounds(&[*a, *b], width * 2.0),
            Shape::Rect { a, b, width, .. } | Shape::Oval { a, b, width, .. } => pts_bounds(&[*a, *b], width / 2.0),
            Shape::Censor { a, b, .. } => pts_bounds(&[*a, *b], 0.0),
            Shape::Text { pos, text, size, font, .. } => {
                let (w, h) = measure_text(text, *size, *font);
                let pad = size * 0.3;
                [pos[0] - pad, pos[1] - pad, pos[0] + w + pad, pos[1] + h + pad]
            }
            Shape::Number { pos, radius, .. } => [pos[0] - radius, pos[1] - radius, pos[0] + radius, pos[1] + radius],
        }
    }

    pub fn translate(&mut self, d: P) {
        let mv = |p: &mut P| {
            p[0] += d[0];
            p[1] += d[1];
        };
        match self {
            Shape::Pen { pts, .. } | Shape::Highlight { pts, .. } => pts.iter_mut().for_each(mv),
            Shape::Line { a, b, .. }
            | Shape::Arrow { a, b, .. }
            | Shape::Rect { a, b, .. }
            | Shape::Oval { a, b, .. }
            | Shape::Censor { a, b, .. } => {
                mv(a);
                mv(b);
            }
            Shape::Text { pos, .. } | Shape::Number { pos, .. } => mv(pos),
        }
    }

    /// The two end points of shapes defined by a drag, for resize handles.
    pub fn ends_mut(&mut self) -> Option<(&mut P, &mut P)> {
        match self {
            Shape::Line { a, b, .. }
            | Shape::Arrow { a, b, .. }
            | Shape::Rect { a, b, .. }
            | Shape::Oval { a, b, .. }
            | Shape::Censor { a, b, .. } => Some((a, b)),
            _ => None,
        }
    }

    pub fn map_points(&mut self, f: &dyn Fn(P) -> P) {
        let ap = |p: &mut P| *p = f(*p);
        match self {
            Shape::Pen { pts, .. } | Shape::Highlight { pts, .. } => pts.iter_mut().for_each(ap),
            Shape::Line { a, b, .. }
            | Shape::Arrow { a, b, .. }
            | Shape::Rect { a, b, .. }
            | Shape::Oval { a, b, .. }
            | Shape::Censor { a, b, .. } => {
                ap(a);
                ap(b);
            }
            Shape::Text { pos, .. } | Shape::Number { pos, .. } => ap(pos),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BgMode {
    None,
    Solid,
    Gradient,
    Image,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GradKind {
    Linear,
    Radial,
    Conic,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Gradient {
    pub kind: GradKind,
    pub angle: f32,
    pub a: Color32,
    pub b: Color32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Aspect(pub Option<f32>);

pub const ASPECTS: [(&str, Option<f32>); 10] = [
    ("Auto", None),
    ("1:1", Some(1.0)),
    ("16:9", Some(16.0 / 9.0)),
    ("4:3", Some(4.0 / 3.0)),
    ("3:2", Some(1.5)),
    ("2:3", Some(2.0 / 3.0)),
    ("3:4", Some(0.75)),
    ("9:16", Some(9.0 / 16.0)),
    ("21:9", Some(21.0 / 9.0)),
    ("Golden", Some(1.618)),
];

#[derive(Clone)]
pub struct Settings {
    pub mode: BgMode,
    pub solid: Color32,
    pub grad: Gradient,
    pub bg_image: Option<Arc<RgbaImage>>,
    pub padding: i32,
    pub radius: i32,
    pub aspect: usize,
    pub shadow: i32,
    pub auto_balance: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            mode: BgMode::None,
            solid: Color32::from_rgb(0x35, 0x84, 0xe4),
            grad: Gradient {
                kind: GradKind::Linear,
                angle: 120.0,
                a: Color32::from_rgb(0x3f, 0xd6, 0xc6),
                b: Color32::from_rgb(0x2b, 0x6f, 0xd6),
            },
            bg_image: None,
            padding: 5,
            radius: 2,
            aspect: 0,
            shadow: 5,
            auto_balance: false,
        }
    }
}

/// Where the base image's pixel (0,0) lands in the output, and the output size.
#[derive(Clone, Copy, Debug, Default)]
pub struct Layout {
    pub out_w: u32,
    pub out_h: u32,
    pub off: P,
}

// ---------------------------------------------------------------- helpers

fn sk_color(c: Color32) -> sk::Color {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    sk::Color::from_rgba8(r, g, b, a)
}

fn paint_of(c: Color32) -> sk::Paint<'static> {
    let mut p = sk::Paint::default();
    p.set_color(sk_color(c));
    p.anti_alias = true;
    p
}

pub fn to_pixmap(img: &RgbaImage) -> sk::Pixmap {
    let mut pm = sk::Pixmap::new(img.width().max(1), img.height().max(1)).unwrap();
    let data = pm.data_mut();
    for (d, s) in data.chunks_exact_mut(4).zip(img.as_raw().chunks_exact(4)) {
        let a = s[3] as u32;
        d[0] = ((s[0] as u32 * a + 127) / 255) as u8;
        d[1] = ((s[1] as u32 * a + 127) / 255) as u8;
        d[2] = ((s[2] as u32 * a + 127) / 255) as u8;
        d[3] = s[3];
    }
    pm
}

pub fn from_pixmap(pm: sk::Pixmap) -> RgbaImage {
    let (w, h) = (pm.width(), pm.height());
    RgbaImage::from_raw(w, h, pm.take_demultiplied()).unwrap()
}

pub fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<sk::Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    if r <= 0.01 {
        return Some(sk::PathBuilder::from_rect(sk::Rect::from_xywh(x, y, w, h)?));
    }
    let k = 0.552_284_8 * r;
    let mut pb = sk::PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn smooth_path(pts: &[P]) -> Option<sk::Path> {
    let mut pb = sk::PathBuilder::new();
    if pts.is_empty() {
        return None;
    }
    pb.move_to(pts[0][0], pts[0][1]);
    if pts.len() == 1 {
        pb.line_to(pts[0][0] + 0.01, pts[0][1] + 0.01);
    } else if pts.len() == 2 {
        pb.line_to(pts[1][0], pts[1][1]);
    } else {
        for i in 1..pts.len() - 1 {
            let m = [(pts[i][0] + pts[i + 1][0]) / 2.0, (pts[i][1] + pts[i + 1][1]) / 2.0];
            pb.quad_to(pts[i][0], pts[i][1], m[0], m[1]);
        }
        let l = pts[pts.len() - 1];
        pb.line_to(l[0], l[1]);
    }
    pb.finish()
}

fn norm_rect(a: P, b: P) -> (f32, f32, f32, f32) {
    let x = a[0].min(b[0]);
    let y = a[1].min(b[1]);
    (x, y, (a[0] - b[0]).abs().max(0.5), (a[1] - b[1]).abs().max(0.5))
}

/// Blend a coloured coverage value into a premultiplied pixmap.
fn blend_px(data: &mut [u8], w: u32, h: u32, x: i32, y: i32, c: [u8; 4], cov: f32) {
    if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
        return;
    }
    let a = (c[3] as f32 / 255.0) * cov.clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let i = ((y as u32 * w + x as u32) * 4) as usize;
    let inv = 1.0 - a;
    for k in 0..3 {
        data[i + k] = (c[k] as f32 * a + data[i + k] as f32 * inv).round().min(255.0) as u8;
    }
    data[i + 3] = (255.0 * a + data[i + 3] as f32 * inv).round().min(255.0) as u8;
}

// ---------------------------------------------------------------- text

pub fn measure_text(text: &str, size: f32, font: FontChoice) -> (f32, f32) {
    let f = font.font();
    let sf = f.as_scaled(PxScale::from(size));
    let line_h = sf.height() + sf.line_gap();
    let mut w: f32 = 0.0;
    let lines: Vec<&str> = text.split('\n').collect();
    for line in &lines {
        let mut lw = 0.0;
        let mut prev = None;
        for ch in line.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                lw += sf.kern(p, id);
            }
            lw += sf.h_advance(id);
            prev = Some(id);
        }
        w = w.max(lw);
    }
    (w.max(size * 0.3), line_h * lines.len().max(1) as f32 - sf.line_gap())
}

/// Draw text with its top-left at (x, y).
pub fn draw_text(pm: &mut sk::Pixmap, text: &str, x: f32, y: f32, size: f32, font: FontChoice, color: Color32) {
    let f = font.font();
    let sf = f.as_scaled(PxScale::from(size));
    let line_h = sf.height() + sf.line_gap();
    let c = color.to_srgba_unmultiplied();
    let (w, h) = (pm.width(), pm.height());
    let data = pm.data_mut();
    for (li, line) in text.split('\n').enumerate() {
        let mut cx = x;
        let base = y + sf.ascent() + li as f32 * line_h;
        let mut prev = None;
        for ch in line.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                cx += sf.kern(p, id);
            }
            let g = id.with_scale_and_position(PxScale::from(size), ab_glyph::point(cx, base));
            if let Some(o) = f.outline_glyph(g) {
                let bb = o.px_bounds();
                o.draw(|gx, gy, cov| {
                    blend_px(data, w, h, bb.min.x as i32 + gx as i32, bb.min.y as i32 + gy as i32, c, cov);
                });
            }
            cx += sf.h_advance(id);
            prev = Some(id);
        }
    }
}

// ---------------------------------------------------------------- shapes

fn pixelate(pm: &mut sk::Pixmap, a: P, b: P, block: f32) {
    let (x, y, w, h) = norm_rect(a, b);
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let x0 = (x.floor() as i32).clamp(0, pw);
    let y0 = (y.floor() as i32).clamp(0, ph);
    let x1 = ((x + w).ceil() as i32).clamp(0, pw);
    let y1 = ((y + h).ceil() as i32).clamp(0, ph);
    let bs = block.max(2.0).round() as i32;
    let data = pm.data_mut();
    let mut by = y0;
    while by < y1 {
        let mut bx = x0;
        let ey = (by + bs).min(y1);
        while bx < x1 {
            let ex = (bx + bs).min(x1);
            let mut sum = [0u32; 4];
            let mut n = 0u32;
            for yy in by..ey {
                for xx in bx..ex {
                    let i = ((yy * pw + xx) * 4) as usize;
                    for k in 0..4 {
                        sum[k] += data[i + k] as u32;
                    }
                    n += 1;
                }
            }
            if n > 0 {
                for yy in by..ey {
                    for xx in bx..ex {
                        let i = ((yy * pw + xx) * 4) as usize;
                        for k in 0..4 {
                            data[i + k] = (sum[k] / n) as u8;
                        }
                    }
                }
            }
            bx = ex;
        }
        by = ey;
    }
}

pub fn number_text_color(fill: Color32, color: Color32) -> Color32 {
    if fill.a() < 10 {
        return color;
    }
    color
}

pub fn draw_shape(pm: &mut sk::Pixmap, shape: &Shape, number: usize) {
    let t = sk::Transform::identity();
    match shape {
        Shape::Pen { pts, color, width } => {
            if let Some(path) = smooth_path(pts) {
                let st = sk::Stroke { width: *width, line_cap: sk::LineCap::Round, line_join: sk::LineJoin::Round, ..Default::default() };
                pm.stroke_path(&path, &paint_of(*color), &st, t, None);
            }
        }
        Shape::Highlight { pts, color, width } => {
            if let Some(path) = smooth_path(pts) {
                let st = sk::Stroke { width: *width, line_cap: sk::LineCap::Square, line_join: sk::LineJoin::Round, ..Default::default() };
                let mut p = paint_of(*color);
                p.blend_mode = sk::BlendMode::Multiply;
                pm.stroke_path(&path, &p, &st, t, None);
            }
        }
        Shape::Line { a, b, color, width } => {
            let mut pb = sk::PathBuilder::new();
            pb.move_to(a[0], a[1]);
            pb.line_to(b[0], b[1]);
            if let Some(path) = pb.finish() {
                let st = sk::Stroke { width: *width, line_cap: sk::LineCap::Round, ..Default::default() };
                pm.stroke_path(&path, &paint_of(*color), &st, t, None);
            }
        }
        Shape::Arrow { a, b, color, width } => {
            let dx = b[0] - a[0];
            let dy = b[1] - a[1];
            let len = (dx * dx + dy * dy).sqrt().max(0.001);
            let head = (width * 4.5).min(len * 0.45);
            let ang = dy.atan2(dx);
            let mut pb = sk::PathBuilder::new();
            pb.move_to(a[0], a[1]);
            pb.line_to(b[0], b[1]);
            for s in [-1.0f32, 1.0] {
                let ha = ang + std::f32::consts::PI - s * 0.52;
                pb.move_to(b[0], b[1]);
                pb.line_to(b[0] + head * ha.cos(), b[1] + head * ha.sin());
            }
            if let Some(path) = pb.finish() {
                let st = sk::Stroke { width: *width, line_cap: sk::LineCap::Round, line_join: sk::LineJoin::Round, ..Default::default() };
                pm.stroke_path(&path, &paint_of(*color), &st, t, None);
            }
        }
        Shape::Rect { a, b, color, width, fill } | Shape::Oval { a, b, color, width, fill } => {
            let (x, y, w, h) = norm_rect(*a, *b);
            let path = if matches!(shape, Shape::Rect { .. }) {
                sk::Rect::from_xywh(x, y, w, h).map(sk::PathBuilder::from_rect)
            } else {
                sk::Rect::from_xywh(x, y, w, h).and_then(sk::PathBuilder::from_oval)
            };
            if let Some(path) = path {
                if fill.a() > 0 {
                    pm.fill_path(&path, &paint_of(*fill), sk::FillRule::Winding, t, None);
                }
                if color.a() > 0 {
                    let st = sk::Stroke { width: *width, line_join: sk::LineJoin::Miter, ..Default::default() };
                    pm.stroke_path(&path, &paint_of(*color), &st, t, None);
                }
            }
        }
        Shape::Censor { a, b, block } => pixelate(pm, *a, *b, *block),
        Shape::Text { pos, text, color, size, fill, outline, font } => {
            let (w, h) = measure_text(text, *size, *font);
            let pad = size * 0.25;
            if fill.a() > 0 {
                if let Some(path) = rounded_rect_path(pos[0] - pad, pos[1] - pad * 0.6, w + pad * 2.0, h + pad * 1.2, size * 0.25) {
                    pm.fill_path(&path, &paint_of(*fill), sk::FillRule::Winding, t, None);
                }
            }
            if outline.a() > 0 {
                let o = (size / 14.0).max(1.0);
                for (dx, dy) in [(-o, 0.0), (o, 0.0), (0.0, -o), (0.0, o), (-o, -o), (o, o), (-o, o), (o, -o)] {
                    draw_text(pm, text, pos[0] + dx, pos[1] + dy, *size, *font, *outline);
                }
            }
            draw_text(pm, text, pos[0], pos[1], *size, *font, *color);
        }
        Shape::Number { pos, radius, color, fill, border } => {
            if let Some(path) = sk::PathBuilder::from_circle(pos[0], pos[1], *radius) {
                if fill.a() > 0 {
                    pm.fill_path(&path, &paint_of(*fill), sk::FillRule::Winding, t, None);
                }
                if border.a() > 0 {
                    let st = sk::Stroke { width: (radius / 7.0).max(1.5), ..Default::default() };
                    pm.stroke_path(&path, &paint_of(*border), &st, t, None);
                }
            }
            let label = number.to_string();
            let size = radius * 1.2;
            let (w, h) = measure_text(&label, size, FontChoice::SansBold);
            draw_text(pm, &label, pos[0] - w / 2.0, pos[1] - h / 2.0, size, FontChoice::SansBold, *color);
        }
    }
}

/// Base image with every annotation drawn on it.
pub fn annotate(base: &RgbaImage, shapes: &[Shape]) -> sk::Pixmap {
    let mut pm = to_pixmap(base);
    let mut n = 0;
    for s in shapes {
        if matches!(s, Shape::Number { .. }) {
            n += 1;
        }
        draw_shape(&mut pm, s, n);
    }
    pm
}

// ---------------------------------------------------------------- auto balance

/// Pads the thinner sides with the corner colour so all margins match the widest one.
fn auto_balance(img: &sk::Pixmap) -> (sk::Pixmap, P) {
    let (w, h) = (img.width() as i32, img.height() as i32);
    let d = img.data();
    let px = |x: i32, y: i32| {
        let i = ((y * w + x) * 4) as usize;
        [d[i], d[i + 1], d[i + 2], d[i + 3]]
    };
    let bgc = px(0, 0);
    let same = |c: [u8; 4]| (0..4).all(|k| (c[k] as i32 - bgc[k] as i32).abs() <= 5);
    let row_uniform = |y: i32| (0..w).all(|x| same(px(x, y)));
    let col_uniform = |x: i32| (0..h).all(|y| same(px(x, y)));
    let mut top = 0;
    while top < h && row_uniform(top) {
        top += 1;
    }
    if top >= h {
        return (img.clone(), [0.0, 0.0]);
    }
    let mut bottom = 0;
    while bottom < h && row_uniform(h - 1 - bottom) {
        bottom += 1;
    }
    let mut left = 0;
    while left < w && col_uniform(left) {
        left += 1;
    }
    let mut right = 0;
    while right < w && col_uniform(w - 1 - right) {
        right += 1;
    }
    let m = top.max(bottom).max(left).max(right);
    let (pl, pt, pr, pb) = (m - left, m - top, m - right, m - bottom);
    let nw = (w + pl + pr) as u32;
    let nh = (h + pt + pb) as u32;
    let mut out = sk::Pixmap::new(nw, nh).unwrap();
    let a = bgc[3] as u32;
    out.fill(sk::Color::from_rgba8(bgc[0], bgc[1], bgc[2], bgc[3]));
    let _ = a;
    out.draw_pixmap(pl, pt, img.as_ref(), &sk::PixmapPaint::default(), sk::Transform::identity(), None);
    (out, [pl as f32, pt as f32])
}

// ---------------------------------------------------------------- background

pub fn fill_gradient(buf: &mut sk::Pixmap, g: &Gradient) {
    let (w, h) = (buf.width() as f32, buf.height() as f32);
    let ca = g.a.to_srgba_unmultiplied();
    let cb = g.b.to_srgba_unmultiplied();
    let rad = g.angle.to_radians();
    let (dx, dy) = (rad.cos(), rad.sin());
    // linear: project corners to find the extent
    let corners = [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)];
    let projs: Vec<f32> = corners.iter().map(|(x, y)| x * dx + y * dy).collect();
    let pmin = projs.iter().cloned().fold(f32::MAX, f32::min);
    let pmax = projs.iter().cloned().fold(f32::MIN, f32::max);
    let (cx, cy) = (w / 2.0, h / 2.0);
    let half_diag = (cx * cx + cy * cy).sqrt();
    let bw = buf.width();
    let data = buf.data_mut();
    for y in 0..buf_height(h) {
        for x in 0..bw {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let t = match g.kind {
                GradKind::Linear => (fx * dx + fy * dy - pmin) / (pmax - pmin).max(1.0),
                GradKind::Radial => ((fx - cx).hypot(fy - cy) / half_diag).min(1.0),
                GradKind::Conic => {
                    let a = (fy - cy).atan2(fx - cx).to_degrees() - g.angle;
                    let t = (a.rem_euclid(360.0)) / 360.0;
                    // go a -> b -> a around the circle so there is no seam
                    1.0 - (2.0 * t - 1.0).abs()
                }
            };
            let t = t.clamp(0.0, 1.0);
            let i = ((y * bw + x) * 4) as usize;
            for k in 0..4 {
                let v = ca[k] as f32 + (cb[k] as f32 - ca[k] as f32) * t;
                data[i + k] = v.round() as u8;
            }
            // premultiply
            let a = data[i + 3] as u32;
            for k in 0..3 {
                data[i + k] = ((data[i + k] as u32 * a + 127) / 255) as u8;
            }
        }
    }
}

fn buf_height(h: f32) -> u32 {
    h as u32
}

fn fill_image_cover(buf: &mut sk::Pixmap, img: &RgbaImage) {
    let (w, h) = (buf.width(), buf.height());
    let s = (w as f32 / img.width() as f32).max(h as f32 / img.height() as f32);
    let nw = ((img.width() as f32 * s).ceil() as u32).max(w);
    let nh = ((img.height() as f32 * s).ceil() as u32).max(h);
    let scaled = image::imageops::resize(img, nw, nh, image::imageops::FilterType::Triangle);
    let x0 = (nw - w) / 2;
    let y0 = (nh - h) / 2;
    let crop = image::imageops::crop_imm(&scaled, x0, y0, w, h).to_image();
    let pm = to_pixmap(&crop);
    buf.draw_pixmap(0, 0, pm.as_ref(), &sk::PixmapPaint::default(), sk::Transform::identity(), None);
}

// ---------------------------------------------------------------- shadow

fn box_blur_alpha(a: &mut [f32], w: usize, h: usize, r: usize) {
    if r == 0 {
        return;
    }
    let mut tmp = vec![0.0f32; a.len()];
    for _ in 0..3 {
        // horizontal
        for y in 0..h {
            let row = &a[y * w..(y + 1) * w];
            let mut acc = 0.0;
            let win = (2 * r + 1) as f32;
            for i in 0..=r.min(w - 1) {
                acc += row[i];
            }
            for x in 0..w {
                tmp[y * w + x] = acc / win;
                let add = x + r + 1;
                if add < w {
                    acc += row[add];
                }
                if x >= r {
                    acc -= row[x - r];
                }
            }
        }
        // vertical
        for x in 0..w {
            let mut acc = 0.0;
            let win = (2 * r + 1) as f32;
            for i in 0..=r.min(h - 1) {
                acc += tmp[i * w + x];
            }
            for y in 0..h {
                a[y * w + x] = acc / win;
                let add = y + r + 1;
                if add < h {
                    acc += tmp[add * w + x];
                }
                if y >= r {
                    acc -= tmp[(y - r) * w + x];
                }
            }
        }
    }
}

fn draw_shadow(canvas: &mut sk::Pixmap, x: f32, y: f32, w: f32, h: f32, radius: f32, strength: f32, scale: f32) {
    if strength <= 0.0 {
        return;
    }
    let blur = (10.0 * strength * scale).max(1.0);
    let off = 6.0 * scale * strength.min(1.5);
    let margin = (blur * 2.0).ceil() as i32 + 2;
    let sw = (w.ceil() as i32 + margin * 2) as usize;
    let sh = (h.ceil() as i32 + margin * 2) as usize;
    let mut mask = sk::Pixmap::new(sw as u32, sh as u32).unwrap();
    if let Some(path) = rounded_rect_path(margin as f32, margin as f32, w, h, radius) {
        mask.fill_path(&path, &paint_of(Color32::BLACK), sk::FillRule::Winding, sk::Transform::identity(), None);
    }
    let mut a: Vec<f32> = mask.data().chunks_exact(4).map(|p| p[3] as f32 / 255.0).collect();
    box_blur_alpha(&mut a, sw, sh, (blur / 1.7).round() as usize);
    let alpha = (0.55 * strength).min(0.9);
    let ox = (x + off).round() as i32 - margin;
    let oy = (y + off).round() as i32 - margin;
    let (cw, ch) = (canvas.width() as i32, canvas.height() as i32);
    let data = canvas.data_mut();
    for yy in 0..sh as i32 {
        let cy = oy + yy;
        if cy < 0 || cy >= ch {
            continue;
        }
        for xx in 0..sw as i32 {
            let cx = ox + xx;
            if cx < 0 || cx >= cw {
                continue;
            }
            let v = a[yy as usize * sw + xx as usize] * alpha;
            if v <= 0.002 {
                continue;
            }
            let i = ((cy * cw + cx) * 4) as usize;
            let inv = 1.0 - v;
            for k in 0..3 {
                data[i + k] = (data[i + k] as f32 * inv) as u8;
            }
            data[i + 3] = (255.0 * v + data[i + 3] as f32 * inv).min(255.0) as u8;
        }
    }
}

// ---------------------------------------------------------------- the whole picture

pub fn compose(annotated: &sk::Pixmap, crop: Option<[u32; 4]>, s: &Settings) -> (sk::Pixmap, Layout) {
    let mut off = [0.0f32, 0.0];
    // crop
    let mut img = match crop {
        Some([x, y, w, h]) if w > 0 && h > 0 => {
            let mut c = sk::Pixmap::new(w, h).unwrap();
            c.draw_pixmap(-(x as i32), -(y as i32), annotated.as_ref(), &sk::PixmapPaint::default(), sk::Transform::identity(), None);
            off = [-(x as f32), -(y as f32)];
            c
        }
        _ => annotated.clone(),
    };
    if s.auto_balance {
        let (b, o) = auto_balance(&img);
        img = b;
        off[0] += o[0];
        off[1] += o[1];
    }
    let (w, h) = (img.width() as f32, img.height() as f32);
    if s.mode == BgMode::None {
        let l = Layout { out_w: img.width(), out_h: img.height(), off };
        return (img, l);
    }
    let minside = w.min(h);
    let pad = (s.padding as f32 / 100.0 * minside).round();
    let mut cw = w + 2.0 * pad;
    let mut ch = h + 2.0 * pad;
    if let Some(r) = ASPECTS[s.aspect.min(ASPECTS.len() - 1)].1 {
        if cw / ch < r {
            cw = (ch * r).round();
        } else {
            ch = (cw / r).round();
        }
    }
    let (cwi, chi) = (cw.round().max(1.0) as u32, ch.round().max(1.0) as u32);
    let mut canvas = sk::Pixmap::new(cwi, chi).unwrap();
    match s.mode {
        BgMode::Solid => canvas.fill(sk_color(s.solid)),
        BgMode::Gradient => fill_gradient(&mut canvas, &s.grad),
        BgMode::Image => match &s.bg_image {
            Some(i) => fill_image_cover(&mut canvas, i),
            None => canvas.fill(sk_color(Color32::from_gray(60))),
        },
        BgMode::None => {}
    }
    let ix = ((cwi as f32 - w) / 2.0).round();
    let iy = ((chi as f32 - h) / 2.0).round();
    let radius = s.radius as f32 / 100.0 * minside;
    let scale = (minside / 450.0).max(0.5);
    draw_shadow(&mut canvas, ix, iy, w, h, radius, s.shadow as f32 / 5.0, scale);
    // rounded image
    let mut mask = sk::Mask::new(cwi, chi).unwrap();
    if let Some(path) = rounded_rect_path(ix, iy, w, h, radius) {
        mask.fill_path(&path, sk::FillRule::Winding, true, sk::Transform::identity());
    }
    canvas.draw_pixmap(ix as i32, iy as i32, img.as_ref(), &sk::PixmapPaint::default(), sk::Transform::identity(), Some(&mask));
    off[0] += ix;
    off[1] += iy;
    (canvas, Layout { out_w: cwi, out_h: chi, off })
}

pub fn render(base: &RgbaImage, shapes: &[Shape], crop: Option<[u32; 4]>, s: &Settings) -> (RgbaImage, Layout) {
    let annotated = annotate(base, shapes);
    let (pm, l) = compose(&annotated, crop, s);
    (from_pixmap(pm), l)
}
