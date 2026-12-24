//! The row menu's Merge Down: a row of drawings and the one right under it (in the same group)
//! made one new row in their place, named after the upper one, 100 %, Pass Through.
//!
//! Their drawings are cut wherever the drawings covering a frame change. A stretch only one row
//! covers takes a copy of its drawing (frame by frame pictures when the drawing was cut at its
//! start and has keys after its first frame). A stretch both cover holds, by Settings' Drawing
//! Layer Merge Behaviour: both drawings' layers (the upper's over the lower's) — Separate, or
//! Separate if Animated when either is animated —, one vector layer of both's shapes (Separate if
//! Animated, nothing animated, only vector layers), or one picture of both rows as they show at
//! the stretch's first frame (Always Rasterize, or when the upper row is masked, below full
//! opacity or with a mode, either row follows another in the transform hierarchy, or an animated
//! drawing was cut at its start: then a picture a frame).
//!
//! The pictures and the merged shapes are drawn away from the editor (see
//! `crate::rasterize_job`): what is to be drawn is planned first ([`Editor::rows_to_merge`]), drawn
//! from the project as it was then ([`MergeWork::draw`]), and put in ([`Editor::land_merged`]).

use crate::editor::Step;
use tooncraft_engine::flatten::{merged_shapes, rows_picture};
use tooncraft_engine::project::{AnimationLayer, Drawing, DrawingLayer, Id, Project};

use super::Editor;

/// Drawing Layer Merge Behaviour's choices, as Settings keeps them.
const SEPARATE: usize = 0;
const ALWAYS_RASTERIZE: usize = 2;

/// Merge Down under way: the project as it was asked for (its pictures shared, not copied), and
/// the new row's stretches.
#[derive(Debug)]
pub(crate) struct MergeWork {
    project: Project,
    scene: usize,
    open: Option<Id>,
    /// The two rows merged, and every row of the clip then.
    upper: usize,
    lower: usize,
    ids: Vec<Id>,
    stretches: Vec<Stretch>,
    fps: u32,
    size: (u32, u32),
    cap: Option<u32>,
}

/// A stretch of the new row: its first and last frames, and what it holds.
#[derive(Debug)]
struct Stretch {
    first: u32,
    last: u32,
    holds: Holds,
}

#[derive(Debug)]
enum Holds {
    /// These layers, copied.
    Copies(Vec<DrawingLayer>),
    /// One vector layer of these layers' shapes, drawn.
    Shapes(Vec<DrawingLayer>),
    /// One picture of both rows, drawn.
    Picture,
}

impl MergeWork {
    /// How many stretches are drawn.
    pub fn drawn(&self) -> usize {
        self.stretches.iter().filter(|s| !matches!(s.holds, Holds::Copies(_))).count()
    }

    #[cfg(test)]
    pub fn width(&self) -> u32 {
        self.size.0
    }

    /// The layer of each stretch that is drawn, in turn, `go_on` asked before each how far it is
    /// (0 to 1): none once it says no.
    pub fn draw(&self, mut go_on: impl FnMut(f32) -> bool) -> Option<Vec<DrawingLayer>> {
        // (its own copy to make layers in: they get ids of the editor's project as they go in)
        let mut project = self.project.clone();
        let clip = super::open_clip_of(&self.project, self.scene, self.open)?;
        let (upper, lower) = (clip.layers.get(self.upper)?, clip.layers.get(self.lower)?);
        // the two rows alone, in time as the stretches are (a group round them may loop them)
        let mut rows = tooncraft_engine::project::Clip { layers: vec![upper.clone(), lower.clone()], ..clip.clone() };
        rows.layers.iter_mut().for_each(|r| r.depth = 0);
        let mut out = Vec::new();
        for s in &self.stretches {
            if matches!(s.holds, Holds::Copies(_)) {
                continue;
            }
            if !go_on(out.len() as f32 / self.drawn() as f32) {
                return None;
            }
            out.push(match &s.holds {
                Holds::Shapes(layers) => {
                    let first = layers.iter().rev().find(|l| l.vector.is_some());
                    let mut v = project.new_vector_layer(first.map_or("Layer 1", |l| l.name.as_str()));
                    if let Some(f) = first {
                        (v.visible, v.locked, v.masking) = (f.visible, f.locked, f.masking);
                    }
                    v.vector = Some(merged_shapes(layers, 0, self.fps));
                    v.redraw();
                    v
                }
                // both rows as they show at the stretch's first frame
                // (symbols showing the frames of their clips it shows, keyed paths as they are there)
                _ => {
                    let shown = self.project.with_symbols_at(&rows, s.first, self.size);
                    let blocks: Vec<&[AnimationLayer]> = shown.layers.iter().map(std::slice::from_ref).collect();
                    let pixels = rows_picture(&blocks, &self.project.file, s.first, self.fps, self.size, self.cap);
                    DrawingLayer { pixels, ..project.new_drawing_layer("Layer 1") }
                }
            });
        }
        Some(out)
    }
}

/// What one stretch of the new row holds.
enum Entry<'a> {
    Copy(&'a Drawing),
    Separate(&'a Drawing, &'a Drawing),
    Vector(&'a Drawing, &'a Drawing),
    Picture,
}

/// Whether `r` is a row of drawings that merges: not a group, the camera, a transform layer, a
/// video or a sound row, and holding a drawing.
fn mergeable(r: &AnimationLayer) -> bool {
    r.holds_drawings() && !r.sound && !r.drawings.is_empty()
}

/// The stretch `a`–`b` only drawing `d` covers: a copy of it, or a picture a frame when it was cut
/// at its start and has keys after its first frame.
fn single<'a>(d: &'a Drawing, a: u32, b: u32, out: &mut Vec<(u32, u32, Entry<'a>)>) {
    if d.start != a && d.layers.iter().any(keyed_later) {
        out.extend((a..=b).map(|f| (f, f, Entry::Picture)));
    } else {
        out.push((a, b, Entry::Copy(d)));
    }
}

/// Whether a layer is animated: some property or effect setting with two keys or more.
fn animated(l: &DrawingLayer) -> bool {
    let many = |k: &tooncraft_engine::keyframes::Keyframes| k.channels.iter().any(|c| c.keys.len() >= 2);
    many(&l.keyframes) || l.effects.iter().any(|e| many(&e.keyframes))
}

/// Whether a layer has a key after its drawing's first frame.
fn keyed_later(l: &DrawingLayer) -> bool {
    let later =
        |k: &tooncraft_engine::keyframes::Keyframes| k.channels.iter().flat_map(|c| &c.keys).any(|k| k.frame > 0);
    later(&l.keyframes) || l.effects.iter().any(|e| later(&e.keyframes))
}

impl Editor {
    /// Settings › Drawing Layer Merge Behaviour.
    pub fn set_merge_behaviour(&mut self, choice: usize) {
        self.merge_behaviour = choice.min(ALWAYS_RASTERIZE);
    }

    /// The row under row `index` in its group, when both merge.
    fn row_below(&self, index: usize) -> Option<usize> {
        let clip = self.clip()?;
        let upper = clip.layers.get(index)?;
        let beside = tooncraft_engine::groups::siblings(&clip.layers, index);
        let at = beside.iter().position(|&k| k == index)?;
        let lower = *beside.get(at + 1)?;
        (mergeable(upper) && clip.layers.get(lower).is_some_and(mergeable)).then_some(lower)
    }

    /// Whether the row menu offers Merge Down on row `index`.
    pub fn can_merge_rows_down(&self, index: usize) -> bool {
        self.row_below(index).is_some()
    }

    /// Merge Down on row `index` and the row under it: one new row in their place (see the
    /// module), selected. One undo step.
    #[cfg(test)]
    pub(crate) fn merge_rows_down(&mut self, index: usize) -> bool {
        let Some(work) = self.rows_to_merge(index) else { return false };
        let Some(drawn) = work.draw(|_| true) else { return false };
        self.land_merged(&work, drawn)
    }

    /// Drawing `d` as a drawing starting at row frame `first` instead holds it: its symbols play on
    /// from where they were there, not from their start again, their Time keys on the frames they
    /// were on. The rest is as it was (a layer keyed later is drawn, not copied).
    fn starting_at(&self, d: &Drawing, first: u32) -> Drawing {
        let mut copy = d.clone();
        let moved = first.saturating_sub(d.start);
        if moved > 0 {
            for l in copy.layers.iter_mut().filter(|l| l.is_symbol()) {
                for c in l.keyframes.channels.iter_mut().filter(|c| c.id == tooncraft_engine::symbol::TIME) {
                    c.keys.iter_mut().for_each(|k| k.frame -= i64::from(moved));
                }
            }
            self.run_on(d, &mut copy, moved);
        }
        copy
    }

    /// What Merge Down on row `index` is to draw, to be drawn away from the editor
    /// ([`MergeWork::draw`]) and brought back ([`Editor::land_merged`]). None when the row doesn't
    /// merge with the one under it.
    pub(crate) fn rows_to_merge(&mut self, index: usize) -> Option<MergeWork> {
        self.row_below(index)?;
        // lifted pixels land first, in a step of their own
        self.finish_in_hand();
        self.end_text_edit();
        let lower_at = self.row_below(index)?;
        let behaviour = self.merge_behaviour;
        let clip = self.clip()?;
        let (upper, lower) = (clip.layers.get(index)?, clip.layers.get(lower_at)?);
        let followed = |r: &AnimationLayer| clip.hierarchy.parent_of(r.id).is_some();
        let row_forces = (upper.masking.clipped && !lower.masking.clipped)
            || upper.opacity < 1.0
            || !(upper.blend.is_pass_through() || upper.blend.mode() == tooncraft_engine::brush::BlendMode::Normal)
            || followed(upper)
            || followed(lower);
        // the stretches, in frame order
        let mut entries: Vec<(u32, u32, Entry)> = Vec::new();
        let (mut ui, mut li, mut done) = (0usize, 0usize, 0u32);
        let (us, ls) = (&upper.drawings, &lower.drawings);
        while let (Some(u), Some(l)) = (us.get(ui), ls.get(li)) {
            let a = u.start.min(l.start).max(done + 1);
            let mut b = u.end().min(l.end());
            if a < u.start {
                b = b.min(u.start - 1);
            }
            if a < l.start {
                b = b.min(l.start - 1);
            }
            match (u.start <= b, l.start <= b) {
                (true, false) => single(u, a, b, &mut entries),
                (false, true) => single(l, a, b, &mut entries),
                (true, true) => {
                    let layers = l.layers.iter().rev().chain(u.layers.iter().rev()).filter(|x| x.depth == 0);
                    let mut any_animated = false;
                    let mut forced = behaviour == ALWAYS_RASTERIZE || row_forces;
                    let mut all_vector = true;
                    for x in layers {
                        if animated(x) {
                            any_animated = true;
                            let started = if u.layers.iter().any(|y| y.id == x.id) { u.start } else { l.start };
                            forced |= started != a;
                        }
                        all_vector &= x.vector.is_some() && !x.is_group();
                    }
                    if forced {
                        if any_animated {
                            entries.extend((a..=b).map(|f| (f, f, Entry::Picture)));
                        } else {
                            entries.push((a, b, Entry::Picture));
                        }
                    } else if behaviour == SEPARATE || any_animated {
                        entries.push((a, b, Entry::Separate(u, l)));
                    } else if all_vector {
                        entries.push((a, b, Entry::Vector(u, l)));
                    } else {
                        entries.push((a, b, Entry::Picture));
                    }
                }
                (false, false) => {}
            }
            done = b;
            if u.end() <= b {
                ui += 1;
            }
            if l.end() <= b {
                li += 1;
            }
        }
        for d in us.iter().skip(ui).chain(ls.iter().skip(li)) {
            let a = d.start.max(done + 1);
            if a <= d.end() {
                entries.push((a, d.end(), Entry::Copy(d)));
            }
        }
        entries.sort_by_key(|(a, _, _)| *a);
        let both = |u: &Drawing, l: &Drawing| u.layers.iter().chain(&l.layers).cloned().collect();
        let stretches = entries
            .iter()
            .map(|(first, last, e)| Stretch {
                first: *first,
                last: *last,
                holds: match e {
                    Entry::Copy(d) => Holds::Copies(self.starting_at(d, *first).layers),
                    Entry::Separate(u, l) => {
                        Holds::Copies(both(&self.starting_at(u, *first), &self.starting_at(l, *first)))
                    }
                    Entry::Vector(u, l) => Holds::Shapes(both(u, l)),
                    Entry::Picture => Holds::Picture,
                },
            })
            .collect();
        Some(MergeWork {
            project: self.project.clone(),
            scene: self.scene,
            open: self.open_symbol(),
            upper: index,
            lower: lower_at,
            ids: clip.layers.iter().map(|r| r.id).collect(),
            stretches,
            fps: self.fps(),
            size: self.canvas_size(),
            cap: self.shown_cap(),
        })
    }

    /// The new row put in, its `drawn` layers those of `work`; one undo step. False (and nothing
    /// done) when the clip open now isn't the one it was drawn from, its rows as they were.
    pub(crate) fn land_merged(&mut self, work: &MergeWork, drawn: Vec<DrawingLayer>) -> bool {
        if !self.still_on(work.scene, work.open, &work.ids) {
            return false;
        }
        let Some(upper) = self.clip().and_then(|c| c.layers.get(work.upper)) else { return false };
        let (name, depth) = (upper.name.clone(), upper.depth);
        let (Some(&upper_id), Some(&lower_id)) = (work.ids.get(work.upper), work.ids.get(work.lower)) else {
            return false;
        };
        let mut drawn = drawn.into_iter();
        self.step(Step::RowsMerged, |e| {
            let mut row = e.project.new_animation_layer(&name);
            row.depth = depth;
            row.drawings = Vec::new();
            for s in &work.stretches {
                let mut d = e.project.new_drawing(s.first, s.last - s.first + 1);
                d.layers = if let Holds::Copies(layers) = &s.holds {
                    e.project.copy_drawing(&Drawing { layers: layers.clone(), ..d.clone() }).layers
                } else {
                    let Some(made) = drawn.next() else { return false };
                    vec![DrawingLayer { id: e.project.new_drawing_layer("").id, ..made }]
                };
                d.settle_groups();
                row.drawings.push(d);
            }
            let Some(clip) = e.clip_mut() else { return false };
            let Some(at) = clip.layers.iter().position(|r| r.id == upper_id) else { return false };
            clip.layers.insert(at, row);
            clip.layers.retain(|r| r.id != upper_id && r.id != lower_id);
            // both rows go as a delete takes them: out of the transform hierarchy with what followed them
            clip.drop_from_hierarchy(&[upper_id, lower_id]);
            clip.settle_groups();
            e.layer = at;
            e.drawing_layer = 0;
            e.clear_secondary_in_step()
        })
    }
}

#[cfg(test)]
mod tests;
