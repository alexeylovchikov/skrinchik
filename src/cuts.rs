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

/// The parts of one recording, as the time line shows them. Two parts may touch (that is a
/// recording cut in two with nothing taken out) but never overlap, and none is shorter than
/// `least`.
#[derive(Debug, Clone, PartialEq)]
pub struct Parts {
    length: u64,
    least: u64,
    list: Vec<Part>,
}

impl Parts {
    /// The whole recording as one part.
    pub fn whole(length: u64, least: u64) -> Parts {
        Parts { length, least: least.clamp(1, length.max(1)), list: vec![(0, length)] }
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
        self.change(list)
    }

    /// Takes a part out. The last one left stays: a recording of nothing cannot be saved.
    pub fn remove(&mut self, i: usize) -> bool {
        if i >= self.list.len() || self.list.len() < 2 {
            return false;
        }
        let mut list = self.list.clone();
        list.remove(i);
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
}
