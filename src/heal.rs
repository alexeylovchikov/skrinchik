//! Healing: filling a part of a picture from what is around it, so that what was there goes
//! and no seam shows. The method is Alexandru Telea's ("An Image Inpainting Technique Based
//! on the Fast Marching Method", 2004): the hole is filled from its edge inwards, one ring of
//! pixels after another, and every pixel is made from the known pixels near it, weighed by
//! how close they are, how much they lie in the direction the edge moves, and how near the
//! edge they are; each one carries its colour on along its own slope.
//!
//! That fill is smooth: it has the colours of what is around, but not its grain. `heal` then
//! lays texture over it with PatchMatch (Barnes, Shechtman, Finkelstein and Goldman, 2009),
//! the way Wexler, Shechtman and Irani fill holes (2007): every small square of the hole
//! looks for the square of the picture around that is most like it, and each pixel of the
//! hole becomes what the squares over it found there; this is done a few times over, each
//! time with the hole as it came out of the last.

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

/// Fills the pixels of `px` where `hole` is true as `inpaint` does, then gives them the grain
/// of the picture around with `synthesize`.
pub fn heal(px: &mut [u8], w: usize, h: usize, hole: &[bool], radius: f32) {
    inpaint(px, w, h, hole, radius);
    synthesize(px, w, h, hole);
}

/// Half the side of the squares compared: they are 7 by 7.
const HALF: isize = 3;
/// How many times the hole is made anew from the squares found, and how many times the
/// squares are looked for between two of those.
const ROUNDS: usize = 5;
const SEARCHES: usize = 2;

/// The squares of the hole made like squares of the picture outside it (see the module). The
/// hole is expected to be filled already, roughly: the squares are first compared with that.
/// Nothing changes when the picture has no whole square outside the hole.
pub fn synthesize(px: &mut [u8], w: usize, h: usize, hole: &[bool]) {
    assert_eq!(px.len(), w * h * 4);
    assert_eq!(hole.len(), w * h);
    let (wi, hi) = (w as isize, h as isize);
    if !hole.iter().any(|&m| m) || wi <= 2 * HALF || hi <= 2 * HALF {
        return;
    }
    // how many hole pixels lie up and left of each place, to tell a whole square quickly
    let mut sum = vec![0u32; (w + 1) * (h + 1)];
    for y in 0..h {
        for x in 0..w {
            sum[(y + 1) * (w + 1) + x + 1] = hole[y * w + x] as u32 + sum[y * (w + 1) + x + 1] + sum[(y + 1) * (w + 1) + x] - sum[y * (w + 1) + x];
        }
    }
    let holes_in = |x0: isize, y0: isize, x1: isize, y1: isize| {
        let (x0, y0, x1, y1) = (x0.max(0) as usize, y0.max(0) as usize, (x1 + 1).min(wi) as usize, (y1 + 1).min(hi) as usize);
        sum[y1 * (w + 1) + x1] + sum[y0 * (w + 1) + x0] - sum[y0 * (w + 1) + x1] - sum[y1 * (w + 1) + x0]
    };
    // a square may be copied from where it lies whole in the picture and has no hole in it
    let source: Vec<bool> = (0..w * h)
        .map(|i| {
            let (x, y) = ((i % w) as isize, (i / w) as isize);
            x >= HALF && y >= HALF && x + HALF < wi && y + HALF < hi && holes_in(x - HALF, y - HALF, x + HALF, y + HALF) == 0
        })
        .collect();
    let sources: Vec<usize> = (0..w * h).filter(|&i| source[i]).collect();
    if sources.is_empty() {
        return;
    }
    // the squares to be made: every one with a pixel of the hole in it
    let targets: Vec<usize> = (0..w * h)
        .filter(|&i| {
            let (x, y) = ((i % w) as isize, (i / w) as isize);
            holes_in(x - HALF, y - HALF, x + HALF, y + HALF) > 0
        })
        .collect();
    let mut slot = vec![u32::MAX; w * h];
    for (k, &p) in targets.iter().enumerate() {
        slot[p] = k as u32;
    }
    let mut img: Vec<f32> = px.iter().map(|&b| b as f32).collect();
    // the same picture heals the same way every time it is drawn
    let mut seed = 0x9E37_79B9_7F4A_7C15u64 ^ ((w as u64) << 32) ^ h as u64;
    let mut rand = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    // how unlike the square at p is the square at q, per pixel; past `limit` the count stops
    let dist = |img: &[f32], p: usize, q: usize, limit: f32| -> f32 {
        let (cx, cy) = ((p % w) as isize, (p / w) as isize);
        let (mut d, mut n) = (0.0f32, 0u32);
        for dy in -HALF..=HALF {
            let y = cy + dy;
            if y < 0 || y >= hi {
                continue;
            }
            for dx in -HALF..=HALF {
                let x = cx + dx;
                if x < 0 || x >= wi {
                    continue;
                }
                let a = (y * wi + x) as usize * 4;
                let b = (q as isize + dy * wi + dx) as usize * 4;
                for c in 0..4 {
                    let e = img[a + c] - img[b + c];
                    d += e * e;
                }
                n += 1;
            }
            if d > limit * 49.0 {
                return f32::MAX;
            }
        }
        d / n.max(1) as f32
    };
    let mut nnf: Vec<(usize, f32)> = targets.iter().map(|_| (sources[rand() as usize % sources.len()], f32::MAX)).collect();
    let r_max = wi.max(hi);
    for _ in 0..ROUNDS {
        for (k, &p) in targets.iter().enumerate() {
            nnf[k].1 = dist(&img, p, nnf[k].0, f32::MAX);
        }
        for pass in 0..SEARCHES {
            let step: isize = if pass % 2 == 0 { 1 } else { -1 };
            for n in 0..targets.len() {
                let k = if step == 1 { n } else { targets.len() - 1 - n };
                let p = targets[k];
                let (x, y) = ((p % w) as isize, (p / w) as isize);
                let (mut best, mut best_d) = nnf[k];
                let try_q = |qx: isize, qy: isize, best: &mut usize, best_d: &mut f32| {
                    if qx < 0 || qy < 0 || qx >= wi || qy >= hi {
                        return;
                    }
                    let q = (qy * wi + qx) as usize;
                    if !source[q] || q == *best {
                        return;
                    }
                    let d = dist(&img, p, q, *best_d);
                    if d < *best_d {
                        (*best, *best_d) = (q, d);
                    }
                };
                // what the neighbour before found, one step on
                for (nx, ny) in [(x - step, y), (x, y - step)] {
                    if nx < 0 || ny < 0 || nx >= wi || ny >= hi {
                        continue;
                    }
                    let nk = slot[(ny * wi + nx) as usize];
                    if nk != u32::MAX {
                        let q = nnf[nk as usize].0;
                        try_q((q % w) as isize + x - nx, (q / w) as isize + y - ny, &mut best, &mut best_d);
                    }
                }
                // and a look around what is best so far, nearer and nearer
                let mut r = r_max;
                while r >= 1 {
                    let (bx, by) = ((best % w) as isize, (best / w) as isize);
                    let qx = (bx + (rand() % (2 * r as u64 + 1)) as isize - r).clamp(HALF, wi - 1 - HALF);
                    let qy = (by + (rand() % (2 * r as u64 + 1)) as isize - r).clamp(HALF, hi - 1 - HALF);
                    try_q(qx, qy, &mut best, &mut best_d);
                    r /= 2;
                }
                nnf[k] = (best, best_d);
            }
        }
        // each pixel of the hole from the squares over it, the more alike the more weight
        let mut ds: Vec<f32> = nnf.iter().map(|n| n.1).filter(|d| *d < f32::MAX).collect();
        ds.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
        let spread = ds.get(ds.len() * 3 / 4).copied().unwrap_or(0.0).max(1.0);
        let mut acc = vec![0.0f32; w * h * 4];
        let mut weight = vec![0.0f32; w * h];
        for (k, &p) in targets.iter().enumerate() {
            let (q, d) = nnf[k];
            let wt = (-d / (2.0 * spread)).exp();
            let (x, y) = ((p % w) as isize, (p / w) as isize);
            for dy in -HALF..=HALF {
                for dx in -HALF..=HALF {
                    let (tx, ty) = (x + dx, y + dy);
                    if tx < 0 || ty < 0 || tx >= wi || ty >= hi {
                        continue;
                    }
                    let t = (ty * wi + tx) as usize;
                    if !hole[t] {
                        continue;
                    }
                    let s = (q as isize + dy * wi + dx) as usize;
                    for c in 0..4 {
                        acc[t * 4 + c] += wt * img[s * 4 + c];
                    }
                    weight[t] += wt;
                }
            }
        }
        for t in 0..w * h {
            if hole[t] && weight[t] > 0.0 {
                for c in 0..4 {
                    img[t * 4 + c] = acc[t * 4 + c] / weight[t];
                }
            }
        }
    }
    for t in 0..w * h {
        if hole[t] {
            for c in 0..4 {
                px[t * 4 + c] = img[t * 4 + c].round().clamp(0.0, 255.0) as u8;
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
    fn a_hole_in_stripes_gets_stripes_not_grey() {
        // black and white stripes, two pixels each, with a square hole
        let (w, h) = (60, 60);
        let stripes = |x: usize, _: usize| if x / 2 % 2 == 0 { [0, 0, 0, 255] } else { [255, 255, 255, 255] };
        let orig = picture(w, h, stripes);
        let hole: Vec<bool> = (0..w * h).map(|i| (24..36).contains(&(i % w)) && (24..36).contains(&(i / w))).collect();
        let (mut smooth, mut px) = (orig.clone(), orig.clone());
        inpaint(&mut smooth, w, h, &hole, 5.0);
        heal(&mut px, w, h, &hole, 5.0);
        let sharp = |px: &[u8]| (0..w * h).filter(|&i| hole[i]).filter(|&i| px[i * 4] < 50 || px[i * 4] > 205).count();
        let n = hole.iter().filter(|&&m| m).count();
        // Telea alone leaves it grey; with the squares copied it is black and white again
        assert!(sharp(&smooth) < n / 2, "telea: {} of {n}", sharp(&smooth));
        assert!(sharp(&px) > n * 9 / 10, "healed: {} of {n}", sharp(&px));
        // and nothing outside the hole moves
        assert!((0..w * h).filter(|&i| !hole[i]).all(|i| px[i * 4..i * 4 + 4] == orig[i * 4..i * 4 + 4]));
    }

    #[test]
    fn healing_is_the_same_every_time() {
        let (w, h) = (40, 40);
        let px = picture(w, h, |x, y| [(x * 7 % 256) as u8, (y * 13 % 256) as u8, ((x ^ y) * 5 % 256) as u8, 255]);
        let hole: Vec<bool> = (0..w * h).map(|i| (15..25).contains(&(i % w)) && (12..28).contains(&(i / w))).collect();
        let (mut a, mut b) = (px.clone(), px);
        heal(&mut a, w, h, &hole, 5.0);
        heal(&mut b, w, h, &hole, 5.0);
        assert_eq!(a, b);
    }

    #[test]
    fn a_hole_with_nothing_known_around_it_is_left_as_it_was() {
        let (w, h) = (8, 8);
        let mut px = picture(w, h, |x, y| [x as u8, y as u8, 7, 255]);
        let before = px.clone();
        heal(&mut px, w, h, &vec![true; w * h], 5.0);
        assert_eq!(px, before);
    }
}
