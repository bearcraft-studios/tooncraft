//! A frame's heavy pictures, made away from the session.
//!
//! Drawing a frame can take long on the processor: layers' effects (a blur over a whole picture),
//! symbol layers' frames (each a frame of a clip drawn whole), keyed path and text layers drawn for
//! the frame, the picture of the clips a symbol was entered from, the Liquify preview (a layer
//! resampled through its map) and bent lifted pixels. Made while the session is held, every touch
//! and question waits for them. So a frame is drawn in three steps: [`Editor::frame_work`] (the
//! session held, quick) takes what they are made from, copies sharing the pictures' tiles;
//! [`FrameWork::run`] makes them with the session let go; [`Editor::frame_after`] (held again,
//! quick) takes them in and gives the frame, making nothing itself. (While the session draws the
//! canvas, the picture of the clips a symbol was entered from is made on a thread of its own, see
//! `context_ahead`: no frame waits for it.)
//!
//! The pictures of a frame played, and those a press called off, an undo or a redo brought back
//! (see `Editor::brought_back`), are drawn whole, never a stand-in: one of them the frame shows
//! still packed is unpacked by the work too, on every worker, so that the session isn't held while
//! it is. (A played frame's were unpacked, or drawn from their shapes, one after another as it was
//! gathered, the session held: 100 ms a frame for ten rows of vector lines on the PC.)
//!
//! What changed meanwhile is drawn by the next frame: the frame is drawn for the session as it was
//! when its work was taken, a picture made from what changed since shows for that one frame, one
//! no longer wanted is dropped, a picture the work didn't make shows as it was (and the frame is
//! owed again), and pictures made for a project, symbols or effects let go of meanwhile (a project
//! opened, a symbol changed, memory trimmed) aren't taken in.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tooncraft_engine::effects::EffectCache;
use tooncraft_engine::project::{Clip, Id, Project};
use tooncraft_engine::raster::{Packed, Raster};
use tooncraft_engine::symbol::SymbolPictures;

use super::liquify::LiquifyWork;
use super::selection::LiftWork;
use super::symbols::{Entered, context_picture, place_of};
use super::{Editor, Frame, open_clip_of};

static NEXT: AtomicU64 = AtomicU64::new(1);

/// A number never handed out before (across editors).
pub(crate) fn fresh() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// What the editor's kept pictures belong to: each a [`fresh`] number, new when they are let go of
/// (the project opened, the symbols' pictures forgotten, the effects' cache emptied), or, for the
/// picture behind an open symbol, when what it is drawn from changes (an edit it shows, another
/// clip open): one made from what it was drawn from before isn't taken in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Kept {
    pub project: u64,
    pub symbols: u64,
    pub effects: u64,
    pub context: u64,
}

impl Default for Kept {
    fn default() -> Kept {
        Kept { project: fresh(), symbols: fresh(), effects: fresh(), context: fresh() }
    }
}

/// The open scene, symbol clip and frame a frame is drawn at.
pub(crate) type Place = (usize, Option<Id>, u32);

/// The pictures of a frame to make away from the session (see the module).
#[derive(Debug, Default)]
pub(crate) struct FrameWork {
    kept: Kept,
    revision: u64,
    /// The editor's shown revision then (see `Editor::shown_revision`).
    shown: u64,
    /// The last frame's pictures were current for the same: nothing to make again.
    reused: bool,
    /// The open scene, symbol clip and frame it was taken at.
    place: Place,
    pictures: Option<Pictures>,
    liquify: Option<LiquifyWork>,
    lift: Option<LiftWork>,
    /// The pictures of a frame played, or brought back, that the frame shows still packed, to
    /// unpack.
    unpack: Vec<Arc<Packed>>,
}

/// What the frame's symbols, effects and symbol context are made from: a copy of the project's
/// part the frame shows (its open scene as the only one; its symbol clips shared with the
/// project's), and the pictures kept so far. The copy is let go of once they are made, with the
/// session let go.
#[derive(Debug)]
struct Pictures {
    project: Option<Project>,
    open: Option<Id>,
    frame: u32,
    canvas: (u32, u32),
    symbols: Option<SymbolPictures>,
    effects: Option<(EffectCache, u32)>,
    context: Option<Vec<Entered>>,
    made_context: Option<Raster>,
    /// The symbols' frames kept from drawing the context, taken from and kept in as it is drawn.
    context_symbols: Option<SymbolPictures>,
}

impl FrameWork {
    /// The session's revision the work was taken at: the frame drawn from it shows that one.
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether anything of the frame is made away from the session: it shows the session as it was
    /// when the work was taken, not what came meanwhile.
    pub(crate) fn makes_any(&self) -> bool {
        self.pictures.is_some() || self.liquify.is_some() || self.lift.is_some()
    }

    /// Whether it makes pictures (else the last frame's are all there for it).
    #[cfg(test)]
    pub(crate) fn makes_pictures(&self) -> bool {
        self.pictures.is_some()
    }

    /// Makes the pictures: the slow part, with the session let go.
    pub(crate) fn run(&mut self) {
        // (first: the effects and symbols read some of them)
        if !self.unpack.is_empty() {
            tooncraft_engine::unpack::unpack_now(std::mem::take(&mut self.unpack));
        }
        if let Some(p) = self.pictures.as_mut() {
            let Pictures { project, open, frame, canvas, symbols, effects, context, made_context, context_symbols } = p;
            if let Some(project) = project.as_mut() {
                if let Some(pictures) = symbols.as_mut() {
                    project.make_symbols(0, *open, *frame, pictures);
                }
                if let Some((cache, cap)) = effects.as_mut()
                    && let Some(clip) = open_clip_of(project, 0, *open)
                {
                    cache.update(clip, *frame, *cap, &project.file);
                }
                if let (Some(entered), Some(kept)) = (context.as_ref(), context_symbols.as_mut()) {
                    *made_context = context_picture(project, entered, 0, *canvas, kept);
                }
            }
            // (let go of here, not while the session is held)
            *project = None;
        }
        if let Some(w) = self.liquify.as_mut() {
            w.run();
        }
        if let Some(w) = self.lift.as_mut() {
            w.run();
        }
    }
}

/// Whether `clip` has layers whose pictures are made for each frame: symbol layers, keyed path and
/// text layers, video rows.
fn shows_per_frame(clip: &Clip) -> bool {
    clip.layers.iter().any(|r| {
        r.video.is_some()
            || r.drawings.iter().flat_map(|d| &d.layers).any(|l| l.symbol.is_some() || l.keyed_drawn_at().is_some())
    })
}

/// Whether anything in `clip` has effects (bones among them).
fn has_effects(clip: &Clip) -> bool {
    clip.layers
        .iter()
        .any(|r| !r.effects.is_empty() || r.drawings.iter().flat_map(|d| &d.layers).any(|l| !l.effects.is_empty()))
}

impl Editor {
    /// The first step of a frame (see the module): what changes the project once a frame (a shape
    /// following the pen, the Liquify session following the layer) done here, and what the heavy
    /// pictures are made from taken. Quick, for while the session is held.
    pub(crate) fn frame_work(&mut self) -> FrameWork {
        self.shape_flush();
        self.liquify_settle();
        // symbols' frames drawn ahead since, in the copy the frame's pictures are made with
        self.take_ahead();
        // the picture behind an open symbol: taken in once its thread made it, asked of it when
        // wanted (made here only without the thread)
        self.take_context_made();
        let context_away = self.ask_context();
        let place = (self.scene, self.open_symbol(), self.frame);
        if self.hold_bends() {
            self.pictures_current = None;
        }
        // the last frame's pictures all there for the same (the view moved since, or nothing):
        // nothing to make, nor to copy the project for
        let reused = self.pictures_current == Some((self.kept, self.shown_revision, place));
        let mut work = FrameWork {
            kept: self.kept,
            revision: self.revision,
            shown: self.shown_revision,
            reused,
            place,
            ..FrameWork::default()
        };
        let fx = self.effects_shown();
        let (symbols, effects) = self.clip().map_or((false, false), |c| (shows_per_frame(c), fx && has_effects(c)));
        let context = self.context_wanted() && !context_away;
        if (symbols || effects || context) && !reused {
            work.pictures = Some(Pictures {
                project: Some(self.project.frame_copy(self.scene)),
                open: self.open_symbol(),
                frame: self.frame,
                canvas: self.canvas_size(),
                symbols: symbols.then(|| {
                    let mut pictures = self.symbol_pictures.clone();
                    // (the thread drew them and the frame still owes them: drawn here)
                    if self.ahead_inline.take() == Some(((place.0, place.1), place.2)) {
                        pictures.set_drawn_ahead(false);
                    }
                    pictures
                }),
                effects: effects
                    .then(|| (self.effects.clone(), tooncraft_engine::effects::render::cap(self.effect_quality))),
                context: context.then(|| self.entered_clips().to_vec()),
                made_context: None,
                context_symbols: context.then(|| self.context_symbols()),
            });
        }
        work.liquify = self.liquify_work();
        work.lift = self.lift_work();
        work.unpack = if self.playing() && !reused { self.pictures_shown() } else { self.brought_back_packed() };
        work
    }

    /// The last step of a frame (see the module): what `work` made taken in, and the frame it was
    /// made for (the clip's frame then: playing on or scrubbed meanwhile, the frame drawn is the
    /// one its pictures were made for, the next comes after) with nothing heavy made here. Whether
    /// it is up to date (else another is owed: something it shows wasn't made, or the clip has
    /// moved on).
    pub(crate) fn frame_after(&mut self, work: FrameWork) -> (Frame<'_>, bool) {
        let FrameWork { kept, revision: _, shown, reused, place, pictures, liquify, lift, unpack: _ } = work;
        let ours = kept.project == self.kept.project;
        let (scene, open, now) = (self.scene, self.open_symbol(), self.frame);
        let frame = if ours && (place.0, place.1) == (scene, open) { place.2 } else { now };
        let mut current = true;
        // (reused: the effects' pictures are those the last frame took)
        let mut took_effects = reused && kept.effects == self.kept.effects;
        if let Some(p) = pictures.filter(|_| ours) {
            if let Some(made) = p.symbols.filter(|_| kept.symbols == self.kept.symbols) {
                // keyed paths and text drawn for the copy fit the project only while nothing it
                // shows changed
                self.let_go = Some(self.symbol_pictures.take_made(made, shown == self.shown_revision));
            }
            if let Some((cache, _)) = p.effects.filter(|_| kept.effects == self.kept.effects) {
                self.effects = cache;
                took_effects = true;
            }
            // (made from what it is drawn from still, whatever else changed meanwhile: an edit
            // inside the symbol that it doesn't show; the frames of the symbols in it while those
            // it started from are still kept)
            if let Some(entered) = p.context.as_deref() {
                let same = kept.context == self.kept.context;
                self.take_context(p.made_context, kept.context, place_of(entered, p.canvas));
                if let Some(drawn) = p.context_symbols.filter(|_| same && kept.symbols == self.kept.symbols) {
                    self.take_context_symbols(drawn);
                }
            }
        }
        // symbols' frames drawn ahead since the work was taken, and the picture behind an open
        // symbol made on its thread
        self.take_ahead();
        self.take_context_made();
        if let Some(w) = liquify.filter(|_| ours) {
            current &= self.liquify_take(w);
        }
        if let Some(w) = lift.filter(|_| ours) {
            current &= self.lift_take(w);
        }
        // (a picture behind an open symbol being made on its thread: shown as it comes)
        let coming = self.context_coming();
        current &= frame == now && !self.liquify_stale() && !self.lift_stale() && (!self.context_wanted() || coming);
        current &= self.project.show_kept_symbols(scene, open, frame, &mut self.symbol_pictures);
        // symbol layers left showing what they showed: drawn on the thread drawing ahead (and the
        // frames coming next while playing or resting), the frame drawn again as they come
        let owed = self.want_ahead(frame);
        current &= self.ahead_inline.is_none();
        // effects as made; hidden, their pictures put aside for when they show again (what nothing
        // has effects in needs none)
        let fx = self.effects_shown();
        match self.clip().map(has_effects) {
            Some(true) if fx => current &= took_effects,
            Some(true) => self.effects.set_aside(),
            _ => self.clear_effects(),
        }
        // the next frame for the same needs nothing made
        let same = ours && shown == self.shown_revision && place == (scene, open, now);
        self.pictures_current =
            (current && same && !owed && !coming).then_some((self.kept, self.shown_revision, place));
        let this = &*self;
        (this.frame_layers_at(frame), current)
    }

    /// Lets go of the effects' pictures (made again when next drawn).
    pub(crate) fn clear_effects(&mut self) {
        self.effects = EffectCache::with_budget(self.effects_budget);
        self.kept.effects = fresh();
    }
}
