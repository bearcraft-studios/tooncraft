//! What plugins do to the project (`crate::plugins`), through the editor: everything one message
//! changes is one undo step, layers and rows are found by their ids, and pixels move in whole
//! rectangles of a drawing layer's own picture.

use tooncraft_engine::effects::Effect;
use tooncraft_engine::geom::IRect;
use tooncraft_engine::keyframes::Keyframes;
use tooncraft_engine::project::{AnimationLayer, DrawingLayer, Id, Project};
use tooncraft_engine::selection::{Selection, Shape};
use tooncraft_engine::transform::Transform;

use super::{Editor, Snapshot, Step};

/// What a plugin's message has done to the project so far.
#[derive(Clone, Debug)]
pub(super) struct PluginStep {
    /// How things were before its first change.
    before: Snapshot,
    /// How many steps it has taken since.
    pub(super) taken: u32,
    /// It joins the step before it.
    joins: bool,
    /// The plugin's thread: what others do meanwhile (the person, another plugin) isn't its doing.
    by: std::thread::ThreadId,
}

impl PluginStep {
    /// Whether the plugin whose message this is does what is being done now.
    pub(super) fn is_ours(&self) -> bool {
        self.by == std::thread::current().id()
    }
}

/// A row's or drawing layer's own keys as a plugin reads them (see [`Editor::plugin_keys`]).
pub(crate) struct PluginKeys<'a> {
    /// Its keys, at frames counted from 0 at `start` (its drawing's first frame; a row's, 1).
    pub keys: &'a Keyframes,
    pub start: u32,
    /// How many frames its drawing lasts (none for a row: the whole clip).
    pub length: Option<u32>,
    /// Its plain transform and opacity, which its keys override.
    pub transform: Transform,
    pub opacity: f32,
    /// The drawing layer itself (none for a row).
    pub layer: Option<&'a DrawingLayer>,
}

impl Editor {
    /// A plugin's message makes a change: what it does until [`Editor::end_plugin_step`] is one undo
    /// step with it, unless the person does something of their own between (what the plugin does
    /// after is a step after theirs: see [`Editor::part_plugin_step`]). At the first, a stroke being
    /// drawn ends (the caller waits for the pen).
    pub(crate) fn begin_plugin_step(&mut self) {
        if self.plugin_step.as_ref().is_some_and(PluginStep::is_ours) {
            return;
        }
        // (another plugin's at work beside this one)
        self.part_plugin_step(None);
        self.end_stroke();
        self.drop_lift();
        self.merging = None;
        self.plugin_step =
            Some(PluginStep { before: self.snapshot(), taken: 0, joins: false, by: std::thread::current().id() });
    }

    /// Something not of the plugin at work (whose message goes on) is about to be a step, `now` the
    /// project as it was before that (as it is, if none): what the plugin did till then is kept as a
    /// step of its own. Nothing while the plugin itself is asking.
    pub(super) fn part_plugin_step(&mut self, now: Option<&Project>) {
        if self.plugin_step.as_ref().is_none_or(PluginStep::is_ours) {
            return;
        }
        let Some(step) = self.plugin_step.take() else { return };
        let changed = step.taken > 0 || step.before.project != *now.unwrap_or(&self.project);
        let joined = step.joins && self.can_undo() && !self.can_redo();
        if changed && !joined {
            self.record_step(Step::Plugin, step.before);
        }
    }

    /// The plugin's message ended: what it changed, if anything, is one step (named for the plugin
    /// `_id` in the log).
    pub(crate) fn end_plugin_step(&mut self, id: &str) {
        let Some(PluginStep { before, taken, joins, .. }) = self.plugin_step.take_if(|s| s.is_ours()) else { return };
        // pixels written in place take no step of their own: what changed decides
        if taken > 0 || before.project != self.project {
            // joined to the step before it, which undo then takes back with it
            if joins && self.can_undo() && !self.can_redo() {
                crate::applog::trail("plugin", &format!("a plugin's change joined the last step: {id}"));
                self.merging = None;
                self.changed();
                return;
            }
            crate::applog::trail("plugin", &format!("a plugin changed the project: {id}"));
            self.record_step(Step::Plugin, before);
            self.changed();
        }
    }

    /// What the plugin's message changes joins the last undo step rather than making one of its
    /// own (`document.join_step`): undo then takes both back at once. Only right after a step of
    /// the person's (nothing to redo), so it never joins one undone: whether it joins.
    pub(crate) fn join_plugin_step(&mut self) -> bool {
        let joins = self.can_undo() && !self.can_redo();
        if let Some(step) = self.plugin_step.as_mut().filter(|s| s.is_ours()) {
            step.joins = joins;
            return joins;
        }
        false
    }

    /// The effects of row or drawing layer `id` of the open clip, and the frame their keys count
    /// from (a drawing layer's drawing's first, a row's the clip's).
    pub(crate) fn plugin_effects(&self, id: Id) -> Option<(&[Effect], u32)> {
        if let Some((r, d, l)) = self.find_drawing_layer(id) {
            let drawing = self.clip()?.layers.get(r)?.drawings.get(d)?;
            return Some((&drawing.layers.get(l)?.effects, drawing.start));
        }
        let row = self.clip()?.layers.get(self.row_index(id)?)?;
        Some((&row.effects, 1))
    }

    /// Changes the effects of row or drawing layer `id` by `f`, as a step: whether it changed.
    pub(crate) fn plugin_edit_effects(&mut self, id: Id, f: impl FnOnce(&mut Vec<Effect>) -> bool) -> bool {
        if self.find_drawing_layer(id).is_some() {
            return self.plugin_edit_layer(id, |l| f(&mut l.effects));
        }
        self.plugin_edit_row(id, |r| f(&mut r.effects))
    }

    /// The own keys of row or drawing layer `id` of the open clip, with what they count from and
    /// the plain values they override.
    pub(crate) fn plugin_keys(&self, id: Id) -> Option<PluginKeys<'_>> {
        if let Some((r, d, l)) = self.find_drawing_layer(id) {
            let drawing = self.clip()?.layers.get(r)?.drawings.get(d)?;
            let layer = drawing.layers.get(l)?;
            return Some(PluginKeys {
                keys: &layer.keyframes,
                start: drawing.start,
                length: Some(drawing.length),
                transform: layer.transform,
                opacity: layer.opacity,
                layer: Some(layer),
            });
        }
        let row = self.clip()?.layers.get(self.row_index(id)?)?;
        Some(PluginKeys {
            keys: &row.keyframes,
            start: 1,
            length: None,
            transform: row.transform,
            opacity: row.opacity,
            layer: None,
        })
    }

    /// Changes the own keys of row or drawing layer `id` by `f`, as a step (a path or text layer
    /// drawn again): whether it changed.
    pub(crate) fn plugin_edit_keys(&mut self, id: Id, f: impl FnOnce(&mut Keyframes) -> bool) -> bool {
        if self.find_drawing_layer(id).is_some() {
            return self.plugin_edit_layer(id, |l| {
                let changed = f(&mut l.keyframes);
                if changed && (l.is_path() || l.is_text()) {
                    l.redraw();
                }
                changed
            });
        }
        self.plugin_edit_row(id, |r| f(&mut r.keyframes))
    }

    /// Plugin `plugin`'s keys kept in the project.
    pub(crate) fn plugin_data(&self, plugin: &str) -> Option<&serde_json::Map<String, serde_json::Value>> {
        self.project.plugin_data.get(plugin)
    }

    /// Plugin `plugin`'s key `key` set to `value` (none: deleted), as a step: whether it changed.
    pub(crate) fn set_plugin_data(&mut self, plugin: &str, key: &str, value: Option<serde_json::Value>) -> bool {
        let now = self.project.plugin_data.get(plugin).and_then(|m| m.get(key));
        if now == value.as_ref() {
            return false;
        }
        self.step(Step::Plugin, |e| {
            let kept = e.project.plugin_data.entry(plugin.to_owned()).or_default();
            match value {
                Some(v) => {
                    kept.insert(key.to_owned(), v);
                }
                None => {
                    kept.remove(key);
                }
            }
            if kept.is_empty() {
                e.project.plugin_data.remove(plugin);
            }
            true
        })
    }

    /// A short notice over the canvas, from a plugin (`ui.notice`).
    pub(crate) fn plugin_notice(&mut self, text: String) {
        self.notice = Some(std::borrow::Cow::Owned(text));
        self.view_changed();
    }

    /// How many strokes have been kept (for the plugins' `stroke.end`).
    pub(crate) fn strokes_kept(&self) -> u64 {
        self.strokes_kept
    }

    /// How many strokes have been started (for the plugins' `stroke.start`).
    pub(crate) fn strokes_started(&self) -> u64 {
        self.strokes_started
    }

    /// The ids of the rows and drawing layers the open clip holds, rows each before their
    /// drawings' layers (for the plugins' `layer.delete`).
    pub(crate) fn layer_ids(&self) -> Vec<u64> {
        let Some(clip) = self.clip() else { return Vec::new() };
        let rows = clip.layers.iter();
        rows.flat_map(|row| {
            std::iter::once(row.id).chain(row.drawings.iter().flat_map(|d| d.layers.iter().map(|l| l.id)))
        })
        .collect()
    }

    /// A number that tells two of [`Editor::layer_ids`]'s lists apart, made without one (it is
    /// asked after every call while a plugin listens).
    pub(crate) fn layer_print(&self) -> u64 {
        let Some(clip) = self.clip() else { return 0 };
        let mix = |h: u64, id: u64| (h ^ id).wrapping_mul(0x0100_0000_01b3);
        clip.layers.iter().fold(0xcbf2_9ce4_8422_2325, |h, row| {
            row.drawings.iter().flat_map(|d| &d.layers).fold(mix(h, row.id), |h, l| mix(h, l.id))
        })
    }

    /// Times the selection was set (for the plugins' `selection.change`).
    pub(crate) fn selection_changes(&self) -> u64 {
        self.selection_changes
    }

    /// The drawing layer painting goes to now, if there is one (for the plugins' `layer.select`).
    pub(crate) fn painted_layer_id(&self) -> Option<u64> {
        self.current_drawing()?.layers.get(self.selected_drawing_layer()).map(|l| l.id)
    }

    /// How many rows and drawing layers the open clip holds (for the plugins' `layer.add`).
    pub(crate) fn layers_count(&self) -> usize {
        self.clip().map_or(0, |c| {
            c.layers.len() + c.layers.iter().flat_map(|r| &r.drawings).map(|d| d.layers.len()).sum::<usize>()
        })
    }

    /// Where drawing layer `id` is in the open clip: its row, its drawing and its place there.
    pub(crate) fn find_drawing_layer(&self, id: Id) -> Option<(usize, usize, usize)> {
        let clip = self.clip()?;
        clip.layers.iter().enumerate().find_map(|(r, row)| {
            row.drawings
                .iter()
                .enumerate()
                .find_map(|(d, drawing)| drawing.layers.iter().position(|l| l.id == id).map(|l| (r, d, l)))
        })
    }

    fn drawing_layer_by_id(&self, id: Id) -> Option<(&AnimationLayer, &DrawingLayer)> {
        let (r, d, l) = self.find_drawing_layer(id)?;
        let row = self.clip()?.layers.get(r)?;
        Some((row, row.drawings.get(d)?.layers.get(l)?))
    }

    fn drawing_layer_by_id_mut(&mut self, id: Id) -> Option<&mut DrawingLayer> {
        let (r, d, l) = self.find_drawing_layer(id)?;
        self.clip_mut()?.layers.get_mut(r)?.drawings.get_mut(d)?.layers.get_mut(l)
    }

    /// The place of row `id` in the open clip.
    pub(crate) fn row_index(&self, id: Id) -> Option<usize> {
        self.clip()?.layers.iter().position(|r| r.id == id)
    }

    /// `w` × `h` pixels of drawing layer `id`'s picture from `x`, `y` (its own pixels: the canvas's
    /// for a layer that hasn't been moved), premultiplied RGBA rows from the top, clear past what it
    /// holds. Only a pixel layer's.
    pub(crate) fn plugin_read_pixels(&self, id: Id, x: i32, y: i32, w: u32, h: u32) -> Option<Vec<u8>> {
        let (_, layer) = self.drawing_layer_by_id(id)?;
        if !layer.is_pixel() {
            return None;
        }
        let rect = IRect::new(x, y, x.checked_add(i32::try_from(w).ok()?)?, y.checked_add(i32::try_from(h).ok()?)?);
        Some(layer.pixels.read_rect_any(rect))
    }

    /// Whether a plugin may write into drawing layer `id`: a pixel layer, neither it nor its row
    /// locked.
    pub(crate) fn plugin_can_write(&self, id: Id) -> bool {
        self.drawing_layer_by_id(id).is_some_and(|(row, layer)| layer.is_pixel() && !layer.locked && !row.locked)
    }

    /// `pixels` (premultiplied RGBA, `w` × `h`) written into drawing layer `id`'s picture at `x`,
    /// `y`, what lies past the canvas left out. False if the layer can't take them.
    pub(crate) fn plugin_write_pixels(&mut self, id: Id, x: i32, y: i32, w: u32, h: u32, pixels: &[u8]) -> bool {
        if !self.plugin_can_write(id) || pixels.len() != w as usize * h as usize * 4 {
            return false;
        }
        let Some(layer) = self.drawing_layer_by_id_mut(id) else { return false };
        layer.pixels.paste(x, y, w, h, pixels);
        self.changed();
        true
    }

    /// `w` × `h` bytes of the selection from `x`, `y`, a byte a pixel (0 out, 255 in); all 255
    /// with nothing selected (everything is then worked on).
    pub(crate) fn plugin_read_mask(&self, x: i32, y: i32, w: u32, h: u32) -> Option<Vec<u8>> {
        let rect = IRect::new(x, y, x.checked_add(i32::try_from(w).ok()?)?, y.checked_add(i32::try_from(h).ok()?)?);
        let Some(mask) = self.sel.mask.as_ref() else {
            return Some(vec![255; w as usize * h as usize]);
        };
        Some(mask.read_rect_any(rect).as_chunks::<4>().0.iter().map(|p| p[3]).collect())
    }

    /// The selection set from bytes: not offered here (a selection is made of shapes; a plugin sets
    /// one with `selection.set_rect`). False.
    pub(crate) fn plugin_write_mask(&mut self, _x: i32, _y: i32, _w: u32, _h: u32, _mask: &[u8]) -> bool {
        false
    }

    /// The selection as the rectangle (or ellipse in it) `x`, `y`, `w` × `h`, in canvas pixels.
    pub(crate) fn plugin_select(&mut self, rect: [f32; 4], ellipse: bool) -> bool {
        let shape = if ellipse { Shape::Ellipse(rect) } else { Shape::Rect(rect) };
        if shape.is_degenerate() {
            return false;
        }
        self.step(Step::Selection, |e| {
            e.set_selection(Some(Selection::of(shape)));
            true
        })
    }

    /// Nothing selected; or what was selected turned inside out.
    pub(crate) fn plugin_select_none(&mut self) -> bool {
        if self.sel.area.is_none() {
            return false;
        }
        self.step(Step::Selection, |e| {
            e.set_selection(None);
            true
        })
    }

    pub(crate) fn plugin_select_invert(&mut self) -> bool {
        let Some(mut area) = self.sel.area.clone() else { return false };
        area.inverted = !area.inverted;
        self.step(Step::Selection, |e| {
            e.set_selection(Some(area));
            true
        })
    }

    /// The selection's box in canvas pixels (`[x, y, w, h]`), if something is selected.
    pub(crate) fn plugin_selection_bounds(&self) -> Option<[i32; 4]> {
        let b = self.sel.mask.as_ref()?.content_bounds();
        (b.width() > 0 && b.height() > 0).then(|| [b.x0, b.y0, b.width() as i32, b.height() as i32])
    }

    /// Changes drawing layer `id` by `f`, as a step: whether it changed.
    pub(crate) fn plugin_edit_layer(&mut self, id: Id, f: impl FnOnce(&mut DrawingLayer) -> bool) -> bool {
        if self.find_drawing_layer(id).is_none() {
            return false;
        }
        self.step(Step::Plugin, |e| e.drawing_layer_by_id_mut(id).is_some_and(f))
    }

    /// Changes row `id` by `f`, as a step: whether it changed.
    pub(crate) fn plugin_edit_row(&mut self, id: Id, f: impl FnOnce(&mut AnimationLayer) -> bool) -> bool {
        let Some(index) = self.row_index(id) else { return false };
        self.step(Step::Plugin, |e| e.clip_mut().and_then(|c| c.layers.get_mut(index)).is_some_and(f))
    }

    /// Selects drawing layer `id`: its row selected, the frame moved onto its drawing.
    pub(crate) fn plugin_select_layer(&mut self, id: Id) -> bool {
        let Some((r, d, l)) = self.find_drawing_layer(id) else { return false };
        let start = self.clip().and_then(|c| c.layers.get(r)?.drawings.get(d)).map(|d| d.start);
        self.select_layer(r);
        if let Some(start) = start
            && !self.current_drawing().is_some_and(|dr| dr.layers.iter().any(|x| x.id == id))
        {
            self.go_to_frame(start);
        }
        self.select_drawing_layer(l);
        true
    }

    /// The ids of the pixel layers a filter goes over: `layer` (the selected drawing layer if none),
    /// or with `frame`, every visible pixel layer of each row's drawing on the current frame.
    pub(crate) fn plugin_filter_layers(&self, frame: bool) -> Vec<Id> {
        let Some(clip) = self.clip() else { return Vec::new() };
        if frame {
            let f = self.frame();
            return clip
                .layers
                .iter()
                .filter(|r| r.visible && !r.locked)
                .filter_map(|r| r.drawings.iter().find(|d| d.covers(f)))
                .flat_map(|d| d.layers.iter())
                .filter(|l| l.is_pixel() && l.visible && !l.locked)
                .map(|l| l.id)
                .collect();
        }
        let chosen = self.current_drawing().and_then(|d| d.layers.get(self.selected_drawing_layer()));
        chosen.filter(|l| l.is_pixel()).map(|l| vec![l.id]).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use tooncraft_engine::project::Project;

    use crate::editor::Editor;

    #[test]
    fn a_plugins_changes_in_one_message_are_one_undo_step() {
        let mut e = Editor::new(Project::new("t", 64, 48, 24));
        assert!(e.add_drawing());
        let steps = e.undo_steps();
        let id = e.drawing_layers()[0].id;
        e.begin_plugin_step();
        assert!(e.plugin_write_pixels(id, 2, 3, 2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]));
        assert!(e.add_drawing_layer());
        assert!(e.rename_layer(0, "Renamed"));
        e.end_plugin_step("jane.test");
        assert_eq!(e.undo_steps(), steps + 1);
        assert_eq!(e.plugin_read_pixels(id, 2, 3, 2, 1).unwrap(), [255, 0, 0, 255, 0, 0, 255, 255]);
        assert!(e.undo());
        assert_eq!(e.undo_steps(), steps);
        assert_eq!(e.plugin_read_pixels(id, 2, 3, 2, 1).unwrap(), [0; 8]);
        assert_eq!(e.drawing_layers().len(), 1);
        // a message that changes nothing takes no step
        e.begin_plugin_step();
        e.end_plugin_step("jane.test");
        assert_eq!(e.undo_steps(), steps);
    }

    /// The person does something while a plugin's message is under way: it is a step of theirs, what
    /// the plugin did before it one before, and what it does after one after. An undo of theirs
    /// takes back what the plugin did so far, not a step of their own before it.
    #[test]
    fn what_the_person_does_during_a_plugins_message_is_a_step_of_their_own() {
        let mut e = Editor::new(Project::new("t", 64, 48, 24));
        assert!(e.add_drawing());
        let steps = e.undo_steps();
        let id = e.drawing_layers()[0].id;
        let red = |e: &Editor, x: i32| e.plugin_read_pixels(id, x, 0, 1, 1).unwrap()[0] == 255;
        let person = |e: &mut Editor, does: fn(&mut Editor) -> bool| {
            std::thread::scope(|s| s.spawn(|| assert!(does(e))).join().unwrap());
        };
        e.begin_plugin_step();
        assert!(e.plugin_write_pixels(id, 0, 0, 1, 1, &[255, 0, 0, 255]));
        person(&mut e, Editor::add_drawing_layer);
        e.begin_plugin_step();
        assert!(e.plugin_write_pixels(id, 1, 0, 1, 1, &[255, 0, 0, 255]));
        assert_eq!(e.undo_steps(), steps + 2);
        e.end_plugin_step("jane.test");
        assert_eq!(e.undo_steps(), steps + 3);
        let now = |e: &Editor| (red(e, 0), e.drawing_layers().len(), red(e, 1));
        assert_eq!(now(&e), (true, 2, true));
        assert!(e.undo());
        assert_eq!(now(&e), (true, 2, false));
        assert!(e.undo());
        assert_eq!(now(&e), (true, 1, false));
        assert!(e.undo());
        assert_eq!(now(&e), (false, 1, false));

        assert!(e.add_drawing_layer());
        e.begin_plugin_step();
        assert!(e.plugin_write_pixels(id, 0, 0, 1, 1, &[255, 0, 0, 255]));
        person(&mut e, Editor::undo);
        assert_eq!(now(&e), (false, 2, false));
        e.end_plugin_step("jane.test");
        assert!(e.undo());
        assert_eq!(e.drawing_layers().len(), 1);
    }

    /// A plugin's message still under way as another project opens: no undo of the project opened
    /// brings the one left back in its place.
    #[test]
    fn a_plugins_message_under_way_as_another_project_opens_is_no_step_back_to_the_one_left() {
        let mut e = Editor::new(Project::new("left", 64, 48, 24));
        e.begin_plugin_step();
        assert!(e.add_drawing_layer());
        e.open(Project::new("opened", 32, 24, 24), &tooncraft_engine::projfile::EditState::default());
        assert!(e.add_drawing_layer());
        e.end_plugin_step("jane.test");
        while e.undo() {}
        assert_eq!((e.project.width, e.project.height), (32, 24));
    }

    #[test]
    fn a_locked_layer_or_row_refuses_a_plugins_pixels() {
        let mut e = Editor::new(Project::new("t", 64, 48, 24));
        assert!(e.add_drawing());
        let id = e.drawing_layers()[0].id;
        assert!(e.plugin_can_write(id));
        assert!(e.set_layer_locked(0, true));
        assert!(!e.plugin_can_write(id));
        assert!(!e.plugin_write_pixels(id, 0, 0, 1, 1, &[1, 2, 3, 255]));
        assert!(e.set_layer_locked(0, false));
        // a wrong length, or a layer that isn't there
        assert!(!e.plugin_write_pixels(id, 0, 0, 2, 1, &[1, 2, 3, 255]));
        assert!(!e.plugin_write_pixels(999_999, 0, 0, 1, 1, &[1, 2, 3, 255]));
    }

    #[test]
    fn undo_goes_by_without_its_notice_while_a_plugin_holds_it_hidden() {
        use crate::app_values::{Held, UNDO_HIDDEN};
        let mut e = Editor::new(Project::new("t", 64, 48, 24));
        assert!(e.add_drawing() && e.add_drawing());
        assert!(e.undo() && e.notice.is_some());
        e.notice = None;
        e.set_held(Held::new(vec![(UNDO_HIDDEN.into(), 1)]));
        assert!(e.undo() && e.notice.is_none());
        assert!(e.redo() && e.notice.is_none());
    }
}
