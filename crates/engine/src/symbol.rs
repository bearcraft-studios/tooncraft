//! Symbols: clips of their own, shown inside drawings by symbol layers.
//!
//! A symbol clip is a clip like a scene (rows, drawings, a paper, a rate) with its own canvas size,
//! kept in the project's list of symbols, never among its scenes. A symbol layer is a layer of a
//! drawing that shows one frame of a symbol clip: counted from its drawing's first frame, starting
//! at its Time (the clip's frame shown there, from 1), at the clip's own rate or one clip frame a
//! frame, round and round or back and forth while it loops, or as its Time keys say. Its picture
//! is that frame drawn over nothing (the clip's paper left out) in the clip's own pixels from its
//! top left, cut to its own canvas's size; its transform places it like any layer's. A clip with a
//! camera is drawn through the camera instead: what the camera frames there, at the camera's
//! resolution, from the top left, and the layer's box is the camera's rectangle.
//!
//! A symbol layer's picture is made for the frame being drawn (see [`show_symbols`]); a clip that
//! is already being drawn further out (a symbol inside itself) shows nothing. For the screen
//! ([`SymbolPictures::gpu`]) its clip's frame is laid out for the GPU instead (see `nested`): the
//! GPU composites it, and the picture is drawn on the processor only when something reads it (its
//! effects, a fill reading the canvas, the transform's box); thumbnails and the pipette look points
//! up in the layout.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::colour::Rgba;
use crate::easing::EaseKind;
use crate::effects::{Effect, EffectCache, EffectKind};
use crate::export::render;
use crate::geom::{Affine, IRect, Vec2};
use crate::group_loop::RowTime;
use crate::keyframes::{KeyValue, Keyframes};
use crate::nested::Nested;
use crate::playback::LoopMode;
use crate::project::{AnimationLayer, Clip, Drawing, DrawingLayer, Id, Project, take_in};
use crate::projfile::FileIds;
use crate::raster::Raster;
use crate::transform::Transform;

/// The Time channel of a symbol layer's keys (whole frames of its clip).
pub const TIME: &str = "ti";

/// The most a symbol's Time can be set to by its slider.
pub const MAX_TIME_SLIDER: u32 = 100;

/// A symbol clip and its canvas.
#[derive(Clone, Debug, PartialEq)]
pub struct Symbol {
    pub clip: SharedClip,
    pub width: u32,
    pub height: u32,
}

/// A symbol clip shared by the copies of its project (the undo steps', a frame's, an open drag's)
/// until one of them changes it: only that clip is copied then. A project with hundreds of clips
/// in its Library changes one clip without copying every other.
#[derive(Clone, Debug)]
pub struct SharedClip(Arc<Clip>);

impl SharedClip {
    /// The clip, its own (copied when still shared).
    pub fn into_clip(self) -> Clip {
        Arc::unwrap_or_clone(self.0)
    }

    /// Whether `other` is the same clip, shared (neither changed since one was copied).
    pub fn shares(&self, other: &SharedClip) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl From<Clip> for SharedClip {
    fn from(clip: Clip) -> SharedClip {
        SharedClip(Arc::new(clip))
    }
}

impl std::ops::Deref for SharedClip {
    type Target = Clip;

    fn deref(&self) -> &Clip {
        &self.0
    }
}

impl std::ops::DerefMut for SharedClip {
    fn deref_mut(&mut self) -> &mut Clip {
        Arc::make_mut(&mut self.0)
    }
}

impl PartialEq for SharedClip {
    fn eq(&self, other: &SharedClip) -> bool {
        self.shares(other) || *self.0 == *other.0
    }
}

/// What a symbol layer shows: which clip, and how its frames run.
#[derive(Clone, Debug)]
pub struct SymbolUse {
    pub clip: Id,
    /// The clip's frame shown at the drawing's first frame (from 1).
    pub time: u32,
    /// Its clip runs at its own rate (else one clip frame each frame).
    pub own_rate: bool,
    /// The sound inside it is silent.
    pub muted: bool,
    /// It starts over past its clip's end, round and round or back and forth (`mode`, kept while
    /// it doesn't loop).
    pub looping: bool,
    pub mode: LoopMode,
    /// The loop's start and end as a file keeps them (never used).
    pub loop_bounds: (Option<i64>, Option<i64>),
    /// The size of the camera its clip is drawn through, when the clip has one (set with its
    /// picture; not kept in files): its box is then the camera's rectangle.
    pub framed: Option<(u32, u32)>,
    /// The box round its clip's layers' boxes there (see [`held_box`]), which a perspective or a
    /// warp works over: set with its picture where one is on it, on a group round it or on its row
    /// (none where only its frame drawn tells; not kept in files).
    pub holds: Option<IRect>,
    /// Its clip's paper when it fills everything round the symbol (shown, included in symbols,
    /// infinite, no camera): a small picture of its colour laid by [`FILL_EVERYWHERE`] under the
    /// symbol's own (set with its picture; not kept in files).
    pub fills: Option<Raster>,
    /// Its frame laid out for the screen's GPU, which shows it in place of its picture (the
    /// picture is then drawn only when something reads it: see [`SymbolPictures::gpu`]); set with
    /// its picture, not kept in files.
    pub nested: Option<Arc<Nested>>,
}

/// The map that lays a symbol's [`SymbolUse::fills`] picture over all of the plane: its middle
/// (pixels 1 to 3) a hundred thousand pixels each way from the canvas's corner.
pub const FILL_EVERYWHERE: Affine = Affine { a: 1.0e5, b: 0.0, c: 0.0, d: 1.0e5, e: -2.0e5, f: -2.0e5 };

/// The picture [`FILL_EVERYWHERE`] lays: 4 × 4 pixels of `colour`, opaque.
pub fn fill_picture(colour: Rgba) -> Raster {
    let px = colour.with_alpha(1.0).premultiplied_bytes();
    let mut r = Raster::new(4, 4);
    r.paste(0, 0, 4, 4, &px.repeat(16));
    r
}

/// `pixels` laid over `paper`'s colour (a [`fill_picture`]) filling the box round what it shows
/// (its content's bounds): what a symbol layer's own effects run over while its clip's paper fills
/// everything round it (the effects then work on the paper too, there alone: outside that box
/// the symbol's effects show no paper).
pub fn over_paper(pixels: &Raster, paper: &Raster) -> Raster {
    use crate::raster::TILE;
    let colour = paper.pixel(1, 1);
    let mut out = Raster::new(pixels.width(), pixels.height());
    let b = pixels.painted_bounds();
    if b.is_empty() {
        return out;
    }
    let tile = std::sync::Arc::new(crate::raster::Tile {
        px: colour.repeat(crate::raster::TILE_BYTES / 4).into_boxed_slice(),
        version: crate::raster::next_version(),
    });
    let t = TILE as i32;
    let (cols, rows) = out.grid();
    for ty in 0..rows {
        for tx in 0..cols {
            let (x0, y0) = (tx as i32 * t, ty as i32 * t);
            let cell = crate::geom::IRect::new(x0, y0, x0 + t, y0 + t);
            let part = cell.intersect(b);
            if part.is_empty() {
                continue;
            }
            if part == cell {
                // a whole tile of paper: shared
                out.set_tile(tx, ty, Some(tile.clone()));
            } else {
                let (w, h) = (part.width(), part.height());
                out.paste(part.x0, part.y0, w, h, &colour.repeat((w * h) as usize));
            }
        }
    }
    out.composite_over(pixels, 1.0);
    out
}

/// Whether symbol clip `clip`'s paper shows where it is drawn for a symbol layer at its frame
/// `frame`: shown and included in symbols; and whether it then fills everything round the symbol
/// (infinite, drawn without a camera) rather than its page or its camera's frame.
fn paper_in_symbol(clip: &Clip, frame: u32) -> (bool, bool) {
    let shows = clip.background_visible && clip.background_in_symbols;
    (shows, shows && clip.background_infinite && framing(clip, frame).is_none())
}

/// Two are the same when they show the same clip the same way (what was last drawn aside).
impl PartialEq for SymbolUse {
    fn eq(&self, other: &SymbolUse) -> bool {
        (self.clip, self.time, self.own_rate, self.muted, self.looping, self.mode, self.loop_bounds)
            == (other.clip, other.time, other.own_rate, other.muted, other.looping, other.mode, other.loop_bounds)
    }
}

impl SymbolUse {
    /// A symbol layer's settings as new ones have them: from the clip's first frame, at its own
    /// rate, round and round.
    pub fn new(clip: Id) -> SymbolUse {
        SymbolUse {
            clip,
            time: 1,
            own_rate: true,
            muted: false,
            looping: true,
            mode: LoopMode::Normal,
            loop_bounds: (None, None),
            framed: None,
            holds: None,
            fills: None,
            nested: None,
        }
    }

    /// The frame of its clip (from 1) shown `local` frames into its drawing, with `keys` its
    /// layer's keys, the drawing's clip at `parent_rate` frames a second, its own at `clip_rate`
    /// (each the clip's [`Clip::rate`], whole or not) and reaching `last`. Past its clip's end
    /// without a loop it is a frame with nothing on it.
    pub fn frame_at(&self, keys: &Keyframes, local: i64, parent_rate: f64, clip_rate: f64, last: u32) -> u32 {
        // whole and at least 1, so the cast keeps it
        self.time_at(keys, local as f64, parent_rate, clip_rate, last).floor() as u32
    }

    /// The Time that has a copy of its layer, in a drawing starting `local` frames later, go on from
    /// the frame shown there, keyless (see [`SymbolUse::frame_at`] for the rest). On its way back
    /// (back and forth) a frame past its clip's end, as far as it has turned back: from the frame
    /// itself it would go forward again.
    pub fn time_from(&self, local: u32, parent_rate: f64, clip_rate: f64, last: u32) -> u32 {
        let none = Keyframes::default();
        let shown = self.frame_at(&none, i64::from(local), parent_rate, clip_rate, last).max(1);
        if !self.looping || self.mode != LoopMode::Boomerang || last <= 2 {
            return shown;
        }
        let once = SymbolUse { looping: false, ..self.clone() };
        let gone = once.time_at(&none, f64::from(local), parent_rate, clip_rate, last) - 1.0;
        let there = f64::from(last - 1);
        let into = gone.rem_euclid(2.0 * there);
        if into <= there { shown } else { 2 * last - shown }
    }

    /// Where in its clip it is (a frame from 1, not whole) `local` frames into its drawing (not
    /// whole between frames): [`SymbolUse::frame_at`] before it is cut to a whole frame. What it
    /// plays runs between frames at its rate; Time keys give whole frames, read at the whole frame
    /// `local` is in. Past its last Time key it plays on from that key's frame (looped as its loop
    /// mode has it), unless the key holds (that frame stays) or loops (the keys before it come
    /// round again, as a looped marker picked for it plays).
    pub fn time_at(&self, keys: &Keyframes, local: f64, parent_rate: f64, clip_rate: f64, last: u32) -> f64 {
        let ratio = clip_rate / parent_rate;
        let rate = if self.own_rate && ratio.is_finite() && ratio > 0.0 { ratio } else { 1.0 };
        // from `value` at `from` on: played at the rate, looped
        let played = |value: f64, from: f64| -> f64 {
            if local < from {
                return value;
            }
            let f = value + (local - from) * rate;
            if self.looping { looped(f, last, self.mode) } else { f }
        };
        let value = |k: &crate::keyframes::Key| match k.value {
            KeyValue::Int(v) => v as f64,
            KeyValue::Float(v) => f64::from(v),
            _ => f64::from(self.time),
        };
        let at = if local.is_finite() { local.floor() as i64 } else { 0 };
        let f = match keys.channel(TIME) {
            Some(c) => {
                let keyed = |at: i64| c.float_at(at).map_or(f64::from(self.time), crate::keyframes::whole);
                match (c.keys.first(), c.keys.last()) {
                    (Some(first), _) if at < first.frame => value(first),
                    // past the last key: one that holds stays; one that loops brings the keys before it
                    // round again, whole frames as between keys (whatever the loop mode and the rates);
                    // from any other the clip plays on
                    (_, Some(end)) if at > end.frame => match end.easing.kind {
                        EaseKind::Hold => value(end),
                        EaseKind::Loop if c.repeats() => keyed(at),
                        _ => played(value(end), end.frame as f64),
                    },
                    (_, Some(end)) if at == end.frame => value(end),
                    _ => keyed(at),
                }
            }
            None => played(f64::from(self.time.max(1)), 0.0),
        };
        if f.is_finite() { f.clamp(1.0, f64::from(u32::MAX)) } else { 1.0 }
    }
}

/// Frame `f` (from 1, not whole) brought back into a clip of `last` frames: round and round, or
/// back and forth.
fn looped(f: f64, last: u32, mode: LoopMode) -> f64 {
    let n = f64::from(last.max(1));
    match mode {
        LoopMode::Normal => 1.0 + (f - 1.0).rem_euclid(n),
        LoopMode::Boomerang if n <= 1.0 => 1.0,
        LoopMode::Boomerang => {
            let x = f - 1.0;
            let turns = (x / (n - 1.0)).trunc();
            let at = x % (n - 1.0);
            if (turns as i64) % 2 == 0 { 1.0 + at } else { n - at }
        }
    }
}

/// The bytes of symbol clips' frames kept drawn beyond those the last frame made needed: past it
/// the least recently drawn are let go (a long symbol played through keeps its latest frames).
pub const FRAMES_BUDGET: u64 = 64 << 20;

/// The most bytes of symbol clips' frames kept, those the last frame needed among them (a frame
/// needing more than this draws some of them again): a rig of large nested symbols played through
/// needs some 200 MB of them kept to draw only what changes from frame to frame.
pub const FRAMES_MOST: u64 = 384 << 20;

/// The most bytes of clip frames a picture drawn when read (see [`Raster::drawn_when_read`]) keeps
/// while it is drawn: made once and drawn into what holds it, as a thumbnail is, each frame drawn
/// on the way is needed no more once drawn into its holder (one shown by several holders is drawn
/// again past it). Kept all, a big rig's frame held some 900 MB more at once on its way, past what
/// a tablet's allocator gives blocks of a tile's size.
pub const DRAWN_WHEN_READ_MOST: u64 = FRAMES_BUDGET;

/// The most clip frames kept laid out, and how many beyond those the last frame used.
pub const LAID_MOST: usize = 4096;
pub const LAID_BEYOND: usize = 512;

/// How long reading a project may spend giving its symbol layers their first pictures (see
/// [`Project::show_every_symbol`]): the rest are drawn when shown.
pub const FIRST_PICTURES_TIME: Duration = Duration::from_secs(1);

// (const already: the lint misreads the Android target's thread locals)
#[allow(clippy::missing_const_for_thread_local)]
mod per_thread {
    thread_local! {
        /// Drawing symbols' pictures on this thread stops past this (see
        /// [`super::Project::show_every_symbol`]).
        pub(super) static UNTIL: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
        /// Drawing symbols' pictures on this thread stops once this is set (see
        /// [`super::drawn_until_called_off`]).
        pub(super) static CALLED_OFF: std::cell::RefCell<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>> =
            const { std::cell::RefCell::new(None) };
    }
}

use per_thread::{CALLED_OFF, UNTIL};

/// Whether drawing symbols' pictures stops here, the rest left to be drawn when shown: past the
/// memory's limit (see [`crate::memory::over_limit`]), the time it was given, or called off.
fn stop_drawing() -> bool {
    crate::memory::over_limit()
        || UNTIL.with(|u| u.get().is_some_and(|t| Instant::now() >= t))
        || CALLED_OFF.with(|c| c.borrow().as_ref().is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)))
}

/// `f` run with the symbols' pictures it draws on this thread stopping once `off` is set (what is
/// left undrawn then isn't kept: a thread drawing ahead called off for newer work).
pub fn drawn_until_called_off<T>(off: Arc<std::sync::atomic::AtomicBool>, f: impl FnOnce() -> T) -> T {
    let was = CALLED_OFF.with(|c| c.replace(Some(off)));
    let out = f();
    CALLED_OFF.with(|c| c.replace(was));
    out
}

/// A symbol clip's frame drawn, and the pass that last drew or read it.
#[derive(Clone, Debug)]
struct KeptFrame {
    pixels: Raster,
    used: u64,
    /// Drawn ahead of need for the shown clip's frame it names (see
    /// [`SymbolPictures::take_ahead`]) and not read since: kept as if the last pass had read it,
    /// within the frames' budget for those drawn ahead (the farthest ahead let go first).
    ahead: Option<u32>,
    /// It cut to the canvases of the clips holding it (see [`fitted`]), each the size it was cut
    /// to: sharing its tiles where they lie wholly inside, so not counted again.
    cuts: Vec<((u32, u32), Raster)>,
}

/// The most canvases a kept frame keeps its cuts to.
const CUTS_KEPT: usize = 4;

/// The pictures of symbol clips' frames made so far, and what each symbol layer was last given.
#[derive(Clone, Debug, Default)]
pub struct SymbolPictures {
    /// The file's UUIDs of the project's objects (bones bound to layers inside clips name them).
    pub ids: FileIds,
    /// Each clip's frames drawn, in its own pixels, by the clip's id and frame; the bytes they
    /// take, and the pass making pictures now (see [`FRAMES_BUDGET`]).
    frames: HashMap<(Id, u32), KeptFrame>,
    frames_bytes: u64,
    /// The most `frames_bytes` reached since [`SymbolPictures::frames_memory`] last told it.
    frames_peak: u64,
    pass: u64,
    /// The clip, frame and canvas each symbol layer's picture shows, by the layer's id.
    shown: HashMap<Id, (Id, u32, (u32, u32))>,
    /// The project's videos, for the video rows inside clips.
    pub videos: Vec<crate::video::Video>,
    /// Videos' pictures are decoded at once where they aren't ready (else a neighbour shows for
    /// now).
    pub wait: bool,
    /// A video's picture shown wasn't the one wanted (it is being decoded): what was drawn with it
    /// isn't kept.
    pub pending: bool,
    /// Only pictures made already are given (see [`Project::show_kept_symbols`]): the others are
    /// left as they were and `skipped` says so.
    only_kept: bool,
    pub skipped: bool,
    /// The pictures the shown clip's symbol layers were given by the last pass that made them, by
    /// the layer's id, with what each shows; and its keyed path and text layers drawn, with the
    /// frame (of its drawing) each was drawn for. Made away from the project, they are given to it
    /// by the next [`Project::show_kept_symbols`] after [`SymbolPictures::take_made`] (`given`).
    ready: HashMap<Id, Made>,
    drawn: HashMap<Id, (i64, Raster)>,
    given: bool,
    /// The symbol clip open for drawing in, as it shows inside itself (nothing): what symbol layers
    /// showing it find in its place while its frame is made (see [`Project::show_symbols`]).
    open: Option<Symbol>,
    /// The most bytes of frames kept, any let go past it (a picture made once, for a thumbnail:
    /// none is needed again once it is drawn into what holds it); none: as [`FRAMES_MOST`] says.
    most: Option<u64>,
    /// Symbols are laid out for the screen's GPU rather than drawn (see `nested`): each symbol
    /// layer is given its frame laid out, and a picture drawn only when something reads it.
    pub gpu: bool,
    /// Each clip's frames laid out, by the clip's id, frame and holder's canvas, each with the
    /// picture given with it and the pass that last used it; and the bytes of the pictures they
    /// made themselves (see [`Nested::made`]).
    laid: HashMap<LayoutKey, KeptLayout>,
    laid_bytes: u64,
    /// What the pictures given with layouts are drawn from, when one is drawn (made once a pass).
    sources: Option<Arc<Sources>>,
    /// The most bytes of laid-out frames the shown clip's symbol layers may take on the GPU at
    /// once (their frames' areas), none for no limit: the layers past it are drawn on the
    /// processor, as without the GPU. And what this pass's layers take, by the frames' numbers.
    frames_budget: Option<u64>,
    frames_taken: u64,
    frames_counted: HashSet<u64>,
    /// While a symbol clip is open (see `open`): it and every clip holding it, whose frames are
    /// neither taken from those kept nor kept (inside the open clip they show it as nothing,
    /// outside it whole), so opening and leaving it keeps every other frame.
    fresh_for: HashSet<Id>,
    /// The shown clip's symbol layers past the frames' budget whose frames drawn on the processor
    /// aren't made yet are left as they are, not drawn now (a thread draws them ahead: see
    /// [`SymbolPictures::set_drawn_ahead`]); `owed` names them by clip and frame.
    drawn_ahead: bool,
    owed: Vec<(Id, u32)>,
    /// The last pass had a layer of the shown clip past the frames' budget.
    past_budget: bool,
    /// The passes lay out frames ahead of the one shown (on a thread drawing ahead): the pictures
    /// they unpack aren't kept as the shown frame's (see [`crate::unpack::next_frame`]).
    ahead_of_shown: bool,
    /// The most bytes of frames drawn on the processor kept between passes (see
    /// [`SymbolPictures::set_processor_budget`]; none: [`FRAMES_MOST`]), and of those drawn ahead
    /// (none: a third of [`FRAMES_MOST`]).
    processor_most: Option<u64>,
    ahead_most: Option<u64>,
    /// Each clip's effects' pictures as the frame of it laid out or drawn last left them, by the
    /// clip's id: a layer, group or row whose effects work on what they worked on then shows the
    /// picture kept rather than one made again (see [`SymbolPictures::effects_of`]). Kept while a
    /// frame of the clip is kept.
    effects: HashMap<Id, EffectCache>,
    /// The longest side effects inside clips are worked on within (see
    /// [`SymbolPictures::set_effect_cap`]); none: the default quality's.
    effect_cap: Option<u32>,
    /// The moved vector layers of the frames laid out last, drawn again in place.
    redrawn: render::Redrawn,
    /// The row whose drawing is given its pictures is under a perspective or a warp, its own or one
    /// of a group of rows round it.
    row_bent: bool,
    /// The boxes round pictures' ink, by the pictures' stamps, for [`held_box`].
    inks: HashMap<u64, IRect>,
}

/// The most boxes round pictures' ink kept.
const INKS_MOST: usize = 8192;

/// A clip's frame laid out for a holder's canvas: the clip's id, the frame and the canvas.
type LayoutKey = (Id, u32, (u32, u32));

/// A clip's frame laid out for the GPU (none where it can't be: the picture shows instead), the
/// picture given with it (drawn when read), and the pass that last used it.
#[derive(Clone, Debug)]
struct KeptLayout {
    nested: Option<Arc<Nested>>,
    picture: Raster,
    used: u64,
}

/// What a symbol layer's picture given with its layout is drawn from when something reads it: the
/// project's symbol clips (shared with it as they were), the file's ids, the videos, the open
/// symbol's stand-in, the size effects inside clips are worked on within, and the most bytes of
/// clip frames one drawing keeps on its way.
#[derive(Clone, Debug)]
struct Sources {
    symbols: crate::project::Symbols,
    ids: FileIds,
    videos: Vec<crate::video::Video>,
    open: Option<Symbol>,
    effect_cap: u32,
    /// The most bytes of clip frames one drawing keeps on the way (see [`DRAWN_WHEN_READ_MOST`]).
    most: u64,
}

/// A symbol layer's picture made away from the project: the clip, frame and canvas it shows, the
/// picture, its camera's size, the box round what its clip holds, the paper filling everything round
/// it, and whether a video's picture in it was still coming.
#[derive(Clone, Debug)]
struct Made {
    want: (Id, u32, (u32, u32)),
    pixels: Raster,
    framed: Option<(u32, u32)>,
    holds: Option<IRect>,
    fills: Option<Raster>,
    nested: Option<Arc<Nested>>,
    pending: bool,
}

/// What the symbol clips' frames kept take (see [`SymbolPictures::frames_memory`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FramesMemory {
    pub frames: usize,
    pub bytes: u64,
    pub once: u64,
    pub peak: u64,
    /// The clip frames kept laid out for the GPU, and the bytes of the pictures they made alone.
    pub laid: usize,
    pub laid_bytes: u64,
}

impl SymbolPictures {
    /// None drawn yet, for a project whose objects `ids` names.
    pub fn of(ids: &FileIds) -> SymbolPictures {
        SymbolPictures { ids: ids.clone(), ..SymbolPictures::default() }
    }

    /// These, keeping frames drawn within `bytes`, any let go past it (see
    /// [`SymbolPictures::most`]).
    pub fn within(self, bytes: u64) -> SymbolPictures {
        SymbolPictures { most: Some(bytes), ..self }
    }

    /// These, laying symbols out for the screen's GPU (see [`SymbolPictures::gpu`]) or not.
    pub fn with_gpu(self, on: bool) -> SymbolPictures {
        SymbolPictures { gpu: on, ..self }
    }

    /// Lays out the shown clip's symbol layers for the GPU only while their frames take `bytes`
    /// at most there (none: no limit); those past it are drawn on the processor.
    pub fn set_frames_budget(&mut self, bytes: Option<u64>) {
        self.frames_budget = bytes;
    }

    /// Keeps the frames drawn on the processor within `bytes` (a share of the device's memory),
    /// half of it at most for those drawn ahead of need (see [`SymbolPictures::take_ahead`]).
    pub fn set_processor_budget(&mut self, bytes: u64) {
        self.processor_most = Some(bytes);
        self.ahead_most = Some(bytes / 2);
    }

    /// The bytes more of frames drawn ahead these may keep.
    pub fn ahead_room(&self) -> u64 {
        self.ahead_most.unwrap_or(FRAMES_MOST / 3).saturating_sub(self.ahead_bytes())
    }

    /// With `on`, the passes lay out frames ahead of the one shown (see `ahead_of_shown`).
    pub fn set_ahead_of_shown(&mut self, on: bool) {
        self.ahead_of_shown = on;
    }

    /// With `on`, the shown clip's symbol layers past the frames' budget whose frames aren't drawn
    /// yet are left as they are (showing what they showed) rather than drawn on the processor now:
    /// a thread draws them ahead (see [`SymbolPictures::take_ahead`]), and [`SymbolPictures::owed`]
    /// says which were left.
    pub fn set_drawn_ahead(&mut self, on: bool) {
        self.drawn_ahead = on;
    }

    /// The frames (by clip and frame) the last pass left to be drawn ahead (see
    /// [`SymbolPictures::set_drawn_ahead`]).
    pub fn owed(&self) -> &[(Id, u32)] {
        &self.owed
    }

    /// Takes in the frames `made` (a copy of these, given to [`Project::make_symbols`] away from
    /// the project) laid out and drew on the processor that these don't hold, as if the last pass
    /// had used them: those `owed` names, each for the shown clip's frame it was drawn for (the
    /// shown clip's layers' own, with their cuts to its canvas), kept until read (see
    /// [`KeptFrame::ahead`]) within the budget for frames drawn ahead, past it those farthest ahead
    /// of frame `now` (of a clip `length` frames long, playing round) let go of first; the frames
    /// inside them within these' own budget, as frames drawn here. What was made before something it
    /// shows changed must not be given (see [`SymbolPictures::forget_clips`]).
    pub fn take_ahead(&mut self, made: &SymbolPictures, owed: &HashMap<(Id, u32), u32>, now: u32, length: u32) {
        for (key, k) in &made.frames {
            self.merge_frame(*key, k, owed.get(key).copied());
        }
        for (key, k) in &made.laid {
            if self.fresh_for.contains(&key.0) || self.laid.contains_key(key) {
                continue;
            }
            self.laid_bytes += k.nested.as_ref().map_or(0, |n| n.made);
            self.laid.insert(*key, KeptLayout { used: self.pass, ..k.clone() });
        }
        self.let_ahead_go(now, length);
        let most = self.processor_most.unwrap_or(FRAMES_MOST).min(FRAMES_MOST) + self.ahead_bytes();
        if self.frames_bytes > most {
            self.let_go_down_to(most, true);
        }
        self.frames_peak = self.frames_peak.max(self.frames_bytes);
        if self.laid_bytes > FRAMES_MOST || self.laid.len() > LAID_MOST {
            self.let_layouts_go(FRAMES_MOST, LAID_MOST, true);
        }
    }

    /// Lets go of frames drawn ahead past their budget, those farthest ahead of frame `now` (of a
    /// clip `length` frames long, playing round) first; never those of frame `now` itself.
    fn let_ahead_go(&mut self, now: u32, length: u32) {
        let most = self.ahead_most.unwrap_or(FRAMES_MOST / 3);
        let length = length.max(1);
        let mut ahead: Vec<((Id, u32), u32, u64)> = self
            .frames
            .iter()
            .filter_map(|(key, k)| {
                k.ahead.map(|at| (*key, (at + length - now % length) % length, k.pixels.painted_bytes()))
            })
            .collect();
        let mut bytes: u64 = ahead.iter().map(|a| a.2).sum();
        ahead.sort_unstable_by_key(|a| std::cmp::Reverse(a.1));
        for (key, distance, size) in ahead {
            if bytes <= most || distance == 0 {
                break;
            }
            if self.frames.remove(&key).is_some() {
                self.frames_bytes = self.frames_bytes.saturating_sub(size);
                bytes -= size;
            }
        }
    }

    /// Whether the last pass had a layer of the shown clip past the frames' budget (drawn on the
    /// processor, or owed).
    pub fn past_budget(&self) -> bool {
        self.past_budget
    }

    /// Takes in clip frame `key` as `k` holds it, drawn elsewhere (`ahead`: ahead of need): kept as
    /// if the last pass had used it, or, kept already, with the cuts to other canvases `k` holds
    /// beside its own.
    fn merge_frame(&mut self, key: (Id, u32), k: &KeptFrame, ahead: Option<u32>) {
        if self.fresh_for.contains(&key.0) {
            return;
        }
        if let Some(mine) = self.frames.get_mut(&key) {
            for (canvas, cut) in &k.cuts {
                if !mine.cuts.iter().any(|(c, _)| c == canvas) {
                    if mine.cuts.len() >= CUTS_KEPT {
                        mine.cuts.remove(0);
                    }
                    mine.cuts.push((*canvas, cut.clone()));
                }
            }
            return;
        }
        self.frames_bytes += k.pixels.painted_bytes();
        self.frames.insert(key, KeptFrame { used: self.pass, ahead, ..k.clone() });
    }

    /// The bytes of frames drawn ahead and not read since.
    pub fn ahead_bytes(&self) -> u64 {
        self.frames.values().filter(|k| k.ahead.is_some()).map(|k| k.pixels.painted_bytes()).sum()
    }

    /// The clips with frames kept (drawn on the processor or laid out).
    pub fn kept_clips(&self) -> HashSet<Id> {
        self.frames.keys().map(|k| k.0).chain(self.laid.keys().map(|k| k.0)).collect()
    }

    /// What another copy takes in of these (see [`SymbolPictures::take_ahead`]): the frames `keys`
    /// names (those the shown clip's layers read), drawn on the processor, sharing their pixels
    /// with these. Neither the frames drawn on the way nor those laid out for the GPU: the copy
    /// lays out what it shows itself, and would only hold on to the rest.
    pub fn handed_over<'a>(&self, keys: impl IntoIterator<Item = &'a (Id, u32)>) -> SymbolPictures {
        let frames = keys.into_iter().filter_map(|key| self.frames.get(key).map(|k| (*key, k.clone()))).collect();
        SymbolPictures { frames, ..SymbolPictures::default() }
    }

    /// Takes in what `from` (a copy of these that drew ahead of need for the same symbols' pictures,
    /// since let go of: see `editor::symbols_ahead`) drew and laid out that these don't hold, as
    /// recently used as it left them: the frames inside the frames it drew, and the pictures given
    /// with its layouts (drawn when read: kept drawn). Each laid out frame one of these lays out too
    /// is taken from `from` where only its picture there is drawn. These' budgets keep them all
    /// within bounds as the next pass begins (see `trim_frames` and `trim_layouts`).
    pub fn take_drawn(&mut self, from: SymbolPictures) {
        // (`from`'s passes counted on from where it was copied: each kept as many passes back here)
        let age = |used: u64| self.pass.saturating_sub(from.pass.saturating_sub(used));
        for (key, k) in from.frames {
            if self.fresh_for.contains(&key.0) || self.frames.contains_key(&key) {
                continue;
            }
            self.frames_bytes += k.pixels.painted_bytes();
            let used = age(k.used);
            self.frames.insert(key, KeptFrame { used, ..k });
        }
        for (key, k) in from.laid {
            if self.fresh_for.contains(&key.0) {
                continue;
            }
            let drawn = |l: &KeptLayout| l.picture.is_unpacked();
            if self.laid.get(&key).is_some_and(|mine| drawn(mine) || !drawn(&k)) {
                continue;
            }
            let bytes = k.nested.as_ref().map_or(0, |n| n.made);
            let used = age(k.used);
            if let Some(old) = self.laid.insert(key, KeptLayout { used, ..k }) {
                self.laid_bytes = self.laid_bytes.saturating_sub(old.nested.map_or(0, |n| n.made));
            }
            self.laid_bytes += bytes;
        }
        // (its clips' effects' pictures are of the frames it drew last: those coming next follow)
        for (clip, fx) in from.effects {
            if !self.fresh_for.contains(&clip) {
                self.effects.insert(clip, fx);
            }
        }
        self.frames_peak = self.frames_peak.max(self.frames_bytes);
    }

    /// The bytes the frames `keys` names take, as kept drawn on the processor.
    pub fn bytes_of(&self, keys: &[(Id, u32)]) -> u64 {
        keys.iter().filter_map(|k| self.frames.get(k)).map(|k| k.pixels.painted_bytes()).sum()
    }

    /// The frames kept drawn on the processor, by clip and frame, with the bytes each takes.
    pub fn frames_made(&self) -> Vec<((Id, u32), u64)> {
        self.frames.iter().map(|(key, k)| (*key, k.pixels.painted_bytes())).collect()
    }

    /// Whether clip `clip`'s frame `frame` is kept drawn on the processor (as drawn ahead).
    pub fn has_frame(&self, clip: Id, frame: u32) -> bool {
        self.frames.contains_key(&(clip, frame))
    }

    /// Forgets the pictures of the clips `gone` names (clips changed and every clip holding one
    /// of them: see [`with_holders`]) and what the shown clip's layers were given from them; every
    /// other clip's frames stay kept. How many frames (drawn and laid out) went.
    pub fn forget_clips(&mut self, gone: &HashSet<Id>) -> usize {
        if gone.is_empty() {
            return 0;
        }
        let before = self.frames.len() + self.laid.len();
        self.frames.retain(|(c, _), _| !gone.contains(c));
        self.frames_bytes = self.frames.values().map(|k| k.pixels.painted_bytes()).sum();
        self.laid.retain(|(c, _, _), _| !gone.contains(c));
        self.laid_bytes = self.laid.values().map(|k| k.nested.as_ref().map_or(0, |n| n.made)).sum();
        self.effects.retain(|c, _| !gone.contains(c));
        self.shown.retain(|_, (c, _, _)| !gone.contains(c));
        self.ready.clear();
        self.drawn.clear();
        self.owed.clear();
        before - self.frames.len() - self.laid.len()
    }

    /// Whether frame `n`, laid out for a layer of the shown clip, fits the frames' budget with
    /// those of this pass before it, the frames inside it counted too (the GPU makes them before
    /// it); `taken`: counted whatever it takes, it shows already. Counted when it fits (a frame
    /// two layers show, or two frames hold, once).
    fn frame_fits(&mut self, n: &Arc<Nested>, taken: bool) -> bool {
        if self.frames_counted.contains(&n.key) {
            return true;
        }
        let new: Vec<Arc<Nested>> =
            n.in_order().into_iter().filter(|f| !self.frames_counted.contains(&f.key)).collect();
        let bytes: u64 = new.iter().map(|f| u64::from(f.area.width()) * u64::from(f.area.height()) * 4).sum();
        let fits = self.frames_budget.is_none_or(|most| self.frames_taken + bytes <= most);
        if fits || taken {
            self.frames_taken += bytes;
            self.frames_counted.extend(new.iter().map(|f| f.key));
        }
        fits
    }

    /// Forgets every picture (what symbols hold has changed, or the layers' pictures were put
    /// back as they were).
    pub fn forget(&mut self) {
        self.frames.clear();
        self.frames_bytes = 0;
        self.laid.clear();
        self.laid_bytes = 0;
        self.redrawn = render::Redrawn::default();
        self.effects.clear();
        self.shown.clear();
        self.ready.clear();
        self.drawn.clear();
        self.owed.clear();
    }

    /// The longest side the effects inside clips are worked on within: the default quality's
    /// unless another was set (see [`SymbolPictures::set_effect_cap`]).
    pub fn effect_cap(&self) -> u32 {
        self.effect_cap.unwrap_or_else(|| crate::effects::render::cap(crate::effects::render::DEFAULT_QUALITY))
    }

    /// The effects inside clips are worked on within `cap` pixels a side from now on (the effect
    /// quality the canvas's own effects follow). Every picture kept was made at the size before:
    /// forgotten when it changes.
    pub fn set_effect_cap(&mut self, cap: u32) {
        if cap != self.effect_cap() {
            self.forget();
        }
        self.effect_cap = Some(cap);
    }

    /// Clip `clip`'s effects' pictures as its frame laid out or drawn last left them (none yet:
    /// an empty cache), taken out to be brought up to date for another of its frames and put back
    /// (see [`SymbolPictures::keep_effects`]). They are told apart by what they were made from,
    /// so one kept is the picture a cache starting empty would make.
    fn effects_of(&mut self, clip: Id) -> EffectCache {
        self.effects.remove(&clip).unwrap_or_else(|| EffectCache::with_budget(0))
    }

    /// Keeps clip `clip`'s effects' pictures `fx` for its next frame laid out or drawn: what its
    /// last frame shows alone (none for frames out of sight: `fx` keeps none), without the pictures
    /// drawn at the quality's full size (large, and copied with these). Nothing for a clip without
    /// effects.
    fn keep_effects(&mut self, clip: Id, mut fx: EffectCache) {
        fx.let_full_go();
        if !fx.is_empty() {
            self.effects.insert(clip, fx);
        }
    }

    /// Before a pass makes pictures: the effects' pictures of clips none of whose frames is kept
    /// are let go of.
    fn trim_effects(&mut self) {
        if !self.effects.is_empty() {
            let kept = self.kept_clips();
            self.effects.retain(|clip, _| kept.contains(clip));
        }
    }

    /// How many clip frames are kept laid out, and the bytes of the pictures they made themselves.
    pub fn laid_kept(&self) -> (usize, u64) {
        (self.laid.len(), self.laid_bytes)
    }

    /// Clip `clip`'s frame `frame` laid out for a holder's canvas `canvas`, with its picture, if
    /// kept (marked used by this pass).
    fn kept_layout(&mut self, clip: Id, frame: u32, canvas: (u32, u32)) -> Option<(Option<Arc<Nested>>, Raster)> {
        if self.fresh_for.contains(&clip) {
            return None;
        }
        let pass = self.pass;
        self.laid.get_mut(&(clip, frame, canvas)).map(|k| {
            k.used = pass;
            (k.nested.clone(), k.picture.clone())
        })
    }

    /// Keeps clip `clip`'s frame `frame` laid out for `canvas`, with its picture; past
    /// [`FRAMES_MOST`] (or [`LAID_MOST`] of them) those before this pass are let go.
    fn keep_layout(&mut self, clip: Id, frame: u32, canvas: (u32, u32), nested: Option<Arc<Nested>>, picture: Raster) {
        if self.fresh_for.contains(&clip) {
            return;
        }
        let bytes = nested.as_ref().map_or(0, |n| n.made);
        let kept = KeptLayout { nested, picture, used: self.pass };
        if let Some(old) = self.laid.insert((clip, frame, canvas), kept) {
            self.laid_bytes = self.laid_bytes.saturating_sub(old.nested.map_or(0, |n| n.made));
        }
        self.laid_bytes += bytes;
        if self.laid_bytes > FRAMES_MOST || self.laid.len() > LAID_MOST {
            self.let_layouts_go(FRAMES_MOST, LAID_MOST, true);
        }
    }

    /// Before a pass lays symbols out: those the last pass used are kept, the others within
    /// [`FRAMES_BUDGET`] and [`LAID_BEYOND`] of them (the least recently used let go first).
    fn trim_layouts(&mut self) {
        let pass = self.pass;
        let (mut bytes, mut count) = (0, 0);
        for k in self.laid.values().filter(|k| k.used >= pass) {
            bytes += k.nested.as_ref().map_or(0, |n| n.made);
            count += 1;
        }
        let most = FRAMES_BUDGET.saturating_add(bytes).min(FRAMES_MOST);
        let many = (count + LAID_BEYOND).min(LAID_MOST);
        if self.laid_bytes > most || self.laid.len() > many {
            self.let_layouts_go(most, many, false);
        }
    }

    /// Lets go of kept layouts until they make `most` bytes and number `many` at most: those before
    /// this pass first, the least recently used first, then (unless `older_only`) this pass's.
    fn let_layouts_go(&mut self, most: u64, many: usize, older_only: bool) {
        let pass = self.pass;
        let mut order: Vec<(LayoutKey, bool, u64, u64)> = self
            .laid
            .iter()
            .filter(|(_, k)| !(older_only && k.used >= pass))
            .map(|(key, k)| (*key, k.used >= pass, k.used, k.nested.as_ref().map_or(0, |n| n.made)))
            .collect();
        order.sort_unstable_by(|a, b| a.1.cmp(&b.1).then(a.2.cmp(&b.2)));
        for (key, _, _, bytes) in order {
            if self.laid_bytes <= most && self.laid.len() <= many {
                break;
            }
            if self.laid.remove(&key).is_some() {
                self.laid_bytes = self.laid_bytes.saturating_sub(bytes);
            }
        }
    }

    /// Takes in what `made` (a copy of these, given to [`Project::make_symbols`] on a copy of the
    /// project, with nothing forgotten here since) made away from the project: the clips' frames
    /// drawn, and the pictures the shown clip's symbol layers were given, for the next
    /// [`Project::show_kept_symbols`] to give where they still fit; with `layers_drawn` (nothing
    /// shown changed since the copy was taken) its keyed path and text layers' pictures too. What
    /// they take the place of comes back, to let go of where it costs nothing (it can be large).
    pub fn take_made(&mut self, made: SymbolPictures, layers_drawn: bool) -> SymbolPictures {
        // (they began as a copy of these: what they hold now is the newer)
        let old = SymbolPictures {
            frames: std::mem::replace(&mut self.frames, made.frames),
            laid: std::mem::replace(&mut self.laid, made.laid),
            effects: std::mem::replace(&mut self.effects, made.effects),
            ready: std::mem::replace(&mut self.ready, made.ready),
            drawn: std::mem::replace(&mut self.drawn, if layers_drawn { made.drawn } else { HashMap::new() }),
            ..SymbolPictures::default()
        };
        self.redrawn = made.redrawn;
        self.frames_bytes = made.frames_bytes;
        self.laid_bytes = made.laid_bytes;
        self.frames_peak = self.frames_peak.max(made.frames_peak);
        self.pass = self.pass.max(made.pass);
        self.given = true;
        old
    }

    /// Clip `clip`'s frame `frame` as drawn, if it is kept (marked read by this pass).
    fn kept_frame(&mut self, clip: Id, frame: u32) -> Option<Raster> {
        if self.fresh_for.contains(&clip) {
            return None;
        }
        let pass = self.pass;
        self.frames.get_mut(&(clip, frame)).map(|k| {
            k.used = pass;
            k.ahead = None;
            k.pixels.clone()
        })
    }

    /// Clip `clip`'s frame `frame` cut to a holder's canvas `canvas`, if it is kept cut so (marked
    /// read by this pass).
    fn kept_cut(&mut self, clip: Id, frame: u32, canvas: (u32, u32)) -> Option<Raster> {
        if self.fresh_for.contains(&clip) {
            return None;
        }
        let pass = self.pass;
        let k = self.frames.get_mut(&(clip, frame))?;
        let cut = k.cuts.iter().find(|(c, _)| *c == canvas).map(|(_, r)| r.clone())?;
        k.used = pass;
        k.ahead = None;
        Some(cut)
    }

    /// Keeps `cut` as clip `clip`'s frame `frame` cut to `canvas`, while that frame is kept.
    fn keep_cut(&mut self, clip: Id, frame: u32, canvas: (u32, u32), cut: &Raster) {
        if self.fresh_for.contains(&clip) {
            return;
        }
        if let Some(k) = self.frames.get_mut(&(clip, frame))
            && (k.pixels.width(), k.pixels.height()) != canvas
            && !k.cuts.iter().any(|(c, _)| *c == canvas)
        {
            if k.cuts.len() >= CUTS_KEPT {
                k.cuts.remove(0);
            }
            k.cuts.push((canvas, cut.clone()));
        }
    }

    /// Marks clip `clip`'s frame `frame`, if kept, as shown by this pass.
    fn touch_frame(&mut self, clip: Id, frame: u32) {
        let pass = self.pass;
        if let Some(k) = self.frames.get_mut(&(clip, frame)) {
            k.used = pass;
            k.ahead = None;
        }
    }

    /// Keeps clip `clip`'s frame `frame` drawn as `pixels`; while a pass makes pictures, past
    /// [`FRAMES_MOST`] only those before it are let go (it needs its own to draw what holds them;
    /// see [`SymbolPictures::trim_frames`]).
    fn keep_frame(&mut self, clip: Id, frame: u32, pixels: Raster) {
        if self.fresh_for.contains(&clip) {
            return;
        }
        let bytes = pixels.painted_bytes();
        let kept = KeptFrame { pixels, used: self.pass, ahead: None, cuts: Vec::new() };
        if let Some(old) = self.frames.insert((clip, frame), kept) {
            self.frames_bytes = self.frames_bytes.saturating_sub(old.pixels.painted_bytes());
        }
        self.frames_bytes += bytes;
        self.frames_peak = self.frames_peak.max(self.frames_bytes);
        // (those drawn ahead keep within a budget of their own)
        let ahead = if self.ahead_most.is_some() { self.ahead_bytes() } else { 0 };
        match self.most {
            // (each frame made goes to its holder as a copy sharing its tiles: letting it go here
            // costs only drawing it again should another holder show it)
            Some(most) if self.frames_bytes > most + ahead => self.let_go_down_to(most + ahead, false),
            _ if self.frames_bytes > FRAMES_MOST + ahead => self.let_go_down_to(FRAMES_MOST + ahead, true),
            _ => {}
        }
    }

    /// Before a pass makes pictures: the frames the last one drew or read (or a pass since showed)
    /// are kept, those before them within [`FRAMES_BUDGET`] (the least recently used let go
    /// first), and all within [`FRAMES_MOST`] (the largest of the last pass's let go first past
    /// it).
    fn trim_frames(&mut self) {
        let pass = self.pass;
        // (those drawn ahead aside: they keep within a budget of their own)
        let ahead = self.ahead_bytes();
        let recent: u64 = self
            .frames
            .values()
            .filter(|k| k.used >= pass && k.ahead.is_none())
            .map(|k| k.pixels.painted_bytes())
            .sum();
        let target = FRAMES_BUDGET.saturating_add(recent).min(FRAMES_MOST).min(self.processor_most.unwrap_or(u64::MAX));
        if self.frames_bytes > target + ahead {
            self.let_go_down_to(target + ahead, false);
        }
    }

    /// Lets go of kept frames until they take `target` bytes at most: those before this pass first,
    /// the least recently used first, then (unless `older_only`) this pass's, the largest first.
    fn let_go_down_to(&mut self, target: u64, older_only: bool) {
        let pass = self.pass;
        // (frames drawn ahead aren't among them: see `let_ahead_go`)
        let mut order: Vec<((Id, u32), bool, u64, u64)> = self
            .frames
            .iter()
            .filter(|(_, k)| k.ahead.is_none() && !(older_only && k.used >= pass))
            .map(|(key, k)| (*key, k.used >= pass, k.used, k.pixels.painted_bytes()))
            .collect();
        order.sort_unstable_by(|a, b| a.1.cmp(&b.1).then(if a.1 { b.3.cmp(&a.3) } else { a.2.cmp(&b.2) }));
        for (key, _, _, bytes) in order {
            if self.frames_bytes <= target {
                break;
            }
            if self.frames.remove(&key).is_some() {
                self.frames_bytes = self.frames_bytes.saturating_sub(bytes);
            }
        }
    }

    /// How many of the clips' frames are kept, and the bytes they take.
    pub fn frames_kept(&self) -> (usize, u64) {
        (self.frames.len(), self.frames_bytes)
    }

    /// The kept frames' memory: how many, their bytes as counted, those bytes with each tile
    /// shared between frames counted once, and the most counted since this was last asked.
    pub fn frames_memory(&mut self) -> FramesMemory {
        let mut seen = std::collections::HashSet::new();
        for k in self.frames.values() {
            seen.extend(k.pixels.tile_addresses());
        }
        let peak = std::mem::replace(&mut self.frames_peak, self.frames_bytes);
        FramesMemory {
            frames: self.frames.len(),
            bytes: self.frames_bytes,
            once: seen.len() as u64 * crate::raster::TILE_BYTES as u64,
            peak: peak.max(self.frames_bytes),
            laid: self.laid.len(),
            laid_bytes: self.laid_bytes,
        }
    }
}

impl Project {
    /// The symbol clip `id`.
    pub fn symbol(&self, id: Id) -> Option<&Symbol> {
        self.symbols.iter().find(|s| s.clip.id == id)
    }

    pub fn symbol_mut(&mut self, id: Id) -> Option<&mut Symbol> {
        self.symbols.iter_mut().find(|s| s.clip.id == id)
    }

    /// A new symbol layer `name` showing clip `clip`, left where the clip's pixels lie on the canvas
    /// (turning and scaling about `pivot`).
    pub fn new_symbol_layer(&mut self, name: &str, clip: Id, pivot: Vec2) -> DrawingLayer {
        DrawingLayer {
            symbol: Some(SymbolUse::new(clip)),
            blend: crate::blending::Blend::PassThrough,
            transform: Transform::still_at(pivot),
            ..self.new_drawing_layer(name)
        }
    }

    /// The name the next symbol made gets: "Symbol N", N one more than the symbols there are.
    pub fn next_symbol_name(&self) -> String {
        format!("Symbol {}", self.symbols.len() + 1)
    }

    /// A new symbol clip `name` of `size` at `fps` holding `layers`, over a white paper that fills
    /// everything (and isn't drawn where the clip shows in another).
    pub fn new_symbol(&mut self, name: &str, size: (u32, u32), fps: u32, layers: Vec<AnimationLayer>) -> Id {
        let id = self.new_id();
        let clip = Clip {
            id,
            name: name.to_owned(),
            fps,
            layers,
            background: Rgba::WHITE,
            background_visible: true,
            background_infinite: true,
            background_in_symbols: false,
            paper: Default::default(),
            thumbnail_frame: 1,
            hierarchy: Default::default(),
            markers: Vec::new(),
            exact_fps: None,
        };
        let (width, height) = size;
        self.symbols.push(Symbol { clip: clip.into(), width, height });
        id
    }

    /// Create Symbol on drawing `index` of row `row` of `clip` (whose canvas is `size`): the drawing
    /// moves, layers and all, into a new symbol clip ("Symbol N", the clip's size and rate) on its
    /// row "Layer 1" from frame 1, and a new drawing over the same frames takes its place holding
    /// one symbol layer "Layer 1" showing it, which leaves everything where it was. The new
    /// layer's id; none when there is no such drawing on a row of drawings.
    pub fn symbol_from_drawing(&mut self, clip: &mut Clip, size: (u32, u32), row: usize, index: usize) -> Option<Id> {
        let r = clip.layers.get(row).filter(|r| !r.is_group())?;
        let d = r.drawings.get(index)?.clone();
        let frame = d.start;
        let centre = drawing_centre(&d, frame, clip.fps);
        let mut moved = d.clone();
        moved.start = 1;
        let mut inner = self.new_animation_layer("Layer 1");
        inner.drawings = vec![moved];
        let name = self.next_symbol_name();
        let symbol = self.new_symbol(&name, size, clip.fps, vec![inner]);
        // (at the clip's own rate, whole or not)
        if let Some(s) = self.symbols.iter_mut().find(|s| s.clip.id == symbol) {
            s.clip.exact_fps = clip.exact_fps;
        }
        let layer = self.new_symbol_layer("Layer 1", symbol, centre);
        let id = layer.id;
        let replacement = Drawing { id: self.new_id(), start: d.start, length: d.length, layers: vec![layer] };
        let (rate, outer) = (clip.rate(), clip.id);
        let slot = clip.layers.get_mut(row)?.drawings.get_mut(index)?;
        *slot = replacement;
        let mut pictures = SymbolPictures::of(&self.file);
        show_drawing(&self.symbols, rate, size, slot, 0, &mut pictures, &mut vec![outer]);
        Some(id)
    }

    /// Create Symbol on the rows of `clip` (whose canvas is `size`) at `tops`, each with what is in
    /// it: they move, keeping their frames and order, into a new symbol clip (named `name`, else
    /// "Symbol N"; the clip's size and rate), and a new row of that name takes the top one's place,
    /// holding one drawing from frame 1 to the latest frame they reached with one symbol layer
    /// "Layer 1" showing it, which leaves everything where it was at `frame`. The new row's
    /// place; none when there is nothing to move.
    pub fn symbol_from_rows(
        &mut self,
        clip: &mut Clip,
        size: (u32, u32),
        tops: &[usize],
        name: Option<String>,
        frame: u32,
    ) -> Option<usize> {
        let mut tops: Vec<usize> = tops.iter().copied().filter(|&i| i < clip.layers.len()).collect();
        tops.sort_unstable();
        tops.dedup();
        // what is inside another top is moved with it
        let blocks: Vec<(usize, usize)> =
            tops.iter().map(|&i| (i, crate::groups::block_end(&clip.layers, i))).collect();
        let blocks: Vec<(usize, usize)> =
            blocks.iter().copied().filter(|&(i, _)| !blocks.iter().any(|&(o, e)| o < i && i < e)).collect();
        let &(first, _) = blocks.first()?;
        let depth = clip.layers.get(first)?.depth;
        let last = blocks.iter().map(|&(i, _)| clip.last_frame(i)).max().unwrap_or(1).max(1);
        let centre = rows_centre(clip, &blocks, frame).unwrap_or(Vec2::ZERO);
        let (inner, common, kept) = moved_hierarchy(clip, &blocks);
        let mut moved = Vec::new();
        for &(i, end) in blocks.iter().rev() {
            let block: Vec<AnimationLayer> = clip.layers.drain(i..end.min(clip.layers.len())).collect();
            let base = block.first().map_or(0, |r| r.depth);
            moved.splice(
                0..0,
                block.into_iter().map(|mut r| {
                    r.depth -= base.min(r.depth);
                    r
                }),
            );
        }
        let name = name.unwrap_or_else(|| self.next_symbol_name());
        let symbol = self.new_symbol(&name, size, clip.fps, moved);
        if let Some(s) = self.symbol_mut(symbol) {
            s.clip.hierarchy = inner;
            s.clip.settle_groups();
        }
        let layer = self.new_symbol_layer("Layer 1", symbol, centre);
        let mut row = self.new_animation_layer(&name);
        row.depth = depth;
        row.drawings = vec![Drawing { id: self.new_id(), start: 1, length: last, layers: vec![layer] }];
        let new_row = row.id;
        let at = first.min(clip.layers.len());
        clip.layers.insert(at, row);
        // with one parent the moved rows followed, the new row follows it, and what followed them
        // follows the new row
        if let Some(parent) = common {
            clip.hierarchy.add(new_row, Some(parent), 0);
            for k in kept {
                clip.hierarchy.add(k, Some(new_row), 0);
            }
        }
        clip.settle_groups();
        let mut pictures = SymbolPictures::of(&self.file);
        let (rate, outer) = (clip.rate(), clip.id);
        if let Some(d) = clip.layers.get_mut(at).and_then(|r| r.drawings.first_mut()) {
            let local = i64::from(frame) - 1;
            show_drawing(&self.symbols, rate, size, d, local, &mut pictures, &mut vec![outer]);
        }
        Some(at)
    }
}

/// The transform hierarchy as Create Symbol moves rows `blocks` of `clip` (each with what is in
/// it) into a new clip: the new clip's (the old roots among them, and the lists of those of them
/// that were parents, kept to them); the one parent the selected rows followed, if they all
/// followed the same one (rows following none don't count, one not moved); and the rows that
/// followed moved rows and stay. The moved rows leave the scene's hierarchy with everything under
/// them.
fn moved_hierarchy(clip: &mut Clip, blocks: &[(usize, usize)]) -> (crate::hierarchy::Hierarchy, Option<Id>, Vec<Id>) {
    let moved: Vec<Id> =
        blocks.iter().flat_map(|&(i, end)| clip.layers.get(i..end).unwrap_or_default().iter().map(|r| r.id)).collect();
    let tops: Vec<Id> = blocks.iter().filter_map(|&(i, _)| clip.layers.get(i).map(|r| r.id)).collect();
    let old = clip.hierarchy.clone();
    // the parent the selected rows follow, top first: a different one clears it for good
    let mut common: Option<Id> = None;
    let mut broken = false;
    for id in &tops {
        let Some(p) = old.parent_of(*id) else { continue };
        match common {
            None if !broken => common = Some(p),
            Some(c) if c != p => {
                common = None;
                broken = true;
            }
            _ => {}
        }
    }
    let common = common.filter(|c| !moved.contains(c));
    let inner = crate::hierarchy::Hierarchy {
        roots: old.roots.iter().copied().filter(|r| moved.contains(r)).collect(),
        children: old
            .children
            .iter()
            .filter(|(p, _)| moved.contains(p))
            .map(|(p, c)| (*p, c.iter().copied().filter(|x| moved.contains(x)).collect()))
            .collect(),
    };
    let mut kept: Vec<Id> = Vec::new();
    for m in &moved {
        for c in clip.hierarchy.children_of(*m) {
            if !moved.contains(c) && !kept.contains(c) {
                kept.push(*c);
            }
        }
        clip.hierarchy.remove_with_children(*m);
    }
    (inner, common, kept)
}

/// The middle of what drawing `d` shows at scene frame `frame`, in its row's space: the box round
/// its layers as they lie; the origin when nothing is drawn.
fn drawing_centre(d: &Drawing, frame: u32, fps: u32) -> Vec2 {
    let local = i64::from(frame) - i64::from(d.start);
    let mut b = None;
    for l in d.layers.iter().filter(|l| !l.is_group()) {
        take_in(&mut b, l.matrix_at(local, fps, false), bounds(l));
    }
    b.map_or(Vec2::ZERO, |[x0, y0, x1, y1]| Vec2::new((x0 + x1) / 2.0, (y0 + y1) / 2.0))
}

/// The middle of what the rows of `blocks` show at scene frame `frame` on the canvas.
fn rows_centre(clip: &Clip, blocks: &[(usize, usize)], frame: u32) -> Option<Vec2> {
    let times = clip.row_times(frame);
    let mut b = None;
    for &(i, end) in blocks {
        for k in i..end {
            let (Some(row), Some(Some(time))) = (clip.layers.get(k), times.get(k)) else { continue };
            let Some(d) = row.drawing_at(time.frame).and_then(|j| row.drawings.get(j)) else { continue };
            let local = i64::from(time.frame) - i64::from(d.start);
            for l in d.layers.iter().filter(|l| !l.is_group()) {
                take_in(&mut b, row.world_at(l, time, local, clip.fps, false), bounds(l));
            }
        }
    }
    b.map(|[x0, y0, x1, y1]| Vec2::new((x0 + x1) / 2.0, (y0 + y1) / 2.0))
}

/// The box round what layer `l` shows, in its own pixels.
fn bounds(l: &DrawingLayer) -> IRect {
    l.content_bounds()
}

/// Whether a layer is told the frame shown: a symbol (its picture is its clip's frame there), a
/// path layer (keys may change what it draws; a change draws it for that frame).
fn per_frame(l: &DrawingLayer) -> bool {
    l.symbol.is_some() || l.path.is_some() || l.text.is_some()
}

/// Gives every symbol layer of the drawings `clip` shows at frame `frame` (from 1) the picture of
/// its clip's frame there, cut to `canvas` (the clip's canvas), with `symbols` the project's
/// symbol clips (`clip` not among them while it is being changed: see [`Project::show_symbols`]);
/// and every keyed path layer its path drawn there.
pub fn show_symbols(
    symbols: &[Symbol],
    clip: &mut Clip,
    frame: u32,
    canvas: (u32, u32),
    pictures: &mut SymbolPictures,
) {
    show_in(symbols, clip, frame, canvas, pictures, &mut vec![clip.id]);
}

fn show_in(
    symbols: &[Symbol],
    clip: &mut Clip,
    frame: u32,
    canvas: (u32, u32),
    pictures: &mut SymbolPictures,
    chain: &mut Vec<Id>,
) {
    if !clip.layers.iter().any(|r| r.video.is_some() || r.drawings.iter().any(|d| d.layers.iter().any(per_frame))) {
        return;
    }
    let times = clip.row_times(frame);
    let rate = clip.rate();
    let by_a_group = clip.layers.iter().any(|r| r.is_group() && bends(&r.effects));
    for (row, time) in clip.layers.iter_mut().zip(times) {
        let Some(time) = time else { continue };
        if let Some(video) = row.video {
            show_video(video, row, time.frame, canvas, pictures);
            continue;
        }
        let Some(d) = row.drawings.iter_mut().find(|d| d.covers(time.frame)) else { continue };
        let local = i64::from(time.frame) - i64::from(d.start);
        pictures.row_bent = by_a_group || bends(&row.effects);
        show_drawing(symbols, rate, canvas, d, local, pictures, chain);
    }
}

/// Whether a perspective or a warp is among `effects` (shown or not).
fn bends(effects: &[Effect]) -> bool {
    effects.iter().any(|e| matches!(e.kind, EffectKind::Perspective(_) | EffectKind::Warp(_)))
}

/// Whether `effects` may show what they are on anywhere but where it lies: spread, bent or carried
/// (the others change its colours, or where it lies as its transform does).
fn spreads(effects: &[Effect]) -> bool {
    effects.iter().any(|e| {
        e.visible
            && matches!(
                e.kind,
                EffectKind::GaussianBlur { .. }
                    | EffectKind::DropShadow { .. }
                    | EffectKind::Stroke { .. }
                    | EffectKind::TurbulentDisplace(_)
                    | EffectKind::Bones(_)
                    | EffectKind::Warp(_)
                    | EffectKind::Mesh(_)
                    | EffectKind::Perspective(_)
            )
    })
}

/// Whether clip `clip` holds a rig of bones on any row, group or layer: it may bend what any other
/// row shows.
fn has_rig(clip: &Clip) -> bool {
    let rig = |list: &[Effect]| list.iter().any(|e| e.visible && matches!(e.kind, EffectKind::Bones(_)));
    clip.layers.iter().any(|r| rig(&r.effects) || r.drawings.iter().any(|d| d.layers.iter().any(|l| rig(&l.effects))))
}

/// The box round what symbol `s`'s clip holds at its frame `frame`, in the clip's pixels, which a
/// perspective's corners and a warp's points on a symbol layer showing it are fractions of: round
/// the box of each layer in the drawings its shown rows have there (hidden layers' too), turned
/// and scaled as the layer is and grown by what the layer's own effects spread it. Empty where it
/// holds nothing (a clip in `chain`, shown inside itself, holds nothing); none where only the frame
/// drawn tells: over its paper, with a video in it, bones, or effects on a group or a row that
/// carry what is in it elsewhere. `inks` keeps the boxes round pictures' ink.
fn held_box(
    symbols: &[Symbol],
    s: &Symbol,
    frame: u32,
    inks: &mut HashMap<u64, IRect>,
    chain: &mut Vec<Id>,
) -> Option<IRect> {
    let clip = &*s.clip;
    if paper_in_symbol(clip, frame).0 || has_rig(clip) {
        return None;
    }
    let (times, rate) = (clip.row_times(frame), clip.rate());
    let mut held = None;
    let mut r = 0;
    while let (Some(row), Some(time)) = (clip.layers.get(r), times.get(r)) {
        let shows = |t: &&RowTime| row.visible && !row.masking.guide && row.shows_on(t.frame);
        let Some(time) = time.as_ref().filter(shows) else {
            // (with what is in it, for a group)
            r = crate::groups::block_end(&clip.layers, r);
            continue;
        };
        r += 1;
        if row.video.is_some() || spreads(&row.effects) {
            return None;
        }
        let Some(d) = row.drawings.iter().find(|d| d.covers(time.frame)) else { continue };
        let local = i64::from(time.frame) - i64::from(d.start);
        for l in &d.layers {
            if l.is_group() {
                if spreads(&l.effects) {
                    return None;
                }
                continue;
            }
            let own = held_layer_box(symbols, l, (local, rate), inks, chain)?;
            if own.is_empty() {
                continue;
            }
            let m = row.world_at(l, time, local, clip.fps, true);
            let effects = crate::effects::drawn_at(&l.effects, local);
            take_in(&mut held, m, crate::effects::render::spread(own, &effects, [m.a, m.b, m.c, m.d]));
        }
    }
    let whole = |v: f32| v.clamp(-1.0e7, 1.0e7) as i32;
    Some(held.map_or(IRect::EMPTY, |[x0, y0, x1, y1]| {
        IRect::new(whole(x0.floor()), whole(y0.floor()), whole(x1.ceil()), whole(y1.ceil()))
    }))
}

/// The box of layer `l`, `local` frames into its drawing in a clip at `rate`, in its own pixels, as
/// [`held_box`] takes it in: a symbol's by its clip there; none where only its picture tells.
fn held_layer_box(
    symbols: &[Symbol],
    l: &DrawingLayer,
    (local, rate): (i64, f64),
    inks: &mut HashMap<u64, IRect>,
    chain: &mut Vec<Id>,
) -> Option<IRect> {
    if let Some(u) = l.symbol.as_ref() {
        let found = symbols.iter().find(|s| s.clip.id == u.clip && !chain.contains(&u.clip));
        let Some(s) = found else { return Some(IRect::EMPTY) };
        let at = u.frame_at(&l.keyframes, local, rate, s.clip.rate(), s.clip.length());
        if let Some((w, h)) = framing(&s.clip, at) {
            return Some(IRect::from_size(w, h));
        }
        chain.push(u.clip);
        let held = held_box(symbols, s, at, inks, chain);
        chain.pop();
        return held;
    }
    if l.draws_at(local) {
        let mut drawn = l.clone();
        drawn.show_at(local);
        return Some(drawn.content_bounds());
    }
    if !l.is_pixel() {
        return Some(l.content_bounds());
    }
    let ink = || *inks.entry(l.pixels.stamp()).or_insert_with(|| l.pixels.content_bounds());
    Some(l.pixels.file_box().unwrap_or_else(ink))
}

/// [`held_box`] of symbol `s` (none: a clip not found) for a symbol layer inside the clips of `chain`
/// showing its frame `at`: none where it holds nothing or is drawn through its camera, too.
fn held_for(
    symbols: &[Symbol],
    s: Option<&Symbol>,
    at: u32,
    pictures: &mut SymbolPictures,
    chain: &[Id],
) -> Option<IRect> {
    let s = s.filter(|s| !chain.contains(&s.clip.id) && framing(&s.clip, at).is_none())?;
    // (the open clip shows nothing inside itself)
    let mut inside = chain.to_vec();
    inside.extend(pictures.open.as_ref().map(|o| o.clip.id));
    inside.push(s.clip.id);
    if pictures.inks.len() > INKS_MOST {
        pictures.inks.clear();
    }
    held_box(symbols, s, at, &mut pictures.inks, &mut inside).filter(|b| !b.is_empty())
}

/// Gives video row `row` (showing video `video`) the picture of its clip's frame `frame` on
/// `canvas`: the movie's picture filling it, nothing past its frames or without the video.
fn show_video(video: Id, row: &mut AnimationLayer, frame: u32, canvas: (u32, u32), pictures: &mut SymbolPictures) {
    let Some(layer) = row.drawings.first_mut().and_then(|d| d.layers.first_mut()) else { return };
    let (picture, exact) = match pictures.videos.iter().find(|v| v.id == video) {
        // (a frame drawn ahead of the one shown takes what is ready: asked for from there too, the
        // decoder went back and forth between the pictures wanted now and those two seconds on)
        Some(v) if pictures.ahead_of_shown && !pictures.wait => v.picture_ready_at(frame, canvas),
        Some(v) => v.picture_at(frame, canvas, pictures.wait),
        None => (Raster::new(canvas.0.max(1), canvas.1.max(1)), true),
    };
    layer.pixels = picture;
    pictures.pending |= !exact;
}

/// Gives the symbol layers of drawing `d`, `local` frames into it in a clip at `rate` on `canvas`,
/// their pictures, and its keyed path layers theirs.
pub(crate) fn show_drawing(
    symbols: &[Symbol],
    rate: f64,
    canvas: (u32, u32),
    d: &mut Drawing,
    local: i64,
    pictures: &mut SymbolPictures,
    chain: &mut Vec<Id>,
) {
    // (the shown clip's own layers, not those of clips drawn inside it)
    let top = chain.len() == 1;
    // (a clip of nothing in the open clip's place: no heap of its own to copy)
    let open = pictures.open.clone();
    // under a perspective or a warp, its own, a group's or the row's: symbols are given the box round
    // what their clips hold
    let bent = std::mem::take(&mut pictures.row_bent) || d.layers.iter().any(|l| bends(&l.effects));
    for l in d.layers.iter_mut() {
        // (a project being read past its memory's limit or its time: the rest drawn when shown)
        if stop_drawing() {
            return;
        }
        show_layer_at(l, local, pictures, top);
        let Some(u) = l.symbol.as_ref() else { continue };
        let found = match open.as_ref() {
            Some(open) if open.clip.id == u.clip => Some(open),
            _ => symbols.iter().find(|s| s.clip.id == u.clip),
        };
        let at = found.map_or(1, |s| u.frame_at(&l.keyframes, local, rate, s.clip.rate(), s.clip.length()));
        let want = (u.clip, at, canvas);
        if pictures.shown.get(&l.id) == Some(&want) && (l.pixels.width(), l.pixels.height()) == canvas {
            // (its frame stays kept while it shows, and takes its share of the frames' budget)
            pictures.touch_frame(u.clip, at);
            pictures.touch_layout(u.clip, at, canvas);
            if let Some(n) = u.nested.as_ref().filter(|_| top) {
                pictures.frame_fits(n, true);
            }
            // (put under a bend since it was given its picture)
            if bent && u.holds.is_none() {
                let holds = held_for(symbols, found, at, pictures, chain);
                if let Some(u) = l.symbol.as_mut() {
                    u.holds = holds;
                }
            }
            continue;
        }
        // made away from the project for what it shows now
        if pictures.only_kept
            && let Some(m) = pictures.ready.remove(&l.id).filter(|m| m.want == want)
        {
            if let Some(n) = m.nested.as_ref().filter(|_| top) {
                pictures.frame_fits(n, true);
            }
            let holds = m.holds.or_else(|| bent.then(|| held_for(symbols, found, at, pictures, chain)).flatten());
            if let Some(u) = l.symbol.as_mut() {
                u.framed = m.framed;
                u.holds = holds;
                u.fills = m.fills;
                u.nested = m.nested;
            }
            l.pixels = m.pixels;
            // drawn with a video's picture still coming: drawn again next time
            if m.pending {
                pictures.pending = true;
                pictures.shown.remove(&l.id);
            } else {
                pictures.shown.insert(l.id, want);
            }
            continue;
        }
        // only what is made already: a frame drawn of its canvas's size (anything else is left)
        if pictures.only_kept {
            let drawn = |pictures: &SymbolPictures, s: &Symbol| {
                pictures.frames.get(&(s.clip.id, at)).is_some_and(|k| (k.pixels.width(), k.pixels.height()) == canvas)
            };
            let kept = match found {
                Some(s) if !chain.contains(&u.clip) && pictures.gpu => {
                    pictures.laid.contains_key(&(s.clip.id, at, canvas)) || drawn(pictures, s)
                }
                Some(s) if !chain.contains(&u.clip) => drawn(pictures, s),
                _ => true,
            };
            if !kept {
                pictures.skipped = true;
                continue;
            }
        }
        let was = std::mem::replace(&mut pictures.pending, false);
        let (picture, nested) = match found {
            Some(s) if !chain.contains(&u.clip) && pictures.gpu => {
                let (picture, nested) = laid_frame_cut(symbols, s, at, canvas, pictures, chain);
                // (the shown clip's layers past the frames' budget: drawn on the processor)
                match nested {
                    Some(n) if top && !pictures.frame_fits(&n, false) => {
                        pictures.past_budget = true;
                        // (giving only what is made: a frame not drawn yet is left for the next pass;
                        // one drawn ahead on a thread is left as it is until that thread has drawn it)
                        let drawn = pictures.kept_cut(s.clip.id, at, canvas).is_some()
                            || pictures
                                .frames
                                .get(&(s.clip.id, at))
                                .is_some_and(|k| (k.pixels.width(), k.pixels.height()) == canvas);
                        if !drawn && (pictures.only_kept || pictures.drawn_ahead) {
                            pictures.pending = was;
                            if pictures.drawn_ahead {
                                pictures.owed.push((s.clip.id, at));
                            } else {
                                pictures.skipped = true;
                            }
                            continue;
                        }
                        (clip_frame_cut(symbols, s, at, canvas, pictures, chain), None)
                    }
                    nested => (picture, nested),
                }
            }
            Some(s) if !chain.contains(&u.clip) => (clip_frame_cut(symbols, s, at, canvas, pictures, chain), None),
            _ => (Raster::new(canvas.0, canvas.1), None),
        };
        let framed = found.and_then(|s| framing(&s.clip, at));
        let fills = found.filter(|s| paper_in_symbol(&s.clip, at).1).map(|s| fill_picture(s.clip.paper_colour_at(at)));
        let holds = if bent { held_for(symbols, found, at, pictures, chain) } else { None };
        if let Some(u) = l.symbol.as_mut() {
            u.framed = framed;
            u.holds = holds;
            u.fills = fills;
            u.nested = nested;
        }
        l.pixels = picture;
        if top && !pictures.only_kept {
            let m = Made {
                want,
                pixels: l.pixels.clone(),
                framed,
                holds,
                fills: l.symbol.as_ref().and_then(|u| u.fills.clone()),
                nested: l.symbol.as_ref().and_then(|u| u.nested.clone()),
                pending: pictures.pending,
            };
            pictures.ready.insert(l.id, m);
        }
        // a picture drawn with a video's picture still coming is drawn again next time; what a
        // layer shows is kept only for the shown clip's own (inside a clip being drawn, the layer
        // is a copy's, its picture let go of with it: what the clip keeps there is still the
        // picture it had)
        if top {
            if pictures.pending {
                pictures.shown.remove(&l.id);
            } else {
                pictures.shown.insert(l.id, want);
            }
        }
        pictures.pending |= was;
    }
}

/// Symbol `s`'s frame `frame` (see [`clip_frame`]) cut to its holder's canvas `canvas` (see
/// [`fitted`]): kept so with the frame, for the next holder of that size showing it.
fn clip_frame_cut(
    symbols: &[Symbol],
    s: &Symbol,
    frame: u32,
    canvas: (u32, u32),
    pictures: &mut SymbolPictures,
    chain: &mut Vec<Id>,
) -> Raster {
    if let Some(cut) = pictures.kept_cut(s.clip.id, frame, canvas) {
        return cut;
    }
    let cut = fitted(clip_frame(symbols, s, frame, pictures, chain), canvas);
    pictures.keep_cut(s.clip.id, frame, canvas, &cut);
    cut
}

/// Symbol `s`'s frame `frame` laid out for the GPU for a holder's canvas `canvas` (see
/// `nested`), with the picture given with it (drawn when read, as [`clip_frame_cut`] draws it):
/// kept so for the next holder of that size showing it.
fn laid_frame_cut(
    symbols: &[Symbol],
    s: &Symbol,
    frame: u32,
    canvas: (u32, u32),
    pictures: &mut SymbolPictures,
    chain: &mut Vec<Id>,
) -> (Raster, Option<Arc<Nested>>) {
    if let Some((nested, picture)) = pictures.kept_layout(s.clip.id, frame, canvas) {
        return (picture, nested);
    }
    let was = std::mem::replace(&mut pictures.pending, false);
    let nested = laid_frame(symbols, s, frame, canvas, pictures, chain);
    let pending = pictures.pending;
    pictures.pending |= was;
    let (w, h) = framing(&s.clip, frame).unwrap_or((s.width.max(1), s.height.max(1)));
    // (reaching past the holder's canvas: a clip larger than it, or pictures past the clip's own)
    let page = IRect::from_size(canvas.0, canvas.1);
    let past = w > canvas.0
        || h > canvas.1
        || nested.as_ref().map_or(framing(&s.clip, frame).is_none(), |n| n.area.intersect(page) != n.area);
    let picture = pictures.drawn_when_read(s.clip.id, frame, canvas, past, chain);
    // (laid out with a video's picture still coming: laid out again next time)
    if !pending {
        pictures.keep_layout(s.clip.id, frame, canvas, nested.clone(), picture.clone());
    }
    (picture, nested)
}

/// Symbol `s`'s frame `frame` laid out (see [`clip_frame`]: its symbol layers laid out in turn, a
/// clip already in `chain` showing nothing), cut to a holder's canvas `holder`; none where its
/// frame isn't drawn at its own size (its picture then shows in its place).
fn laid_frame(
    symbols: &[Symbol],
    s: &Symbol,
    frame: u32,
    holder: (u32, u32),
    pictures: &mut SymbolPictures,
    chain: &mut Vec<Id>,
) -> Option<Arc<Nested>> {
    let canvas = (s.width.max(1), s.height.max(1));
    let (w, h) = framing(&s.clip, frame).unwrap_or(canvas);
    let mut clip = (*s.clip).clone();
    // its paper on its page (or its camera's frame); one filling everything goes under it instead
    let (shows, everywhere) = paper_in_symbol(&s.clip, frame);
    clip.background_visible = shows && !everywhere;
    chain.push(s.clip.id);
    show_in(symbols, &mut clip, frame, canvas, pictures, chain);
    chain.pop();
    let cap = pictures.effect_cap();
    // its effects' pictures: those its frame laid out last made kept where nothing changed
    let mut fx = pictures.effects_of(s.clip.id);
    fx.update(&clip, frame, cap, &pictures.ids);
    let layout = render::nested_layout(&clip, &fx, &mut pictures.redrawn, frame, canvas, w, h);
    pictures.keep_effects(s.clip.id, fx);
    let (paper, items, made) = layout?;
    // (what lies past the holder's canvas shows past it, as far as its pictures reach there)
    let reach = crate::raster::reach_of(holder.0.max(1), holder.1.max(1));
    let size = (w.min(reach.x1.max(1) as u32), h.min(reach.y1.max(1) as u32));
    // (numbered by what it lays alone, not by its frame: frames that show the same, as a character
    // does while nothing in it moves, are one picture to the canvas and to the effects over it)
    Some(Arc::new(Nested::within(s.clip.id, 0, size, frame_bound(s, frame, holder), paper, items, made)))
}

/// Where symbol `s`'s frame `frame` shows in a holder of canvas `holder` (from its top left, its
/// pixels unscaled): through a camera, the camera's frame; without one, past its canvas too (its
/// layers lay straight into the holder, uncut), as far as a picture of its canvas and one of the
/// holder's reach (see [`Raster::reach`]) — never more than the most a picture may hold, and only
/// where its pictures lie.
fn frame_bound(s: &Symbol, frame: u32, holder: (u32, u32)) -> IRect {
    let reach = crate::raster::reach_of(holder.0.max(1), holder.1.max(1));
    match framing(&s.clip, frame) {
        Some((w, h)) => IRect::from_size(w, h).intersect(reach),
        None => crate::raster::reach_of(s.width.max(1), s.height.max(1)).intersect(reach),
    }
}

impl SymbolPictures {
    /// Marks clip `clip`'s frame `frame` laid out for `canvas`, if kept, as used by this pass.
    fn touch_layout(&mut self, clip: Id, frame: u32, canvas: (u32, u32)) {
        let pass = self.pass;
        if let Some(k) = self.laid.get_mut(&(clip, frame, canvas)) {
            k.used = pass;
        }
    }

    /// The picture of clip `clip`'s frame `frame` made a holder's canvas `canvas`'s size (inside
    /// the clips of `chain`; `past`: larger than it, reaching past it), drawn the first time it is
    /// read (see [`Raster::drawn_when_read`]).
    fn drawn_when_read(&self, clip: Id, frame: u32, canvas: (u32, u32), past: bool, chain: &[Id]) -> Raster {
        let Some(src) = self.sources.clone() else { return Raster::new(canvas.0, canvas.1) };
        let chain = chain.to_vec();
        Raster::drawn_when_read(canvas.0, canvas.1, past, Arc::new(move |_, _| src.draw(clip, frame, canvas, &chain)))
    }
}

impl Sources {
    /// Clip `clip`'s frame `frame` drawn and cut to `canvas`, as [`clip_frame_cut`] draws it for a
    /// symbol layer inside the clips of `chain`.
    fn draw(&self, clip: Id, frame: u32, canvas: (u32, u32), chain: &[Id]) -> Raster {
        self.draw_counting(clip, frame, canvas, chain).0
    }

    /// As [`Sources::draw`], with the most bytes of clip frames it kept at once on the way.
    fn draw_counting(&self, clip: Id, frame: u32, canvas: (u32, u32), chain: &[Id]) -> (Raster, u64) {
        // (the frames on the way kept within its budget: each goes to its holder as a copy)
        let mut pictures = SymbolPictures {
            ids: self.ids.clone(),
            videos: self.videos.clone(),
            wait: true,
            open: self.open.clone(),
            effect_cap: Some(self.effect_cap),
            most: Some(self.most),
            ..SymbolPictures::default()
        };
        let found = match self.open.as_ref() {
            Some(open) if open.clip.id == clip => Some(open),
            _ => self.symbols.iter().find(|s| s.clip.id == clip),
        };
        let picture = match found {
            Some(s) if !chain.contains(&clip) => {
                clip_frame_cut(&self.symbols, s, frame, canvas, &mut pictures, &mut chain.to_vec())
            }
            _ => Raster::new(canvas.0, canvas.1),
        };
        (picture, pictures.frames_peak)
    }
}

/// The packed pictures the frames laid out for the symbol layers `clip` shows at frame `frame`
/// lay, unpacked now on the workers (the frame shows whole: as drawing them would).
fn unpack_laid(clip: &Clip, frame: u32, mark: bool) {
    let mut packed = Vec::new();
    let mut seen = HashSet::new();
    for (row, time) in clip.layers.iter().zip(clip.row_times(frame)) {
        let Some(time) = time else { continue };
        let Some(d) = row.drawings.iter().find(|d| d.covers(time.frame)) else { continue };
        for n in d.layers.iter().filter_map(|l| l.symbol.as_ref().and_then(|u| u.nested.as_ref())) {
            n.packed_marking(&mut packed, &mut seen, mark);
        }
    }
    crate::unpack::unpack_now(packed);
}

/// Layer `l`, `local` frames into its drawing, shows its keyed path or text there: drawn away from
/// the project already, or now (unless only pictures made already are given: then left). A layer
/// of the shown clip itself (`top`) drawn now is kept for [`SymbolPictures::take_made`].
fn show_layer_at(l: &mut DrawingLayer, local: i64, pictures: &mut SymbolPictures, top: bool) {
    if pictures.only_kept && l.draws_at(local) {
        if let Some((_, pixels)) = pictures.drawn.remove(&l.id).filter(|(at, _)| *at == local) {
            l.take_drawn(local, pixels);
        } else {
            pictures.skipped = true;
        }
        return;
    }
    if l.show_at(local) && top && !pictures.only_kept {
        pictures.drawn.insert(l.id, (local, l.pixels.clone()));
    }
}

/// Gives the symbol layers of every drawing of `clip` the picture of their drawing's first frame.
fn show_first_frames(symbols: &[Symbol], clip: &mut Clip, canvas: (u32, u32), pictures: &mut SymbolPictures) {
    let (rate, id) = (clip.rate(), clip.id);
    for row in clip.layers.iter_mut().filter(|r| r.video.is_some()) {
        if let Some(video) = row.video {
            show_video(video, row, 1, canvas, pictures);
        }
    }
    for d in clip.layers.iter_mut().filter(|r| r.video.is_none()).flat_map(|r| r.drawings.iter_mut()) {
        if stop_drawing() {
            return;
        }
        if d.layers.iter().any(per_frame) {
            show_drawing(symbols, rate, canvas, d, 0, pictures, &mut vec![id]);
        }
    }
}

/// The size of the camera clip `clip` is drawn through at its frame `frame`, if it has one.
fn framing(clip: &Clip, frame: u32) -> Option<(u32, u32)> {
    clip.camera_at(frame).map(|(cam, _)| (cam.width.max(1), cam.height.max(1)))
}

/// Symbol `s`'s frame `frame` drawn over nothing in its own pixels (its symbol layers showing their
/// frames there; a clip already in `chain` shows nothing); through its camera when it has one, at
/// the camera's resolution.
fn clip_frame(
    symbols: &[Symbol],
    s: &Symbol,
    frame: u32,
    pictures: &mut SymbolPictures,
    chain: &mut Vec<Id>,
) -> Raster {
    if let Some(r) = pictures.kept_frame(s.clip.id, frame) {
        return r;
    }
    let canvas = (s.width.max(1), s.height.max(1));
    if stop_drawing() {
        pictures.pending = true;
        return Raster::new(canvas.0, canvas.1);
    }
    let (w, h) = framing(&s.clip, frame).unwrap_or(canvas);
    let mut clip = (*s.clip).clone();
    // its paper on its page (or its camera's frame); one filling everything goes under it instead
    let (shows, everywhere) = paper_in_symbol(&s.clip, frame);
    clip.background_visible = shows && !everywhere;
    // its own pictures there unpacked on the workers while what it holds is drawn, then waited for
    let packed = packed_at(&clip, frame);
    crate::unpack::unpack_soon(packed.clone(), true);
    chain.push(s.clip.id);
    let was = std::mem::replace(&mut pictures.pending, false);
    show_in(symbols, &mut clip, frame, canvas, pictures, chain);
    chain.pop();
    crate::unpack::unpack_now(packed);
    let pending = pictures.pending;
    pictures.pending |= was;
    let cap = pictures.effect_cap();
    let mut fx = pictures.effects_of(s.clip.id);
    let r = render::frame_picture_with(&clip, &mut fx, &pictures.ids, frame, canvas, w, h, cap);
    pictures.keep_effects(s.clip.id, fx);
    if pending {
        return r;
    }
    pictures.keep_frame(s.clip.id, frame, r.clone());
    r
}

/// The pictures of `clip`'s layers showing at its frame `frame` still packed.
fn packed_at(clip: &Clip, frame: u32) -> Vec<std::sync::Arc<crate::raster::Packed>> {
    let mut out = Vec::new();
    for (row, time) in clip.layers.iter().zip(clip.row_times(frame)) {
        let Some(time) = time else { continue };
        let Some(d) = row.drawings.iter().find(|d| d.covers(time.frame)) else { continue };
        out.extend(d.layers.iter().filter_map(|l| l.pixels.packed_part()).filter(|p| !p.is_unpacked()));
    }
    out
}

/// `picture` made `canvas`'s size: what lies in it from the top left, unscaled; what lies past
/// `canvas` (a clip larger than its holder's canvas, shrunk to fit there) kept past its edges as
/// far as a picture reaches there ([`Raster::reach`]), as a layer moved past the page keeps it.
/// Tile by tile: a tile wholly inside both is shared, the others' parts copied.
fn fitted(picture: Raster, canvas: (u32, u32)) -> Raster {
    if (picture.width(), picture.height()) == canvas {
        return picture;
    }
    let mut out = Raster::new(canvas.0, canvas.1);
    if picture.has_beyond() {
        if let Some((r, bytes)) = picture.cropped() {
            out.paste_any(r.x0, r.y0, r.width(), r.height(), &bytes);
        }
        return out;
    }
    let ink = picture.content_bounds().intersect(out.reach());
    if ink.is_empty() {
        return out;
    }
    let page = out.bounds();
    let t = crate::raster::TILE;
    let row = (t * 4) as usize;
    let (cols, rows) = picture.grid();
    // the parts of tiles the page's edge cuts through or that lie past it
    let mut past = Vec::new();
    for ty in 0..rows {
        for tx in 0..cols {
            let Some(tile) = picture.tile(tx, ty) else { continue };
            let (ox, oy) = ((tx * t) as i32, (ty * t) as i32);
            let whole = IRect::new(ox, oy, ox + t as i32, oy + t as i32);
            let part = whole.intersect(ink);
            if part.is_empty() {
                continue;
            }
            if whole.intersect(page) != whole {
                past.push(part);
                continue;
            }
            if part == whole {
                out.set_tile(tx, ty, Some(tile));
                continue;
            }
            let Some(d) = out.tile_mut(tx, ty) else { continue };
            let (from, len) = ((part.x0 - ox) as usize * 4, part.width() as usize * 4);
            for y in part.y0..part.y1 {
                let at = (y - oy) as usize * row + from;
                if let (Some(d), Some(s)) = (d.px.get_mut(at..at + len), tile.px.get(at..at + len)) {
                    d.copy_from_slice(s);
                }
            }
        }
    }
    for part in past {
        let bytes = picture.read_rect_any(part);
        out.paste_any(part.x0, part.y0, part.width(), part.height(), &bytes);
    }
    out.drop_clear_tiles();
    out
}

impl Project {
    /// Gives every symbol layer showing at frame `frame` of scene `scene` (or, with `symbol`, of
    /// that symbol clip) the picture of its clip's frame there.
    pub fn show_symbols(&mut self, scene: usize, symbol: Option<Id>, frame: u32, pictures: &mut SymbolPictures) {
        self.prepare_pass(pictures);
        let unpack = pictures.gpu && !pictures.only_kept;
        match symbol {
            None => {
                let canvas = (self.width, self.height);
                let Project { scenes, symbols, .. } = self;
                if let Some(clip) = scenes.get_mut(scene) {
                    show_symbols(symbols, clip, frame, canvas, pictures);
                    if unpack {
                        unpack_laid(clip, frame, !pictures.ahead_of_shown);
                    }
                }
            }
            Some(id) => {
                if let Some(clip) = self.open_symbol_shown(id, frame, pictures)
                    && let Some(s) = self.symbol_mut(id)
                {
                    if unpack {
                        unpack_laid(&clip, frame, !pictures.ahead_of_shown);
                    }
                    s.clip = clip.into();
                }
            }
        }
    }

    /// [`Project::show_symbols`] on a copy of the project drawn away from it, whose pictures are
    /// given back by [`SymbolPictures::take_made`]: an open symbol clip's own layers are left as
    /// they are, so its symbols' list (shared with the project's) is only read, never copied.
    pub fn make_symbols(&mut self, scene: usize, symbol: Option<Id>, frame: u32, pictures: &mut SymbolPictures) {
        match symbol {
            None => self.show_symbols(scene, None, frame, pictures),
            Some(id) => {
                self.prepare_pass(pictures);
                if let Some(clip) = self.open_symbol_shown(id, frame, pictures)
                    && pictures.gpu
                {
                    unpack_laid(&clip, frame, !pictures.ahead_of_shown);
                }
            }
        }
    }

    /// Draws on the processor the frames `owed` names (by clip and frame: those the last pass of
    /// `pictures` left owed, see [`SymbolPictures::owed`]) for the shown clip (scene `scene`, or
    /// symbol clip `symbol` open), as that pass would have drawn them had it not left them (the
    /// symbols inside them laid out, their pictures drawn when read and kept with their layouts),
    /// one after another, and keeps them in `pictures` as that pass would have (the frames inside
    /// them not among them: a frame drawn whole by the canvas keeps only its own). Videos' pictures
    /// are decoded at once. What was called off part way (see [`drawn_until_called_off`]) isn't
    /// kept.
    pub fn draw_owed(&self, scene: usize, symbol: Option<Id>, owed: &[(Id, u32)], pictures: &mut SymbolPictures) {
        let (shown, canvas, open) = match symbol {
            Some(id) => {
                let Some(s) = self.symbol(id) else { return };
                let open = Symbol { clip: empty_clip(id).into(), width: s.width, height: s.height };
                (id, (s.width, s.height), Some(open))
            }
            None => {
                let Some(c) = self.scenes.get(scene) else { return };
                (c.id, (self.width, self.height), None)
            }
        };
        let mut owed: Vec<(Id, u32)> = owed.to_vec();
        owed.sort_unstable();
        owed.dedup();
        // (as the pass had it: the open clip shows as nothing inside itself, its frames and its
        // holders' neither taken from those kept nor kept)
        let fresh = open.as_ref().map(|o| with_holders(&self.symbols, &HashSet::from([o.clip.id])));
        let was_open = std::mem::replace(&mut pictures.open, open);
        let was_fresh = fresh.map(|f| std::mem::replace(&mut pictures.fresh_for, f));
        let was_wait = std::mem::replace(&mut pictures.wait, true);
        let was_pending = std::mem::replace(&mut pictures.pending, false);
        // (what the pictures given with the layouts are drawn from, the open clip standing in)
        if pictures.gpu {
            pictures.sources = Some(self.sources(pictures.open.clone(), pictures.effect_cap()));
        }
        for (clip, at) in owed {
            let found = match pictures.open.as_ref() {
                Some(o) if o.clip.id == clip => None,
                _ => self.symbols.iter().find(|s| s.clip.id == clip),
            };
            if let Some(s) = found {
                clip_frame_cut(&self.symbols, s, at, canvas, pictures, &mut vec![shown]);
            }
        }
        pictures.open = was_open;
        if let Some(f) = was_fresh {
            pictures.fresh_for = f;
        }
        pictures.wait = was_wait;
        pictures.pending |= was_pending;
    }

    /// What a pass starts with: the file's ids and videos as the project has them; one making
    /// pictures keeps those it gives the shown clip (see `take_made`), and starts with the frames
    /// kept trimmed (a pass giving only what is made reads them as they are).
    fn prepare_pass(&self, pictures: &mut SymbolPictures) {
        if pictures.ids != self.file {
            pictures.ids = self.file.clone();
        }
        pictures.videos.clone_from(&self.videos);
        pictures.wait = false;
        pictures.pending = false;
        pictures.frames_taken = 0;
        pictures.frames_counted.clear();
        pictures.owed.clear();
        pictures.past_budget = false;
        if !pictures.only_kept {
            pictures.trim_frames();
            pictures.trim_layouts();
            pictures.trim_effects();
            pictures.pass += 1;
            pictures.ready.clear();
            pictures.drawn.clear();
            pictures.given = false;
            pictures.sources = pictures.gpu.then(|| self.sources(None, pictures.effect_cap()));
        }
    }

    /// What pictures given with layouts are drawn from (see [`Sources`]), the open symbol clip
    /// standing in as `open`, effects inside clips worked on within `effect_cap` pixels a side.
    fn sources(&self, open: Option<Symbol>, effect_cap: u32) -> Arc<Sources> {
        Arc::new(Sources {
            symbols: self.symbols.clone(),
            ids: self.file.clone(),
            videos: self.videos.clone(),
            open,
            effect_cap,
            most: DRAWN_WHEN_READ_MOST,
        })
    }

    /// Symbol clip `id` (open), a copy of it with its symbol layers given their pictures at
    /// `frame`: inside itself it shows nothing (a symbol layer showing it finds a clip of nothing in
    /// its place, as when it was taken out while it changed).
    fn open_symbol_shown(&self, id: Id, frame: u32, pictures: &mut SymbolPictures) -> Option<Clip> {
        let s = self.symbol(id)?;
        let canvas = (s.width, s.height);
        let mut clip = (*s.clip).clone();
        pictures.open = Some(Symbol { clip: empty_clip(id).into(), width: s.width, height: s.height });
        // (the frames of it and of the clips holding it show it otherwise inside it)
        pictures.fresh_for = with_holders(&self.symbols, &HashSet::from([id]));
        if pictures.gpu && !pictures.only_kept {
            pictures.sources = Some(self.sources(pictures.open.clone(), pictures.effect_cap()));
        }
        show_symbols(&self.symbols, &mut clip, frame, canvas, pictures);
        pictures.open = None;
        pictures.fresh_for.clear();
        Some(clip)
    }

    /// [`Project::show_symbols`] giving only pictures made already (by [`SymbolPictures::take_made`]
    /// or before): quick, for while the project is held. Whether every picture it wanted was there
    /// (else those are left as they were).
    pub fn show_kept_symbols(
        &mut self,
        scene: usize,
        symbol: Option<Id>,
        frame: u32,
        pictures: &mut SymbolPictures,
    ) -> bool {
        if !std::mem::replace(&mut pictures.given, false) {
            pictures.ready.clear();
            pictures.drawn.clear();
        }
        pictures.only_kept = true;
        pictures.skipped = false;
        self.show_symbols(scene, symbol, frame, pictures);
        pictures.only_kept = false;
        pictures.ready.clear();
        pictures.drawn.clear();
        !pictures.skipped
    }

    /// Gives every symbol layer of every drawing in the project the picture of its drawing's first
    /// frame (as a project is read), as far as the memory's limit (see
    /// [`crate::memory::over_limit`]) and [`FIRST_PICTURES_TIME`] allow: past either the rest are
    /// left clear, each drawn when its frame is shown.
    pub fn show_every_symbol(&mut self) {
        self.show_every_symbol_within(FIRST_PICTURES_TIME);
    }

    /// As [`Project::show_every_symbol`], within `time`.
    pub fn show_every_symbol_within(&mut self, time: Duration) {
        UNTIL.with(|u| u.set(Some(Instant::now().checked_add(time).unwrap_or_else(Instant::now))));
        self.show_first_pictures();
        UNTIL.with(|u| u.set(None));
    }

    fn show_first_pictures(&mut self) {
        let mut pictures = SymbolPictures::of(&self.file);
        let canvas = (self.width, self.height);
        let Project { scenes, symbols, .. } = self;
        for clip in scenes.iter_mut() {
            show_first_frames(symbols, clip, canvas, &mut pictures);
        }
        for i in 0..self.symbols.len() {
            if stop_drawing() {
                break;
            }
            let Some(s) = self.symbols.get_mut(i) else { continue };
            let canvas = (s.width, s.height);
            let id = s.clip.id;
            let mut clip = std::mem::replace(&mut s.clip, empty_clip(id).into()).into_clip();
            show_first_frames(&self.symbols, &mut clip, canvas, &mut pictures);
            if let Some(s) = self.symbols.get_mut(i) {
                s.clip = clip.into();
            }
        }
    }

    /// No pictures made yet, videos' pictures decoded at once where they aren't ready (to draw a
    /// frame that must show everything: exports, thumbnails).
    pub fn waiting_pictures(&self) -> SymbolPictures {
        SymbolPictures { videos: self.videos.clone(), wait: true, ..SymbolPictures::of(&self.file) }
    }

    /// A copy of `clip` (on `canvas`) with its symbol layers showing frame `frame`, to draw.
    pub fn with_symbols_at(&self, clip: &Clip, frame: u32, canvas: (u32, u32)) -> Clip {
        let mut c = clip.clone();
        show_symbols(&self.symbols, &mut c, frame, canvas, &mut self.waiting_pictures());
        c
    }

    /// As [`Project::with_symbols_at`], the frames drawn on the way taken from and kept in
    /// `pictures` (drawn on the processor; videos' pictures decoded at once), so that drawing
    /// another frame (or the same again) draws only what isn't kept there.
    pub fn with_symbols_kept(
        &self,
        clip: &Clip,
        frame: u32,
        canvas: (u32, u32),
        pictures: &mut SymbolPictures,
    ) -> Clip {
        pictures.gpu = false;
        self.prepare_pass(pictures);
        pictures.wait = true;
        let mut c = clip.clone();
        show_symbols(&self.symbols, &mut c, frame, canvas, pictures);
        c
    }

    /// As [`Project::with_symbols_at`], the frames drawn on the way kept within `bytes` (a
    /// thumbnail made on a device short of memory).
    pub fn with_symbols_within(&self, clip: &Clip, frame: u32, canvas: (u32, u32), bytes: u64) -> Clip {
        let mut c = clip.clone();
        show_symbols(&self.symbols, &mut c, frame, canvas, &mut self.waiting_pictures().within(bytes));
        c
    }

    /// Symbol clip `id`'s frame `frame` drawn over nothing in its own pixels.
    pub fn symbol_picture(&self, id: Id, frame: u32) -> Option<Raster> {
        let s = self.symbol(id)?;
        Some(clip_frame(&self.symbols, s, frame, &mut self.waiting_pictures(), &mut Vec::new()))
    }

    /// Every symbol clip `clip` holds symbol layers of, and those they hold, in turn (each once).
    pub fn symbols_in(&self, clip: &Clip) -> Vec<Id> {
        self.symbols_from(uses(clip))
    }

    /// As [`Project::symbols_in`], symbol layer `except` left out (a symbol entered through it).
    pub fn symbols_in_except(&self, clip: &Clip, except: Id) -> Vec<Id> {
        let top = clip
            .layers
            .iter()
            .flat_map(|r| &r.drawings)
            .flat_map(|d| &d.layers)
            .filter(|l| l.id != except)
            .filter_map(|l| l.symbol.as_ref().map(|u| u.clip))
            .collect();
        self.symbols_from(top)
    }

    /// The clips `pending` names and those they hold, in turn (each once).
    fn symbols_from(&self, mut pending: Vec<Id>) -> Vec<Id> {
        let mut out = Vec::new();
        while let Some(id) = pending.pop() {
            if out.contains(&id) {
                continue;
            }
            out.push(id);
            if let Some(s) = self.symbol(id) {
                pending.extend(uses(&s.clip));
            }
        }
        out
    }

    /// [`Project::show_symbols`] for an export, on `clip`: a copy of one of the project's scenes
    /// kept by the caller and given each frame in turn (as the project's own would be), with
    /// `pictures` kept alongside it, so a symbol's frames drawn for one frame serve the next;
    /// videos' pictures decoded at once where they aren't ready (an export shows everything).
    pub fn show_symbols_for_export(&self, clip: &mut Clip, frame: u32, pictures: &mut SymbolPictures) {
        self.prepare_pass(pictures);
        pictures.wait = true;
        show_symbols(&self.symbols, clip, frame, (self.width, self.height), pictures);
    }
}

/// The clips `ids` names and every clip of `symbols` holding one of them: a symbol layer of it
/// showing one, or showing a clip that holds one, in turn.
pub fn with_holders(symbols: &[Symbol], ids: &HashSet<Id>) -> HashSet<Id> {
    let mut held_by: HashMap<Id, Vec<Id>> = HashMap::new();
    for s in symbols {
        for u in uses(&s.clip) {
            held_by.entry(u).or_default().push(s.clip.id);
        }
    }
    let mut out = ids.clone();
    let mut todo: Vec<Id> = ids.iter().copied().collect();
    while let Some(id) = todo.pop() {
        for &h in held_by.get(&id).into_iter().flatten() {
            if out.insert(h) {
                todo.push(h);
            }
        }
    }
    out
}

/// The clips the symbol layers of `clip` show.
fn uses(clip: &Clip) -> Vec<Id> {
    clip.layers
        .iter()
        .flat_map(|r| &r.drawings)
        .flat_map(|d| &d.layers)
        .filter_map(|l| l.symbol.as_ref().map(|u| u.clip))
        .collect()
}

/// A clip holding nothing, standing in for one taken out.
fn empty_clip(id: Id) -> Clip {
    Clip {
        id,
        name: String::new(),
        fps: crate::project::DEFAULT_FPS,
        layers: Vec::new(),
        background: Rgba::WHITE,
        background_visible: false,
        background_infinite: false,
        background_in_symbols: false,
        paper: Default::default(),
        thumbnail_frame: 1,
        hierarchy: Default::default(),
        markers: Vec::new(),
        exact_fps: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::easing::Easing;
    use crate::keyframes::{Channel, INT, Key};

    /// A symbol's frame made another canvas's size tile by tile has what pasting its painted part
    /// did, what lies past that canvas kept past it: canvases smaller, larger and of other shapes,
    /// pictures painted at their edges, across tiles, with clear pixels holding colour; a tile
    /// wholly inside both is shared.
    #[test]
    fn a_frame_cut_to_a_canvas_by_tiles_is_as_its_painted_part_pasted() {
        let old = |picture: &Raster, canvas: (u32, u32)| {
            if (picture.width(), picture.height()) == canvas {
                return picture.clone();
            }
            let mut out = Raster::new(canvas.0, canvas.1);
            if let Some((r, bytes)) = picture.cropped() {
                out.paste_any(r.x0, r.y0, r.width(), r.height(), &bytes);
            }
            out
        };
        let mut seed = 11u32;
        let mut next = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed >> 8
        };
        for (w, h) in [(200, 150), (130, 64), (64, 64), (333, 97)] {
            let mut picture = Raster::new(w, h);
            for _ in 0..6 {
                let (x, y) = ((next() % w) as i32, (next() % h) as i32);
                let (pw, ph) = (next() % 90 + 1, next() % 70 + 1);
                let a = (next() % 256) as u8;
                let px = if next() % 4 == 0 { [7, 3, 1, 0] } else { [a / 2, a / 3, a, a] };
                picture.paste(x, y, pw, ph, &px.repeat((pw * ph) as usize));
            }
            for canvas in [(w, h), (w / 2, h), (w + 70, h + 3), (64, 200), (w, h / 3 + 1), (1, 1)] {
                let new = fitted(picture.clone(), canvas);
                let want = old(&picture, canvas);
                assert_eq!((new.width(), new.height()), canvas);
                assert_eq!(new.read_rect(new.bounds()), want.read_rect(want.bounds()), "{w}×{h} to {canvas:?}");
                // past the canvas too: the whole picture there
                let all = picture.bounds().union(new.bounds());
                assert_eq!(new.read_rect_any(all), want.read_rect_any(all), "{w}×{h} to {canvas:?}");
                // (the picture whole there, but for clear pixels' colour)
                let shown = |v: Vec<u8>| {
                    v.chunks(4)
                        .flat_map(|p| if p.get(3) == Some(&0) { [0; 4].to_vec() } else { p.to_vec() })
                        .collect::<Vec<u8>>()
                };
                assert_eq!(shown(new.read_rect_any(picture.bounds())), shown(picture.read_rect(picture.bounds())));
                let (cols, rows) = new.grid();
                for ty in 0..rows {
                    for tx in 0..cols {
                        assert_eq!(new.tile(tx, ty).is_some(), want.tile(tx, ty).is_some(), "{w}×{h} to {canvas:?}");
                    }
                }
            }
        }
        // inside both: the frame's own tile
        let mut p = Raster::new(200, 200);
        p.paste(0, 0, 128, 128, &[9, 9, 9, 255].repeat(128 * 128));
        let cut = fitted(p.clone(), (150, 300));
        assert!(std::sync::Arc::ptr_eq(&cut.tile(1, 1).unwrap(), &p.tile(1, 1).unwrap()));
    }

    fn keyed(keys: &[(i64, i64, EaseKind)]) -> Keyframes {
        let mut c = Channel::new(TIME, INT);
        c.keys = keys
            .iter()
            .map(|&(frame, v, kind)| Key {
                frame,
                value: KeyValue::Int(v),
                easing: Easing { kind, ..Easing::default() },
            })
            .collect();
        Keyframes { channels: vec![c] }
    }

    #[test]
    fn a_symbol_runs_from_its_time_and_loops_round_or_back_and_forth() {
        let none = Keyframes::default();
        let mut u = SymbolUse::new(1);
        let frames = |u: &SymbolUse, n: i64, last: u32| {
            (0..n).map(|k| u.frame_at(&none, k, 24.0, 24.0, last)).collect::<Vec<_>>()
        };
        assert_eq!(frames(&u, 9, 8), [1, 2, 3, 4, 5, 6, 7, 8, 1]);
        u.time = 5;
        assert_eq!(frames(&u, 5, 8), [5, 6, 7, 8, 1]);
        u.time = 1;
        u.mode = LoopMode::Boomerang;
        assert_eq!(frames(&u, 8, 4), [1, 2, 3, 4, 3, 2, 1, 2]);
        u.time = 3;
        u.mode = LoopMode::Normal;
        assert_eq!(frames(&u, 8, 4), [3, 4, 1, 2, 3, 4, 1, 2]);
        // without the loop it runs on past the clip's end (frames with nothing on them)
        u.looping = false;
        assert_eq!(frames(&u, 4, 4), [3, 4, 5, 6]);
        // a clip at 12 frames a second in a scene at 24: each of its frames shown twice
        let u = SymbolUse::new(1);
        assert_eq!((0..5).map(|k| u.frame_at(&none, k, 24.0, 12.0, 8)).collect::<Vec<_>>(), [1, 1, 2, 2, 3]);
        let slow = SymbolUse { own_rate: false, ..u };
        assert_eq!((0..3).map(|k| slow.frame_at(&none, k, 24.0, 12.0, 8)).collect::<Vec<_>>(), [1, 2, 3]);
    }

    #[test]
    fn time_keys_tween_whole_frames_then_play_on_unless_held() {
        let u = SymbolUse::new(1);
        let keys = keyed(&[(0, 1, EaseKind::Linear), (3, 4, EaseKind::Linear)]);
        let at = |k: &Keyframes, f: i64| u.frame_at(k, f, 24.0, 24.0, 20);
        assert_eq!((0..7).map(|f| at(&keys, f)).collect::<Vec<_>>(), [1, 2, 3, 4, 5, 6, 7]);
        let held = keyed(&[(0, 1, EaseKind::Linear), (3, 4, EaseKind::Hold)]);
        assert_eq!((3..6).map(|f| at(&held, f)).collect::<Vec<_>>(), [4, 4, 4]);
        // before the first key: its value; keyed below 1: the first frame
        let late = keyed(&[(1, 0, EaseKind::Linear), (4, 3, EaseKind::Linear)]);
        assert_eq!((0..5).map(|f| at(&late, f)).collect::<Vec<_>>(), [1, 1, 1, 2, 3]);
    }

    /// The loop modes a symbol can have: Don't Loop, Normal, Boomerang.
    fn loop_modes() -> [SymbolUse; 3] {
        let u = SymbolUse::new(1);
        [SymbolUse { looping: false, ..u.clone() }, u.clone(), SymbolUse { mode: LoopMode::Boomerang, ..u }]
    }

    #[test]
    fn a_looping_time_key_brings_its_stretch_round_again_in_every_loop_mode() {
        // a looped marker over frames 1 to 8 of a 34-frame clip, picked at the drawing's third
        // frame with a key from before at its first: 1 to 8 from there, round and round to the
        // drawing's end (it ran on to 9, 10, … before, and the Time card read 1 to 8)
        let mut keys = keyed(&[(0, 9, EaseKind::Hold)]);
        let marker = crate::markers::FrameMarker { end: 8, looped: true, ..crate::markers::FrameMarker::at(1) };
        crate::markers::pick(&mut keys, 2, &marker);
        let c = keys.channel(TIME).unwrap();
        assert_eq!(
            c.keys.iter().map(|k| (k.frame, k.easing.kind)).collect::<Vec<_>>(),
            [(0, EaseKind::Hold), (2, EaseKind::Linear), (9, EaseKind::Loop)]
        );
        assert!(c.repeats());
        let shown: Vec<u32> = [9, 9].into_iter().chain((0..29).map(|j| 1 + j % 8)).collect();
        for u in loop_modes() {
            // at the scene's rate, at half and twice it, and with the clip's own rate off
            for (parent, own_rate) in [(12.0, true), (24.0, true), (6.0, true), (24.0, false)] {
                let u = SymbolUse { own_rate, ..u.clone() };
                let got: Vec<u32> = (0..31).map(|f| u.frame_at(&keys, f, parent, 12.0, 34)).collect();
                assert_eq!(got, shown, "looping {} {:?}, in {parent} fps, own rate {own_rate}", u.looping, u.mode);
                // between frames (what sound asks for): the whole frame it is in
                assert_eq!(u.time_at(&keys, 11.5, parent, 12.0, 34), 2.0);
            }
        }
        // the marker not looped: its last frame held
        let mut held = keyed(&[(0, 9, EaseKind::Hold)]);
        crate::markers::pick(&mut held, 2, &crate::markers::FrameMarker { looped: false, ..marker });
        for u in loop_modes() {
            let got: Vec<u32> = (0..14).map(|f| u.frame_at(&held, f, 12.0, 12.0, 34)).collect();
            assert_eq!(got, [9, 9, 1, 2, 3, 4, 5, 6, 7, 8, 8, 8, 8, 8]);
        }
    }

    #[test]
    fn a_looped_marker_of_any_length_plays_each_of_its_frames_once_a_round() {
        for n in 2..=60u32 {
            for start in [1, 5, 23] {
                let mut keys = Keyframes::default();
                let m = crate::markers::FrameMarker {
                    end: start + n,
                    looped: true,
                    ..crate::markers::FrameMarker::at(start)
                };
                crate::markers::pick(&mut keys, 4, &m);
                for u in loop_modes() {
                    let got: Vec<u32> =
                        (4..4 + 3 * i64::from(n + 1)).map(|f| u.frame_at(&keys, f, 24.0, 24.0, 90)).collect();
                    let want: Vec<u32> = (0..3 * (n + 1)).map(|j| start + j % (n + 1)).collect();
                    assert_eq!(got, want, "frames {start} to {}", start + n);
                }
            }
        }
    }

    #[test]
    fn past_the_last_time_key_the_loop_mode_decides_and_a_looping_key_before_it_stops_there() {
        // 3 4 5 looped over until the key at the eighth frame; from that one the clip plays on:
        // past its end (12 frames) without a loop, round from 1, or back from 12
        let mut keys = keyed(&[(0, 3, EaseKind::Linear), (2, 5, EaseKind::Loop), (7, 10, EaseKind::Linear)]);
        assert!(!keys.channel(TIME).unwrap().repeats());
        let shown =
            |u: &SymbolUse, k: &Keyframes| (0..12).map(|f| u.frame_at(k, f, 24.0, 24.0, 12)).collect::<Vec<_>>();
        let [off, normal, boomerang] = loop_modes();
        assert_eq!(shown(&off, &keys), [3, 4, 5, 3, 4, 5, 3, 10, 11, 12, 13, 14]);
        assert_eq!(shown(&normal, &keys), [3, 4, 5, 3, 4, 5, 3, 10, 11, 12, 1, 2]);
        assert_eq!(shown(&boomerang, &keys), [3, 4, 5, 3, 4, 5, 3, 10, 11, 12, 11, 10]);
        // the last key held: its frame stays in every mode
        keys.channels[0].keys[2].easing = Easing::new(EaseKind::Hold);
        for u in loop_modes() {
            assert_eq!(shown(&u, &keys), [3, 4, 5, 3, 4, 5, 3, 10, 10, 10, 10, 10]);
        }
        // a looping key with none before it, or one that reaches back over none, has nothing to
        // bring round: the clip plays on from it like any other last key
        let alone = keyed(&[(2, 4, EaseKind::Loop)]);
        assert_eq!(shown(&off, &alone)[..7], [4, 4, 4, 5, 6, 7, 8]);
        assert_eq!(shown(&normal, &alone)[..12], [4, 4, 4, 5, 6, 7, 8, 9, 10, 11, 12, 1]);
        let mut over_none = keyed(&[(0, 2, EaseKind::Linear), (2, 4, EaseKind::Loop)]);
        over_none.channels[0].keys[1].easing.looped = 0;
        assert_eq!(shown(&off, &over_none)[..6], [2, 3, 4, 5, 6, 7]);
        // over the two keys before it: both stretches round again
        let two = Easing { looped: 2, ..Easing::new(EaseKind::Loop) };
        let mut wide = keyed(&[(0, 1, EaseKind::Linear), (2, 3, EaseKind::Linear), (4, 9, EaseKind::Loop)]);
        wide.channels[0].keys[2].easing = two;
        for u in loop_modes() {
            assert_eq!(shown(&u, &wide), [1, 2, 3, 6, 9, 1, 2, 3, 6, 9, 1, 2]);
        }
    }

    #[test]
    fn create_symbol_moves_the_drawing_into_a_clip_and_shows_it_unchanged() {
        let mut p = Project::new("s", 8, 8, 24);
        let row = &mut p.scenes[0].layers[0];
        row.drawings[0].length = 3;
        row.drawings[0].layers[0].pixels.paste(2, 2, 2, 2, &[255, 0, 0, 255].repeat(4));
        let old = row.drawings[0].clone();
        let mut clip = p.scenes[0].clone();
        let id = p.symbol_from_drawing(&mut clip, (8, 8), 0, 0).unwrap();
        let d = &clip.layers[0].drawings[0];
        assert_ne!(d.id, old.id);
        assert_eq!((d.start, d.length, d.layers.len()), (1, 3, 1));
        let l = &d.layers[0];
        assert_eq!((l.id, l.name.as_str()), (id, "Layer 1"));
        let s = &p.symbols[0];
        assert_eq!((s.clip.name.as_str(), s.width, s.height, s.clip.fps), ("Symbol 1", 8, 8, 24));
        assert_eq!(l.symbol.as_ref().map(|u| u.clip), Some(s.clip.id));
        // the old drawing, ids and all, on the clip's "Layer 1" from frame 1
        let inner = &s.clip.layers[0];
        assert_eq!(inner.name, "Layer 1");
        assert_eq!((inner.drawings[0].id, inner.drawings[0].start, inner.drawings[0].length), (old.id, 1, 3));
        // shown where it was: the layer's picture is the clip's frame, placed as it lay
        assert_eq!(l.pixels.pixel(3, 3), [255, 0, 0, 255]);
        assert!(l.transform.is_identity());
        assert_eq!(l.transform.pivot, Some(Vec2::new(3.0, 3.0)));
        assert_eq!(p.next_symbol_name(), "Symbol 2");
    }

    #[test]
    fn a_symbols_paper_shows_inside_it_only_when_included_and_fills_everything_when_infinite() {
        let mut p = Project::new("s", 8, 8, 24);
        // under the symbol, a row painted red all over
        let mut back = p.new_animation_layer("Back");
        back.drawings[0].layers[0].pixels.paste(0, 0, 8, 8, &[255, 0, 0, 255].repeat(64));
        // the symbol: a green dot, its clip's paper white and infinite (as Create Symbol makes it)
        p.scenes[0].layers[0].drawings[0].layers[0].pixels.paste(1, 1, 1, 1, &[0, 255, 0, 255]);
        p.scenes[0].layers.push(back);
        let mut clip = p.scenes[0].clone();
        p.symbol_from_drawing(&mut clip, (8, 8), 0, 0).unwrap();
        // shown at half its size from the canvas's corner: its page the top left quarter
        clip.layers[0].drawings[0].layers[0].transform = Transform {
            scale: Vec2::new(0.5, 0.5),
            pivot: Some(Vec2::ZERO),
            auto_pivot: false,
            ..Transform::default()
        };
        p.scenes[0] = clip;
        assert!(p.symbols[0].clip.background_infinite && !p.symbols[0].clip.background_in_symbols);
        let shown = |p: &Project| {
            let c = p.with_symbols_at(&p.scenes[0], 1, (8, 8));
            let cap = crate::effects::render::cap(crate::effects::render::DEFAULT_QUALITY);
            let f = render::frame(&c, &p.file, 1, (8, 8), 8, 8, render::Resampling::Nearest, cap);
            let at = |x: usize, y: usize| f[(y * 8 + x) * 4..(y * 8 + x) * 4 + 4].to_vec();
            (at(2, 2), at(6, 6))
        };
        // not included: the scene's red round the symbol
        assert_eq!(shown(&p), (vec![255, 0, 0, 255], vec![255, 0, 0, 255]));
        // included and infinite: white everywhere round it, over the red
        p.symbols[0].clip.background_in_symbols = true;
        assert_eq!(shown(&p), (vec![255, 255, 255, 255], vec![255, 255, 255, 255]));
        // included, a page: white on its quarter alone
        p.symbols[0].clip.background_infinite = false;
        assert_eq!(shown(&p), (vec![255, 255, 255, 255], vec![255, 0, 0, 255]));
        // hidden: none
        p.symbols[0].clip.background_visible = false;
        assert_eq!(shown(&p), (vec![255, 0, 0, 255], vec![255, 0, 0, 255]));
    }

    #[test]
    fn a_symbols_own_effects_run_over_the_paper_that_fills_everything_round_it() {
        let mut p = Project::new("s", 8, 8, 24);
        let mut back = p.new_animation_layer("Back");
        back.drawings[0].layers[0].pixels.paste(0, 0, 8, 8, &[255, 0, 0, 255].repeat(64));
        p.scenes[0].layers[0].drawings[0].layers[0].pixels.paste(1, 1, 1, 1, &[0, 255, 0, 255]);
        p.scenes[0].layers.push(back);
        let mut clip = p.scenes[0].clone();
        p.symbol_from_drawing(&mut clip, (8, 8), 0, 0).unwrap();
        p.scenes[0] = clip;
        // its clip's paper white, infinite and included: it covers the red
        p.symbols[0].clip.background_in_symbols = true;
        let shown = |p: &Project| {
            let c = p.with_symbols_at(&p.scenes[0], 1, (8, 8));
            let cap = crate::effects::render::cap(crate::effects::render::DEFAULT_QUALITY);
            let f = render::frame(&c, &p.file, 1, (8, 8), 8, 8, render::Resampling::Nearest, cap);
            let at = |x: usize, y: usize| f[(y * 8 + x) * 4..(y * 8 + x) * 4 + 4].to_vec();
            (at(1, 1), at(5, 5))
        };
        assert_eq!(shown(&p), (vec![0, 255, 0, 255], vec![255, 255, 255, 255]));
        // a chroma key on the symbol keyed to white takes its paper away too: the red shows
        let id = p.new_id();
        let mut key = crate::effects::Effect::new(id, crate::effects::CHROMA_KEY);
        key.kind = crate::effects::EffectKind::ChromaKey { colour: Rgba::WHITE, threshold: 0.12, feathering: 0.0 };
        p.scenes[0].layers[0].drawings[0].layers[0].effects.push(key);
        assert_eq!(shown(&p), (vec![0, 255, 0, 255], vec![255, 0, 0, 255]));
        // the picture its effects run over: the paper's colour under the symbol's own, over the
        // box round its ink alone (here its one green pixel)
        let pixels = &p.with_symbols_at(&p.scenes[0], 1, (8, 8)).layers[0].drawings[0].layers[0];
        let paper = pixels.symbol.as_ref().and_then(|u| u.fills.clone()).unwrap();
        let under = over_paper(&pixels.pixels, &paper);
        assert_eq!((under.pixel(1, 1), under.pixel(6, 6)), ([0, 255, 0, 255], [0, 0, 0, 0]));
    }

    #[test]
    fn a_symbols_effects_show_its_paper_only_over_the_box_round_its_ink() {
        // ink from (100, 40) to (219, 99) across tiles on a 300 × 200 picture: the paper fills
        // that box (whole tiles shared, the edges' parts painted), nothing round it
        let mut pixels = Raster::new(300, 200);
        pixels.paste(100, 40, 120, 60, &[0, 0, 255, 255].repeat(120 * 60));
        pixels.paste(150, 70, 1, 1, &[255, 0, 0, 255]);
        let paper = fill_picture(Rgba::WHITE);
        let under = over_paper(&pixels, &paper);
        assert_eq!(under.painted_bounds(), pixels.painted_bounds());
        assert_eq!(under.pixel(150, 70), [255, 0, 0, 255]);
        assert_eq!(under.pixel(100, 40), [0, 0, 255, 255]);
        for (x, y) in [(99, 40), (100, 39), (220, 99), (219, 100), (0, 0), (299, 199)] {
            assert_eq!(under.pixel(x, y), [0, 0, 0, 0], "({x}, {y})");
        }
        // a few faint pixels apart: the paper spans the box round all of them, white where clear
        let mut sparse = Raster::new(300, 200);
        sparse.paste(10, 10, 1, 1, &[0, 0, 0, 40]);
        sparse.paste(250, 150, 1, 1, &[0, 0, 0, 40]);
        let under = over_paper(&sparse, &paper);
        assert_eq!(
            (under.pixel(130, 80), under.pixel(9, 10), under.pixel(251, 150)),
            ([255, 255, 255, 255], [0; 4], [0; 4])
        );
        // nothing drawn: no paper
        assert!(over_paper(&Raster::new(300, 200), &paper).is_clear());
    }
    #[test]
    fn create_symbol_on_rows_puts_one_row_of_their_name_where_they_were() {
        let mut p = Project::new("s", 8, 8, 24);
        let mut top = p.new_animation_layer("Ink");
        top.drawings[0].length = 4;
        top.drawings[0].layers[0].pixels.paste(0, 0, 1, 1, &[0, 0, 255, 255]);
        p.scenes[0].layers.insert(0, top);
        let mut clip = p.scenes[0].clone();
        let at = p.symbol_from_rows(&mut clip, (8, 8), &[0], Some("Ink".into()), 1).unwrap();
        assert_eq!(at, 0);
        let names: Vec<&str> = clip.layers.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["Ink", "Layer 1"]);
        let d = &clip.layers[0].drawings[0];
        assert_eq!((d.start, d.length), (1, 4));
        assert_eq!(d.layers[0].pixels.pixel(0, 0), [0, 0, 255, 255]);
        let s = &p.symbols[0];
        assert_eq!(s.clip.name, "Ink");
        assert_eq!(s.clip.layers.len(), 1);
        // its frames go on with the symbol: frame 3 shows the clip's frame 3
        let mut pictures = SymbolPictures::default();
        show_symbols(&p.symbols, &mut clip, 3, (8, 8), &mut pictures);
        assert_eq!(clip.layers[0].drawings[0].layers[0].pixels.pixel(0, 0), [0, 0, 255, 255]);
    }

    /// A symbol's frames made on a copy of the project (away from it) and taken in: shown with only
    /// the pictures kept, as showing them there would; nothing made, the layer is left as it was
    /// and said so.
    #[test]
    fn symbols_made_on_a_copy_are_shown_from_what_it_made() {
        let mut p = Project::new("s", 8, 8, 24);
        let mut row = p.new_animation_layer("Ink");
        row.drawings = (1..=3u8)
            .map(|f| {
                let mut d = p.new_drawing(u32::from(f), 1);
                d.layers[0].pixels.paste(i32::from(f), 0, 1, 1, &[0, 0, 255, 255]);
                d
            })
            .collect();
        p.scenes[0].layers.insert(0, row);
        let mut clip = p.scenes[0].clone();
        p.symbol_from_rows(&mut clip, (8, 8), &[0], Some("Ink".into()), 1).unwrap();
        p.scenes[0] = clip;
        let mut pictures = SymbolPictures::of(&p.file);
        p.show_symbols(0, None, 1, &mut pictures);
        let pixel = |p: &Project| p.scenes[0].layers[0].drawings[0].layers[0].pixels.clone();
        // frame 2 wanted, nothing made for it: left as frame 1's
        let one = pixel(&p);
        assert!(!p.show_kept_symbols(0, None, 2, &mut pictures));
        assert!(pixel(&p) == one);
        // made on a copy and taken in: frame 2's, as shown on another copy directly
        let mut copy = p.frame_copy(0);
        let mut made = pictures.clone();
        copy.show_symbols(0, None, 2, &mut made);
        pictures.take_made(made, true);
        assert!(p.show_kept_symbols(0, None, 2, &mut pictures));
        let mut direct = p.frame_copy(0);
        direct.show_symbols(0, None, 2, &mut SymbolPictures::of(&p.file));
        assert!(pixel(&p) == pixel(&direct));
        assert_eq!(pixel(&p).pixel(2, 0), [0, 0, 255, 255]);
        assert!(pixel(&p) != one);
        // shown again: already shown, nothing to make
        assert!(p.show_kept_symbols(0, None, 2, &mut pictures));
        // forgotten (the symbol changed): nothing kept to show frame 3 from
        pictures.forget();
        assert!(!p.show_kept_symbols(0, None, 3, &mut pictures));
    }

    #[test]
    fn a_clip_with_a_camera_shows_what_its_camera_frames_at_the_cameras_resolution() {
        // the clip: red on its left half, green on its right (8 × 8)
        let mut p = Project::new("s", 8, 8, 24);
        let mut clip = p.scenes[0].clone();
        let px = &mut clip.layers[0].drawings[0].layers[0].pixels;
        px.paste(0, 0, 4, 8, &[255, 0, 0, 255].repeat(32));
        px.paste(4, 0, 4, 8, &[0, 255, 0, 255].repeat(32));
        p.symbol_from_drawing(&mut clip, (8, 8), 0, 0).unwrap();
        let shown = |p: &Project, clip: &mut Clip| {
            let mut pictures = SymbolPictures::default();
            show_symbols(&p.symbols, clip, 1, (8, 8), &mut pictures);
            clip.layers[0].drawings[0].layers[0].clone()
        };
        // no camera: the clip's frame, unscaled from the top left; its box the painted part
        let l = shown(&p, &mut clip);
        assert_eq!((l.pixels.pixel(1, 1), l.pixels.pixel(6, 1)), ([255, 0, 0, 255], [0, 255, 0, 255]));
        assert_eq!((l.symbol.as_ref().unwrap().framed, l.content_bounds()), (None, IRect::new(0, 0, 8, 8)));
        // a 2 × 3 camera over the clip's pixels (5..7, 2..5): what it frames, its own size, from the
        // top left; the rest clear and the box the camera's rectangle
        let mut cam = p.new_camera_row((8, 8));
        let c = crate::camera::Camera::new(2, 3);
        cam.camera = Some(c);
        cam.transform = Transform { position: Vec2::new(6.0, 3.5), ..c.placed_on((2, 3)) };
        p.symbols[0].clip.layers.insert(0, cam);
        let l = shown(&p, &mut clip);
        assert_eq!((l.pixels.pixel(0, 0), l.pixels.pixel(1, 2)), ([0, 255, 0, 255], [0, 255, 0, 255]));
        assert_eq!((l.pixels.pixel(2, 0), l.pixels.pixel(0, 3)), ([0; 4], [0; 4]));
        assert_eq!((l.symbol.as_ref().unwrap().framed, l.content_bounds()), (Some((2, 3)), IRect::new(0, 0, 2, 3)));
        // turned a half turn over the middle: the halves swap places in the picture
        let c = crate::camera::Camera::new(8, 8);
        p.symbols[0].clip.layers[0].camera = Some(c);
        p.symbols[0].clip.layers[0].transform = Transform { rotation: std::f32::consts::PI, ..c.placed_on((8, 8)) };
        let l = shown(&p, &mut clip);
        assert_eq!((l.pixels.pixel(1, 1), l.pixels.pixel(6, 1)), ([0, 255, 0, 255], [255, 0, 0, 255]));
        // the box and the shown picture are no part of what the layer is
        let mut plain = l.clone();
        plain.symbol.as_mut().unwrap().framed = None;
        assert_eq!(plain.symbol, l.symbol);
    }

    #[test]
    fn create_symbol_with_the_camera_moves_it_into_the_clip_which_it_then_frames() {
        let mut p = Project::new("s", 8, 8, 24);
        let mut cam = p.new_camera_row((8, 8));
        let c = crate::camera::Camera::new(4, 8);
        cam.camera = Some(c);
        cam.transform = c.placed_on((12, 8));
        p.scenes[0].layers.insert(0, cam);
        let px = &mut p.scenes[0].layers[1].drawings[0].layers[0].pixels;
        px.paste(0, 0, 8, 8, &[0, 0, 255, 255].repeat(64));
        let mut clip = p.scenes[0].clone();
        let at = p.symbol_from_rows(&mut clip, (8, 8), &[0, 1], None, 1).unwrap();
        // the scene has no camera now, the clip has it
        assert!(clip.camera_row().is_none());
        assert_eq!(p.symbols[0].clip.camera_row(), Some(0));
        // the symbol shows the camera's 4 × 8 view from the top left
        let l = &clip.layers[at].drawings[0].layers[0];
        assert_eq!((l.pixels.pixel(3, 7), l.pixels.pixel(4, 0)), ([0, 0, 255, 255], [0; 4]));
        assert_eq!(l.content_bounds(), IRect::new(0, 0, 4, 8));
    }

    /// A project whose first drawing shows `n` symbols, each its own clip with one pixel of red
    /// `i` at its top left.
    fn many_symbols(n: u8) -> Project {
        let mut p = Project::new("s", 4, 4, 24);
        let mut ids = Vec::new();
        for i in 0..n {
            let mut row = p.new_animation_layer("Part");
            let mut d = p.new_drawing(1, 1);
            d.layers[0].pixels.paste(0, 0, 1, 1, &[i, 0, 0, 255]);
            row.drawings = vec![d];
            ids.push(p.new_symbol(&format!("S{i}"), (4, 4), 24, vec![row]));
        }
        let layers: Vec<DrawingLayer> = ids.iter().map(|id| p.new_symbol_layer("Use", *id, Vec2::ZERO)).collect();
        p.scenes[0].layers[0].drawings[0].layers = layers;
        p
    }

    fn shows_its_own(p: &Project) -> bool {
        p.scenes[0].layers[0].drawings[0]
            .layers
            .iter()
            .enumerate()
            .all(|(i, l)| l.pixels.pixel(0, 0) == [i as u8, 0, 0, 255])
    }

    /// A frame showing more symbols than were once kept (64) keeps every frame it drew, so the
    /// next pass draws none again (a rig of many symbols drew each of its frames over and over).
    #[test]
    fn a_frame_showing_many_symbols_keeps_every_frame_it_drew() {
        let mut p = many_symbols(100);
        let mut pictures = SymbolPictures::of(&p.file);
        p.show_symbols(0, None, 1, &mut pictures);
        assert!(shows_its_own(&p));
        assert_eq!(pictures.frames_kept().0, 100);
        // drawn again for another copy: every frame read from what is kept
        let mut again = p.clone();
        for l in &mut again.scenes[0].layers[0].drawings[0].layers {
            l.pixels = Raster::new(4, 4);
        }
        let kept = pictures.frames_kept();
        pictures.shown.clear();
        again.show_symbols(0, None, 1, &mut pictures);
        assert!(shows_its_own(&again));
        assert_eq!(pictures.frames_kept(), kept);
    }

    /// The frames kept are trimmed before each pass that makes pictures, never while one draws:
    /// those the last pass drew or read stay (within [`FRAMES_MOST`], the largest let go first past
    /// it), those before them within [`FRAMES_BUDGET`], the least recently used let go first.
    #[test]
    fn kept_frames_are_trimmed_between_passes_keeping_what_the_last_one_used() {
        // a picture of 32 MB (its copies share its tiles, each counted whole)
        let mut big = Raster::new(64 * 45, 64 * 45);
        big.paste(0, 0, 64 * 45, 64 * 45, &[9, 9, 9, 255].repeat(64 * 45 * 64 * 45));
        let each = big.painted_bytes();
        assert!(each * 2 <= FRAMES_BUDGET && each * 3 > FRAMES_BUDGET, "{each}");
        let mut pictures = SymbolPictures { pass: 1, ..SymbolPictures::default() };
        // a pass drawing four keeps them all
        for clip in 1..=4 {
            pictures.keep_frame(clip, 1, big.clone());
        }
        assert_eq!(pictures.frames_kept(), (4, 4 * each));
        // before the next: all four were the last pass's
        pictures.trim_frames();
        pictures.pass = 2;
        assert_eq!(pictures.frames_kept(), (4, 4 * each));
        // it reads 1 and draws 5; before the one after, 1 and 5 stay, and of 2 to 4 what fits the
        // budget beyond them (two)
        assert!(pictures.kept_frame(1, 1).is_some());
        pictures.keep_frame(5, 1, big.clone());
        assert_eq!(pictures.frames_kept(), (5, 5 * each));
        pictures.trim_frames();
        pictures.pass = 3;
        assert_eq!(pictures.frames_kept(), (4, 4 * each));
        assert!(pictures.frames.contains_key(&(1, 1)) && pictures.frames.contains_key(&(5, 1)));
        // a pass using more than the most kept: while it draws, those before it go and its own stay;
        // before the next, down to the most, its own largest first
        let mut tiny = Raster::new(64, 64);
        tiny.paste(0, 0, 1, 1, &[1, 1, 1, 255]);
        pictures.keep_frame(99, 1, tiny.clone());
        for clip in 10..30 {
            pictures.keep_frame(clip, 1, big.clone());
        }
        assert_eq!(pictures.frames_kept().0, 21);
        assert!(!pictures.frames.contains_key(&(1, 1)));
        pictures.trim_frames();
        pictures.pass = 4;
        let (count, bytes) = pictures.frames_kept();
        assert!(bytes <= FRAMES_MOST && bytes + each > FRAMES_MOST, "{bytes}");
        assert_eq!(count as u64, bytes / each + 1);
        assert!(pictures.frames.contains_key(&(99, 1)), "the small one stays");
        pictures.forget();
        assert_eq!(pictures.frames_kept(), (0, 0));
    }

    /// The open's first pictures stop at their time (here none), the rest left clear and drawn when
    /// shown; given the time, all are drawn.
    #[test]
    fn the_first_pictures_stop_at_their_time_and_the_rest_are_drawn_when_shown() {
        let p = many_symbols(5);
        let clear = |p: &Project| p.scenes[0].layers[0].drawings[0].layers.iter().all(|l| l.pixels.is_clear());
        let mut cut = p.clone();
        cut.show_every_symbol_within(Duration::ZERO);
        assert!(clear(&cut));
        cut.show_symbols(0, None, 1, &mut SymbolPictures::of(&cut.file));
        assert!(shows_its_own(&cut));
        let mut whole = p.clone();
        whole.show_every_symbol();
        assert!(shows_its_own(&whole));
        // (and drawing a frame afterwards has no time limit)
        assert!(!stop_drawing());
    }

    /// A symbol inside a symbol shows the frame it is at in every frame of the clip holding it:
    /// the holder's frames 1 and 2 both show the inner one's frame 2 (blue), drawn one after the
    /// other in one pass (the second once took the first's word that the inner layer showed it, and
    /// showed the picture the clip kept there: nothing).
    #[test]
    fn a_symbol_inside_another_shows_its_frame_in_each_of_the_holders_frames() {
        let mut p = Project::new("s", 4, 4, 24);
        let mut inner_row = p.new_animation_layer("Inner");
        let mut red = p.new_drawing(1, 1);
        red.layers[0].pixels.paste(0, 0, 1, 1, &[255, 0, 0, 255]);
        let mut blue = p.new_drawing(2, 1);
        blue.layers[0].pixels.paste(0, 0, 1, 1, &[0, 0, 255, 255]);
        inner_row.drawings = vec![red, blue];
        let inner = p.new_symbol("Inner", (4, 4), 24, vec![inner_row]);
        let mut holder_row = p.new_animation_layer("Holder");
        let mut held = p.new_drawing(1, 2);
        let mut l = p.new_symbol_layer("Use", inner, Vec2::ZERO);
        l.keyframes = keyed(&[(0, 2, EaseKind::Hold)]);
        held.layers = vec![l];
        holder_row.drawings = vec![held];
        let holder = p.new_symbol("Holder", (4, 4), 24, vec![holder_row]);
        let first = p.new_symbol_layer("First", holder, Vec2::ZERO);
        let mut second = p.new_symbol_layer("Second", holder, Vec2::ZERO);
        if let Some(u) = second.symbol.as_mut() {
            u.time = 2;
        }
        p.scenes[0].layers[0].drawings[0].layers = vec![first, second];
        let mut pictures = SymbolPictures::of(&p.file);
        p.show_symbols(0, None, 1, &mut pictures);
        let shown: Vec<[u8; 4]> =
            p.scenes[0].layers[0].drawings[0].layers.iter().map(|l| l.pixels.pixel(0, 0)).collect();
        assert_eq!(shown, [[0, 0, 255, 255], [0, 0, 255, 255]]);
        // and again in another pass, the holder's frames read from what is kept
        let mut again = p.clone();
        for l in &mut again.scenes[0].layers[0].drawings[0].layers {
            l.pixels = Raster::new(4, 4);
        }
        pictures.shown.clear();
        again.show_symbols(0, None, 1, &mut pictures);
        let shown: Vec<[u8; 4]> =
            again.scenes[0].layers[0].drawings[0].layers.iter().map(|l| l.pixels.pixel(0, 0)).collect();
        assert_eq!(shown, [[0, 0, 255, 255], [0, 0, 255, 255]]);
    }

    /// A clip larger than its holder's canvas (a 2048 × 2048 clip in a 1580 × 1152 scene, put in
    /// shrunk to fit) shows whole: what lies past the holder's page from the top left is kept past
    /// it, drawn on the processor and laid out for the GPU alike; the frame drawn shows the clip's
    /// far corner where the transform takes it.
    #[test]
    fn a_clip_larger_than_its_holders_canvas_shows_whole_when_shrunk_to_fit() {
        let mut p = Project::new("s", 158, 115, 24);
        // the clip: 205 × 205, clear but for a red square at its top left and a blue one at its
        // bottom right (past the holder's page from the top left)
        let mut row = p.new_animation_layer("Art");
        let mut d = p.new_drawing(1, 1);
        d.layers[0].pixels = Raster::new(205, 205);
        d.layers[0].pixels.paste(0, 0, 20, 20, &[255, 0, 0, 255].repeat(400));
        d.layers[0].pixels.paste(185, 185, 20, 20, &[0, 0, 255, 255].repeat(400));
        row.drawings = vec![d];
        let big = p.new_symbol("Big", (205, 205), 24, vec![row]);
        p.symbols[0].clip.background_visible = false;
        // shrunk to fit the holder's height, its middle on the holder's middle
        let mut l = p.new_symbol_layer("Big", big, Vec2::new(102.5, 102.5));
        let k = 115.0 / 205.0;
        l.transform = Transform { position: Vec2::new(79.0, 57.5), scale: Vec2::new(k, k), ..l.transform };
        p.scenes[0].layers[0].drawings[0].layers = vec![l];
        // drawn on the processor: the picture keeps the blue square past the holder's page
        let mut cpu = p.clone();
        cpu.show_symbols(0, None, 1, &mut SymbolPictures::of(&p.file));
        let shown = cpu.scenes[0].layers[0].drawings[0].layers[0].clone();
        assert_eq!((shown.pixels.width(), shown.pixels.height()), (158, 115));
        assert_eq!(shown.pixels.pixel_at(5, 5), [255, 0, 0, 255]);
        assert_eq!(shown.pixels.pixel_at(195, 195), [0, 0, 255, 255]);
        assert_eq!(shown.content_bounds(), IRect::new(0, 0, 205, 205));
        // the frame drawn: the blue square near the bottom right of the shrunk clip's place
        let frame =
            render::frame(&cpu.scenes[0], &cpu.file, 1, (158, 115), 158, 115, render::Resampling::default(), 4096);
        let at = |x: usize, y: usize| frame.get((y * 158 + x) * 4..(y * 158 + x) * 4 + 4).unwrap_or_default().to_vec();
        // the clip's corner (205, 205) lands at (79 + 102.5 k, 57.5 + 102.5 k) = (136.5, 115)
        assert_eq!(at(132, 110), [0, 0, 255, 255]);
        assert_eq!(at(25, 3), [255, 0, 0, 255]);
        // laid out for the GPU: the frame its own size, not cut to the holder's page; its picture
        // read draws the same pixels as the processor
        let mut gpu = p.clone();
        let mut pictures = SymbolPictures { gpu: true, ..SymbolPictures::of(&p.file) };
        gpu.show_symbols(0, None, 1, &mut pictures);
        let l = gpu.scenes[0].layers[0].drawings[0].layers[0].clone();
        let n = l.symbol.as_ref().and_then(|u| u.nested.clone()).unwrap();
        assert_eq!(n.size, (205, 205));
        assert!(n.area.x1 >= 205 && n.area.y1 >= 205, "{:?}", n.area);
        assert!(l.pixels.has_beyond());
        assert_eq!(l.pixels.pixel_at(195, 195), [0, 0, 255, 255]);
        assert_eq!(
            l.pixels.read_rect_any(IRect::new(0, 0, 205, 205)),
            shown.pixels.read_rect_any(IRect::new(0, 0, 205, 205))
        );
    }

    /// A clip's layer moved past its canvas's top shows there in its holder (the clip's layers lay
    /// straight into it, uncut by the clip's canvas), on the processor and laid out for the GPU,
    /// its paper on its page only; a layer holding pixels past the canvas unmoved shows them too.
    #[test]
    fn a_symbol_shows_what_its_clip_holds_past_its_canvas() {
        let red = [255, 0, 0, 255];
        let blue = [0, 0, 255, 255];
        let mut p = Project::new("s", 100, 50, 24);
        p.scenes[0].background_visible = false;
        // the clip, 100 × 50: a red block at (40..60, 5..15) on a layer moved up 20 (so at y -15..-5)
        let mut row = p.new_animation_layer("Face");
        let mut d = p.new_drawing(1, 1);
        d.layers[0].pixels = Raster::new(100, 50);
        d.layers[0].pixels.paste(40, 5, 20, 10, &red.repeat(200));
        d.layers[0].transform = Transform { position: Vec2::new(0.0, -20.0), ..Transform::still_at(Vec2::ZERO) };
        // and a blue one at (70..80, -12..-8) held past the canvas by an unmoved layer
        let mut held = d.layers[0].clone();
        held.id = p.new_id();
        held.transform = Transform::default();
        held.pixels = Raster::new(100, 50);
        held.pixels.paste_any(70, -12, 10, 4, &blue.repeat(40));
        d.layers.push(held);
        row.drawings = vec![d];
        let id = p.new_symbol("Face", (100, 50), 24, vec![row]);
        let clip = &mut p.symbols[0].clip;
        (clip.background_visible, clip.background_in_symbols, clip.background_infinite) = (true, true, false);
        let paper = clip.paper_colour_at(1).premultiplied_bytes();
        // the symbol moved down 30 in the scene: the red block lands at y 15..25, the blue at 18..22
        let mut l = p.new_symbol_layer("Face", id, Vec2::new(50.0, 25.0));
        l.transform.position = Vec2::new(50.0, 55.0);
        p.scenes[0].layers[0].drawings[0].layers = vec![l];
        let at =
            |frame: &[u8], x: usize, y: usize| frame.get((y * 100 + x) * 4..(y * 100 + x) * 4 + 4).unwrap().to_vec();
        // drawn on the processor
        let mut cpu = p.clone();
        cpu.show_symbols(0, None, 1, &mut SymbolPictures::of(&p.file));
        let shown = cpu.scenes[0].layers[0].drawings[0].layers[0].clone();
        assert_eq!(shown.pixels.pixel_at(45, -10), red);
        assert_eq!(shown.pixels.pixel_at(75, -10), blue);
        let frame =
            render::frame(&cpu.scenes[0], &cpu.file, 1, (100, 50), 100, 50, render::Resampling::default(), 4096);
        for y in [15, 20, 24] {
            assert_eq!(at(&frame, 45, y), red, "y {y}");
        }
        assert_eq!(at(&frame, 75, 20), blue);
        // (above the block nothing; the paper only on the clip's page, from y 30)
        assert_eq!(at(&frame, 45, 13), [0; 4]);
        assert_eq!(at(&frame, 5, 20), [0; 4]);
        assert_eq!(at(&frame, 5, 40), paper);
        // laid out for the GPU: its area reaches the blocks (within what a picture may hold), its
        // colours there as drawn; its picture read draws what the processor drew
        let mut gpu = p.clone();
        let mut pictures = SymbolPictures { gpu: true, ..SymbolPictures::of(&p.file) };
        gpu.show_symbols(0, None, 1, &mut pictures);
        let l = gpu.scenes[0].layers[0].drawings[0].layers[0].clone();
        let n = l.symbol.as_ref().and_then(|u| u.nested.clone()).unwrap();
        assert!(n.area.y0 <= -15 && n.area.y1 >= 50 && n.area.x1 >= 100, "{:?}", n.area);
        let bound = crate::raster::reach_of(100, 50);
        assert_eq!(n.area.intersect(bound), n.area);
        assert_eq!(n.colour_at(45.5, -9.5), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(n.colour_at(75.5, -9.5), [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(n.colour_at(5.5, -9.5), [0.0; 4]);
        assert!(l.pixels.has_beyond());
        let all = IRect::new(0, -20, 100, 50);
        assert_eq!(l.pixels.read_rect_any(all), shown.pixels.read_rect_any(all));
    }

    #[test]
    fn a_symbol_inside_itself_shows_nothing_there() {
        let mut p = Project::new("s", 4, 4, 24);
        let mut clip = p.scenes[0].clone();
        clip.layers[0].drawings[0].layers[0].pixels.paste(0, 0, 1, 1, &[0, 255, 0, 255]);
        p.symbol_from_drawing(&mut clip, (4, 4), 0, 0).unwrap();
        // the clip's own drawing gets a symbol layer of the clip itself
        let id = p.symbols[0].clip.id;
        let own = p.new_symbol_layer("Me", id, Vec2::ZERO);
        p.symbols[0].clip.layers[0].drawings[0].layers.insert(0, own);
        let mut pictures = SymbolPictures::default();
        show_symbols(&p.symbols, &mut clip, 1, (4, 4), &mut pictures);
        assert_eq!(clip.layers[0].drawings[0].layers[0].pixels.pixel(0, 0), [0, 255, 0, 255]);
        assert_eq!(p.symbols_in(&clip), [id]);
    }

    /// A rig of two symbols, the outer one holding the inner turned and scaled beside a picture of
    /// its own, shown by a scene on a canvas smaller than the outer clip's: its frame laid out.
    fn rig() -> Project {
        let mut p = Project::new("r", 120, 80, 24);
        let mut inner_row = p.new_animation_layer("Inner");
        let mut d = p.new_drawing(1, 3);
        d.layers[0].pixels = Raster::new(100, 100);
        d.layers[0].pixels.paste(10, 10, 30, 20, &[200, 40, 10, 255].repeat(600));
        inner_row.drawings = vec![d];
        let inner = p.new_symbol("Inner", (100, 100), 24, vec![inner_row]);
        let mut outer_row = p.new_animation_layer("Outer");
        let mut d = p.new_drawing(1, 3);
        let mut turned = p.new_symbol_layer("Use", inner, Vec2::new(25.0, 20.0));
        turned.transform.rotation = 0.4;
        turned.transform.scale = Vec2::new(1.5, 1.2);
        turned.transform.position = Vec2::new(60.5, 40.25);
        let mut own = p.new_drawing_layer("Own");
        own.pixels = Raster::new(200, 150);
        own.pixels.paste(140, 90, 20, 20, &[0, 90, 200, 255].repeat(400));
        own.pixels.paste(0, 0, 8, 8, &[20, 200, 20, 128].repeat(64));
        // wholly past the scene's canvas
        let mut far = p.new_drawing_layer("Far");
        far.pixels = Raster::new(200, 150);
        far.pixels.paste(150, 100, 20, 20, &[0, 0, 0, 255].repeat(400));
        d.layers = vec![turned, own, far];
        outer_row.drawings = vec![d];
        let outer = p.new_symbol("Outer", (200, 150), 24, vec![outer_row]);
        let shown = p.new_symbol_layer("Shown", outer, Vec2::ZERO);
        p.scenes[0].layers[0].drawings[0].layers = vec![shown];
        p
    }

    /// Laid out for the GPU, a symbol layer gets its frame laid out (its clip's frames inside it
    /// laid out in turn, each its own size: what lies past the holder's canvas kept, the area what
    /// its pictures reach) and a picture drawn only when read, then the processor's picture as
    /// before, past the canvas too; no frame is drawn on the processor for it, and a second pass
    /// reads the layouts kept.
    #[test]
    fn a_symbol_laid_out_for_the_gpu_is_drawn_only_when_its_picture_is_read() {
        let p = rig();
        let mut cpu = p.clone();
        cpu.show_symbols(0, None, 1, &mut SymbolPictures::of(&p.file));
        let want = cpu.scenes[0].layers[0].drawings[0].layers[0].pixels.clone();
        let mut gpu = p.clone();
        let mut pictures = SymbolPictures { gpu: true, ..SymbolPictures::of(&p.file) };
        gpu.show_symbols(0, None, 1, &mut pictures);
        let l = &gpu.scenes[0].layers[0].drawings[0].layers[0];
        let n = l.symbol.as_ref().and_then(|u| u.nested.clone()).unwrap();
        assert!(l.pixels.is_undrawn());
        assert_eq!(pictures.frames_kept().0, 0, "no frame drawn on the processor");
        // its own size, larger than the scene's canvas: the picture lying wholly past it laid too
        assert_eq!(n.size, (200, 150));
        assert_eq!(n.items.len(), 3, "{:?}", n.items.iter().map(|i| i.leaves().len()).collect::<Vec<_>>());
        let inner = n.items.iter().flat_map(|i| i.leaves()).find_map(|p| p.nested.clone()).unwrap();
        assert_eq!(inner.size, (100, 100));
        // (its painted tile)
        assert_eq!(inner.area, IRect::new(0, 0, 64, 64));
        assert!(
            n.area.x0 == 0 && n.area.y0 == 0 && n.area.x1 > 120 && n.area.x1 <= 200 && n.area.y1 <= 150,
            "{:?}",
            n.area
        );
        assert_eq!(pictures.laid_kept().0, 2);
        // read: drawn as the processor draws it, past the scene's canvas too
        assert_eq!(l.pixels.read_rect(l.pixels.bounds()), want.read_rect(want.bounds()));
        let clip = IRect::new(0, 0, 200, 150);
        assert_eq!(l.pixels.read_rect_any(clip), want.read_rect_any(clip));
        assert_eq!(want.pixel_at(160, 110), [0, 0, 0, 255]);
        assert!(!l.pixels.is_undrawn());
        // a second pass at the same frame reads what is kept
        let mut again = p.clone();
        let mut more = pictures.clone();
        more.shown.clear();
        again.show_symbols(0, None, 1, &mut more);
        let m = again.scenes[0].layers[0].drawings[0].layers[0].symbol.as_ref().and_then(|u| u.nested.clone());
        assert!(m.is_some_and(|m| Arc::ptr_eq(&m, &n)));
    }

    /// A project whose scene shows a clip of three frames: a layer held under an Adjustments
    /// effect, and a row drawn anew on each frame. The clip's id and the held layer's.
    fn held_under_an_effect() -> (Project, Id, Id) {
        let mut p = Project::new("fx", 96, 96, 24);
        let mut held = p.new_animation_layer("Held");
        let mut d = p.new_drawing(1, 3);
        d.layers[0].pixels = Raster::new(96, 96);
        d.layers[0].pixels.paste(8, 8, 40, 40, &[200, 40, 10, 255].repeat(1600));
        let mut turned = crate::effects::Effect::new(p.new_id(), crate::effects::ADJUSTMENTS);
        turned.kind =
            crate::effects::EffectKind::Adjustments { hue: 0.3, saturation: 0.0, brightness: 0.0, contrast: 0.0 };
        d.layers[0].effects.push(turned);
        let layer = d.layers[0].id;
        held.drawings = vec![d];
        let mut moving = p.new_animation_layer("Moving");
        moving.drawings = (1..=3u32)
            .map(|f| {
                let mut d = p.new_drawing(f, 1);
                d.layers[0].pixels = Raster::new(96, 96);
                d.layers[0].pixels.paste(50 + f as i32 * 8, 60, 6, 6, &[0, 90, 200, 255].repeat(36));
                d
            })
            .collect();
        let clip = p.new_symbol("Clip", (96, 96), 24, vec![moving, held]);
        let shown = p.new_symbol_layer("Shown", clip, Vec2::ZERO);
        p.scenes[0].layers[0].drawings[0].length = 3;
        p.scenes[0].layers[0].drawings[0].layers = vec![shown];
        (p, clip, layer)
    }

    /// A clip's effects' pictures are kept from one of its frames to the next, laid out for the
    /// GPU or drawn on the processor: a layer held under an effect while another row changes is
    /// given the picture made for the first frame (made once, the same tiles), which is the
    /// picture pictures starting empty make; they go with the clip's frames.
    #[test]
    fn a_clips_effects_pictures_are_made_once_while_what_they_work_on_stays() {
        let (p, clip, _) = held_under_an_effect();
        // (a laid-out frame's pictures, back to front: the held layer's under its effect first)
        let laid =
            |n: &Nested| n.items.iter().flat_map(|i| i.leaves()).map(|part| part.pixels.clone()).collect::<Vec<_>>();
        for gpu in [true, false] {
            let mut pictures = SymbolPictures { gpu, ..SymbolPictures::of(&p.file) };
            let mut first: Option<Vec<u8>> = None;
            for f in 1..=3 {
                let mut q = p.clone();
                q.show_symbols(0, None, f, &mut pictures);
                let l = &q.scenes[0].layers[0].drawings[0].layers[0];
                let mut fresh = p.clone();
                fresh.show_symbols(0, None, f, &mut SymbolPictures { gpu, ..SymbolPictures::of(&p.file) });
                let want = &fresh.scenes[0].layers[0].drawings[0].layers[0];
                // what shows: as pictures starting empty show it
                assert_eq!(l.pixels.read_rect(l.pixels.bounds()), want.pixels.read_rect(want.pixels.bounds()), "{f}");
                if gpu {
                    let (n, m) = (l.symbol.as_ref().unwrap().nested.clone().unwrap(), want.symbol.as_ref().unwrap());
                    let (kept, made) = (laid(&n), laid(m.nested.as_ref().unwrap()));
                    assert_eq!(kept.len(), 2);
                    for (a, b) in kept.iter().zip(&made) {
                        assert_eq!(a.read_rect(a.bounds()), b.read_rect(b.bounds()), "frame {f}");
                    }
                    // the held layer's picture under its effect: the one the first frame made
                    let held = kept[0].read_rect(kept[0].bounds());
                    assert_ne!(
                        held,
                        p.symbols[0].clip.layers[1].drawings[0].layers[0].pixels.read_rect(kept[0].bounds())
                    );
                    assert_eq!(first.get_or_insert(held.clone()), &held);
                }
                assert_eq!(pictures.effects.get(&clip).map(EffectCache::made), Some(1), "gpu {gpu}, frame {f}");
            }
            // the clip changed: its effects' pictures go with its frames
            pictures.forget_clips(&HashSet::from([clip]));
            assert!(pictures.effects.is_empty());
        }
    }

    /// The effects inside clips are worked on within the size the pictures are given (the effect
    /// quality), laid out for the GPU, drawn on the processor and drawn when a laid-out frame's
    /// picture is read; the default quality's until one is given. Giving another forgets the
    /// frames kept (made at the size before); the same again keeps them.
    #[test]
    fn a_clips_effects_are_worked_on_within_the_quality_given() {
        // a clip 700 pixels wide: a layer striped a pixel wide under an Adjustments effect, which
        // a working size of 512 blends (the picture made smaller and brought back)
        let mut p = Project::new("q", 700, 64, 24);
        let mut row = p.new_animation_layer("Row");
        let mut d = p.new_drawing(1, 1);
        d.layers[0].pixels = Raster::new(700, 64);
        for x in (0..700).step_by(2) {
            d.layers[0].pixels.paste(x, 0, 1, 64, &[200, 40, 10, 255].repeat(64));
        }
        let mut turned = crate::effects::Effect::new(p.new_id(), crate::effects::ADJUSTMENTS);
        turned.kind =
            crate::effects::EffectKind::Adjustments { hue: 0.3, saturation: 0.0, brightness: 0.0, contrast: 0.0 };
        let kinds = vec![turned.kind.clone()];
        d.layers[0].effects.push(turned);
        let own = d.layers[0].pixels.clone();
        row.drawings = vec![d];
        let clip = p.new_symbol("Clip", (700, 64), 24, vec![row]);
        p.scenes[0].layers[0].drawings[0].layers = vec![p.new_symbol_layer("Shown", clip, Vec2::ZERO)];
        let all = IRect::new(0, 0, 700, 64);
        let at =
            |cap: u32| crate::effects::render::apply(&own, &kinds, cap, [1.0, 0.0, 0.0, 1.0]).unwrap().read_rect(all);
        let default = crate::effects::render::cap(crate::effects::render::DEFAULT_QUALITY);
        assert_ne!(at(512), at(default));
        for gpu in [true, false] {
            let mut pictures = SymbolPictures { gpu, ..SymbolPictures::of(&p.file) };
            assert_eq!(pictures.effect_cap(), default);
            let shown = |pictures: &mut SymbolPictures| {
                let mut q = p.clone();
                q.show_symbols(0, None, 1, pictures);
                let l = &q.scenes[0].layers[0].drawings[0].layers[0];
                // (laid out: the picture its layout lays, then the one drawn when read)
                let laid = l.symbol.as_ref().and_then(|u| u.nested.clone());
                let part =
                    laid.map(|n| n.items.iter().flat_map(|i| i.leaves()).map(|p| p.pixels.read_rect(all)).collect());
                (part, l.pixels.read_rect(all))
            };
            let (part, drawn): (Option<Vec<Vec<u8>>>, _) = shown(&mut pictures);
            assert_eq!(drawn, at(default), "gpu {gpu}");
            assert!(part.is_none_or(|p| p == vec![at(default)]));
            let kept = pictures.frames_kept().0 + pictures.laid_kept().0;
            assert_eq!(kept, 1);
            // the same size given: nothing forgotten
            pictures.set_effect_cap(default);
            assert_eq!(pictures.frames_kept().0 + pictures.laid_kept().0, 1);
            pictures.set_effect_cap(512);
            assert_eq!((pictures.effect_cap(), pictures.frames_kept().0 + pictures.laid_kept().0), (512, 0));
            let (part, drawn) = shown(&mut pictures);
            assert_eq!(drawn, at(512), "gpu {gpu}");
            assert!(part.is_none_or(|p| p == vec![at(512)]));
        }
    }

    /// A scene showing a clip (one picture) inside another clip, the inner symbol layer and the
    /// scene's each under an Adjustments effect: the project, the scene's layer's id and the effect.
    fn symbols_under_adjustments() -> (Project, Id, crate::effects::EffectKind) {
        let mut p = Project::new("c", 96, 96, 24);
        let mut row = p.new_animation_layer("Row");
        let mut d = p.new_drawing(1, 1);
        d.layers[0].pixels = Raster::new(96, 96);
        d.layers[0].pixels.paste(8, 8, 40, 40, &[200, 40, 10, 255].repeat(1600));
        row.drawings = vec![d];
        let inner = p.new_symbol("Inner", (96, 96), 24, vec![row]);
        let kind =
            crate::effects::EffectKind::Adjustments { hue: 0.3, saturation: 0.0, brightness: 0.0, contrast: 0.0 };
        let adjust = |p: &mut Project| {
            let mut e = crate::effects::Effect::new(p.new_id(), crate::effects::ADJUSTMENTS);
            e.kind = kind.clone();
            e
        };
        let mut held = p.new_symbol_layer("Held", inner, Vec2::ZERO);
        held.effects = vec![adjust(&mut p)];
        let mut row = p.new_animation_layer("Row");
        let mut d = p.new_drawing(1, 1);
        d.layers = vec![held];
        row.drawings = vec![d];
        let outer = p.new_symbol("Outer", (96, 96), 24, vec![row]);
        let mut shown = p.new_symbol_layer("Shown", outer, Vec2::ZERO);
        shown.effects = vec![adjust(&mut p)];
        let id = shown.id;
        p.scenes[0].layers[0].drawings[0].layers = vec![shown];
        (p, id, kind)
    }

    /// A symbol layer's effects the GPU runs are carried with its frame laid out, on the canvas
    /// and inside a clip's frame: the frame under another number, the effects with it, neither the
    /// frame nor the effects' picture made on the processor until that picture is read, which is
    /// then the processor's. Effects the GPU doesn't run, a working size the frame doesn't fit, or
    /// a symbol drawn on the processor: the effects' picture made as before.
    #[test]
    fn a_symbol_layers_effects_the_gpu_runs_are_carried_with_its_frame() {
        let (p, id, kind) = symbols_under_adjustments();
        let cap = crate::effects::render::cap(crate::effects::render::DEFAULT_QUALITY);
        let all = IRect::new(0, 0, 96, 96);
        // drawn on the processor: nothing carried, the picture made
        let mut cpu = p.clone();
        cpu.show_symbols(0, None, 1, &mut SymbolPictures::of(&p.file));
        let mut fx = EffectCache::default();
        fx.update(&cpu.scenes[0], 1, cap, &p.file);
        assert!(fx.nested(id).is_none());
        let want = fx.get(id).unwrap().read_rect(all);
        assert_ne!(want, cpu.scenes[0].layers[0].drawings[0].layers[0].pixels.read_rect(all));
        // laid out for the GPU
        let mut gpu = p.clone();
        let mut pictures = SymbolPictures { gpu: true, ..SymbolPictures::of(&p.file) };
        gpu.show_symbols(0, None, 1, &mut pictures);
        let l = &gpu.scenes[0].layers[0].drawings[0].layers[0];
        let plain = l.symbol.as_ref().unwrap().nested.clone().unwrap();
        let mut fx = EffectCache::default();
        fx.update(&gpu.scenes[0], 1, cap, &p.file);
        let carried = fx.nested(id).cloned().unwrap();
        assert_eq!(carried.effects, vec![kind.clone()]);
        assert_ne!(carried.key, plain.key);
        assert_eq!((carried.size, carried.area, carried.items.len()), (plain.size, plain.area, plain.items.len()));
        assert!(plain.effects.is_empty());
        // inside the clip's frame: the inner symbol's frame carries its effects too
        let part = plain.items.iter().flat_map(|i| i.leaves()).next().unwrap();
        assert_eq!(part.nested.as_ref().map(|n| n.effects.clone()), Some(vec![kind.clone()]));
        // nothing was made on the processor
        assert!(fx.get(id).unwrap().is_undrawn() && l.pixels.is_undrawn() && part.pixels.is_undrawn());
        assert_eq!(pictures.frames_kept().0, 0);
        // the same frame again: the frame carried kept
        fx.update(&gpu.scenes[0], 1, cap, &p.file);
        assert!(Arc::ptr_eq(fx.nested(id).unwrap(), &carried));
        // a point looked up reads the effects' picture, as does anything reading it: the processor's
        let at = crate::nested::colour_under(fx.get(id).unwrap(), fx.nested(id).map(|n| &**n), None, 20.0, 20.0);
        assert_eq!(
            at.map(|v| (v * 255.0).round() as u8),
            [want[(20 * 96 + 20) * 4], want[(20 * 96 + 20) * 4 + 1], want[(20 * 96 + 20) * 4 + 2], 255]
        );
        assert_eq!(fx.get(id).unwrap().read_rect(all), want);
        // hidden: nothing carried
        fx.set_aside();
        assert!(fx.nested(id).is_none() && fx.get(id).is_none());
        // a working size the frame (a tile's box) doesn't fit: carried still, worked on within it
        let mut small = EffectCache::default();
        small.update(&gpu.scenes[0], 1, 64, &p.file);
        assert_eq!(small.nested(id).and_then(|n| n.smaller), Some(64));
        assert!(small.get(id).is_some_and(|r| r.is_undrawn()));
        // an effect the GPU doesn't run among them: made on the processor
        let mut blurred = gpu.clone();
        let mut blur = crate::effects::Effect::new(blurred.new_id(), crate::effects::GAUSSIAN_BLUR);
        blur.kind = crate::effects::EffectKind::GaussianBlur { radius: 2.0, clip_to_bounds: true };
        blurred.scenes[0].layers[0].drawings[0].layers[0].effects.push(blur);
        let mut fx = EffectCache::default();
        fx.update(&blurred.scenes[0], 1, cap, &p.file);
        assert!(fx.nested(id).is_none() && fx.get(id).is_some_and(|r| !r.is_undrawn()));
        // a perspective alone: carried too, the frame covering as much more of its canvas as the
        // perspective may carry its picture over (a quarter of it to the left, a tenth down)
        use crate::distort::Perspective;
        fn fx_of(p: &mut Project) -> &mut Vec<crate::effects::Effect> {
            &mut p.scenes[0].layers[0].drawings[0].layers[0].effects
        }
        let mut leaning = crate::effects::Effect::new(gpu.new_id(), crate::effects::PERSPECTIVE);
        let offsets = [Vec2::new(-0.25, 0.0), Vec2::ZERO, Vec2::ZERO, Vec2::new(0.0, 0.1)];
        leaning.kind = crate::effects::EffectKind::Perspective(Perspective { offsets });
        let mut bent = gpu.clone();
        *fx_of(&mut bent) = vec![leaning.clone()];
        let mut fx = EffectCache::default();
        fx.update(&bent.scenes[0], 1, cap, &p.file);
        let carried = fx.nested(id).cloned().unwrap();
        assert_eq!(carried.effects, vec![leaning.kind.clone()]);
        let (a, past) = (plain.area, |share: f32, side: u32| (share * side as f32).ceil() as i32 + 1);
        let reach = IRect::new(a.x0 - past(0.25, a.width()), a.y0 - 1, a.x1 + 1, a.y1 + past(0.1, a.height()));
        // (past the canvas too: the layer's place may show it there)
        assert_eq!(carried.area, reach);
        assert!(fx.get(id).unwrap().is_undrawn());
        // another perspective's frame is another picture
        let mut other = bent.clone();
        fx_of(&mut other)[0].kind = crate::effects::EffectKind::Perspective(Perspective {
            offsets: [Vec2::new(-0.25, 0.0), Vec2::ZERO, Vec2::ZERO, Vec2::new(0.0, 0.11)],
        });
        let mut fx = EffectCache::default();
        fx.update(&other.scenes[0], 1, cap, &p.file);
        assert_ne!(fx.nested(id).unwrap().key, carried.key);
        // among adjustments the perspective is the processor's
        let mut among = gpu.clone();
        fx_of(&mut among).push(leaning.clone());
        let mut fx = EffectCache::default();
        fx.update(&among.scenes[0], 1, cap, &p.file);
        assert!(fx.nested(id).is_none() && fx.get(id).is_some_and(|r| !r.is_undrawn()));
        // a pixelate after the perspective works over the box it drew into: the processor's
        let mut after = bent.clone();
        let mut cells = crate::effects::Effect::new(after.new_id(), crate::effects::PIXELATE);
        cells.kind = crate::effects::EffectKind::Pixelate { cell_size: 4, pivot: Vec2::new(0.5, 0.5) };
        fx_of(&mut after).push(cells);
        let mut fx = EffectCache::default();
        fx.update(&after.scenes[0], 1, cap, &p.file);
        assert!(fx.nested(id).is_none() && fx.get(id).is_some_and(|r| !r.is_undrawn()));
        // a perspective carrying the picture past the working size: carried too, drawn smaller
        // there as the processor draws it, the frame reaching a little further (where the
        // picture mixed back may land) as far as a picture of its canvas does
        let (mut tight, within) = (EffectCache::default(), a.width().max(a.height()) + 4);
        tight.update(&bent.scenes[0], 1, within, &p.file);
        let smaller = tight.nested(id).cloned().unwrap();
        assert_eq!((smaller.smaller, smaller.effects.clone()), (Some(within), vec![leaning.kind.clone()]));
        assert_eq!(smaller.area.intersect(carried.area), carried.area);
        assert_eq!(smaller.area.intersect(crate::raster::reach_of(96, 96)), smaller.area);
        assert_ne!(smaller.key, carried.key);
        assert!(tight.get(id).unwrap().is_undrawn());
    }

    /// Frames drawn ahead taken in within their budget (half the processor's): past it those
    /// farthest ahead of the frame shown are let go of first, playing round the clip's end.
    #[test]
    fn frames_drawn_ahead_stay_within_their_budget_the_farthest_let_go_first() {
        let mut p = Project::new("a", 128, 128, 24);
        let mut row = p.new_animation_layer("Frames");
        let mut drawings = Vec::new();
        for f in 1..=8u32 {
            let mut d = p.new_drawing(f, 1);
            d.layers[0].pixels = Raster::new(128, 128);
            d.layers[0].pixels.paste(0, 0, 64, 64, &[(f * 30) as u8, 0, 0, 255].repeat(64 * 64));
            drawings.push(d);
        }
        row.drawings = drawings;
        let id = p.new_symbol("Eight", (128, 128), 24, vec![row]);
        let s = p.symbol(id).cloned().unwrap();
        let mut made = SymbolPictures::of(&p.file);
        let mut owed = HashMap::new();
        for f in 1..=8 {
            let _ = clip_frame_cut(&p.symbols, &s, f, (128, 128), &mut made, &mut vec![p.scenes[0].id]);
            owed.insert((id, f), f);
        }
        let one = made.bytes_of(&[(id, 1)]);
        assert!(one > 0);
        let mut here = SymbolPictures::of(&p.file);
        // room for three frames drawn ahead; the frame shown is 6, the clip plays round
        here.set_processor_budget(6 * one);
        here.take_ahead(&made, &owed, 6, 8);
        let kept: HashSet<u32> = here.frames_made().into_iter().map(|((_, f), _)| f).collect();
        assert_eq!(kept, [6, 7, 8].into(), "the nearest ahead kept");
        assert!(here.ahead_bytes() <= 3 * one);
        assert_eq!(here.ahead_room(), 0);
        // on to frame 8: what comes after it (1 and 2) is nearer than what lies behind (6, 7)
        here.take_ahead(&made, &owed, 8, 8);
        let kept: HashSet<u32> = here.frames_made().into_iter().map(|((_, f), _)| f).collect();
        assert_eq!(kept.len(), 3);
        assert!(kept.contains(&8) && !kept.contains(&5), "{kept:?}");
    }

    /// A picture drawn when read (a symbol layer laid out for the GPU gives one, read when what
    /// holds it is drawn on the processor) kept every frame drawn on its way until it was done: a
    /// big rig's frame held some 900 MB more at once, past what a tablet's allocator gives blocks
    /// of a tile's size, then let all of it go. Within its budget the frames it keeps at once stay
    /// near the budget, it draws as quickly, and the picture is the same.
    #[test]
    fn a_picture_drawn_when_read_keeps_the_frames_on_its_way_within_a_budget() {
        // a rig of limbs, each a clip of two parts of its own, each part a clip wholly painted
        const LIMBS: usize = 12;
        let side = 128;
        let mut p = Project::new("s", side, side, 24);
        let mut limbs = Vec::new();
        for k in 0..LIMBS {
            let mut parts = Vec::new();
            for j in 0..2 {
                let mut row = p.new_animation_layer("Part");
                let mut d = p.new_drawing(1, 1);
                let a = 40 + (k * 2 + j) as u8 * 8;
                d.layers[0].pixels.paste(0, 0, side, side, &[a, 255 - a, 90, 160].repeat((side * side) as usize));
                row.drawings = vec![d];
                let id = p.new_symbol(&format!("Part {k}.{j}"), (side, side), 24, vec![row]);
                parts.push(p.new_symbol_layer("Use", id, Vec2::ZERO));
            }
            let mut row = p.new_animation_layer("Limb");
            let mut d = p.new_drawing(1, 1);
            d.layers = parts;
            row.drawings = vec![d];
            let id = p.new_symbol(&format!("Limb {k}"), (side, side), 24, vec![row]);
            limbs.push(p.new_symbol_layer("Use", id, Vec2::ZERO));
        }
        let mut row = p.new_animation_layer("Rig");
        let mut d = p.new_drawing(1, 1);
        d.layers = limbs;
        row.drawings = vec![d];
        let rig = p.new_symbol("Rig", (side, side), 24, vec![row]);
        let scene = p.scenes[0].id;
        let frame = u64::from(side * side * 4);
        let src = p.sources(None, 4096);
        assert_eq!(src.most, DRAWN_WHEN_READ_MOST);
        let drawn = |most: u64| {
            let sources = Sources { most, ..(*src).clone() };
            let started = Instant::now();
            let (picture, peak) = sources.draw_counting(rig, 1, (side, side), &[scene]);
            (picture, peak, started.elapsed())
        };
        // every frame on the way kept (as before), then within a budget of four of them
        let budget = 4 * frame;
        let (before, before_peak, before_took) = drawn(u64::MAX);
        let (now, now_peak, now_took) = drawn(budget);
        println!(
            "a rig of {LIMBS} limbs of 2 parts drawn when read: frames kept at once {} KB before, {} KB within a {} KB \
             budget; drawn in {:.1} ms before, {:.1} ms now",
            before_peak >> 10,
            now_peak >> 10,
            budget >> 10,
            before_took.as_secs_f64() * 1000.0,
            now_took.as_secs_f64() * 1000.0
        );
        assert!(before_peak >= (LIMBS as u64 * 3) * frame, "{before_peak}");
        assert!(now_peak <= budget + frame, "{now_peak}");
        assert!(now_took <= before_took * 3 + Duration::from_millis(100), "{now_took:?} against {before_took:?}");
        assert_eq!(now.read_rect(now.bounds()), before.read_rect(before.bounds()));
        assert!(now.pixel(5, 5)[3] > 0);
    }

    /// A frame left owed by a pass (past the frames' budget, to be drawn ahead) and drawn after by
    /// `draw_owed` is drawn and kept as the canvas drawing it itself does: the same pixels, and its
    /// own frame alone kept, the frame inside it laid out with its picture drawn when read (kept
    /// with the layout), never every frame drawn on the way (a big rig's owed frame drew 159 of
    /// them, 600 MB, all kept).
    #[test]
    fn frames_drawn_once_owed_are_kept_as_the_canvas_keeps_them() {
        let p = rig();
        let (inner, outer) = (p.symbols[0].clip.id, p.symbols[1].clip.id);
        let past_budget = || {
            let mut pictures = SymbolPictures { gpu: true, ..SymbolPictures::of(&p.file) };
            pictures.set_frames_budget(Some(1024));
            pictures
        };
        let picture = |q: &Project| q.scenes[0].layers[0].drawings[0].layers[0].pixels.clone();
        let kept = |pictures: &SymbolPictures| {
            pictures.frames_made().into_iter().map(|(key, _)| key).collect::<HashSet<(Id, u32)>>()
        };
        // the canvas drawing it itself
        let mut canvas = p.clone();
        let mut own = past_budget();
        canvas.show_symbols(0, None, 1, &mut own);
        let want = picture(&canvas);
        // left owed, then drawn
        let mut ahead = p.clone();
        let mut pictures = past_budget();
        pictures.set_drawn_ahead(true);
        ahead.make_symbols(0, None, 1, &mut pictures);
        let owed = pictures.owed().to_vec();
        assert_eq!(owed, [(outer, 1)]);
        assert!(kept(&pictures).is_empty(), "nothing drawn on the processor yet");
        pictures.set_drawn_ahead(false);
        ahead.draw_owed(0, None, &owed, &mut pictures);
        assert!(ahead.show_kept_symbols(0, None, 1, &mut pictures));
        let got = picture(&ahead);
        assert_eq!(got.read_rect(got.bounds()), want.read_rect(want.bounds()));
        assert_eq!(kept(&own), [(outer, 1)].into());
        assert_eq!(kept(&pictures), kept(&own), "kept as the canvas keeps them");
        let laid = pictures.laid.get(&(inner, 1, (200, 150))).expect("the frame inside laid out");
        assert!(laid.picture.is_unpacked(), "its picture drawn and kept with it");
    }

    /// What a copy drew and laid out, taken in by another copy of the same pictures (a thread
    /// drawing ahead going on with a newer job): the frames and the layouts' drawn pictures it
    /// lacks, shared, so the next pass there draws nothing again; a layout it has whose picture
    /// isn't drawn takes the drawn one.
    #[test]
    fn what_a_copy_drew_is_taken_in_and_not_drawn_again() {
        let p = rig();
        let (inner, outer) = (p.symbols[0].clip.id, p.symbols[1].clip.id);
        let mut start = SymbolPictures { gpu: true, ..SymbolPictures::of(&p.file) };
        start.set_frames_budget(Some(1024));
        // the copy: frame 1 laid out and its owed frame drawn
        let mut copy = start.clone();
        let mut there = p.clone();
        copy.set_drawn_ahead(true);
        there.make_symbols(0, None, 1, &mut copy);
        let owed = copy.owed().to_vec();
        copy.set_drawn_ahead(false);
        there.draw_owed(0, None, &owed, &mut copy);
        // the other copy laid frame 1 out itself, its pictures not drawn
        let mut here = start.clone();
        let mut shown = p.clone();
        here.set_drawn_ahead(true);
        shown.make_symbols(0, None, 1, &mut here);
        assert!(!here.laid.get(&(inner, 1, (200, 150))).unwrap().picture.is_unpacked());
        let drawn = copy.frames.get(&(outer, 1)).unwrap().pixels.tile_addresses();
        here.take_drawn(copy);
        assert_eq!(here.frames.get(&(outer, 1)).unwrap().pixels.tile_addresses(), drawn, "shared");
        assert!(here.laid.get(&(inner, 1, (200, 150))).unwrap().picture.is_unpacked());
        // the next pass owes nothing and draws nothing
        let mut again = p.clone();
        here.set_drawn_ahead(true);
        again.make_symbols(0, None, 1, &mut here);
        assert!(here.owed().is_empty());
        assert_eq!(here.frames.get(&(outer, 1)).unwrap().pixels.tile_addresses(), drawn);
    }

    /// A frame drawn elsewhere (ahead of need) taken in with its cut to a holder's canvas, also
    /// where the frame itself is kept already without that cut: the layer showing it finds it.
    #[test]
    fn frames_taken_in_bring_their_cuts_to_the_canvas() {
        let p = rig();
        let s = p.symbols[1].clone();
        let mut here = SymbolPictures::of(&p.file);
        let _ = clip_frame(&p.symbols, &s, 1, &mut here, &mut vec![p.scenes[0].id]);
        let mut there = here.clone();
        let cut = clip_frame_cut(&p.symbols, &s, 1, (120, 80), &mut there, &mut vec![p.scenes[0].id]);
        assert!(here.kept_cut(s.clip.id, 1, (120, 80)).is_none());
        here.take_ahead(&there, &[((s.clip.id, 1), 1)].into(), 1, 3);
        let taken = here.kept_cut(s.clip.id, 1, (120, 80)).unwrap();
        assert_eq!(taken.read_rect(taken.bounds()), cut.read_rect(cut.bounds()));
    }

    /// With a frames' budget smaller than the shown symbol's frames take on the GPU (its own and
    /// those inside it), the symbol layer is drawn on the processor as without the GPU (its
    /// picture made, no layout), the same pixels; with room for them, laid out.
    #[test]
    fn a_symbol_past_the_frames_budget_is_drawn_on_the_processor() {
        let p = rig();
        let mut cpu = p.clone();
        cpu.show_symbols(0, None, 1, &mut SymbolPictures::of(&p.file));
        let want = cpu.scenes[0].layers[0].drawings[0].layers[0].pixels.clone();
        let laid = |budget: u64| {
            let mut gpu = p.clone();
            let mut pictures = SymbolPictures { gpu: true, ..SymbolPictures::of(&p.file) };
            pictures.set_frames_budget(Some(budget));
            gpu.show_symbols(0, None, 1, &mut pictures);
            let l = gpu.scenes[0].layers[0].drawings[0].layers[0].clone();
            (l, pictures.frames_taken)
        };
        let (l, taken) = laid(1024);
        assert!(l.symbol.as_ref().is_some_and(|u| u.nested.is_none()));
        assert!(!l.pixels.is_undrawn());
        assert_eq!(taken, 0);
        assert_eq!(l.pixels.read_rect(l.pixels.bounds()), want.read_rect(want.bounds()));
        let (l, taken) = laid(1 << 20);
        let n = l.symbol.as_ref().and_then(|u| u.nested.clone()).unwrap();
        assert!(l.pixels.is_undrawn());
        // (its own frame and the one inside it)
        let frames = n.in_order();
        assert_eq!(frames.len(), 2);
        assert_eq!(
            taken,
            frames.iter().map(|f| u64::from(f.area.width()) * u64::from(f.area.height()) * 4).sum::<u64>()
        );
    }

    /// A point looked up in a symbol's frame laid out gives the picture's pixel under it where
    /// nothing is placed between pixels, so a thumbnail or the pipette needn't draw it.
    #[test]
    fn a_point_looked_up_in_a_frame_laid_out_is_the_drawn_pictures_pixel() {
        let mut p = rig();
        // unturned, moved by whole pixels
        if let Some(l) = p.symbols[1].clip.layers[0].drawings[0].layers.first_mut() {
            l.transform = Transform::default();
            l.transform.position = Vec2::new(7.0, 3.0);
        }
        let mut pictures = SymbolPictures { gpu: true, ..SymbolPictures::of(&p.file) };
        p.show_symbols(0, None, 1, &mut pictures);
        let l = &p.scenes[0].layers[0].drawings[0].layers[0];
        let n = l.symbol.as_ref().and_then(|u| u.nested.clone()).unwrap();
        let mut thumb_reads = 0;
        for (x, y) in [(0, 0), (5, 5), (20, 15), (47, 33), (46, 32), (16, 13), (17, 13), (119, 79), (60, 60)] {
            let c = crate::nested::colour_under(&l.pixels, Some(&n), None, x as f32 + 0.5, y as f32 + 0.5);
            assert!(l.pixels.is_undrawn(), "not drawn to be looked up");
            thumb_reads += 1;
            let drawn = cpu_pixel(&rig_moved(), x, y);
            assert_eq!(c.map(|v| (v * 255.0).round() as u8), drawn, "({x}, {y})");
        }
        assert_eq!(thumb_reads, 9);
    }

    fn rig_moved() -> Project {
        let mut p = rig();
        if let Some(l) = p.symbols[1].clip.layers[0].drawings[0].layers.first_mut() {
            l.transform = Transform::default();
            l.transform.position = Vec2::new(7.0, 3.0);
        }
        p
    }

    fn cpu_pixel(p: &Project, x: u32, y: u32) -> [u8; 4] {
        let mut p = p.clone();
        p.show_symbols(0, None, 1, &mut SymbolPictures::of(&p.file));
        p.scenes[0].layers[0].drawings[0].layers[0].pixels.pixel(x, y)
    }
}
