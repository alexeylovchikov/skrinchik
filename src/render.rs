//! One render path: the same function draws the preview and the exported picture.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use egui::Color32;
use image::RgbaImage;
use std::sync::{Arc, OnceLock};
use tiny_skia as sk;

pub type P = [f32; 2];

/// The part of the sheet that is shown and saved: left, top, width, height, in the sheet's
/// pixels. It may reach past the picture that was opened, which makes the sheet larger.
pub type Frame = [i32; 4];

/// A sheet is never made longer than this on a side.
pub const MAX_SHEET: i32 = 16384;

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
    Heal,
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
            Tool::Heal => "Healing Brush",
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
            Tool::Heal => "J",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Pen { pts: Vec<P>, color: Color32, width: f32 },
    Highlight { pts: Vec<P>, color: Color32, width: f32 },
    Line { a: P, b: P, color: Color32, width: f32 },
    /// An arrow from `a` to `b`. `bend` holds the points that pull it into a curve, in order
    /// from the tail to the head; with none it is straight. See `arrow_pieces`.
    Arrow { a: P, b: P, color: Color32, width: f32, bend: Vec<P> },
    /// A rectangle, an oval, a censor block and a picture lie between `a` and `b` and are
    /// turned by `angle` degrees, clockwise, about the middle between the two.
    Rect { a: P, b: P, color: Color32, width: f32, fill: Color32, angle: f32 },
    Oval { a: P, b: P, color: Color32, width: f32, fill: Color32, angle: f32 },
    Censor { a: P, b: P, block: f32, angle: f32 },
    /// A healing stroke: what lies under it is filled from what is around it.
    Heal { pts: Vec<P>, width: f32 },
    /// `area` is the box the text is laid out in: lines wider than `area[0]` are broken, and
    /// the box is at least `area[1]` high. A zero leaves that side to the text itself.
    /// `angle` turns the text about the middle of its frame, in degrees, clockwise.
    Text { pos: P, text: String, color: Color32, size: f32, fill: Color32, outline: Color32, font: FontChoice, area: P, angle: f32 },
    Number { pos: P, radius: f32, color: Color32, fill: Color32, border: Color32 },
    /// A picture laid over the screenshot. `a` is the top left and `b` the bottom right corner
    /// of where it is drawn; `src` is the part of the picture shown there (left, top, right,
    /// bottom, in the picture's own pixels). Cropping changes only `src`, so the rest of the
    /// picture is never lost.
    Image { a: P, b: P, pic: Arc<Picture>, src: [f32; 4], angle: f32 },
}

/// The pixels of a picture placed as an object, shared by every copy of the object (the undo
/// history holds many).
pub struct Picture {
    /// Premultiplied, as tiny-skia draws them.
    full: sk::Pixmap,
    /// The picture at a half, a quarter, an eighth... of its size, made the first time it is
    /// drawn small, so that a strongly shrunk picture stays smooth and costs nothing to redraw.
    halves: OnceLock<Vec<sk::Pixmap>>,
    /// Nothing shows through any pixel of it, so it can be copied over what lies under it.
    opaque: bool,
    /// What Cut Out left on it: its pixels without the shadows that fall into the gaps, and
    /// where the cuts are. `full` is these with the shadows drawn. Kept so that the next cut
    /// takes paper for paper and gaps for gaps, and the shadows are thrown anew by what
    /// paper is left.
    cuts: Option<(sk::Pixmap, Vec<CutMark>)>,
}

/// The trace of one cut on a picture: the edge of the part that throws its shadow into the
/// gap, in the picture's own pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CutMark {
    /// The gap goes across the picture and the shadow falls down into it; otherwise the gap
    /// goes down the picture and the shadow falls to the right.
    rows: bool,
    /// The line (or the column) that part ends before.
    end: i32,
    /// How deep its edge is shaped: no further above `end` than this is the edge looked for.
    amp: i32,
    /// How far the shadow falls.
    len: i32,
    /// The edge is ragged from one column to the next, and its shadow is smoothed along it.
    grain: bool,
}

impl Picture {
    /// A longer side than this is scaled down when a picture is laid over the sheet.
    pub const MAX_SIDE: u32 = 8192;

    /// A picture to lay over the sheet: one with a very long side is scaled down.
    pub fn new(img: RgbaImage) -> Picture {
        let longer = img.width().max(img.height());
        let img = if longer > Self::MAX_SIDE {
            let k = Self::MAX_SIDE as f32 / longer as f32;
            let (w, h) = (((img.width() as f32 * k).round() as u32).max(1), ((img.height() as f32 * k).round() as u32).max(1));
            image::imageops::resize(&img, w, h, image::imageops::FilterType::Triangle)
        } else {
            img
        };
        Self::whole(&img)
    }

    /// A picture taken in as it is, with every pixel of it: the screenshot itself.
    pub fn whole(img: &RgbaImage) -> Picture {
        Self::from_pixmap(to_pixmap(img))
    }

    pub fn from_pixmap(full: sk::Pixmap) -> Picture {
        let opaque = full.data().chunks_exact(4).all(|p| p[3] == 255);
        Picture { full, halves: OnceLock::new(), opaque, cuts: None }
    }

    /// A picture with cuts in it: `paper` is its pixels with the gaps clear, and the shadows
    /// of the cuts are drawn into the gaps from where the paper ends now.
    fn cut(paper: sk::Pixmap, marks: Vec<CutMark>) -> Picture {
        if marks.is_empty() {
            return Self::from_pixmap(paper);
        }
        let mut full = paper.clone();
        for m in &marks {
            if m.rows {
                cast_shadow(&mut full, &paper, *m);
            } else {
                // a gap down the picture is one across it with the picture laid on its side
                let mut laid = transposed(&full);
                cast_shadow(&mut laid, &transposed(&paper), *m);
                full = transposed(&laid);
            }
        }
        Picture { cuts: Some((paper, marks)), ..Self::from_pixmap(full) }
    }

    /// What a file has to hold to bring the picture back: its pixels, without the shadows of
    /// its cuts, and the cuts (across or down, the line, how deep, how long a shadow, ragged).
    pub fn stored(&self) -> (RgbaImage, Vec<[i32; 5]>) {
        let pixels = self.cuts.as_ref().map_or(&self.full, |(paper, _)| paper);
        (from_pixmap(pixels.clone()), self.stored_cuts())
    }

    /// The cuts alone, as `stored` gives them.
    pub fn stored_cuts(&self) -> Vec<[i32; 5]> {
        self.cuts.iter().flat_map(|(_, marks)| marks).map(|m| [m.rows as i32, m.end, m.amp, m.len, m.grain as i32]).collect()
    }

    /// The picture that `stored` was taken from. The numbers come from a file, so they are
    /// kept within what a sheet can be.
    pub fn restored(img: &RgbaImage, cuts: &[[i32; 5]]) -> Picture {
        let marks = cuts.iter().map(|c| CutMark { rows: c[0] != 0, end: c[1].clamp(0, MAX_SHEET), amp: c[2].clamp(0, MAX_SHEET), len: c[3].clamp(0, MAX_SHEET), grain: c[4] != 0 }).collect();
        Self::cut(to_pixmap(img), marks)
    }

    /// Whether nothing shows through it anywhere.
    pub fn opaque(&self) -> bool {
        self.opaque
    }

    /// The same picture after a quarter turn.
    pub fn turned(&self, clockwise: bool) -> Picture {
        let (w, h) = (self.full.width() as usize, self.full.height() as usize);
        let mut out = sk::Pixmap::new(h as u32, w as u32).unwrap();
        let s = self.full.data();
        let d = out.data_mut();
        for y in 0..h {
            for x in 0..w {
                let (nx, ny) = if clockwise { (h - 1 - y, x) } else { (y, w - 1 - x) };
                let (i, o) = ((y * w + x) * 4, (ny * h + nx) * 4);
                d[o..o + 4].copy_from_slice(&s[i..i + 4]);
            }
        }
        // the shadows turn with the picture as they are drawn: a mark only knows a shadow
        // that falls down or to the right
        Picture { full: out, halves: OnceLock::new(), opaque: self.opaque, cuts: None }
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

/// Two pictures are the same when they are one: a copy of an object shares its picture.
impl PartialEq for Picture {
    fn eq(&self, other: &Picture) -> bool {
        std::ptr::eq(self, other)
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

/// The point `p` turned about `c` by `angle` degrees, clockwise as seen on the sheet.
pub fn turned(p: P, c: P, angle: f32) -> P {
    if angle == 0.0 {
        return p;
    }
    let (sin, cos) = angle.to_radians().sin_cos();
    let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
    [c[0] + dx * cos - dy * sin, c[1] + dx * sin + dy * cos]
}

/// The middle of the rectangle `r` (left, top, right, bottom).
pub fn middle(r: [f32; 4]) -> P {
    [(r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0]
}

/// The corners of the rectangle `r` turned about its middle by `angle`: top left, top right,
/// bottom left, bottom right, as they are numbered in `handle_points`.
pub fn frame_corners(r: [f32; 4], angle: f32) -> [P; 4] {
    let c = middle(r);
    [[r[0], r[1]], [r[2], r[1]], [r[0], r[3]], [r[2], r[3]]].map(|p| turned(p, c, angle))
}

/// An angle brought into the range from -180 (not included) to 180 degrees.
pub fn normal_angle(angle: f32) -> f32 {
    let a = angle.rem_euclid(360.0);
    // the sum takes the sign off a zero, which would be written "-0"
    (if a > 180.0 { a - 360.0 } else { a }) + 0.0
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

/// Which handle of the frame `r` (left, top, right, bottom) the point `p` catches: a corner
/// (0..4) when it is near one, otherwise a side (4..8) when it is within `reach` of its line.
/// A side is caught anywhere along it, not only at its middle. The handles are numbered as in
/// `handle_points`.
pub fn frame_hit(r: [f32; 4], p: P, reach: f32) -> Option<u8> {
    let corners = [[r[0], r[1]], [r[2], r[1]], [r[0], r[3]], [r[2], r[3]]];
    let mut best: Option<(u8, f32)> = None;
    for (k, c) in corners.iter().enumerate() {
        let d = (c[0] - p[0]).hypot(c[1] - p[1]);
        if d <= reach * 1.5 && best.is_none_or(|b| d < b.1) {
            best = Some((k as u8, d));
        }
    }
    if let Some((k, _)) = best {
        return Some(k);
    }
    let along_x = p[0] >= r[0] - reach && p[0] <= r[2] + reach;
    let along_y = p[1] >= r[1] - reach && p[1] <= r[3] + reach;
    let sides = [(4u8, (p[1] - r[1]).abs(), along_x), (5, (p[0] - r[2]).abs(), along_y), (6, (p[1] - r[3]).abs(), along_x), (7, (p[0] - r[0]).abs(), along_y)];
    sides.iter().filter(|s| s.2 && s.1 <= reach).min_by(|a, b| a.1.total_cmp(&b.1)).map(|s| s.0)
}

/// The crop frame `r` after its handle is dragged by `d`. The handles are those of
/// `handle_points`; 8 moves the whole frame. The frame stays inside `within` (left, top,
/// right, bottom) and never gets smaller than `min`.
pub fn drag_crop(r: [f32; 4], handle: u8, d: P, within: [f32; 4], min: f32) -> [f32; 4] {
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
            o[0] = (r[0] + d[0]).clamp(within[0], (within[2] - w).max(within[0]));
            o[1] = (r[1] + d[1]).clamp(within[1], (within[3] - h).max(within[1]));
            o[2] = o[0] + w;
            o[3] = o[1] + h;
            return o;
        }
    };
    if left {
        o[0] = (r[0] + d[0]).clamp(within[0], (r[2] - min).max(within[0]));
    }
    if right {
        o[2] = (r[2] + d[0]).clamp((r[0] + min).min(within[2]), within[2]);
    }
    if top {
        o[1] = (r[1] + d[1]).clamp(within[1], (r[3] - min).max(within[1]));
    }
    if bottom {
        o[3] = (r[3] + d[1]).clamp((r[1] + min).min(within[3]), within[3]);
    }
    o
}

/// The keys held while the crop frame is pulled.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CropKeys {
    /// Shift: the frame is a square.
    pub square: bool,
    /// Alt: the frame grows and shrinks about its middle, both ways at once.
    pub centred: bool,
}

/// `drag_crop` with the keys held: a square frame, a frame that keeps its middle, or both.
/// A corner pulled for a square makes it as large as fits between the corner that stays and
/// the hand: the shorter of the two ways, so that it never reaches past the hand. A side
/// pulled for a square takes the other two sides with it, as far each way. Where the
/// frame runs out of room in `within` it stops whole, square as it was. `shape` is how many
/// times wider than high a square is in the frame's own units: 1, but for a picture shown
/// stretched. A square in whole units keeps to them, so that it is as wide as it is high
/// once its sides are rounded.
pub fn pull_crop(r: [f32; 4], handle: u8, d: P, within: [f32; 4], min: f32, keys: CropKeys, shape: f32) -> [f32; 4] {
    if handle > 7 || keys == CropKeys::default() {
        return drag_crop(r, handle, d, within, min);
    }
    // which side the handle pulls, across and down: the near one (left, top), the far one,
    // or neither
    let pulls: [f32; 2] = match handle {
        0 => [-1.0, -1.0],
        1 => [1.0, -1.0],
        2 => [-1.0, 1.0],
        3 => [1.0, 1.0],
        4 => [0.0, -1.0],
        5 => [1.0, 0.0],
        6 => [0.0, 1.0],
        _ => [-1.0, 0.0],
    };
    let whole = keys.square && (shape - 1.0).abs() < 0.001;
    /// What of the frame stays where it is along one direction.
    #[derive(Clone, Copy)]
    enum Held {
        Near(f32),
        Far(f32),
        Middle(f32),
        Both,
    }
    let (mut held, mut want, mut room) = ([Held::Both; 2], [0.0f32; 2], [f32::INFINITY; 2]);
    for ax in 0..2 {
        let (near, far) = (r[ax], r[ax + 2]);
        let pin = |v: f32| if whole { v.round() } else { v };
        let pulled = pulls[ax] != 0.0;
        held[ax] = if !pulled && !keys.square {
            Held::Both
        } else if !pulled || keys.centred {
            Held::Middle((near + far) / 2.0)
        } else if pulls[ax] > 0.0 {
            Held::Near(pin(near))
        } else {
            Held::Far(pin(far))
        };
        // the side under the hand goes with it; about the middle the other one goes as far
        want[ax] = (far - near) + pulls[ax] * d[ax] * if keys.centred { 2.0 } else { 1.0 };
        room[ax] = match held[ax] {
            Held::Near(a) => within[ax + 2] - a,
            Held::Far(a) => a - within[ax],
            Held::Middle(m) => 2.0 * (m - within[ax]).min(within[ax + 2] - m),
            Held::Both => f32::INFINITY,
        }
        .max(0.0);
    }
    let len = if keys.square {
        // the side of the square, as its height: at a corner, the shorter of what the hand
        // asks for
        let asked = match (pulls[0] != 0.0, pulls[1] != 0.0) {
            (true, true) => (want[0] / shape).min(want[1]),
            (true, false) => want[0] / shape,
            _ => want[1],
        };
        let most = (room[0] / shape).min(room[1]);
        let mut side = asked.clamp(min.max(min / shape).min(most), most);
        if whole {
            side = side.round();
            if side > most {
                side = most.floor();
            }
        }
        [side * shape, side]
    } else {
        [0, 1].map(|ax| if pulls[ax] == 0.0 { r[ax + 2] - r[ax] } else { want[ax].clamp(min.min(room[ax]), room[ax]) })
    };
    let mut o = r;
    for ax in 0..2 {
        let near = match held[ax] {
            Held::Near(a) => a,
            Held::Far(a) => a - len[ax],
            Held::Middle(m) => {
                let near = m - len[ax] / 2.0;
                (if whole { near.round() } else { near }).min(within[ax + 2] - len[ax]).max(within[ax])
            }
            Held::Both => continue,
        };
        (o[ax], o[ax + 2]) = (near, near + len[ax]);
    }
    o
}

/// Where the crop frame of a sheet may reach while it is pulled with a key held. `world` is
/// all the room there is, `sheet` the sheet itself, `frame` the frame as it was when the pull
/// began and `hand` where the pointer is. A square, or a frame growing both ways, would
/// otherwise leave the sheet without the hand ever going there; so it stays on the sheet, and
/// goes past it only as far as the hand does, or as the frame already lay.
pub fn crop_room(world: [f32; 4], sheet: [f32; 4], frame: [f32; 4], hand: P) -> [f32; 4] {
    let past = (sheet[0] - hand[0]).max(hand[0] - sheet[2]).max(sheet[1] - hand[1]).max(hand[1] - sheet[3]).max(0.0);
    [
        (sheet[0] - past).min(frame[0]).max(world[0]),
        (sheet[1] - past).min(frame[1]).max(world[1]),
        (sheet[2] + past).max(frame[2]).min(world[2]),
        (sheet[3] + past).max(frame[3]).min(world[3]),
    ]
}

/// The crop frame drawn anew by a drag from `start` to `now`, inside `within`: between the
/// two, a square from `start` towards `now`, or, about its middle, a frame around `start`.
pub fn draw_crop(start: P, now: P, within: [f32; 4], keys: CropKeys, shape: f32) -> [f32; 4] {
    let inside = |q: P| [q[0].clamp(within[0], within[2]), q[1].clamp(within[1], within[3])];
    let (s, e) = (inside(start), inside(now));
    let d = [e[0] - s[0], e[1] - s[1]];
    // a frame of no size yet, pulled by the corner that goes the way of the hand
    let corner = match (d[0] < 0.0, d[1] < 0.0) {
        (true, true) => 0,
        (false, true) => 1,
        (true, false) => 2,
        (false, false) => 3,
    };
    pull_crop([s[0], s[1], s[0], s[1]], corner, d, within, 0.0, keys, shape)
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
    /// The room the shape takes on the sheet (left, top, right, bottom): for a turned shape,
    /// the upright room around its turned frame.
    pub fn bounds(&self) -> [f32; 4] {
        let (r, angle) = self.frame();
        if angle == 0.0 {
            return r;
        }
        let c = frame_corners(r, angle);
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for p in c {
            b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
        }
        b
    }

    /// The frame of the shape as it stands before it is turned (left, top, right, bottom), and
    /// the angle it is turned by about the middle of that frame. Strokes and lines keep no
    /// angle: a turn moves their points, and their frame is always upright.
    pub fn frame(&self) -> ([f32; 4], f32) {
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
        let r = match self {
            Shape::Pen { pts, width, .. } | Shape::Highlight { pts, width, .. } | Shape::Heal { pts, width } => pts_bounds(pts, width / 2.0),
            Shape::Line { a, b, width, .. } => pts_bounds(&[*a, *b], width * 2.0),
            // the curve never leaves the points that pull it, and so the handles on them stay
            // inside the frame too
            Shape::Arrow { a, b, width, bend, .. } => pts_bounds(&[&[*a][..], bend, &[*b]].concat(), width * 2.0),
            Shape::Rect { a, b, width, .. } | Shape::Oval { a, b, width, .. } => pts_bounds(&[*a, *b], width / 2.0),
            Shape::Censor { a, b, .. } | Shape::Image { a, b, .. } => pts_bounds(&[*a, *b], 0.0),
            Shape::Text { pos, text, size, font, area, .. } => {
                let (_, w, h) = lay_text(text, *size, *font, *area);
                let pad = text_pad(*size);
                [pos[0] - pad, pos[1] - pad, pos[0] + w + pad, pos[1] + h + pad]
            }
            Shape::Number { pos, radius, .. } => [pos[0] - radius, pos[1] - radius, pos[0] + radius, pos[1] + radius],
        };
        (r, self.angle())
    }

    /// The angle the shape is turned by, for the shapes that keep one.
    pub fn angle(&self) -> f32 {
        match self {
            Shape::Rect { angle, .. } | Shape::Oval { angle, .. } | Shape::Censor { angle, .. } | Shape::Image { angle, .. } | Shape::Text { angle, .. } => *angle,
            _ => 0.0,
        }
    }

    pub fn angle_mut(&mut self) -> Option<&mut f32> {
        match self {
            Shape::Rect { angle, .. } | Shape::Oval { angle, .. } | Shape::Censor { angle, .. } | Shape::Image { angle, .. } | Shape::Text { angle, .. } => Some(angle),
            _ => None,
        }
    }

    /// Whether the shape can be turned. A numbered marker is round, and its number is meant
    /// to be read: a turn would show nothing or spoil it.
    pub fn turns(&self) -> bool {
        !matches!(self, Shape::Number { .. })
    }

    /// The frame of a text and its angle. Nothing for other shapes.
    pub fn text_frame(&self) -> Option<([f32; 4], f32)> {
        matches!(self, Shape::Text { .. }).then(|| self.frame())
    }

    /// Whether the point `p` is on the shape or within `tol` of it. A turned shape is caught
    /// by its turned frame, not by the upright room around it.
    pub fn hit(&self, p: P, tol: f32) -> bool {
        // an arrow is caught along its line and its head, not anywhere in its frame, which a
        // slanted or a bent arrow leaves mostly empty
        if let Shape::Arrow { a, b, width, bend, .. } = self {
            let reach = tol + width / 2.0;
            let line = arrow_line(*a, bend, *b);
            let (l, r) = arrow_head(*a, bend, *b, *width);
            let near = |s: &[P]| s.windows(2).any(|w| to_segment(p, w[0], w[1]) <= reach);
            return near(&line) || near(&[l, *b, r]);
        }
        let (b, angle) = self.frame();
        let p = turned(p, middle(b), -angle);
        p[0] >= b[0] - tol && p[0] <= b[2] + tol && p[1] >= b[1] - tol && p[1] <= b[3] + tol
    }

    pub fn translate(&mut self, d: P) {
        let mv = |p: &mut P| {
            p[0] += d[0];
            p[1] += d[1];
        };
        match self {
            Shape::Pen { pts, .. } | Shape::Highlight { pts, .. } | Shape::Heal { pts, .. } => pts.iter_mut().for_each(mv),
            Shape::Arrow { a, b, bend, .. } => {
                mv(a);
                mv(b);
                bend.iter_mut().for_each(mv);
            }
            Shape::Line { a, b, .. }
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
        // a text stays as it stands, upright or at its angle, and keeps its size: it goes
        // where its middle goes, so it stays over what it was written on
        if let Some((r, _)) = self.text_frame() {
            let c = middle(r);
            let n = f(c);
            self.translate([n[0] - c[0], n[1] - c[1]]);
            return;
        }
        let ap = |p: &mut P| *p = f(*p);
        match self {
            Shape::Pen { pts, .. } | Shape::Highlight { pts, .. } | Shape::Heal { pts, .. } => pts.iter_mut().for_each(ap),
            Shape::Arrow { a, b, bend, .. } => {
                ap(a);
                ap(b);
                bend.iter_mut().for_each(ap);
            }
            Shape::Line { a, b, .. }
            | Shape::Rect { a, b, .. }
            | Shape::Oval { a, b, .. }
            | Shape::Censor { a, b, .. } => {
                ap(a);
                ap(b);
            }
            Shape::Number { pos, .. } => ap(pos),
            Shape::Text { .. } => {}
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

/// Turns everything on a sheet `w` wide and `h` high by a quarter. Pictures turn with the
/// sheet; text and numbered markers stay upright and only change their place.
pub fn turn_shapes(shapes: &mut [Shape], clockwise: bool, w: f32, h: f32) {
    let f = move |p: P| if clockwise { [h - p[1], p[0]] } else { [p[1], w - p[0]] };
    // a picture shared by several objects is turned once
    let mut turned: Vec<(Arc<Picture>, Arc<Picture>)> = Vec::new();
    for s in shapes {
        if let Shape::Image { a, b, pic, src, .. } = s {
            let (pa, pb) = (f(*a), f(*b));
            *a = [pa[0].min(pb[0]), pa[1].min(pb[1])];
            *b = [pa[0].max(pb[0]), pa[1].max(pb[1])];
            let (pw, ph) = (pic.width() as f32, pic.height() as f32);
            *src = if clockwise { [ph - src[3], src[0], ph - src[1], src[2]] } else { [src[1], pw - src[2], src[3], pw - src[0]] };
            let new = match turned.iter().find(|(old, _)| Arc::ptr_eq(old, pic)) {
                Some((_, new)) => new.clone(),
                None => {
                    let new = Arc::new(pic.turned(clockwise));
                    turned.push((pic.clone(), new.clone()));
                    new
                }
            };
            *pic = new;
        } else {
            s.map_points(&f);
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

pub(crate) fn paint_of(c: Color32) -> sk::Paint<'static> {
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

pub(crate) fn smooth_path(pts: &[P]) -> Option<sk::Path> {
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

/// How far the frame of a text lies from its letters.
fn text_pad(size: f32) -> f32 {
    size * 0.3
}

/// Breaks the lines of `text` that are wider than `width`: between words where there is a
/// gap to break at, inside a word when the word alone is too wide. The gap a line is broken
/// at is left out, and a line always keeps at least one letter.
pub fn wrap_text(text: &str, size: f32, font: FontChoice, width: f32) -> String {
    let f = font.font();
    let sf = f.as_scaled(PxScale::from(size));
    // the frame is worked out from the width and back, which may lose the last bit of it
    let width = width + size * 0.02;
    let mut out = String::with_capacity(text.len() + 8);
    for (n, para) in text.split('\n').enumerate() {
        if n > 0 {
            out.push('\n');
        }
        // the line being filled: its text, its width, its last letter and its last gap
        let mut cur = String::new();
        let mut lw = 0.0f32;
        let mut prev = None;
        let mut gap: Option<(usize, usize)> = None;
        for ch in para.chars() {
            let id = sf.glyph_id(ch);
            let step = |prev: Option<ab_glyph::GlyphId>| sf.h_advance(id) + prev.map_or(0.0, |p| sf.kern(p, id));
            if ch.is_whitespace() {
                // a gap never starts a line of its own: it hangs past the edge
                gap = match gap {
                    Some((from, to)) if to == cur.len() => Some((from, to + ch.len_utf8())),
                    _ => Some((cur.len(), cur.len() + ch.len_utf8())),
                };
                lw += step(prev);
                cur.push(ch);
                prev = Some(id);
                continue;
            }
            if lw + step(prev) > width && !cur.is_empty() {
                // what stands after the last gap goes down with the letter that did not fit;
                // a line that starts with its only gap has nothing to leave behind
                let rest = match gap.filter(|g| g.0 > 0) {
                    Some((from, to)) => {
                        let rest = cur[to..].to_string();
                        cur.truncate(from);
                        rest
                    }
                    None => String::new(),
                };
                out.push_str(&cur);
                out.push('\n');
                cur = rest;
                gap = None;
                lw = 0.0;
                prev = None;
                for c in cur.chars() {
                    let i = sf.glyph_id(c);
                    lw += sf.h_advance(i) + prev.map_or(0.0, |p| sf.kern(p, i));
                    prev = Some(i);
                }
                if lw + step(prev) > width && !cur.is_empty() {
                    out.push_str(&cur);
                    out.push('\n');
                    cur.clear();
                    lw = 0.0;
                    prev = None;
                }
            }
            lw += step(prev);
            cur.push(ch);
            prev = Some(id);
        }
        out.push_str(&cur);
    }
    out
}

/// A text as it is drawn in its box `area`: its lines, and the width and the height it takes.
fn lay_text(text: &str, size: f32, font: FontChoice, area: P) -> (std::borrow::Cow<'_, str>, f32, f32) {
    let lines = if area[0] > 0.0 { std::borrow::Cow::Owned(wrap_text(text, size, font, area[0])) } else { std::borrow::Cow::Borrowed(text) };
    let (w, h) = measure_text(&lines, size, font);
    (lines, if area[0] > 0.0 { area[0] } else { w }, h.max(area[1]))
}

/// Applies `change` to a shape and, if the shape is turned, moves it so that the point `held`
/// picks on its upright frame stays where it was on the sheet. A turned shape turns about
/// the middle of its frame, and that middle moves whenever the frame changes its size: what
/// stays in place by itself on an upright shape has to be put back on a turned one.
fn keeping(shape: &mut Shape, held: impl Fn(&Shape) -> P, change: impl FnOnce(&mut Shape)) {
    let on_sheet = |s: &Shape| {
        let (r, angle) = s.frame();
        (angle != 0.0).then(|| turned(held(s), middle(r), angle))
    };
    let was = on_sheet(shape);
    change(shape);
    if let (Some(was), Some(now)) = (was, on_sheet(shape)) {
        shape.translate([was[0] - now[0], was[1] - now[1]]);
    }
}

/// The corner of a frame that stays when its handle `handle` is pulled: across from a corner
/// handle; for a side, an end of the side across. Numbered as in `handle_points`.
fn corner_across(handle: u8) -> usize {
    match handle {
        0 => 3,
        1 | 4 => 2,
        2 | 7 => 1,
        _ => 0,
    }
}

fn frame_corner(s: &Shape, k: usize) -> P {
    let r = s.frame().0;
    [[r[0], r[1]], [r[2], r[1]], [r[0], r[3]], [r[2], r[3]]][k]
}

/// Moves the handle `handle` (numbered as in `handle_points`) of the frame of a text to `p`.
/// A side changes the width or the height alone, a corner both. The lines are broken to fit
/// the new width, the letters keep their size, and the box never gets lower than its lines:
/// a box made lower than that follows the text again. A turned text is resized along its own
/// sides, and the corner across from the handle keeps its place on the sheet.
pub fn resize_text(shape: &mut Shape, handle: u8, p: P) {
    let Some((b, angle)) = shape.text_frame() else { return };
    // the pointer as the text sees it, standing upright
    let p = turned(p, middle(b), -angle);
    let stays = corner_across(handle);
    keeping(shape, |s| frame_corner(s, stays), |shape| {
        let Shape::Text { pos, text, size, font, area, .. } = shape else { return };
        let pad = text_pad(*size);
        let r = resize_rect(b, handle, p, false, *size + pad * 2.0);
        if !matches!(handle, 4 | 6) {
            area[0] = r[2] - r[0] - pad * 2.0;
            pos[0] = r[0] + pad;
        }
        if !matches!(handle, 5 | 7) {
            area[1] = (r[3] - r[1] - pad * 2.0).max(1.0);
        }
        let (_, _, h) = lay_text(text, *size, *font, *area);
        // a handle on the top edge leaves the bottom edge where it was
        if matches!(handle, 0 | 1 | 4) {
            pos[1] = b[3] - pad - h;
        }
    });
}

/// Moves the handle `handle` (numbered as in `handle_points`) of a picture to `p`. A side
/// changes the width or the height alone; a corner changes both and, with `keep_ratio`, keeps
/// the proportions. A turned picture is resized along its own sides, and the corner across
/// from the handle keeps its place on the sheet.
pub fn resize_picture(shape: &mut Shape, handle: u8, p: P, keep_ratio: bool, min: f32) {
    let (r, angle) = shape.frame();
    let p = turned(p, middle(r), -angle);
    let stays = corner_across(handle);
    keeping(shape, |s| frame_corner(s, stays), |shape| {
        if let Shape::Image { a, b, .. } = shape {
            let n = resize_rect([a[0], a[1], b[0], b[1]], handle, p, keep_ratio, min);
            *a = [n[0], n[1]];
            *b = [n[2], n[3]];
        }
    });
}

/// Moves an end of a shape drawn between two points to `p`: its first point when `second` is
/// false, its second otherwise. The other end keeps its place on the sheet, also when the
/// shape is turned.
pub fn resize_ends(shape: &mut Shape, second: bool, p: P) {
    let (r, angle) = shape.frame();
    let p = turned(p, middle(r), -angle);
    let other = |s: &Shape| match s {
        Shape::Line { a, b, .. } | Shape::Arrow { a, b, .. } | Shape::Rect { a, b, .. } | Shape::Oval { a, b, .. } | Shape::Censor { a, b, .. } => {
            if second {
                *a
            } else {
                *b
            }
        }
        _ => [0.0, 0.0],
    };
    keeping(shape, other, |shape| {
        if let Some((a, b)) = shape.ends_mut() {
            *(if second { b } else { a }) = p;
        }
    });
}

/// Changes what a text says or how it is set (its words, size, font or box) with `change`.
/// A turned text is put back so that its first line starts where it did, as an upright text
/// does by itself. Not for changing the angle, which is meant to turn about the middle.
pub fn edit_text(shape: &mut Shape, change: impl FnOnce(&mut Shape)) {
    let start = |s: &Shape| match s {
        Shape::Text { pos, .. } => *pos,
        _ => [0.0, 0.0],
    };
    keeping(shape, start, change);
}

/// Keeps the part `new_src` of a picture object (see `crop_object`). What is kept stays where
/// it was on the sheet, also when the picture is turned.
pub fn crop_picture(shape: &mut Shape, new_src: [f32; 4]) {
    // a point of the picture that is kept: the middle of the new part, in the upright layout
    let kept = |s: &Shape| match s {
        Shape::Image { a, b, src, .. } => {
            let (na, nb) = crop_object(*a, *b, *src, new_src);
            [(na[0] + nb[0]) / 2.0, (na[1] + nb[1]) / 2.0]
        }
        _ => [0.0, 0.0],
    };
    keeping(shape, kept, |shape| {
        if let Shape::Image { a, b, src, .. } = shape {
            let (na, nb) = crop_object(*a, *b, *src, new_src);
            (*a, *b, *src) = (na, nb, new_src);
        }
    });
}

/// The shape `orig` turned so that the handle above its top edge points at `p`, and the angle
/// to show for it. The angle is in whole degrees, or in steps of fifteen with `steps`. A
/// shape that keeps an angle gets that angle; a stroke or a line is turned by it from how it
/// was, its points going round the middle of its frame. Always from the shape as it was when
/// the handle was caught, so that a long pull adds up to no error.
pub fn turn_shape(orig: &Shape, p: P, steps: bool) -> Option<(Shape, f32)> {
    if !orig.turns() {
        return None;
    }
    let c = middle(orig.frame().0);
    if (p[0] - c[0]).hypot(p[1] - c[1]) < 1.0 {
        return None;
    }
    // upright, the handle is straight above the middle
    let a = (p[1] - c[1]).atan2(p[0] - c[0]).to_degrees() + 90.0;
    let a = normal_angle(if steps { (a / 15.0).round() * 15.0 } else { a.round() });
    let mut shape = orig.clone();
    match &mut shape {
        Shape::Pen { pts, .. } | Shape::Highlight { pts, .. } | Shape::Heal { pts, .. } => pts.iter_mut().for_each(|q| *q = turned(*q, c, a)),
        Shape::Line { a: from, b: to, .. } => {
            *from = turned(*from, c, a);
            *to = turned(*to, c, a);
        }
        Shape::Arrow { a: from, b: to, bend, .. } => {
            *from = turned(*from, c, a);
            *to = turned(*to, c, a);
            bend.iter_mut().for_each(|q| *q = turned(*q, c, a));
        }
        other => {
            if let Some(angle) = other.angle_mut() {
                *angle = a;
            }
        }
    }
    Some((shape, a))
}

/// The outlines of the letters of a text with its top left at (x, y), as `draw_text` sets them.
fn text_path(text: &str, x: f32, y: f32, size: f32, font: FontChoice) -> Option<sk::Path> {
    use ab_glyph::OutlineCurve::{Cubic, Line, Quad};
    let f = font.font();
    let sf = f.as_scaled(PxScale::from(size));
    let line_h = sf.height() + sf.line_gap();
    let (kx, ky) = (sf.h_scale_factor(), sf.v_scale_factor());
    let mut pb = sk::PathBuilder::new();
    for (li, line) in text.split('\n').enumerate() {
        let mut cx = x;
        let base = y + sf.ascent() + li as f32 * line_h;
        let mut prev = None;
        for ch in line.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                cx += sf.kern(p, id);
            }
            if let Some(o) = f.outline(id) {
                // the font counts up from the line the letters stand on
                let at = |p: &ab_glyph::Point| (cx + p.x * kx, base - p.y * ky);
                let mut end: Option<ab_glyph::Point> = None;
                for curve in &o.curves {
                    let (from, to) = match curve {
                        Line(a, b) => (a, b),
                        Quad(a, _, c) => (a, c),
                        Cubic(a, _, _, d) => (a, d),
                    };
                    // a curve that does not go on from the last one starts a new outline
                    if end != Some(*from) {
                        if end.is_some() {
                            pb.close();
                        }
                        let (x, y) = at(from);
                        pb.move_to(x, y);
                    }
                    match curve {
                        Line(_, b) => {
                            let (x, y) = at(b);
                            pb.line_to(x, y);
                        }
                        Quad(_, b, c) => {
                            let ((x1, y1), (x, y)) = (at(b), at(c));
                            pb.quad_to(x1, y1, x, y);
                        }
                        Cubic(_, b, c, d) => {
                            let ((x1, y1), (x2, y2), (x, y)) = (at(b), at(c), at(d));
                            pb.cubic_to(x1, y1, x2, y2, x, y);
                        }
                    }
                    end = Some(*to);
                }
                if end.is_some() {
                    pb.close();
                }
            }
            cx += sf.h_advance(id);
            prev = Some(id);
        }
    }
    pb.finish()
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

/// How far around a healing stroke the first, smooth fill takes its colours from.
const HEAL_REACH: f32 = 6.0;

/// What healing strokes came out as, by what was under them: the sheet is drawn anew on
/// every change, and finding texture for a stroke takes much longer than all the rest.
static HEALED: OnceLock<std::sync::Mutex<std::collections::HashMap<u64, Vec<u8>>>> = OnceLock::new();
const HEALED_KEPT: usize = 64;

/// Fills what lies under the stroke along `pts`, `width` wide, from the pixels around it,
/// with their grain, taken from as far as one and a half widths of the stroke around it.
fn heal_stroke(pm: &mut sk::Pixmap, pts: &[P], width: f32) {
    let Some(path) = smooth_path(pts) else { return };
    let pad = width / 2.0 + (width * 1.5).max(24.0);
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in pts {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let x0 = ((lo[0] - pad).floor() as i32).clamp(0, pw);
    let y0 = ((lo[1] - pad).floor() as i32).clamp(0, ph);
    let x1 = ((hi[0] + pad).ceil() as i32).clamp(0, pw);
    let y1 = ((hi[1] + pad).ceil() as i32).clamp(0, ph);
    let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
    let Some(mut mask) = sk::Pixmap::new(w.max(1) as u32, h.max(1) as u32) else { return };
    if w == 0 || h == 0 {
        return;
    }
    let st = sk::Stroke { width: width.max(1.0), line_cap: sk::LineCap::Round, line_join: sk::LineJoin::Round, ..Default::default() };
    let mut paint = sk::Paint::default();
    paint.set_color(sk::Color::BLACK);
    mask.stroke_path(&path, &paint, &st, sk::Transform::from_translate(-x0 as f32, -y0 as f32), None);
    let hole: Vec<bool> = mask.data().chunks_exact(4).map(|p| p[3] > 0).collect();
    let stride = pw as usize * 4;
    let data = pm.data_mut();
    let mut part = Vec::with_capacity(w * h * 4);
    for y in y0 as usize..y1 as usize {
        part.extend_from_slice(&data[y * stride + x0 as usize * 4..y * stride + x1 as usize * 4]);
    }
    let key = {
        use std::hash::{Hash, Hasher};
        let mut hs = std::collections::hash_map::DefaultHasher::new();
        (w, h, &part, &hole).hash(&mut hs);
        hs.finish()
    };
    let cache = HEALED.get_or_init(Default::default);
    let known = cache.lock().ok().and_then(|c| c.get(&key).cloned());
    match known {
        Some(done) => part = done,
        None => {
            crate::heal::heal(&mut part, w, h, &hole, HEAL_REACH);
            if let Ok(mut c) = cache.lock() {
                if c.len() >= HEALED_KEPT {
                    c.clear();
                }
                c.insert(key, part.clone());
            }
        }
    }
    // premultiplied: no colour may be above its alpha
    for p in part.chunks_exact_mut(4) {
        for k in 0..3 {
            p[k] = p[k].min(p[3]);
        }
    }
    for (row, y) in (y0 as usize..y1 as usize).enumerate() {
        data[y * stride + x0 as usize * 4..y * stride + x1 as usize * 4].copy_from_slice(&part[row * w * 4..(row + 1) * w * 4]);
    }
}

/// A censor block turned by `angle` about its middle: its squares run along its own sides.
/// Every pixel whose middle lies in the turned block takes the mean colour of its square.
fn pixelate_turned(pm: &mut sk::Pixmap, a: P, b: P, block: f32, angle: f32) {
    let (x, y, w, h) = norm_rect(a, b);
    let c = [x + w / 2.0, y + h / 2.0];
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    // the upright room around the turned block, on the picture
    let corners = frame_corners([x, y, x + w, y + h], angle);
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in corners {
        (x0, y0, x1, y1) = (x0.min(p[0]), y0.min(p[1]), x1.max(p[0]), y1.max(p[1]));
    }
    let (x0, y0) = ((x0.floor() as i32).clamp(0, pw), (y0.floor() as i32).clamp(0, ph));
    let (x1, y1) = ((x1.ceil() as i32).clamp(0, pw), (y1.ceil() as i32).clamp(0, ph));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let bs = block.max(2.0).round();
    let (cols, rows) = ((w / bs).ceil().max(1.0) as usize, (h / bs).ceil().max(1.0) as usize);
    let mut sums = vec![[0u32; 4]; cols * rows];
    let mut counts = vec![0u32; cols * rows];
    // which square each pixel of that room belongs to, if any
    let (rw, rh) = ((x1 - x0) as usize, (y1 - y0) as usize);
    let mut square = vec![u32::MAX; rw * rh];
    let data = pm.data_mut();
    // turning back by the angle, worked out once for all the pixels
    let (sin, cos) = (-angle).to_radians().sin_cos();
    for yy in y0..y1 {
        for xx in x0..x1 {
            // the pixel's middle as the block sees it, standing upright
            let (dx, dy) = (xx as f32 + 0.5 - c[0], yy as f32 + 0.5 - c[1]);
            let (lx, ly) = (c[0] + dx * cos - dy * sin - x, c[1] + dx * sin + dy * cos - y);
            if lx < 0.0 || ly < 0.0 || lx >= w || ly >= h {
                continue;
            }
            let k = ((ly / bs) as usize).min(rows - 1) * cols + ((lx / bs) as usize).min(cols - 1);
            square[(yy - y0) as usize * rw + (xx - x0) as usize] = k as u32;
            let i = ((yy * pw + xx) * 4) as usize;
            for n in 0..4 {
                sums[k][n] += data[i + n] as u32;
            }
            counts[k] += 1;
        }
    }
    for yy in y0..y1 {
        for xx in x0..x1 {
            let k = square[(yy - y0) as usize * rw + (xx - x0) as usize];
            if k == u32::MAX {
                continue;
            }
            let (sum, n) = (sums[k as usize], counts[k as usize].max(1));
            let i = ((yy * pw + xx) * 4) as usize;
            for m in 0..4 {
                data[i + m] = (sum[m] / n) as u8;
            }
        }
    }
}

/// Draws the part `src` of a picture into the rectangle from `a` to `b`, turned by `angle`
/// about the middle of that rectangle.
fn draw_picture(pm: &mut sk::Pixmap, pic: &Picture, a: P, b: P, src: [f32; 4], angle: f32) {
    let (x, y, w, h) = norm_rect(a, b);
    let Some(dest) = sk::Rect::from_xywh(x, y, w, h) else { return };
    let kx = w / (src[2] - src[0]).max(0.001);
    let ky = h / (src[3] - src[1]).max(0.001);
    if angle == 0.0 && (w - (src[2] - src[0])).abs() < 0.5 && (h - (src[3] - src[1])).abs() < 0.5 {
        // at its real size a picture is put on whole pixels and copied, so that moving it
        // never blurs it
        let part = [src[0].round() as i32, src[1].round() as i32, src[2].round() as i32, src[3].round() as i32];
        blit(pm, pic, x.round() as i32 - part[0], y.round() as i32 - part[1], part);
        return;
    }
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
    // the turn is applied to the rectangle and to the picture in it alike
    let turn = if angle == 0.0 { sk::Transform::identity() } else { sk::Transform::from_rotate_at(angle, x + w / 2.0, y + h / 2.0) };
    pm.fill_rect(dest, &paint, turn, None);
}

/// Copies the part `part` (left, top, right, bottom, in the picture's pixels) of a picture so
/// that the picture's pixel (0, 0) would land on (`ox`, `oy`).
fn blit(pm: &mut sk::Pixmap, pic: &Picture, ox: i32, oy: i32, part: [i32; 4]) {
    let (pw, ph) = (pic.full.width() as i32, pic.full.height() as i32);
    let (dw, dh) = (pm.width() as i32, pm.height() as i32);
    // in the picture's pixels: what is asked for, what there is, and what lands on the target
    let (x0, x1) = (part[0].max(0).max(-ox), part[2].min(pw).min(dw - ox));
    let (y0, y1) = (part[1].max(0).max(-oy), part[3].min(ph).min(dh - oy));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let s = pic.full.data();
    let d = pm.data_mut();
    let n = ((x1 - x0) * 4) as usize;
    for y in y0..y1 {
        let si = ((y * pw + x0) * 4) as usize;
        let di = (((y + oy) * dw + x0 + ox) * 4) as usize;
        if pic.opaque {
            d[di..di + n].copy_from_slice(&s[si..si + n]);
            continue;
        }
        for (dp, sp) in d[di..di + n].chunks_exact_mut(4).zip(s[si..si + n].chunks_exact(4)) {
            match sp[3] {
                255 => dp.copy_from_slice(sp),
                0 => {}
                a => {
                    let inv = 255 - a as u32;
                    for k in 0..4 {
                        dp[k] = (sp[k] as u32 + (dp[k] as u32 * inv + 127) / 255).min(255) as u8;
                    }
                }
            }
        }
    }
}

pub fn number_text_color(fill: Color32, color: Color32) -> Color32 {
    if fill.a() < 10 {
        return color;
    }
    color
}

/// The curves an arrow bent by `bend` is made of, each from its start through the point that
/// pulls it to its end. The points pull the curve as the points off the outline of a TrueType
/// letter do: the curve starts at `a` and ends at `b`, and between two neighbouring points it
/// passes through the middle of them, so it never breaks into a corner. A straight arrow has
/// none.
pub fn arrow_pieces(a: P, bend: &[P], b: P) -> Vec<[P; 3]> {
    let mid = |p: P, q: P| [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0];
    let mut out = Vec::with_capacity(bend.len());
    let mut from = a;
    for (i, c) in bend.iter().enumerate() {
        let to = bend.get(i + 1).map(|n| mid(*c, *n)).unwrap_or(b);
        out.push([from, *c, to]);
        from = to;
    }
    out
}

/// The line of an arrow from its tail to its head as short straight steps: the two ends of
/// a straight arrow, many points along a bent one.
pub fn arrow_line(a: P, bend: &[P], b: P) -> Vec<P> {
    const STEPS: usize = 24;
    let mut out = vec![a];
    if bend.is_empty() {
        out.push(b);
    }
    for [s, c, e] in arrow_pieces(a, bend, b) {
        for k in 1..=STEPS {
            let t = k as f32 / STEPS as f32;
            let u = 1.0 - t;
            out.push([u * u * s[0] + 2.0 * u * t * c[0] + t * t * e[0], u * u * s[1] + 2.0 * u * t * c[1] + t * t * e[1]]);
        }
    }
    out
}

/// The free ends of the two strokes of an arrow's head. The head points the way the line
/// runs into `b`, and is no longer than nearly half of the last piece of the line, so that a
/// short arrow is still more line than head.
pub fn arrow_head(a: P, bend: &[P], b: P, width: f32) -> (P, P) {
    let len = |p: P, q: P| (q[0] - p[0]).hypot(q[1] - p[1]);
    // the line comes into the head from the last point that pulls it, or from the tail; a
    // point lying on the head itself shows no way, and the one before it is taken
    let from = bend.iter().rev().copied().find(|p| len(*p, b) > 0.001).unwrap_or(a);
    let last = match arrow_pieces(a, bend, b).last() {
        Some(piece) => arrow_line(piece[0], &[piece[1]], piece[2]).windows(2).map(|w| len(w[0], w[1])).sum(),
        None => len(a, b),
    };
    let head = (width * 4.5).min(last.max(0.001) * 0.45);
    let ang = (b[1] - from[1]).atan2(b[0] - from[0]);
    let end = |s: f32| {
        let ha = ang + std::f32::consts::PI - s * 0.52;
        [b[0] + head * ha.cos(), b[1] + head * ha.sin()]
    };
    (end(-1.0), end(1.0))
}

/// How far the point `p` is from the straight piece between `a` and `b`.
fn to_segment(p: P, a: P, b: P) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy)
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
        Shape::Arrow { a, b, color, width, bend } => {
            let mut pb = sk::PathBuilder::new();
            pb.move_to(a[0], a[1]);
            if bend.is_empty() {
                pb.line_to(b[0], b[1]);
            }
            for [_, c, e] in arrow_pieces(*a, bend, *b) {
                pb.quad_to(c[0], c[1], e[0], e[1]);
            }
            for h in <[P; 2]>::from(arrow_head(*a, bend, *b, *width)) {
                pb.move_to(b[0], b[1]);
                pb.line_to(h[0], h[1]);
            }
            if let Some(path) = pb.finish() {
                let st = sk::Stroke { width: *width, line_cap: sk::LineCap::Round, line_join: sk::LineJoin::Round, ..Default::default() };
                pm.stroke_path(&path, &paint_of(*color), &st, t, None);
            }
        }
        Shape::Rect { a, b, color, width, fill, angle } | Shape::Oval { a, b, color, width, fill, angle } => {
            let (x, y, w, h) = norm_rect(*a, *b);
            // a turned shape turns about its middle; an upright one is drawn as it always was
            let t = if *angle == 0.0 { t } else { sk::Transform::from_rotate_at(*angle, x + w / 2.0, y + h / 2.0) };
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
        Shape::Censor { a, b, block, angle } if *angle == 0.0 => pixelate(pm, *a, *b, *block),
        Shape::Censor { a, b, block, angle } => pixelate_turned(pm, *a, *b, *block, *angle),
        Shape::Heal { pts, width } => heal_stroke(pm, pts, *width),
        Shape::Image { a, b, pic, src, angle } => draw_picture(pm, pic, *a, *b, *src, *angle),
        Shape::Text { pos, text, color, size, fill, outline, font, area, angle } => {
            let (lines, w, h) = lay_text(text, *size, *font, *area);
            let text = lines.as_ref();
            let pad = size * 0.25;
            // an upright text is drawn as it always was; a turned one from the outlines of
            // its letters, about the middle of its frame
            let t = if *angle == 0.0 { t } else { sk::Transform::from_rotate_at(*angle, pos[0] + w / 2.0, pos[1] + h / 2.0) };
            if fill.a() > 0 {
                if let Some(path) = rounded_rect_path(pos[0] - pad, pos[1] - pad * 0.6, w + pad * 2.0, h + pad * 1.2, size * 0.25) {
                    pm.fill_path(&path, &paint_of(*fill), sk::FillRule::Winding, t, None);
                }
            }
            if *angle != 0.0 {
                if let Some(path) = text_path(text, pos[0], pos[1], *size, *font) {
                    if outline.a() > 0 {
                        let o = (size / 14.0).max(1.0);
                        for (dx, dy) in [(-o, 0.0), (o, 0.0), (0.0, -o), (0.0, o), (-o, -o), (o, o), (-o, o), (o, -o)] {
                            pm.fill_path(&path, &paint_of(*outline), sk::FillRule::Winding, t.pre_translate(dx, dy), None);
                        }
                    }
                    pm.fill_path(&path, &paint_of(*color), sk::FillRule::Winding, t, None);
                }
                return;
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

/// The part `frame` of the sheet: the sheet's own colour with everything drawn on it.
/// The smallest box `[x0, y0, x1, y1]` (the ends not included) around everything in `pm` that
/// is not the bare sheet; `None` where there is only sheet. A pixel within a few steps of the
/// sheet's colour counts as sheet, so the soft edge of a shadow is not left behind in a sliver.
pub fn content_bounds(pm: &sk::Pixmap, sheet: Color32) -> Option<[u32; 4]> {
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    // the pixmap's pixels are premultiplied, as a Color32 is
    let bare = sheet.to_array();
    let is_content = |p: &[u8]| p.iter().zip(bare).any(|(a, b)| a.abs_diff(b) > 8);
    let data = pm.data();
    let row_has = |y: usize| data[y * w * 4..(y + 1) * w * 4].chunks_exact(4).any(is_content);
    let top = (0..h).find(|&y| row_has(y))?;
    let bottom = (top..h).rev().find(|&y| row_has(y)).unwrap_or(top);
    let col_has = |x: usize| (top..=bottom).any(|y| is_content(&data[(y * w + x) * 4..(y * w + x) * 4 + 4]));
    let left = (0..w).find(|&x| col_has(x)).unwrap_or(0);
    let right = (left..w).rev().find(|&x| col_has(x)).unwrap_or(left);
    Some([left as u32, top as u32, right as u32 + 1, bottom as u32 + 1])
}

pub fn annotate(shapes: &[Shape], frame: Frame, sheet: Color32) -> sk::Pixmap {
    let mut pm = sk::Pixmap::new(frame[2].clamp(1, MAX_SHEET) as u32, frame[3].clamp(1, MAX_SHEET) as u32).unwrap();
    if sheet.a() > 0 {
        pm.fill(sk_color(sheet));
    }
    let d = [-(frame[0] as f32), -(frame[1] as f32)];
    let mut n = 0;
    for s in shapes {
        if matches!(s, Shape::Number { .. }) {
            n += 1;
        }
        if d == [0.0, 0.0] {
            draw_shape(&mut pm, s, n);
        } else {
            let mut moved = s.clone();
            moved.translate(d);
            draw_shape(&mut pm, &moved, n);
        }
    }
    pm
}

/// A picture of one object of the sheet by itself, with nothing around it: what goes to the
/// clipboard when the object is copied. A marker keeps its own number, and a censor block,
/// which is only what it does to the sheet under it, is shown with that part of the sheet.
pub fn object_picture(shapes: &[Shape], i: usize, sheet: Color32) -> Option<RgbaImage> {
    let s = shapes.get(i)?;
    let b = s.bounds();
    // a little room for the smooth edge of a line
    let (x0, y0) = ((b[0] - 2.0).floor(), (b[1] - 2.0).floor());
    let (w, h) = ((b[2] + 2.0).ceil() - x0, (b[3] + 2.0).ceil() - y0);
    if !(w >= 1.0 && h >= 1.0 && w <= MAX_SHEET as f32 && h <= MAX_SHEET as f32) {
        return None;
    }
    let frame = [x0 as i32, y0 as i32, w as i32, h as i32];
    if matches!(s, Shape::Censor { .. } | Shape::Heal { .. }) {
        return Some(from_pixmap(annotate(&shapes[..=i], frame, sheet)));
    }
    let mut pm = sk::Pixmap::new(frame[2] as u32, frame[3] as u32)?;
    let n = shapes[..=i].iter().filter(|s| matches!(s, Shape::Number { .. })).count();
    let mut moved = s.clone();
    moved.translate([-x0, -y0]);
    draw_shape(&mut pm, &moved, n);
    Some(from_pixmap(pm))
}

/// Whether the picture `w` by `h` of the bytes `rgba` is the picture `ours`, as it comes back
/// from a clipboard: of the same size, and with the same colour wherever ours is solid. What
/// is see-through in ours is not looked at, because not every clipboard keeps it so.
pub fn same_picture(ours: &RgbaImage, w: usize, h: usize, rgba: &[u8]) -> bool {
    if ours.width() as usize != w || ours.height() as usize != h || rgba.len() != w * h * 4 {
        return false;
    }
    ours.as_raw().chunks_exact(4).zip(rgba.chunks_exact(4)).all(|(a, b)| a[3] < 255 || (0..3).all(|k| a[k].abs_diff(b[k]) <= 3))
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

/// Puts the drawn sheet `img`, whose top left pixel is the sheet's `origin`, on its background.
pub fn compose(mut img: sk::Pixmap, origin: P, s: &Settings) -> (sk::Pixmap, Layout) {
    let mut off = [-origin[0], -origin[1]];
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

/// The finished picture: the part `frame` of a sheet of the colour `sheet`, with everything
/// that lies on it, on the background chosen in `s`.
pub fn render(shapes: &[Shape], frame: Frame, sheet: Color32, s: &Settings) -> (RgbaImage, Layout) {
    let annotated = annotate(shapes, frame, sheet);
    let (pm, l) = compose(annotated, [frame[0] as f32, frame[1] as f32], s);
    (from_pixmap(pm), l)
}

// ---------------------------------------------------------------- cutting a band out

/// How the two edges left by a cut look.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CutEdge {
    /// The two parts are joined with no trace.
    Straight,
    /// Both edges are straight, with a gap between them.
    Gap,
    /// Both edges are ragged like torn paper, with a gap between them.
    Torn,
    /// Both edges are cut in even teeth that fit into each other across the gap.
    Zigzag,
    /// Both edges follow the same wave across the gap.
    Wave,
    /// Both edges are frayed into small uneven teeth.
    Frayed,
}

impl CutEdge {
    pub const ALL: [CutEdge; 6] = [CutEdge::Straight, CutEdge::Gap, CutEdge::Torn, CutEdge::Zigzag, CutEdge::Wave, CutEdge::Frayed];

    /// For a sheet of this size: how many lines are left clear between the two parts, how
    /// deep their edges are shaped, and how far below its edge the upper part throws its
    /// shadow.
    fn measures(self, frame: Frame) -> (i32, i32, i32) {
        let unit = ((frame[2].min(frame[3]) as f32 * 0.022).round() as i32).clamp(5, 24);
        match self {
            CutEdge::Straight => (0, 0, 0),
            // the band of bare sheet is three times as wide as the edges are deep, the edges
            // being eaten into by half their depth on average: wide enough for the two
            // parts to read as pulled apart, not as a line drawn across
            CutEdge::Gap => (unit * 3, 0, unit * 3 / 2),
            _ => (unit * 2, unit, unit * 3 / 2),
        }
    }

    /// How far, from 0 to `amp`, an edge is eaten into at the column `x` of the sheet: the
    /// lower edge of the upper part, or with `lower` the upper edge of the lower part.
    pub fn depth(self, x: i32, seed: i32, amp: i32, lower: bool) -> f32 {
        let a = amp as f32;
        // an even shape is the same curve on both edges: where one is eaten into most the
        // other is not at all, so the gap is as wide everywhere
        let fitted = |d: f32| if lower { a - d } else { d };
        let seed = if lower { seed + 7919 } else { seed };
        match self {
            CutEdge::Straight | CutEdge::Gap => 0.0,
            CutEdge::Torn => torn_depth(x, seed, amp),
            CutEdge::Zigzag => {
                // teeth as steep as they are deep
                let t = (x as f32 / (a * 2.0)).rem_euclid(1.0);
                fitted(a * (1.0 - (2.0 * t - 1.0).abs()))
            }
            CutEdge::Wave => {
                let t = x as f32 / (a * 8.0);
                fitted(a * (0.5 - 0.5 * (t * std::f32::consts::TAU).cos()))
            }
            CutEdge::Frayed => frayed_depth(x, seed, amp),
        }
    }
}

/// A band taken out of the sheet from `from` to `to`: of lines when `rows` (a band across
/// the sheet), otherwise of columns (a band down it).
#[derive(Clone, Copy, Debug)]
pub struct Cut {
    pub rows: bool,
    pub from: f32,
    pub to: f32,
    pub edge: CutEdge,
}

/// Takes a band out of the sheet and joins what is left. Returns the new objects and the new
/// frame, or nothing when the band is empty or would leave nothing.
///
/// Pictures the band crosses lose that part. Drawn shapes are pulled together: their points
/// beyond the band move up to it, and a shape lying wholly inside the band goes away with it.
pub fn cut_out(shapes: &[Shape], frame: Frame, cut: &Cut) -> Option<(Vec<Shape>, Frame)> {
    let ax = if cut.rows { 1 } else { 0 };
    let (start, len) = (frame[ax], frame[ax + 2]);
    let lo = (cut.from.min(cut.to).round() as i32).clamp(start, start + len);
    let hi = (cut.from.max(cut.to).round() as i32).clamp(start, start + len);
    let n = hi - lo;
    if n < 1 || len - n < 1 {
        return None;
    }
    let (gap, amp, shadow) = cut.edge.measures(frame);
    // a cut never makes the sheet longer. And a straight gap with nothing on one side of it
    // would be a bare strip at the end of the sheet: there the band is simply cut off, while
    // a shaped edge is left as the end of the sheet
    let at_end = lo == start || hi == start + len;
    let gap = if cut.edge == CutEdge::Gap && at_end { 0 } else { gap.min(n) };
    let look = EdgeLook { edge: cut.edge, amp, shadow };
    let shift = (n - gap) as f32;
    let (lo_f, hi_f) = (lo as f32, hi as f32);
    let pull = |v: f32| {
        if v <= lo_f {
            v
        } else if v >= hi_f {
            v - shift
        } else {
            lo_f + gap as f32 * (v - lo_f) / (hi_f - lo_f)
        }
    };
    let mut out = Vec::with_capacity(shapes.len());
    for s in shapes {
        let b = s.bounds();
        let (b0, b1) = (b[ax], b[ax + 2]);
        if b1 <= lo_f {
            out.push(s.clone());
        } else if b0 >= hi_f {
            let mut moved = s.clone();
            let mut d = [0.0, 0.0];
            d[ax] = -shift;
            moved.translate(d);
            out.push(moved);
        } else if matches!(s, Shape::Image { .. }) {
            out.extend(cut_picture(s, cut.rows, lo, hi, gap, look));
        } else if let Shape::Pen { pts, .. } | Shape::Highlight { pts, .. } | Shape::Heal { pts, .. } = s {
            // a stroke loses what it had inside the band and falls into the pieces left
            let mut piece: Vec<P> = Vec::new();
            let mut pieces: Vec<Vec<P>> = Vec::new();
            for p in pts {
                if p[ax] > lo_f && p[ax] < hi_f {
                    pieces.push(std::mem::take(&mut piece));
                } else {
                    let mut q = *p;
                    q[ax] = pull(p[ax]);
                    piece.push(q);
                }
            }
            pieces.push(piece);
            for piece in pieces.into_iter().filter(|p| !p.is_empty()) {
                let mut part = s.clone();
                if let Shape::Pen { pts, .. } | Shape::Highlight { pts, .. } | Shape::Heal { pts, .. } = &mut part {
                    *pts = piece;
                }
                out.push(part);
            }
        } else if !(b0 >= lo_f && b1 <= hi_f) {
            let mut pulled = s.clone();
            if s.angle() != 0.0 && !matches!(s, Shape::Text { .. }) {
                // the two points of a turned box are not the corners that show: pulled apart
                // they would bend it. It goes where its middle goes and keeps its size
                let c = middle(s.frame().0);
                let mut d = [0.0, 0.0];
                d[ax] = pull(c[ax]) - c[ax];
                pulled.translate(d);
            } else {
                pulled.map_points(&|p: P| {
                    let mut q = p;
                    q[ax] = pull(p[ax]);
                    q
                });
            }
            out.push(pulled);
        }
    }
    let mut new_frame = frame;
    new_frame[ax + 2] = len - (n - gap);
    Some((out, new_frame))
}

/// How the edges left by a cut are shaped: which shape, how deep, and how far the shadow of
/// the upper part falls.
#[derive(Clone, Copy)]
struct EdgeLook {
    edge: CutEdge,
    amp: i32,
    shadow: i32,
}

/// A picture object the band from `lo` to `hi` reaches into, without that part: drawn as it
/// lies on the sheet, cut, and made a picture again. Nothing when the band takes all of it.
fn cut_picture(s: &Shape, rows: bool, lo: i32, hi: i32, gap: i32, look: EdgeLook) -> Option<Shape> {
    let b = s.bounds();
    let (x0, y0) = (b[0].floor() as i32, b[1].floor() as i32);
    let (w, h) = ((b[2].ceil() as i32 - x0).clamp(1, MAX_SHEET), (b[3].ceil() as i32 - y0).clamp(1, MAX_SHEET));
    // what earlier cuts left on the picture goes on with it as long as it lies the way it
    // was cut, upright and at its own size: then its paper is drawn without the shadows, and
    // the cuts are where they were. Turned or resized, it is taken as it looks.
    let (mut pm, mut marks) = match s {
        Shape::Image { a, b, pic, src, angle } if *angle == 0.0 && ((b[0] - a[0]) - (src[2] - src[0])).abs() < 0.01 && ((b[1] - a[1]) - (src[3] - src[1])).abs() < 0.01 && pic.cuts.is_some() => {
            let (paper, marks) = pic.cuts.as_ref().unwrap();
            let bare = Shape::Image { a: *a, b: *b, pic: Arc::new(Picture::from_pixmap(paper.clone())), src: *src, angle: 0.0 };
            let pm = annotate(std::slice::from_ref(&bare), [x0, y0, w, h], Color32::TRANSPARENT);
            let marks = marks
                .iter()
                .filter_map(|m| {
                    // from the picture's own pixels to those of the part of it that shows
                    let (from, origin, size) = if m.rows { (a[1] - src[1], y0, h) } else { (a[0] - src[0], x0, w) };
                    let end = (m.end as f32 + from - origin as f32).round() as i32;
                    (end > 0 && end < size).then_some(CutMark { end, ..*m })
                })
                .collect();
            (pm, marks)
        }
        _ => (annotate(std::slice::from_ref(s), [x0, y0, w, h], Color32::TRANSPARENT), Vec::new()),
    };
    // from here on the band is one of lines; a band of columns is cut with the picture laid
    // on its side
    let (start, along) = if rows { (y0, x0) } else { (x0, y0) };
    if !rows {
        pm = transposed(&pm);
    }
    let len = pm.height() as i32;
    let (from, to) = ((lo - start).clamp(0, len), (hi - start).clamp(0, len));
    let (upper, lower) = (from, len - to);
    if upper == 0 && lower == 0 {
        return None;
    }
    // the part above the band keeps the gap under it even with nothing left below: there
    // its shadow falls, as at the end of the sheet
    let between = if upper > 0 { gap } else { 0 };
    let new_len = upper + between + lower;
    let mut out = sk::Pixmap::new(pm.width(), new_len as u32)?;
    {
        let row = pm.width() as usize * 4;
        let (sd, dd) = (pm.data(), out.data_mut());
        dd[..upper as usize * row].copy_from_slice(&sd[..upper as usize * row]);
        let at = (upper + between) as usize * row;
        dd[at..at + lower as usize * row].copy_from_slice(&sd[to as usize * row..]);
    }
    if look.amp > 0 {
        shape_edges(&mut out, (upper > 0).then_some(upper), (lower > 0).then_some(upper + between), look, along, lo);
    }
    if !rows {
        out = transposed(&out);
    }
    // the earlier cuts the same way: one before the band stays, one beyond it moves up with
    // its part, one inside it is gone. Those the other way are where they were
    marks.retain_mut(|m| {
        if m.rows != rows || m.end <= from {
            return true;
        }
        m.end -= (to - from) - between;
        m.end + (to - from) - between > to
    });
    // and this one. With nothing below, the shadow has the gap alone to fade out in
    let reach = if lower > 0 { look.shadow } else { look.shadow.min(between) };
    // a band that begins in the gap of an earlier cut, close under its edge, leaves that
    // edge the one above the gap: it has its mark, and a second would double its shadow
    let marked = marks.iter().any(|m| m.rows == rows && m.end <= upper && m.end > upper - look.amp - 2);
    if upper > 0 && between > 0 && reach > 0 && !marked {
        marks.push(CutMark { rows, end: upper, amp: look.amp, len: reach, grain: look.edge == CutEdge::Torn });
    }
    // the part above the band stays where it was; a picture that began inside the band now
    // begins right after the gap
    let new_start = if upper > 0 { start } else { lo + gap };
    let (a, b) = if rows {
        ([x0 as f32, new_start as f32], [(x0 + w) as f32, (new_start + new_len) as f32])
    } else {
        ([new_start as f32, y0 as f32], [(new_start + new_len) as f32, (y0 + h) as f32])
    };
    let pic = Arc::new(Picture::cut(out, marks));
    let src = [0.0, 0.0, pic.width() as f32, pic.height() as f32];
    Some(Shape::Image { a, b, pic, src, angle: 0.0 })
}

fn transposed(pm: &sk::Pixmap) -> sk::Pixmap {
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    let mut out = sk::Pixmap::new(h as u32, w as u32).unwrap();
    let (s, d) = (pm.data(), out.data_mut());
    for y in 0..h {
        for x in 0..w {
            let (i, o) = ((y * w + x) * 4, (x * h + y) * 4);
            d[o..o + 4].copy_from_slice(&s[i..i + 4]);
        }
    }
    out
}

/// A number from 0 to 1 that is always the same for the same `i` and `seed`.
fn noise(i: i32, seed: i32) -> f32 {
    let mut v = (i as u32).wrapping_mul(0x9E37_79B1) ^ (seed as u32).wrapping_mul(0x85EB_CA6B);
    v ^= v >> 15;
    v = v.wrapping_mul(0x2C1B_3C6D);
    v ^= v >> 12;
    v = v.wrapping_mul(0x297A_2D39);
    v ^= v >> 15;
    (v & 0xFFFF) as f32 / 65535.0
}

/// How far, from 0 to `amp`, a torn edge is eaten into at the column `x` of the sheet: long
/// swells with small teeth on them.
fn torn_depth(x: i32, seed: i32, amp: i32) -> f32 {
    let swell = |period: f32, seed: i32| {
        let t = x as f32 / period;
        let i = t.floor();
        let (a, b) = (noise(i as i32, seed), noise(i as i32 + 1, seed));
        a + (b - a) * (t - i)
    };
    let a = amp as f32;
    // the grain from one column to the next is a fifth of the depth on a small picture and
    // no more than a pixel and a half on a large one, where it would stand out as a comb of
    // hairs; what it gives up goes to the long swells
    let grain = (0.2 * a).min(1.5);
    (0.7 * a - grain) * swell(a * 4.0, seed) + 0.3 * a * swell(a * 1.2, seed + 1) + grain * noise(x, seed + 2)
}

/// How far, from 0 to `amp`, a frayed edge is eaten into at the column `x` of the sheet:
/// small teeth close to each other, no two of them alike.
fn frayed_depth(x: i32, seed: i32, amp: i32) -> f32 {
    let step = (amp as f32 * 0.45).max(2.5);
    let t = x as f32 / step;
    let i = t.floor() as i32;
    // tips and notches by turns, each a little off its line
    let knot = |i: i32| if i.rem_euclid(2) == 0 { 0.4 * noise(i, seed) } else { 0.55 + 0.45 * noise(i, seed) };
    let (a, b) = (knot(i), knot(i + 1));
    (a + (b - a) * (t - i as f32)) * amp as f32
}

/// Shapes the edges left by a cut: the lower edge of the part that ends at the line
/// `upper_end`, and the upper edge of the part that begins at the line `lower_start`.
/// `along` is the sheet's column of the picture's first one, so that pictures lying on each
/// other are shaped alike.
fn shape_edges(pm: &mut sk::Pixmap, upper_end: Option<i32>, lower_start: Option<i32>, look: EdgeLook, along: i32, seed: i32) {
    let EdgeLook { edge: shape, amp, .. } = look;
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let data = pm.data_mut();
    let fade = |data: &mut [u8], x: i32, y: i32, k: f32| {
        let i = ((y * w + x) * 4) as usize;
        for v in &mut data[i..i + 4] {
            *v = (*v as f32 * k).round() as u8;
        }
    };
    for x in 0..w {
        if let Some(end) = upper_end {
            let edge = end as f32 - shape.depth(along + x, seed, amp, false);
            for y in (end - amp - 1).max(0)..end {
                let cover = (edge - y as f32).clamp(0.0, 1.0);
                if cover < 1.0 {
                    fade(data, x, y, cover);
                }
            }
        }
        if let Some(start) = lower_start {
            let edge = start as f32 + shape.depth(along + x, seed, amp, true);
            for y in start..(start + amp + 1).min(h) {
                let cover = (y as f32 + 1.0 - edge).clamp(0.0, 1.0);
                if cover < 1.0 {
                    fade(data, x, y, cover);
                }
            }
        }
    }
}

/// Draws into `pm` the shadow that the part of `paper` above a cut across it throws into the
/// gap: under the pixels, where they let it show.
fn cast_shadow(pm: &mut sk::Pixmap, paper: &sk::Pixmap, mark: CutMark) {
    let Some(cast) = EdgeShadow::of(paper, mark) else { return };
    let w = pm.width() as i32;
    let data = pm.data_mut();
    for x in 0..w {
        let Some(edge) = cast.edges[x as usize] else { continue };
        for y in cast.top..cast.top + cast.rows {
            let dark = cast.at(x, y);
            // the shadow falls below the edge: what shows through the part itself is its own
            if dark <= 0.0 || y as f32 + 0.5 <= edge {
                continue;
            }
            let i = ((y * w + x) * 4 + 3) as usize;
            let a = data[i] as f32 / 255.0;
            data[i] = ((a + dark * (1.0 - a)) * 255.0).round().min(255.0) as u8;
        }
    }
}

/// The shadow the upper part of a cut throws into the gap: darkest right under the edge and
/// fading out below it. The edge is where the paper ends now, column by column: where a
/// later cut the other way took the paper away, nothing throws a shadow. Where the edge is
/// ragged from one column to the next the shadow is smoothed along it, or it would come out
/// in streaks; where the edge is cut in teeth it is not, or it would fill the notches
/// between them and hide the teeth.
struct EdgeShadow {
    w: i32,
    top: i32,
    rows: i32,
    /// Where the paper ends in each column, if there is paper above the gap in it: only
    /// there, and below that, the shadow falls. Towards the corner of the paper it grows
    /// faint, being smoothed along the edge with the columns that throw none.
    edges: Vec<Option<f32>>,
    dark: Vec<f32>,
}

impl EdgeShadow {
    fn of(paper: &sk::Pixmap, mark: CutMark) -> Option<EdgeShadow> {
        let (w, h) = (paper.width() as i32, paper.height() as i32);
        let CutMark { end, amp, len, grain, .. } = mark;
        // the edge is looked for as deep as it was shaped, and a line either way more: a
        // picture moved by a part of a pixel is drawn anew between its lines
        let (top, last) = ((end - amp - 2).max(0), (end + 1).min(h));
        let rows = (end + len + 2).min(h) - top;
        if len < 1 || rows < 1 || top >= last {
            return None;
        }
        let alpha = |x: i32, y: i32| paper.data()[((y * w + x) * 4 + 3) as usize];
        let ends: Vec<Option<i32>> = (0..w).map(|x| (top..last).rev().find(|y| alpha(x, *y) > 0)).collect();
        let edges: Vec<Option<f32>> = (0..w).map(|x| ends[x as usize].map(|y| y as f32 + alpha(x, y) as f32 / 255.0)).collect();
        // the tip of a tooth of an edge the other way, or a column the paper only touches,
        // throws as much less of a shadow as there is less paper right above the gap: all
        // of it only where the paper is half as thick as the shadow is long
        let need = (len as f32 / 2.0).max(1.0);
        let thick: Vec<f32> = (0..w)
            .map(|x| {
                let Some(end) = ends[x as usize] else { return 0.0 };
                let mut paper = 0.0;
                for y in (0..=end).rev() {
                    let a = alpha(x, y);
                    if a == 0 || paper >= need {
                        break;
                    }
                    paper += a as f32 / 255.0;
                }
                (paper / need).min(1.0)
            })
            .collect();
        // how far the smoothing along the edge reaches in one pass, and how many passes:
        // a torn edge is ragged column by column, the others only need their corners eased
        let (reach, passes) = if grain { (((len as f32 * 0.2).round() as i32).max(1), 3) } else { (1, 1) };
        let (wu, ru) = (w as usize, rows as usize);
        let mut dark = vec![0.0f32; wu * ru];
        for x in 0..w {
            let Some(at) = edges[x as usize] else { continue };
            for y in 0..rows {
                // from 1 at the edge, and under the part itself, to 0: quickly at first and
                // with a long faint end
                let t = (1.0 - ((top + y) as f32 + 0.5 - at) / len as f32).clamp(0.0, 1.0);
                dark[y as usize * wu + x as usize] = t * t * thick[x as usize];
            }
        }
        let mut line = vec![0.0f32; wu.max(ru)];
        // three passes of a box are close to a round blur; the ends go on as they are
        let k = 1.0 / (reach * 2 + 1) as f32;
        for _ in 0..passes {
            for y in 0..ru {
                let row = &mut dark[y * wu..(y + 1) * wu];
                line[..wu].copy_from_slice(row);
                let mut sum: f32 = (-reach..=reach).map(|d| line[d.clamp(0, w - 1) as usize]).sum();
                for x in 0..w {
                    row[x as usize] = sum * k;
                    sum += line[(x + reach + 1).min(w - 1) as usize] - line[(x - reach).max(0) as usize];
                }
            }
        }
        // and a little down the columns, so that it does not begin as a hard line
        for x in 0..wu {
            for y in 0..ru {
                line[y] = dark[y * wu + x];
            }
            for y in 0..ru {
                dark[y * wu + x] = (line[y.saturating_sub(1)] + line[y] + line[(y + 1).min(ru - 1)]) / 3.0;
            }
        }
        Some(EdgeShadow { w, top, rows, edges, dark })
    }

    /// How dark the shadow is at the column `x` and the line `y` of the picture.
    fn at(&self, x: i32, y: i32) -> f32 {
        let row = y - self.top;
        if row < 0 || row >= self.rows || x < 0 || x >= self.w {
            return 0.0;
        }
        0.38 * self.dark[(row * self.w + x) as usize]
    }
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
    fn trimming_finds_what_lies_on_the_bare_sheet() {
        let red = Color32::from_rgb(0xe0, 0x1b, 0x24);
        let shapes = vec![Shape::Rect { a: [30.0, 20.0], b: [70.0, 50.0], color: red, width: 4.0, fill: red, angle: 0.0 }];
        for sheet in [Color32::WHITE, Color32::TRANSPARENT, Color32::from_rgb(0x35, 0x84, 0xe4)] {
            let pm = annotate(&shapes, [0, 0, 120, 90], sheet);
            let [l, t, r, b] = content_bounds(&pm, sheet).unwrap();
            assert!((28..=30).contains(&l) && (18..=20).contains(&t), "{sheet:?}: {l} {t}");
            assert!((70..=72).contains(&r) && (50..=52).contains(&b), "{sheet:?}: {r} {b}");
        }
        assert!(content_bounds(&annotate(&[], [0, 0, 50, 50], Color32::WHITE), Color32::WHITE).is_none());
    }

    #[test]
    fn a_copied_object_is_pictured_by_itself() {
        let red = Color32::from_rgb(0xe0, 0x1b, 0x24);
        let marker = |x: f32| Shape::Number { pos: [x, 40.0], radius: 14.0, color: Color32::BLACK, fill: Color32::WHITE, border: Color32::TRANSPARENT };
        let shapes = vec![
            Shape::Rect { a: [0.0, 0.0], b: [200.0, 200.0], color: red, width: 4.0, fill: red, angle: 0.0 },
            marker(40.0),
            Shape::Arrow { a: [100.0, 300.0], b: [220.0, 340.0], color: red, width: 6.0, bend: vec![] },
            marker(120.0),
            Shape::Censor { a: [20.0, 20.0], b: [80.0, 80.0], block: 8.0, angle: 0.0 },
        ];
        // an arrow: only the room it takes, clear at the corners and red along the line
        let arrow = object_picture(&shapes, 2, Color32::WHITE).unwrap();
        let b = shapes[2].bounds();
        assert_eq!((arrow.width() as f32, arrow.height() as f32), ((b[2] + 2.0).ceil() - (b[0] - 2.0).floor(), (b[3] + 2.0).ceil() - (b[1] - 2.0).floor()));
        assert_eq!(arrow.get_pixel(0, 0).0[3], 0, "nothing of the sheet or of the other objects comes with it");
        let mid = arrow.get_pixel(arrow.width() / 2, arrow.height() / 2).0;
        assert!(mid[3] == 255 && mid[0] > 200 && mid[1] < 60, "the line runs through the middle: {mid:?}");
        // a marker keeps its number: the second one is not pictured as the first
        let (first, second) = (object_picture(&shapes, 1, Color32::WHITE).unwrap(), object_picture(&shapes, 3, Color32::WHITE).unwrap());
        assert_eq!(first.dimensions(), second.dimensions());
        assert_ne!(first.as_raw(), second.as_raw());
        // a censor block is what it does to the sheet under it
        let block = object_picture(&shapes, 4, Color32::WHITE).unwrap();
        assert_eq!(block.get_pixel(block.width() / 2, block.height() / 2).0[3], 255);
        assert!(object_picture(&shapes, 9, Color32::WHITE).is_none());
    }

    #[test]
    fn a_picture_back_from_the_clipboard_is_known_by_its_solid_parts() {
        let shapes = vec![Shape::Arrow { a: [10.0, 10.0], b: [120.0, 60.0], color: Color32::from_rgb(0xe0, 0x1b, 0x24), width: 6.0, bend: vec![] }];
        let ours = object_picture(&shapes, 0, Color32::WHITE).unwrap();
        let (w, h) = (ours.width() as usize, ours.height() as usize);
        assert!(same_picture(&ours, w, h, ours.as_raw()));
        // a clipboard that fills what was see-through, or rounds a colour, still gives it back
        let mut filled = ours.clone();
        for p in filled.pixels_mut() {
            if p.0[3] < 255 {
                p.0 = [0, 0, 0, 255];
            } else {
                p.0[0] -= 2;
            }
        }
        assert!(same_picture(&ours, w, h, filled.as_raw()));
        // another picture of the same size is not it, nor one of another size
        let other = RgbaImage::from_pixel(w as u32, h as u32, image::Rgba([40, 90, 200, 255]));
        assert!(!same_picture(&ours, w, h, other.as_raw()));
        assert!(!same_picture(&ours, w + 1, h, ours.as_raw()));
        assert!(!same_picture(&ours, w, h, &ours.as_raw()[4..]));
    }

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
        let size = [0.0, 0.0, 400.0, 300.0];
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

    const SQUARE: CropKeys = CropKeys { square: true, centred: false };
    const CENTRED: CropKeys = CropKeys { square: false, centred: true };
    const BOTH: CropKeys = CropKeys { square: true, centred: true };

    /// As wide as it is high once its sides are rounded, the way a crop is applied.
    fn is_square(r: [f32; 4]) -> bool {
        r[2].round() - r[0].round() == r[3].round() - r[1].round()
    }

    fn is_inside(r: [f32; 4], within: [f32; 4]) -> bool {
        r[0] >= within[0] && r[1] >= within[1] && r[2] <= within[2] && r[3] <= within[3] && r[0] <= r[2] && r[1] <= r[3]
    }

    #[test]
    fn with_no_key_held_the_frame_is_pulled_as_before() {
        let size = [0.0, 0.0, 400.0, 300.0];
        let r = [10.0, 10.0, 110.0, 60.0];
        for handle in 0..9 {
            for d in [[-50.0, -50.0], [1000.0, 1000.0], [30.0, -7.5], [-500.0, 77.0]] {
                assert_eq!(pull_crop(r, handle, d, size, 4.0, CropKeys::default(), 1.0), drag_crop(r, handle, d, size, 4.0));
            }
        }
        // moved as a whole it is the same with any key
        for keys in [SQUARE, CENTRED, BOTH] {
            assert_eq!(pull_crop(r, 8, [30.0, 40.0], size, 4.0, keys, 1.0), [40.0, 50.0, 140.0, 100.0]);
        }
        // and drawn anew it lies between where the drag began and where it is, inside the sheet
        assert_eq!(draw_crop([50.0, 60.0], [20.0, 100.0], size, CropKeys::default(), 1.0), [20.0, 60.0, 50.0, 100.0]);
        assert_eq!(draw_crop([-50.0, 60.0], [900.0, 10.0], size, CropKeys::default(), 1.0), [0.0, 10.0, 400.0, 60.0]);
    }

    #[test]
    fn with_shift_the_frame_is_a_square() {
        let size = [0.0, 0.0, 400.0, 300.0];
        let r = [100.0, 100.0, 200.0, 150.0];
        // a corner: the opposite one stays, and the square is as large as fits between it
        // and the hand, so the shorter of the two ways counts
        assert_eq!(pull_crop(r, 3, [20.0, 10.0], size, 4.0, SQUARE, 1.0), [100.0, 100.0, 160.0, 160.0]);
        assert_eq!(pull_crop(r, 3, [-70.0, 30.0], size, 4.0, SQUARE, 1.0), [100.0, 100.0, 130.0, 130.0]);
        assert_eq!(pull_crop(r, 0, [-20.0, 0.0], size, 4.0, SQUARE, 1.0), [150.0, 100.0, 200.0, 150.0]);
        assert_eq!(pull_crop(r, 1, [0.0, -30.0], size, 4.0, SQUARE, 1.0), [100.0, 70.0, 180.0, 150.0]);
        assert_eq!(pull_crop(r, 2, [40.0, 10.0], size, 4.0, SQUARE, 1.0), [140.0, 100.0, 200.0, 160.0]);
        // the whole sheet as the frame, its corner hardly touched: the largest square in it
        assert_eq!(pull_crop(size, 3, [-10.0, -6.0], size, 4.0, SQUARE, 1.0), [0.0, 0.0, 294.0, 294.0]);
        // pulled past the sheet it stops whole: at the lower end first here, and stays a square
        assert_eq!(pull_crop(r, 3, [1000.0, 1000.0], size, 4.0, SQUARE, 1.0), [100.0, 100.0, 300.0, 300.0]);
        assert_eq!(pull_crop(r, 0, [-1000.0, -1000.0], size, 4.0, SQUARE, 1.0), [50.0, 0.0, 200.0, 150.0]);
        // pulled through the opposite corner it is as small as a frame may be
        assert_eq!(pull_crop(r, 3, [-1000.0, -1000.0], size, 4.0, SQUARE, 1.0), [100.0, 100.0, 104.0, 104.0]);
        // a side: the frame is as high as it is made wide, growing up and down alike
        assert_eq!(pull_crop(r, 5, [20.0, 500.0], size, 4.0, SQUARE, 1.0), [100.0, 65.0, 220.0, 185.0]);
        assert_eq!(pull_crop(r, 7, [-40.0, 0.0], size, 4.0, SQUARE, 1.0), [60.0, 55.0, 200.0, 195.0]);
        assert_eq!(pull_crop(r, 6, [500.0, 30.0], size, 4.0, SQUARE, 1.0), [110.0, 100.0, 190.0, 180.0]);
        assert_eq!(pull_crop(r, 4, [0.0, -50.0], size, 4.0, SQUARE, 1.0), [100.0, 50.0, 200.0, 150.0]);
        // and stops where the sheet ends above or below its middle
        assert_eq!(pull_crop([100.0, 20.0, 200.0, 60.0], 5, [200.0, 0.0], size, 4.0, SQUARE, 1.0), [100.0, 0.0, 180.0, 80.0]);
    }

    #[test]
    fn with_alt_the_frame_keeps_its_middle() {
        let size = [0.0, 0.0, 400.0, 300.0];
        let r = [100.0, 100.0, 200.0, 150.0];
        // what one side does, the opposite one does the other way
        assert_eq!(pull_crop(r, 3, [20.0, 10.0], size, 4.0, CENTRED, 1.0), [80.0, 90.0, 220.0, 160.0]);
        assert_eq!(pull_crop(r, 0, [10.0, -30.0], size, 4.0, CENTRED, 1.0), [110.0, 70.0, 190.0, 180.0]);
        // a side changes the frame along its own direction alone
        assert_eq!(pull_crop(r, 5, [30.0, 99.0], size, 4.0, CENTRED, 1.0), [70.0, 100.0, 230.0, 150.0]);
        assert_eq!(pull_crop(r, 4, [99.0, 10.0], size, 4.0, CENTRED, 1.0), [100.0, 110.0, 200.0, 140.0]);
        // one side at the end of the sheet stops the other too: the middle does not move
        assert_eq!(pull_crop(r, 7, [-1000.0, 0.0], size, 4.0, CENTRED, 1.0), [0.0, 100.0, 300.0, 150.0]);
        assert_eq!(pull_crop(r, 3, [1000.0, 1000.0], size, 4.0, CENTRED, 1.0), [0.0, 0.0, 300.0, 250.0]);
        // and it gets no smaller than a frame may be
        assert_eq!(pull_crop(r, 3, [-1000.0, -1000.0], size, 4.0, CENTRED, 1.0), [148.0, 123.0, 152.0, 127.0]);
        // with Shift as well: a square about the middle
        assert_eq!(pull_crop(r, 3, [10.0, 0.0], size, 4.0, BOTH, 1.0), [125.0, 100.0, 175.0, 150.0]);
        assert_eq!(pull_crop(r, 3, [10.0, 40.0], size, 4.0, BOTH, 1.0), [90.0, 65.0, 210.0, 185.0]);
        assert_eq!(pull_crop(r, 6, [0.0, 25.0], size, 4.0, BOTH, 1.0), [100.0, 75.0, 200.0, 175.0]);
        assert_eq!(pull_crop(r, 3, [1000.0, 1000.0], size, 4.0, BOTH, 1.0), [25.0, 0.0, 275.0, 250.0]);
    }

    #[test]
    fn a_frame_drawn_anew_follows_the_keys_too() {
        let size = [0.0, 0.0, 400.0, 300.0];
        // a square from where the drag began, whichever way it goes
        assert_eq!(draw_crop([100.0, 100.0], [160.0, 130.0], size, SQUARE, 1.0), [100.0, 100.0, 130.0, 130.0]);
        assert_eq!(draw_crop([100.0, 100.0], [70.0, 150.0], size, SQUARE, 1.0), [70.0, 100.0, 100.0, 130.0]);
        assert_eq!(draw_crop([100.0, 100.0], [130.0, 20.0], size, SQUARE, 1.0), [100.0, 70.0, 130.0, 100.0]);
        assert_eq!(draw_crop([100.0, 100.0], [60.0, 90.0], size, SQUARE, 1.0), [90.0, 90.0, 100.0, 100.0]);
        // stopped by the sheet
        assert_eq!(draw_crop([100.0, 100.0], [-500.0, -500.0], size, SQUARE, 1.0), [0.0, 0.0, 100.0, 100.0]);
        // about where the drag began
        assert_eq!(draw_crop([100.0, 100.0], [160.0, 130.0], size, CENTRED, 1.0), [40.0, 70.0, 160.0, 130.0]);
        assert_eq!(draw_crop([100.0, 100.0], [70.0, 150.0], size, CENTRED, 1.0), [70.0, 50.0, 130.0, 150.0]);
        assert_eq!(draw_crop([100.0, 100.0], [900.0, 110.0], size, CENTRED, 1.0), [0.0, 90.0, 200.0, 110.0]);
        // and a square about it
        assert_eq!(draw_crop([100.0, 100.0], [160.0, 130.0], size, BOTH, 1.0), [70.0, 70.0, 130.0, 130.0]);
        assert_eq!(draw_crop([100.0, 100.0], [900.0, 900.0], size, BOTH, 1.0), [0.0, 0.0, 200.0, 200.0]);
    }

    #[test]
    fn a_square_frame_is_square_in_whole_pixels_and_stays_inside() {
        // frames and drags that fall between the pixels, on a sheet with room past its ends
        let within = [-100.0, -60.0, 500.0, 400.0];
        let frames = [[10.4, 20.6, 110.9, 81.3], [-99.5, -59.5, 12.25, 30.75], [399.5, 310.2, 499.6, 399.7], [0.0, 0.0, 400.0, 300.0]];
        let drags = [[0.0, 0.0], [13.3, -7.7], [-41.5, 66.6], [250.25, 250.75], [-1000.0, 3.5], [0.5, 1000.0], [-0.5, -0.5]];
        for r in frames {
            for d in drags {
                for keys in [SQUARE, BOTH] {
                    for handle in 0..8 {
                        let o = pull_crop(r, handle, d, within, 4.0, keys, 1.0);
                        assert!(is_square(o) && is_inside(o, within), "{r:?} by {handle} {d:?} {keys:?}: {o:?}");
                        assert!(o[2] - o[0] >= 4.0, "{r:?} by {handle} {d:?} {keys:?}: {o:?}");
                    }
                    let o = draw_crop([r[0], r[1]], [r[0] + d[0], r[1] + d[1]], within, keys, 1.0);
                    assert!(is_square(o) && is_inside(o, within), "drawn from {r:?} by {d:?} {keys:?}: {o:?}");
                }
                for handle in 0..8 {
                    let o = pull_crop(r, handle, d, within, 4.0, CENTRED, 1.0);
                    assert!(is_inside(o, within), "{r:?} by {handle} {d:?}: {o:?}");
                    // the middle is where it was
                    let moved = ((o[0] + o[2]) - (r[0] + r[2])).abs().max(((o[1] + o[3]) - (r[1] + r[3])).abs());
                    assert!(moved < 0.001, "{r:?} by {handle} {d:?}: {o:?}");
                }
            }
        }
    }

    #[test]
    fn a_frame_pulled_with_a_key_leaves_the_sheet_only_with_the_hand() {
        // a sheet of 400 by 300 shown with room of 80 around it
        let (world, sheet) = ([-80.0, -80.0, 480.0, 380.0], [0.0, 0.0, 400.0, 300.0]);
        // the hand on the sheet: the frame has the sheet and no more
        assert_eq!(crop_room(world, sheet, sheet, [390.0, 150.0]), sheet);
        // the side of the whole sheet hardly touched for a square: it is the largest one on
        // the sheet, not one that hangs over it above and below
        let room = crop_room(world, sheet, sheet, [390.0, 150.0]);
        assert_eq!(pull_crop(sheet, 5, [-10.0, 0.0], room, 4.0, SQUARE, 1.0), [0.0, 0.0, 300.0, 300.0]);
        // about its middle the far side stops at the end of the sheet too
        let r = [200.0, 100.0, 380.0, 200.0];
        let room = crop_room(world, sheet, r, [20.0, 150.0]);
        assert_eq!(pull_crop(r, 7, [-180.0, 0.0], room, 4.0, CENTRED, 1.0), [180.0, 100.0, 400.0, 200.0]);
        // the hand past the sheet by 30: so far the frame may go past it, on every side
        assert_eq!(crop_room(world, sheet, sheet, [430.0, 150.0]), [-30.0, -30.0, 430.0, 330.0]);
        let room = crop_room(world, sheet, sheet, [430.0, 330.0]);
        assert_eq!(pull_crop(sheet, 3, [30.0, 30.0], room, 4.0, SQUARE, 1.0), [0.0, 0.0, 330.0, 330.0]);
        assert_eq!(pull_crop(sheet, 3, [30.0, 30.0], room, 4.0, CENTRED, 1.0), [-30.0, -30.0, 430.0, 330.0]);
        // never past the room there is
        assert_eq!(crop_room(world, sheet, sheet, [900.0, 150.0]), world);
        // and a frame that lay past the sheet may stay there
        assert_eq!(crop_room(world, sheet, [-50.0, 20.0, 300.0, 340.0], [200.0, 150.0]), [-50.0, 0.0, 400.0, 340.0]);
    }

    #[test]
    fn a_square_on_a_stretched_picture_is_square_as_it_is_shown() {
        // a picture shown twice as wide as its pixels are: a square on the screen takes half
        // as many of them across as down, so it is half as wide as it is high in them
        let within = [0.0, 0.0, 400.0, 300.0];
        let o = pull_crop([100.0, 100.0, 200.0, 150.0], 3, [0.0, 50.0], within, 4.0, SQUARE, 0.5);
        assert_eq!(o, [100.0, 100.0, 150.0, 200.0]);
        // by its side: as high as its width asks for, twice as many pixels
        let o = pull_crop([100.0, 100.0, 200.0, 150.0], 5, [-40.0, 0.0], within, 4.0, SQUARE, 0.5);
        assert_eq!(o, [100.0, 65.0, 160.0, 185.0]);
        let o = draw_crop([100.0, 100.0], [900.0, 900.0], within, SQUARE, 0.5);
        assert_eq!(o, [100.0, 100.0, 200.0, 300.0]);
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
        let sheet = [0, 0, 400, 300];
        let pic = picture(200, 100, |x, _| if x < 100 { RED } else { BLUE });
        let whole = Shape::Image { a: [50.0, 50.0], b: [250.0, 150.0], pic: pic.clone(), src: [0.0, 0.0, 200.0, 100.0], angle: 0.0 };
        let pm = annotate(&[whole], sheet, Color32::WHITE);
        assert_eq!(rgb(&pm, 60, 100), [255, 0, 0]);
        assert_eq!(rgb(&pm, 240, 100), [0, 0, 255]);
        assert_eq!(rgb(&pm, 20, 20), [255, 255, 255]);
        assert_eq!(rgb(&pm, 260, 100), [255, 255, 255]);
        // only its right half, enlarged to the same place
        let half = Shape::Image { a: [50.0, 50.0], b: [250.0, 150.0], pic: pic.clone(), src: [100.0, 0.0, 200.0, 100.0], angle: 0.0 };
        let pm = annotate(&[half], sheet, Color32::WHITE);
        assert_eq!(rgb(&pm, 60, 100), [0, 0, 255]);
        // partly outside the screenshot: what is inside is drawn, nothing breaks
        let outside = Shape::Image { a: [-100.0, -40.0], b: [100.0, 60.0], pic, src: [0.0, 0.0, 200.0, 100.0], angle: 0.0 };
        let pm = annotate(&[outside], sheet, Color32::WHITE);
        assert_eq!(rgb(&pm, 90, 10), [0, 0, 255]);
    }

    #[test]
    fn a_strongly_shrunk_picture_is_averaged_not_picked_apart() {
        // one-pixel black and white stripes: drawn sixteen times smaller they must come out
        // grey, where taking single pixels would give black or white
        let pic = picture(1024, 512, |x, _| if x % 2 == 0 { [0, 0, 0, 255] } else { [255, 255, 255, 255] });
        let pm = annotate(&[Shape::Image { a: [20.0, 20.0], b: [84.0, 52.0], pic, src: [0.0, 0.0, 1024.0, 512.0], angle: 0.0 }], [0, 0, 200, 100], Color32::RED);
        for x in 24..80 {
            let [r, g, b] = rgb(&pm, x, 36);
            assert!((110..=145).contains(&r) && r == g && g == b, "pixel {x}: {r} {g} {b}");
        }
    }

    #[test]
    fn a_huge_picture_is_scaled_down_when_taken_in() {
        let pic = Picture::new(RgbaImage::from_pixel(10000, 10, Rgba(RED)));
        assert_eq!((pic.width(), pic.height()), (Picture::MAX_SIDE, 8));
        let (small, k) = pic.within(1024);
        assert_eq!((small.width(), k), (1024, 0.125));
    }

    #[test]
    fn a_whole_picture_is_never_scaled_down() {
        let pic = Picture::whole(&RgbaImage::from_pixel(5000, 10, Rgba(RED)));
        assert_eq!((pic.width(), pic.height()), (5000, 10));
        assert!(pic.opaque());
        assert!(!Picture::whole(&RgbaImage::from_pixel(4, 4, Rgba([255, 0, 0, 128]))).opaque());
    }

    /// A sheet that is one picture at its real size, as when a screenshot is opened.
    fn opened(img: &RgbaImage) -> (Vec<Shape>, Frame) {
        let (w, h) = (img.width(), img.height());
        let pic = Arc::new(Picture::whole(img));
        (vec![Shape::Image { a: [0.0, 0.0], b: [w as f32, h as f32], pic, src: [0.0, 0.0, w as f32, h as f32], angle: 0.0 }], [0, 0, w as i32, h as i32])
    }

    fn noisy(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, y| Rgba([(x * 7 + y * 3) as u8, (x ^ y) as u8, (x * y) as u8, 255]))
    }

    #[test]
    fn an_opened_picture_comes_out_exactly_as_it_went_in() {
        let img = noisy(97, 61);
        let (shapes, frame) = opened(&img);
        let s = Settings::default();
        assert_eq!(render(&shapes, frame, Color32::WHITE, &s).0, img);
        // and a part of it is that part, pixel for pixel
        let part = render(&shapes, [10, 20, 30, 25], Color32::WHITE, &s).0;
        assert_eq!(part, image::imageops::crop_imm(&img, 10, 20, 30, 25).to_image());
    }

    #[test]
    fn a_picture_with_see_through_parts_keeps_them_on_a_clear_sheet() {
        let img = RgbaImage::from_fn(8, 8, |x, _| if x < 4 { Rgba([0, 0, 0, 0]) } else { Rgba([10, 200, 30, 255]) });
        let (shapes, frame) = opened(&img);
        assert_eq!(render(&shapes, frame, Color32::TRANSPARENT, &Settings::default()).0, img);
        // on a white sheet the clear part shows the sheet
        let on_white = render(&shapes, frame, Color32::WHITE, &Settings::default()).0;
        assert_eq!(on_white.get_pixel(0, 0).0, [255, 255, 255, 255]);
        assert_eq!(on_white.get_pixel(5, 0).0, [10, 200, 30, 255]);
    }

    #[test]
    fn a_frame_past_the_picture_makes_the_sheet_larger() {
        let img = RgbaImage::from_pixel(20, 10, Rgba(RED));
        let (shapes, _) = opened(&img);
        // ten pixels more on the left and above, five on the right and below
        let (out, layout) = render(&shapes, [-10, -10, 35, 25], Color32::WHITE, &Settings::default());
        assert_eq!((out.width(), out.height()), (35, 25));
        assert_eq!(layout.off, [10.0, 10.0]);
        assert_eq!(out.get_pixel(0, 0).0, [255, 255, 255, 255]);
        assert_eq!(out.get_pixel(10, 10).0, RED);
        assert_eq!(out.get_pixel(29, 19).0, RED);
        assert_eq!(out.get_pixel(30, 19).0, [255, 255, 255, 255]);
        assert_eq!(out.get_pixel(34, 24).0, [255, 255, 255, 255]);
        // a clear sheet leaves the added part clear
        let (out, _) = render(&shapes, [-10, -10, 35, 25], Color32::TRANSPARENT, &Settings::default());
        assert_eq!(out.get_pixel(0, 0).0[3], 0);
        assert_eq!(out.get_pixel(10, 10).0, RED);
    }

    #[test]
    fn a_picture_moved_by_part_of_a_pixel_is_not_blurred() {
        let img = noisy(40, 30);
        let pic = Arc::new(Picture::whole(&img));
        let moved = Shape::Image { a: [3.4, 2.6], b: [43.4, 32.6], pic, src: [0.0, 0.0, 40.0, 30.0], angle: 0.0 };
        let out = render(&[moved], [0, 0, 50, 40], Color32::WHITE, &Settings::default()).0;
        // it lands on the nearest whole pixel, every pixel as it was
        assert_eq!(image::imageops::crop_imm(&out, 3, 3, 40, 30).to_image(), img);
    }

    #[test]
    fn a_side_of_the_frame_is_caught_anywhere_along_it() {
        let r = [100.0, 100.0, 400.0, 300.0];
        assert_eq!(frame_hit(r, [103.0, 98.0], 8.0), Some(0));
        assert_eq!(frame_hit(r, [398.0, 303.0], 8.0), Some(3));
        // far from the middle of a side, and from either corner
        assert_eq!(frame_hit(r, [150.0, 104.0], 8.0), Some(4));
        assert_eq!(frame_hit(r, [405.0, 270.0], 8.0), Some(5));
        assert_eq!(frame_hit(r, [330.0, 296.0], 8.0), Some(6));
        assert_eq!(frame_hit(r, [94.0, 140.0], 8.0), Some(7));
        // inside and well outside nothing is caught
        assert_eq!(frame_hit(r, [250.0, 200.0], 8.0), None);
        assert_eq!(frame_hit(r, [250.0, 80.0], 8.0), None);
        assert_eq!(frame_hit(r, [500.0, 100.0], 8.0), None);
    }

    #[test]
    fn the_crop_frame_may_leave_the_picture_but_not_its_limits() {
        // a picture 400 × 300 with room of a hundred pixels around it
        let within = [-100.0, -100.0, 500.0, 400.0];
        let r = [0.0, 0.0, 400.0, 300.0];
        assert_eq!(drag_crop(r, 7, [-60.0, 0.0], within, 4.0), [-60.0, 0.0, 400.0, 300.0]);
        assert_eq!(drag_crop(r, 3, [70.0, 1000.0], within, 4.0), [0.0, 0.0, 470.0, 400.0]);
        assert_eq!(drag_crop(r, 8, [-1000.0, 50.0], within, 4.0), [-100.0, 50.0, 300.0, 350.0]);
    }

    #[test]
    fn a_picture_turns_with_the_sheet() {
        // 4 × 2: red on the left half, blue on the right; on a sheet 10 × 6 at (2, 1)
        let pic = picture(4, 2, |x, _| if x < 2 { RED } else { BLUE });
        let mut shapes = vec![Shape::Image { a: [2.0, 1.0], b: [6.0, 3.0], pic, src: [0.0, 0.0, 4.0, 2.0], angle: 0.0 }];
        let before = annotate(&shapes, [0, 0, 10, 6], Color32::WHITE);
        turn_shapes(&mut shapes, true, 10.0, 6.0);
        // clockwise: the sheet is now 6 × 10, and what was at (x, y) is at (6 − y, x)
        assert_eq!(shapes[0].bounds(), [3.0, 2.0, 5.0, 6.0]);
        let after = annotate(&shapes, [0, 0, 6, 10], Color32::WHITE);
        for y in 0..6u32 {
            for x in 0..10u32 {
                assert_eq!(rgb(&before, x, y), rgb(&after, 5 - y, x), "pixel {x}, {y}");
            }
        }
        // and back again
        turn_shapes(&mut shapes, false, 6.0, 10.0);
        assert_eq!(shapes[0].bounds(), [2.0, 1.0, 6.0, 3.0]);
        let back = annotate(&shapes, [0, 0, 10, 6], Color32::WHITE);
        assert_eq!(before.data(), back.data());
    }

    #[test]
    fn a_cropped_picture_shows_the_same_part_after_a_turn() {
        let pic = picture(8, 4, |x, y| [(x * 30) as u8, (y * 60) as u8, 0, 255]);
        let mut shapes = vec![Shape::Image { a: [1.0, 1.0], b: [4.0, 3.0], pic, src: [2.0, 1.0, 5.0, 3.0], angle: 0.0 }];
        let before = annotate(&shapes, [0, 0, 6, 5], Color32::WHITE);
        turn_shapes(&mut shapes, false, 6.0, 5.0);
        // counter-clockwise: what was at (x, y) is at (y, 6 − x)
        let after = annotate(&shapes, [0, 0, 5, 6], Color32::WHITE);
        for y in 0..5u32 {
            for x in 0..6u32 {
                assert_eq!(rgb(&before, x, y), rgb(&after, y, 5 - x), "pixel {x}, {y}");
            }
        }
    }

    #[test]
    fn a_band_of_lines_is_taken_out_and_the_rest_joined() {
        // every line of the picture has its own colour
        let img = RgbaImage::from_fn(30, 100, |_, y| Rgba([y as u8, 0, 0, 255]));
        let (shapes, frame) = opened(&img);
        let cut = Cut { rows: true, from: 60.0, to: 40.0, edge: CutEdge::Straight };
        let (shapes, frame) = cut_out(&shapes, frame, &cut).unwrap();
        assert_eq!(frame, [0, 0, 30, 80]);
        let out = render(&shapes, frame, Color32::WHITE, &Settings::default()).0;
        assert_eq!((out.width(), out.height()), (30, 80));
        for y in 0..80u32 {
            let was = if y < 40 { y } else { y + 20 };
            assert_eq!(out.get_pixel(7, y).0, [was as u8, 0, 0, 255], "line {y}");
        }
    }

    #[test]
    fn a_band_of_columns_is_taken_out_too() {
        let img = RgbaImage::from_fn(100, 20, |x, _| Rgba([x as u8, 0, 0, 255]));
        let (shapes, frame) = opened(&img);
        let cut = Cut { rows: false, from: 10.0, to: 35.0, edge: CutEdge::Straight };
        let (shapes, frame) = cut_out(&shapes, frame, &cut).unwrap();
        assert_eq!(frame, [0, 0, 75, 20]);
        let out = render(&shapes, frame, Color32::WHITE, &Settings::default()).0;
        for x in 0..75u32 {
            let was = if x < 10 { x } else { x + 25 };
            assert_eq!(out.get_pixel(x, 11).0, [was as u8, 0, 0, 255], "column {x}");
        }
    }

    #[test]
    fn what_lies_beyond_a_cut_moves_up_to_it_and_what_lies_inside_goes() {
        let img = RgbaImage::from_pixel(200, 200, Rgba(RED));
        let (mut shapes, frame) = opened(&img);
        let line = |y: f32| Shape::Line { a: [10.0, y], b: [50.0, y], color: Color32::BLACK, width: 2.0 };
        shapes.push(line(20.0)); // above the band
        shapes.push(line(100.0)); // inside it
        shapes.push(line(180.0)); // below it
        // a rectangle that begins above the band and ends below it
        shapes.push(Shape::Rect { a: [60.0, 50.0], b: [120.0, 170.0], color: Color32::BLACK, width: 2.0, fill: Color32::TRANSPARENT, angle: 0.0 });
        let n = Shape::Number { pos: [150.0, 190.0], radius: 6.0, color: Color32::BLACK, fill: Color32::WHITE, border: Color32::BLACK };
        shapes.push(n);
        let cut = Cut { rows: true, from: 80.0, to: 140.0, edge: CutEdge::Straight };
        let (out, frame) = cut_out(&shapes, frame, &cut).unwrap();
        assert_eq!(frame, [0, 0, 200, 140]);
        // the picture, two lines, the rectangle and the marker are left, in the same order
        assert_eq!(out.len(), 5);
        assert!(matches!(&out[0], Shape::Image { b, .. } if *b == [200.0, 140.0]));
        assert!(matches!(&out[1], Shape::Line { a, .. } if a[1] == 20.0));
        assert!(matches!(&out[2], Shape::Line { a, .. } if a[1] == 120.0));
        assert!(matches!(&out[3], Shape::Rect { a, b, .. } if a[1] == 50.0 && b[1] == 110.0));
        assert!(matches!(&out[4], Shape::Number { pos, .. } if pos[1] == 130.0));
    }

    #[test]
    fn a_stroke_across_a_cut_falls_into_the_pieces_left() {
        let img = RgbaImage::from_pixel(200, 200, Rgba(RED));
        let (mut shapes, frame) = opened(&img);
        // down the sheet, slanting: twenty points from (10, 5) to (105, 195)
        let pts: Vec<P> = (0..20).map(|i| [10.0 + i as f32 * 5.0, 5.0 + i as f32 * 10.0]).collect();
        shapes.push(Shape::Pen { pts, color: Color32::BLACK, width: 2.0 });
        let cut = Cut { rows: true, from: 80.0, to: 140.0, edge: CutEdge::Straight };
        let (out, _) = cut_out(&shapes, frame, &cut).unwrap();
        // the picture and two strokes: nothing is left lying along the seam
        assert_eq!(out.len(), 3);
        let Shape::Pen { pts: upper, .. } = &out[1] else { panic!("{:?}", out[1]) };
        let Shape::Pen { pts: lower, .. } = &out[2] else { panic!("{:?}", out[2]) };
        assert_eq!((upper.first(), upper.last()), (Some(&[10.0, 5.0]), Some(&[45.0, 75.0])));
        // the first point below the band was at (80, 145): it is now five below the seam
        assert_eq!((lower.first(), lower.last()), (Some(&[80.0, 85.0]), Some(&[105.0, 135.0])));
    }

    #[test]
    fn a_cut_changes_only_the_pictures_it_reaches() {
        let img = RgbaImage::from_pixel(200, 200, Rgba(RED));
        let (mut shapes, frame) = opened(&img);
        let small = picture(20, 20, |_, _| BLUE);
        let at = |y: f32| Shape::Image { a: [30.0, y], b: [50.0, y + 20.0], pic: small.clone(), src: [0.0, 0.0, 20.0, 20.0], angle: 0.0 };
        shapes.extend([at(10.0), at(90.0), at(150.0), at(70.0), at(110.0)]);
        let cut = Cut { rows: true, from: 80.0, to: 120.0, edge: CutEdge::Straight };
        let (out, _) = cut_out(&shapes, frame, &cut).unwrap();
        // the one wholly inside the band is gone
        assert_eq!(out.len(), 5);
        let same = |s: &Shape| matches!(s, Shape::Image { pic, .. } if Arc::ptr_eq(pic, &small));
        // above and below: the very same picture, the lower one moved up by forty
        assert!(same(&out[1]) && out[1].bounds() == [30.0, 10.0, 50.0, 30.0]);
        assert!(same(&out[2]) && out[2].bounds() == [30.0, 110.0, 50.0, 130.0]);
        // reaching in from above: its upper half is left in place
        assert!(!same(&out[3]) && out[3].bounds() == [30.0, 70.0, 50.0, 80.0]);
        // reaching in from below: its lower half is left, right under the cut
        assert!(!same(&out[4]) && out[4].bounds() == [30.0, 80.0, 50.0, 90.0]);
    }

    #[test]
    fn a_torn_cut_leaves_a_ragged_gap() {
        let img = RgbaImage::from_pixel(400, 300, Rgba(RED));
        let (shapes, frame) = opened(&img);
        let cut = Cut { rows: true, from: 100.0, to: 200.0, edge: CutEdge::Torn };
        let (shapes, frame) = cut_out(&shapes, frame, &cut).unwrap();
        // the edges are 2.2% of the shorter side deep and the gap is twice that: 14 of the
        // 100 lines are left as the gap
        assert_eq!(frame, [0, 0, 400, 214]);
        let out = render(&shapes, frame, Color32::TRANSPARENT, &Settings::default()).0;
        let red = |x: u32, y: u32| out.get_pixel(x, y).0 == RED;
        // well away from the cut nothing changed
        assert!((0..400).all(|x| red(x, 88) && red(x, 125)));
        // in the gap the sheet shows through in every column, and never the full red
        let mut depths = std::collections::BTreeSet::new();
        for x in 0..400 {
            let clear: Vec<u32> = (90..123).filter(|y| !red(x, *y)).collect();
            assert!(clear.len() >= 14, "column {x}: {clear:?}");
            depths.insert(clear[0]);
        }
        // the edge is not a straight line
        assert!(depths.len() >= 3, "{depths:?}");
    }

    /// For every column (or line, for a band down the sheet) across a red picture of 400 by
    /// 300 cut from 100 to 200: the first place that is not the full red, and how many are not.
    fn cleared(edge: CutEdge, rows: bool) -> (Frame, Vec<(u32, usize)>) {
        let img = RgbaImage::from_pixel(400, 300, Rgba(RED));
        let (shapes, frame) = opened(&img);
        let (shapes, frame) = cut_out(&shapes, frame, &Cut { rows, from: 100.0, to: 200.0, edge }).unwrap();
        let out = render(&shapes, frame, Color32::TRANSPARENT, &Settings::default()).0;
        let across = if rows { 400 } else { 300 };
        let gaps = (0..across)
            .map(|i| {
                let clear: Vec<u32> = (80..130).filter(|j| out.get_pixel(if rows { i } else { *j }, if rows { *j } else { i }).0 != RED).collect();
                (clear.first().copied().unwrap_or(0), clear.len())
            })
            .collect();
        (frame, gaps)
    }

    #[test]
    fn a_straight_gap_is_as_wide_and_as_high_everywhere() {
        let (frame, gaps) = cleared(CutEdge::Gap, true);
        // three times 2.2% of the shorter side is left of the 100 lines
        assert_eq!(frame, [0, 0, 400, 221]);
        // the gap itself, and under it nothing but the full red again: the shadow lies in it
        assert!(gaps.iter().all(|g| *g == (100, 21)), "{gaps:?}");
    }

    #[test]
    fn teeth_and_waves_fit_into_each_other_across_the_gap() {
        for edge in [CutEdge::Zigzag, CutEdge::Wave] {
            let (frame, gaps) = cleared(edge, true);
            assert_eq!(frame, [0, 0, 400, 214]);
            let firsts: std::collections::BTreeSet<u32> = gaps.iter().map(|g| g.0).collect();
            let counts: Vec<usize> = gaps.iter().map(|g| g.1).collect();
            // the edge goes up and down by its whole depth
            assert!(firsts.len() >= 6, "{edge:?}: {firsts:?}");
            // and the other edge follows it: the gap is as wide in every column
            let (least, most) = (*counts.iter().min().unwrap(), *counts.iter().max().unwrap());
            // three times as wide as the edges are deep
            assert!(least >= 20 && most - least <= 2, "{edge:?}: {least}..{most}");
        }
        // teeth come again after twice their depth, a wave after eight times
        let (_, teeth) = cleared(CutEdge::Zigzag, true);
        assert!((0..386).all(|x| teeth[x].0 == teeth[x + 14].0));
        let (_, wave) = cleared(CutEdge::Wave, true);
        assert!((0..344).all(|x| wave[x].0 == wave[x + 56].0));
    }

    #[test]
    fn a_frayed_edge_is_uneven_and_finer_than_a_torn_one() {
        // how far the edge goes up or down over three columns, summed along it
        let rough = |gaps: &[(u32, usize)]| gaps.windows(4).map(|w| w[3].0.abs_diff(w[0].0)).sum::<u32>();
        let (frame, frayed) = cleared(CutEdge::Frayed, true);
        assert_eq!(frame, [0, 0, 400, 214]);
        let counts: std::collections::BTreeSet<usize> = frayed.iter().map(|g| g.1).collect();
        // the two edges do not follow each other
        assert!(counts.len() >= 4, "{counts:?}");
        // the sheet shows in every column
        assert!(frayed.iter().all(|g| g.1 >= 14));
        // no tooth comes again as it was
        assert!((0..386).any(|x| frayed[x].0 != frayed[x + 14].0));
        // its teeth stand close and deep, where a torn edge has long swells
        let (_, torn) = cleared(CutEdge::Torn, true);
        assert!(rough(&frayed) > rough(&torn) * 2, "{} and {}", rough(&frayed), rough(&torn));
    }

    #[test]
    fn the_edges_of_a_band_down_the_sheet_are_shaped_the_same_way() {
        for edge in [CutEdge::Gap, CutEdge::Zigzag, CutEdge::Frayed] {
            let (across, _) = cleared(edge, true);
            let (down, gaps) = cleared(edge, false);
            assert_eq!(down, [0, 0, 300 + across[3] - 200, 300], "{edge:?}");
            assert!(gaps.iter().all(|g| g.1 >= 14), "{edge:?}");
            let firsts: std::collections::BTreeSet<u32> = gaps.iter().map(|g| g.0).collect();
            assert_eq!(firsts.len() == 1, edge == CutEdge::Gap, "{edge:?}: {firsts:?}");
        }
    }

    #[test]
    fn a_gap_never_makes_the_sheet_longer_and_a_straight_one_is_not_left_at_its_end() {
        let img = RgbaImage::from_pixel(400, 300, Rgba(RED));
        let (shapes, frame) = opened(&img);
        for edge in CutEdge::ALL {
            // a band narrower than the gap of its look
            let (_, new) = cut_out(&shapes, frame, &Cut { rows: true, from: 100.0, to: 103.0, edge }).unwrap();
            assert!(new[3] <= 300, "{edge:?}: {new:?}");
            assert_eq!(new[3] == 297, edge == CutEdge::Straight, "{edge:?}");
        }
        // a band that reaches the end of the sheet: a straight gap would be a bare strip there
        let at_end = |edge| cut_out(&shapes, frame, &Cut { rows: true, from: 200.0, to: 300.0, edge }).unwrap();
        let (cut, new) = at_end(CutEdge::Gap);
        assert_eq!(new, [0, 0, 400, 200]);
        let out = render(&cut, new, Color32::TRANSPARENT, &Settings::default()).0;
        assert!((0..400).all(|x| out.get_pixel(x, 199).0 == RED));
        // while a shaped edge is left as the end of the sheet
        assert_eq!(at_end(CutEdge::Zigzag).1, [0, 0, 400, 214]);
        assert_eq!(at_end(CutEdge::Torn).1, [0, 0, 400, 214]);
    }

    #[test]
    fn the_shadow_in_the_gap_is_soft_along_the_edge_too() {
        let img = RgbaImage::from_pixel(400, 300, Rgba(RED));
        let (shapes, frame) = opened(&img);
        for edge in [CutEdge::Gap, CutEdge::Torn, CutEdge::Wave, CutEdge::Frayed] {
            let (cut, new) = cut_out(&shapes, frame, &Cut { rows: true, from: 100.0, to: 200.0, edge }).unwrap();
            let out = render(&cut, new, Color32::TRANSPARENT, &Settings::default()).0;
            // on a clear sheet the gap shows the shadow alone: black, as dark as it is thick
            let dark = |x: u32, y: u32| {
                let p = out.get_pixel(x, y).0;
                assert_eq!(&p[..3], &[0, 0, 0], "{edge:?} at {x}, {y}");
                p[3] as i32
            };
            // where the upper part ends in each column: the first line that is not red
            let ends: Vec<u32> = (0..400).map(|x| (90..101).find(|y| out.get_pixel(x, *y).0 != RED).unwrap()).collect();
            for x in 0..400u32 {
                // right under the part the shadow is there, further down it only fades,
                // and it is gone before the lower part begins
                let under: Vec<i32> = (1..14).map(|d| dark(x, ends[x as usize] + d)).collect();
                assert!(under[0] >= 40, "{edge:?} column {x}: {under:?}");
                assert!(under.windows(2).all(|w| w[1] <= w[0] + 1), "{edge:?} column {x}: {under:?}");
                assert!(under[10] <= 6 && under[12] <= 1, "{edge:?} column {x}: {under:?}");
            }
            // under a torn edge it hardly changes from one column to the next, however ragged
            // the edge is: no streaks. Teeth are another matter: each throws its own shadow
            if !matches!(edge, CutEdge::Gap | CutEdge::Torn) {
                continue;
            }
            for y in 101..106 {
                let step = (0..399).map(|x| (dark(x + 1, y) - dark(x, y)).abs()).max().unwrap();
                assert!(step <= 8, "{edge:?} line {y}: {step}");
            }
        }
    }

    /// How dark the shadow is at a place of a picture drawn on a clear sheet: nothing else
    /// is black there.
    fn shade(out: &RgbaImage, x: u32, y: u32) -> u8 {
        let p = out.get_pixel(x, y).0;
        if p[..3] == [0, 0, 0] { p[3] } else { 0 }
    }

    /// The marks of the cuts kept with the only picture among the shapes.
    fn marks(shapes: &[Shape]) -> Vec<CutMark> {
        let Shape::Image { pic, .. } = &shapes[0] else { panic!("{:?}", shapes[0]) };
        pic.cuts.as_ref().map(|c| c.1.clone()).unwrap_or_default()
    }

    #[test]
    fn where_two_cuts_cross_no_shadow_falls() {
        let img = RgbaImage::from_pixel(400, 300, Rgba(RED));
        for edge in [CutEdge::Gap, CutEdge::Torn, CutEdge::Zigzag, CutEdge::Frayed] {
            for rows_first in [true, false] {
                let (shapes, frame) = opened(&img);
                let band = |rows: bool| if rows { (100.0, 200.0) } else { (150.0, 250.0) };
                let (from, to) = band(rows_first);
                let (shapes, frame) = cut_out(&shapes, frame, &Cut { rows: rows_first, from, to, edge }).unwrap();
                let (from, to) = band(!rows_first);
                let (shapes, frame) = cut_out(&shapes, frame, &Cut { rows: !rows_first, from, to, edge }).unwrap();
                let what = format!("{edge:?}, {}", if rows_first { "lines first" } else { "columns first" });
                // both cuts are kept with the picture, one across it and one down it
                let kept = marks(&shapes);
                assert_eq!(kept.len(), 2, "{what}: {kept:?}");
                assert!(kept[0].rows == rows_first && kept[1].rows != rows_first, "{what}: {kept:?}");
                let out = render(&shapes, frame, Color32::TRANSPARENT, &Settings::default()).0;
                // the gaps begin at line 100 and at column 150, and are 10 wide at the least:
                // where they cross there is no paper to throw a shadow, and the sheet is clear
                for (x, y) in (151..160).flat_map(|x| (101..110).map(move |y| (x, y))) {
                    assert_eq!(out.get_pixel(x, y).0[3], 0, "{what} at {x}, {y}");
                }
                // while beside the crossing each part still throws its own: down into the
                // gap across the sheet, and to the right into the gap down it
                for x in [60, 120, 190, 300] {
                    let dark = (95..108).map(|y| shade(&out, x, y)).max().unwrap();
                    assert!(dark >= 40, "{what}: column {x}: {dark}");
                }
                for y in [40, 80, 140, 180] {
                    let dark = (145..158).map(|x| shade(&out, x, y)).max().unwrap();
                    assert!(dark >= 40, "{what}: line {y}: {dark}");
                }
            }
        }
    }

    #[test]
    fn a_later_cut_keeps_the_shadows_of_the_earlier_ones_in_place() {
        let img = RgbaImage::from_pixel(400, 300, Rgba(RED));
        let (shapes, frame) = opened(&img);
        // torn from 100 to 200: the gap is the 14 lines from 100
        let (torn, frame) = cut_out(&shapes, frame, &Cut { rows: true, from: 100.0, to: 200.0, edge: CutEdge::Torn }).unwrap();
        let first = marks(&torn);
        assert!(first.len() == 1 && first[0].rows && first[0].end == 100, "{first:?}");
        let under = |shapes: &[Shape], frame: Frame, x: u32, line: u32| {
            let out = render(shapes, frame, Color32::TRANSPARENT, &Settings::default()).0;
            (line - 5..line + 8).map(|y| shade(&out, x, y)).max().unwrap()
        };
        // a straight cut across it leaves no gap and no shadow of its own, and the torn one
        // is as it was on either side
        let (out, new) = cut_out(&torn, frame, &Cut { rows: false, from: 150.0, to: 250.0, edge: CutEdge::Straight }).unwrap();
        assert_eq!(new, [0, 0, 300, 214]);
        assert_eq!(marks(&out), first);
        assert!(under(&out, new, 60, 100) >= 40 && under(&out, new, 240, 100) >= 40);
        // a cut above it moves it up with its part
        let (out, new) = cut_out(&torn, frame, &Cut { rows: true, from: 20.0, to: 60.0, edge: CutEdge::Straight }).unwrap();
        assert_eq!(new, [0, 0, 400, 174]);
        assert!(matches!(marks(&out)[..], [m] if m.end == 60), "{:?}", marks(&out));
        assert!(under(&out, new, 200, 60) >= 40);
        // one below it leaves it where it is, and adds its own
        let (out, new) = cut_out(&torn, frame, &Cut { rows: true, from: 150.0, to: 180.0, edge: CutEdge::Gap }).unwrap();
        assert!(matches!(marks(&out)[..], [a, b] if a.end == 100 && b.end == 150), "{:?}", marks(&out));
        assert!(under(&out, new, 200, 100) >= 40 && under(&out, new, 200, 150) >= 40);
        // one that begins in its gap, right under its edge, leaves that edge with the one
        // shadow it had: nowhere darker than the darkest of it was, and hardly any lighter
        let shades = |shapes: &[Shape], frame: Frame| {
            let out = render(shapes, frame, Color32::TRANSPARENT, &Settings::default()).0;
            (0..400).map(|x| (92..125).map(|y| shade(&out, x, y)).max().unwrap()).collect::<Vec<u8>>()
        };
        let once = shades(&torn, frame);
        let darkest = *once.iter().max().unwrap();
        for from in [101.0, 103.0, 106.0] {
            let (out, new) = cut_out(&torn, frame, &Cut { rows: true, from, to: 150.0, edge: CutEdge::Torn }).unwrap();
            assert!(matches!(marks(&out)[..], [m] if m.end == 100), "from {from}: {:?}", marks(&out));
            let twice = shades(&out, new);
            assert!(twice.iter().all(|d| *d <= darkest + 2), "from {from}: {:?} over {darkest}", twice.iter().max());
            assert!((0..400).filter(|x| twice[*x] + 2 >= once[*x]).count() >= 300, "from {from}");
        }
        // and so does a band to the end of the sheet made again from inside what the first left
        let (end, at_end) = cut_out(&shapes, [0, 0, 400, 300], &Cut { rows: true, from: 200.0, to: 300.0, edge: CutEdge::Torn }).unwrap();
        let (again, same) = cut_out(&end, at_end, &Cut { rows: true, from: 204.0, to: 214.0, edge: CutEdge::Torn }).unwrap();
        assert_eq!((same, marks(&again)), (at_end, marks(&end)));
        // and one that takes the gap away takes its shadow too
        let (out, new) = cut_out(&torn, frame, &Cut { rows: true, from: 80.0, to: 130.0, edge: CutEdge::Straight }).unwrap();
        assert!(marks(&out).is_empty(), "{:?}", marks(&out));
        let flat = render(&out, new, Color32::TRANSPARENT, &Settings::default()).0;
        assert!(flat.pixels().all(|p| p.0 == RED));
    }

    #[test]
    fn a_shadow_is_not_cut_again_as_if_it_were_paper() {
        let img = RgbaImage::from_pixel(400, 300, Rgba(RED));
        let (shapes, frame) = opened(&img);
        let (shapes, frame) = cut_out(&shapes, frame, &Cut { rows: true, from: 100.0, to: 200.0, edge: CutEdge::Gap }).unwrap();
        // a zigzag down the sheet: its teeth are cut in the paper alone. Were the shadow in
        // the gap taken for paper, the teeth would be cut in it too, and the columns right
        // after the new gap would begin with shadow where the first gap crosses them
        let (shapes, frame) = cut_out(&shapes, frame, &Cut { rows: false, from: 150.0, to: 250.0, edge: CutEdge::Zigzag }).unwrap();
        let out = render(&shapes, frame, Color32::TRANSPARENT, &Settings::default()).0;
        let Shape::Image { pic, .. } = &shapes[0] else { panic!() };
        let (paper, _) = pic.cuts.as_ref().unwrap();
        // the paper is the red picture or nothing, never a shade of black
        assert!(paper.data().chunks_exact(4).all(|p| p[3] == 0 || p[0] > 0));
        // and in the first gap no shadow is left of the new one's right edge but that of the
        // part above it, fading down from line 100
        let (_, amp, _) = CutEdge::Zigzag.measures([0, 0, 400, 221]);
        for x in 150 + amp as u32 * 3 + 2..frame[2] as u32 {
            let col: Vec<u8> = (101..120).map(|y| shade(&out, x, y)).collect();
            assert!(col[0] >= 40 && col.windows(2).all(|w| w[1] <= w[0] + 1), "column {x}: {col:?}");
        }
    }

    #[test]
    fn a_cut_to_the_end_of_the_sheet_throws_its_whole_shadow() {
        let img = RgbaImage::from_pixel(400, 300, Rgba(RED));
        for edge in [CutEdge::Torn, CutEdge::Zigzag, CutEdge::Wave, CutEdge::Frayed] {
            for rows in [true, false] {
                let (shapes, frame) = opened(&img);
                let (from, to) = if rows { (200.0, 300.0) } else { (300.0, 400.0) };
                let (shapes, frame) = cut_out(&shapes, frame, &Cut { rows, from, to, edge }).unwrap();
                let what = format!("{edge:?}, {}", if rows { "lines" } else { "columns" });
                // the picture takes the gap left at the end of the sheet with it
                assert_eq!(shapes[0].bounds(), [0.0, 0.0, frame[2] as f32, frame[3] as f32], "{what}");
                assert_eq!(if rows { frame[3] } else { frame[2] }, from as i32 + 14, "{what}");
                let out = render(&shapes, frame, Color32::TRANSPARENT, &Settings::default()).0;
                let at = |along: u32, across: u32| if rows { shade(&out, along, across) } else { shade(&out, across, along) };
                let start = from as u32 - 8;
                for along in 0..if rows { 400 } else { 300 } {
                    // from the edge the shadow only fades, and is gone before the sheet ends
                    let fall: Vec<u8> = (start..start + 22).map(|across| at(along, across)).collect();
                    let darkest = fall.iter().position(|d| *d == *fall.iter().max().unwrap()).unwrap();
                    assert!(fall[darkest] >= 40, "{what} at {along}: {fall:?}");
                    assert!(fall[darkest..].windows(2).all(|w| w[1] <= w[0] + 1), "{what} at {along}: {fall:?}");
                    assert!(fall[darkest + 5] > 0 && fall[21] == 0, "{what} at {along}: {fall:?}");
                }
            }
        }
    }

    #[test]
    fn a_picture_turned_or_resized_is_cut_as_it_looks() {
        let img = RgbaImage::from_pixel(400, 300, Rgba(RED));
        let (shapes, frame) = opened(&img);
        let (shapes, frame) = cut_out(&shapes, frame, &Cut { rows: true, from: 100.0, to: 200.0, edge: CutEdge::Torn }).unwrap();
        let Shape::Image { a, b, pic, src, .. } = shapes[0].clone() else { panic!() };
        // a quarter turn keeps the shadows as they are drawn, and no cuts to draw them by
        assert!(pic.turned(true).cuts.is_none());
        // moved by a part of a pixel the cut is still known
        let moved = [Shape::Image { a: [a[0] + 0.4, a[1] + 0.4], b: [b[0] + 0.4, b[1] + 0.4], pic: pic.clone(), src, angle: 0.0 }];
        let (out, _) = cut_out(&moved, frame, &Cut { rows: false, from: 150.0, to: 250.0, edge: CutEdge::Torn }).unwrap();
        assert_eq!(marks(&out).len(), 2);
        // made larger or turned it is not: the picture is taken with its shadows in it
        let larger = [Shape::Image { a, b: [b[0] * 1.5, b[1] * 1.5], pic: pic.clone(), src, angle: 0.0 }];
        let (out, _) = cut_out(&larger, [0, 0, 600, 321], &Cut { rows: false, from: 150.0, to: 250.0, edge: CutEdge::Torn }).unwrap();
        assert!(matches!(marks(&out)[..], [m] if !m.rows), "{:?}", marks(&out));
        let turned = [Shape::Image { a, b, pic, src, angle: 0.3 }];
        let (out, _) = cut_out(&turned, frame, &Cut { rows: false, from: 150.0, to: 250.0, edge: CutEdge::Torn }).unwrap();
        assert!(matches!(marks(&out)[..], [m] if !m.rows), "{:?}", marks(&out));
    }

    #[test]
    fn a_cut_that_would_leave_nothing_is_refused() {
        let img = RgbaImage::from_pixel(50, 50, Rgba(RED));
        let (shapes, frame) = opened(&img);
        assert!(cut_out(&shapes, frame, &Cut { rows: true, from: -10.0, to: 500.0, edge: CutEdge::Straight }).is_none());
        assert!(cut_out(&shapes, frame, &Cut { rows: true, from: 20.2, to: 20.4, edge: CutEdge::Straight }).is_none());
        // a band drawn past the sheet's edge takes only what is on the sheet
        let (_, frame) = cut_out(&shapes, frame, &Cut { rows: false, from: 30.0, to: 900.0, edge: CutEdge::Straight }).unwrap();
        assert_eq!(frame, [0, 0, 30, 50]);
    }

    #[test]
    fn a_stronger_censor_leaves_fewer_and_larger_squares() {
        // a picture with a different colour in every pixel
        let pic = picture(240, 120, |x, y| [x as u8, (y * 2) as u8, ((x * 7 + y * 3) % 256) as u8, 255]);
        let colours = |block: f32| {
            let shapes = [Shape::Image { a: [0.0, 0.0], b: [240.0, 120.0], pic: pic.clone(), src: [0.0, 0.0, 240.0, 120.0], angle: 0.0 }, Shape::Censor { a: [0.0, 0.0], b: [240.0, 120.0], block, angle: 0.0 }];
            let pm = annotate(&shapes, [0, 0, 240, 120], Color32::WHITE);
            pm.pixels().iter().map(|p| [p.red(), p.green(), p.blue()]).collect::<std::collections::BTreeSet<_>>().len()
        };
        // 240 by 120 in squares of 4, of 12 and of 40
        assert_eq!((colours(4.0), colours(12.0), colours(40.0)), (1800, 200, 18));
    }

    fn note(text: &str, area: P) -> Shape {
        Shape::Text { pos: [100.0, 100.0], text: text.into(), color: Color32::BLACK, size: 20.0, fill: Color32::WHITE, outline: Color32::TRANSPARENT, font: FontChoice::Sans, area, angle: 0.0 }
    }

    fn width_of(text: &str) -> f32 {
        measure_text(text, 20.0, FontChoice::Sans).0
    }

    #[test]
    fn lines_too_wide_for_the_box_are_broken_between_words() {
        let wide = width_of("one two") + 1.0;
        assert_eq!(wrap_text("one two three four", 20.0, FontChoice::Sans, wide), "one two\nthree\nfour");
        // a line that fits is left alone, at its own width too
        assert_eq!(wrap_text("one two", 20.0, FontChoice::Sans, width_of("one two")), "one two");
        // the lines the writer broke stay broken, empty ones included
        assert_eq!(wrap_text("one\n\ntwo three four", 20.0, FontChoice::Sans, wide), "one\n\ntwo\nthree\nfour");
        // every line fits the box
        let text = wrap_text("Перенос строк работает и для длинных русских предложений", 20.0, FontChoice::Sans, 150.0);
        assert!(text.lines().count() > 2);
        assert!(text.lines().all(|l| width_of(l) <= 150.5), "{text}");
        assert_eq!(text.replace('\n', " "), "Перенос строк работает и для длинных русских предложений");
    }

    #[test]
    fn a_word_wider_than_the_box_is_broken_inside() {
        let text = wrap_text("Достопримечательность", 20.0, FontChoice::Sans, 60.0);
        assert!(text.lines().count() > 2, "{text}");
        assert!(text.lines().all(|l| width_of(l) <= 60.5), "{text}");
        assert_eq!(text.replace('\n', ""), "Достопримечательность");
        // a box narrower than a letter still takes a letter a line
        assert_eq!(wrap_text("абв г", 20.0, FontChoice::Sans, 1.0), "а\nб\nв\nг");
        // a word that follows a gap goes down whole before it is broken
        let text = wrap_text("я Достопримечательность", 20.0, FontChoice::Sans, 60.0);
        assert!(text.starts_with("я\n"), "{text}");
    }

    #[test]
    fn a_text_with_no_box_takes_the_size_of_its_lines() {
        let (w, h) = measure_text("one two three", 20.0, FontChoice::Sans);
        assert_eq!(note("one two three", [0.0, 0.0]).bounds(), [94.0, 94.0, 100.0 + w + 6.0, 100.0 + h + 6.0]);
    }

    #[test]
    fn a_box_sets_the_width_and_is_never_lower_than_its_lines() {
        let (_, line) = measure_text("one", 20.0, FontChoice::Sans);
        let lines = measure_text("one\ntwo\nthree", 20.0, FontChoice::Sans).1;
        // the box is wider and higher than the text: it keeps its own size
        assert_eq!(note("one", [300.0, 200.0]).bounds(), [94.0, 94.0, 406.0, 306.0]);
        // too low for its three lines: it grows down to hold them
        let b = note("one two three", [width_of("three") + 1.0, 5.0]).bounds();
        assert_eq!(b[3], 100.0 + lines + 6.0);
        assert!(lines > line * 2.5);
        // the fill covers the box, the letters start at its top left
        let pm = annotate(&[note("one", [300.0, 200.0])], [0, 0, 500, 400], Color32::from_rgb(0, 0, 255));
        assert_eq!(rgb(&pm, 380, 280), [255, 255, 255]);
        assert_eq!(rgb(&pm, 420, 280), [0, 0, 255]);
        assert!((100..140).any(|x| (100..125).any(|y| rgb(&pm, x, y) == [0, 0, 0])));
        assert!((250..400).all(|x| (150..300).all(|y| rgb(&pm, x, y) == [255, 255, 255])));
    }

    #[test]
    fn a_handle_of_a_text_changes_its_box_and_not_its_letters() {
        let mut s = note("one two three four five", [0.0, 0.0]);
        let b = s.bounds();
        // a handle let go where it was caught changes nothing that shows
        for k in 0..8 {
            let mut same = s.clone();
            resize_text(&mut same, k, handle_points(b)[k as usize]);
            let nb = same.bounds();
            assert!((0..4).all(|i| (nb[i] - b[i]).abs() < 0.01), "handle {k}: {nb:?} and {b:?}");
        }
        // the right side pulled in: narrower, more lines, the top left stays
        resize_text(&mut s, 5, [200.0, 0.0]);
        let n = s.bounds();
        assert_eq!([n[0], n[1], n[2]], [94.0, 94.0, 200.0]);
        assert!(n[3] > b[3] + 20.0);
        let Shape::Text { size, area, .. } = &s else { unreachable!() };
        assert_eq!((*size, area[1]), (20.0, 0.0));
        // the bottom pulled down: higher, the width stays
        resize_text(&mut s, 6, [0.0, 400.0]);
        assert_eq!(s.bounds(), [94.0, 94.0, 200.0, 400.0]);
        // the top pulled far down: the box stops at its lines and the bottom stays
        resize_text(&mut s, 4, [0.0, 390.0]);
        let low = s.bounds();
        assert_eq!(low[3], 400.0);
        assert!((low[3] - low[1] - (n[3] - n[1])).abs() < 0.01, "{low:?} {n:?}");
        // wider again: the lines join, and the box, left that low, follows them
        resize_text(&mut s, 5, [900.0, 0.0]);
        let wide = s.bounds();
        assert!((wide[3] - wide[1] - (b[3] - b[1])).abs() < 0.01, "{wide:?} {b:?}");
        // the left side moves the left edge and leaves the right one
        resize_text(&mut s, 7, [500.0, 0.0]);
        let left = s.bounds();
        assert!((left[0] - 500.0).abs() < 0.01 && (left[2] - 900.0).abs() < 0.01, "{left:?}");
        // it does not get narrower than a letter with its margins
        resize_text(&mut s, 5, [-900.0, 0.0]);
        let narrow = s.bounds();
        assert!((narrow[2] - narrow[0] - 32.0).abs() < 0.01, "{narrow:?}");
    }

    fn turned_note(text: &str, area: P, angle: f32) -> Shape {
        let mut s = note(text, area);
        if let Shape::Text { angle: a, .. } = &mut s {
            *a = angle;
        }
        s
    }

    /// The smallest box around the pixels of `pm` for which `ink` holds.
    fn ink_box(pm: &sk::Pixmap, ink: impl Fn([u8; 3]) -> bool) -> [u32; 4] {
        let mut b = [u32::MAX, u32::MAX, 0, 0];
        for y in 0..pm.height() {
            for x in 0..pm.width() {
                if ink(rgb(pm, x, y)) {
                    b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
                }
            }
        }
        b
    }

    #[test]
    fn a_point_turns_clockwise_as_the_drawing_does() {
        let near = |a: P, b: P| (a[0] - b[0]).abs() < 0.001 && (a[1] - b[1]).abs() < 0.001;
        // a quarter clockwise takes "to the right" to "down", the sheet counting down
        assert!(near(turned([110.0, 50.0], [100.0, 50.0], 90.0), [100.0, 60.0]));
        assert!(near(turned([110.0, 50.0], [100.0, 50.0], -90.0), [100.0, 40.0]));
        assert!(near(turned(turned([7.0, 3.0], [1.0, 2.0], 37.0), [1.0, 2.0], -37.0), [7.0, 3.0]));
        // and it is the turn the drawing library makes
        for angle in [30.0, 90.0, -45.0, 200.0] {
            let mut p = sk::Point::from_xy(110.0, 70.0);
            sk::Transform::from_rotate_at(angle, 100.0, 50.0).map_point(&mut p);
            assert!(near(turned([110.0, 70.0], [100.0, 50.0], angle), [p.x, p.y]), "{angle}");
        }
        // no "-0" is ever shown
        assert!(normal_angle(-0.0).is_sign_positive() && normal_angle(-0.4f32.round()).is_sign_positive() && format!("{:.0}", normal_angle(-0.0)) == "0");
        assert_eq!([normal_angle(190.0), normal_angle(-190.0), normal_angle(180.0), normal_angle(-180.0), normal_angle(720.0), normal_angle(45.0)], [-170.0, 170.0, 180.0, 180.0, 0.0, 45.0]);
    }

    #[test]
    fn the_outlines_of_the_letters_lie_where_the_letters_are_drawn() {
        let text = "Hg Жщ\nline two";
        let mut drawn = sk::Pixmap::new(300, 120).unwrap();
        drawn.fill(sk::Color::WHITE);
        let mut filled = drawn.clone();
        draw_text(&mut drawn, text, 20.0, 15.0, 30.0, FontChoice::Sans, Color32::BLACK);
        let path = text_path(text, 20.0, 15.0, 30.0, FontChoice::Sans).unwrap();
        filled.fill_path(&path, &paint_of(Color32::BLACK), sk::FillRule::Winding, sk::Transform::identity(), None);
        let dark = |c: [u8; 3]| c[0] < 128;
        let (a, b) = (ink_box(&drawn, dark), ink_box(&filled, dark));
        assert!((0..4).all(|k| a[k].abs_diff(b[k]) <= 1), "{a:?} and {b:?}");
        // the same letters, not only the same room: as much ink, and in the same places
        let ink = |pm: &sk::Pixmap, x: u32, y: u32| 255 - rgb(pm, x, y)[0] as i64;
        let all = || (0..120u32).flat_map(|y| (0..300u32).map(move |x| (x, y)));
        let (a, b): (i64, i64) = (all().map(|(x, y)| ink(&drawn, x, y)).sum(), all().map(|(x, y)| ink(&filled, x, y)).sum());
        let apart: i64 = all().map(|(x, y)| (ink(&drawn, x, y) - ink(&filled, x, y)).abs()).sum();
        assert!(a > 200_000 && (a - b).abs() * 50 < a && apart * 10 < a, "ink {a} and {b}, apart {apart}");
    }

    #[test]
    fn a_turned_text_is_drawn_turned_about_the_middle_of_its_frame() {
        // a box 200 wide and 40 high with a white fill, on blue; its middle is at (200, 120)
        let blue = Color32::from_rgb(0, 0, 255);
        let white = |c: [u8; 3]| c == [255, 255, 255];
        let upright = annotate(&[turned_note("", [200.0, 40.0], 0.0)], [0, 0, 400, 300], blue);
        let quarter = annotate(&[turned_note("", [200.0, 40.0], 90.0)], [0, 0, 400, 300], blue);
        let (u, q) = (ink_box(&upright, white), ink_box(&quarter, white));
        // lying it is 210 by 46; a quarter turn makes it 46 by 210 about the same middle
        assert_eq!(u, [95, 97, 304, 142]);
        assert!(q[0].abs_diff(177) <= 1 && q[1].abs_diff(15) <= 1 && q[2].abs_diff(222) <= 1 && q[3].abs_diff(224) <= 1, "{q:?}");
        // the letters turn with it: at 90° the first line runs down the right side
        let text = annotate(&[turned_note("lllllllllll", [200.0, 40.0], 90.0)], [0, 0, 400, 300], blue);
        let k = ink_box(&text, |c| c[2] < 100);
        assert!(k[0] > 200 && k[3] - k[1] > 2 * (k[2] - k[0]), "{k:?}");
        // turned a little, the edges are smooth and the frame is the room of the turned box
        let b = turned_note("", [200.0, 40.0], 30.0).bounds();
        let (hw, hh) = (106.0f32, 26.0f32);
        let (sin, cos) = 30f32.to_radians().sin_cos();
        let (ew, eh) = (hw * cos + hh * sin, hw * sin + hh * cos);
        assert!((b[0] - (200.0 - ew)).abs() < 0.01 && (b[3] - (120.0 + eh)).abs() < 0.01, "{b:?}");
    }

    #[test]
    fn a_turned_text_is_caught_by_its_turned_frame() {
        // 212 by 52 about (200, 120), turned by 45°
        let s = turned_note("", [200.0, 40.0], 45.0);
        assert!(s.hit([200.0, 120.0], 0.0));
        // along the turned box, far from where the upright one would reach
        assert!(s.hit([200.0 + 60.0, 120.0 + 60.0], 0.0));
        assert!(!s.hit([200.0 + 60.0, 120.0 - 60.0], 2.0));
        // the corners of the upright room around it are empty
        let b = s.bounds();
        assert!(!s.hit([b[0] + 5.0, b[1] + 5.0], 2.0) && !s.hit([b[2] - 5.0, b[1] + 5.0], 2.0));
        // an upright text is caught as before
        let s = turned_note("", [200.0, 40.0], 0.0);
        assert!(s.hit([95.0, 95.0], 0.0) && !s.hit([93.0, 95.0], 0.0) && s.hit([93.0, 95.0], 2.0));
    }

    #[test]
    fn a_turned_text_is_resized_along_its_own_sides() {
        let across = [3usize, 2, 1, 0, 2, 0, 0, 1];
        let near = |a: P, b: P| (a[0] - b[0]).hypot(a[1] - b[1]) < 0.02;
        for angle in [30.0f32, 90.0, -45.0, 135.0, 180.0] {
            let s = turned_note("one two three four five", [0.0, 0.0], angle);
            let (r, _) = s.text_frame().unwrap();
            let c = middle(r);
            let handles = handle_points(r).map(|h| turned(h, c, angle));
            let corners = frame_corners(r, angle);
            for k in 0..8u8 {
                // a handle let go where it was caught changes nothing that shows
                let mut same = s.clone();
                resize_text(&mut same, k, handles[k as usize]);
                let (nr, _) = same.text_frame().unwrap();
                assert!((0..4).all(|i| (nr[i] - r[i]).abs() < 0.02), "{angle}° handle {k}: {nr:?} and {r:?}");
                // pulled outwards along the frame's own way, the corner across stays on the sheet
                let out = [handles[k as usize][0] - c[0], handles[k as usize][1] - c[1]];
                let mut pulled = s.clone();
                for step in 1..=40 {
                    let t = step as f32 * 0.02;
                    resize_text(&mut pulled, k, [handles[k as usize][0] + out[0] * t, handles[k as usize][1] + out[1] * t]);
                }
                let (pr, _) = pulled.text_frame().unwrap();
                assert!(near(frame_corners(pr, angle)[across[k as usize]], corners[across[k as usize]]), "{angle}° handle {k}");
                // and the box did grow, the way that handle grows it
                let (dw, dh) = ((pr[2] - pr[0]) - (r[2] - r[0]), (pr[3] - pr[1]) - (r[3] - r[1]));
                assert!(if matches!(k, 4 | 6) { dw.abs() < 0.02 && dh > 5.0 } else { dw > 5.0 }, "{angle}° handle {k}: {dw} {dh}");
            }
            // the right side pulled in towards the middle: narrower, more lines, the top left stays
            let mut narrow = s.clone();
            resize_text(&mut narrow, 5, turned([r[0] + 110.0, c[1]], c, angle));
            let (nr, _) = narrow.text_frame().unwrap();
            assert!((nr[2] - nr[0] - 110.0).abs() < 0.02 && nr[3] - nr[1] > r[3] - r[1] + 20.0, "{angle}°: {nr:?}");
            assert!(near(frame_corners(nr, angle)[0], corners[0]), "{angle}°");
        }
    }

    #[test]
    fn the_round_handle_turns_a_text_to_where_the_pointer_is() {
        fn turn_text(s: &mut Shape, p: P, steps: bool) {
            if let Some((turned, _)) = turn_shape(s, p, steps) {
                *s = turned;
            }
        }
        let mut s = note("one two", [0.0, 0.0]);
        let c = middle(s.text_frame().unwrap().0);
        let angle = |s: &Shape| s.text_frame().unwrap().1;
        // straight above the middle is upright; to the right a quarter clockwise
        turn_text(&mut s, [c[0], c[1] - 80.0], false);
        assert_eq!(angle(&s), 0.0);
        turn_text(&mut s, [c[0] + 80.0, c[1]], false);
        assert_eq!(angle(&s), 90.0);
        turn_text(&mut s, [c[0], c[1] + 80.0], false);
        assert_eq!(angle(&s), 180.0);
        turn_text(&mut s, [c[0] - 80.0, c[1]], false);
        assert_eq!(angle(&s), -90.0);
        turn_text(&mut s, [c[0] + 80.0, c[1] - 80.0], false);
        assert_eq!(angle(&s), 45.0);
        // whole degrees by hand, steps of fifteen when asked
        turn_text(&mut s, [c[0] + 30.0, c[1] - 80.0], false);
        assert_eq!(angle(&s), 21.0);
        turn_text(&mut s, [c[0] + 30.0, c[1] - 80.0], true);
        assert_eq!(angle(&s), 15.0);
        // the middle stays where it was, whatever the angle
        let now = middle(s.text_frame().unwrap().0);
        assert_eq!(now, c);
        // a pointer on the middle itself says nothing
        turn_text(&mut s, c, false);
        assert_eq!(angle(&s), 15.0);
    }

    #[test]
    fn a_turned_text_stays_where_it_starts_when_what_it_says_changes() {
        let start = |s: &Shape| {
            let Shape::Text { pos, .. } = s else { unreachable!() };
            let (r, angle) = s.text_frame().unwrap();
            turned(*pos, middle(r), angle)
        };
        let near = |a: P, b: P| (a[0] - b[0]).hypot(a[1] - b[1]) < 0.02;
        for angle in [0.0f32, 30.0, 90.0, -45.0, 180.0] {
            let s = turned_note("one two", [0.0, 0.0], angle);
            let was = start(&s);
            // more words, another line, larger letters, another font, a box: the start stays
            let changes: [fn(&mut Shape); 5] = [
                |s| if let Shape::Text { text, .. } = s { text.push_str(" three four five") },
                |s| if let Shape::Text { text, .. } = s { text.push_str("\nand a second line") },
                |s| if let Shape::Text { size, .. } = s { *size = 44.0 },
                |s| if let Shape::Text { font, .. } = s { *font = FontChoice::Mono },
                |s| if let Shape::Text { area, .. } = s { *area = [40.0, 300.0] },
            ];
            for (n, change) in changes.into_iter().enumerate() {
                let mut edited = s.clone();
                edit_text(&mut edited, change);
                assert!(near(start(&edited), was), "{angle}°, change {n}");
                assert_ne!(edited.text_frame().unwrap().0, s.text_frame().unwrap().0, "{angle}°, change {n}");
                // without the care a turned text slides: that is what the care is for
                let mut plain = s.clone();
                change(&mut plain);
                assert_eq!(near(start(&plain), was), angle == 0.0, "{angle}°, change {n}");
            }
        }
        // an upright text is not touched at all
        let mut s = note("one two", [0.0, 0.0]);
        edit_text(&mut s, |s| if let Shape::Text { text, .. } = s { text.push_str(" three") });
        let Shape::Text { pos, .. } = s else { unreachable!() };
        assert_eq!(pos, [100.0, 100.0]);
    }

    fn close(a: P, b: P) -> bool {
        (a[0] - b[0]).hypot(a[1] - b[1]) < 0.02
    }

    fn square(angle: f32) -> Shape {
        Shape::Rect { a: [100.0, 100.0], b: [200.0, 200.0], color: Color32::TRANSPARENT, width: 0.0, fill: Color32::from_rgb(255, 0, 0), angle }
    }

    #[test]
    fn a_square_turned_by_half_a_quarter_stands_on_its_corner() {
        let red = |c: [u8; 3]| c == [255, 0, 0];
        let upright = annotate(&[square(0.0)], [0, 0, 300, 300], Color32::WHITE);
        assert_eq!(ink_box(&upright, red), [100, 100, 199, 199]);
        let diamond = annotate(&[square(45.0)], [0, 0, 300, 300], Color32::WHITE);
        // a hundred across, its diagonal is 141: from 79 to 221 about the same middle
        let b = ink_box(&diamond, red);
        assert!(b[0].abs_diff(81) <= 2 && b[1].abs_diff(81) <= 2 && b[2].abs_diff(218) <= 2 && b[3].abs_diff(218) <= 2, "{b:?}");
        // red in the middle and at the top corner, white where the square's own corners were
        assert_eq!(rgb(&diamond, 150, 150), [255, 0, 0]);
        assert_eq!(rgb(&diamond, 150, 86), [255, 0, 0]);
        assert_eq!(rgb(&diamond, 104, 104), [255, 255, 255]);
        // the room it takes and where it is caught follow the turn
        let s = square(45.0);
        let r = s.bounds();
        assert!((r[0] - (150.0 - 50.0 * 2f32.sqrt())).abs() < 0.01 && (r[3] - (150.0 + 50.0 * 2f32.sqrt())).abs() < 0.01, "{r:?}");
        assert!(s.hit([150.0, 85.0], 0.0) && !s.hit([104.0, 104.0], 2.0) && square(0.0).hit([104.0, 104.0], 0.0));
        // an oval and its outline turn too: lying it is wide, turned a quarter it is tall
        let oval = |angle| Shape::Oval { a: [60.0, 120.0], b: [240.0, 180.0], color: Color32::from_rgb(255, 0, 0), width: 4.0, fill: Color32::TRANSPARENT, angle };
        let (lying, standing) = (annotate(&[oval(0.0)], [0, 0, 300, 300], Color32::WHITE), annotate(&[oval(90.0)], [0, 0, 300, 300], Color32::WHITE));
        let (l, t) = (ink_box(&lying, red), ink_box(&standing, red));
        assert!(l[2] - l[0] > 170 && l[3] - l[1] < 70 && t[3] - t[1] > 170 && t[2] - t[0] < 70, "{l:?} {t:?}");
    }

    #[test]
    fn a_turned_picture_shows_its_own_content_turned() {
        // the left half red, the right half blue; 80 by 40 about (100, 100)
        let pic = picture(80, 40, |x, _| if x < 40 { RED } else { BLUE });
        let at = |angle: f32| {
            let s = Shape::Image { a: [60.0, 80.0], b: [140.0, 120.0], pic: pic.clone(), src: [0.0, 0.0, 80.0, 40.0], angle };
            annotate(&[s], [0, 0, 200, 200], Color32::WHITE)
        };
        let (red, blue, white) = ([255, 0, 0], [0, 0, 255], [255, 255, 255]);
        let up = at(0.0);
        assert_eq!([rgb(&up, 70, 100), rgb(&up, 130, 100), rgb(&up, 100, 70)], [red, blue, white]);
        // a quarter clockwise: what was left is at the top, what was right at the bottom
        let quarter = at(90.0);
        assert_eq!([rgb(&quarter, 100, 70), rgb(&quarter, 100, 130), rgb(&quarter, 70, 100), rgb(&quarter, 130, 100)], [red, blue, white, white]);
        // half a turn: left and right change places
        let half = at(180.0);
        assert_eq!([rgb(&half, 70, 100), rgb(&half, 130, 100), rgb(&half, 100, 70)], [blue, red, white]);
        // a quarter the other way
        let back = at(-90.0);
        assert_eq!([rgb(&back, 100, 70), rgb(&back, 100, 130)], [blue, red]);
        // a part of the picture, enlarged and turned: only that part shows
        let part = Shape::Image { a: [60.0, 80.0], b: [140.0, 120.0], pic: pic.clone(), src: [0.0, 0.0, 40.0, 20.0], angle: 90.0 };
        let pm = annotate(&[part], [0, 0, 200, 200], Color32::WHITE);
        assert_eq!([rgb(&pm, 100, 70), rgb(&pm, 100, 130)], [red, red]);
    }

    #[test]
    fn a_turned_censor_block_hides_what_lies_under_its_turned_frame() {
        // a different colour in every pixel
        let pic = picture(200, 200, |x, y| [x as u8, y as u8, ((x * 7 + y * 3) % 256) as u8, 255]);
        let under = Shape::Image { a: [0.0, 0.0], b: [200.0, 200.0], pic, src: [0.0, 0.0, 200.0, 200.0], angle: 0.0 };
        let plain = annotate(std::slice::from_ref(&under), [0, 0, 200, 200], Color32::WHITE);
        let block = Shape::Censor { a: [50.0, 80.0], b: [150.0, 120.0], block: 10.0, angle: 45.0 };
        let pm = annotate(&[under, block.clone()], [0, 0, 200, 200], Color32::WHITE);
        let mut inside = std::collections::BTreeSet::new();
        for y in 0..200u32 {
            for x in 0..200u32 {
                let changed = rgb(&pm, x, y) != rgb(&plain, x, y);
                let within = block.hit([x as f32 + 0.5, y as f32 + 0.5], 0.0);
                // nothing outside the turned frame is touched, the upright room around it included
                assert!(within || !changed, "({x}, {y})");
                if within {
                    inside.insert(rgb(&pm, x, y));
                }
            }
        }
        // 100 by 40 in squares of 10: forty squares, each of one colour
        assert_eq!(inside.len(), 40);
        // and the squares run along the block: two pixels a step apart along its long side
        // share a square, two as far apart across it do not
        let step = 2f32.sqrt() / 2.0;
        let on = |along: f32, across: f32| rgb(&pm, (100.0 + (along - across) * step) as u32, (100.0 + (along + across) * step) as u32);
        assert_eq!(on(1.0, 5.0), on(8.0, 5.0));
        assert_ne!(on(1.0, 5.0), on(1.0, -5.0));
    }

    fn bent(bend: Vec<P>) -> Shape {
        Shape::Arrow { a: [100.0, 300.0], b: [400.0, 100.0], color: Color32::BLACK, width: 4.0, bend }
    }

    #[test]
    fn a_bent_arrow_runs_from_its_tail_through_the_middles_of_its_points_to_its_head() {
        let (a, b) = ([100.0, 300.0], [400.0, 100.0]);
        let bend = [[150.0, 100.0], [250.0, 300.0], [350.0, 250.0]];
        let pieces = arrow_pieces(a, &bend, b);
        assert_eq!(pieces.len(), 3);
        assert!(close(pieces[0][0], a) && close(pieces[2][2], b));
        // each piece ends where the next starts, half way between two points
        assert!(close(pieces[0][2], [200.0, 200.0]) && close(pieces[1][0], [200.0, 200.0]));
        assert!(close(pieces[1][2], [300.0, 275.0]) && close(pieces[2][0], [300.0, 275.0]));
        let line = arrow_line(a, &bend, b);
        assert!(close(line[0], a) && close(*line.last().unwrap(), b));
        assert!(line.iter().any(|p| close(*p, [200.0, 200.0])) && line.iter().any(|p| close(*p, [300.0, 275.0])));
        // with one point the curve goes half way to it: through the middle of the middles
        let one = arrow_line(a, &[[250.0, 0.0]], b);
        assert!(one.iter().any(|p| close(*p, [250.0, 100.0])), "{one:?}");
        // the head points along the curve as it comes in, from the last point to the head
        let (l, r) = arrow_head(a, &bend, b, 4.0);
        let tip = [(l[0] + r[0]) / 2.0 - b[0], (l[1] + r[1]) / 2.0 - b[1]];
        let back = [350.0 - b[0], 250.0 - b[1]];
        assert!((tip[0] * back[1] - tip[1] * back[0]).abs() < 0.01 && tip[0] * back[0] + tip[1] * back[1] > 0.0);
        // a point lying on the head itself shows no way: the one before it does
        assert_eq!(arrow_head(a, &[[350.0, 250.0], b], b, 4.0), arrow_head(a, &[[350.0, 250.0]], b, 4.0));
    }

    #[test]
    fn a_straight_arrow_is_drawn_as_it_was_before_arrows_could_bend() {
        let (a, b, width) = ([10.0, 10.0], [120.0, 60.0], 6.0);
        let mut drawn = sk::Pixmap::new(140, 80).unwrap();
        draw_shape(&mut drawn, &Shape::Arrow { a, b, color: Color32::RED, width, bend: vec![] }, 0);
        // the arrow as it was drawn before
        let mut was = sk::Pixmap::new(140, 80).unwrap();
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let head = (width * 4.5).min((dx * dx + dy * dy).sqrt().max(0.001) * 0.45);
        let ang = dy.atan2(dx);
        let mut pb = sk::PathBuilder::new();
        pb.move_to(a[0], a[1]);
        pb.line_to(b[0], b[1]);
        for s in [-1.0f32, 1.0] {
            let ha = ang + std::f32::consts::PI - s * 0.52;
            pb.move_to(b[0], b[1]);
            pb.line_to(b[0] + head * ha.cos(), b[1] + head * ha.sin());
        }
        let st = sk::Stroke { width, line_cap: sk::LineCap::Round, line_join: sk::LineJoin::Round, ..Default::default() };
        was.stroke_path(&pb.finish().unwrap(), &paint_of(Color32::RED), &st, sk::Transform::identity(), None);
        assert!(drawn.data() == was.data());
    }

    #[test]
    fn an_arrow_is_caught_on_its_curve_and_not_in_the_empty_room_around_it() {
        let arrow = bent(vec![[250.0, 0.0]]);
        // on the curve, half way along it
        assert!(arrow.hit([250.0, 100.0], 3.0));
        // on the head
        assert!(arrow.hit([395.0, 103.0], 3.0));
        // inside the frame, but nowhere near the line
        assert!(!arrow.hit([150.0, 120.0], 3.0) && !arrow.hit([380.0, 280.0], 3.0));
        // a straight one too: along its line, not in the corners of its frame
        let straight = bent(vec![]);
        assert!(straight.hit([250.0, 200.0], 3.0) && !straight.hit([120.0, 120.0], 3.0));
    }

    #[test]
    fn moving_and_turning_a_bent_arrow_moves_its_points_too() {
        let mut arrow = bent(vec![[250.0, 0.0], [300.0, 250.0]]);
        arrow.translate([10.0, -5.0]);
        let Shape::Arrow { bend, .. } = &arrow else { unreachable!() };
        assert_eq!(bend, &vec![[260.0, -5.0], [310.0, 245.0]]);
        // the frame holds the points that pull it, so the handles stay inside it
        assert_eq!(arrow.frame().0, [110.0 - 8.0, -5.0 - 8.0, 410.0 + 8.0, 295.0 + 8.0]);
        // turned by half a turn about its middle, every point goes round it
        let c = middle(arrow.frame().0);
        let (t, _) = turn_shape(&arrow, [c[0], c[1] + 100.0], false).unwrap();
        let Shape::Arrow { a, b, bend, .. } = &t else { unreachable!() };
        let back = |p: P| [2.0 * c[0] - p[0], 2.0 * c[1] - p[1]];
        assert!(close(*a, back([110.0, 295.0])) && close(*b, back([410.0, 95.0])));
        assert!(close(bend[0], back([260.0, -5.0])) && close(bend[1], back([310.0, 245.0])));
        // a quarter turn of the whole sheet takes them along
        let mut shapes = vec![bent(vec![[250.0, 0.0]])];
        turn_shapes(&mut shapes, true, 500.0, 400.0);
        let Shape::Arrow { a, bend, .. } = &shapes[0] else { unreachable!() };
        assert!(close(*a, [100.0, 100.0]) && close(bend[0], [400.0, 250.0]));
        // pulling an end moves only that end
        let mut arrow = bent(vec![[250.0, 0.0]]);
        resize_ends(&mut arrow, true, [450.0, 150.0]);
        assert_eq!(arrow, Shape::Arrow { a: [100.0, 300.0], b: [450.0, 150.0], color: Color32::BLACK, width: 4.0, bend: vec![[250.0, 0.0]] });
    }

    #[test]
    fn strokes_and_lines_are_turned_by_moving_their_points() {
        // a line from left to right, turned a quarter about its middle, runs from top to bottom
        let line = Shape::Line { a: [100.0, 200.0], b: [300.0, 200.0], color: Color32::BLACK, width: 4.0 };
        let (down, shown) = turn_shape(&line, [400.0, 200.0], false).unwrap();
        let Shape::Line { a, b, .. } = down else { unreachable!() };
        assert!(shown == 90.0 && close(a, [200.0, 100.0]) && close(b, [200.0, 300.0]), "{a:?} {b:?}");
        // an arrow keeps its length and its middle at any angle
        let arrow = Shape::Arrow { a: [100.0, 200.0], b: [300.0, 240.0], color: Color32::BLACK, width: 4.0, bend: vec![] };
        for to in [[250.0, 100.0], [100.0, 300.0], [50.0, 220.0]] {
            let (t, _) = turn_shape(&arrow, to, false).unwrap();
            let Shape::Arrow { a, b, .. } = t else { unreachable!() };
            assert!(((a[0] - b[0]).hypot(a[1] - b[1]) - 200f32.hypot(40.0)).abs() < 0.01);
            assert!(close([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], [200.0, 220.0]));
        }
        // a stroke goes round the middle of its frame, every point of it
        let pen = Shape::Pen { pts: vec![[100.0, 100.0], [200.0, 100.0], [200.0, 160.0]], color: Color32::BLACK, width: 6.0 };
        let (t, shown) = turn_shape(&pen, [150.0, 400.0], false).unwrap();
        let Shape::Pen { pts, .. } = &t else { unreachable!() };
        assert!(shown == 180.0 && close(pts[0], [200.0, 160.0]) && close(pts[1], [100.0, 160.0]) && close(pts[2], [100.0, 100.0]), "{pts:?}");
        // steps of fifteen
        let (_, shown) = turn_shape(&pen, [150.0 + 40.0, 130.0 - 100.0], true).unwrap();
        assert_eq!(shown, 15.0);
        // always from the shape as it was caught: a long way round ends where one step does
        let mut last = pen.clone();
        for k in 0..=360 {
            let a = (k as f32).to_radians();
            last = turn_shape(&pen, [150.0 + 200.0 * a.sin(), 130.0 - 200.0 * a.cos()], false).unwrap().0;
        }
        let Shape::Pen { pts: round, .. } = &last else { unreachable!() };
        let Shape::Pen { pts: orig, .. } = &pen else { unreachable!() };
        assert!(round.iter().zip(orig).all(|(a, b)| close(*a, *b)), "{round:?}");
        // a shape that keeps an angle gets the angle and stays between the same two points
        let (t, shown) = turn_shape(&square(0.0), [250.0, 50.0], false).unwrap();
        let Shape::Rect { a, b, angle, .. } = t else { unreachable!() };
        assert_eq!((a, b, angle, shown), ([100.0, 100.0], [200.0, 200.0], 45.0, 45.0));
        // a numbered marker is not turned
        let number = Shape::Number { pos: [50.0, 50.0], radius: 10.0, color: Color32::BLACK, fill: Color32::WHITE, border: Color32::BLACK };
        assert!(turn_shape(&number, [90.0, 50.0], false).is_none());
    }

    #[test]
    fn a_turned_picture_is_resized_along_its_own_sides() {
        let pic = picture(80, 40, |_, _| RED);
        let across = [3usize, 2, 1, 0, 2, 0, 0, 1];
        for angle in [0.0f32, 30.0, 90.0, -45.0, 135.0, 180.0] {
            let s = Shape::Image { a: [100.0, 100.0], b: [260.0, 180.0], pic: pic.clone(), src: [0.0, 0.0, 80.0, 40.0], angle };
            let (r, _) = s.frame();
            let c = middle(r);
            let handles = handle_points(r).map(|h| turned(h, c, angle));
            let corners = frame_corners(r, angle);
            for k in 0..8u8 {
                // a handle let go where it was caught changes nothing
                let mut same = s.clone();
                resize_picture(&mut same, k, handles[k as usize], true, 8.0);
                assert!((0..4).all(|i| (same.frame().0[i] - r[i]).abs() < 0.02), "{angle}° handle {k}");
                // pulled outwards in many small steps: larger, and the corner across stays
                let out = [handles[k as usize][0] - c[0], handles[k as usize][1] - c[1]];
                let mut pulled = s.clone();
                for step in 1..=40 {
                    let t = step as f32 * 0.02;
                    resize_picture(&mut pulled, k, [handles[k as usize][0] + out[0] * t, handles[k as usize][1] + out[1] * t], true, 8.0);
                }
                let pr = pulled.frame().0;
                assert!(close(frame_corners(pr, angle)[across[k as usize]], corners[across[k as usize]]), "{angle}° handle {k}");
                assert!((pr[2] - pr[0]) * (pr[3] - pr[1]) > 160.0 * 80.0 * 1.3, "{angle}° handle {k}: {pr:?}");
                assert_eq!(pulled.angle(), angle);
            }
            // a corner keeps the proportions, a side does not
            let mut wide = s.clone();
            resize_picture(&mut wide, 5, turned([r[2] + 80.0, c[1]], c, angle), true, 8.0);
            let wr = wide.frame().0;
            assert!((wr[2] - wr[0] - 240.0).abs() < 0.02 && (wr[3] - wr[1] - 80.0).abs() < 0.02, "{angle}°: {wr:?}");
        }
    }

    #[test]
    fn an_end_of_a_turned_shape_goes_to_the_pointer_and_the_other_stays() {
        for angle in [0.0f32, 30.0, 45.0, 90.0, -120.0] {
            let s = Shape::Rect { a: [100.0, 100.0], b: [260.0, 180.0], color: Color32::BLACK, width: 4.0, fill: Color32::TRANSPARENT, angle };
            let c = middle(s.frame().0);
            let ends = |s: &Shape| {
                let Shape::Rect { a, b, .. } = s else { unreachable!() };
                let c = middle(s.frame().0);
                [turned(*a, c, s.angle()), turned(*b, c, s.angle())]
            };
            let was = ends(&s);
            for second in [false, true] {
                let (pulled, kept) = if second { (1, 0) } else { (0, 1) };
                // let go where it was caught: nothing changes
                let mut same = s.clone();
                resize_ends(&mut same, second, was[pulled]);
                assert!(close(ends(&same)[0], was[0]) && close(ends(&same)[1], was[1]), "{angle}°");
                // pulled away in steps: the end is under the pointer, the other where it was
                let mut t = s.clone();
                let mut to = was[pulled];
                for _ in 0..30 {
                    to = [to[0] + 3.0, to[1] - 2.0];
                    resize_ends(&mut t, second, to);
                }
                let now = ends(&t);
                assert!(close(now[pulled], to) && close(now[kept], was[kept]), "{angle}° {second}: {now:?}");
                assert_eq!(t.angle(), angle);
            }
            let _ = c;
        }
        // a line has no angle: its end simply goes to the pointer
        let mut line = Shape::Line { a: [10.0, 10.0], b: [50.0, 10.0], color: Color32::BLACK, width: 2.0 };
        resize_ends(&mut line, true, [70.0, 40.0]);
        let Shape::Line { a, b, .. } = line else { unreachable!() };
        assert_eq!((a, b), ([10.0, 10.0], [70.0, 40.0]));
    }

    #[test]
    fn what_is_kept_of_a_turned_picture_stays_where_it_was() {
        let pic = picture(200, 100, |_, _| RED);
        // where the pixel `q` of the picture shows on the sheet
        let shows = |s: &Shape, q: P| {
            let Shape::Image { a, b, src, angle, .. } = s else { unreachable!() };
            let (kx, ky) = ((b[0] - a[0]) / (src[2] - src[0]), (b[1] - a[1]) / (src[3] - src[1]));
            turned([a[0] + (q[0] - src[0]) * kx, a[1] + (q[1] - src[1]) * ky], middle(s.frame().0), *angle)
        };
        for angle in [0.0f32, 30.0, 90.0, -45.0, 180.0] {
            // drawn at twice its size
            let s = Shape::Image { a: [100.0, 100.0], b: [500.0, 300.0], pic: pic.clone(), src: [0.0, 0.0, 200.0, 100.0], angle };
            let mut cropped = s.clone();
            crop_picture(&mut cropped, [120.0, 10.0, 190.0, 60.0]);
            for q in [[120.0, 10.0], [190.0, 60.0], [150.0, 30.0]] {
                assert!(close(shows(&cropped, q), shows(&s, q)), "{angle}°: {q:?}");
            }
            let Shape::Image { a, b, src, .. } = &cropped else { unreachable!() };
            assert_eq!((*src, cropped.angle()), ([120.0, 10.0, 190.0, 60.0], angle));
            assert!((b[0] - a[0] - 140.0).abs() < 0.01 && (b[1] - a[1] - 100.0).abs() < 0.01, "{angle}°");
            // widened again, the picture is back exactly where it was
            let mut back = cropped.clone();
            crop_picture(&mut back, [0.0, 0.0, 200.0, 100.0]);
            assert!(close(shows(&back, [0.0, 0.0]), shows(&s, [0.0, 0.0])) && close(shows(&back, [200.0, 100.0]), shows(&s, [200.0, 100.0])), "{angle}°");
        }
    }

    #[test]
    fn turned_shapes_turn_with_the_sheet_as_a_whole() {
        // a sheet 300 by 200 with a turned square, a turned oval and a turned picture
        let pic = picture(60, 30, |x, _| if x < 30 { RED } else { BLUE });
        let shapes = vec![
            Shape::Rect { a: [40.0, 40.0], b: [120.0, 100.0], color: Color32::BLACK, width: 4.0, fill: Color32::from_rgb(0, 200, 0), angle: 30.0 },
            Shape::Oval { a: [150.0, 20.0], b: [270.0, 70.0], color: Color32::BLACK, width: 4.0, fill: Color32::TRANSPARENT, angle: -20.0 },
            Shape::Image { a: [160.0, 110.0], b: [280.0, 170.0], pic, src: [0.0, 0.0, 60.0, 30.0], angle: 50.0 },
        ];
        let before = annotate(&shapes, [0, 0, 300, 200], Color32::WHITE);
        for clockwise in [true, false] {
            let mut turned_shapes = shapes.clone();
            turn_shapes(&mut turned_shapes, clockwise, 300.0, 200.0);
            let after = annotate(&turned_shapes, [0, 0, 200, 300], Color32::WHITE);
            // the same drawing as the first, turned by a quarter: edges may differ by a shade
            let mut off = 0;
            for y in 0..200u32 {
                for x in 0..300u32 {
                    let (tx, ty) = if clockwise { (199 - y, x) } else { (y, 299 - x) };
                    let (a, b) = (rgb(&before, x, y), rgb(&after, tx, ty));
                    if (0..3).any(|k| a[k].abs_diff(b[k]) > 48) {
                        off += 1;
                    }
                }
            }
            assert!(off < 120, "{clockwise}: {off} pixels differ");
        }
    }

    #[test]
    fn a_turned_shape_across_a_cut_moves_as_a_whole() {
        let img = RgbaImage::from_pixel(400, 300, Rgba(RED));
        let (mut shapes, frame) = opened(&img);
        let turned_rect = Shape::Rect { a: [100.0, 150.0], b: [300.0, 250.0], color: Color32::BLACK, width: 2.0, fill: Color32::TRANSPARENT, angle: 30.0 };
        shapes.push(turned_rect.clone());
        // a band above its middle: the middle lies beyond the band and moves up by its height
        let (out, _) = cut_out(&shapes, frame, &Cut { rows: true, from: 110.0, to: 150.0, edge: CutEdge::Straight }).unwrap();
        let Shape::Rect { a, b, angle, .. } = out.last().unwrap() else { unreachable!() };
        assert_eq!((*a, *b, *angle), ([100.0, 110.0], [300.0, 210.0], 30.0));
        // an upright one is pulled by its two points, as it was
        let Shape::Rect { angle, .. } = &mut shapes[1] else { unreachable!() };
        *angle = 0.0;
        let (out, _) = cut_out(&shapes, frame, &Cut { rows: true, from: 170.0, to: 210.0, edge: CutEdge::Straight }).unwrap();
        let Shape::Rect { a, b, .. } = out.last().unwrap() else { unreachable!() };
        assert_eq!((*a, *b), ([100.0, 150.0], [300.0, 210.0]));
    }
}
