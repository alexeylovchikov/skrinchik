//! What is made of the mouse pointer of a recording: a light shone on it, and the picture
//! shown larger around it.
//!
//! A recording says where the pointer is in each of its pictures (see [`crate::mp4`]). From
//! that, and from the parts in which something is made of the pointer, one function says for
//! any time what of the picture is shown and where the light falls (`Scene::view`). The window
//! and everything that is written to a file ask the same function, so what is saved is what
//! was seen.

use crate::codec::Yuv;
use crate::cuts::Followed;
use crate::movie::Movie;
use crate::mp4::Spot;
use crate::overlay::Layer;

/// The colour of the light, and how much of the picture under it it covers (of 255).
pub const LIGHT: [u8; 4] = [255, 214, 10, 96];
/// How long the picture takes to get larger at the start of a part, and smaller again at its
/// end, in seconds.
const RAMP: f64 = 0.5;
/// The picture follows the pointer as it is on the average this long before and after, in
/// seconds: it does not shake with every move of the hand.
const CALM: f64 = 0.4;

/// How far from the pointer the light reaches, in pixels of a picture this large.
pub fn light_radius([width, height]: [usize; 2]) -> f32 {
    (width.min(height) as f32 / 24.0).max(14.0)
}

/// Where the pointer is in each picture of a recording.
pub struct Trail {
    /// When each picture comes on the screen, in units of the track.
    times: Vec<u64>,
    spots: Vec<Spot>,
    /// The same, with the last place the pointer was seen at where it is away (the first,
    /// before it was ever seen): what the picture is shown around then. Empty when it was
    /// never there.
    held: Vec<[f32; 2]>,
}

impl Trail {
    pub fn new(times: Vec<u64>, spots: Vec<Spot>) -> Trail {
        let middle = |(x, y): (i16, i16)| [x as f32 + 0.5, y as f32 + 0.5];
        let mut held = Vec::new();
        if let Some(first) = spots.iter().flatten().next() {
            let mut last = middle(*first);
            for spot in &spots {
                last = spot.map_or(last, middle);
                held.push(last);
            }
        }
        Trail { times, spots, held }
    }

    /// The trail of a recording, if it says where the pointer is.
    pub fn of(movie: &Movie) -> Option<Trail> {
        let spots = movie.spots.clone()?;
        (spots.len() == movie.pictures.len()).then(|| Trail::new(movie.pictures.iter().map(|p| p.time).collect(), spots))
    }

    fn index(&self, time: u64) -> usize {
        self.times.partition_point(|t| *t <= time).saturating_sub(1)
    }

    /// Where the pointer is in the picture that is on the screen at `time`.
    pub fn at(&self, time: u64) -> Option<[f32; 2]> {
        let (x, y) = (*self.spots.get(self.index(time))?)?;
        Some([x as f32 + 0.5, y as f32 + 0.5])
    }

    /// Where the pointer is on the average from `reach` before `time` to `reach` after it,
    /// the times near `time` counting for more, and what lies outside the part `(from, to)`
    /// counting as its first picture or its last: the pointer's way with the shaking of the
    /// hand taken out of it. Every picture counts for as long as it is on the screen, so
    /// the average moves evenly however unevenly the pictures come.
    fn calm(&self, time: u64, (from, to): (u64, u64), reach: f64) -> [f64; 2] {
        let (t, reach) = (time as f64, reach.max(1.0));
        // how much the times up to `d` after `time` count for, of `reach` in all
        let upto = |d: f64| {
            let d = d.clamp(-reach, reach);
            d - d * d.abs() / (2.0 * reach) + reach / 2.0
        };
        let (low, high) = ((t - reach).max(from as f64), (t + reach).min(to as f64).max(from as f64));
        let (first, last) = (self.index(low as u64), self.index((high as u64).max(1) - 1).max(self.index(low as u64)));
        let mut sum = [0.0f64; 2];
        let mut add = |i: usize, weight: f64| {
            let at = self.held[i.min(self.held.len() - 1)];
            sum = [sum[0] + at[0] as f64 * weight, sum[1] + at[1] as f64 * weight];
        };
        // before the part and after it
        add(first, upto(low - t));
        add(last, reach - upto(high - t));
        for i in first..=last {
            let (a, b) = ((self.times[i] as f64).max(low), self.times.get(i + 1).map_or(high, |next| (*next as f64).min(high)));
            if b > a {
                add(i, upto(b - t) - upto(a - t));
            }
        }
        [sum[0] / reach, sum[1] / reach]
    }

    /// When picture `i` comes on the screen.
    pub fn time_of(&self, i: usize) -> Option<u64> {
        self.times.get(i).copied()
    }
}

/// What is shown of a picture: the part of it that fills the frame, when that is not the
/// frame itself, and where the light falls. Both in pixels of the picture.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct View {
    /// Left, top, width, height.
    pub camera: Option<[f32; 4]>,
    pub light: Option<[f32; 2]>,
}

impl View {
    /// The picture as it is.
    pub fn plain(&self) -> bool {
        self.camera.is_none() && self.light.is_none()
    }

    /// Close enough to another to be the same picture.
    fn like(&self, other: &View) -> bool {
        let near = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.2);
        let same = |a: Option<&[f32]>, b: Option<&[f32]>| match (a, b) {
            (Some(a), Some(b)) => near(a, b),
            (None, None) => true,
            _ => false,
        };
        same(self.camera.as_ref().map(|c| &c[..]), other.camera.as_ref().map(|c| &c[..])) && same(self.light.as_ref().map(|c| &c[..]), other.light.as_ref().map(|c| &c[..]))
    }
}

/// A recording with what is made of its pointer.
pub struct Scene<'a> {
    trail: &'a Trail,
    parts: &'a [Followed],
    /// The frame that is kept of the pictures: left, top, width, height.
    frame: [usize; 4],
    size: [usize; 2],
    /// Units of the track in a second.
    scale: u64,
}

impl<'a> Scene<'a> {
    /// `size` is that of the pictures, `frame` what is kept of them (None is all).
    pub fn new(trail: &'a Trail, parts: &'a [Followed], frame: Option<[usize; 4]>, size: [usize; 2], scale: u64) -> Scene<'a> {
        Scene { trail, parts, frame: frame.unwrap_or([0, 0, size[0] & !1, size[1] & !1]), size, scale: scale.max(1) }
    }

    fn part_at(&self, time: u64) -> Option<&Followed> {
        self.parts.iter().find(|f| f.part.0 <= time && time < f.part.1)
    }

    /// What is shown at `time` (in units of the track, in the times of the recording).
    pub fn view(&self, time: u64) -> View {
        let Some(f) = self.part_at(time) else { return View::default() };
        let light = if f.light { self.trail.at(time) } else { None };
        View { camera: self.camera(f, time), light }
    }

    fn camera(&self, f: &Followed, time: u64) -> Option<[f32; 4]> {
        if f.zoom <= 100 {
            return None;
        }
        let (a, b) = f.part;
        // larger by and by at the start of the part, smaller again at its end, unless the
        // part before or after is shown larger too
        let ramp = (self.scale as f64 * RAMP).min((b - a) as f64 / 2.0).max(1.0);
        let ease = |x: f64| {
            let x = x.clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        let into = if f.joins.0 { 1.0 } else { ease((time - a) as f64 / ramp) };
        let out = if f.joins.1 { 1.0 } else { ease((b - time) as f64 / ramp) };
        let by = 1.0 + (f.zoom as f64 / 100.0 - 1.0) * into.min(out);
        if by < 1.001 {
            return None;
        }
        let [left, top, width, height] = self.frame.map(|v| v as f64);
        // around where the pointer is on the average a little before and after, within the
        // part; around the middle of the frame if it was never there
        let mut around = [left + width / 2.0, top + height / 2.0];
        if !self.trail.held.is_empty() {
            around = self.trail.calm(time, (a, b), self.scale as f64 * CALM);
        }
        let (w, h) = (width / by, height / by);
        let x = (around[0] - w / 2.0).clamp(left, left + width - w);
        let y = (around[1] - h / 2.0).clamp(top, top + height - h);
        Some([x as f32, y as f32, w as f32, h as f32])
    }

    /// What a picture that is on the screen from `from` up to `to` is shown as in that time:
    /// each view with the time it is shown from. One, unless the picture gets larger or
    /// smaller or moves under the eye meanwhile, or a part ends: then one for every `step`
    /// in which something of it changes.
    pub fn steps(&self, from: u64, to: u64, step: u64) -> Vec<(u64, View)> {
        let mut out = vec![(from, self.view(from))];
        let mut times: Vec<u64> = self.parts.iter().flat_map(|f| [f.part.0, f.part.1]).filter(|t| from < *t && *t < to).collect();
        for f in self.parts.iter().filter(|f| f.zoom > 100) {
            let (a, b) = (f.part.0.max(from), f.part.1.min(to));
            let mut t = from + (a - from).div_ceil(step.max(1)) * step.max(1);
            while t < b {
                times.push(t);
                t += step.max(1);
            }
        }
        times.sort_unstable();
        times.dedup();
        for t in times {
            let view = self.view(t);
            if out.last().is_none_or(|last| !last.1.like(&view)) {
                out.push((t, view));
            }
        }
        out
    }

    /// The light as it is laid on pictures, if a light is shone in any part.
    pub fn light(&self) -> Option<Light> {
        self.parts.iter().any(|f| f.light).then(|| Light::new(light_radius(self.size)))
    }

    /// Makes a picture of the recording what `view` shows of it: the light is laid on it,
    /// over the light what is drawn over the recording at that time (`note`), and the part
    /// of it that is shown is made to fill the frame. What is drawn is in the picture: it is
    /// larger where the picture is, and stays on what it was drawn on. `spare` is memory to
    /// work in, kept from one picture to the next.
    pub fn apply(&self, view: &View, yuv: &mut Yuv, light: Option<&Light>, note: Option<&Layer>, spare: &mut Yuv) {
        if let (Some(at), Some(light)) = (view.light, light) {
            light.lay(yuv, at);
        }
        if let Some(note) = note {
            note.lay(yuv);
        }
        if let Some(camera) = view.camera {
            crate::export::zoom(yuv, camera, self.frame, spare);
        }
    }
}

/// The light, made ready to be laid on pictures.
pub struct Light {
    layer: Option<Layer>,
    /// From the corner of its sheet to its middle.
    half: i32,
}

impl Light {
    fn new(radius: f32) -> Light {
        let half = (radius.ceil() as usize + 2) & !1;
        let side = half * 2;
        let mut sheet = vec![0u8; side * side * 4];
        for (i, p) in sheet.chunks_exact_mut(4).enumerate() {
            let (dx, dy) = ((i % side) as f32 + 0.5 - half as f32, (i / side) as f32 + 0.5 - half as f32);
            // a soft edge of a pixel
            let cover = (radius + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0) * LIGHT[3] as f32;
            for k in 0..3 {
                p[k] = (LIGHT[k] as f32 * cover / 255.0).round() as u8;
            }
            p[3] = cover.round() as u8;
        }
        Light { layer: Layer::new(&sheet, side, side), half: half as i32 }
    }

    /// Lays it on a picture with its middle at `at`, to the nearest two pixels (the colour of
    /// a picture is stored for two pixels by two).
    fn lay(&self, yuv: &mut Yuv, at: [f32; 2]) {
        let even = |v: f32| ((v / 2.0).round() as i32 * 2 - self.half) as isize;
        if let Some(layer) = &self.layer {
            layer.lay_at(yuv, even(at[0]), even(at[1]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCALE: u64 = 30_000;

    /// A recording of 1000 by 600 with a picture every thirtieth of a second for `seconds`,
    /// the pointer where `at` says for each.
    fn trail(seconds: u64, at: impl Fn(u64) -> Spot) -> Trail {
        let n = seconds * 30;
        Trail::new((0..n).map(|i| i * 1000).collect(), (0..n).map(at).collect())
    }

    fn large(part: (u64, u64), zoom: u32) -> Followed {
        Followed { part: (part.0 * SCALE, part.1 * SCALE), light: false, zoom, joins: (false, false) }
    }

    #[test]
    fn nothing_is_made_of_the_pointer_where_nothing_is_asked() {
        let t = trail(10, |_| Some((500, 300)));
        let parts = [large((2, 6), 200)];
        let scene = Scene::new(&t, &parts, None, [1000, 600], SCALE);
        assert!(scene.view(SCALE).plain() && scene.view(6 * SCALE).plain() && scene.view(9 * SCALE).plain());
        // at the very start of the part the picture is still as it is, and at its very end
        assert!(scene.view(2 * SCALE).plain());
        assert!(scene.view(6 * SCALE - 1).camera.is_none_or(|c| c[2] > 995.0));
        assert_eq!(scene.steps(0, SCALE, 1000), [(0, View::default())]);
    }

    #[test]
    fn the_picture_gets_larger_around_the_pointer_and_smaller_again() {
        let t = trail(10, |_| Some((500, 300)));
        let parts = [large((2, 6), 200)];
        let scene = Scene::new(&t, &parts, None, [1000, 600], SCALE);
        // in the middle of the part: half the picture each way, the pointer in its middle
        let c = scene.view(4 * SCALE).camera.unwrap();
        assert!((c[0] - 250.5).abs() < 0.01 && (c[1] - 150.5).abs() < 0.01 && (c[2] - 500.0).abs() < 0.01 && (c[3] - 300.0).abs() < 0.01, "{c:?}");
        // on the way there it grows without a jump, and the same way back
        let wide = |time: u64| scene.view(time).camera.map_or(1000.0, |c| c[2]);
        let on_the_way: Vec<f32> = (0..=15).map(|k| wide(2 * SCALE + k * 1000)).collect();
        assert!(on_the_way.windows(2).all(|w| w[1] <= w[0] && w[0] - w[1] < 60.0), "{on_the_way:?}");
        assert!((wide(2 * SCALE + 7500) - 1000.0 / 1.5).abs() < 0.5);
        assert_eq!(wide(2 * SCALE + 15_000), 500.0);
        assert!((wide(6 * SCALE - 7500) - wide(2 * SCALE + 7500)).abs() < 0.01);
        // the same proportions as the frame all the way
        for k in 0..120 {
            if let Some(c) = scene.view(2 * SCALE + k * 1000).camera {
                assert!((c[2] / c[3] - 1000.0 / 600.0).abs() < 0.001);
            }
        }
    }

    #[test]
    fn what_is_shown_stays_inside_the_frame() {
        // the pointer in a corner of the picture, and then outside the frame that is kept
        let t = trail(10, |i| Some(if i < 150 { (3, 2) } else { (990, 590) }));
        let parts = [large((0, 10), 300)];
        let whole = Scene::new(&t, &parts, None, [1000, 600], SCALE);
        let c = whole.view(2 * SCALE).camera.unwrap();
        assert!(c[0] == 0.0 && c[1] == 0.0 && (c[2] - 1000.0 / 3.0).abs() < 0.01, "{c:?}");
        let framed = Scene::new(&t, &parts, Some([100, 50, 600, 400]), [1000, 600], SCALE);
        for time in [2 * SCALE, 8 * SCALE] {
            let c = framed.view(time).camera.unwrap();
            assert!(c[0] >= 100.0 && c[1] >= 50.0 && c[0] + c[2] <= 700.01 && c[1] + c[3] <= 450.01, "{c:?}");
            assert!((c[2] - 200.0).abs() < 0.01 && (c[3] - 400.0 / 3.0).abs() < 0.01);
        }
        // from one corner to the other it goes in a glide, not in a jump
        let lefts: Vec<f32> = (0..40).map(|k| whole.view(5 * SCALE - 20_000 + k * 1000).camera.unwrap()[0]).collect();
        assert!(lefts.windows(2).all(|w| w[1] >= w[0] && w[1] - w[0] < 90.0), "{lefts:?}");
        // and evenly, away from the edges that hold it back: no step of it is much unlike
        // the one before
        assert!(lefts.windows(3).filter(|w| w[0] > 10.0 && w[2] < 650.0).all(|w| ((w[2] - w[1]) - (w[1] - w[0])).abs() < 8.0), "{lefts:?}");
        assert!(lefts[0] == 0.0 && (lefts[39] - (1000.0 - 1000.0 / 3.0)).abs() < 0.01);
    }

    #[test]
    fn a_pointer_that_is_away_leaves_the_picture_where_it_was() {
        let t = trail(10, |i| (i < 90).then_some((200, 500)));
        let parts = [Followed { light: true, ..large((0, 10), 200) }];
        let scene = Scene::new(&t, &parts, None, [1000, 600], SCALE);
        let (seen, away) = (scene.view(2 * SCALE), scene.view(8 * SCALE));
        assert_eq!(seen.light, Some([200.5, 500.5]));
        assert_eq!((away.light, away.camera), (None, seen.camera));
        // never there: the middle of the frame
        let never = trail(10, |_| None);
        let scene = Scene::new(&never, &parts, None, [1000, 600], SCALE);
        assert_eq!(scene.view(5 * SCALE), View { camera: Some([250.0, 150.0, 500.0, 300.0]), light: None });
    }

    #[test]
    fn parts_that_follow_one_another_stay_large_from_one_into_the_other() {
        let t = trail(10, |_| Some((500, 300)));
        let parts = [Followed { joins: (false, true), ..large((0, 4), 200) }, Followed { joins: (true, false), ..large((4, 8), 200) }];
        let scene = Scene::new(&t, &parts, None, [1000, 600], SCALE);
        for time in [4 * SCALE - 1000, 4 * SCALE, 4 * SCALE + 1000] {
            assert_eq!(scene.view(time).camera.unwrap()[2], 500.0);
        }
        assert!(scene.view(8 * SCALE - 1000).camera.unwrap()[2] > 950.0);
    }

    #[test]
    fn a_picture_that_stands_is_shown_anew_for_as_long_as_it_changes_under_the_eye() {
        let t = trail(10, |_| Some((500, 300)));
        let parts = [Followed { light: true, ..large((2, 6), 200) }];
        let scene = Scene::new(&t, &parts, None, [1000, 600], SCALE);
        // a picture that stands from the first second to the fourth: as it is, then with the
        // light, larger step by step for half a second, and then as it stays
        let steps = scene.steps(SCALE, 4 * SCALE, 1000);
        assert_eq!(steps[0], (SCALE, View::default()));
        assert_eq!(steps[1], (2 * SCALE, View { camera: None, light: Some([500.5, 300.5]) }));
        assert!(steps.len() >= 14 && steps.len() <= 17, "{}", steps.len());
        assert!(steps.windows(2).all(|w| w[0].0 < w[1].0));
        let last = steps.last().unwrap();
        assert!(last.0 <= 2 * SCALE + 15_000 && last.1.camera.unwrap()[2] == 500.0);
        // in steps twice as long there are half as many
        assert!(scene.steps(SCALE, 4 * SCALE, 2000).len() <= 10);
        // a part that ends while the picture stands
        let ends = scene.steps(5 * SCALE, 7 * SCALE, 1000);
        assert_eq!(ends.last().unwrap(), &(6 * SCALE, View::default()));
        // only a light: one picture for as long as the part goes
        let lit = [Followed { part: (2 * SCALE, 6 * SCALE), light: true, zoom: 100, joins: (false, false) }];
        let scene = Scene::new(&t, &lit, None, [1000, 600], SCALE);
        assert_eq!(scene.steps(3 * SCALE, 4 * SCALE, 1000).len(), 1);
        assert_eq!(scene.steps(SCALE, 7 * SCALE, 1000).iter().map(|s| s.0).collect::<Vec<_>>(), [SCALE, 2 * SCALE, 6 * SCALE]);
    }

    #[test]
    fn the_light_is_laid_on_the_picture_around_the_pointer() {
        let t = trail(1, |_| Some((40, 30)));
        let parts = [Followed { part: (0, SCALE), light: true, zoom: 100, joins: (false, false) }];
        let scene = Scene::new(&t, &parts, None, [96, 64], SCALE);
        let mut yuv = Yuv::default();
        crate::codec::convert(&[40u8, 40, 40, 255].repeat(96 * 64), 96, 64, 96 * 4, false, (96, 64, 1), &mut yuv);
        let before = yuv.data.clone();
        scene.apply(&scene.view(0), &mut yuv, scene.light().as_ref(), None, &mut Yuv::default());
        // brighter within its reach, untouched outside it
        let radius = light_radius([96, 64]);
        for y in 0..64 {
            for x in 0..96 {
                let far = ((x as f32 + 0.5 - 40.0).powi(2) + (y as f32 + 0.5 - 30.0).powi(2)).sqrt();
                let (now, was) = (yuv.data[y * 96 + x], before[y * 96 + x]);
                if far < radius - 2.0 {
                    assert!(now > was + 40, "at {x}, {y}: {now}");
                } else if far > radius + 2.0 {
                    assert_eq!(now, was, "at {x}, {y}");
                }
            }
        }
        // nothing is laid where there is no light to lay
        let mut plain = Yuv { width: 96, height: 64, data: before.clone() };
        scene.apply(&View::default(), &mut plain, scene.light().as_ref(), None, &mut Yuv::default());
        assert_eq!(plain.data, before);
    }

    #[test]
    fn what_is_drawn_over_the_recording_is_shown_larger_with_the_picture() {
        // the pointer stands in the middle: twice as large, the middle half is seen
        let t = trail(4, |_| Some((48, 32)));
        let parts = [large((0, 4), 200)];
        let scene = Scene::new(&t, &parts, None, [96, 64], SCALE);
        let view = scene.view(2 * SCALE);
        // (the pointer is in the middle of its pixel)
        assert_eq!(view.camera, Some([24.5, 16.5, 48.0, 32.0]));
        // a white square of four pixels, drawn at 60, 40 of the picture
        let mut sheet = vec![0u8; 96 * 64 * 4];
        for y in 40..44 {
            for x in 60..64 {
                sheet[(y * 96 + x) * 4..][..4].copy_from_slice(&[255; 4]);
            }
        }
        let note = Layer::new(&sheet, 96, 64).unwrap();
        let mut yuv = Yuv::default();
        crate::codec::convert(&[40u8, 40, 40, 255].repeat(96 * 64), 96, 64, 96 * 4, false, (96, 64, 1), &mut yuv);
        let dark = yuv.data[0];
        scene.apply(&view, &mut yuv, None, Some(&note), &mut Yuv::default());
        // it is where that place of the picture is now, and twice as large: from 71, 47 on
        for y in 0..64 {
            for x in 0..96 {
                let now = yuv.data[y * 96 + x];
                if (72..78).contains(&x) && (48..54).contains(&y) {
                    assert!(now > 200, "at {x}, {y}: {now}");
                } else if !(70..80).contains(&x) || !(46..56).contains(&y) {
                    assert_eq!(now, dark, "at {x}, {y}");
                }
            }
        }
        // and where it was drawn when the picture is shown as it is
        let mut plain = Yuv::default();
        crate::codec::convert(&[40u8, 40, 40, 255].repeat(96 * 64), 96, 64, 96 * 4, false, (96, 64, 1), &mut plain);
        scene.apply(&View::default(), &mut plain, None, Some(&note), &mut Yuv::default());
        assert!(plain.data[41 * 96 + 61] > 200 && plain.data[51 * 96 + 75] == dark);
    }
}
