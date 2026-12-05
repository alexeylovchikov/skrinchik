//! Healing: filling a part of a picture from what is around it, so that what was there goes
//! and no seam shows. The method is Alexandru Telea's ("An Image Inpainting Technique Based
//! on the Fast Marching Method", 2004): the hole is filled from its edge inwards, one ring of
//! pixels after another, and every pixel is made from the known pixels near it, weighed by
//! how close they are, how much they lie in the direction the edge moves, and how near the
//! edge they are; each one carries its colour on along its own slope.
//!
//! It removes thin and small things well (a line, a scratch, a wire, a pointer, the arm of
//! a pair of glasses) on skin, sky or a plain background. A wide hole on a texture comes out
//! smooth and blurred: the method does not copy texture from elsewhere.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

const KNOWN: u8 = 0;
const BAND: u8 = 1;
const INSIDE: u8 = 2;
const FAR: f32 = 1.0e6;

/// A pixel waiting in the band, the nearest to the edge first.
#[derive(PartialEq)]
struct Next {
    t: f32,
    i: usize,
}

impl Eq for Next {}

impl Ord for Next {
    fn cmp(&self, other: &Self) -> Ordering {
        // BinaryHeap pops the largest: the smaller distance has to come out first
        other.t.partial_cmp(&self.t).unwrap_or(Ordering::Equal).then(other.i.cmp(&self.i))
    }
}

impl PartialOrd for Next {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Fills the pixels of `px` (`w` by `h`, four bytes each) where `hole` is true, from the
/// pixels around them within `radius`. The four bytes are treated alike, so premultiplied
/// RGBA works as well as plain. Pixels of the hole that no known pixel reaches are left as
/// they were.
pub fn inpaint(px: &mut [u8], w: usize, h: usize, hole: &[bool], radius: f32) {
    assert_eq!(px.len(), w * h * 4);
    assert_eq!(hole.len(), w * h);
    if w == 0 || h == 0 {
        return;
    }
    let mut flag: Vec<u8> = hole.iter().map(|&m| if m { INSIDE } else { KNOWN }).collect();
    let mut t: Vec<f32> = hole.iter().map(|&m| if m { FAR } else { 0.0 }).collect();
    let mut heap = BinaryHeap::new();
    let neighbours = |i: usize| {
        let (x, y) = (i % w, i / w);
        [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)]
    };
    // the band: known pixels next to the hole
    for i in 0..w * h {
        if flag[i] == KNOWN && neighbours(i).into_iter().flatten().any(|n| flag[n] == INSIDE) {
            flag[i] = BAND;
            heap.push(Next { t: 0.0, i });
        }
    }
    // the colour of each pixel as a float, so that filled pixels carry no rounding on
    let mut img: Vec<f32> = px.iter().map(|&b| b as f32).collect();
    let r = radius.max(1.0);
    let ri = r.ceil() as isize;
    while let Some(Next { i, .. }) = heap.pop() {
        if flag[i] == KNOWN {
            continue;
        }
        flag[i] = KNOWN;
        for n in neighbours(i).into_iter().flatten() {
            if flag[n] == KNOWN {
                continue;
            }
            let (nx, ny) = (n % w, n / w);
            let at = |x: isize, y: isize| -> Option<usize> { (x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h).then(|| y as usize * w + x as usize) };
            let (x, y) = (nx as isize, ny as isize);
            let pair = |a: Option<usize>, b: Option<usize>| solve(a, b, &flag, &t);
            let d = pair(at(x, y - 1), at(x - 1, y)).min(pair(at(x, y + 1), at(x - 1, y))).min(pair(at(x, y - 1), at(x + 1, y))).min(pair(at(x, y + 1), at(x + 1, y)));
            t[n] = d;
            if flag[n] == INSIDE {
                fill(&mut img, w, h, n, &flag, &t, r, ri);
                flag[n] = BAND;
            }
            heap.push(Next { t: d, i: n });
        }
    }
    for (i, &m) in hole.iter().enumerate() {
        if m && t[i] < FAR {
            for c in 0..4 {
                px[i * 4 + c] = img[i * 4 + c].round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// The distance from the edge at a pixel whose neighbours `a` (above or below) and `b` (left
/// or right) are as given: the eikonal equation solved for the two.
fn solve(a: Option<usize>, b: Option<usize>, flag: &[u8], t: &[f32]) -> f32 {
    let known = |p: Option<usize>| p.filter(|&p| flag[p] != INSIDE).map(|p| t[p]);
    match (known(a), known(b)) {
        (Some(t1), Some(t2)) => {
            let d = 2.0 - (t1 - t2) * (t1 - t2);
            if d > 0.0 {
                let r = d.sqrt();
                let s = (t1 + t2 - r) / 2.0;
                if s >= t1 && s >= t2 {
                    return s;
                }
                let s = s + r;
                if s >= t1 && s >= t2 {
                    return s;
                }
            }
            1.0 + t1.min(t2)
        }
        (Some(t1), None) => 1.0 + t1,
        (None, Some(t2)) => 1.0 + t2,
        (None, None) => FAR,
    }
}

/// Makes the colour of pixel `n` from the known pixels within `r` of it.
#[allow(clippy::too_many_arguments)]
fn fill(img: &mut [f32], w: usize, h: usize, n: usize, flag: &[u8], t: &[f32], r: f32, ri: isize) {
    let (x, y) = ((n % w) as isize, (n / w) as isize);
    let at = |x: isize, y: isize| -> Option<usize> { (x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h).then(|| y as usize * w + x as usize) };
    let known = |p: Option<usize>| p.filter(|&p| flag[p] != INSIDE);
    // the direction the edge moves in at this pixel
    let slope = |a: Option<usize>, b: Option<usize>, here: f32| match (known(a), known(b)) {
        (Some(a), Some(b)) => (t[b] - t[a]) * 0.5,
        (Some(a), None) => here - t[a],
        (None, Some(b)) => t[b] - here,
        (None, None) => 0.0,
    };
    let tn = t[n];
    let (gtx, gty) = (slope(at(x - 1, y), at(x + 1, y), tn), slope(at(x, y - 1), at(x, y + 1), tn));
    let mut sum = [0.0f32; 4];
    let mut weights = 0.0f32;
    for dy in -ri..=ri {
        for dx in -ri..=ri {
            let Some(q) = known(at(x + dx, y + dy)) else { continue };
            let (rx, ry) = (-dx as f32, -dy as f32);
            let len2 = rx * rx + ry * ry;
            if len2 == 0.0 || len2 > r * r {
                continue;
            }
            let along = {
                let d = (rx * gtx + ry * gty) / len2.sqrt();
                if d.abs() <= 0.01 { 1.0e-6 } else { d.abs() }
            };
            let near = 1.0 / len2;
            let level = 1.0 / (1.0 + (t[q] - tn).abs());
            let wgt = along * near * level;
            let (qx, qy) = ((q % w) as isize, (q / w) as isize);
            // the colour of q carried on to n along its own slope, where its neighbours on
            // both sides are known
            for (c, s) in sum.iter_mut().enumerate() {
                let v = img[q * 4 + c];
                let grad = |a: Option<usize>, b: Option<usize>| match (known(a), known(b)) {
                    (Some(a), Some(b)) => (img[b * 4 + c] - img[a * 4 + c]) * 0.5,
                    _ => 0.0,
                };
                let (gx, gy) = (grad(at(qx - 1, qy), at(qx + 1, qy)), grad(at(qx, qy - 1), at(qx, qy + 1)));
                *s += wgt * (v + gx * rx + gy * ry);
            }
            weights += wgt;
        }
    }
    if weights > 0.0 {
        for c in 0..4 {
            img[n * 4 + c] = (sum[c] / weights).clamp(0.0, 255.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 4]) -> Vec<u8> {
        (0..w * h).flat_map(|i| f(i % w, i / w)).collect()
    }

    #[test]
    fn a_line_across_a_plain_area_goes() {
        let (w, h) = (40, 30);
        let skin = [230, 180, 150, 255];
        let mut px = picture(w, h, |_, y| if (14..17).contains(&y) { [20, 20, 20, 255] } else { skin });
        let hole: Vec<bool> = (0..w * h).map(|i| (13..18).contains(&(i / w))).collect();
        inpaint(&mut px, w, h, &hole, 5.0);
        for (i, p) in px.chunks_exact(4).enumerate() {
            for c in 0..4 {
                assert!(p[c].abs_diff(skin[c]) <= 1, "pixel {} {}: {p:?}", i % w, i / w);
            }
        }
    }

    #[test]
    fn a_hole_between_two_colours_is_filled_from_both_sides() {
        // left half dark, right half light, a square hole across the border between them
        let (w, h) = (40, 40);
        let mut px = picture(w, h, |x, _| if x < 20 { [40, 40, 40, 255] } else { [220, 220, 220, 255] });
        let hole: Vec<bool> = (0..w * h).map(|i| (14..26).contains(&(i % w)) && (14..26).contains(&(i / w))).collect();
        inpaint(&mut px, w, h, &hole, 5.0);
        let at = |x: usize, y: usize| px[(y * w + x) * 4];
        // near each side of the hole, the colour of that side
        assert!(at(15, 20) < 90, "left inside: {}", at(15, 20));
        assert!(at(24, 20) > 170, "right inside: {}", at(24, 20));
        // and the pixels outside the hole are untouched
        assert_eq!(at(10, 20), 40);
        assert_eq!(at(30, 20), 220);
    }

    #[test]
    fn a_hole_with_nothing_known_around_it_is_left_as_it_was() {
        let (w, h) = (8, 8);
        let mut px = picture(w, h, |x, y| [x as u8, y as u8, 7, 255]);
        let before = px.clone();
        inpaint(&mut px, w, h, &vec![true; w * h], 5.0);
        assert_eq!(px, before);
    }
}
