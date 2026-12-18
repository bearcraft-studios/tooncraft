//! What a tap of the transform tool on the canvas picks (Settings › Gestures › Select Layers on
//! the Canvas): the layer drawn under the finger, or a group it is in.
//!
//! The scene is walked as one tree: its rows (a group of rows holding its rows), each row holding
//! the layers of its drawing at the frame (a group of layers holding its layers). From outside a
//! group, a tap takes the outermost group the layer under the finger is in, so a rig made of
//! groups is taken whole and its menu offers Enter Group. Once something inside a group is
//! selected, a tap on another part of that group picks at that level: the entry right inside the
//! group that holds the layer when it is a group itself, else the layer.

use tooncraft_engine::groups;
use tooncraft_engine::project::{AnimationLayer, Drawing, Id};

use super::Editor;

/// An entry of the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    /// A row (a group of rows too), by its place in the scene.
    Row(usize),
    /// A layer of a row's drawing: the row's place, the drawing, the layer's place in it.
    Layer(usize, Id, usize),
}

/// An entry, and whether it is a group.
type Node = (Entry, bool);

/// The path from the top of the tree down to row `r`: the groups it is in, outermost first, then
/// itself.
fn row_path(rows: &[AnimationLayer], r: usize) -> Vec<Node> {
    groups::ancestors(rows, r)
        .into_iter()
        .chain(std::iter::once(r))
        .filter_map(|k| rows.get(k).map(|row| (Entry::Row(k), row.is_group())))
        .collect()
}

/// The path down to layer `i` of drawing `d` on row `r`: the row's path, then the groups of
/// layers it is in, then itself.
fn layer_path(rows: &[AnimationLayer], r: usize, d: &Drawing, i: usize) -> Vec<Node> {
    let mut path = row_path(rows, r);
    path.extend(
        groups::ancestors(&d.layers, i)
            .into_iter()
            .chain(std::iter::once(i))
            .filter_map(|k| d.layers.get(k).map(|l| (Entry::Layer(r, d.id, k), l.is_group()))),
    );
    path
}

/// What a tap picks, from the path down to what is selected (none when nothing is) and the path
/// down to the layer under the finger (never a group).
fn picked(selected: Option<&[Node]>, hit: &[Node]) -> Option<Entry> {
    let &(layer, _) = hit.last()?;
    let Some(sel) = selected.filter(|s| !s.is_empty()) else { return Some(layer) };
    let (ds, dh) = (sel.len() - 1, hit.len() - 1);
    // the lowest entry holding both (a tap on the selected layer itself: what holds it)
    let common = if sel.last().map(|n| n.0) == Some(layer) {
        ds.checked_sub(1)
    } else {
        sel.iter().zip(hit).take_while(|(a, b)| a.0 == b.0).count().checked_sub(1)
    };
    match common.and_then(|d| sel.get(d).map(|n| (d, n.1))) {
        // both in a group: at the selected one's level when it is right inside that group (or is
        // that group), else right inside the group; a group there is taken, else the layer
        Some((d, true)) => {
            let level = ds.min(d + 1);
            match hit.get(level) {
                Some(&(entry, true)) if level < dh => Some(entry),
                _ => Some(layer),
            }
        }
        // else the outermost group the layer is in, or the layer
        _ => Some(hit.iter().take(dh).find(|n| n.1).map_or(layer, |n| n.0)),
    }
}

impl Editor {
    /// The path down to what is selected: a row that holds no drawings (a group of rows, the
    /// camera, a transform layer) itself, else the selected layer of its drawing at the frame
    /// (nothing on a frame without a drawing).
    fn selected_path(&self) -> Option<Vec<Node>> {
        let clip = self.clip()?;
        let row = clip.layers.get(self.layer)?;
        if !row.holds_drawings() {
            return Some(row_path(&clip.layers, self.layer));
        }
        let d = self.current_drawing()?;
        let i = self.selected_drawing_layer();
        d.layers.get(i)?;
        Some(layer_path(&clip.layers, self.layer, d, i))
    }

    /// What a tap on layer `i` of drawing `drawing` on row `r` picks (see the module's notes).
    pub(super) fn tap_picks(&self, r: usize, drawing: Id, i: usize) -> Option<Entry> {
        let clip = self.clip()?;
        let d = clip.layers.get(r)?.drawings.iter().find(|d| d.id == drawing)?;
        let hit = layer_path(&clip.layers, r, d, i);
        picked(self.selected_path().as_deref(), &hit)
    }
}

#[cfg(test)]
mod tests;
