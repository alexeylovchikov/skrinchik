//! What is drawn over a recording: notes, each one shape with the stretch of the recording's
//! time it is shown for. Times are in units of the recording's track.
//!
//! On the time line every note is a strip of its own. The strips lie in rows, and no two in
//! a row are shown at the same time, so two notes that are seen together lie in two rows,
//! one above the other. What is drawn later lies over what was drawn before it, as on a
//! screenshot, whatever the rows are.

use crate::cuts::Part;
use crate::render::Shape;
use egui::Color32;

/// A shape shown over the recording from a time up to, but not including, another.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    /// Its own number, which it keeps whatever is done to it and to the others.
    pub id: u64,
    /// The note it was cut off from, or itself: the halves of a numbered mark that was cut
    /// in two are one mark, and count as one.
    pub origin: u64,
    pub span: Part,
    /// The row of the time line its strip lies in; the first is the lowest.
    pub row: usize,
    pub shape: Shape,
}

/// The notes of one recording, in the order they lie over each other: the last is on top.
/// None is shorter than `least`, and no two in a row overlap.
#[derive(Clone, Debug, PartialEq)]
pub struct Notes {
    length: u64,
    least: u64,
    next: u64,
    list: Vec<Note>,
}

/// What the editor of the picture holds for one of its shapes while it draws over the
/// recording.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Held {
    /// The shape of a note that is on the screen now.
    Note(u64),
    /// Nothing to see: it stands for a numbered mark that is not on the screen now, so that
    /// the marks that are keep their numbers.
    Hidden(u64),
    /// A text with nothing written in it yet, which is no note until something is.
    Begun,
}

/// What `Notes::take` did.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Took {
    /// A shape was changed, or the order they lie in.
    pub changed: bool,
    /// A note was begun or taken away.
    pub other: bool,
}

/// A text with nothing written in it yet: it is on the sheet only while it is being written.
fn blank(shape: &Shape) -> bool {
    matches!(shape, Shape::Text { text, .. } if text.trim().is_empty())
}

fn numbered(shape: &Shape) -> bool {
    matches!(shape, Shape::Number { .. })
}

/// A numbered mark nobody sees, far off the sheet: it only counts.
fn unseen() -> Shape {
    Shape::Number { pos: [-100_000.0, -100_000.0], radius: 0.5, color: Color32::TRANSPARENT, fill: Color32::TRANSPARENT, border: Color32::TRANSPARENT }
}

impl Notes {
    pub fn new(length: u64, least: u64) -> Notes {
        Notes { length, least: least.clamp(1, length.max(1)), next: 1, list: Vec::new() }
    }

    /// The notes as they were written down, in the order they lie over each other: for each
    /// when it is seen, its row, which of them it was cut off from (itself, or one before
    /// it) and its shape. None if they are not notes a recording this long can have.
    pub fn kept(length: u64, least: u64, notes: Vec<(Part, usize, usize, Shape)>) -> Option<Notes> {
        let mut out = Notes::new(length, least);
        for (i, (span, row, origin, shape)) in notes.into_iter().enumerate() {
            let fits = span.1 <= length && span.1 >= span.0.saturating_add(out.least) && origin <= i && row < 64;
            let free = out.list.iter().all(|n| n.row != row || n.span.1 <= span.0 || span.1 <= n.span.0);
            if !fits || !free {
                return None;
            }
            let id = out.next;
            out.next += 1;
            let origin = out.list.get(origin).map_or(id, |o| o.origin);
            out.list.push(Note { id, origin, span, row, shape });
        }
        Some(out)
    }

    pub fn list(&self) -> &[Note] {
        &self.list
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn get(&self, id: u64) -> Option<&Note> {
        self.list.iter().find(|n| n.id == id)
    }

    fn index(&self, id: u64) -> Option<usize> {
        self.list.iter().position(|n| n.id == id)
    }

    /// How many rows the strips lie in.
    pub fn rows(&self) -> usize {
        self.list.iter().map(|n| n.row + 1).max().unwrap_or(0)
    }

    /// The note whose strip lies in `row` at `time`.
    pub fn at(&self, row: usize, time: u64) -> Option<u64> {
        self.list.iter().find(|n| n.row == row && n.span.0 <= time && time < n.span.1).map(|n| n.id)
    }

    /// Nothing but the note `but` lies in `row` during `span`.
    fn free(&self, row: usize, span: Part, but: Option<u64>) -> bool {
        !self.list.iter().any(|n| n.row == row && Some(n.id) != but && n.span.0 < span.1 && span.0 < n.span.1)
    }

    /// What the editor of the picture is to hold while the recording stands at `time`: for
    /// each shape what it is, in the order they lie over each other.
    pub fn wanted(&self, time: u64) -> Vec<Held> {
        let shown = |n: &Note| n.span.0 <= time && time < n.span.1;
        // a mark is counted once: by what is seen of it, or else by the first of its parts
        let mut counted: Vec<u64> = self.list.iter().filter(|n| numbered(&n.shape) && shown(n)).map(|n| n.origin).collect();
        let mut out = Vec::new();
        for n in &self.list {
            if shown(n) {
                out.push(Held::Note(n.id));
            } else if numbered(&n.shape) && !counted.contains(&n.origin) {
                counted.push(n.origin);
                out.push(Held::Hidden(n.id));
            }
        }
        out
    }

    /// The shapes for `wanted`.
    pub fn shapes(&self, wanted: &[Held]) -> Vec<Shape> {
        wanted
            .iter()
            .filter_map(|held| match held {
                Held::Note(id) => self.get(*id).map(|n| n.shape.clone()),
                Held::Hidden(_) => Some(unseen()),
                Held::Begun => None,
            })
            .collect()
    }

    /// Begins a note at `time` with this shape, and says which one it is. It lasts `long`,
    /// or up to the end of the recording where that comes sooner; with less room after `time`
    /// than `short` it starts earlier: a note begun on the last picture of a recording is
    /// not one that nobody sees. Its strip lies in the lowest row that is free for that
    /// time, and the shape on top of the others.
    pub fn add(&mut self, time: u64, long: u64, short: u64, shape: Shape) -> u64 {
        let long = long.max(self.least);
        let end = time.saturating_add(long).min(self.length);
        let start = time.min(end.saturating_sub(short.clamp(self.least, long)));
        let span = (start, end.max(start + self.least));
        let row = (0..).find(|row| self.free(*row, span, None)).unwrap_or(0);
        self.put(span, row, shape)
    }

    /// Puts a note where it is said to be, as it is.
    pub fn put(&mut self, span: Part, row: usize, shape: Shape) -> u64 {
        let id = self.next;
        self.next += 1;
        self.list.push(Note { id, origin: id, span, row, shape });
        id
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let Some(i) = self.index(id) else { return false };
        self.list.remove(i);
        self.close_rows();
        true
    }

    /// Leaves no row empty under one with a strip in it.
    pub fn close_rows(&mut self) {
        let mut used: Vec<usize> = self.list.iter().map(|n| n.row).collect();
        used.sort_unstable();
        used.dedup();
        for n in &mut self.list {
            n.row = used.binary_search(&n.row).unwrap_or(0);
        }
    }

    /// The note can be cut in two at `time`.
    pub fn splits(&self, id: u64, time: u64) -> bool {
        self.get(id).is_some_and(|n| time >= n.span.0 + self.least && time + self.least <= n.span.1)
    }

    /// Cuts a note in two at `time`, if both halves are long enough. Each half has the
    /// shape: it stays on the screen as long as before, and can now be changed for a part of
    /// that time. The half from `time` on is the note that was cut; the one before it is new.
    pub fn split(&mut self, id: u64, time: u64) -> bool {
        if !self.splits(id, time) {
            return false;
        }
        let Some(i) = self.index(id) else { return false };
        let mut first = self.list[i].clone();
        first.id = self.next;
        self.next += 1;
        first.span.1 = time;
        self.list[i].span.0 = time;
        self.list.insert(i, first);
        true
    }

    /// Moves the start of a note (or its end) to `time`, as far as its own other end and the
    /// strip beside it in its row let it go.
    pub fn move_edge(&mut self, id: u64, end: bool, time: u64) {
        let Some(i) = self.index(id) else { return };
        let Note { span: (from, to), row, .. } = self.list[i];
        let others = || self.list.iter().filter(|n| n.row == row && n.id != id);
        if end {
            let room = others().filter(|n| n.span.0 >= to).map(|n| n.span.0).min().unwrap_or(self.length);
            self.list[i].span.1 = time.clamp(from + self.least, room.max(from + self.least));
        } else {
            let room = others().filter(|n| n.span.1 <= from).map(|n| n.span.1).max().unwrap_or(0);
            self.list[i].span.0 = time.clamp(room.min(to - self.least), to - self.least);
        }
    }

    /// Where a strip `long` would start in `row` if it is to start as near to `start` as the
    /// other strips there (the note `but` not counted) and the ends of the recording let it.
    fn fit(&self, row: usize, long: u64, start: u64, but: u64) -> Option<u64> {
        let mut taken: Vec<Part> = self.list.iter().filter(|n| n.row == row && n.id != but).map(|n| n.span).collect();
        taken.sort_unstable();
        let mut best: Option<u64> = None;
        let mut from = 0;
        for (a, b) in taken.into_iter().chain([(self.length, self.length)]) {
            if a >= from + long {
                let here = start.clamp(from, a - long);
                if best.is_none_or(|best| here.abs_diff(start) < best.abs_diff(start)) {
                    best = Some(here);
                }
            }
            from = from.max(b);
        }
        best
    }

    /// Moves a whole note so that it starts at `start` in `row`, or as near to that as the
    /// other strips of the row let it; where the row has no room for it at all it stays in
    /// its own. It stays as long as it is, and goes no higher than one row above the others.
    pub fn place(&mut self, id: u64, row: usize, start: u64) {
        let Some(i) = self.index(id) else { return };
        let Note { span: (from, to), row: own, .. } = self.list[i];
        let top = self.list.iter().filter(|n| n.id != id).map(|n| n.row + 1).max().unwrap_or(0);
        let long = to - from;
        for row in [row.min(top), own] {
            if let Some(start) = self.fit(row, long, start, id) {
                (self.list[i].span, self.list[i].row) = ((start, start + long), row);
                return;
            }
        }
    }

    /// Takes what the editor of the picture holds now (`shapes`) into the notes. `held` is
    /// what it held when it was last looked at, and is brought up to date. A shape that is
    /// new begins a note at `time` (see `add`), one that is gone takes its note with it, one
    /// that is changed changes its note, and the order of the shapes becomes the order the
    /// notes lie over each other in.
    ///
    /// The editor knows its shapes only by their places, so which is which is found out
    /// here: a shape that is as it was is the one it was, also at another place; of the
    /// rest, each new one is taken for the first of its kind that is still unaccounted for.
    pub fn take(&mut self, held: &mut Vec<(Held, Shape)>, shapes: &[Shape], time: u64, long: u64, short: u64) -> Took {
        let mut took = Took::default();
        let mut from: Vec<Option<usize>> = vec![None; shapes.len()];
        let mut used = vec![false; held.len()];
        for (i, shape) in shapes.iter().enumerate().take(held.len()) {
            if held[i].1 == *shape {
                (from[i], used[i]) = (Some(i), true);
            }
        }
        for (i, shape) in shapes.iter().enumerate() {
            if from[i].is_none() {
                if let Some(j) = (0..held.len()).find(|&j| !used[j] && held[j].1 == *shape) {
                    (from[i], used[j]) = (Some(j), true);
                }
            }
        }
        for (i, shape) in shapes.iter().enumerate() {
            if from[i].is_none() {
                let kind = std::mem::discriminant(shape);
                if let Some(j) = (0..held.len()).find(|&j| !used[j] && !matches!(held[j].0, Held::Hidden(_)) && std::mem::discriminant(&held[j].1) == kind) {
                    (from[i], used[j]) = (Some(j), true);
                }
            }
        }
        let mut now: Vec<(Held, Shape)> = Vec::with_capacity(shapes.len());
        for (i, shape) in shapes.iter().enumerate() {
            let was = from[i].map(|j| &held[j]);
            let what = match was {
                Some((Held::Note(id), before)) => {
                    if before != shape {
                        if let Some(n) = self.index(*id) {
                            self.list[n].shape = shape.clone();
                            took.changed = true;
                        }
                    }
                    Held::Note(*id)
                }
                Some((Held::Hidden(id), _)) => Held::Hidden(*id),
                Some((Held::Begun, _)) | None if blank(shape) => Held::Begun,
                Some((Held::Begun, _)) | None => {
                    took.other = true;
                    Held::Note(self.add(time, long, short, shape.clone()))
                }
            };
            now.push((what, shape.clone()));
        }
        for (j, (what, _)) in held.iter().enumerate() {
            if let (false, Held::Note(id)) = (used[j], what) {
                took.other |= self.remove(*id);
            }
        }
        // the notes the editor holds take, in its order, the places they have among all
        let ids: Vec<u64> = now.iter().filter_map(|(what, _)| if let Held::Note(id) | Held::Hidden(id) = what { Some(*id) } else { None }).collect();
        let places: Vec<usize> = (0..self.list.len()).filter(|n| ids.contains(&self.list[*n].id)).collect();
        if places.len() == ids.len() && places.iter().zip(&ids).any(|(n, id)| self.list[*n].id != *id) {
            let mut moved: Vec<Option<Note>> = ids.iter().map(|id| self.get(*id).cloned()).collect();
            for (n, note) in places.iter().zip(moved.iter_mut()) {
                if let Some(note) = note.take() {
                    self.list[*n] = note;
                }
            }
            took.changed = true;
        }
        *held = now;
        took
    }

    /// What is to be drawn on the pictures of the recording: stretches of its time that
    /// follow each other, none on another, each with the shapes that are seen then, in the
    /// order they lie over each other (and the unseen marks that keep the numbers right).
    /// Where nothing is seen there is no stretch.
    pub fn flat(&self) -> Vec<(Part, Vec<Shape>)> {
        let mut times: Vec<u64> = self.list.iter().flat_map(|n| [n.span.0, n.span.1]).collect();
        times.sort_unstable();
        times.dedup();
        let mut out: Vec<(Part, Vec<Shape>)> = Vec::new();
        for pair in times.windows(2) {
            let wanted = self.wanted(pair[0]);
            if !wanted.iter().any(|held| matches!(held, Held::Note(_))) {
                continue;
            }
            let shapes = self.shapes(&wanted);
            match out.last_mut() {
                // the two halves of a note that was cut in two and not changed since
                Some((span, before)) if span.1 == pair[0] && *before == shapes => span.1 = pair[1],
                _ => out.push(((pair[0], pair[1]), shapes)),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(n: f32) -> Shape {
        Shape::Line { a: [n, n], b: [n + 10.0, n], color: Color32::RED, width: 2.0 }
    }

    fn frame(n: f32) -> Shape {
        Shape::Rect { a: [n, n], b: [n + 10.0, n + 10.0], color: Color32::RED, width: 2.0, fill: Color32::TRANSPARENT, angle: 0.0 }
    }

    fn mark(n: f32) -> Shape {
        Shape::Number { pos: [n, n], radius: 10.0, color: Color32::BLACK, fill: Color32::WHITE, border: Color32::TRANSPARENT }
    }

    fn text(words: &str) -> Shape {
        Shape::Text { pos: [5.0, 5.0], text: words.into(), color: Color32::WHITE, size: 20.0, fill: Color32::TRANSPARENT, outline: Color32::TRANSPARENT, font: crate::render::FontChoice::Sans, area: [0.0, 0.0], angle: 0.0 }
    }

    /// Notes with a strip in the first row for each span.
    fn notes(spans: &[Part]) -> Notes {
        let mut notes = Notes::new(1000, 10);
        for (n, span) in spans.iter().enumerate() {
            notes.put(*span, 0, line(n as f32));
        }
        notes
    }

    fn places(n: &Notes) -> Vec<(u64, Part, usize)> {
        n.list().iter().map(|n| (n.id, n.span, n.row)).collect()
    }

    /// The editor of the picture as the notes see it: its shapes, and what they stand for.
    struct Editor {
        shapes: Vec<Shape>,
        held: Vec<(Held, Shape)>,
    }

    impl Editor {
        fn at(notes: &Notes, time: u64) -> Editor {
            let wanted = notes.wanted(time);
            let shapes = notes.shapes(&wanted);
            Editor { held: wanted.into_iter().zip(shapes.clone()).collect(), shapes }
        }

        fn give(&mut self, notes: &mut Notes, time: u64) -> Took {
            notes.take(&mut self.held, &self.shapes, time, 90, 30)
        }

        fn ids(&self) -> Vec<Held> {
            self.held.iter().map(|h| h.0).collect()
        }
    }

    #[test]
    fn a_note_begins_where_it_is_drawn_in_the_lowest_row_that_is_free() {
        let mut n = Notes::new(1000, 10);
        assert!(n.is_empty() && n.rows() == 0 && n.at(0, 0).is_none());
        // from where it is drawn for as long as asked
        let a = n.add(200, 90, 30, line(1.0));
        assert_eq!(places(&n), [(a, (200, 290), 0)]);
        assert_eq!((n.at(0, 199), n.at(0, 200), n.at(0, 289), n.at(0, 290), n.at(1, 250)), (None, Some(a), Some(a), None, None));
        // one that is seen at the same time lies a row higher, and keeps its whole length
        let b = n.add(250, 90, 30, line(2.0));
        let c = n.add(289, 90, 30, line(3.0));
        assert_eq!(places(&n)[1..], [(b, (250, 340), 1), (c, (289, 379), 2)]);
        // where the first row is free again, it is taken
        let d = n.add(290, 90, 30, line(4.0));
        assert_eq!((n.get(d).unwrap().span, n.get(d).unwrap().row, n.rows()), ((290, 380), 0, 3));
        // up to the end of the recording; near the end it starts earlier, to be seen at all
        let e = n.add(950, 90, 30, line(5.0));
        let f = n.add(996, 90, 30, line(6.0));
        assert_eq!((n.get(e).unwrap().span, n.get(f).unwrap().span, n.get(f).unwrap().row), ((950, 1000), (970, 1000), 1));
        // a row that is left empty is closed up
        assert!(n.remove(b) && !n.remove(b));
        assert_eq!((n.get(c).unwrap().row, n.rows()), (2, 3));
        assert!(n.remove(f));
        assert_eq!((n.get(c).unwrap().row, n.rows()), (1, 2));
        // every note has a number of its own, also after one is gone
        assert!(n.add(500, 90, 30, line(7.0)) > f);
    }

    #[test]
    fn a_note_is_cut_in_two_with_its_shape_in_both_halves() {
        let mut n = notes(&[(100, 400), (500, 600)]);
        let id = n.list()[0].id;
        assert!(n.splits(id, 250) && n.split(id, 250));
        // the half from the cut on is the note that was cut, and the new one lies under it
        assert_eq!(n.get(id).unwrap().span, (250, 400));
        assert_eq!(n.list().iter().map(|n| n.span).collect::<Vec<_>>(), [(100, 250), (250, 400), (500, 600)]);
        assert!(n.list()[0].id != id && n.list()[0].shape == n.list()[1].shape && n.list()[0].row == 0);
        // too near to an end, at an end, outside it, and a note there is none of
        assert!(!n.split(id, 255) && !n.split(id, 395) && !n.split(id, 250) && !n.split(id, 450) && !n.split(77, 300));
    }

    #[test]
    fn an_end_of_a_note_goes_no_further_than_the_strip_beside_it_in_its_row() {
        let mut n = notes(&[(100, 200), (300, 400), (600, 700)]);
        let ids: Vec<u64> = n.list().iter().map(|n| n.id).collect();
        // one in the row above is not in the way
        let over = n.put((350, 650), 1, line(9.0));
        n.move_edge(ids[1], true, 550);
        assert_eq!(n.get(ids[1]).unwrap().span, (300, 550));
        n.move_edge(ids[1], true, 900);
        assert_eq!(n.get(ids[1]).unwrap().span, (300, 600));
        n.move_edge(ids[1], true, 0);
        assert_eq!(n.get(ids[1]).unwrap().span, (300, 310));
        n.move_edge(ids[1], false, 0);
        assert_eq!(n.get(ids[1]).unwrap().span, (200, 310));
        n.move_edge(ids[1], false, 900);
        assert_eq!(n.get(ids[1]).unwrap().span, (300, 310));
        // the ends of the recording
        n.move_edge(ids[0], false, 0);
        n.move_edge(ids[2], true, 5000);
        n.move_edge(over, false, 0);
        n.move_edge(over, true, 5000);
        assert_eq!(places(&n), [(ids[0], (0, 200), 0), (ids[1], (300, 310), 0), (ids[2], (600, 1000), 0), (over, (0, 1000), 1)]);
        n.move_edge(77, true, 5);
    }

    #[test]
    fn a_note_is_moved_along_its_row_and_to_another() {
        let mut n = notes(&[(100, 200), (300, 400), (600, 700)]);
        let ids: Vec<u64> = n.list().iter().map(|n| n.id).collect();
        let span = |n: &Notes, id: u64| (n.get(id).unwrap().span, n.get(id).unwrap().row);
        // along its row it keeps its length and stops at the strip beside it
        n.place(ids[1], 0, 450);
        assert_eq!(span(&n, ids[1]), ((450, 550), 0));
        n.place(ids[1], 0, 530);
        assert_eq!(span(&n, ids[1]), ((500, 600), 0));
        // past the middle of that strip it comes out on the other side of it
        n.place(ids[1], 0, 640);
        assert_eq!(span(&n, ids[1]), ((700, 800), 0));
        n.place(ids[1], 0, 5000);
        assert_eq!(span(&n, ids[1]), ((900, 1000), 0));
        n.place(ids[1], 0, 0);
        assert_eq!(span(&n, ids[1]), ((0, 100), 0));
        // a row higher there is nothing in its way; and no higher than one above the others
        n.place(ids[1], 1, 150);
        assert_eq!(span(&n, ids[1]), ((150, 250), 1));
        n.place(ids[1], 7, 620);
        assert_eq!((span(&n, ids[1]), n.rows()), (((620, 720), 1), 2));
        n.place(ids[0], 5, 100);
        assert_eq!((span(&n, ids[0]), n.rows()), (((100, 200), 2), 3));
        // back down where there is room; the row it left is closed up when the pointer lets go
        n.place(ids[0], 0, 100);
        n.place(ids[1], 0, 300);
        n.close_rows();
        assert_eq!((span(&n, ids[0]), span(&n, ids[1]), n.rows()), (((100, 200), 0), ((300, 400), 0), 1));
        // the only note there is has no row to go up to
        let mut one = notes(&[(100, 200)]);
        let id = one.list()[0].id;
        one.place(id, 3, 400);
        assert_eq!(span(&one, id), ((400, 500), 0));
        // a row with no room for it leaves it in its own, at the time asked for
        let mut n = notes(&[(0, 480), (520, 1000)]);
        let id = n.put((100, 200), 1, line(5.0));
        n.place(id, 0, 450);
        assert_eq!(span(&n, id), ((450, 550), 1));
        // closing rows up leaves the order of the rows as it is
        let mut n = notes(&[(0, 100)]);
        let (b, c) = (n.put((0, 100), 3, line(1.0)), n.put((0, 100), 5, line(2.0)));
        n.close_rows();
        assert_eq!((n.get(b).unwrap().row, n.get(c).unwrap().row, n.rows()), (1, 2, 3));
        n.place(77, 0, 0);
    }

    #[test]
    fn what_the_editor_draws_and_changes_goes_to_the_notes_of_its_shapes() {
        let mut n = Notes::new(1000, 10);
        let mut ed = Editor::at(&n, 200);
        // a shape that is drawn is a note from there on
        ed.shapes.push(line(1.0));
        assert_eq!(ed.give(&mut n, 200), Took { changed: false, other: true });
        let a = n.list()[0].id;
        assert_eq!((places(&n), ed.ids()), (vec![(a, (200, 290), 0)], vec![Held::Note(a)]));
        // nothing done is nothing taken
        assert_eq!(ed.give(&mut n, 200), Took::default());
        // another one beside it, a little later: a strip of its own in the row above
        ed.shapes.push(frame(2.0));
        ed.give(&mut n, 230);
        let b = n.list()[1].id;
        assert_eq!((places(&n), ed.ids()), (vec![(a, (200, 290), 0), (b, (230, 320), 1)], vec![Held::Note(a), Held::Note(b)]));
        // one is moved on the picture: its note has the new shape and the time it had
        ed.shapes[0] = line(50.0);
        assert_eq!(ed.give(&mut n, 240), Took { changed: true, other: false });
        assert_eq!((n.get(a).unwrap().shape.clone(), n.get(a).unwrap().span), (line(50.0), (200, 290)));
        // one is brought to the front: the notes lie in that order now
        ed.shapes.swap(0, 1);
        assert_eq!(ed.give(&mut n, 240), Took { changed: true, other: false });
        assert_eq!((n.list().iter().map(|n| n.id).collect::<Vec<_>>(), ed.ids()), (vec![b, a], vec![Held::Note(b), Held::Note(a)]));
        assert_eq!(n.get(b).unwrap().span, (230, 320));
        // a copy of one (as it is, on top): a third note; then the first of the two equal
        // ones is changed, and it is still the one it was
        ed.shapes.push(line(50.0));
        ed.give(&mut n, 250);
        let c = n.list()[2].id;
        assert_eq!(ed.ids(), [Held::Note(b), Held::Note(a), Held::Note(c)]);
        ed.shapes[1] = line(60.0);
        ed.give(&mut n, 250);
        assert_eq!((n.get(a).unwrap().shape.clone(), n.get(c).unwrap().shape.clone()), (line(60.0), line(50.0)));
        // one is deleted: its note goes, the others stay what they are
        ed.shapes.remove(0);
        assert_eq!(ed.give(&mut n, 250), Took { changed: false, other: true });
        assert_eq!((n.list().iter().map(|n| n.id).collect::<Vec<_>>(), ed.ids()), (vec![a, c], vec![Held::Note(a), Held::Note(c)]));
        // one is deleted and one of another kind drawn at once: not the same note changed
        ed.shapes[1] = frame(9.0);
        ed.give(&mut n, 260);
        let d = n.list()[1].id;
        assert!(d != c && n.get(c).is_none() && n.get(d).unwrap().span == (260, 350));
        // away from all of them the editor holds nothing, and what is drawn there is alone
        let mut ed = Editor::at(&n, 600);
        assert!(ed.shapes.is_empty());
        ed.shapes.push(line(7.0));
        ed.give(&mut n, 600);
        assert_eq!((n.list().len(), n.list()[2].span, n.list()[2].row), (3, (600, 690), 0));
        // and back among them it holds theirs, in their order
        let ed = Editor::at(&n, 270);
        assert_eq!((ed.ids(), ed.shapes), (vec![Held::Note(a), Held::Note(d)], vec![line(60.0), frame(9.0)]));
    }

    #[test]
    fn a_text_is_a_note_from_its_first_letter_on() {
        let mut n = Notes::new(1000, 10);
        let mut ed = Editor::at(&n, 100);
        ed.shapes.push(line(1.0));
        ed.give(&mut n, 100);
        // the Text tool puts an empty text on the sheet: nothing comes of it yet
        ed.shapes.push(text(" "));
        assert_eq!(ed.give(&mut n, 100), Took::default());
        assert_eq!((n.list().len(), ed.ids()[1], n.wanted(100).len()), (1, Held::Begun, 1));
        // given up, it leaves nothing
        ed.shapes.pop();
        assert_eq!(ed.give(&mut n, 100), Took::default());
        // written, it is a note
        ed.shapes.push(text(""));
        ed.give(&mut n, 120);
        ed.shapes[1] = text("L");
        assert_eq!(ed.give(&mut n, 120), Took { changed: false, other: true });
        let t = n.list()[1].id;
        assert_eq!((ed.ids()[1], n.get(t).unwrap().span), (Held::Note(t), (120, 210)));
        ed.shapes[1] = text("Look");
        assert_eq!(ed.give(&mut n, 120), Took { changed: true, other: false });
        assert_eq!(n.get(t).unwrap().shape, text("Look"));
    }

    #[test]
    fn a_numbered_mark_keeps_its_number_when_the_ones_before_it_are_not_seen() {
        let mut n = Notes::new(1000, 10);
        let one = n.put((0, 300), 0, mark(1.0));
        let line_id = n.put((0, 1000), 1, line(1.0));
        let two = n.put((200, 500), 2, mark(2.0));
        // at a time when the first is gone, the editor holds something unseen in its place
        assert_eq!(n.wanted(250), [Held::Note(one), Held::Note(line_id), Held::Note(two)]);
        assert_eq!(n.wanted(400), [Held::Hidden(one), Held::Note(line_id), Held::Note(two)]);
        let mut ed = Editor::at(&n, 400);
        assert!(ed.shapes.len() == 3 && ed.shapes[0] == unseen() && ed.shapes[2] == mark(2.0));
        // a third mark drawn there is the third, behind the two
        ed.shapes.push(mark(3.0));
        ed.give(&mut n, 400);
        let three = n.list()[3].id;
        assert_eq!(n.wanted(450), [Held::Hidden(one), Held::Note(line_id), Held::Note(two), Held::Note(three)]);
        assert_eq!(n.wanted(700), [Held::Hidden(one), Held::Note(line_id), Held::Hidden(two), Held::Hidden(three)]);
        // the mark that is seen is moved: the unseen one is not taken for it
        ed.shapes[2] = mark(20.0);
        ed.give(&mut n, 400);
        assert_eq!((n.get(two).unwrap().shape.clone(), n.get(one).unwrap().shape.clone()), (mark(20.0), mark(1.0)));
        // an editor that lost the unseen one loses no note by it
        ed.shapes.remove(0);
        ed.give(&mut n, 400);
        assert_eq!(n.list().len(), 4);
        // the unseen mark draws nothing
        let drawn = crate::render::annotate(&[unseen()], [0, 0, 64, 64], Color32::TRANSPARENT);
        assert!(drawn.data().iter().all(|b| *b == 0));
    }

    #[test]
    fn notes_that_were_written_down_are_taken_back_only_if_they_can_be() {
        let taken = |notes: Vec<(Part, usize, usize, Shape)>| Notes::kept(100, 5, notes);
        // two halves of one mark and a line over them: the halves are one mark still
        let notes = taken(vec![((0, 30), 0, 0, mark(1.0)), ((30, 60), 0, 0, mark(1.0)), ((10, 50), 1, 2, line(1.0))]).unwrap();
        let of = |n: &Note| (n.id, n.origin, n.span, n.row);
        assert_eq!(notes.list().iter().map(of).collect::<Vec<_>>(), [(1, 1, (0, 30), 0), (2, 1, (30, 60), 0), (3, 3, (10, 50), 1)]);
        // and a new one gets a number none of them has
        let mut more = notes.clone();
        assert_eq!(more.put((70, 90), 0, line(2.0)), 4);
        // past the end, too short, cut off from one that comes later, two in one row at once
        assert!(taken(vec![((0, 101), 0, 0, line(1.0))]).is_none());
        assert!(taken(vec![((0, 4), 0, 0, line(1.0))]).is_none());
        assert!(taken(vec![((40, 30), 0, 0, line(1.0))]).is_none());
        assert!(taken(vec![((0, 30), 0, 1, line(1.0)), ((30, 60), 0, 1, line(1.0))]).is_none());
        assert!(taken(vec![((0, 30), 0, 0, line(1.0)), ((20, 60), 0, 1, line(1.0))]).is_none());
        assert_eq!(taken(Vec::new()), Some(Notes::new(100, 5)));
    }

    #[test]
    fn the_notes_are_laid_flat_for_the_pictures_they_are_drawn_on() {
        let mut n = Notes::new(1000, 10);
        assert!(n.flat().is_empty());
        let a = n.put((100, 400), 0, line(1.0));
        n.put((300, 600), 1, frame(2.0));
        n.put((800, 900), 0, line(3.0));
        // each stretch has what is seen in it, the one drawn later on top
        assert_eq!(n.flat(), [((100, 300), vec![line(1.0)]), ((300, 400), vec![line(1.0), frame(2.0)]), ((400, 600), vec![frame(2.0)]), ((800, 900), vec![line(3.0)])]);
        // a note cut in two and left as it is makes no stretch more
        assert!(n.split(a, 200));
        assert_eq!(n.flat().len(), 4);
        // a mark that is not seen is counted where another one is
        let mut n = Notes::new(1000, 10);
        let one = n.put((0, 300), 0, mark(1.0));
        let two = n.put((200, 500), 1, mark(2.0));
        let flat = [((0, 200), vec![mark(1.0), unseen()]), ((200, 300), vec![mark(1.0), mark(2.0)]), ((300, 500), vec![unseen(), mark(2.0)])];
        assert_eq!(n.flat(), flat);
        // a mark that is cut in two is still one mark: the others keep their numbers
        assert!(n.split(one, 150));
        let first = n.list()[0].id;
        assert_eq!(n.flat(), flat);
        assert_eq!((n.wanted(100), n.wanted(250), n.wanted(400)), (vec![Held::Note(first), Held::Hidden(two)], vec![Held::Note(one), Held::Note(two)], vec![Held::Hidden(first), Held::Note(two)]));
        // also when one half of it is changed
        let mut ed = Editor::at(&n, 250);
        ed.shapes[0] = mark(9.0);
        ed.give(&mut n, 250);
        assert_eq!((n.wanted(400).len(), n.shapes(&n.wanted(250))), (2, vec![mark(9.0), mark(2.0)]));
        assert_eq!(n.flat().len(), 4);
    }
}
