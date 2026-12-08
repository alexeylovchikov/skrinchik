//! What is drawn over a recording, laid on its pictures as they are written to a new file.
//!
//! The drawing comes as a picture of the recording's size, clear where nothing is drawn. It is
//! laid on a picture of the recording as that picture is handed to the encoder, brightness and
//! colour apart, so the picture is never turned into red, green and blue and back: what the
//! drawing does not touch stays to the last bit what it was.

use crate::codec::Yuv;
use crate::veil::Veil;

/// A drawing made ready to be laid on pictures: for the box of the picture that it touches,
/// how much of the picture stays under each pixel and what the drawing adds to it.
pub struct Layer {
    /// The box, in pixels of the picture; every side of it is even.
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    /// For each pixel of the box, how much of the picture's brightness stays (of 255), and
    /// the brightness the drawing adds.
    stays: Vec<u8>,
    adds: Vec<u8>,
    /// The same for the colour, which a picture holds once for every four pixels.
    stays_c: Vec<u8>,
    adds_u: Vec<u8>,
    adds_v: Vec<u8>,
    /// The censor blocks among what is drawn: they hide the picture under them, before the
    /// drawing is laid on it.
    veils: Vec<Veil>,
}

impl Layer {
    /// The drawing `rgba`, `width` by `height` pixels of four bytes, the colours already
    /// multiplied by how solid the pixel is (as tiny-skia holds them). `None` when nothing
    /// is drawn at all.
    pub fn new(rgba: &[u8], width: usize, height: usize) -> Option<Layer> {
        if rgba.len() < width * height * 4 {
            return None;
        }
        // a picture of the recording has even sides; a column or a line too many is left out
        let (width, height, stride) = (width & !1, height & !1, width * 4);
        let solid = |x: usize, y: usize| rgba[y * stride + x * 4 + 3] > 0;
        let top = (0..height).find(|&y| (0..width).any(|x| solid(x, y)))?;
        let bottom = (top..height).rev().find(|&y| (0..width).any(|x| solid(x, y))).unwrap_or(top);
        let left = (0..width).find(|&x| (top..=bottom).any(|y| solid(x, y))).unwrap_or(0);
        let right = (left..width).rev().find(|&x| (top..=bottom).any(|y| solid(x, y))).unwrap_or(left);
        let (x, y) = (left & !1, top & !1);
        let (w, h) = ((right + 2 & !1) - x, (bottom + 2 & !1) - y);
        let mut l = Layer { x, y, w, h, stays: vec![255; w * h], adds: vec![0; w * h], stays_c: vec![255; w * h / 4], adds_u: vec![0; w * h / 4], adds_v: vec![0; w * h / 4], veils: Vec::new() };
        // the colours of HD video (BT.709) in the narrow range, as the recorder makes them;
        // the black of that range (16, and 128 for no colour) counts for as much of a pixel
        // as the drawing covers of it
        for row in (0..h).step_by(2) {
            for col in (0..w).step_by(2) {
                let (mut sr, mut sg, mut sb, mut sa) = (0i64, 0i64, 0i64, 0i64);
                for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                    let p = &rgba[(y + row + dy) * stride + (x + col + dx) * 4..][..4];
                    let (r, g, b, a) = (p[0] as i64, p[1] as i64, p[2] as i64, p[3] as i64);
                    let i = (row + dy) * w + col + dx;
                    l.stays[i] = 255 - a as u8;
                    l.adds[i] = ((11967 * r + 40253 * g + 4064 * b + (a * (16 << 16) + 127) / 255 + 32768) >> 16).clamp(0, 255) as u8;
                    sr += r;
                    sg += g;
                    sb += b;
                    sa += a;
                }
                let i = row / 2 * (w / 2) + col / 2;
                let grey = (sa * (128 << 18) + 510) / 1020;
                l.stays_c[i] = 255 - ((sa + 2) / 4) as u8;
                l.adds_u[i] = ((-6596 * sr - 22188 * sg + 28784 * sb + grey + (1 << 17)) >> 18).clamp(0, 255) as u8;
                l.adds_v[i] = ((28784 * sr - 26144 * sg - 2640 * sb + grey + (1 << 17)) >> 18).clamp(0, 255) as u8;
            }
        }
        Some(l)
    }

    /// The drawing (None if nothing is drawn but censor blocks), with the censor blocks
    /// `veils` that hide the picture under it. None when there is neither.
    pub fn with_veils(drawing: Option<Layer>, veils: Vec<Veil>) -> Option<Layer> {
        if veils.is_empty() {
            return drawing;
        }
        let empty = || Layer { x: 0, y: 0, w: 0, h: 0, stays: Vec::new(), adds: Vec::new(), stays_c: Vec::new(), adds_u: Vec::new(), adds_v: Vec::new(), veils: Vec::new() };
        Some(Layer { veils, ..drawing.unwrap_or_else(empty) })
    }

    /// Lays the drawing on a picture, after the censor blocks among it have hidden what is
    /// under them. A picture smaller than the drawing takes the part of it that it has room
    /// for.
    pub fn lay(&self, yuv: &mut Yuv) {
        for veil in &self.veils {
            hide(yuv, veil);
        }
        self.lay_at(yuv, 0, 0);
    }

    /// Lays the drawing on a picture `dx` to the right of and `dy` below its own place (to
    /// the left and above if less than nothing), by even numbers of pixels. What comes to
    /// lie outside the picture is left out.
    pub fn lay_at(&self, yuv: &mut Yuv, dx: isize, dy: isize) {
        let (width, height) = (yuv.width, yuv.height);
        let (y_len, c_len) = (width * height, width / 2 * (height / 2));
        if yuv.data.len() < y_len + 2 * c_len || dx % 2 != 0 || dy % 2 != 0 {
            return;
        }
        // the part of the box that lies in the picture: where it starts in the box, where
        // in the picture, and how much of it there is
        let part = |at: usize, len: usize, by: isize, room: usize| {
            let start = at as isize + by;
            let skip = (-start).max(0) as usize;
            let to = (start + skip as isize) as usize;
            (skip < len && to < room).then(|| (skip, to, (len - skip).min(room - to) & !1))
        };
        let (Some((sx, x, w)), Some((sy, y, h))) = (part(self.x, self.w, dx, width & !1), part(self.y, self.h, dy, height & !1)) else {
            return;
        };
        let mix = |under: &mut u8, stays: u8, adds: u8| *under = ((*under as u32 * stays as u32 + 127) / 255 + adds as u32).min(255) as u8;
        let (ys, cs) = yuv.data.split_at_mut(y_len);
        for row in 0..h {
            let under = &mut ys[(y + row) * width + x..][..w];
            let i = (sy + row) * self.w + sx;
            for (col, under) in under.iter_mut().enumerate() {
                mix(under, self.stays[i + col], self.adds[i + col]);
            }
        }
        let (us, vs) = cs.split_at_mut(c_len);
        for row in 0..h / 2 {
            let at = (y / 2 + row) * (width / 2) + x / 2;
            for col in 0..w / 2 {
                let i = (sy / 2 + row) * (self.w / 2) + sx / 2 + col;
                mix(&mut us[at + col], self.stays_c[i], self.adds_u[i]);
                mix(&mut vs[at + col], self.stays_c[i], self.adds_v[i]);
            }
        }
    }
}

/// Makes each square of the censor block on a picture one colour, the mean of what is under
/// it: the brightness of its pixels, and the colour of the groups of four pixels whose middle
/// is in it. What is outside the block stays to the last bit what it was.
fn hide(yuv: &mut Yuv, veil: &Veil) {
    let (width, height) = (yuv.width, yuv.height);
    let (y_len, c_len) = (width * height, width / 2 * (height / 2));
    if yuv.data.len() < y_len + 2 * c_len || width < 2 || height < 2 {
        return;
    }
    let n = veil.squares();
    let (ys, cs) = yuv.data.split_at_mut(y_len);
    let (us, vs) = cs.split_at_mut(c_len);
    // the brightness
    let ([x0, y0, x1, _], grid) = veil.grid(width, height, [1.0, 1.0]);
    let mut sums = vec![(0u32, 0u32); n];
    let wide = x1 - x0;
    for (i, square) in grid.iter().enumerate() {
        if let Some(k) = square {
            let v = ys[(y0 + i / wide) * width + x0 + i % wide];
            sums[*k] = (sums[*k].0 + v as u32, sums[*k].1 + 1);
        }
    }
    for (i, square) in grid.iter().enumerate() {
        if let Some(k) = square {
            let (sum, count) = sums[*k];
            ys[(y0 + i / wide) * width + x0 + i % wide] = ((sum + count / 2) / count.max(1)) as u8;
        }
    }
    // and the colour, held once for four pixels: a picture of half the size each way
    let (cw, ch) = (width / 2, height / 2);
    let ([x0, y0, x1, _], grid) = veil.grid(cw, ch, [0.5, 0.5]);
    let mut sums = vec![(0u32, 0u32, 0u32); n];
    let wide = x1 - x0;
    for (i, square) in grid.iter().enumerate() {
        if let Some(k) = square {
            let at = (y0 + i / wide) * cw + x0 + i % wide;
            let s = &mut sums[*k];
            *s = (s.0 + us[at] as u32, s.1 + vs[at] as u32, s.2 + 1);
        }
    }
    for (i, square) in grid.iter().enumerate() {
        if let Some(k) = square {
            let (u, v, count) = sums[*k];
            let at = (y0 + i / wide) * cw + x0 + i % wide;
            us[at] = ((u + count / 2) / count.max(1)) as u8;
            vs[at] = ((v + count / 2) / count.max(1)) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::convert;

    /// A picture of one colour, as the encoder takes it.
    fn picture(w: usize, h: usize, rgb: [u8; 3]) -> Yuv {
        let mut yuv = Yuv::default();
        let data: Vec<u8> = (0..w * h).flat_map(|_| [rgb[0], rgb[1], rgb[2], 255]).collect();
        convert(&data, w, h, w * 4, false, (w, h, 1), &mut yuv);
        yuv
    }

    /// A drawing with the box from `(x0, y0)` up to `(x1, y1)` filled with a colour that is
    /// `a` of 255 solid.
    fn drawn(w: usize, h: usize, (x0, y0, x1, y1): (usize, usize, usize, usize), rgb: [u8; 3], a: u8) -> Vec<u8> {
        let mut out = vec![0u8; w * h * 4];
        for y in y0..y1 {
            for x in x0..x1 {
                let p = &mut out[(y * w + x) * 4..][..4];
                for k in 0..3 {
                    p[k] = ((rgb[k] as u32 * a as u32 + 127) / 255) as u8;
                }
                p[3] = a;
            }
        }
        out
    }

    #[test]
    fn a_censor_block_hides_the_picture_under_it_and_what_is_drawn_lies_over_it() {
        // stripes of black and white a pixel wide, and green at the right
        let (w, h) = (40, 20);
        let data: Vec<u8> = (0..w * h).flat_map(|i| if i % w >= 30 { [0, 200, 0, 255] } else if i % 2 == 0 { [0, 0, 0, 255] } else { [255, 255, 255, 255] }).collect();
        let mut yuv = Yuv::default();
        convert(&data, w, h, w * 4, false, (w, h, 1), &mut yuv);
        let before = yuv.data.clone();
        // a block over the stripes and into the green, squares of eight; and a red box
        // drawn after it at its top left
        let block = crate::render::Shape::Censor { a: [4.0, 4.0], b: [36.0, 16.0], block: 8.0, angle: 0.0 };
        let veils = vec![Veil::of(&block, [w, h]).unwrap()];
        let layer = Layer::with_veils(Layer::new(&drawn(w, h, (4, 4, 6, 6), [255, 0, 0], 255), w, h), veils.clone()).unwrap();
        layer.lay(&mut yuv);
        let luma = |yuv: &Yuv, x: usize, y: usize| yuv.data[y * w + x];
        // the stripes under it are grey, alike all over a square
        for (x, y) in [(6, 8), (7, 8), (11, 11), (19, 15), (20, 4)] {
            assert!(luma(&yuv, x, y).abs_diff(126) <= 2, "at {x}, {y}: {}", luma(&yuv, x, y));
        }
        assert_eq!(luma(&yuv, 8, 4), luma(&yuv, 15, 11));
        // the last square takes in two stripes and the green: it is between them, all of it
        assert!(luma(&yuv, 28, 8) != luma(&yuv, 20, 8) && luma(&yuv, 28, 8) != before[8 * w + 32]);
        assert_eq!(luma(&yuv, 33, 8), luma(&yuv, 28, 8));
        // the red box is solid over it
        assert_eq!(luma(&yuv, 4, 4), picture(2, 2, [255, 0, 0]).data[0]);
        // outside the block nothing changed, to the last bit
        for y in 0..h {
            for x in 0..w {
                if !(4..36).contains(&x) || !(4..16).contains(&y) {
                    assert_eq!(luma(&yuv, x, y), before[y * w + x], "at {x}, {y}");
                }
            }
        }
        let c = w * h;
        for y in 0..h / 2 {
            for x in 0..w / 2 {
                if !(2..18).contains(&x) || !(2..8).contains(&y) {
                    assert_eq!(yuv.data[c + y * (w / 2) + x], before[c + y * (w / 2) + x], "colour at {x}, {y}");
                }
            }
        }
        // a block alone, with nothing else drawn, is a layer of its own
        assert!(Layer::with_veils(None, veils).is_some());
        assert!(Layer::with_veils(None, Vec::new()).is_none());
    }

    #[test]
    fn a_solid_drawing_takes_the_place_of_the_picture_under_it() {
        let (w, h) = (32, 16);
        let mut yuv = picture(w, h, [90, 90, 90]);
        let before = yuv.data.clone();
        let red = [0xe0, 0x1b, 0x24];
        Layer::new(&drawn(w, h, (8, 4, 20, 10), red, 255), w, h).unwrap().lay(&mut yuv);
        let want = picture(w, h, red);
        for y in 0..h {
            for x in 0..w {
                let (i, c) = (y * w + x, w * h + y / 2 * (w / 2) + x / 2);
                let inside = (8..20).contains(&x) && (4..10).contains(&y);
                let from = if inside { &want.data } else { &before };
                assert_eq!((yuv.data[i], yuv.data[c], yuv.data[c + w * h / 4]), (from[i], from[c], from[c + w * h / 4]), "at {x}, {y}");
            }
        }
    }

    #[test]
    fn a_see_through_drawing_is_mixed_with_the_picture() {
        let (w, h) = (16, 16);
        let (under, over, a) = ([40u8, 120, 200], [0xf6u8, 0xd3, 0x2d], 102u32);
        let mut yuv = picture(w, h, under);
        Layer::new(&drawn(w, h, (0, 0, w, h), over, a as u8), w, h).unwrap().lay(&mut yuv);
        let mixed: Vec<u8> = (0..3).map(|k| ((over[k] as u32 * a + under[k] as u32 * (255 - a) + 127) / 255) as u8).collect();
        let want = picture(w, h, [mixed[0], mixed[1], mixed[2]]);
        for (i, (got, want)) in yuv.data.iter().zip(&want.data).enumerate() {
            assert!(got.abs_diff(*want) <= 2, "byte {i}: {got}, not {want}");
        }
    }

    #[test]
    fn what_the_drawing_does_not_touch_stays_as_it_was() {
        let (w, h) = (16, 12);
        let mut yuv = picture(w, h, [200, 60, 30]);
        let before = yuv.data.clone();
        // one pixel, at an odd place: its three neighbours in the box of four are clear
        let layer = Layer::new(&drawn(w, h, (5, 7, 6, 8), [255, 255, 255], 255), w, h).unwrap();
        assert_eq!((layer.x, layer.y, layer.w, layer.h), (4, 6, 2, 2));
        layer.lay(&mut yuv);
        let changed: Vec<usize> = (0..yuv.data.len()).filter(|i| yuv.data[*i] != before[*i]).collect();
        // its brightness, and the colour of the four it is one of
        assert_eq!(changed, [7 * w + 5, w * h + 3 * (w / 2) + 2, w * h + w * h / 4 + 3 * (w / 2) + 2]);
        assert_eq!(yuv.data[7 * w + 5], 235);
        // a quarter of the way from the colour under it to no colour
        let (u, v) = (before[w * h + 3 * (w / 2) + 2] as i32, before[w * h + w * h / 4 + 3 * (w / 2) + 2] as i32);
        assert!((yuv.data[changed[1]] as i32 - (u * 3 + 128) / 4).abs() <= 1 && (yuv.data[changed[2]] as i32 - (v * 3 + 128) / 4).abs() <= 1);
        // nothing drawn is no layer; a drawing larger than the picture is laid as far as it goes
        assert!(Layer::new(&vec![0; w * h * 4], w, h).is_none());
        assert!(Layer::new(&[0; 8], w, h).is_none());
        let mut small = picture(8, 8, [10, 10, 10]);
        Layer::new(&drawn(w, h, (2, 2, 16, 12), [255, 255, 255], 255), w, h).unwrap().lay(&mut small);
        assert_eq!((small.data[0], small.data[2 * 8 + 2], small.data[7 * 8 + 7]), (picture(8, 8, [10, 10, 10]).data[0], 235, 235));
    }

    #[test]
    fn a_drawing_is_laid_at_another_place_as_far_as_it_lies_in_the_picture() {
        let (w, h) = (16, 12);
        let white = [255, 255, 255];
        // a box of four by four pixels at (4, 4)
        let layer = Layer::new(&drawn(w, h, (4, 4, 8, 8), white, 255), w, h).unwrap();
        let lit = |dx: isize, dy: isize| {
            let mut yuv = picture(w, h, [200, 60, 30]);
            layer.lay_at(&mut yuv, dx, dy);
            let ys: Vec<(usize, usize)> = (0..w * h).filter(|i| yuv.data[*i] == 235).map(|i| (i % w, i / w)).collect();
            let cs = (0..w * h / 4).filter(|i| yuv.data[w * h + i] == 128 && yuv.data[w * h + w * h / 4 + i] == 128).count();
            (ys.first().copied(), ys.last().copied(), ys.len(), cs)
        };
        assert_eq!(lit(0, 0), (Some((4, 4)), Some((7, 7)), 16, 4));
        assert_eq!(lit(6, 2), (Some((10, 6)), Some((13, 9)), 16, 4));
        // over the edges: only what is in the picture, on every side
        assert_eq!(lit(-6, -6), (Some((0, 0)), Some((1, 1)), 4, 1));
        assert_eq!(lit(10, 6), (Some((14, 10)), Some((15, 11)), 4, 1));
        assert_eq!(lit(-8, 0), (None, None, 0, 0));
        assert_eq!(lit(0, 8), (None, None, 0, 0));
        // an odd step would set the colours beside the brightness: it is not taken
        assert_eq!(lit(1, 0), (None, None, 0, 0));
    }
}
