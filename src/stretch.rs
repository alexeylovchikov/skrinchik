//! Sound played faster or slower without its tone going up or down.
//!
//! The sound is cut into short overlapping pieces that are laid one after the other closer
//! together or further apart than they were taken, so that it lasts less or longer. Each
//! piece is taken from a little before or after where it would go by the clock, wherever it
//! fits best onto the end of the piece before it, so that the waves meet without a jump and
//! a voice stays a voice (this way of doing it is known as WSOLA). What comes out lasts as
//! long as what went in, times a hundred, divided by the pace.

use crate::sound::CHANNELS;
use std::collections::VecDeque;

/// Samples (of each channel) between two pieces of what comes out: a fiftieth of a second.
const HOP: usize = 960;
/// How long a piece is: two hops, so that each sample is made of two pieces that fade into
/// each other.
const PIECE: usize = 2 * HOP;
/// How far from where it belongs by the clock a piece may be taken to fit best: twelve
/// thousandths of a second, longer than a wave of the lowest voice.
const LEEWAY: u64 = 576;

/// Sound at a pace, made from sound that comes in as it is asked for.
pub struct Stretch {
    /// In hundredths: 200 is twice as fast.
    rate: u32,
    /// What came in and may still be needed, left and right in turn; the first sample is the
    /// sample `base` of all that came in.
    input: Vec<f32>,
    base: u64,
    /// How many samples came in, in all.
    came: u64,
    /// How many pieces were laid down.
    laid: u64,
    /// Where the last piece was taken from.
    last: Option<u64>,
    /// The last piece laid down, from where the one after it starts; it is added to.
    tail: Vec<f32>,
    /// What is made and not taken yet.
    out: VecDeque<f32>,
    fade: Vec<f32>,
}

impl Stretch {
    pub fn new(rate: u32) -> Stretch {
        // a fade in and out whose two halves, laid over each other, add up to one
        let fade = (0..PIECE).map(|n| 0.5 - 0.5 * (std::f32::consts::TAU * n as f32 / PIECE as f32).cos()).collect();
        Stretch { rate: rate.max(1), input: Vec::new(), base: 0, came: 0, laid: 0, last: None, tail: vec![0.0; PIECE * CHANNELS], out: VecDeque::new(), fade }
    }

    /// The next `count` samples (of each channel) at the pace, left and right in turn.
    /// `source(n)` gives the next `n` samples of what comes in; too few are taken to be
    /// followed by silence.
    pub fn take(&mut self, count: usize, mut source: impl FnMut(usize) -> Vec<f32>) -> Vec<f32> {
        while self.out.len() < count * CHANNELS {
            self.lay(&mut source);
        }
        self.out.drain(..count * CHANNELS).collect()
    }

    /// Where the piece number `k` belongs by the clock, in samples of what comes in.
    fn place(&self, k: u64) -> u64 {
        (k * HOP as u64 * self.rate as u64 + 50) / 100
    }

    /// The left and right samples at `at` added up.
    fn both(&self, at: u64) -> f32 {
        let i = (at - self.base) as usize * CHANNELS;
        self.input[i..i + CHANNELS].iter().sum()
    }

    /// How well a piece taken from `at` goes on from `like`, the sound that followed the last
    /// piece where it was: higher is better. Every other sample is enough to tell.
    fn fit(&self, like: u64, at: u64) -> f32 {
        let (mut along, mut loud) = (0.0f32, 0.0f32);
        for n in (0..HOP as u64).step_by(2) {
            let s = self.both(at + n);
            along += self.both(like + n) * s;
            loud += s * s;
        }
        if loud <= 1e-9 { 0.0 } else { along / loud.sqrt() }
    }

    /// Lays down one more piece, and what is then made goes out.
    fn lay(&mut self, source: &mut impl FnMut(usize) -> Vec<f32>) {
        let ideal = self.place(self.laid);
        let need = ideal + LEEWAY + PIECE as u64;
        while self.came < need {
            let n = ((need - self.came) as usize).max(HOP);
            let mut got = source(n);
            got.resize(n * CHANNELS, 0.0);
            self.input.extend_from_slice(&got);
            self.came += n as u64;
        }
        let from = match self.last {
            None => ideal,
            Some(last) => {
                // the piece goes on from where the sound after the last piece would have
                let like = last + HOP as u64;
                let (low, high) = (ideal.saturating_sub(LEEWAY).max(self.base), ideal + LEEWAY);
                let mut best = (ideal.max(low), f32::MIN);
                best.1 = self.fit(like, best.0);
                let mut at = low;
                while at <= high {
                    let fit = self.fit(like, at);
                    if fit > best.1 {
                        best = (at, fit);
                    }
                    at += 2;
                }
                // and the sample on each side of the best of every other one
                let (around, _) = best;
                for at in [around.saturating_sub(1).max(low), (around + 1).min(high)] {
                    let fit = self.fit(like, at);
                    if fit > best.1 {
                        best = (at, fit);
                    }
                }
                best.0
            }
        };
        let first = self.last.is_none();
        let start = (from - self.base) as usize * CHANNELS;
        for n in 0..PIECE {
            // the very first piece comes in at once, without a fade
            let weight = if first && n < HOP { 1.0 } else { self.fade[n] };
            for c in 0..CHANNELS {
                self.tail[n * CHANNELS + c] += weight * self.input[start + n * CHANNELS + c];
            }
        }
        self.out.extend(&self.tail[..HOP * CHANNELS]);
        self.tail.copy_within(HOP * CHANNELS.., 0);
        self.tail[HOP * CHANNELS..].fill(0.0);
        (self.last, self.laid) = (Some(from), self.laid + 1);
        // what no piece can be taken from any more is let go
        let keep = self.place(self.laid).saturating_sub(LEEWAY).min(from + HOP as u64);
        if keep > self.base {
            self.input.drain(..(keep - self.base) as usize * CHANNELS);
            self.base = keep;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cuts::RATES;
    use crate::sound::RATE;

    /// A tone of `hz` from sample `from` on, left and right alike.
    fn tone(hz: f32, from: u64, count: usize) -> Vec<f32> {
        (0..count).flat_map(|n| {
            let s = 0.5 * (std::f32::consts::TAU * hz * (from + n as u64) as f32 / RATE as f32).sin();
            [s, s]
        }).collect()
    }

    /// How many times the left channel goes from below nought to above it.
    fn rises(pcm: &[f32]) -> usize {
        pcm.chunks_exact(CHANNELS).map(|s| s[0]).collect::<Vec<_>>().windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count()
    }

    #[test]
    fn a_tone_at_another_pace_lasts_as_long_as_the_pace_says_and_keeps_its_tone() {
        for rate in RATES.into_iter().filter(|r| *r != 100) {
            let mut stretch = Stretch::new(rate);
            let mut came = 0u64;
            // two seconds of what comes out, asked for in uneven bits
            let mut out = Vec::new();
            for bit in [1000, 317, 4800, 960, 89_000].into_iter().cycle() {
                let left = 2 * RATE as usize - out.len() / CHANNELS;
                if left == 0 {
                    break;
                }
                out.extend(stretch.take(bit.min(left), |n| {
                    let pcm = tone(440.0, came, n);
                    came += n as u64;
                    pcm
                }));
            }
            assert_eq!(out.len(), 2 * RATE as usize * CHANNELS);
            // as much went in as two seconds take at this pace, to within the piece that is
            // still being made and those to choose it from
            let used = 2 * RATE * rate as u64 / 100;
            assert!(came + HOP as u64 * rate as u64 / 100 >= used && came <= used + 4 * PIECE as u64, "at {rate}: {came} for {used}");
            // the tone is as high as it was: 440 waves a second, after the first piece
            let rose = rises(&out[PIECE * CHANNELS..]) as f32 / ((2 * RATE as usize - PIECE) as f32 / RATE as f32);
            assert!((rose - 440.0).abs() < 8.0, "at {rate}: {rose} a second");
            // and as loud, without gaps where the pieces meet
            let quietest = out[PIECE * CHANNELS..].chunks(HOP * CHANNELS).map(|c| c.iter().fold(0.0f32, |m, s| m.max(s.abs()))).fold(1.0f32, f32::min);
            assert!(quietest > 0.4, "at {rate}: {quietest}");
        }
    }

    #[test]
    fn a_piece_that_fits_best_at_the_farthest_place_is_taken_from_what_came_in() {
        // at twice the pace the second piece belongs at 1920 and may be taken from up to
        // 2496; the sound after the first piece comes again one sample later than that
        let sound = |n: usize| (300.0 * n as f32 / RATE as f32 * std::f32::consts::TAU).sin() * (n as f32 / 200.0).cos();
        let mut input = vec![0.0f32; 8000 * CHANNELS];
        for n in 0..HOP {
            for c in 0..CHANNELS {
                input[(HOP + n) * CHANNELS + c] = sound(n);
                input[(2497 + n) * CHANNELS + c] = sound(n);
            }
        }
        let mut stretch = Stretch::new(200);
        let mut at = 0;
        let out = stretch.take(2 * HOP, |n| {
            let piece = input[(at * CHANNELS).min(input.len())..((at + n) * CHANNELS).min(input.len())].to_vec();
            at += n;
            piece
        });
        assert_eq!(out.len(), 2 * HOP * CHANNELS);
        // what comes out after the first piece is that sound, fading in
        assert!(out[(HOP + HOP / 2) * CHANNELS..].iter().any(|s| s.abs() > 0.2));
    }

    #[test]
    fn silence_stays_silence_and_too_little_is_followed_by_it() {
        let mut stretch = Stretch::new(150);
        assert!(stretch.take(5000, |n| vec![0.0; n * CHANNELS]).iter().all(|s| *s == 0.0));
        let mut stretch = Stretch::new(50);
        let mut once = Some(tone(300.0, 0, 2000));
        let out = stretch.take(20_000, |_| once.take().unwrap_or_default());
        assert_eq!(out.len(), 20_000 * CHANNELS);
        assert!(out[..1000 * CHANNELS].iter().any(|s| s.abs() > 0.1));
        assert!(out[10_000 * CHANNELS..].iter().all(|s| *s == 0.0));
    }
}
