//! Symbols in the editor: Create Symbol on a drawing or on rows, a symbol entered to edit its own
//! clip and left again (the clips it was entered from drawn faintly behind), and the Properties
//! panel's Symbol and Time cards.
//!
//! Entering a symbol isn't an undo step: its clip opens in place of the scene, on its own canvas,
//! at the frame the symbol showed, and the breadcrumb leads back to where the editor was. Undo
//! steps are the project's: undoing one taken in another clip opens that clip alone.

use std::collections::HashSet;

use crate::editor::Step;
use tooncraft_engine::export::render::{self, Resampling};
use tooncraft_engine::geom::Affine;
use tooncraft_engine::keyframes::KeyValue;
use tooncraft_engine::playback::LoopMode;
use tooncraft_engine::project::{Clip, DrawingLayer, Id, Project};
use tooncraft_engine::raster::Raster;
use tooncraft_engine::symbol::{MAX_TIME_SLIDER, SymbolUse, TIME};
use tooncraft_engine::transform::place;
use tooncraft_engine::view::View;

use super::{Editor, LayerList, open_clip};

/// The id the clips a symbol was entered from are drawn behind it with.
pub(crate) const CONTEXT_ID: u64 = u64::MAX - 4;

/// The most bytes of symbols' frames kept from drawing the clips a symbol was entered from, for
/// the next time they are drawn (another symbol entered there, an edit, a symbol left).
pub(crate) const CONTEXT_FRAMES_MOST: u64 = 128 << 20;

/// What a change did to what the symbols' frames are drawn from (see
/// [`Editor::symbols_changed`]).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SymbolsChange {
    /// Nothing they are drawn from.
    None,
    /// These symbol clips (each changed, made or taken away), the rest as they were.
    Clips(HashSet<Id>),
    /// The videos or the file's ids: every frame may draw otherwise.
    All,
}

/// The symbol clips `after` holds otherwise than `before` (changed, of another size, new) or no
/// longer holds: each clip shared by both lists is the same.
pub(crate) fn changed_clips(
    before: &tooncraft_engine::project::Symbols,
    after: &tooncraft_engine::project::Symbols,
) -> HashSet<Id> {
    if after.shares(before) {
        return HashSet::new();
    }
    let mut out = HashSet::new();
    for s in after.iter() {
        let same = before
            .iter()
            .find(|b| b.clip.id == s.clip.id)
            .is_some_and(|b| b.clip.shares(&s.clip) && (b.width, b.height) == (s.width, s.height));
        if !same {
            out.insert(s.clip.id);
        }
    }
    out.extend(before.iter().map(|b| b.clip.id).filter(|id| !after.iter().any(|s| s.clip.id == *id)));
    out
}

/// A symbol clip entered to edit, and where the editor was in the clip it was entered from.
#[derive(Clone, Debug)]
pub(crate) struct Entered {
    pub clip: Id,
    /// The frame, view, row and layer of the clip it was entered from, put back on leaving.
    pub parent_frame: u32,
    pub parent_view: View,
    pub parent_fitted: bool,
    pub parent_layer: usize,
    pub parent_drawing_layer: usize,
    /// The symbol layer it was entered through and the map from its clip to the canvas of the
    /// clip it was entered from (none: opened from the Library or alone, nothing drawn behind).
    pub through: Option<(Id, Affine)>,
    /// Opened alone (by an undo): back leads to the first scene, not to where the editor was.
    pub alone: bool,
}

/// What the picture behind an open symbol is made for: each clip entered, the layer it was
/// entered through and the frame of the clip it was entered from, innermost last; and the open
/// canvas.
pub(crate) type ContextPlace = (Vec<(Id, Option<Id>, u32)>, (u32, u32));

/// The place of the picture behind the clips `entered` open on a canvas `canvas`.
pub(crate) fn place_of(entered: &[Entered], canvas: (u32, u32)) -> ContextPlace {
    (entered.iter().map(|e| (e.clip, e.through.map(|(l, _)| l), e.parent_frame)).collect(), canvas)
}

/// The picture behind an open symbol made last (none: there was nothing to make), the place it is
/// for, and the number of what it was made from (`frame_work::Kept::context`): shown while that
/// place is open, made again once the number moves on.
#[derive(Debug)]
pub(crate) struct ContextShown {
    pub pixels: Option<Raster>,
    pub place: ContextPlace,
    pub kept: u64,
}

/// The Symbol and Time cards of the selected symbol layer.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SymbolCard {
    /// The Clip row: the clip's name.
    pub clip_name: String,
    /// Its Loop Mode's place in the list (Don't Loop, Normal, Boomerang) and name.
    pub loop_mode: u32,
    pub loop_label: String,
    pub own_rate: bool,
    pub muted: bool,
    /// The Time at the current frame (its keys' where it has any) and the slider's range.
    pub time: u32,
    /// Its clip has frame markers: the Time card starts with Select From Markers.
    pub markers: bool,
    pub time_min: u32,
    pub time_max: u32,
}

/// The breadcrumb while a symbol is open: the clip it was entered from, and its own.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SymbolPath {
    pub parent: String,
    pub current: String,
}

/// The Loop Mode list of a symbol layer.
pub const LOOP_MODES: [&str; 3] = ["Don't Loop", "Normal", "Boomerang"];

/// Its place in [`LOOP_MODES`].
fn loop_place(u: &SymbolUse) -> u32 {
    match (u.looping, u.mode) {
        (false, _) => 0,
        (true, LoopMode::Normal) => 1,
        (true, LoopMode::Boomerang) => 2,
    }
}

/// `clip` with layer `id` hidden (the symbol layer a clip was entered through), and no longer a
/// symbol layer: its frame isn't drawn for a picture that doesn't show it.
fn without(clip: &Clip, id: Id) -> Clip {
    let mut c = clip.clone();
    for l in c.layers.iter_mut().flat_map(|r| r.drawings.iter_mut()).flat_map(|d| d.layers.iter_mut()) {
        if l.id == id {
            l.visible = false;
            l.symbol = None;
        }
    }
    c
}

/// Frame `frame` of `clip` (on `canvas`) as a picture, its symbol layers showing.
fn clip_picture(
    p: &Project,
    clip: &Clip,
    frame: u32,
    canvas: (u32, u32),
    pictures: &mut tooncraft_engine::symbol::SymbolPictures,
) -> Raster {
    let shown = p.with_symbols_kept(clip, frame, canvas, pictures);
    let cap = pictures.effect_cap();
    let bytes = render::frame(&shown, &p.file, frame, canvas, canvas.0, canvas.1, Resampling::Standard, cap);
    let mut r = Raster::new(canvas.0, canvas.1);
    r.paste(0, 0, canvas.0, canvas.1, &bytes);
    r.drop_clear_tiles();
    r
}

/// The picture of the clips a symbol open on a canvas `canvas` was entered from (`entered`, the
/// innermost last; the outermost from scene `scene` of `project`), each without the symbol layer
/// entered through, at the frame they were left on, where they lie around it; the symbols' frames
/// in them taken from and kept in `pictures`.
pub(crate) fn context_picture(
    project: &Project,
    entered: &[Entered],
    scene: usize,
    canvas: (u32, u32),
    pictures: &mut tooncraft_engine::symbol::SymbolPictures,
) -> Option<Raster> {
    let top = entered.last()?;
    top.through?;
    let frame = top.parent_frame;
    // each level from the innermost out: the clip it was entered from, the layer, and the map
    // from that clip's canvas to the open one's
    let mut map = Affine::IDENTITY;
    let mut levels = Vec::new();
    for k in (0..entered.len()).rev() {
        let Some(e) = entered.get(k) else { break };
        let Some((layer, to_parent)) = e.through else { break };
        map = to_parent.inverse().unwrap_or(to_parent).then(map);
        let parent = match k.checked_sub(1).and_then(|j| entered.get(j)) {
            Some(outer) => project.symbol(outer.clip).map(|s| (&*s.clip, (s.width, s.height))),
            None => project.scenes.get(scene).map(|c| (c, (project.width, project.height))),
        };
        let Some((clip, size)) = parent else { break };
        levels.push((clip, size, layer, map));
    }
    let mut out = Raster::new(canvas.0, canvas.1);
    for (clip, size, layer, map) in levels.into_iter().rev() {
        let picture = clip_picture(project, &without(clip, layer), frame, size, pictures);
        out.composite_over(&place(&picture, map, canvas.0, canvas.1, false), 1.0);
    }
    Some(out)
}

impl Editor {
    /// The symbol clip open (none: a scene).
    pub fn open_symbol(&self) -> Option<Id> {
        self.entered.last().map(|e| e.clip)
    }

    /// Settings' Show Symbol Context in Editor Background and its opacity (0..1).
    pub fn set_symbol_context(&mut self, show: bool, opacity: f32) {
        let opacity = if opacity.is_finite() { opacity.clamp(0.0, 1.0) } else { 0.5 };
        if self.symbol_context != (show, opacity) {
            self.symbol_context = (show, opacity);
            self.context_picture = None;
            self.let_go_context();
            self.kept.symbols = super::frame_work::fresh();
            self.changed();
        }
    }

    /// The symbols' pictures a frame's made ones took the place of, to let go of with the session
    /// let go.
    pub(crate) fn take_let_go(&mut self) -> Option<tooncraft_engine::symbol::SymbolPictures> {
        self.let_go.take()
    }

    /// What the symbol clips' frames kept take.
    pub(crate) fn symbol_frames_memory(&mut self) -> tooncraft_engine::symbol::FramesMemory {
        self.symbol_pictures.frames_memory()
    }

    /// What changed since `before` (a copy of the project) of what the symbols' frames are drawn
    /// from: the symbol clips (shared with it until one of them changes them), the videos and the
    /// file's ids. A step changing only the scene keeps every frame drawn, one changing a clip
    /// every frame but that clip's and its holders'.
    pub(crate) fn symbols_changed(&self, before: &tooncraft_engine::project::Project) -> SymbolsChange {
        let videos =
            |p: &tooncraft_engine::project::Project| p.videos.iter().map(|v| (v.id, v.bytes.len())).collect::<Vec<_>>();
        if videos(&self.project) != videos(before) || self.project.file != before.file {
            return SymbolsChange::All;
        }
        let clips = changed_clips(&before.symbols, &self.project.symbols);
        if clips.is_empty() { SymbolsChange::None } else { SymbolsChange::Clips(clips) }
    }

    /// Forgets the symbols' pictures `change` may have changed: every one, or those of the clips
    /// changed and of the clips holding them (the picture behind an open symbol with them, when it
    /// shows one), the rest kept.
    pub(crate) fn forget_changed_symbols(&mut self, change: SymbolsChange) {
        let clips = match change {
            SymbolsChange::None => return,
            SymbolsChange::All => {
                self.forget_symbol_pictures();
                return;
            }
            SymbolsChange::Clips(clips) => clips,
        };
        let gone = tooncraft_engine::symbol::with_holders(&self.project.symbols, &clips);
        self.symbol_pictures.forget_clips(&gone);
        self.context_symbols.forget_clips(&gone);
        if self.context_shows_any(&clips, &gone) {
            self.let_go_context();
        }
        // (pictures made away from the editor before now aren't taken in)
        self.kept.symbols = super::frame_work::fresh();
        self.ahead.call_off();
    }

    /// Whether the picture of the clips the open symbol was entered from shows any change: one of
    /// those clips changed (`changed`), or a symbol layer in them (the layer each was entered
    /// through left out) showing a clip changed or holding one (`gone`).
    fn context_shows_any(&self, changed: &HashSet<Id>, gone: &HashSet<Id>) -> bool {
        for (k, e) in self.entered.iter().enumerate() {
            let Some((layer, _)) = e.through else { continue };
            let parent = match k.checked_sub(1).and_then(|j| self.entered.get(j)) {
                Some(outer) if changed.contains(&outer.clip) => return true,
                Some(outer) => self.project.symbol(outer.clip).map(|s| &*s.clip),
                None => self.project.scenes.get(self.scene),
            };
            if parent.is_some_and(|c| self.project.symbols_in_except(c, layer).iter().any(|id| gone.contains(id))) {
                return true;
            }
        }
        false
    }

    /// Whether symbols are laid out for the screen's GPU (else drawn on the processor, as before):
    /// see `tooncraft_engine::symbol::SymbolPictures::gpu`.
    pub(crate) fn set_gpu_symbols(&mut self, on: bool) {
        if self.symbol_pictures.gpu != on {
            self.symbol_pictures.gpu = on;
            self.forget_symbol_pictures();
            self.changed();
        }
    }

    /// The most bytes the shown clip's symbol frames may take on the GPU at once (none: no
    /// limit); the symbol layers past it are drawn on the processor (see
    /// `tooncraft_engine::symbol::SymbolPictures::set_frames_budget`).
    pub(crate) fn set_symbol_frames_budget(&mut self, bytes: Option<u64>) {
        self.symbol_pictures.set_frames_budget(bytes);
    }

    /// The most bytes of symbols' frames drawn on the processor kept at once (half of it for
    /// those drawn ahead of need), and of those kept from drawing the picture behind an open
    /// symbol (see `SymbolPictures::set_processor_budget`).
    pub(crate) fn set_symbol_processor_budget(&mut self, bytes: u64) {
        self.symbol_pictures.set_processor_budget(bytes);
        self.context_symbols.set_processor_budget(bytes.min(CONTEXT_FRAMES_MOST));
    }

    /// The picture behind an open symbol has its clips' effects worked on within `cap` pixels a
    /// side from now on (the effect quality; see `SymbolPictures::set_effect_cap`).
    pub(crate) fn set_context_effect_cap(&mut self, cap: u32) {
        self.context_symbols.set_effect_cap(cap);
    }

    /// What symbols hold may have changed: their pictures are made again.
    pub(crate) fn forget_symbol_pictures(&mut self) {
        self.symbol_pictures.forget();
        self.context_symbols.forget();
        self.let_go_context();
        // (pictures made away from the editor before now aren't taken in)
        self.kept.symbols = super::frame_work::fresh();
        self.ahead.call_off();
    }

    /// Gives the symbol layers showing at the current frame their pictures, and makes the
    /// picture of the clips the open symbol was entered from when it shows.
    pub(crate) fn show_symbols(&mut self) {
        let (scene, open, frame) = (self.scene, self.open_symbol(), self.frame);
        self.project.show_symbols(scene, open, frame, &mut self.symbol_pictures);
        if self.context_wanted() {
            let made = self.make_context();
            self.keep_context(made, self.kept.context, self.context_place());
        }
    }

    /// The picture of the clips the open symbol was entered from (see [`context_picture`]), when
    /// Settings show it.
    fn make_context(&mut self) -> Option<Raster> {
        if !self.symbol_context.0 {
            return None;
        }
        let canvas = self.canvas_size();
        context_picture(&self.project, &self.entered, self.scene, canvas, &mut self.context_symbols)
    }

    /// A copy of the symbols' frames kept from drawing the picture behind an open symbol, to draw
    /// it away from the editor (see [`Editor::take_context_symbols`]).
    pub(crate) fn context_symbols(&self) -> tooncraft_engine::symbol::SymbolPictures {
        self.context_symbols.clone()
    }

    /// Takes back the symbols' frames kept from drawing the picture behind an open symbol away
    /// from the editor (made from what it holds still).
    pub(crate) fn take_context_symbols(&mut self, pictures: tooncraft_engine::symbol::SymbolPictures) {
        self.context_symbols = pictures;
    }

    /// The open clip changed (a symbol entered or left): its picture behind is made again; the
    /// symbols' frames stay kept (inside a symbol those of it and of its holders are neither taken
    /// nor kept: see `SymbolPictures::fresh_for`).
    pub(super) fn open_clip_changed(&mut self) {
        self.context_picture = None;
        self.let_go_context();
        // (pictures made away from the editor for the clip open before aren't taken in)
        self.kept.symbols = super::frame_work::fresh();
        self.ahead.call_off();
    }

    /// What the picture behind the open symbol is drawn from changed (or it is let go of): it is
    /// made again, the one there shown meanwhile while it is for the place open (see
    /// [`ContextShown`]); one being made is no longer taken in.
    fn let_go_context(&mut self) {
        self.kept.context = super::frame_work::fresh();
        self.context_asked = None;
        self.context_ahead.call_off();
        // (one for another place no longer shows)
        if self.context_picture.as_ref().is_some_and(|c| c.place != self.context_place()) {
            self.context_picture = None;
        }
    }

    /// Where the picture behind the open symbol is for (see [`ContextPlace`]).
    fn context_place(&self) -> ContextPlace {
        place_of(&self.entered, self.canvas_size())
    }

    /// Keeps `picture`, made for the picture behind numbered `kept` at `place`, while that is
    /// still what it is drawn from (shown while that place is open).
    fn keep_context(&mut self, picture: Option<Raster>, kept: u64, place: ContextPlace) {
        if kept == self.kept.context && self.context_wanted() {
            self.context_picture = Some(ContextShown { pixels: picture, place, kept });
        }
    }

    /// Whether the picture behind the open symbol is wanted and being made on its thread (the
    /// screen is drawn again as it comes).
    pub(crate) fn context_coming(&self) -> bool {
        self.drawn_ahead
            && self.context_asked == Some(self.kept.context)
            && self.context_wanted()
            && self.context_ahead.making(self.kept.context)
    }

    /// The picture behind the open symbol asked of its thread when it is wanted and the canvas
    /// leaves the symbols to the thread drawing ahead (see `context_ahead`). Whether the thread
    /// makes it (else a frame makes it itself).
    pub(crate) fn ask_context(&mut self) -> bool {
        if !self.drawn_ahead || !self.context_wanted() || self.context_ahead.failed() {
            return false;
        }
        let kept = self.kept.context;
        if self.context_asked == Some(kept) && self.context_ahead.making(kept) {
            return true;
        }
        let job = super::context_ahead::ContextJob {
            project: self.project.frame_copy(self.scene),
            entered: self.entered.clone(),
            canvas: self.canvas_size(),
            pictures: self.context_symbols.clone(),
            kept,
            symbols: self.kept.symbols,
        };
        let asked = self.context_ahead.want(job);
        self.context_asked = asked.then_some(kept);
        asked
    }

    /// Takes in the picture behind the open symbol its thread made since this was last done, while
    /// it is still what is drawn from (and the symbols' frames it kept, while those it started
    /// from are still kept).
    pub(crate) fn take_context_made(&mut self) {
        if self.context_asked.is_none() {
            return;
        }
        let kept = self.kept.context;
        if let Some(made) = self.context_ahead.take(kept) {
            self.context_asked = None;
            if made.symbols == self.kept.symbols
                && let Some(pictures) = made.pictures
            {
                self.context_symbols = pictures;
            }
            self.keep_context(made.picture, kept, made.place);
        }
    }

    /// Whether the clips the open symbol was entered from are drawn faintly behind it (Settings
    /// show them, and it was entered through a symbol layer, not opened on its own).
    pub(crate) fn context_behind(&self) -> bool {
        self.symbol_context.0 && self.entered.last().is_some_and(|e| e.through.is_some())
    }

    /// Whether the picture of the clips the open symbol was entered from shows and isn't made yet
    /// from what it is drawn from now, for the place open (its canvas cropped since, say).
    pub(crate) fn context_wanted(&self) -> bool {
        self.context_behind()
            && self
                .context_picture
                .as_ref()
                .is_none_or(|c| c.kept != self.kept.context || c.place != self.context_place())
    }

    /// The symbol clips entered, for making their context away from the editor.
    pub(crate) fn entered_clips(&self) -> &[Entered] {
        &self.entered
    }

    /// Takes the context picture made away from the editor for the picture behind numbered
    /// `kept` at `place`, while it is still wanted and drawn from the same.
    pub(crate) fn take_context(&mut self, picture: Option<Raster>, kept: u64, place: ContextPlace) {
        self.keep_context(picture, kept, place);
    }

    /// The picture drawn behind the open symbol and how strongly, if any: the one made last for
    /// the place open (while it is made again, as it was).
    pub(crate) fn symbol_context_picture(&self) -> Option<(&Raster, f32)> {
        let c = self.context_picture.as_ref().filter(|_| self.symbol_context.0 && self.context_behind())?;
        if c.place != self.context_place() {
            return None;
        }
        c.pixels.as_ref().map(|r| (r, self.symbol_context.1))
    }

    /// The breadcrumb's names while a symbol is open.
    pub fn symbol_path(&self) -> Option<SymbolPath> {
        let top = self.entered.last()?;
        let current = self.project.symbol(top.clip)?.clip.name.clone();
        let n = self.entered.len();
        let parent = match n.checked_sub(2).and_then(|i| self.entered.get(i)) {
            Some(outer) => self.project.symbol(outer.clip).map(|s| s.clip.name.clone()),
            // entered from the scene; opened alone, the first scene leads back
            None if !top.alone => self.project.scenes.get(self.scene).map(|c| c.name.clone()),
            None => self.project.scenes.first().map(|c| c.name.clone()),
        }
        .unwrap_or_default();
        Some(SymbolPath { parent, current })
    }

    /// The symbol layer `index` of the current drawing and its settings, if it is one.
    pub(super) fn symbol_layer(&self, index: usize) -> Option<(&DrawingLayer, &SymbolUse)> {
        let l = self.current_drawing()?.layers.get(index)?;
        Some((l, l.symbol.as_ref()?))
    }

    /// Whether layer `index` of the current drawing is a symbol layer (Edit Clip is offered).
    pub fn is_symbol_layer(&self, index: usize) -> bool {
        self.symbol_layer(index).is_some()
    }

    /// Edit Clip on symbol layer `index` of the current drawing: its clip opens in place of the
    /// one open, on its own canvas fitted to the screen, at the frame the symbol shows now, with
    /// the clip it was entered from drawn faintly behind. No undo step.
    pub fn edit_clip(&mut self, index: usize) -> bool {
        let Some(clip) = self.clip() else { return false };
        let Some(row) = clip.layers.get(self.layer) else { return false };
        let times = clip.row_times(self.frame);
        let Some(Some(time)) = times.get(self.layer) else { return false };
        let Some(d) = row.drawing_at(time.frame).and_then(|j| row.drawings.get(j)) else { return false };
        let Some(l) = d.layers.get(index) else { return false };
        let Some(u) = l.symbol.as_ref() else { return false };
        let Some(s) = self.project.symbol(u.clip) else { return false };
        let local = i64::from(time.frame) - i64::from(d.start);
        let at = u.frame_at(&l.keyframes, local, clip.rate(), s.clip.rate(), s.clip.length());
        let to_parent = row.world_at(l, time, local, clip.fps, self.effects_shown());
        let (target, through) = (u.clip, (l.id, to_parent));
        self.finish_in_hand();
        self.player.pause();
        // a clip open further out: back to it
        if let Some(i) = self.entered.iter().position(|e| e.clip == target) {
            while self.entered.len() > i + 1 {
                self.leave_symbol();
            }
            return true;
        }
        self.entered.push(super::symbols::Entered {
            clip: target,
            parent_frame: self.frame,
            parent_view: self.view,
            parent_fitted: self.fitted,
            parent_layer: self.layer,
            parent_drawing_layer: index,
            through: Some(through),
            alone: false,
        });
        self.opened_clip(at);
        true
    }

    /// The open clip changed: at frame `frame`, its top row and that row's top layer chosen,
    /// nothing selected beside them, fitted to the screen, with its own onion skin switch, loop,
    /// timeline mode and frame width, its timeline folded.
    pub(super) fn opened_clip(&mut self, frame: u32) {
        self.sync_view();
        self.timeline_expanded = false;
        self.set_selection(None);
        self.frame = frame.max(1);
        self.layer = 0;
        self.drawing_layer = 0;
        self.clamp_place();
        self.clear_secondary_in_step();
        self.open_clip_changed();
        self.fit();
        self.changed();
    }

    /// Back to the clip the open symbol was entered from (the breadcrumb's left half): at the
    /// frame, view, row and layer it was left with, and its own onion skin switch, loop, timeline
    /// mode and frame width, the timeline folded. A symbol opened alone leads back to the first
    /// scene. False when no symbol is open.
    pub fn leave_symbol(&mut self) -> bool {
        // (while the clip is still the one open: what is in hand lands in it)
        self.finish_in_hand();
        let Some(e) = self.entered.pop() else { return false };
        self.player.pause();
        if e.alone {
            self.entered.clear();
            self.scene = 0;
            self.opened_clip(1);
            return true;
        }
        self.sync_view();
        self.timeline_expanded = false;
        self.set_selection(None);
        self.frame = e.parent_frame;
        self.layer = e.parent_layer;
        self.drawing_layer = e.parent_drawing_layer;
        self.clamp_place();
        self.clear_secondary_in_step();
        self.open_clip_changed();
        self.view = e.parent_view;
        self.fitted = e.parent_fitted;
        if self.fitted {
            self.fit();
        }
        self.changed();
        true
    }

    /// After an undo or redo whose step was taken in clip `open` (none: a scene): that clip opens
    /// alone when it isn't the one open; a symbol open that is gone is left.
    pub(crate) fn reopen_after_undo(&mut self, open: Option<Id>) {
        if self.open_symbol() != open {
            self.entered.clear();
            if let Some(id) = open.filter(|id| self.project.symbol(*id).is_some()) {
                self.entered.push(Entered {
                    clip: id,
                    parent_frame: 1,
                    parent_view: self.view,
                    parent_fitted: true,
                    parent_layer: 0,
                    parent_drawing_layer: 0,
                    through: None,
                    alone: true,
                });
            }
            self.fit();
        }
        while self.entered.last().is_some_and(|e| self.project.symbol(e.clip).is_none()) {
            self.entered.pop();
        }
        self.sync_view();
    }

    /// Where the editor is in the scene: the frame, row and layer it was left on when a symbol is
    /// open.
    pub(crate) fn scene_place(&self) -> (u32, usize, usize) {
        match self.entered.first().filter(|e| !e.alone) {
            Some(e) => (e.parent_frame, e.parent_layer, e.parent_drawing_layer),
            None if self.entered.is_empty() => (self.frame, self.layer, self.selected_drawing_layer()),
            None => (1, 0, 0),
        }
    }

    /// The drawing menu's Create Symbol on drawing `id` of row `row`: the drawing moves into a new
    /// symbol clip and a drawing holding one symbol layer showing it takes its place, which is
    /// chosen. One undo step.
    pub(crate) fn create_symbol_from_drawing(&mut self, row: usize, id: Id) -> bool {
        self.step(Step::SymbolCreated, |e| {
            let size = e.canvas_size();
            let (scene, open) = (e.scene, e.open_symbol());
            let Some(mut clip) = e.clip().cloned() else { return false };
            let Some(index) = clip.layers.get(row).and_then(|r| r.drawing_index(id)) else { return false };
            let Some(start) = clip.layers.get(row).and_then(|r| r.drawings.get(index)).map(|d| d.start) else {
                return false;
            };
            if e.project.symbol_from_drawing(&mut clip, size, row, index).is_none() {
                return false;
            }
            let Some(slot) = open_clip(&mut e.project, scene, open) else { return false };
            *slot = clip;
            e.layer = row;
            if e.current_drawing().is_none() {
                e.frame = start;
            }
            e.drawing_layer = 0;
            e.clear_secondary_in_step()
        })
    }

    /// The row menu's Create Symbol on row `index` (and the rows selected beside it when it is the
    /// selected one): they move into a new symbol clip (named after the row when it is one alone)
    /// and a row holding it takes the top one's place, selected. One undo step.
    pub(crate) fn create_symbol_from_rows(&mut self, index: usize) -> bool {
        let tops = self.acting_tops(LayerList::Rows, index);
        if tops.is_empty() {
            return false;
        }
        self.step(Step::SymbolCreated, |e| {
            let size = e.canvas_size();
            let (scene, open, frame) = (e.scene, e.open_symbol(), e.frame);
            let Some(mut clip) = e.clip().cloned() else { return false };
            let name = match tops.as_slice() {
                [one] => clip.layers.get(*one).map(|r| r.name.clone()),
                _ => None,
            };
            let Some(at) = e.project.symbol_from_rows(&mut clip, size, &tops, name, frame) else { return false };
            let Some(slot) = open_clip(&mut e.project, scene, open) else { return false };
            *slot = clip;
            e.layer = at;
            e.drawing_layer = 0;
            e.clear_secondary_in_step();
            true
        })
    }

    /// The Symbol and Time cards of the selected drawing layer, when it is a symbol layer.
    pub fn symbol_card(&self) -> Option<SymbolCard> {
        let (l, u) = self.symbol_layer(self.selected_drawing_layer())?;
        let local = self.local_frame().unwrap_or(0);
        let time = l
            .keyframes
            .channel(TIME)
            .and_then(|c| c.float_at(local))
            .map_or(u.time, |v| tooncraft_engine::keyframes::whole(v).clamp(1.0, f64::from(u16::MAX)) as u32);
        let place = loop_place(u);
        Some(SymbolCard {
            clip_name: self.project.symbol(u.clip).map_or_else(|| "Unknown".to_owned(), |s| s.clip.name.clone()),
            loop_mode: place,
            loop_label: LOOP_MODES.get(place as usize).copied().unwrap_or_default().to_owned(),
            own_rate: u.own_rate,
            muted: u.muted,
            time: time.max(1),
            markers: self.project.symbol(u.clip).is_some_and(|s| !s.clip.markers.is_empty()),
            time_min: 1,
            time_max: MAX_TIME_SLIDER,
        })
    }

    /// The clips the Clip row offers the selected symbol layer (none that holds the clip open, nor
    /// that clip), by id and name, and the one it shows.
    pub fn symbol_clips(&self) -> Option<(Vec<(Id, String)>, Id)> {
        let (_, u) = self.symbol_layer(self.selected_drawing_layer())?;
        let open = self.open_symbol();
        let list = self
            .project
            .symbols
            .iter()
            .filter(|s| open.is_none_or(|o| s.clip.id != o && !self.project.symbols_in(&s.clip).contains(&o)))
            .map(|s| (s.clip.id, s.clip.name.clone()))
            .collect();
        Some((list, u.clip))
    }

    /// The Clip row's pick: the selected symbol layer shows clip `id` instead, its pivot kept at the
    /// same place in what the clip shows on its first frame. One undo step.
    pub fn replace_symbol_clip(&mut self, id: Id) -> bool {
        let Some((list, was)) = self.symbol_clips() else { return false };
        if was == id || !list.iter().any(|(c, _)| *c == id) {
            return false;
        }
        let bounds =
            |e: &Editor, c: Id| e.project.symbol_picture(c, 1).map(|r| r.painted_bounds()).filter(|b| !b.is_empty());
        let (old, new) = (bounds(self, was), bounds(self, id));
        self.edit_drawing_layer(Step::Symbol, self.selected_drawing_layer(), |l| {
            let Some(u) = l.symbol.as_mut() else { return false };
            u.clip = id;
            if let (Some(o), Some(n), Some(pv)) = (old, new, l.transform.pivot) {
                let rel = |v: f32, a: i32, b: i32| if b > a { (v - a as f32) / (b - a) as f32 } else { 0.5 };
                let (rx, ry) = (rel(pv.x, o.x0, o.x1), rel(pv.y, o.y0, o.y1));
                let at = |r: f32, a: i32, b: i32| a as f32 + r * (b - a) as f32;
                l.transform.pivot = Some(tooncraft_engine::geom::Vec2::new(at(rx, n.x0, n.x1), at(ry, n.y0, n.y1)));
            }
            true
        })
    }

    /// Changes the selected symbol layer's settings by `f`: one undo step (none when nothing
    /// changed).
    fn edit_symbol(&mut self, f: impl FnOnce(&mut SymbolUse) -> bool) -> bool {
        let i = self.selected_drawing_layer();
        if !self.is_symbol_layer(i) {
            return false;
        }
        self.edit_drawing_layer(Step::Symbol, i, |l| l.symbol.as_mut().is_some_and(f))
    }

    /// The Symbol card's Use own Frame Rate.
    pub fn set_symbol_own_rate(&mut self, on: bool) -> bool {
        self.edit_symbol(|u| std::mem::replace(&mut u.own_rate, on) != on)
    }

    /// The Symbol card's Muted.
    pub fn set_symbol_muted(&mut self, on: bool) -> bool {
        self.edit_symbol(|u| std::mem::replace(&mut u.muted, on) != on)
    }

    /// The Symbol card's Loop Mode: item `index` of [`LOOP_MODES`] (Don't Loop keeps the mode).
    pub fn set_symbol_loop(&mut self, index: usize) -> bool {
        let mode = match index {
            0 => None,
            1 => Some(LoopMode::Normal),
            2 => Some(LoopMode::Boomerang),
            _ => return false,
        };
        self.edit_symbol(|u| {
            let before = (u.looping, u.mode);
            match mode {
                None => u.looping = false,
                Some(m) => (u.looping, u.mode) = (true, m),
            }
            before != (u.looping, u.mode)
        })
    }

    /// The Time card's slider: the clip's frame shown at the drawing's first frame (from 1), or,
    /// where the layer has Time keys or keyframe mode adds them, a key at the current frame. One
    /// undo step while it is dragged.
    pub fn set_symbol_time(&mut self, time: u32) -> bool {
        let i = self.selected_drawing_layer();
        let Some(id) = self.symbol_layer(i).map(|(l, _)| l.id) else { return false };
        let time = time.max(1);
        let keying = self.opacity_keying();
        self.step_merging(Step::Symbol, ("symbol time", id), |e| {
            let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(i)) else { return false };
            keying.apply_key(l, TIME, time, |l| l.symbol.as_mut().map(|u| &mut u.time))
        })
    }
}

impl super::keys::OpacityKeying {
    /// Sets a whole-number property of `l` (`plain` its plain value) to `value`: a key on
    /// `channel`, or its plain value. Whether anything changed.
    pub(super) fn apply_key(
        &self,
        l: &mut DrawingLayer,
        channel: &str,
        value: u32,
        plain: impl Fn(&mut DrawingLayer) -> Option<&mut u32>,
    ) -> bool {
        let Some(was) = plain(l).map(|v| *v) else { return false };
        if l.keyframes.channel(channel).is_some() || self.adds() {
            let before = l.keyframes.clone();
            let base = self.first_key().then_some(KeyValue::Int(i64::from(was)));
            self.key_at(&mut l.keyframes, channel, KeyValue::Int(i64::from(value)), base);
            return l.keyframes != before;
        }
        plain(l).is_some_and(|v| std::mem::replace(v, value) != value)
    }
}

#[cfg(test)]
mod tests {
    use tooncraft_engine::geom::Vec2;
    use tooncraft_engine::project::Project;

    use crate::editor::{Editor, Viewport};
    use crate::{LayerAction, RowAction, Session};

    fn editor() -> Editor {
        let mut p = Project::new("t", 40, 20, 24);
        let d = &mut p.scenes[0].layers[0].drawings[0];
        d.length = 4;
        d.layers[0].pixels.paste(10, 5, 4, 4, &[255, 0, 0, 255].repeat(16));
        let mut e = Editor::new(p);
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        e
    }

    /// Whether the selected row's drawing at the frame shows red at canvas point `(x, y)` through
    /// its top layer.
    fn red_at(e: &mut Editor, x: f32, y: f32) -> bool {
        let _ = e.render_frame();
        let row = &e.clip().unwrap().layers[e.selected_layer()];
        let d = &row.drawings[row.drawing_at(e.frame()).unwrap()];
        let l = &d.layers[0];
        let p = l.matrix_at(0, 24, false).inverse().unwrap().apply(Vec2::new(x, y));
        l.pixels.pixel(p.x as u32, p.y as u32) == [255, 0, 0, 255]
    }

    #[test]
    fn create_symbol_on_a_drawing_looks_the_same_and_one_undo_takes_it_back() {
        let mut e = editor();
        let id = e.current_drawing_id().unwrap();
        assert!(e.create_symbol_from_drawing(0, id));
        assert_eq!(e.project.symbols.len(), 1);
        let layers = e.drawing_layers();
        assert_eq!(layers.len(), 1);
        let l = &layers[0];
        assert_eq!((l.name.as_str(), l.kind_label.as_str(), l.symbol), ("Layer 1", "Symbol Layer", true));
        assert_eq!(e.property_tabs(), ["Symbol Layer", "Animation Layer"]);
        assert!(red_at(&mut e, 11.0, 6.0));
        let card = e.symbol_card().unwrap();
        assert_eq!(
            (card.clip_name.as_str(), card.loop_label.as_str(), card.own_rate, card.muted, card.time),
            ("Symbol 1", "Normal", true, false, 1)
        );
        assert!(e.undo());
        assert!(e.project.symbols.is_empty());
        assert!(!e.drawing_layers()[0].symbol);
    }

    /// A step changing only the scene keeps the symbols' frames drawn (a big rig isn't drawn again
    /// after each stroke beside it); one changing a symbol's clip lets them go.
    /// Settings' effect quality reaches the effects inside symbols (the canvas's frames of them
    /// and the picture behind an open one), whose pictures kept are made again; the same quality
    /// set again keeps them.
    #[test]
    fn the_effect_quality_is_the_symbols_too_and_their_pictures_are_made_again() {
        use tooncraft_engine::effects::render::{DEFAULT_QUALITY, cap};
        let mut e = Editor::new(Project::new("q", 64, 64, 24));
        assert_eq!(e.symbol_pictures.effect_cap(), cap(DEFAULT_QUALITY));
        let before = e.kept.symbols;
        e.set_effect_quality(0);
        assert_eq!((e.symbol_pictures.effect_cap(), e.context_symbols.effect_cap()), (cap(0), cap(0)));
        assert_ne!(e.kept.symbols, before, "pictures made before aren't taken in");
        let kept = e.kept.symbols;
        e.set_effect_quality(0);
        assert_eq!(e.kept.symbols, kept);
        e.set_effect_quality(3);
        assert_eq!(e.symbol_pictures.effect_cap(), cap(3));
        assert_ne!(e.kept.symbols, kept);
    }

    #[test]
    fn a_step_in_the_scene_keeps_the_symbols_frames_and_one_in_a_symbol_lets_them_go() {
        for gpu in [true, false] {
            a_step_keeps_the_symbols_frames(gpu);
        }
    }

    /// The frames kept laid out for the GPU (`gpu`) or drawn on the processor.
    fn kept(e: &Editor, gpu: bool) -> usize {
        if gpu { e.symbol_pictures.laid_kept().0 } else { e.symbol_pictures.frames_kept().0 }
    }

    fn a_step_keeps_the_symbols_frames(gpu: bool) {
        let mut e = editor();
        e.set_gpu_symbols(gpu);
        assert!(e.create_symbol_from_drawing(0, e.current_drawing_id().unwrap()));
        let _ = e.render_frame();
        assert_eq!(kept(&e, gpu), 1);
        assert_eq!(kept(&e, !gpu), 0);
        assert!(e.add_drawing_layer());
        let _ = e.render_frame();
        assert_eq!(kept(&e, gpu), 1, "kept through a step in the scene");
        // painted inside the symbol: drawn again from what it now holds
        let at = e.current_drawing().unwrap().layers.iter().position(|l| l.symbol.is_some()).unwrap();
        assert!(e.edit_clip(at));
        let v = e.view().to_screen();
        assert!(e.stroke_begin(v.apply(Vec2::new(30.0, 15.0)), 1.0));
        e.stroke_to(v.apply(Vec2::new(34.0, 15.0)), 1.0);
        e.stroke_end();
        assert_eq!(kept(&e, gpu), 0, "let go when the symbol changed");
    }

    #[test]
    fn a_symbol_is_entered_on_its_own_canvas_and_left_where_the_editor_was() {
        let mut e = editor();
        e.go_to_frame(3);
        assert!(e.create_symbol_from_drawing(0, e.current_drawing_id().unwrap()));
        assert_eq!(e.symbol_path(), None);
        assert!(e.edit_clip(0));
        let path = e.symbol_path().unwrap();
        assert_eq!((path.parent.as_str(), path.current.as_str()), ("Scene 1", "Symbol 1"));
        // the clip's frame shown at frame 3: its third
        assert_eq!(e.frame(), 3);
        assert_eq!(e.timeline().scene_name, "Symbol 1");
        assert_eq!(e.canvas_size(), (40, 20));
        // drawn behind: the scene without the symbol
        let _ = e.render_frame();
        assert!(e.symbol_context_picture().is_some());
        // painting inside changes the symbol, and so the scene's picture of it
        let v = e.view().to_screen();
        assert!(e.stroke_begin(v.apply(Vec2::new(30.0, 15.0)), 1.0));
        e.stroke_to(v.apply(Vec2::new(34.0, 15.0)), 1.0);
        e.stroke_end();
        assert!(e.leave_symbol());
        assert_eq!(e.symbol_path(), None);
        assert_eq!((e.frame(), e.selected_layer()), (3, 0));
        let _ = e.render_frame();
        let l = &e.current_drawing().unwrap().layers[0];
        assert!(l.pixels.painted_bounds().x1 > 30, "{:?}", l.pixels.painted_bounds());
        // undoing the stroke opens the symbol alone again
        assert!(e.undo());
        assert_eq!(e.open_symbol(), Some(e.project.symbols[0].clip.id));
        assert_eq!(e.symbol_path().unwrap().parent, "Scene 1");
        assert!(e.leave_symbol());
        assert_eq!(e.open_symbol(), None);
    }

    #[test]
    fn a_symbol_clip_keeps_its_own_loop_onion_skin_timeline_mode_and_frame_width() {
        let mut e = editor();
        e.set_onion_skin(true);
        e.set_looping(true);
        e.set_frame_width(30.0);
        assert!(e.create_symbol_from_drawing(0, e.current_drawing_id().unwrap()));
        let clip = e.project.symbols[0].clip.id;
        // entered: a clip never opened starts as a new scene, none of the scene's; the timeline
        // folds as the clip opens
        e.set_timeline_expanded(true);
        assert!(e.edit_clip(0));
        let tl = e.timeline();
        assert!(!tl.onion_skin && !tl.looping && !tl.keyframe_mode && !tl.expanded);
        assert_eq!(tl.frame_width, 80.0);
        e.set_timeline_expanded(true);
        e.set_keyframe_mode(true);
        e.set_frame_width(120.0);
        // left: the scene's own back, the timeline folded again
        assert!(e.leave_symbol());
        let tl = e.timeline();
        assert!(tl.onion_skin && tl.looping && !tl.keyframe_mode && !tl.expanded);
        assert_eq!(tl.frame_width, 30.0);
        // entered again: the clip's own as it was left
        assert!(e.edit_clip(0));
        let tl = e.timeline();
        assert!(!tl.onion_skin && !tl.looping && tl.keyframe_mode);
        assert_eq!(tl.frame_width, 120.0);
        // the project file keeps both while the symbol is open: the scene's as the open scene's
        let st = e.edit_state();
        assert!(st.onion_enabled && st.looping.enabled && !st.keyframe_mode);
        assert_eq!(st.scene_views[0].frame_width, 30.0);
        assert_eq!(st.symbol_views.len(), 1);
        assert_eq!(st.symbol_views[0].0, clip);
        assert!(st.symbol_views[0].1.keyframe_mode && !st.symbol_views[0].1.looping.enabled);
        assert_eq!(st.symbol_views[0].1.frame_width, 120.0);
        // opening the scene from the scenes' list leaves the symbol with its own kept
        e.set_frame_width(140.0);
        e.select_scene(0);
        assert_eq!((e.open_symbol(), e.frame_width(), e.timeline().looping), (None, 30.0, true));
        assert_eq!(e.edit_state().symbol_views[0].1.frame_width, 140.0);
        // opened again from the kept state: the clip's own when it is entered
        let mut f = editor();
        f.open(e.project.clone(), &e.edit_state());
        assert_eq!((f.frame_width(), f.timeline().onion_skin), (30.0, true));
        assert!(f.edit_clip(0));
        assert_eq!((f.frame_width(), f.timeline().keyframe_mode), (140.0, true));
        // undoing a step taken in the scene from inside the symbol opens the scene with its own
        let mut g = editor();
        g.set_looping(true);
        assert!(g.create_symbol_from_drawing(0, g.current_drawing_id().unwrap()));
        assert!(g.edit_clip(0));
        assert!(!g.timeline().looping);
        assert!(g.undo());
        assert_eq!((g.open_symbol(), g.timeline().looping), (None, true));
    }

    #[test]
    fn the_symbol_card_sets_its_settings_in_undo_steps() {
        let mut e = editor();
        assert!(e.create_symbol_from_drawing(0, e.current_drawing_id().unwrap()));
        assert!(e.set_symbol_loop(2));
        assert!(e.set_symbol_own_rate(false));
        assert!(e.set_symbol_muted(true));
        assert!(e.set_symbol_time(3));
        let card = e.symbol_card().unwrap();
        assert_eq!((card.loop_mode, card.own_rate, card.muted, card.time), (2, false, true, 3));
        assert!(e.set_symbol_loop(0));
        let u = e.current_drawing().unwrap().layers[0].symbol.clone().unwrap();
        assert!(!u.looping && u.mode == tooncraft_engine::playback::LoopMode::Boomerang);
        assert!(!e.set_symbol_loop(0));
        assert!(e.undo());
        assert_eq!(e.symbol_card().unwrap().loop_mode, 2);
        // in keyframe mode the Time slider keys the frame
        e.set_keyframe_mode(true);
        e.go_to_frame(2);
        assert!(e.set_symbol_time(5));
        let l = &e.current_drawing().unwrap().layers[0];
        let keys = l.keyframes.channel(tooncraft_engine::symbol::TIME).unwrap();
        assert_eq!(keys.keys.iter().map(|k| k.frame).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(e.symbol_card().unwrap().time, 5);
    }

    #[test]
    fn the_clip_row_offers_the_other_symbols_but_none_holding_the_clip_open() {
        let mut e = editor();
        assert!(e.create_symbol_from_drawing(0, e.current_drawing_id().unwrap()));
        // the row holding it wrapped in a second symbol, which holds the first
        assert!(e.create_symbol_from_rows(0));
        let (first, second) = (e.project.symbols[0].clip.id, e.project.symbols[1].clip.id);
        let (list, now) = e.symbol_clips().unwrap();
        assert_eq!(now, second);
        assert_eq!(list.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [first, second]);
        assert!(e.replace_symbol_clip(first));
        assert_eq!(e.current_drawing().unwrap().layers[0].symbol.as_ref().unwrap().clip, first);
        assert!(e.undo());
        // inside the second, its symbol layer of the first can't show the second
        assert!(e.edit_clip(0));
        let (list, _) = e.symbol_clips().unwrap();
        assert_eq!(list.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [first]);
        assert!(!e.replace_symbol_clip(second));
    }

    #[test]
    fn a_symbol_layer_copied_into_another_project_brings_its_clip_each_time_it_is_pasted() {
        let mut e = editor();
        assert!(e.create_symbol_from_drawing(0, e.current_drawing_id().unwrap()));
        let _ = e.render_frame();
        let original = (*e.project.symbols[0].clip).clone();
        // in the same project, paste shows the same clip
        assert!(e.copy_layers(0));
        assert!(e.paste_layers());
        assert_eq!(e.current_drawing().unwrap().layers[0].symbol.as_ref().map(|u| u.clip), Some(original.id));
        assert_eq!(e.project.symbols.len(), 1);
        assert!(e.copy_layers(0));
        let edit = tooncraft_engine::projfile::EditState::default();
        e.open(Project::new("other", 40, 20, 24), &edit);
        let shown = |e: &Editor| e.current_drawing().unwrap().layers[0].symbol.as_ref().map(|u| u.clip);
        // pasted: a new clip of its own, named and drawn as the original, shown by the layer
        assert!(e.paste_layers());
        assert_eq!(e.project.symbols.len(), 1);
        let first = e.project.symbols[0].clip.id;
        assert_eq!(shown(&e), Some(first));
        assert_eq!(e.project.symbols[0].clip.name, original.name);
        assert_eq!(e.project.symbols[0].clip.layers.len(), original.layers.len());
        let painted = |c: &tooncraft_engine::project::Clip| {
            c.layers.iter().flat_map(|r| &r.drawings).flat_map(|d| &d.layers).any(|l| !l.is_clear())
        };
        assert!(painted(&e.project.symbols[0].clip) && painted(&original));
        // pasted again: another clip; one undo step each takes the clip away with the layer
        assert!(e.paste_layers());
        assert_eq!(e.project.symbols.len(), 2);
        assert_ne!(shown(&e), Some(first));
        assert!(e.undo());
        assert_eq!(e.project.symbols.len(), 1);
        // the same project opened again: what was put by stays and comes in once more
        e.open(e.project.clone(), &edit);
        assert!(e.paste_layers());
        assert_eq!(e.project.symbols.len(), 2);
        // copied here: it pastes as it is, nothing more coming in
        assert!(e.copy_layers(0));
        assert!(e.paste_layers());
        assert_eq!(e.project.symbols.len(), 2);
    }

    /// Inner, Outer holding it and Other beside them; the scene's drawing showing Outer
    /// (`outer_twice`: on two layers) and Other, their frames laid out for the GPU and kept.
    fn three_symbols(outer_twice: bool) -> (Editor, [tooncraft_engine::project::Id; 3]) {
        let mut p = Project::new("t", 40, 20, 24);
        let painted = |p: &mut Project, name: &str| {
            let mut row = p.new_animation_layer(name);
            let mut d = p.new_drawing(1, 4);
            d.layers[0].pixels.paste(2, 2, 6, 6, &[0, 0, 255, 255].repeat(36));
            row.drawings = vec![d];
            row
        };
        let row = painted(&mut p, "In");
        let inner = p.new_symbol("Inner", (30, 20), 24, vec![row]);
        let mut row = p.new_animation_layer("Out");
        let mut d = p.new_drawing(1, 4);
        d.layers = vec![p.new_symbol_layer("Inner", inner, Vec2::new(15.0, 10.0))];
        row.drawings = vec![d];
        let outer = p.new_symbol("Outer", (30, 20), 24, vec![row]);
        let row = painted(&mut p, "Ot");
        let other = p.new_symbol("Other", (30, 20), 24, vec![row]);
        let mut layers = vec![
            p.new_symbol_layer("Outer", outer, Vec2::new(15.0, 10.0)),
            p.new_symbol_layer("Other", other, Vec2::new(25.0, 10.0)),
        ];
        if outer_twice {
            layers.push(p.new_symbol_layer("Outer again", outer, Vec2::new(5.0, 10.0)));
        }
        let d = &mut p.scenes[0].layers[0].drawings[0];
        d.length = 4;
        d.layers = layers;
        let mut e = Editor::new(p);
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        let _ = e.render_frame();
        (e, [inner, outer, other])
    }

    /// Clip `id` painted a little more: one step.
    fn paint(e: &mut Editor, id: tooncraft_engine::project::Id) -> bool {
        e.step(crate::editor::Step::Stroke, |e| {
            let Some(s) = e.project.symbol_mut(id) else { return false };
            s.clip.layers[0].drawings[0].layers[0].pixels.paste(20, 10, 2, 2, &[255, 0, 0, 255].repeat(4));
            true
        })
    }

    /// An edit in a symbol clip lets go of the frames of that clip and of the clips holding it
    /// alone (every other clip's stay kept, nothing of them drawn again); a step in the scene, and
    /// entering a symbol and leaving it, keep every frame.
    #[test]
    fn an_edit_in_a_symbol_lets_go_of_its_frames_and_its_holders_alone() {
        use std::collections::HashSet;
        let (mut e, [inner, outer, other]) = three_symbols(false);
        let all: HashSet<_> = [inner, outer, other].into();
        assert_eq!(e.symbol_pictures.kept_clips(), all);
        assert!(paint(&mut e, other));
        assert_eq!(e.symbol_pictures.kept_clips(), [inner, outer].into(), "Other alone let go");
        let _ = e.render_frame();
        assert_eq!(e.symbol_pictures.kept_clips(), all);
        assert!(paint(&mut e, inner));
        assert_eq!(e.symbol_pictures.kept_clips(), [other].into(), "Inner and Outer, holding it, let go");
        let _ = e.render_frame();
        assert_eq!(e.symbol_pictures.kept_clips(), all);
        // shown as it now is: Outer's picture holds Inner's new red
        let l = &e.current_drawing().unwrap().layers[0];
        let px = l.pixels.read_rect(l.pixels.bounds());
        assert!(px.as_chunks::<4>().0.contains(&[255, 0, 0, 255]), "Inner's red in Outer");
        // entering Outer and leaving it keeps every frame
        assert!(e.edit_clip(0));
        let _ = e.render_frame();
        assert_eq!(e.symbol_pictures.kept_clips(), all);
        assert!(e.leave_symbol());
        assert_eq!(e.symbol_pictures.kept_clips(), all);
        let _ = e.render_frame();
        assert_eq!(e.symbol_pictures.kept_clips(), all);
        // a step in the scene alone keeps every frame
        assert!(e.add_drawing_layer());
        assert_eq!(e.symbol_pictures.kept_clips(), all);
    }

    /// The picture behind an open symbol stays through an edit inside it that it doesn't show (the
    /// symbol entered through its only layer there), and is made again after one it shows (the
    /// scene showing the symbol on another layer too), shown as it was until then; made again,
    /// the frames of the symbols in it that didn't change are taken from those kept, not drawn
    /// again.
    #[test]
    fn the_picture_behind_an_open_symbol_stays_through_an_edit_it_doesnt_show() {
        for twice in [false, true] {
            let (mut e, [inner, outer, other]) = three_symbols(twice);
            assert!(e.edit_clip(0));
            let _ = e.render_frame();
            assert!(!e.context_wanted() && e.symbol_context_picture().is_some());
            let kept = e.context_symbols.kept_clips();
            assert!(kept.contains(&other) && kept.contains(&inner) == twice, "{kept:?}");
            assert!(paint(&mut e, outer));
            assert_eq!(e.context_wanted(), twice, "kept unless it shows the symbol");
            assert!(e.symbol_context_picture().is_some(), "shown as it was meanwhile");
            let _ = e.render_frame();
            assert!(!e.context_wanted() && e.symbol_context_picture().is_some());
            assert!(e.context_symbols.kept_clips().contains(&other));
            assert!(paint(&mut e, other));
            assert!(e.context_wanted(), "made again: it shows Other");
            assert!(e.symbol_context_picture().is_some(), "shown as it was meanwhile");
            // left, it no longer shows (nor is wanted)
            assert!(e.leave_symbol());
            assert!(!e.context_wanted() && e.symbol_context_picture().is_none());
        }
    }

    #[test]
    fn the_menus_create_symbols_and_offer_edit_clip_on_a_symbol_layer() {
        let s = Session::with_canvas(20, 10, 24);
        assert!(s.row_menu(0).iter().flatten().any(|a| *a == RowAction::CreateSymbol));
        assert!(s.row_action(0, RowAction::CreateSymbol));
        let names: Vec<String> = s.timeline().rows.iter().map(|r| r.name.clone()).collect();
        assert_eq!(names, ["Layer 1"]);
        let menu = s.layer_menu(0);
        assert_eq!(
            menu[0],
            [LayerAction::Rename, LayerAction::Lock, LayerAction::Copy, LayerAction::Duplicate, LayerAction::EditClip]
        );
        let flat: Vec<LayerAction> = menu.iter().flatten().copied().collect();
        assert!(!flat.contains(&LayerAction::Clear) && !flat.contains(&LayerAction::LockTransparency));
        assert!(flat.contains(&LayerAction::Delete) && flat.contains(&LayerAction::Rasterize));
        assert!(s.layer_action(0, LayerAction::EditClip));
        assert_eq!(s.symbol_path().map(|p| p.current), Some("Layer 1".to_owned()));
        assert!(s.leave_symbol());
        assert!(s.symbol_path().is_none());
    }
}
