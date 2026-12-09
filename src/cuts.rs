//! The parts of a recording that are kept while it is being cut: where each one starts and
//! ends and what may be done to them, and the way back from each change made to a recording.
//! Times are in units of the recording's track.

/// A part that is kept: from a time up to, but not including, another.
pub type Part = (u64, u64);

/// The parts in the order of their times, without the empty ones, cut to the length of the
/// recording, and with those that touch or overlap made one: what is left of the recording
/// is the same, said in the fewest parts.
pub fn merged(parts: &[Part], length: u64) -> Vec<Part> {
    let mut sorted: Vec<Part> = parts.iter().map(|p| (p.0, p.1.min(length))).filter(|p| p.0 < p.1).collect();
    sorted.sort_unstable();
    let mut out: Vec<Part> = Vec::new();
    for (from, to) in sorted {
        match out.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => out.push((from, to)),
        }
    }
    out
}

/// A stretch of a recording that is played at another pace than it was recorded at, and
/// that pace in hundredths: 200 is twice as fast, 50 half as fast.
pub type Paced = (Part, u32);

/// The paces a part can be given.
pub const RATES: [u32; 6] = [50, 75, 100, 150, 200, 400];

/// How fast the recording is played at `time`: as it was recorded where nothing else is said.
pub fn rate_at(pace: &[Paced], time: u64) -> u32 {
    pace.iter().find(|((from, to), _)| *from <= time && time < *to).map_or(100, |p| p.1.max(1))
}

/// How long the stretch of a recording from `from` to `to` takes when it is played at its
/// `pace` (stretches that do not overlap). Counted from where the stretch starts, so that the
/// times of the pictures in it never drift apart: a later time is never less.
pub fn paced(pace: &[Paced], from: u64, to: u64) -> u64 {
    if to <= from {
        return 0;
    }
    let other: f64 = pace.iter().map(|&((a, b), rate)| (b.min(to).saturating_sub(a.max(from))) as f64 * (100.0 / rate.max(1) as f64 - 1.0)).sum();
    ((to - from) as f64 + other).round().max(0.0) as u64
}

/// What is made of the mouse pointer while a part is played: whether a light is shone on it,
/// and how many times larger (in hundredths) the picture is shown around it. 100 is the
/// picture as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Follow {
    pub light: bool,
    pub zoom: u32,
}

impl Default for Follow {
    fn default() -> Self {
        Follow { light: false, zoom: 100 }
    }
}

/// How many times larger a part can be shown around the pointer.
pub const ZOOMS: [u32; 4] = [100, 150, 200, 300];

/// A part in which something is made of the pointer, as those who make the pictures need it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Followed {
    pub part: Part,
    pub light: bool,
    pub zoom: u32,
    /// Whether the part that is played just before it, and the one just after it, is shown
    /// larger too: the picture then stays large from one into the other.
    pub joins: (bool, bool),
}

/// The parts of one recording, as the time line shows them. Two parts may touch (that is a
/// recording cut in two with nothing taken out) but never overlap, and none is shorter than
/// `least`. Each has a pace of its own.
#[derive(Debug, Clone, PartialEq)]
pub struct Parts {
    length: u64,
    least: u64,
    list: Vec<Part>,
    /// How fast each part is played, in hundredths.
    rates: Vec<u32>,
    /// What is made of the pointer in each part.
    follows: Vec<Follow>,
}

impl Parts {
    /// The whole recording as one part.
    pub fn whole(length: u64, least: u64) -> Parts {
        Parts { length, least: least.clamp(1, length.max(1)), list: vec![(0, length)], rates: vec![100], follows: vec![Follow::default()] }
    }

    /// The parts as they were written down, each with its pace: None if they are not parts
    /// a recording this long can have.
    pub fn kept(length: u64, least: u64, parts: &[(u64, u64, u32)]) -> Option<Parts> {
        let whole = Parts::whole(length, least);
        let mut end = 0;
        for &(a, b, rate) in parts {
            if a < end || b > length || b < a.saturating_add(whole.least) || !RATES.contains(&rate) {
                return None;
            }
            end = b;
        }
        (!parts.is_empty()).then(|| Parts { list: parts.iter().map(|p| (p.0, p.1)).collect(), rates: parts.iter().map(|p| p.2).collect(), follows: vec![Follow::default(); parts.len()], ..whole })
    }

    pub fn list(&self) -> &[Part] {
        &self.list
    }

    /// What is kept, in the fewest parts.
    pub fn merged(&self) -> Vec<Part> {
        merged(&self.list, self.length)
    }

    /// Something of the recording is cut off or out.
    pub fn cuts(&self) -> bool {
        self.merged() != [(0, self.length)]
    }

    /// How fast part `i` is played, in hundredths.
    pub fn rate(&self, i: usize) -> u32 {
        self.rates.get(i).copied().unwrap_or(100)
    }

    /// Gives part `i` another pace, and says whether it is another.
    pub fn set_rate(&mut self, i: usize, rate: u32) -> bool {
        match self.rates.get_mut(i) {
            Some(now) if *now != rate && rate > 0 => {
                *now = rate;
                true
            }
            _ => false,
        }
    }

    /// What is made of the pointer in part `i`.
    pub fn follow(&self, i: usize) -> Follow {
        self.follows.get(i).copied().unwrap_or_default()
    }

    /// Makes something else of the pointer in part `i`, and says whether it is something else.
    pub fn set_follow(&mut self, i: usize, follow: Follow) -> bool {
        match self.follows.get_mut(i) {
            Some(now) if *now != follow && ZOOMS.contains(&follow.zoom) => {
                *now = follow;
                true
            }
            _ => false,
        }
    }

    /// The parts in which something is made of the pointer.
    pub fn followed(&self) -> Vec<Followed> {
        let large = |i: Option<usize>| i.is_some_and(|i| self.follow(i).zoom > 100);
        let all = self.list.iter().zip(&self.follows).enumerate().filter(|(_, (_, f))| **f != Follow::default());
        all.map(|(i, (part, f))| Followed { part: *part, light: f.light, zoom: f.zoom, joins: (large(i.checked_sub(1)), large(Some(i + 1))) }).collect()
    }

    /// The parts that are not played as they were recorded, each with its pace.
    pub fn pace(&self) -> Vec<Paced> {
        self.list.iter().zip(&self.rates).filter(|(_, rate)| **rate != 100).map(|(part, rate)| (*part, *rate)).collect()
    }

    /// How long what is kept takes when it is played at its paces.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn takes(&self) -> u64 {
        let pace = self.pace();
        self.merged().iter().map(|&(from, to)| paced(&pace, from, to)).sum()
    }

    /// The part that is shown at a time, if that time is kept.
    pub fn at(&self, time: u64) -> Option<usize> {
        self.list.iter().position(|p| p.0 <= time && time < p.1)
    }

    /// Puts a new list in the place of the old one, and says whether it is another.
    fn change(&mut self, list: Vec<Part>) -> bool {
        if list == self.list {
            return false;
        }
        self.list = list;
        true
    }

    /// Cuts the part shown at `time` in two there, if both halves are long enough.
    pub fn split(&mut self, time: u64) -> bool {
        let Some(i) = self.at(time) else { return false };
        let (from, to) = self.list[i];
        if time < from + self.least || time + self.least > to {
            return false;
        }
        let mut list = self.list.clone();
        list.splice(i..=i, [(from, time), (time, to)]);
        // both halves go on at the pace of the whole, and with the pointer as in the whole
        self.rates.insert(i, self.rates[i]);
        self.follows.insert(i, self.follows[i]);
        self.change(list)
    }

    /// Takes a part out. The last one left stays: a recording of nothing cannot be saved.
    pub fn remove(&mut self, i: usize) -> bool {
        if i >= self.list.len() || self.list.len() < 2 {
            return false;
        }
        let mut list = self.list.clone();
        list.remove(i);
        self.rates.remove(i);
        self.follows.remove(i);
        self.change(list)
    }

    /// Makes `time` the start of the part shown there, or, when nothing is kept there, of
    /// the part that comes next: what was cut out before it is taken in again.
    pub fn start_here(&mut self, time: u64) -> bool {
        let Some(i) = self.at(time).or_else(|| self.list.iter().position(|p| p.0 > time)) else { return false };
        let mut list = self.list.clone();
        list[i].0 = time.min(list[i].1 - self.least);
        self.change(list)
    }

    /// Makes `time` the end of the part that is shown just before it, or, when nothing is
    /// kept there, of the part before.
    pub fn end_here(&mut self, time: u64) -> bool {
        let Some(i) = self.list.iter().rposition(|p| p.0 < time) else { return false };
        let mut list = self.list.clone();
        let room = list.get(i + 1).map_or(self.length, |next| next.0);
        list[i].1 = time.max(list[i].0 + self.least).min(room);
        self.change(list)
    }

    /// Moves the start of a part (or its end) to `time`, as far as its own other end and the
    /// part beside it let it go.
    pub fn move_edge(&mut self, i: usize, end: bool, time: u64) {
        let Some(&(from, to)) = self.list.get(i) else { return };
        if end {
            let room = self.list.get(i + 1).map_or(self.length, |next| next.0);
            self.list[i].1 = time.clamp(from + self.least, room.max(from + self.least));
        } else {
            let room = if i > 0 { self.list[i - 1].1 } else { 0 };
            self.list[i].0 = time.clamp(room.min(to - self.least), to - self.least);
        }
    }
}

/// The sound of a recording as a lane of its own: cut in pieces apart from the parts of the
/// pictures, each piece heard or muted, and the whole of it heard or not. The pieces lie one
/// after the other from the start to the end, none shorter than `least`; a muted piece is
/// silent wherever it is played, also in a part at another pace, and the pictures stay.
#[derive(Debug, Clone, PartialEq)]
pub struct Hush {
    length: u64,
    least: u64,
    /// Where each piece after the first starts, in the order of their times.
    cuts: Vec<u64>,
    /// Whether each piece is muted: one more of these than of the cuts.
    muted: Vec<bool>,
    /// Nothing of the sound is heard, and the saved recording has none.
    off: bool,
    /// The voice said anew over each piece, heard in the place of its own sound: one for
    /// each piece, as `muted`.
    voices: Vec<Option<Dub>>,
}

/// A voice said anew over a piece of the sound: the file it is kept in, by its name, and
/// where in the recording its first sample is heard. It stays at that time when the piece
/// is cut or its edges are moved, so that what was said stays with the pictures it was
/// said over.
#[derive(Debug, Clone, PartialEq)]
pub struct Dub {
    pub name: String,
    pub at: u64,
}

impl Hush {
    /// The whole sound as one piece that is heard.
    pub fn whole(length: u64, least: u64) -> Hush {
        Hush { length, least: least.clamp(1, length.max(1)), cuts: Vec::new(), muted: vec![false], off: false, voices: vec![None] }
    }

    /// The pieces as they were written down: None if they are not pieces the sound of a
    /// recording this long can have. No `voices` at all is none over any piece.
    pub fn kept(length: u64, least: u64, cuts: &[u64], muted: &[bool], off: bool, voices: Vec<Option<Dub>>) -> Option<Hush> {
        let whole = Hush::whole(length, least);
        let mut from = 0u64;
        for &cut in cuts.iter().chain([&length]) {
            if cut < from.saturating_add(whole.least) {
                return None;
            }
            from = cut;
        }
        let voices = if voices.is_empty() { vec![None; muted.len()] } else { voices };
        (muted.len() == cuts.len() + 1 && voices.len() == muted.len()).then(|| Hush { cuts: cuts.to_vec(), muted: muted.to_vec(), off, voices, ..whole })
    }

    /// Each piece from its start up to (not including) its end, and whether it is muted.
    pub fn pieces(&self) -> Vec<(Part, bool)> {
        let starts = std::iter::once(0).chain(self.cuts.iter().copied());
        let ends = self.cuts.iter().copied().chain(std::iter::once(self.length));
        starts.zip(ends).zip(self.muted.iter().copied()).collect()
    }

    /// Where each piece after the first starts.
    pub fn cuts(&self) -> &[u64] {
        &self.cuts
    }

    /// The piece that is heard at a time.
    pub fn at(&self, time: u64) -> Option<usize> {
        (time < self.length).then(|| self.cuts.partition_point(|c| *c <= time))
    }

    pub fn muted(&self, i: usize) -> bool {
        self.muted.get(i).copied().unwrap_or(false)
    }

    /// Whether nothing of the sound is heard.
    pub fn off(&self) -> bool {
        self.off
    }

    /// Something of the sound is not heard as it was recorded.
    pub fn hushes(&self) -> bool {
        self.off || self.muted.contains(&true) || self.voices.iter().any(Option::is_some)
    }

    /// The voice said anew over piece `i`.
    pub fn voice(&self, i: usize) -> Option<&Dub> {
        self.voices.get(i)?.as_ref()
    }

    /// Lays a voice said anew over piece `i`, or takes it away (`None`), and says whether
    /// that is a change. A piece with a voice of its own is heard again if it was muted.
    pub fn set_voice(&mut self, i: usize, voice: Option<Dub>) -> bool {
        let Some(now) = self.voices.get_mut(i) else { return false };
        let unmuted = voice.is_some() && std::mem::replace(&mut self.muted[i], false);
        std::mem::replace(now, voice.clone()) != voice || unmuted
    }

    /// The stretches in which a voice said anew is heard, each with its voice: pieces next
    /// to each other with the same voice as one. None while the sound is off, and none over
    /// a piece that is muted.
    pub fn voiced(&self) -> Vec<(Part, Dub)> {
        if self.off {
            return Vec::new();
        }
        let mut out: Vec<(Part, Dub)> = Vec::new();
        for (i, (part, muted)) in self.pieces().into_iter().enumerate() {
            let Some(dub) = self.voices[i].as_ref().filter(|_| !muted) else { continue };
            match out.last_mut() {
                Some(last) if last.0.1 == part.0 && last.1 == *dub => last.0.1 = part.1,
                _ => out.push((part, dub.clone())),
            }
        }
        out
    }

    /// Cuts the piece heard at `time` in two there, if both halves are long enough: both are
    /// muted if it was.
    pub fn split(&mut self, time: u64) -> bool {
        let Some(i) = self.at(time) else { return false };
        let (from, to) = self.pieces()[i].0;
        if time < from + self.least || time + self.least > to {
            return false;
        }
        self.cuts.insert(i, time);
        self.muted.insert(i, self.muted[i]);
        self.voices.insert(i, self.voices[i].clone());
        true
    }

    /// Mutes piece `i`, or lets it be heard again (`muted`), and says whether that is a change.
    pub fn set_muted(&mut self, i: usize, muted: bool) -> bool {
        match self.muted.get_mut(i) {
            Some(now) if *now != muted => {
                *now = muted;
                true
            }
            _ => false,
        }
    }

    /// Turns the sound of the whole recording off, or on again, and says whether that is a change.
    pub fn set_off(&mut self, off: bool) -> bool {
        std::mem::replace(&mut self.off, off) != off
    }

    /// Moves the start of piece `i` (or its end) to `time`, as far as the pieces on both sides
    /// of that cut let it go. The start of the sound and its end stay where they are.
    pub fn move_edge(&mut self, i: usize, end: bool, time: u64) {
        let Some(k) = (if end { Some(i) } else { i.checked_sub(1) }) else { return };
        if k >= self.cuts.len() {
            return;
        }
        let low = if k > 0 { self.cuts[k - 1] } else { 0 } + self.least;
        let high = self.cuts.get(k + 1).copied().unwrap_or(self.length).saturating_sub(self.least);
        self.cuts[k] = time.clamp(low, high.max(low));
    }

    /// The stretches of the recording in which its own sound is not heard, in the fewest of
    /// them: the muted pieces and those with a voice said anew, and the whole recording when
    /// its sound is off.
    pub fn quiet(&self) -> Vec<Part> {
        if self.off {
            return vec![(0, self.length)];
        }
        let muted: Vec<Part> = self.pieces().into_iter().enumerate().filter(|(i, p)| p.1 || self.voices[*i].is_some()).map(|(_, p)| p.0).collect();
        merged(&muted, self.length)
    }
}

/// The way back from each change, and forward again: what was there before every change that
/// was made, and what was gone back from.
pub struct Steps<T> {
    undo: Vec<T>,
    redo: Vec<T>,
}

impl<T> Default for Steps<T> {
    fn default() -> Self {
        Steps { undo: Vec::new(), redo: Vec::new() }
    }
}

impl<T> Steps<T> {
    /// No more steps back than this are kept.
    const MOST: usize = 100;

    /// A change was made: what was there `before` it can be come back to, and what was gone
    /// back from cannot be made again.
    pub fn remember(&mut self, before: T) {
        self.undo.push(before);
        if self.undo.len() > Self::MOST {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// One step back from what there is `now`: what was there before the last change.
    pub fn undo(&mut self, now: T) -> Option<T> {
        let before = self.undo.pop()?;
        self.redo.push(now);
        Some(before)
    }

    /// The step that was gone back from last, made again.
    pub fn redo(&mut self, now: T) -> Option<T> {
        let after = self.redo.pop()?;
        self.undo.push(now);
        Some(after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_that_touch_or_overlap_are_one() {
        assert_eq!(merged(&[(0, 100)], 100), [(0, 100)]);
        assert_eq!(merged(&[(0, 40), (40, 100)], 100), [(0, 100)]);
        assert_eq!(merged(&[(60, 80), (0, 40), (30, 50)], 100), [(0, 50), (60, 80)]);
        // past the end, empty and the wrong way round
        assert_eq!(merged(&[(90, 500), (20, 20), (50, 40)], 100), [(90, 100)]);
        assert_eq!(merged(&[(100, 200)], 100), []);
        assert_eq!(merged(&[], 100), []);
    }

    #[test]
    fn a_part_is_cut_in_two_and_one_of_them_taken_out() {
        let mut p = Parts::whole(1000, 10);
        assert!(!p.cuts());
        assert!(p.split(300) && p.split(700));
        assert_eq!(p.list(), [(0, 300), (300, 700), (700, 1000)]);
        // nothing is taken out yet
        assert!(!p.cuts());
        assert_eq!(p.merged(), [(0, 1000)]);
        assert_eq!((p.at(299), p.at(300), p.at(999), p.at(1000)), (Some(0), Some(1), Some(2), None));
        // too near to an end of a part, at an end, and where nothing is kept
        assert!(!p.split(305) && !p.split(695) && !p.split(300) && !p.split(1000));
        assert!(p.remove(1));
        assert_eq!(p.list(), [(0, 300), (700, 1000)]);
        assert!(p.cuts() && !p.split(500));
        assert_eq!(p.at(500), None);
        // the last part left is not taken out
        assert!(p.remove(0) && !p.remove(0) && !p.remove(7));
        assert_eq!(p.list(), [(700, 1000)]);
    }

    #[test]
    fn every_change_can_be_gone_back_on_and_made_again() {
        let mut p = Parts::whole(1000, 10);
        let mut steps = Steps::default();
        // each change with what was there before it
        for change in [|p: &mut Parts| p.split(300), |p: &mut Parts| p.split(700), |p: &mut Parts| p.remove(1)] {
            let before = p.clone();
            assert!(change(&mut p));
            steps.remember(before);
        }
        p = steps.undo(p.clone()).unwrap();
        assert_eq!(p.list(), [(0, 300), (300, 700), (700, 1000)]);
        p = steps.undo(p.clone()).unwrap();
        p = steps.undo(p.clone()).unwrap();
        assert!(steps.undo(p.clone()).is_none() && !steps.can_undo() && steps.can_redo());
        assert_eq!(p.list(), [(0, 1000)]);
        for _ in 0..3 {
            p = steps.redo(p.clone()).unwrap();
        }
        assert!(steps.redo(p.clone()).is_none());
        assert_eq!(p.list(), [(0, 300), (700, 1000)]);
        // a new change after going back: what was gone back on cannot be made again
        p = steps.undo(p.clone()).unwrap();
        let before = p.clone();
        assert!(p.remove(0));
        steps.remember(before);
        assert!(!steps.can_redo() && steps.can_undo());
        assert_eq!(p.list(), [(300, 700), (700, 1000)]);
        // what changes nothing says so, and is nothing to remember
        let before = p.clone();
        assert!(!p.split(5000) && !p.remove(9));
        assert_eq!(p, before);
        // only so many steps are kept
        let mut many = Steps::default();
        for n in 0..250 {
            many.remember(n);
        }
        let mut back = Vec::new();
        while let Some(n) = many.undo(0) {
            back.push(n);
        }
        assert_eq!((back.len(), back[0], back[99]), (100, 249, 150));
    }

    #[test]
    fn what_is_made_of_the_pointer_goes_with_its_part() {
        let mut p = Parts::whole(1000, 10);
        assert!(p.followed().is_empty());
        let large = Follow { light: true, zoom: 200 };
        assert!(p.set_follow(0, large) && !p.set_follow(0, large) && !p.set_follow(3, large));
        // a size that is not one of those offered is not taken
        assert!(!p.set_follow(0, Follow { light: true, zoom: 170 }));
        // both halves of a part that is cut in two keep it, and stay large from one into the other
        assert!(p.split(400) && p.split(700));
        assert_eq!(p.followed(), [(0, 400), (400, 700), (700, 1000)].map(|part| Followed { part, light: true, zoom: 200, joins: (part.0 > 0, part.1 < 1000) }));
        // only a light in the middle one: its neighbours are large up to it and from it on
        assert!(p.set_follow(1, Follow { light: true, zoom: 100 }));
        assert_eq!(p.followed().iter().map(|f| (f.zoom, f.joins)).collect::<Vec<_>>(), [(200, (false, false)), (100, (true, true)), (200, (false, false))]);
        // taken out, the two that are left follow one another
        assert!(p.remove(1));
        assert_eq!(p.followed().iter().map(|f| (f.part, f.joins)).collect::<Vec<_>>(), [((0, 400), (false, true)), ((700, 1000), (true, false))]);
        assert!(p.set_follow(0, Follow::default()));
        assert_eq!(p.followed().iter().map(|f| (f.part, f.joins)).collect::<Vec<_>>(), [((700, 1000), (false, false))]);
    }

    #[test]
    fn parts_that_were_written_down_are_taken_back_only_if_they_can_be() {
        let mut parts = Parts::whole(1000, 10);
        parts.split(400);
        parts.split(700);
        parts.remove(1);
        parts.set_rate(1, 200);
        let written: Vec<(u64, u64, u32)> = parts.list().iter().enumerate().map(|(i, p)| (p.0, p.1, parts.rate(i))).collect();
        assert_eq!(Parts::kept(1000, 10, &written), Some(parts));
        // none, one over another, past the end, too short, at a pace there is not
        assert_eq!(Parts::kept(1000, 10, &[]), None);
        assert_eq!(Parts::kept(1000, 10, &[(0, 500, 100), (400, 900, 100)]), None);
        assert_eq!(Parts::kept(1000, 10, &[(0, 1001, 100)]), None);
        assert_eq!(Parts::kept(1000, 10, &[(0, 5, 100)]), None);
        assert_eq!(Parts::kept(1000, 10, &[(500, 400, 100)]), None);
        assert_eq!(Parts::kept(1000, 10, &[(0, 1000, 300)]), None);
    }

    #[test]
    fn a_part_has_a_pace_of_its_own_and_its_halves_keep_it() {
        let mut p = Parts::whole(1000, 10);
        assert!(p.pace().is_empty() && p.rate(0) == 100 && p.takes() == 1000);
        assert!(p.split(400));
        assert!(p.set_rate(1, 200) && !p.set_rate(1, 200) && !p.set_rate(5, 50) && !p.set_rate(0, 0));
        assert_eq!(p.pace(), [((400, 1000), 200)]);
        // nothing is cut out by that, and it takes less time
        assert!(!p.cuts());
        assert_eq!(p.takes(), 400 + 300);
        // cut in two, both halves go on as fast; one taken out, the other still does
        assert!(p.split(700));
        assert_eq!((p.rate(0), p.rate(1), p.rate(2)), (100, 200, 200));
        assert!(p.set_rate(2, 50));
        assert_eq!(p.pace(), [((400, 700), 200), ((700, 1000), 50)]);
        assert_eq!(p.takes(), 400 + 150 + 600);
        assert!(p.remove(1));
        assert_eq!((p.list(), p.rate(0), p.rate(1)), (&[(0, 400), (700, 1000)][..], 100, 50));
        assert_eq!(p.takes(), 400 + 600);
        // an end that is moved takes the pace with it
        p.move_edge(1, false, 500);
        assert_eq!(p.pace(), [((500, 1000), 50)]);
        // back at the pace it was recorded at, nothing is said of it
        assert!(p.set_rate(1, 100) && p.pace().is_empty());
    }

    #[test]
    fn times_are_counted_at_the_pace_of_each_stretch() {
        let pace = [((1000, 2000), 200), ((3000, 6000), 50), ((6000, 7000), 150)];
        assert_eq!((rate_at(&pace, 999), rate_at(&pace, 1000), rate_at(&pace, 1999), rate_at(&pace, 2000), rate_at(&pace, 6500), rate_at(&[], 5)), (100, 200, 200, 100, 150, 100));
        // as it was recorded, twice as fast, half as fast, and over several stretches
        assert_eq!(paced(&pace, 0, 1000), 1000);
        assert_eq!(paced(&pace, 1000, 2000), 500);
        assert_eq!(paced(&pace, 1200, 1500), 150);
        assert_eq!(paced(&pace, 3000, 4000), 2000);
        assert_eq!(paced(&pace, 0, 7000), 1000 + 500 + 1000 + 6000 + 667);
        assert_eq!(paced(&pace, 6000, 6001), 1);
        assert_eq!((paced(&pace, 500, 500), paced(&pace, 900, 100), paced(&[], 3, 10)), (0, 0, 7));
        // a later time is never earlier, and two pictures a step apart never meet, at any pace
        for rate in RATES {
            let pace = [((0, 90_000), rate)];
            let times: Vec<u64> = (0..90).map(|i| paced(&pace, 0, i * 1000)).collect();
            assert!(times.windows(2).all(|pair| pair[0] < pair[1]), "at {rate}");
            assert_eq!(paced(&pace, 0, 90_000), 90_000 * 100 / rate as u64, "at {rate}");
        }
    }

    #[test]
    fn an_edge_goes_no_further_than_the_part_beside_it() {
        let mut p = Parts::whole(1000, 10);
        p.split(300);
        p.split(700);
        p.remove(1);
        // the end of the first part: into the gap, up to the next part, back to its own start
        p.move_edge(0, true, 450);
        assert_eq!(p.list(), [(0, 450), (700, 1000)]);
        p.move_edge(0, true, 900);
        assert_eq!(p.list(), [(0, 700), (700, 1000)]);
        p.move_edge(0, true, 0);
        assert_eq!(p.list(), [(0, 10), (700, 1000)]);
        // the start of the second: back to the first part, on to its own end
        p.move_edge(1, false, 0);
        assert_eq!(p.list(), [(0, 10), (10, 1000)]);
        p.move_edge(1, false, 5000);
        assert_eq!(p.list(), [(0, 10), (990, 1000)]);
        // the ends of the recording
        p.move_edge(1, true, 5000);
        p.move_edge(0, false, 0);
        assert_eq!(p.list(), [(0, 10), (990, 1000)]);
        // a part that is not there
        p.move_edge(9, true, 5);
        assert_eq!(p.list(), [(0, 10), (990, 1000)]);
    }

    #[test]
    fn a_part_starts_or_ends_at_the_picture_on_the_screen() {
        let mut p = Parts::whole(1000, 10);
        // the ends of the recording are cut off
        assert!(p.start_here(200) && p.end_here(800));
        assert_eq!(p.list(), [(200, 800)]);
        // where nothing is kept: the part beside it takes it in again
        assert!(p.start_here(100) && p.end_here(950));
        assert_eq!(p.list(), [(100, 950)]);
        p.split(500);
        p.remove(0);
        assert_eq!(p.list(), [(500, 950)]);
        // before everything that is kept there is no part to end
        assert!(!p.end_here(300) && !p.end_here(500));
        assert!(p.start_here(300));
        assert_eq!(p.list(), [(300, 950)]);
        // never shorter than the least, never into the next part
        let before = p.clone();
        assert!(p.start_here(949));
        assert_eq!(p.list(), [(940, 950)]);
        p = before;
        p.split(600);
        assert!(p.end_here(900));
        assert_eq!(p.list(), [(300, 600), (600, 900)]);
        assert!(p.end_here(601));
        assert_eq!(p.list(), [(300, 600), (600, 610)]);
        assert!(!p.start_here(1000));
    }

    #[test]
    fn the_sound_is_cut_in_pieces_of_its_own_and_some_of_them_muted() {
        let mut h = Hush::whole(1000, 10);
        assert!(!h.hushes() && h.quiet().is_empty());
        assert!(h.split(300) && h.split(700));
        assert_eq!(h.pieces(), [((0, 300), false), ((300, 700), false), ((700, 1000), false)]);
        // too near a cut, on one, and past the end
        assert!(!h.split(305) && !h.split(300) && !h.split(1000));
        assert_eq!((h.at(0), h.at(299), h.at(300), h.at(999), h.at(1000)), (Some(0), Some(0), Some(1), Some(2), None));
        // the middle piece is muted, then the last: the two are one stretch of silence
        assert!(h.set_muted(1, true) && !h.set_muted(1, true));
        assert_eq!(h.quiet(), [(300, 700)]);
        assert!(h.set_muted(2, true));
        assert_eq!(h.quiet(), [(300, 1000)]);
        // a muted piece cut in two gives two muted halves
        assert!(h.split(500));
        assert_eq!(h.pieces()[1..3], [((300, 500), true), ((500, 700), true)]);
        // the whole sound off is all of it quiet, whatever the pieces
        assert!(h.set_off(true) && !h.set_off(true));
        assert_eq!(h.quiet(), [(0, 1000)]);
        assert!(h.set_off(false));
        assert_eq!(h.quiet(), [(300, 1000)]);
    }

    #[test]
    fn a_cut_in_the_sound_moves_no_further_than_the_pieces_beside_it() {
        let mut h = Hush::whole(1000, 10);
        h.split(300);
        h.split(700);
        // the end of the first piece is the start of the second
        h.move_edge(0, true, 350);
        assert_eq!(h.cuts(), [350, 700]);
        h.move_edge(1, false, 900);
        assert_eq!(h.cuts(), [690, 700]);
        h.move_edge(2, false, 0);
        assert_eq!(h.cuts(), [690, 700]);
        h.move_edge(2, false, 800);
        assert_eq!(h.cuts(), [690, 800]);
        // the start of the sound and its end stay
        h.move_edge(0, false, 100);
        h.move_edge(2, true, 900);
        assert_eq!(h.cuts(), [690, 800]);
    }

    #[test]
    fn pieces_of_the_sound_that_were_written_down_are_taken_back_only_if_they_can_be() {
        let h = Hush::kept(1000, 10, &[300, 700], &[false, true, false], true, Vec::new()).unwrap();
        assert_eq!((h.pieces()[1], h.off()), (((300, 700), true), true));
        assert!(Hush::kept(1000, 10, &[], &[true], false, Vec::new()).is_some());
        // out of order, too short, past the end, and a flag too few
        assert!(Hush::kept(1000, 10, &[700, 300], &[false; 3], false, Vec::new()).is_none());
        assert!(Hush::kept(1000, 10, &[300, 305], &[false; 3], false, Vec::new()).is_none());
        assert!(Hush::kept(1000, 10, &[995], &[false; 2], false, Vec::new()).is_none());
        assert!(Hush::kept(1000, 10, &[300], &[false], false, Vec::new()).is_none());
        // a voice for each piece, or none at all
        let dub = Dub { name: "a".into(), at: 300 };
        let h = Hush::kept(1000, 10, &[300], &[false; 2], false, vec![None, Some(dub.clone())]).unwrap();
        assert_eq!(h.voice(1), Some(&dub));
        assert!(Hush::kept(1000, 10, &[300], &[false; 2], false, vec![None]).is_none());
    }

    #[test]
    fn a_voice_said_anew_takes_the_place_of_the_sound_of_its_piece_and_stays_where_it_was_said() {
        let mut h = Hush::whole(1000, 10);
        assert!(h.split(300) && h.split(700) && h.set_muted(1, true));
        let dub = Dub { name: "voice".into(), at: 300 };
        // the muted piece is heard again, with its new voice
        assert!(h.set_voice(1, Some(dub.clone())) && !h.set_voice(1, Some(dub.clone())));
        assert!(!h.muted(1) && h.hushes());
        assert_eq!(h.quiet(), [(300, 700)]);
        assert_eq!(h.voiced(), [((300, 700), dub.clone())]);
        // cut in two, both halves keep the voice, which is still heard as one
        assert!(h.split(500));
        assert_eq!((h.voice(1), h.voice(2)), (Some(&dub), Some(&dub)));
        assert_eq!(h.voiced(), [((300, 700), dub.clone())]);
        // its edge moved, the voice stays at its time
        h.move_edge(1, false, 350);
        assert_eq!(h.voiced(), [((350, 700), dub.clone())]);
        // a muted half is not heard, nor anything with the sound off
        assert!(h.set_muted(2, true));
        assert_eq!(h.voiced(), [((350, 500), dub.clone())]);
        assert_eq!(h.quiet(), [(350, 700)]);
        assert!(h.set_off(true) && h.voiced().is_empty());
        // taken away, the piece is heard as it was recorded
        let mut h = Hush::whole(1000, 10);
        assert!(h.set_voice(0, Some(dub)) && h.set_voice(0, None));
        assert!(!h.hushes() && h.quiet().is_empty());
    }
}
