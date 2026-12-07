//! What is drawn over a recording: notes, each a stretch of the recording's time with the
//! shapes that are shown on its pictures during that time. Times are in units of the
//! recording's track.

use crate::cuts::Part;
use crate::render::Shape;

/// The shapes shown over the recording from a time up to, but not including, another.
#[derive(Clone, Debug)]
pub struct Note {
    pub span: Part,
    pub shapes: Vec<Shape>,
}

/// The notes of one recording, in the order of their times. Two notes may touch but never
/// overlap, so at any time there is one note or none, and none is shorter than `least`.
#[derive(Clone, Debug)]
pub struct Notes {
    length: u64,
    least: u64,
    list: Vec<Note>,
}

impl Notes {
    pub fn new(length: u64, least: u64) -> Notes {
        Notes { length, least: least.clamp(1, length.max(1)), list: Vec::new() }
    }

    pub fn list(&self) -> &[Note] {
        &self.list
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// When each note starts and ends.
    pub fn spans(&self) -> Vec<Part> {
        self.list.iter().map(|n| n.span).collect()
    }

    /// The note that is shown at a time.
    pub fn at(&self, time: u64) -> Option<usize> {
        self.list.iter().position(|n| n.span.0 <= time && time < n.span.1)
    }

    /// The time a new note would take that is begun at `time`, where no note is shown: from
    /// there for `long`, or less where the next note or the end of the recording comes
    /// sooner. With less room after `time` than `short` it starts earlier, as far as the note
    /// before it lets it: a note begun on the last picture of a recording is not one that
    /// nobody sees. `None` when there is no room for a note at all.
    pub fn room(&self, time: u64, long: u64, short: u64) -> Option<Part> {
        if self.at(time).is_some() || time >= self.length {
            return None;
        }
        let before = self.list.iter().rev().find(|n| n.span.1 <= time).map_or(0, |n| n.span.1);
        let after = self.list.iter().find(|n| n.span.0 > time).map_or(self.length, |n| n.span.0);
        let end = time.saturating_add(long.max(self.least)).min(after);
        let start = time.min(end.saturating_sub(short.clamp(self.least, long.max(self.least)))).max(before);
        (end >= start + self.least).then_some((start, end))
    }

    /// Begins a note at `time` with these shapes, and says which one it is.
    pub fn add(&mut self, time: u64, long: u64, short: u64, shapes: Vec<Shape>) -> Option<usize> {
        let span = self.room(time, long, short)?;
        let i = self.list.iter().position(|n| n.span.0 > span.0).unwrap_or(self.list.len());
        self.list.insert(i, Note { span, shapes });
        Some(i)
    }

    /// Puts a note among the others as it is, where its time is free. Used to show what a
    /// recording with notes looks like.
    pub fn put(&mut self, note: Note) -> bool {
        let (from, to) = note.span;
        if to > self.length || to < from + self.least || self.list.iter().any(|n| n.span.0 < to && from < n.span.1) {
            return false;
        }
        let i = self.list.iter().position(|n| n.span.0 > from).unwrap_or(self.list.len());
        self.list.insert(i, note);
        true
    }

    pub fn set_shapes(&mut self, i: usize, shapes: Vec<Shape>) {
        if let Some(n) = self.list.get_mut(i) {
            n.shapes = shapes;
        }
    }

    pub fn remove(&mut self, i: usize) -> bool {
        if i >= self.list.len() {
            return false;
        }
        self.list.remove(i);
        true
    }

    /// A note is shown at `time` that can be cut in two there.
    pub fn splits(&self, time: u64) -> bool {
        self.at(time).is_some_and(|i| {
            let (from, to) = self.list[i].span;
            time >= from + self.least && time + self.least <= to
        })
    }

    /// Cuts the note shown at `time` in two there, if both halves are long enough. Each half
    /// has all the shapes: what is drawn stays on the screen as long as before, and can now
    /// be changed for a part of that time.
    pub fn split(&mut self, time: u64) -> bool {
        if !self.splits(time) {
            return false;
        }
        let Some(i) = self.at(time) else { return false };
        let mut second = self.list[i].clone();
        self.list[i].span.1 = time;
        second.span.0 = time;
        self.list.insert(i + 1, second);
        true
    }

    /// Moves the start of a note (or its end) to `time`, as far as its own other end and the
    /// note beside it let it go.
    pub fn move_edge(&mut self, i: usize, end: bool, time: u64) {
        let Some(&Note { span: (from, to), .. }) = self.list.get(i) else { return };
        if end {
            let room = self.list.get(i + 1).map_or(self.length, |next| next.span.0);
            self.list[i].span.1 = time.clamp(from + self.least, room.max(from + self.least));
        } else {
            let room = if i > 0 { self.list[i - 1].span.1 } else { 0 };
            self.list[i].span.0 = time.clamp(room.min(to - self.least), to - self.least);
        }
    }

    /// Moves a whole note so that it starts at `time`, as far as the notes beside it and the
    /// ends of the recording let it go. It stays as long as it is.
    pub fn shift(&mut self, i: usize, time: u64) {
        let Some(&Note { span: (from, to), .. }) = self.list.get(i) else { return };
        let long = to - from;
        let first = if i > 0 { self.list[i - 1].span.1 } else { 0 };
        let last = self.list.get(i + 1).map_or(self.length, |next| next.span.0).saturating_sub(long);
        let start = time.clamp(first.min(last), last.max(first));
        self.list[i].span = (start, start + long);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Color32;

    fn line(n: f32) -> Vec<Shape> {
        vec![Shape::Line { a: [n, n], b: [n + 10.0, n], color: Color32::RED, width: 2.0 }]
    }

    fn notes(spans: &[Part]) -> Notes {
        let mut notes = Notes::new(1000, 10);
        for (n, span) in spans.iter().enumerate() {
            assert!(notes.put(Note { span: *span, shapes: line(n as f32) }));
        }
        notes
    }

    #[test]
    fn a_note_begins_where_it_is_drawn_and_takes_the_room_there_is() {
        let mut n = Notes::new(1000, 10);
        assert!(n.is_empty() && n.at(0).is_none());
        // from where it is drawn for as long as asked
        assert_eq!(n.add(200, 90, 30, line(1.0)), Some(0));
        assert_eq!(n.spans(), [(200, 290)]);
        assert_eq!((n.at(199), n.at(200), n.at(289), n.at(290)), (None, Some(0), Some(0), None));
        // up to the next note, and in front of it in the list
        assert_eq!(n.add(150, 90, 30, line(2.0)), Some(0));
        assert_eq!(n.spans(), [(150, 200), (200, 290)]);
        // up to the end of the recording; near the end it starts earlier, to be seen at all
        assert_eq!(n.add(950, 90, 30, line(3.0)), Some(2));
        assert_eq!(n.spans()[2], (950, 1000));
        n.remove(2);
        assert_eq!(n.add(996, 90, 30, line(3.0)), Some(2));
        assert_eq!(n.spans()[2], (970, 1000));
        // just before a note there is little room after it: it starts earlier, as far as
        // the note before it lets it
        assert_eq!(n.room(195, 90, 30), None);
        assert_eq!(n.room(145, 90, 30), Some((120, 150)));
        assert_eq!(n.room(960, 90, 30), Some((940, 970)));
        assert_eq!(n.room(968, 90, 30), Some((940, 970)));
        // never shorter than the least a note is
        assert_eq!(n.room(968, 90, 5), Some((960, 970)));
        // where a note is shown, past the end, and in a gap that is too small: none
        assert_eq!((n.room(160, 90, 30), n.room(1000, 90, 30), n.room(5000, 90, 30)), (None, None, None));
        let tight = notes(&[(100, 200), (205, 300)]);
        assert_eq!(tight.room(202, 90, 30), None);
        // a note that would lie on another, past the end or be too short is not put
        let mut n = notes(&[(100, 200)]);
        for span in [(150, 250), (50, 101), (990, 1001), (300, 305)] {
            assert!(!n.put(Note { span, shapes: Vec::new() }), "{span:?}");
        }
        assert!(n.put(Note { span: (200, 300), shapes: Vec::new() }) && n.put(Note { span: (0, 100), shapes: Vec::new() }));
        assert_eq!(n.spans(), [(0, 100), (100, 200), (200, 300)]);
    }

    #[test]
    fn a_note_is_cut_in_two_with_its_shapes_in_both_halves() {
        let mut n = notes(&[(100, 400), (500, 600)]);
        assert!(n.split(250));
        assert_eq!(n.spans(), [(100, 250), (250, 400), (500, 600)]);
        assert!(n.list()[..2].iter().all(|note| matches!(note.shapes[..], [Shape::Line { a: [0.0, 0.0], .. }])));
        // the halves are then each their own
        n.set_shapes(1, line(7.0));
        assert!(matches!(n.list()[0].shapes[..], [Shape::Line { a: [0.0, 0.0], .. }]) && matches!(n.list()[1].shapes[..], [Shape::Line { a: [7.0, 7.0], .. }]));
        // too near to an end, at an end, and where no note is shown
        assert!(!n.split(105) && !n.split(245) && !n.split(250) && !n.split(450) && !n.split(600));
        assert!(n.remove(0) && !n.remove(5));
        assert_eq!(n.spans(), [(250, 400), (500, 600)]);
        n.set_shapes(9, line(1.0));
    }

    #[test]
    fn a_note_is_moved_and_made_longer_no_further_than_the_notes_beside_it() {
        let mut n = notes(&[(100, 200), (300, 400), (600, 700)]);
        // the ends of the one in the middle
        n.move_edge(1, true, 550);
        assert_eq!(n.spans()[1], (300, 550));
        n.move_edge(1, true, 900);
        assert_eq!(n.spans()[1], (300, 600));
        n.move_edge(1, true, 0);
        assert_eq!(n.spans()[1], (300, 310));
        n.move_edge(1, false, 0);
        assert_eq!(n.spans()[1], (200, 310));
        n.move_edge(1, false, 900);
        assert_eq!(n.spans()[1], (300, 310));
        // the ends of the recording
        n.move_edge(0, false, 0);
        n.move_edge(2, true, 5000);
        assert_eq!(n.spans(), [(0, 200), (300, 310), (600, 1000)]);
        n.move_edge(9, true, 5);
        // as a whole it keeps its length
        let mut n = notes(&[(100, 200), (300, 400), (600, 700)]);
        n.shift(1, 450);
        assert_eq!(n.spans()[1], (450, 550));
        n.shift(1, 900);
        assert_eq!(n.spans()[1], (500, 600));
        n.shift(1, 0);
        assert_eq!(n.spans()[1], (200, 300));
        n.shift(0, 0);
        n.shift(2, 5000);
        assert_eq!(n.spans(), [(0, 100), (200, 300), (900, 1000)]);
        // with no room to move it stays
        let mut n = notes(&[(0, 500), (500, 1000)]);
        n.shift(0, 300);
        n.shift(1, 100);
        assert_eq!(n.spans(), [(0, 500), (500, 1000)]);
    }
}
