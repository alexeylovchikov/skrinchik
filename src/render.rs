//! One render path: the same function draws the preview and the exported picture.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use egui::Color32;
use image::RgbaImage;
use std::sync::{Arc, OnceLock};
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
    /// A picture laid over the screenshot. `a` is the top left and `b` the bottom right corner
    /// of where it is drawn; `src` is the part of the picture shown there (left, top, right,
    /// bottom, in the picture's own pixels). Cropping changes only `src`, so the rest of the
    /// picture is never lost.
    Image { a: P, b: P, pic: Arc<Picture>, src: [f32; 4] },
}

/// The pixels of a picture placed as an object, shared by every copy of the object (the undo
/// history holds many).
pub struct Picture {
    /// Premultiplied, as tiny-skia draws them.
    full: sk::Pixmap,
    /// The picture at a half, a quarter, an eighth... of its size, made the first time it is
    /// drawn small, so that a strongly shrunk picture stays smooth and costs nothing to redraw.
    halves: OnceLock<Vec<sk::Pixmap>>,
}

impl Picture {
    /// A longer side than this is scaled down when the picture is taken in.
    pub const MAX_SIDE: u32 = 4096;

    pub fn new(img: RgbaImage) -> Picture {
        let longer = img.width().max(img.height());
        let img = if longer > Self::MAX_SIDE {
            let k = Self::MAX_SIDE as f32 / longer as f32;
            let (w, h) = (((img.width() as f32 * k).round() as u32).max(1), ((img.height() as f32 * k).round() as u32).max(1));
            image::imageops::resize(&img, w, h, image::imageops::FilterType::Triangle)
        } else {
            img
        };
        Picture { full: to_pixmap(&img), halves: OnceLock::new() }
    }

    pub fn width(&self) -> u32 {
        self.full.width()
    }

    pub fn height(&self) -> u32 {
        self.full.height()
    }

    fn halves(&self) -> &[sk::Pixmap] {
        self.halves.get_or_init(|| {
            let mut out: Vec<sk::Pixmap> = Vec::new();
            loop {
                let prev = out.last().unwrap_or(&self.full);
                if prev.width() <= 1 && prev.height() <= 1 {
                    break;
                }
                let half = halve(prev);
                out.push(half);
            }
            out
        })
    }

    /// The picture at 1 / 2^`level` of its size.
    fn level(&self, level: usize) -> &sk::Pixmap {
        if level == 0 { &self.full } else { &self.halves()[level - 1] }
    }

    /// The largest copy with no side longer than `max_side`, and how many times smaller than
    /// the picture it is. For showing the picture on the screen.
    pub fn within(&self, max_side: u32) -> (&sk::Pixmap, f32) {
        let mut level = 0;
        while (self.level(level).width() > max_side || self.level(level).height() > max_side) && level < self.halves().len() {
            level += 1;
        }
        (self.level(level), 0.5f32.powi(level as i32))
    }
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture {}×{}", self.full.width(), self.full.height())
    }
}

/// Half the size, each pixel the average of the four it stands for.
fn halve(src: &sk::Pixmap) -> sk::Pixmap {
    let (w, h) = (src.width() as usize, src.height() as usize);
    let (nw, nh) = (w.div_ceil(2).max(1), h.div_ceil(2).max(1));
    let mut out = sk::Pixmap::new(nw as u32, nh as u32).unwrap();
    let s = src.data();
    let d = out.data_mut();
    for y in 0..nh {
        let (y0, y1) = (2 * y, (2 * y + 1).min(h - 1));
        for x in 0..nw {
            let (x0, x1) = (2 * x, (2 * x + 1).min(w - 1));
            let at = [(y0 * w + x0) * 4, (y0 * w + x1) * 4, (y1 * w + x0) * 4, (y1 * w + x1) * 4];
            let o = (y * nw + x) * 4;
            for k in 0..4 {
                d[o + k] = ((s[at[0] + k] as u32 + s[at[1] + k] as u32 + s[at[2] + k] as u32 + s[at[3] + k] as u32 + 2) / 4) as u8;
            }
        }
    }
    out
}

/// The eight handles of an image object: the corners 0..4 (top left, top right, bottom left,
/// bottom right), then the middles of the sides 4..8 (top, right, bottom, left).
pub fn handle_points(r: [f32; 4]) -> [P; 8] {
    let (cx, cy) = ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
    [[r[0], r[1]], [r[2], r[1]], [r[0], r[3]], [r[2], r[3]], [cx, r[1]], [r[2], cy], [cx, r[3]], [r[0], cy]]
}

/// The rectangle `r` (left, top, right, bottom) after its handle is dragged to `p`. A side
/// handle changes the width or the height alone. A corner changes both and, with `keep_ratio`,
/// keeps the proportions. The rectangle never gets smaller than `min` and never turns over.
pub fn resize_rect(r: [f32; 4], handle: u8, p: P, keep_ratio: bool, min: f32) -> [f32; 4] {
    let mut o = r;
    match handle {
        0..=3 => {
            let (left, top) = (handle % 2 == 0, handle < 2);
            // the opposite corner stays where it is
            let (ax, ay) = (if left { r[2] } else { r[0] }, if top { r[3] } else { r[1] });
            let mut w = (if left { ax - p[0] } else { p[0] - ax }).max(min);
            let mut h = (if top { ay - p[1] } else { p[1] - ay }).max(min);
            if keep_ratio {
                let ratio = ((r[2] - r[0]) / (r[3] - r[1]).max(0.001)).max(0.001);
                // follow the pointer along the side it has gone further on
                if w / ratio > h {
                    h = w / ratio;
                } else {
                    w = h * ratio;
                }
                if w < min || h < min {
                    let k = (min / w).max(min / h);
                    w *= k;
                    h *= k;
                }
            }
            o[0] = if left { ax - w } else { ax };
            o[2] = if left { ax } else { ax + w };
            o[1] = if top { ay - h } else { ay };
            o[3] = if top { ay } else { ay + h };
        }
        4 => o[1] = p[1].min(r[3] - min),
        5 => o[2] = p[0].max(r[0] + min),
        6 => o[3] = p[1].max(r[1] + min),
        7 => o[0] = p[0].min(r[2] - min),
        _ => {}
    }
    o
}

/// The crop frame `r` of a picture `size` pixels large after its handle is dragged by `d`.
/// The handles are those of `handle_points`; 8 moves the whole frame. The frame stays inside
/// the picture and never gets smaller than `min`.
pub fn drag_crop(r: [f32; 4], handle: u8, d: P, size: P, min: f32) -> [f32; 4] {
    let mut o = r;
    let (left, top, right, bottom) = match handle {
        0 => (true, true, false, false),
        1 => (false, true, true, false),
        2 => (true, false, false, true),
        3 => (false, false, true, true),
        4 => (false, true, false, false),
        5 => (false, false, true, false),
        6 => (false, false, false, true),
        7 => (true, false, false, false),
        _ => {
            let (w, h) = (r[2] - r[0], r[3] - r[1]);
            o[0] = (r[0] + d[0]).clamp(0.0, (size[0] - w).max(0.0));
            o[1] = (r[1] + d[1]).clamp(0.0, (size[1] - h).max(0.0));
            o[2] = o[0] + w;
            o[3] = o[1] + h;
            return o;
        }
    };
    if left {
        o[0] = (r[0] + d[0]).clamp(0.0, (r[2] - min).max(0.0));
    }
    if right {
        o[2] = (r[2] + d[0]).clamp((r[0] + min).min(size[0]), size[0]);
    }
    if top {
        o[1] = (r[1] + d[1]).clamp(0.0, (r[3] - min).max(0.0));
    }
    if bottom {
        o[3] = (r[3] + d[1]).clamp((r[1] + min).min(size[1]), size[1]);
    }
    o
}

/// Where an image object lies after its shown part changes from `src` to `new_src`: what is
/// kept stays exactly where it was. Returns the new `a` and `b`.
pub fn crop_object(a: P, b: P, src: [f32; 4], new_src: [f32; 4]) -> (P, P) {
    let kx = (b[0] - a[0]) / (src[2] - src[0]).max(0.001);
    let ky = (b[1] - a[1]) / (src[3] - src[1]).max(0.001);
    // where the picture's own top left corner would be
    let (ox, oy) = (a[0] - src[0] * kx, a[1] - src[1] * ky);
    ([ox + new_src[0] * kx, oy + new_src[1] * ky], [ox + new_src[2] * kx, oy + new_src[3] * ky])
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
            Shape::Censor { a, b, .. } | Shape::Image { a, b, .. } => pts_bounds(&[*a, *b], 0.0),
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
            | Shape::Censor { a, b, .. }
            | Shape::Image { a, b, .. } => {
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
            // like text, a picture stays upright and keeps its size: only its place changes
            Shape::Image { a, b, .. } => {
                let (w, h) = (b[0] - a[0], b[1] - a[1]);
                let c = f([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
                *a = [c[0] - w / 2.0, c[1] - h / 2.0];
                *b = [c[0] + w / 2.0, c[1] + h / 2.0];
            }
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

/// Draws the part `src` of a picture into the rectangle from `a` to `b`.
fn draw_picture(pm: &mut sk::Pixmap, pic: &Picture, a: P, b: P, src: [f32; 4]) {
    let (x, y, w, h) = norm_rect(a, b);
    let Some(dest) = sk::Rect::from_xywh(x, y, w, h) else { return };
    let kx = w / (src[2] - src[0]).max(0.001);
    let ky = h / (src[3] - src[1]).max(0.001);
    // a picture drawn smaller than half its size is taken from a copy already made smaller,
    // which leaves the sampling below less than a factor of two to cover
    let k = kx.min(ky);
    let level = if k < 1.0 { ((1.0 / k).log2().floor() as usize).min(pic.halves().len()) } else { 0 };
    let f = 0.5f32.powi(level as i32);
    // a pixel of that copy at q is the picture's pixel q / f, which belongs at
    // (q / f - src) * k + (x, y)
    let t = sk::Transform::from_scale(kx / f, ky / f).post_translate(x - src[0] * kx, y - src[1] * ky);
    let mut paint = sk::Paint::default();
    paint.anti_alias = true;
    paint.shader = sk::Pattern::new(pic.level(level).as_ref(), sk::SpreadMode::Pad, sk::FilterQuality::Bilinear, 1.0, t);
    pm.fill_rect(dest, &paint, sk::Transform::identity(), None);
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
        Shape::Image { a, b, pic, src } => draw_picture(pm, pic, *a, *b, *src),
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

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn picture(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Arc<Picture> {
        Arc::new(Picture::new(RgbaImage::from_fn(w, h, |x, y| Rgba(f(x, y)))))
    }

    fn rgb(pm: &sk::Pixmap, x: u32, y: u32) -> [u8; 3] {
        let p = pm.pixel(x, y).unwrap();
        [p.red(), p.green(), p.blue()]
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    #[test]
    fn a_side_handle_changes_one_dimension_and_a_corner_both() {
        let r = [100.0, 100.0, 300.0, 200.0];
        assert_eq!(resize_rect(r, 5, [400.0, 500.0], true, 8.0), [100.0, 100.0, 400.0, 200.0]);
        assert_eq!(resize_rect(r, 4, [0.0, 50.0], true, 8.0), [100.0, 50.0, 300.0, 200.0]);
        assert_eq!(resize_rect(r, 6, [0.0, 260.0], true, 8.0), [100.0, 100.0, 300.0, 260.0]);
        assert_eq!(resize_rect(r, 7, [40.0, 0.0], true, 8.0), [40.0, 100.0, 300.0, 200.0]);
        // a corner keeps two to one; with the proportions let go it follows the pointer
        assert_eq!(resize_rect(r, 3, [500.0, 150.0], true, 8.0), [100.0, 100.0, 500.0, 300.0]);
        assert_eq!(resize_rect(r, 3, [500.0, 150.0], false, 8.0), [100.0, 100.0, 500.0, 150.0]);
        // the top left corner moves, the bottom right one stays
        assert_eq!(resize_rect(r, 0, [0.0, 180.0], true, 8.0), [0.0, 50.0, 300.0, 200.0]);
    }

    #[test]
    fn a_resized_picture_never_turns_over_or_vanishes() {
        let r = [100.0, 100.0, 300.0, 200.0];
        for handle in 0..8 {
            for p in [[-900.0, -900.0], [900.0, 900.0], [900.0, -900.0], [-900.0, 900.0], [200.0, 150.0]] {
                for keep in [true, false] {
                    let o = resize_rect(r, handle, p, keep, 8.0);
                    assert!(o[2] - o[0] >= 7.99 && o[3] - o[1] >= 7.99, "handle {handle} to {p:?}: {o:?}");
                }
            }
        }
    }

    #[test]
    fn the_crop_frame_stays_inside_the_picture() {
        let size = [400.0, 300.0];
        let r = [10.0, 10.0, 110.0, 60.0];
        assert_eq!(drag_crop(r, 8, [1000.0, 1000.0], size, 4.0), [300.0, 250.0, 400.0, 300.0]);
        assert_eq!(drag_crop(r, 8, [-1000.0, 5.0], size, 4.0), [0.0, 15.0, 100.0, 65.0]);
        assert_eq!(drag_crop(r, 0, [-50.0, -50.0], size, 4.0), [0.0, 0.0, 110.0, 60.0]);
        assert_eq!(drag_crop(r, 3, [1000.0, 1000.0], size, 4.0), [10.0, 10.0, 400.0, 300.0]);
        // an edge stops short of the opposite one
        assert_eq!(drag_crop(r, 7, [500.0, 0.0], size, 4.0), [106.0, 10.0, 110.0, 60.0]);
        assert_eq!(drag_crop(r, 4, [0.0, 500.0], size, 4.0), [10.0, 56.0, 110.0, 60.0]);
        assert_eq!(drag_crop(r, 5, [-500.0, 77.0], size, 4.0), [10.0, 10.0, 14.0, 60.0]);
    }

    #[test]
    fn what_is_kept_by_a_crop_stays_where_it_was() {
        // half size: the picture's pixel (100, 50) is at (150, 125)
        let (a, b) = crop_object([100.0, 100.0], [300.0, 200.0], [0.0, 0.0, 400.0, 200.0], [100.0, 50.0, 300.0, 150.0]);
        assert_eq!((a, b), ([150.0, 125.0], [250.0, 175.0]));
        // stretched in width alone
        let (a, b) = crop_object([100.0, 100.0], [500.0, 200.0], [0.0, 0.0, 400.0, 200.0], [100.0, 50.0, 300.0, 150.0]);
        assert_eq!((a, b), ([200.0, 125.0], [400.0, 175.0]));
        // and widening it again brings back what was cut off, in the same place
        let (a, b) = crop_object(a, b, [100.0, 50.0, 300.0, 150.0], [0.0, 0.0, 400.0, 200.0]);
        assert_eq!((a, b), ([100.0, 100.0], [500.0, 200.0]));
    }

    #[test]
    fn a_picture_object_is_drawn_where_it_lies() {
        let base = RgbaImage::from_pixel(400, 300, Rgba([255, 255, 255, 255]));
        let pic = picture(200, 100, |x, _| if x < 100 { RED } else { BLUE });
        let whole = Shape::Image { a: [50.0, 50.0], b: [250.0, 150.0], pic: pic.clone(), src: [0.0, 0.0, 200.0, 100.0] };
        let pm = annotate(&base, &[whole]);
        assert_eq!(rgb(&pm, 60, 100), [255, 0, 0]);
        assert_eq!(rgb(&pm, 240, 100), [0, 0, 255]);
        assert_eq!(rgb(&pm, 20, 20), [255, 255, 255]);
        assert_eq!(rgb(&pm, 260, 100), [255, 255, 255]);
        // only its right half, enlarged to the same place
        let half = Shape::Image { a: [50.0, 50.0], b: [250.0, 150.0], pic: pic.clone(), src: [100.0, 0.0, 200.0, 100.0] };
        let pm = annotate(&base, &[half]);
        assert_eq!(rgb(&pm, 60, 100), [0, 0, 255]);
        // partly outside the screenshot: what is inside is drawn, nothing breaks
        let outside = Shape::Image { a: [-100.0, -40.0], b: [100.0, 60.0], pic, src: [0.0, 0.0, 200.0, 100.0] };
        let pm = annotate(&base, &[outside]);
        assert_eq!(rgb(&pm, 90, 10), [0, 0, 255]);
    }

    #[test]
    fn a_strongly_shrunk_picture_is_averaged_not_picked_apart() {
        // one-pixel black and white stripes: drawn sixteen times smaller they must come out
        // grey, where taking single pixels would give black or white
        let pic = picture(1024, 512, |x, _| if x % 2 == 0 { [0, 0, 0, 255] } else { [255, 255, 255, 255] });
        let base = RgbaImage::from_pixel(200, 100, Rgba([255, 0, 0, 255]));
        let pm = annotate(&base, &[Shape::Image { a: [20.0, 20.0], b: [84.0, 52.0], pic, src: [0.0, 0.0, 1024.0, 512.0] }]);
        for x in 24..80 {
            let [r, g, b] = rgb(&pm, x, 36);
            assert!((110..=145).contains(&r) && r == g && g == b, "pixel {x}: {r} {g} {b}");
        }
    }

    #[test]
    fn a_huge_picture_is_scaled_down_when_taken_in() {
        let pic = Picture::new(RgbaImage::from_pixel(5000, 10, Rgba(RED)));
        assert_eq!((pic.width(), pic.height()), (Picture::MAX_SIDE, 8));
        let (small, k) = pic.within(1024);
        assert_eq!((small.width(), k), (1024, 0.25));
    }

    #[test]
    fn a_picture_object_keeps_its_size_when_the_screenshot_is_turned() {
        let pic = picture(20, 10, |_, _| RED);
        let mut s = Shape::Image { a: [100.0, 100.0], b: [300.0, 200.0], pic, src: [0.0, 0.0, 20.0, 10.0] };
        // a quarter turn clockwise of a 1000 × 600 screenshot
        s.map_points(&|p: P| [600.0 - p[1], p[0]]);
        assert_eq!(s.bounds(), [350.0, 150.0, 550.0, 250.0]);
    }
}
