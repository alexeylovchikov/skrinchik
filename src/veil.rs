//! The squares of a censor block, each of one colour, the mean of what is under it: shown
//! while a block is being drawn on a screenshot, and laid on the pictures of a recording.
//!
//! The squares are those the censor block of a screenshot has (see `render::pixelate` and
//! `render::pixelate_turned`): an upright block takes the whole pixels it touches, a turned
//! one the pixels whose middle lies in it, and its squares run along its own sides from its
//! top left corner. The recording has the block laid on every picture it is seen on, in the
//! window as on what is written of it.

use crate::render::{P, Shape, turned};

#[derive(Clone, Debug, PartialEq)]
pub struct Veil {
    /// The block standing upright about its middle `c`: its left, top, width and height.
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    c: P,
    /// How far it is turned, in degrees clockwise.
    angle: f32,
    /// How large a square is, and how many there are across and down.
    side: f32,
    cols: usize,
    rows: usize,
    /// Turning a place of the picture back by the angle.
    sin: f32,
    cos: f32,
}

impl Veil {
    /// The veil of a censor block on a picture `size` large; None for any other shape, and
    /// for an upright block outside the picture.
    pub fn of(shape: &Shape, size: [usize; 2]) -> Option<Veil> {
        let Shape::Censor { a, b, block, angle } = shape else { return None };
        let (mut x, mut y) = (a[0].min(b[0]), a[1].min(b[1]));
        let (mut w, mut h) = ((a[0] - b[0]).abs().max(0.5), (a[1] - b[1]).abs().max(0.5));
        let c = [x + w / 2.0, y + h / 2.0];
        if *angle == 0.0 {
            // upright, it takes every pixel of the picture it touches, and its squares start
            // at the first of them
            let [pw, ph] = size.map(|v| v as f32);
            let (l, t) = (x.floor().clamp(0.0, pw), y.floor().clamp(0.0, ph));
            let (r, b) = ((x + w).ceil().clamp(0.0, pw), (y + h).ceil().clamp(0.0, ph));
            if r <= l || b <= t {
                return None;
            }
            (x, y, w, h) = (l, t, r - l, b - t);
        }
        let side = block.max(2.0).round();
        let (cols, rows) = ((w / side).ceil().max(1.0) as usize, (h / side).ceil().max(1.0) as usize);
        let (sin, cos) = (-angle).to_radians().sin_cos();
        [x, y, w, h, *angle].iter().all(|v| v.is_finite()).then_some(Veil { x, y, w, h, c, angle: *angle, side, cols, rows, sin, cos })
    }

    /// How many squares it has.
    pub fn squares(&self) -> usize {
        self.cols * self.rows
    }

    /// The upright box of the picture it lies in: left, top, right and bottom.
    pub fn reach(&self) -> [f32; 4] {
        let corners = [[self.x, self.y], [self.x + self.w, self.y], [self.x, self.y + self.h], [self.x + self.w, self.y + self.h]].map(|p| turned(p, self.c, self.angle));
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in corners {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        [lo[0], lo[1], hi[0], hi[1]]
    }

    /// The square a place of the picture is in, if it is in the block.
    pub fn square(&self, p: P) -> Option<usize> {
        let (dx, dy) = (p[0] - self.c[0], p[1] - self.c[1]);
        let (lx, ly) = if self.angle == 0.0 { (p[0] - self.x, p[1] - self.y) } else { (self.c[0] + dx * self.cos - dy * self.sin - self.x, self.c[1] + dx * self.sin + dy * self.cos - self.y) };
        if lx < 0.0 || ly < 0.0 || lx >= self.w || ly >= self.h {
            return None;
        }
        Some(((ly / self.side) as usize).min(self.rows - 1) * self.cols + ((lx / self.side) as usize).min(self.cols - 1))
    }

    /// The corners of a square on the picture: top left, top right, bottom right, bottom
    /// left. The last squares of a row or a column end where the block does.
    pub fn corners(&self, square: usize) -> [P; 4] {
        let (col, row) = ((square % self.cols) as f32, (square / self.cols) as f32);
        let (l, t) = (self.x + col * self.side, self.y + row * self.side);
        let (r, b) = ((l + self.side).min(self.x + self.w), (t + self.side).min(self.y + self.h));
        [[l, t], [r, t], [r, b], [l, b]].map(|p| turned(p, self.c, self.angle))
    }

    /// For each pixel of a picture `width` by `height` that the block lies on, from the top
    /// left of the box it lies in (see `within`): its square, or None outside the block.
    /// `per` is how many pixels of that picture one pixel of the recording takes.
    pub fn grid(&self, width: usize, height: usize, per: [f32; 2]) -> ([usize; 4], Vec<Option<usize>>) {
        let [x0, y0, x1, y1] = self.within(width, height, per);
        let mut out = Vec::with_capacity((x1 - x0) * (y1 - y0));
        for y in y0..y1 {
            for x in x0..x1 {
                out.push(self.square([(x as f32 + 0.5) / per[0], (y as f32 + 0.5) / per[1]]));
            }
        }
        ([x0, y0, x1, y1], out)
    }

    /// The box of pixels of a picture `width` by `height` that the block lies on: left,
    /// top, right and bottom, the right and the bottom not in it.
    pub fn within(&self, width: usize, height: usize, per: [f32; 2]) -> [usize; 4] {
        let [l, t, r, b] = self.reach();
        let at = |v: f32, per: f32, most: usize| ((v * per).max(0.0) as usize).min(most);
        let up = |v: f32, per: f32, most: usize| ((v * per).ceil().max(0.0) as usize).min(most);
        [at(l, per[0], width), at(t, per[1], height), up(r, per[0], width), up(b, per[1], height)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Veil {
        fn of_test(shape: &Shape) -> Option<Veil> {
            Veil::of(shape, [100, 100])
        }
    }

    fn censor(a: P, b: P, block: f32, angle: f32) -> Shape {
        Shape::Censor { a, b, block, angle }
    }

    /// The squares of the block, as `render` makes them on a picture of numbered pixels:
    /// pixels of one square come out alike, of two squares not.
    fn rendered(shape: &Shape, w: u32, h: u32) -> Vec<[u8; 4]> {
        let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
        for (i, p) in pm.data_mut().chunks_exact_mut(4).enumerate() {
            // a colour of its own for every pixel, solid
            p.copy_from_slice(&[(i % 251) as u8, (i / 251 % 251) as u8, (i * 7 % 253) as u8, 255]);
        }
        crate::render::draw_shape(&mut pm, shape, 1);
        pm.data().chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]).collect()
    }

    /// Whether the squares of the veil are the squares `render` makes: two pixels are in one
    /// square of the veil exactly when they came out alike there, and a pixel outside the
    /// veil is as it was.
    fn same_squares(shape: &Shape, w: usize, h: usize) {
        let veil = Veil::of(shape, [w, h]).unwrap();
        let after = rendered(shape, w as u32, h as u32);
        let ([x0, y0, x1, y1], grid) = veil.grid(w, h, [1.0, 1.0]);
        let square = |x: usize, y: usize| if (x0..x1).contains(&x) && (y0..y1).contains(&y) { grid[(y - y0) * (x1 - x0) + x - x0] } else { None };
        let mut colour: std::collections::HashMap<usize, [u8; 4]> = Default::default();
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let own = [(i % 251) as u8, (i / 251 % 251) as u8, (i * 7 % 253) as u8, 255];
                match square(x, y) {
                    None => assert_eq!(after[i], own, "{shape:?}: at {x}, {y} outside the veil"),
                    Some(k) => assert_eq!(*colour.entry(k).or_insert(after[i]), after[i], "{shape:?}: at {x}, {y} in square {k}"),
                }
            }
        }
        // and two squares are two colours
        let mut colours: Vec<[u8; 4]> = colour.values().copied().collect();
        let n = colours.len();
        colours.sort_unstable();
        colours.dedup();
        assert_eq!(colours.len(), n, "{shape:?}");
    }

    #[test]
    fn the_squares_are_those_of_a_censor_block_on_a_screenshot() {
        same_squares(&censor([10.3, 7.6], [70.2, 41.1], 9.0, 0.0), 90, 60);
        same_squares(&censor([70.0, 50.0], [12.0, 4.0], 12.0, 0.0), 90, 60);
        // over the edge of the picture
        same_squares(&censor([-10.0, 40.0], [30.0, 80.0], 8.0, 0.0), 90, 60);
        // turned
        same_squares(&censor([20.0, 15.0], [70.0, 45.0], 10.0, 30.0), 90, 60);
        same_squares(&censor([20.0, 15.0], [64.0, 45.0], 7.0, -120.0), 90, 60);
    }

    #[test]
    fn a_square_has_its_corners_where_its_pixels_are() {
        let veil = Veil::of_test(&censor([10.0, 10.0], [41.0, 30.0], 10.0, 0.0)).unwrap();
        assert_eq!((veil.cols, veil.rows, veil.squares()), (4, 2, 8));
        assert_eq!(veil.corners(0), [[10.0, 10.0], [20.0, 10.0], [20.0, 20.0], [10.0, 20.0]]);
        // the last of a row ends with the block
        assert_eq!(veil.corners(7), [[40.0, 20.0], [41.0, 20.0], [41.0, 30.0], [40.0, 30.0]]);
        assert_eq!(veil.square([15.0, 15.0]), Some(0));
        assert_eq!(veil.square([40.5, 25.0]), Some(7));
        assert_eq!(veil.square([41.5, 25.0]), None);
        // turned a quarter, the first square is at the top right
        let turned = Veil::of_test(&censor([0.0, 0.0], [20.0, 20.0], 10.0, 90.0)).unwrap();
        let first = turned.corners(0);
        assert!((first[0][0] - 20.0).abs() < 1e-4 && first[0][1].abs() < 1e-4, "{first:?}");
        assert_eq!(turned.square([15.0, 5.0]), Some(0));
        assert_eq!(turned.square([15.0, 15.0]), Some(1));
        // a picture shown at half its size has half as many pixels in the box
        let ([x0, y0, x1, y1], grid) = veil.grid(100, 100, [0.5, 0.5]);
        assert_eq!([x0, y0, x1, y1], [5, 5, 21, 15]);
        assert_eq!(grid.len(), 16 * 10);
        // nothing else is a veil
        assert!(Veil::of_test(&Shape::Rect { a: [0.0, 0.0], b: [5.0, 5.0], color: egui::Color32::RED, width: 2.0, fill: egui::Color32::TRANSPARENT, angle: 0.0 }).is_none());
    }
}
