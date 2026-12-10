//! Editing a timeline row: finding the drawing on a frame, adding, copying, lengthening and
//! removing drawings. Drawings on a row stay in order and never overlap: one that would land on
//! the next pushes it, and every one after it, along by as much as needed.

use crate::project::{AnimationLayer, Drawing, Id};

/// How far past the clip's end the timeline reaches (frames).
pub const ROOM_PAST_END: u32 = 40;

impl AnimationLayer {
    /// The drawing showing on `frame`.
    pub fn drawing_at(&self, frame: u32) -> Option<usize> {
        self.drawings.iter().position(|d| d.covers(frame))
    }

    pub fn drawing_index(&self, id: Id) -> Option<usize> {
        self.drawings.iter().position(|d| d.id == id)
    }

    /// The last drawing that ends before `frame`.
    pub fn drawing_before(&self, frame: u32) -> Option<usize> {
        self.drawings.iter().rposition(|d| d.end() < frame)
    }

    /// The first drawing that starts after `frame`.
    pub fn drawing_after(&self, frame: u32) -> Option<usize> {
        self.drawings.iter().position(|d| d.start > frame)
    }

    /// Frames free from `frame` on before the next drawing (`u32::MAX` when none follows); 0 when
    /// a drawing shows on `frame`.
    pub fn room_at(&self, frame: u32) -> u32 {
        if self.drawing_at(frame).is_some() {
            return 0;
        }
        self.drawing_after(frame).and_then(|i| self.drawings.get(i)).map_or(u32::MAX, |d| d.start - frame)
    }

    /// Moves every drawing that starts on or after `frame` along by `by` frames.
    fn push_from(&mut self, frame: u32, by: u32) {
        for d in self.drawings.iter_mut().filter(|d| d.start >= frame) {
            d.start = d.start.saturating_add(by);
        }
    }

    /// Puts `drawing` on the row at its start, pushing the drawings after it along if it would
    /// land on them. A drawing already showing on its start frame is shortened to end before it.
    /// Returns where it went.
    pub fn insert(&mut self, drawing: Drawing) -> usize {
        let (start, length) = (drawing.start.max(1), drawing.length.max(1));
        if let Some(i) = self.drawing_at(start)
            && let Some(d) = self.drawings.get_mut(i)
            && d.start < start
        {
            // the one it lands inside ends where the new one starts
            d.length = start - d.start;
        }
        let room = self.room_at(start);
        if room < length {
            self.push_from(start, length - room);
        }
        let at = self.drawings.iter().position(|d| d.start > start).unwrap_or(self.drawings.len());
        self.drawings.insert(at, Drawing { start, length, ..drawing });
        at
    }

    /// Lengthens drawing `index` by `by` frames, pushing the ones after it along if needed.
    pub fn extend(&mut self, index: usize, by: u32) {
        let Some(end) = self.drawings.get(index).map(Drawing::end) else { return };
        let room = self.room_at(end.saturating_add(1));
        if room < by {
            self.push_from(end.saturating_add(1), by - room);
        }
        if let Some(d) = self.drawings.get_mut(index) {
            d.length = d.length.saturating_add(by);
        }
    }

    /// Lengthens drawing `index` by `by` frames and moves every drawing after it along as far, the
    /// gaps between them kept (Extend on a drawing).
    pub fn extend_moving_later(&mut self, index: usize, by: u32) {
        let Some(end) = self.drawings.get(index).map(Drawing::end) else { return };
        self.push_from(end.saturating_add(1), by);
        if let Some(d) = self.drawings.get_mut(index) {
            d.length = d.length.saturating_add(by);
        }
    }

    /// Takes drawing `index` off the row, leaving its frames empty.
    pub fn remove(&mut self, index: usize) -> Option<Drawing> {
        (index < self.drawings.len()).then(|| self.drawings.remove(index))
    }

    /// Adds `drawing` (a blank one of the default length, or a copy of the drawing on `frame`
    /// with its length) for the current `frame`, as Add Drawing and Duplicate do; returns where
    /// it starts.
    ///
    /// - On a drawing of two frames or more, with `split` on: the drawing is split at `frame`
    ///   (after it, when `frame` is its first) and the new one takes the rest. Nothing moves.
    /// - On a one-frame drawing with `split` on: the new one goes on the next frame, and the
    ///   drawings after move along only as far as they would overlap, all together.
    /// - On a drawing with `split` off: the new one goes after it and every later drawing moves
    ///   along by its length, into a gap or not.
    /// - On an empty frame: the new one goes there, the later drawings moving only on overlap;
    ///   with the `magnet` on, the drawing before stretches to meet it.
    pub fn add_drawing(&mut self, frame: u32, drawing: Drawing, split: bool, magnet: bool) -> u32 {
        let frame = frame.max(1);
        let length = drawing.length.max(1);
        let Some(i) = self.drawing_at(frame) else {
            if magnet
                && let Some(b) = self.drawing_before(frame)
                && let Some(d) = self.drawings.get_mut(b)
            {
                d.length = frame - d.start;
            }
            let at = self.insert(Drawing { start: frame, length, ..drawing });
            return self.drawings.get(at).map_or(frame, |d| d.start);
        };
        let Some((start, len)) = self.drawings.get(i).map(|d| (d.start, d.length)) else { return frame };
        let end = start + len - 1;
        if split && len >= 2 {
            // split: the drawing keeps its frames up to `frame` (only its first, when that is
            // where it starts), the new one the rest
            let cut = if frame > start { frame } else { frame + 1 };
            if let Some(d) = self.drawings.get_mut(i) {
                d.length = cut - start;
            }
            self.drawings.insert(i + 1, Drawing { start: cut, length: end - cut + 1, ..drawing });
            return cut;
        }
        let at = end.saturating_add(1);
        if !split {
            self.push_from(at, length);
        }
        let k = self.insert(Drawing { start: at, length, ..drawing });
        self.drawings.get(k).map_or(at, |d| d.start)
    }

    /// Deletes drawing `index`; with the `magnet` on, every later drawing moves back by its
    /// length (gaps further along kept), else its frames stay empty.
    pub fn delete_drawing(&mut self, index: usize, magnet: bool) -> Option<Drawing> {
        let gone = self.remove(index)?;
        if magnet {
            for d in self.drawings.iter_mut().filter(|d| d.start > gone.start) {
                d.start = d.start.saturating_sub(gone.length).max(1);
            }
        }
        Some(gone)
    }

    /// Pastes `drawings` (each already starting where it goes, all within the `span` frames from
    /// `at`): the first drawing ending on or after `at` and every one after it move later together,
    /// just far enough to clear the span, the gaps between them kept. Nothing is split or closed up,
    /// whatever the magnet; a drawing `at` falls inside moves whole.
    pub fn paste_drawings(&mut self, at: u32, span: u32, drawings: Vec<Drawing>) {
        let clear = at.max(1).saturating_add(span);
        if let Some(first) = self.drawings.iter().position(|d| d.end() >= at) {
            let push = self.drawings.get(first).map_or(0, |d| clear.saturating_sub(d.start));
            for d in self.drawings.iter_mut().skip(first) {
                d.start = d.start.saturating_add(push);
            }
        }
        self.drawings.extend(drawings);
        self.drawings.sort_by_key(|d| d.start);
    }

    /// Whether the row is in order with no overlaps (a check for tests and files read in).
    pub fn is_well_formed(&self) -> bool {
        self.drawings.iter().all(|d| d.start >= 1 && d.length >= 1)
            && self.drawings.windows(2).all(|w| matches!(w, [a, b] if a.end() < b.start))
    }
}

#[cfg(test)]
mod tests {
    use crate::project::Project;

    fn row(spans: &[(u32, u32)]) -> (Project, crate::project::AnimationLayer) {
        let mut p = Project::new("t", 8, 8, 24);
        let mut layer = p.new_animation_layer("L");
        layer.drawings = spans.iter().map(|&(s, n)| p.new_drawing(s, n)).collect();
        (p, layer)
    }

    fn spans(layer: &crate::project::AnimationLayer) -> Vec<(u32, u32)> {
        layer.drawings.iter().map(|d| (d.start, d.length)).collect()
    }

    #[test]
    fn finding_drawings_by_frame() {
        let (_, l) = row(&[(1, 2), (5, 1)]);
        assert_eq!(l.drawing_at(2), Some(0));
        assert_eq!(l.drawing_at(3), None);
        assert_eq!(l.drawing_before(5), Some(0));
        assert_eq!(l.drawing_after(2), Some(1));
        assert_eq!(l.room_at(3), 2);
        assert_eq!(l.room_at(6), u32::MAX);
        assert_eq!(l.room_at(5), 0);
    }

    #[test]
    fn inserting_into_room_moves_nothing_and_without_room_pushes_the_rest() {
        let (mut p, mut l) = row(&[(1, 1), (4, 2), (7, 1)]);
        let d = p.new_drawing(2, 1);
        assert_eq!(l.insert(d), 1);
        assert_eq!(spans(&l), vec![(1, 1), (2, 1), (4, 2), (7, 1)]);
        let d = p.new_drawing(3, 3);
        l.insert(d);
        // frames 3..5 wanted, one free: everything from 4 on moves two along
        assert_eq!(spans(&l), vec![(1, 1), (2, 1), (3, 3), (6, 2), (9, 1)]);
        assert!(l.is_well_formed());
    }

    #[test]
    fn inserting_inside_a_long_drawing_shortens_it() {
        let (mut p, mut l) = row(&[(1, 4), (5, 1)]);
        let d = p.new_drawing(3, 1);
        l.insert(d);
        assert_eq!(spans(&l), vec![(1, 2), (3, 1), (5, 1)]);
        assert!(l.is_well_formed());
    }

    /// Adds a blank drawing (`n` frames) at `frame`; the spans after.
    fn add(spans_before: &[(u32, u32)], frame: u32, n: u32, split: bool, magnet: bool) -> (Vec<(u32, u32)>, u32) {
        let (mut p, mut l) = row(spans_before);
        let d = p.new_drawing(1, n);
        let at = l.add_drawing(frame, d, split, magnet);
        assert!(l.is_well_formed());
        (spans(&l), at)
    }

    #[test]
    fn adding_with_split_on_splits_long_drawings_and_follows_short_ones() {
        // B[2-5]: inside it from F 3, the rest is the new one's; at its start, after it
        assert_eq!(add(&[(2, 4)], 3, 1, true, true), (vec![(2, 1), (3, 3)], 3));
        assert_eq!(add(&[(2, 4)], 5, 1, true, true), (vec![(2, 3), (5, 1)], 5));
        assert_eq!(add(&[(2, 2)], 2, 1, true, true), (vec![(2, 1), (3, 1)], 3));
        assert_eq!(add(&[(2, 4)], 2, 1, true, false), (vec![(2, 1), (3, 3)], 3));
        // A[1] B[2-3] C[4] at F 1: the new one on 2, B and C one along (the overlap)
        assert_eq!(add(&[(1, 1), (2, 2), (4, 1)], 1, 1, true, true), (vec![(1, 1), (2, 1), (3, 2), (5, 1)], 2));
        // A[1] gap C[4]: room for it, C stays
        assert_eq!(add(&[(1, 1), (4, 1)], 1, 1, true, false), (vec![(1, 1), (2, 1), (4, 1)], 2));
    }

    #[test]
    fn adding_on_an_empty_frame_stretches_the_one_before_with_the_magnet() {
        assert_eq!(add(&[(1, 1), (6, 1)], 4, 1, true, true), (vec![(1, 3), (4, 1), (6, 1)], 4));
        assert_eq!(add(&[(1, 1), (6, 1)], 4, 1, true, false), (vec![(1, 1), (4, 1), (6, 1)], 4));
        assert_eq!(add(&[(2, 2)], 4, 1, true, true), (vec![(2, 2), (4, 1)], 4));
    }

    #[test]
    fn adding_with_split_off_goes_after_and_moves_everything_later() {
        assert_eq!(add(&[(2, 4), (6, 1)], 2, 1, false, true), (vec![(2, 4), (6, 1), (7, 1)], 6));
        assert_eq!(add(&[(1, 1), (6, 1)], 1, 1, false, false), (vec![(1, 1), (2, 1), (7, 1)], 2));
        // a copy keeps its whole length and pushes by it
        assert_eq!(add(&[(2, 4), (6, 1)], 2, 4, false, true), (vec![(2, 4), (6, 4), (10, 1)], 6));
    }

    #[test]
    fn deleting_closes_the_gap_with_the_magnet() {
        let (_, mut l) = row(&[(1, 1), (2, 2), (4, 1), (7, 1)]);
        let mut off = l.clone();
        assert_eq!(l.delete_drawing(1, true).map(|d| d.length), Some(2));
        assert_eq!(spans(&l), vec![(1, 1), (2, 1), (5, 1)]);
        off.delete_drawing(1, false);
        assert_eq!(spans(&off), vec![(1, 1), (4, 1), (7, 1)]);
        assert!(l.delete_drawing(9, true).is_none());
    }

    /// Pastes copies (`(start, length)` each) into a row of `spans_before`, the paste `span`
    /// frames long from `at`; the spans after.
    fn paste(spans_before: &[(u32, u32)], at: u32, span: u32, copies: &[(u32, u32)]) -> Vec<(u32, u32)> {
        let (mut p, mut l) = row(spans_before);
        let copies = copies.iter().map(|&(s, n)| p.new_drawing(s, n)).collect();
        l.paste_drawings(at, span, copies);
        assert!(l.is_well_formed());
        spans(&l)
    }

    #[test]
    fn pasting_pushes_what_follows_together_and_keeps_its_gaps() {
        // A[1-2] B[3] C[4], X[1-2] pasted after A: B and C two along
        assert_eq!(paste(&[(1, 2), (3, 1), (4, 1)], 3, 2, &[(3, 2)]), vec![(1, 2), (3, 2), (5, 1), (6, 1)]);
        // A[1] gap B[5]: the gap takes it
        assert_eq!(paste(&[(1, 1), (5, 1)], 2, 2, &[(2, 2)]), vec![(1, 1), (2, 2), (5, 1)]);
        // A[1] B[2] gap C[6]: B and C both two along, the gap kept
        assert_eq!(paste(&[(1, 1), (2, 1), (6, 1)], 2, 2, &[(2, 2)]), vec![(1, 1), (2, 2), (4, 1), (8, 1)]);
        // on an empty frame right before the next drawing
        assert_eq!(paste(&[(1, 1), (5, 1)], 3, 3, &[(3, 3)]), vec![(1, 1), (3, 3), (6, 1)]);
        // landing inside a drawing (a row below the selected one): it moves whole, its frames
        // before the paste left empty
        assert_eq!(paste(&[(2, 4)], 4, 2, &[(4, 2)]), vec![(4, 2), (6, 4)]);
        // two copies with a gap of their own, the span longer than the row's own copy
        assert_eq!(paste(&[(1, 1), (2, 1)], 2, 4, &[(2, 1), (5, 1)]), vec![(1, 1), (2, 1), (5, 1), (6, 1)]);
        assert_eq!(paste(&[], 3, 2, &[(3, 2)]), vec![(3, 2)]);
    }

    #[test]
    fn extending_pushes_only_when_the_next_frame_is_taken() {
        let (_, mut l) = row(&[(1, 1), (3, 1), (4, 2)]);
        l.extend(0, 1);
        assert_eq!(spans(&l), vec![(1, 2), (3, 1), (4, 2)]);
        l.extend(0, 1);
        assert_eq!(spans(&l), vec![(1, 3), (4, 1), (5, 2)]);
        l.extend(9, 1);
        assert!(l.is_well_formed());
        let gone = l.remove(1).unwrap();
        assert_eq!(gone.start, 4);
        assert_eq!(spans(&l), vec![(1, 3), (5, 2)]);
        assert!(l.remove(5).is_none());
    }
}
