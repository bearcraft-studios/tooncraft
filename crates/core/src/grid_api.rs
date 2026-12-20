//! What the interfaces hand the core while the timeline's frames grid is pressed, and what they draw
//! while it is (see `editor::grid`). Places are in interface units from the grid's top left with
//! no scroll: x from the cells' left (frame `f`'s cell starts at `frame_x(f, frame_width, 0)`), y
//! from the first row's top.

use tooncraft_engine::geom::Vec2;

use crate::editor::cell_strip::{GroupLoop, StripPicture};
use crate::editor::grid::{BOX_ALPHA, BOX_RADIUS};
use crate::editor::{DrawingMenuAt, GridView, GridWindow};
use crate::{Session, Thumbnail};

/// How the selecting rectangle looks: the theme's `accent1` at this strength, its corners rounded
/// this much.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct GridLooks {
    pub box_alpha: f32,
    pub box_radius: f32,
}

#[uniffi::export]
pub fn grid_looks() -> GridLooks {
    GridLooks { box_alpha: BOX_ALPHA, box_radius: BOX_RADIUS }
}

/// Where a picture `width` × `height` goes in a place `box_width` × `box_height` (from its top
/// left): as large as fits, its shape kept, centred (`[x, y, width, height]`).
#[uniffi::export]
pub fn fit_picture(width: f32, height: f32, box_width: f32, box_height: f32) -> Vec<f32> {
    crate::editor::cell_strip::fit_in(width, height, box_width, box_height).to_vec()
}

/// The pictures along a drawing's cell of `length` frames, its frames `frame_width` wide, from what
/// the timeline told of it (its [`crate::CellInfo`]'s `clear` and `held_from`): each one's left from
/// the cell's left, its width, and the drawing's frame it shows (0 its first; see
/// [`Session::drawing_picture`]). The first is over the paper, the rest over the cell's grey; one
/// alone, over the paper, for an empty drawing. The session isn't asked: a timeline drawing its
/// cells never waits for it.
#[uniffi::export]
pub fn drawing_cell_strip(length: u32, frame_width: f32, clear: bool, held_from: u32) -> Vec<StripPicture> {
    crate::editor::cell_strip::drawing_strip_of(length, frame_width, clear, held_from)
}

/// The pictures along a group of rows' cell from frame `start` to `end` (its row's `span_start`,
/// and its `span_end` or the scene's length), its frames `frame_width` wide, repeating as its row's
/// `group_loop` says: each one's left from the cell's left, its width, and the frame it shows (see
/// [`Session::group_picture`]). The session isn't asked: a timeline drawing its groups' cells never
/// waits for it.
#[uniffi::export]
pub fn group_cell_strip(start: u32, end: u32, frame_width: f32, looping: Option<GroupLoop>) -> Vec<StripPicture> {
    crate::editor::cell_strip::group_strip_of(start, end, frame_width, looping)
}

#[uniffi::export]
impl Session {
    /// What group of rows `row` shows on frame `frame`, cropped to the box round it and fitted into
    /// 180 × 100 pixels (premultiplied RGBA), to fit into its place in the cell; none when nothing of
    /// it shows there.
    pub fn group_picture(&self, row: u32, frame: u32) -> Option<Thumbnail> {
        self.edit(|e| e.group_picture(row as usize, frame))
    }

    /// What drawing `drawing` on row `row` shows `frame` frames into it, cropped to the box round it
    /// and fitted into 180 × 100 pixels (premultiplied RGBA), to fit into its place in the cell; none
    /// when nothing of it shows.
    pub fn drawing_picture(&self, row: u32, drawing: u64, frame: u32) -> Option<Thumbnail> {
        self.edit(|e| e.drawing_picture(row as usize, drawing, frame))
    }

    /// A press on the frames grid at `x`, `y`, its frames `frame_width` wide, the part of it on the
    /// screen `window`, at time `now` (seconds, any clock that keeps going).
    pub fn grid_press(&self, x: f32, y: f32, frame_width: f32, window: GridWindow, now: f64) {
        self.edit(|e| e.grid_press(Vec2::new(x, y), frame_width, window, now));
    }

    /// The grid was scrolled to `left` while pressed (by itself near a side, or otherwise): what
    /// the press reaches and how fast the grid scrolls by itself follow the part shown.
    pub fn grid_scrolled(&self, left: f32) {
        self.edit(|e| e.grid_scrolled(left));
    }

    /// How far the frames grid scrolls at most, `width` wide with frames `frame_width` wide, in the
    /// open scene (see [`crate::chrome::timeline_scroll_most`]).
    pub fn timeline_scroll_most(&self, frame_width: f32, width: f32) -> f32 {
        self.edit(|e| e.timeline_scroll_most(frame_width, width))
    }

    /// The press has moved to `x`, `y`.
    pub fn grid_move(&self, x: f32, y: f32, now: f64) {
        self.edit(|e| e.grid_move(Vec2::new(x, y), now));
    }

    /// The press is let go. After a tap on the current drawing or one selected beside it: where the
    /// drawing menu opens.
    pub fn grid_release(&self, now: f64) -> Option<DrawingMenuAt> {
        self.edit(|e| e.grid_release(now))
    }

    /// The system took the press away.
    pub fn grid_cancel(&self, now: f64) {
        self.edit(|e| e.grid_cancel(now));
    }

    /// Two fingers (or the desktop's trackpad pinch or ctrl and the wheel) begin pinching the
    /// frames. False while a drawing's grip is dragged: then there is no pinch.
    pub fn timeline_pinch_begin(&self) -> bool {
        self.edit(|e| e.timeline_pinch_begin())
    }

    /// The pinch at `scale` of its first spread, its middle `x` from the cells' left, the cells
    /// scrolled by `scroll`: the open clip's frame width changes with it; gives the cells' new
    /// scroll (what was under the middle stays there).
    pub fn timeline_pinch(&self, scale: f32, x: f32, scroll: f32, now: f64) -> f32 {
        self.edit(|e| e.timeline_pinch(scale, x, scroll, now))
    }

    /// The pinch is over.
    pub fn timeline_pinch_end(&self) {
        self.edit(|e| e.timeline_pinch_end());
    }

    /// What the grid shows at `now` while it is pressed (and while what the press did settles): the
    /// selecting rectangle, a lifted cell, dragged cells where they would land, the picture
    /// following the pointer, or that the press scrolls it.
    pub fn grid_view(&self, now: f64) -> Option<GridView> {
        self.edit(|e| e.grid_view(now))
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use tooncraft_engine::groups::Group;
    use tooncraft_engine::playback::LoopMode;
    use tooncraft_engine::project::{Drawing, Project};
    use tooncraft_engine::projfile::EditState;
    use tooncraft_engine::raster::Raster;

    use super::{drawing_cell_strip, group_cell_strip};
    use crate::Session;
    use crate::editor::cell_strip::StripPicture;
    use crate::editor::{CellInfo, RowInfo};

    /// A 1024² project of `rows` rows of `drawings` drawings each, of 1 to 7 frames, every other one
    /// with a painted tile.
    fn project(rows: u32, drawings: u32) -> Project {
        let mut p = Project::new("strips", 1024, 1024, 24);
        let mut made = Vec::new();
        for i in 0..rows {
            let mut row = p.new_animation_layer(&format!("Row {i}"));
            let mut start = 1;
            row.drawings = (0..drawings)
                .map(|j| {
                    let mut d: Drawing = p.new_drawing(start, 1 + (i + j) % 7);
                    start += d.length;
                    if j % 2 == 0 {
                        let mut r = Raster::new(1024, 1024);
                        if let Some(t) = r.tile_mut(1, 1) {
                            t.px.fill(255);
                        }
                        d.layers[0].pixels = r;
                    }
                    d
                })
                .collect();
            made.push(row);
        }
        p.scenes[0].layers = made;
        p
    }

    /// How long laying every cell of `cells` with `lay` takes, the least of five passes.
    fn pass<T>(cells: &[T], lay: impl Fn(&T) -> Vec<StripPicture>) -> Duration {
        (0..5)
            .map(|_| {
                let t = Instant::now();
                for c in cells {
                    std::hint::black_box(lay(c));
                }
                t.elapsed()
            })
            .min()
            .unwrap_or(Duration::MAX)
    }

    /// Frames lie a frame's width apart from the first's left edge, whatever the scroll, and a cell
    /// ends short of the next frame's: the tablet's timeline asks for the first frame alone as it
    /// draws a scene's cells, and lays the others by this.
    #[test]
    fn frames_lie_a_frames_width_apart_from_the_first() {
        use crate::chrome::{cell_width, frame_x};
        for (fw, scroll) in [(80.0, 0.0), (80.0, 12_345.5), (7.25, 300.0), (160.0, 9_000.0), (1.5, 40.0)] {
            let first = frame_x(1, fw, scroll);
            for frame in [1u32, 2, 3, 25, 240, 2_000] {
                let laid = first + fw * (frame - 1) as f32;
                assert!((laid - frame_x(frame, fw, scroll)).abs() < 0.05, "frame {frame}, {fw} wide, at {scroll}");
            }
            assert_eq!(frame_x(0, fw, scroll), first);
            for length in [1u32, 2, 48] {
                let end = frame_x(5, fw, scroll) + cell_width(length, fw);
                assert!(end <= frame_x(5 + length, fw, scroll) + 1.0, "{length} frames, {fw} wide");
            }
        }
    }

    /// The timeline lays its drawings' cells from what it was told of them: the same pictures the
    /// session gives, without asking it. Asked of the session cell by cell, each waited while it was
    /// held elsewhere (a frame gathered, a stroke, a save: a 274 ms stall of the app's thread on a
    /// slow tablet); now a pass over 300 cells takes well under a frame however long it is held.
    #[test]
    fn the_timeline_lays_its_cells_without_waiting_for_the_session() {
        let session = Session::new();
        let s = &session;
        s.with(|st| st.editor.open(project(10, 30), &EditState::default()));
        let tl = s.timeline();
        let cells: Vec<(u32, CellInfo)> =
            tl.rows.iter().flat_map(|r| r.cells.iter().map(move |c| (r.index, c.clone()))).collect();
        assert_eq!(cells.len(), 300);
        assert!(cells.iter().any(|(_, c)| c.clear) && cells.iter().any(|(_, c)| !c.clear));
        let asked = move |fw: f32| move |row: u32, c: &CellInfo| s.edit(|e| e.drawing_strip(row as usize, c.id, fw));
        let told = move |fw: f32| move |_: u32, c: &CellInfo| drawing_cell_strip(c.length, fw, c.clear, c.held_from);
        for fw in [3.0, 20.0, 54.0, 130.0] {
            for (row, c) in &cells {
                assert_eq!(told(fw)(*row, c), asked(fw)(*row, c), "row {row}, drawing {}, frames {fw} wide", c.id);
            }
        }

        // the session free: each cell asked of it (before) and laid from what was told (now)
        let (before, now) =
            (pass(&cells, |(row, c)| asked(20.0)(*row, c)), pass(&cells, |(row, c)| told(20.0)(*row, c)));
        println!("300 cells: {before:?} asking the session, {now:?} laid from the timeline's facts");
        assert!(now < before, "laying the cells ({now:?}) took no less than asking the session ({before:?})");
        assert!(now < Duration::from_millis(20), "300 cells laid in {now:?}");

        // the session held elsewhere for 300 ms: the cells laid at once, one cell asked of it waits
        let hold = Duration::from_millis(300);
        let (held_pass, waited) = std::thread::scope(|scope| {
            let (taken, holding) = std::sync::mpsc::channel();
            scope.spawn(move || {
                let _held = s.shared.state.lock();
                let _ = taken.send(());
                std::thread::sleep(hold);
            });
            let _ = holding.recv();
            let laid = Instant::now();
            for (row, c) in &cells {
                std::hint::black_box(told(20.0)(*row, c));
            }
            let laid = laid.elapsed();
            let (row, c) = &cells[0];
            let one = Instant::now();
            std::hint::black_box(asked(20.0)(*row, c));
            (laid, one.elapsed())
        });
        println!("held 300 ms: 300 cells laid in {held_pass:?}; one cell asked of the session waited {waited:?}");
        assert!(held_pass < Duration::from_millis(20), "300 cells laid in {held_pass:?} while the session was held");
        assert!(waited > hold / 2, "the session wasn't held ({waited:?}): the test measured nothing");
    }

    /// A scene of `groups` groups of rows, each holding a row of 1 to 4 short drawings: round and
    /// round, back and forth or not looping, from frame 1 to 4, to their own last frame or the
    /// scene's; a row of 120 frames after them sets the scene's length.
    fn grouped(groups: u32) -> Project {
        let mut p = Project::new("groups", 256, 256, 24);
        let mut layers = Vec::new();
        for i in 0..groups {
            let mut g = p.new_row_group(&format!("Group {i}"));
            let looping = [None, Some(LoopMode::Normal), Some(LoopMode::Boomerang)][(i % 3) as usize];
            let start = (i % 4 != 0).then_some(1 + i % 4);
            let end = (i % 5 != 0).then_some(20 + 7 * (i % 9));
            g.group = Some(Group { start, end, looping, ..Group::default() });
            let mut row = p.new_animation_layer(&format!("Row {i}"));
            row.depth = 1;
            let mut at = start.unwrap_or(1);
            row.drawings = (0..1 + i % 4)
                .map(|j| {
                    let d: Drawing = p.new_drawing(at, 1 + (i + j) % 5);
                    at += d.length;
                    d
                })
                .collect();
            layers.extend([g, row]);
        }
        let mut long = p.new_animation_layer("Long");
        long.drawings = vec![p.new_drawing(1, 120)];
        layers.push(long);
        p.scenes[0].layers = layers;
        p.scenes[0].settle_groups();
        p
    }

    /// The timeline lays its groups' cells from what it was told of them, looping ones too: the
    /// same pictures the session gives, without asking it. Asked of the session group by group,
    /// each waited while it was held elsewhere (a frame gathered, a stroke, a save); now a pass over
    /// 100 groups takes well under a frame however long it is held.
    #[test]
    fn the_timeline_lays_its_groups_cells_without_waiting_for_the_session() {
        let session = Session::new();
        let s = &session;
        s.with(|st| st.editor.open(grouped(100), &EditState::default()));
        let tl = s.timeline();
        let groups: Vec<RowInfo> = tl.rows.iter().filter(|r| r.group).cloned().collect();
        assert_eq!(groups.len(), 100);
        let loops =
            |boomerang: bool| groups.iter().filter(move |r| r.group_loop.is_some_and(|l| l.boomerang == boomerang));
        assert!(loops(true).count() > 10 && loops(false).count() > 10, "too few looping groups");
        assert!(groups.iter().any(|r| r.group_loop.is_none()));
        let length = tl.length;
        let asked = move |fw: f32| move |r: &RowInfo| s.edit(|e| e.group_strip(r.index as usize, fw));
        let told = move |fw: f32| {
            move |r: &RowInfo| {
                let end = if r.span_end == 0 { length } else { r.span_end };
                group_cell_strip(r.span_start, end, fw, r.group_loop)
            }
        };
        for fw in [3.0, 8.0, 20.0, 54.0, 130.0] {
            for r in &groups {
                assert_eq!(told(fw)(r), asked(fw)(r), "group {}, frames {fw} wide", r.index);
            }
        }
        // the loops repeat: a picture further on shows an earlier frame
        let repeats = groups.iter().filter(|r| told(8.0)(r).windows(2).any(|w| w[1].frame <= w[0].frame)).count();
        assert!(repeats > 10, "{repeats} groups' pictures repeat: the loops weren't laid");

        // the session free: each group asked of it (before) and laid from what was told (now)
        let (before, now) = (pass(&groups, asked(8.0)), pass(&groups, told(8.0)));
        println!("100 groups: {before:?} asking the session, {now:?} laid from the timeline's facts");
        assert!(now < before, "laying the groups ({now:?}) took no less than asking the session ({before:?})");
        assert!(now < Duration::from_millis(20), "100 groups laid in {now:?}");

        // the session held elsewhere for 300 ms: the groups laid at once, one asked of it waits
        let hold = Duration::from_millis(300);
        let (held_pass, waited) = std::thread::scope(|scope| {
            let (taken, holding) = std::sync::mpsc::channel();
            scope.spawn(move || {
                let _held = s.shared.state.lock();
                let _ = taken.send(());
                std::thread::sleep(hold);
            });
            let _ = holding.recv();
            let laid = Instant::now();
            for r in &groups {
                std::hint::black_box(told(8.0)(r));
            }
            let laid = laid.elapsed();
            let one = Instant::now();
            std::hint::black_box(asked(8.0)(&groups[1]));
            (laid, one.elapsed())
        });
        println!("held 300 ms: 100 groups laid in {held_pass:?}; one group asked of the session waited {waited:?}");
        assert!(held_pass < Duration::from_millis(20), "100 groups laid in {held_pass:?} while the session was held");
        assert!(waited > hold / 2, "the session wasn't held ({waited:?}): the test measured nothing");
    }
}
