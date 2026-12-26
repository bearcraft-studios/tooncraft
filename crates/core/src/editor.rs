//! The editor: a project open on one scene, a frame and a layer chosen, a tool in hand, and every
//! command the interfaces offer (drawing, the timeline, playback, onion skin, undo), as plain
//! Rust both apps and the tests drive.

use std::borrow::Cow;

use tooncraft_engine::brush::BlendMode;
use tooncraft_engine::brush::stroke::Colours;
use tooncraft_engine::brush::{BrushMode, BrushSettings, Sample, StrokeBuilder};
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::fill::{self, FillBlend, FillSettings, Pour};
use tooncraft_engine::geom::{Affine, Vec2};
use tooncraft_engine::history::History;
use tooncraft_engine::layered::{Layered, clip_part_with_guides, drawing_items, drawing_part_with_guides, row_items};
use tooncraft_engine::mask::Masking;
use tooncraft_engine::onion::{Ghost, OnionOrder, OnionSkin};
use tooncraft_engine::paint::{PaintMode, StrokePaint};
use tooncraft_engine::palette::Swatch;
use tooncraft_engine::playback::{Loop, Player};
use tooncraft_engine::project::{AnimationLayer, Clip, Drawing, Id, MAX_FPS, MIN_FPS, Project};
use tooncraft_engine::projfile::{EditState, SceneView};
use tooncraft_engine::raster::Raster;
use tooncraft_engine::smudge::Smudge;
use tooncraft_engine::timeline::ROOM_PAST_END;
use tooncraft_engine::transform::place;
use tooncraft_engine::view::View;
use tooncraft_gpu::{Frame, FrameItem, FrameLayer, FrameSelection, UNMOVED};

use crate::brush_editor::{self, BrushEdit};
use crate::brushes::{self, BrushLibrary};
pub use step_name::Step;

pub mod ahead;
mod alpha_lock;
mod auto_fill;
mod blend;
pub mod bone_bind;
pub mod bone_cards;
pub mod bone_tool;
pub mod camera;
mod canvas_pick;
pub mod cell_strip;
mod clip_library;
mod clipboard;
pub(crate) mod context_ahead;
pub mod crop;
mod effect_list;
pub mod effect_menu;
mod effects;
mod flatten;
pub(crate) mod frame_work;
pub mod gradients;
pub mod grid;
mod group_loop;
mod groups;
pub mod guides;
mod held;
pub mod hierarchy;
mod in_hand;
mod keys;
mod library_clipboard;
pub mod liquify;
pub(crate) mod lock_check;
pub mod markers;
mod masks;
pub mod mesh_tool;
mod multi;
pub(crate) mod outside;
mod paper;
mod path_tool;
mod paths;
mod pegs;
mod pen_button;
mod plugin_edit;
pub use pen_button::{PenButtonAction, PenButtonOutcome, PenButtonSource};
pub mod perspective_effect;
pub mod pipette;
mod psd;
pub mod reorder;
pub mod row_merge;
mod select_tool;
mod selection;
mod separate;
mod shape_assist;
mod shapes;
pub(crate) mod sound;
pub mod step_name;
pub(crate) mod svg_import;
mod symbols;
pub(crate) mod symbols_ahead;
pub(crate) mod text;
pub mod text_edit;
pub(crate) mod timeline_drag;
pub mod tool_banner;
pub(crate) mod transform;
mod undo_store;
pub mod vector;
mod vector_smudge;
pub mod video;
pub mod warp_effect;
pub mod well_opacity;

pub use bone_bind::{BindingState, BoneBindingRow, BoneBindingsPage};
pub use bone_tool::{BoneBar, BoneGizmo, BoneKite, BoneMode};
pub use clip_library::{
    ClipAction, ClipActionState, ClipLibraryItem, ClipLibraryView, LIBRARY_SORTS, LibraryDropTarget, LibraryItemKind,
    LibraryTab,
};
pub use crop::{CropGizmo, CropHandle, CropLabel};
pub use effects::{EffectCard, EffectChoice, EffectControl, EffectGroup, EffectInfo, EffectRow, EffectRowKind};
pub(crate) use flatten::{DrawnFrame, RowsWork};
pub use grid::{DrawingMenuAt, GridCell, GridPicture, GridRect, GridView, GridWindow, KeyPress};
pub use groups::Refused;
pub use keys::{
    KEY_ROWS, KeyLabelRelease, KeyLabelSlide, KeyMenuAction, KeyRowAction, KeyRowInfo, KeyTrack, NO_KEY_TO_EASE,
    key_menu_action_label, key_row_action_label,
};
pub use liquify::LiquifyModeRow;
pub use masks::MaskMenu;
pub use mesh_tool::{MeshBar, MeshGizmo, MeshMode, MeshPrompt};
pub use path_tool::{PathMode, PathStyle, PointGizmo};
pub use reorder::{DragPreview, LayerList, ListDragView, SwipeButton, SwipeOutcome, SwipeView};
pub(crate) use row_merge::MergeWork;
pub use select_tool::{SelectionAction, SelectionDash, SelectionMode, SelectionOverlay};
pub use shapes::{ICON_BOX, ShapePreset, preset_picture};
pub use symbols::{LOOP_MODES, SymbolCard, SymbolPath};
pub use text_edit::{TextGizmo, TextInputState, TextMenuItem, TextMove, TextQuad};
pub use transform::{
    GizmoLine, GizmoPoint, GizmoPolyline, ScalingMode, TransformAction, TransformField, TransformGizmo, TransformMenu,
    TransformMenuItem, TransformValues,
};
pub use vector::OPEN_AREA;
use vector::{VectorKind, VectorStroke};
pub use warp_effect::{WarpAnswer, WarpPrompt};

/// Empties drawing layer `l` of what is drawn on it, the picture and what it is drawn from alike,
/// so that nothing cleared comes back when the picture is drawn again (the next stroke on a vector
/// layer draws all its shapes again): a pixel layer's picture, a vector layer's shapes, a path
/// layer's path and the keys of its points, a text layer's text. A symbol's picture is its clip's:
/// left. Whether anything was there.
fn clear_drawn(l: &mut tooncraft_engine::project::DrawingLayer) -> bool {
    if l.is_symbol() {
        return false;
    }
    if l.is_path() {
        let Some(art) = l.path.as_mut().filter(|a| !a.is_empty()) else { return false };
        art.shape.subpaths.clear();
        art.corners.clear();
        l.keyframes.channels.retain(|c| !tooncraft_engine::vector::path_layer::shapes_path(&c.id));
        l.redraw();
        return true;
    }
    if l.is_text() {
        let Some(art) = l.text.as_mut().filter(|a| !a.is_empty()) else { return false };
        art.text.clear();
        l.redraw();
        return true;
    }
    let mut had = !l.pixels.is_clear();
    if let Some(art) = l.vector.as_mut() {
        had |= !art.is_empty();
        art.shapes.clear();
    }
    l.pixels.clear();
    had
}

/// The tools of the left bar, top to bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum Tool {
    Pointer,
    Selection,
    Brush,
    Eraser,
    Smudge,
    Fill,
    Pipette,
    Text,
    Path,
    /// The bone tool, in the left bar while a rig is selected (not one of the usual tools).
    Bone,
    /// The mesh tool, in the left bar while a Mesh effect is selected (not one of the usual tools).
    Mesh,
}

impl Tool {
    pub const ALL: [Tool; 9] = [
        Tool::Pointer,
        Tool::Selection,
        Tool::Brush,
        Tool::Eraser,
        Tool::Smudge,
        Tool::Fill,
        Tool::Pipette,
        Tool::Text,
        Tool::Path,
    ];

    /// Whether the tool has the size and strength sliders in the top bar.
    pub fn has_brush(self) -> bool {
        matches!(self, Tool::Brush | Tool::Eraser | Tool::Smudge)
    }
}

/// The brush a brush tool holds (by its id, in the library) and the tool's size and strength
/// sliders.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolBrush {
    pub brush: String,
    /// The size slider (0..1 of the brush's least to greatest size) and the strength slider.
    pub size: f32,
    pub strength: f32,
    /// The other brushes' own size and strength as the tool last left them, by id (never the
    /// brush held's: its own are the two above).
    pub others: std::collections::BTreeMap<String, (f32, f32)>,
    /// The collection the library shows for this tool (its id): the one last shown in it, kept
    /// between runs; none (or one gone) shows the held brush's.
    pub collection: Option<String>,
}

impl ToolBrush {
    fn new(id: &str) -> ToolBrush {
        ToolBrush { brush: id.to_owned(), size: 0.1, strength: 1.0, others: Default::default(), collection: None }
    }

    /// The tool takes brush `id` (its default size `default_size`): the brush it held leaves its
    /// size and strength behind, and the new one takes up its own, or its default size at full
    /// strength the first time.
    fn take(&mut self, id: &str, default_size: f32) {
        self.hold(id, default_size, true);
    }

    /// As [`ToolBrush::take`]; `leave` false forgets the size and strength of the brush held (one
    /// gone from the library, or none chosen yet).
    fn hold(&mut self, id: &str, default_size: f32, leave: bool) {
        if self.brush == id {
            return;
        }
        let was = std::mem::replace(&mut self.brush, id.to_owned());
        if leave {
            self.others.insert(was, (self.size, self.strength));
        }
        let (size, strength) = self.others.remove(id).unwrap_or((default_size, 1.0));
        self.size = size.clamp(0.0, 1.0);
        self.strength = strength.clamp(0.0, 1.0);
    }

    /// Every brush's own size and strength, the held one's too.
    fn infos(&self) -> std::collections::BTreeMap<String, (f32, f32)> {
        let mut all = self.others.clone();
        all.insert(self.brush.clone(), (self.size, self.strength));
        all
    }
}

/// The tools that hold a brush, in the order the editor keeps them.
pub const BRUSH_TOOLS: [Tool; 3] = [Tool::Brush, Tool::Eraser, Tool::Smudge];

/// The default brush of each brush tool, in that order.
const DEFAULT_HELD: [&str; 3] = [brushes::DEFAULT_BRUSH, brushes::DEFAULT_ERASER, brushes::DEFAULT_SMUDGE];

/// A new drawing's length (Settings › General › Default Drawing Length, 1 by default).
pub const DEFAULT_DRAWING_LENGTH: u32 = 1;

/// The way a finger or mouse points on the screen (radians, 0 toward the top, clockwise): to the
/// right, as a touch with no lean reads, so a stamp that follows the pen's way stays unturned.
pub const NO_LEAN: f32 = std::f32::consts::FRAC_PI_2;

/// How many recent colours are kept (app-wide), and how many the picker shows.
pub const RECENT_KEPT: usize = 30;
pub const RECENT_COLOURS: usize = 10;

/// How many steps can be undone.
pub const UNDO_STEPS: usize = 100;

/// The most memory the undo history's pictures may hold beyond what the project shows, and the
/// least it is given: a share of the device's memory between them (see [`undo_budget_for`]). Past
/// it the oldest steps go, the newest always kept. By the count alone, 100 steps that each change a
/// whole 4096² layer (a fill, a clear, a merge) held 6.4 GB.
pub const UNDO_BYTES_MOST: u64 = 1 << 30;
pub const UNDO_BYTES_LEAST: u64 = 256 << 20;

/// The most bytes of files the undo history's pictures moved out of memory may take (past it the
/// oldest steps are let go of, as without a folder for them).
pub const UNDO_STORED_MOST: u64 = 4 << 30;

/// The undo history's budget on a device of `total` bytes of memory (none known: the most): an
/// eighth of it, within [`UNDO_BYTES_LEAST`]..[`UNDO_BYTES_MOST`].
pub fn undo_budget_for(total: Option<u64>) -> u64 {
    total.map_or(UNDO_BYTES_MOST, |t| (t / 8).clamp(UNDO_BYTES_LEAST, UNDO_BYTES_MOST))
}

/// The most memory the effects' pictures kept for frames out of sight may hold (so that a scene
/// played again shows them without making them again), and the least they are given: a
/// sixteenth of the device's memory between them (see [`kept_effects_budget_for`]).
pub const KEPT_EFFECTS_MOST: u64 = tooncraft_engine::effects::KEPT_BYTES;
pub const KEPT_EFFECTS_LEAST: u64 = 64 << 20;

/// The budget of the effects' kept pictures on a device of `total` bytes of memory (none known:
/// the most): a sixteenth of it, within [`KEPT_EFFECTS_LEAST`]..[`KEPT_EFFECTS_MOST`].
pub fn kept_effects_budget_for(total: Option<u64>) -> u64 {
    total.map_or(KEPT_EFFECTS_MOST, |t| (t / 16).clamp(KEPT_EFFECTS_LEAST, KEPT_EFFECTS_MOST))
}

/// The most memory the budgets count on in a 32-bit build, however much the device has: such a
/// build reaches 4 GB at most (3 GB on a 32-bit system), the app's code, the runtime and the
/// project's own pictures among it.
pub const ADDRESSABLE_32_BIT: u64 = 3 << 30;

/// The memory the budgets share out ([`undo_budget_for`], [`kept_effects_budget_for`]) on a device
/// of `total` bytes (none known), in a build whose pointers are `pointer_bits` wide: the device's,
/// but in a 32-bit build no more than [`ADDRESSABLE_32_BIT`] (none known counting as that much).
pub fn budget_memory(total: Option<u64>, pointer_bits: u32) -> Option<u64> {
    if pointer_bits >= 64 {
        return total;
    }
    Some(total.map_or(ADDRESSABLE_32_BIT, |t| t.min(ADDRESSABLE_32_BIT)))
}

/// The notice when pictures couldn't be unpacked for want of memory.
pub const MEMORY_SHORT: &str = "Not enough memory to show every picture";
/// The notice of a stroke wholly past its layer's area.
pub const OUTSIDE_LAYER: &str = "Outside the layer's area";
/// The notice of a stroke laid only in part, its layer's picture reaching as far as a picture may
/// (see [`tooncraft_engine::raster::MOST_REACH_PIXELS`]): on a layer moved, turned or scaled far
/// from the page.
pub const PAST_REACH: &str = "This layer can't grow any farther";

/// `pixels` (a layer's picture) made to reach over `page` (the page's stroke area in its own
/// pixels) before a stroke on it, as far as a picture may (see
/// [`tooncraft_engine::raster::Raster::reach_toward`]): all of it, or as much of it round the
/// canvas as fits; where the stroke begins on the page past that (`start`, in its own pixels), as
/// much of it round there as fits.
fn reach_for_stroke(pixels: &mut Raster, page: tooncraft_engine::geom::IRect, start: Option<Vec2>) {
    let mut round = pixels.clone();
    let all = round.reach_toward(page);
    let past = |r: tooncraft_engine::geom::IRect, s: Vec2| {
        s.x < r.x0 as f32 || s.y < r.y0 as f32 || s.x >= r.x1 as f32 || s.y >= r.y1 as f32
    };
    match start.filter(|s| !all && s.is_finite() && past(round.reach(), *s)) {
        Some(s) => {
            let half = (tooncraft_engine::raster::MOST_REACH_PIXELS as f64).sqrt() as f32 / 2.0;
            pixels.reach_toward(page.intersect(tooncraft_engine::geom::IRect::around(s, half)));
        }
        None => *pixels = round,
    }
}

/// The device's memory, bytes, where the system says (Android and Linux).
pub(crate) fn memory_total() -> Option<u64> {
    meminfo("MemTotal:")
}

/// The device's memory free for the taking now, bytes, where the system says (Android and Linux).
pub(crate) fn memory_available() -> Option<u64> {
    meminfo("MemAvailable:")
}

/// The line `key` of the system's memory facts, bytes.
fn meminfo(key: &str) -> Option<u64> {
    if !cfg!(any(target_os = "android", target_os = "linux")) {
        return None;
    }
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = text.lines().find_map(|l| l.strip_prefix(key))?;
    let kb: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
    Some(kb * 1024)
}

/// Marks the picture of a symbol's paper filling everything (see `SymbolUse::fills`) apart from
/// the symbol layer's own: its id with this bit (layers' ids never reach it).
const FILL_BIT: u64 = 1 << 62;

/// The gap kept around the canvas when it is fitted to the screen, interface units.
pub const FIT_MARGIN: f32 = 50.0;

/// A two-finger gesture ending with the canvas turned this close (radians) to square with the
/// screen leaves it square.
pub const SQUARE_UP_WITHIN: f32 = 0.06;

/// How long (seconds) the canvas takes to glide to where a two-finger gesture's end puts it (a
/// quick pinch's refit, a turn squared): its zoom, turn and place each eased cubic in and out.
pub const VIEW_GLIDE: f64 = 0.12;

/// The view on its way from `from` to `to`, from when the clock first stepped it (`start`); the
/// view it last showed (any other change to the view calls the glide off).
#[derive(Clone, Copy, Debug)]
struct Glide {
    from: View,
    to: View,
    start: Option<f64>,
    shown: View,
}

/// A layer the colour button is bound to instead of the brush's colours (the front swatch the
/// colour the picker edits, the back one the other).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bound {
    /// A text layer: its Color in front, its Stroke Color behind.
    Text(Id),
    /// A path layer: its stroke in front and its fill behind, or (`fill_first`: the stroke clear,
    /// the fill not) the fill in front, the slot the picker starts on going by what shows.
    Path { id: Id, fill_first: bool },
}

/// What an undo step puts back: the project and where the editor was in it.
#[derive(Clone, Debug)]
struct Snapshot {
    project: Project,
    scene: usize,
    /// The symbol clip open (none: the scene).
    open: Option<Id>,
    frame: u32,
    layer: usize,
    /// What was selected.
    selection: Option<tooncraft_engine::selection::Selection>,
    /// The rows, layers and drawings selected beside the selected ones.
    secondary: (Vec<Id>, Vec<Id>, Vec<Id>),
    /// A Liquify session's map then, and whether this step is one of its strokes (gone from
    /// undo and redo when the session ends).
    liquify: liquify::LiquifySnapshot,
    liquify_step: bool,
    /// Where the canvases cropped had their top left then (see [`Editor::origins`]).
    origins: Vec<(Option<Id>, Vec2)>,
    /// Keyframe mode's rows and keys selected then (by what each is); and those on the step's
    /// other side (after it for an undo step, before it for a redo step).
    keys: KeysThen,
    keys_other: Option<KeysThen>,
    /// The transform tool's box round paths cut along the selection, and round selected points,
    /// as they were then.
    boxes: (Option<transform::CutBox>, Option<transform::points::PointsBox>),
    /// The bytes of pictures it holds beyond the state on the step's other side (see
    /// [`Project::pixel_bytes_beyond`]).
    held: u64,
    /// What the step from here to its other side did (none: a state not yet a step).
    name: Option<Step>,
}

/// Keyframe mode's rows and keys selected at a moment (by what each is).
type KeysThen = keys::KeyPick;

/// The names that are no undo steps, as they are at a moment: the project's (Info's Name) and each
/// symbol clip's, video's and sound's (the Library's Rename), by what they name.
struct Names {
    project: String,
    clips: Vec<(Id, String)>,
    videos: Vec<(Id, String)>,
    sounds: Vec<(Id, String)>,
}

impl Names {
    fn of(p: &Project) -> Names {
        Names {
            project: p.name.clone(),
            clips: p.symbols.iter().map(|s| (s.clip.id, s.clip.name.clone())).collect(),
            videos: p.videos.iter().map(|v| (v.id, v.name.clone())).collect(),
            sounds: p.sounds.iter().map(|s| (s.id, s.name.clone())).collect(),
        }
    }

    /// Gives `p` (the project an undo step brings back) these names, where it holds what they
    /// name. A clip is reached to be changed only when its name differs (the others stay shared
    /// with the step).
    fn keep(&self, p: &mut Project) {
        p.name.clone_from(&self.project);
        for (id, name) in &self.clips {
            if p.symbol(*id).is_some_and(|s| s.clip.name != *name)
                && let Some(s) = p.symbol_mut(*id)
            {
                s.clip.name.clone_from(name);
            }
        }
        for (id, name) in &self.videos {
            if let Some(v) = p.videos.iter_mut().find(|v| v.id == *id) {
                v.name.clone_from(name);
            }
        }
        for (id, name) in &self.sounds {
            if let Some(s) = p.sounds.iter_mut().find(|s| s.id == *id) {
                s.name.clone_from(name);
            }
        }
    }
}

/// What lays a stroke's stamps: paint (the brush and the eraser) or a smudge.
enum Painter {
    Paint(Box<StrokePaint>),
    Smudge(Smudge),
}

/// A stroke under way.
struct Stroke {
    builder: StrokeBuilder,
    paint: Painter,
    /// Where it paints: the scene (or the symbol clip entered), the animation layer (by index),
    /// the drawing and its layer.
    scene: usize,
    symbol: Option<Id>,
    layer: usize,
    drawing: Id,
    drawing_layer: Id,
    /// The editor before the stroke (and before any drawing or layer it made), and the drawing
    /// layer chosen then.
    before: Snapshot,
    chosen_before: usize,
    /// On a vector layer: what the stroke makes of it.
    vector: Option<VectorStroke>,
    /// With a selection, a smudge's: the mask it stays inside and the layer before it.
    held: Option<(Raster, Raster)>,
    /// The map from the canvas into the layer's own pixels (its transform undone), and the
    /// layer's turn on the canvas.
    back: Affine,
    turn: f32,
    /// The symmetry guide's copies of each stamp, in the layer's own pixels (none without it).
    copies: Vec<Affine>,
    /// The pixels the line's reach to the pen (shown, not laid) covers now, and the pen's time
    /// when it was shown.
    tail: tooncraft_engine::geom::IRect,
    tail_at: Option<f64>,
    /// A wet stroke's (or a smudge's) stamps waiting to go down with the rest of their frame's
    /// (see [`WET_FRAME`]), and that frame (counted from the stroke's first sample's time).
    wet_frame: Option<(i64, f64)>,
    wet_pending: Vec<tooncraft_engine::brush::Dab>,
    /// How many samples those stamps are of (see `Editor::samples_unlaid`).
    wet_samples: usize,
    /// How often pixels had been left out past the most a picture may reach when it began (see
    /// [`tooncraft_engine::raster::cut_here`]), and whether it has said that it left some out.
    cut_at: u64,
    told_cut: bool,
    /// Where it began (canvas pixels), where known.
    first: Option<Vec2>,
}

/// A wet brush's and a smudge's stamps go down a frame's at a time: those of every sample within
/// this long (seconds, a frame at 60 Hz), counted from the stroke's first sample, mix the picture
/// together, as the reference lays a display frame's stamps in one pass.
pub const WET_FRAME: f64 = 1.0 / 60.0;

/// A pixel stroke's reach to the pen (see `Editor::show_tail`) is shown again at most this often
/// (seconds of the pen's time): once a screen's frame.
pub const TAIL_EVERY: f64 = 1.0 / 60.0;

/// How long the fill tool's press must last before a drag along changes the threshold (seconds).
pub const FILL_HOLD: f64 = 0.5;

/// A fill poured by a pointer still down.
struct FillPress {
    /// The editor before the fill: its undo step, taken when the pointer lifts.
    before: Snapshot,
    /// Where it was poured (screen), when, and the threshold then.
    at: Vec2,
    down: f64,
    threshold_then: u8,
    /// While the press drags the threshold: the threshold as dragged, and the pointer's last
    /// place across and time.
    threshold: f32,
    last: Option<(f32, f64)>,
    /// When the fill was last poured and how long that took (seconds), to space the previews.
    poured: f64,
    took: f64,
    /// The threshold moved since the last pour.
    stale: bool,
}

/// A drawing (or a group of rows' cell) being retimed by one of its grips.
#[derive(Clone, Debug)]
struct Retime {
    before: Snapshot,
    /// The drawings retimed: the one whose grip is held first, then the others selected with it.
    drawings: Vec<Id>,
    /// The group of rows whose cell is retimed instead.
    group: Option<Id>,
    /// The end grip (else the start's).
    end: bool,
    frames: i32,
}

/// The screen the canvas shows on: its size and the interface's parts over it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
    /// Screen units per interface unit.
    pub density: f32,
    /// What the bars cover: left, top, right, bottom (screen units).
    pub insets: [f32; 4],
}

impl Default for Viewport {
    fn default() -> Viewport {
        Viewport { width: 1.0, height: 1.0, density: 1.0, insets: [0.0; 4] }
    }
}

/// One drawing's cell in a timeline row.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CellInfo {
    /// The drawing's id, and a number that changes whenever its cell's pictures would.
    pub id: u64,
    pub version: u64,
    pub start: u32,
    pub length: u32,
    /// Whether nothing is drawn on it.
    pub clear: bool,
    /// The frame (from 0 at its first) from which its cell's pictures hold: its last key.
    pub held_from: u32,
    /// Whether it is the drawing on the current frame of the selected row, or selected beside it
    /// (it shows the same way).
    pub selected: bool,
    pub secondary: bool,
}

/// One row of the timeline.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct RowInfo {
    /// Its place among the scene's rows (rows inside a folded group aren't shown), and its id.
    pub index: u32,
    pub id: u64,
    /// Selected beside the selected row (swiped in).
    pub secondary: bool,
    /// How deep it is in groups (0 at the top level).
    pub depth: u32,
    /// A group of rows (its cell spans `span_start` to `span_end`, 0 for the scene's end), and
    /// whether it is folded.
    pub group: bool,
    pub collapsed: bool,
    pub span_start: u32,
    pub span_end: u32,
    /// A group of rows whose cell is the selected one (it is selected and the current frame is on
    /// its cell): grips on its ends.
    pub group_selected: bool,
    /// A group of rows: changes whenever its cell's pictures would (0 for a row of drawings).
    pub group_version: u64,
    /// A looping group of rows whose own keys don't change its look: how its cell's pictures
    /// repeat (see `group_cell_strip`); none for any other row.
    pub group_loop: Option<cell_strip::GroupLoop>,
    /// The scene's camera: one cell over the whole scene (`span_start` 1, `span_end` 0), a camera
    /// in every frame of it.
    pub camera: bool,
    /// A transform layer: one cell over the whole scene (`span_start` 1, `span_end` 0), its
    /// pattern over it; a tap on it opens its menu (`Session::row_cell_menu`).
    pub transform_layer: bool,
    /// A video row: one cell over its clip (`span_start` 1, `span_end` 0), the video's pattern in
    /// it; no drawings shown.
    pub video: bool,
    /// A sound row (its cells show waveforms: see `Session::cell_wave`), and whether it is muted.
    pub sound: bool,
    pub muted: bool,
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    /// The row's own onion skin is on.
    pub onion_skin: bool,
    /// The scene's fill reference.
    pub fill_reference: bool,
    /// Its transparency is locked (Lock Transparency).
    pub alpha_lock: bool,
    /// Masked by the row under it (its row shows the mask's arrow).
    pub clipped: bool,
    /// A guide row: shown while working, never rendered (its row shows the guide's marker).
    pub guide: bool,
    pub selected: bool,
    pub cells: Vec<CellInfo>,
    /// The lines keyframe mode's property rows take under it (their headers counted; none while
    /// keyframe mode is off or its properties don't show).
    pub key_lines: u32,
}

/// One layer of the current drawing, as the Layers panel shows it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DrawingLayerInfo {
    pub id: u64,
    /// Its place in the drawing's list (layers inside a folded group aren't shown).
    pub index: u32,
    /// Selected beside the selected layer (swiped in).
    pub secondary: bool,
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    /// The drawing's fill reference.
    pub fill_reference: bool,
    /// Its transparency is locked (Lock Transparency).
    pub alpha_lock: bool,
    /// Masked by the layer under it (its row shows the mask's arrow).
    pub clipped: bool,
    /// A guide layer: shown while working, never rendered (its row shows the guide's marker).
    pub guide: bool,
    pub selected: bool,
    /// Changes whenever its thumbnail would.
    pub version: u64,
    /// A vector layer (its badge shows a curve, not a pixel grid), and what the Properties panel
    /// calls its kind.
    pub vector: bool,
    /// A group (its badge shows a folder; its triangle folds it), whether it is folded, and how deep
    /// the layer is in groups (0 at the top level).
    pub group: bool,
    /// A symbol layer (its badge shows a chain link).
    pub symbol: bool,
    /// A path layer (its badge shows the path tool's nib), and a vector group (a group of path
    /// layers only: its badge shows a folder holding a curve).
    pub path: bool,
    /// A text layer (its badge shows the text tool's letter).
    pub text: bool,
    pub vector_group: bool,
    pub collapsed: bool,
    pub depth: u32,
    pub kind_label: String,
    /// The glyph on its type badge (see [`layer_badge`]).
    pub badge: crate::icons::Icon,
    /// Of no kind yet (+ › Layer's, empty): no badge, "Layer" in the Properties panel, no cards.
    pub untyped: bool,
}

/// A drawing layer's type badge: a vector group's folder holding a curve, a group's folder, a
/// symbol's chain, a path layer's nib, a text layer's letter, a vector layer's curve, and a pixel
/// layer's grid of pixels (what + › Layer makes).
pub fn layer_badge(l: &tooncraft_engine::project::DrawingLayer, vector_group: bool) -> crate::icons::Icon {
    use crate::icons::Icon;
    match () {
        _ if vector_group => Icon::BadgeVectorGroup,
        _ if l.is_group() => Icon::ActionGroup,
        _ if l.is_symbol() => Icon::BadgeSymbol,
        _ if l.is_path() => Icon::Path,
        _ if l.is_text() => Icon::Text,
        _ if l.is_vector() => Icon::BadgeVector,
        _ => Icon::BadgePixel,
    }
}

/// Everything the timeline shows.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TimelineInfo {
    pub frame: u32,
    pub length: u32,
    /// The last frame a tap can reach (room past the end).
    pub reach: u32,
    pub fps: u32,
    pub scene_name: String,
    pub playing: bool,
    pub onion_skin: bool,
    /// The onion skin is on with a neighbour out of its pegs: its button shows in the Destructive
    /// colour.
    pub onion_pegs: bool,
    pub looping: bool,
    /// The loop's first and last frames (unset: frame 1 / the clip's last), shown while it is on
    /// as a band over the ruler's numbers ([`crate::chrome::markers::loop_band`]).
    pub loop_first: u32,
    pub loop_last: u32,
    pub magnetic: bool,
    pub keyframe_mode: bool,
    /// The scene's timeline frame width (interface units): each scene keeps its own.
    pub frame_width: f32,
    /// The height its timeline was dragged to (interface units), none for its own: each clip keeps
    /// its own (see [`crate::chrome::timeline_height_dragged`]).
    pub dragged_height: Option<f32>,
    /// Some layer of the scene has effects (the FX button shows), and whether the FX switch is on.
    pub has_effects: bool,
    pub effects_enabled: bool,
    /// Whether the FX button is lit: the switch on and the tool in hand one that shows effects
    /// (see [`Editor::effects_lit`]).
    pub effects_lit: bool,
    pub expanded: bool,
    /// Counts the scenes opened from the scenes popover (picked or added): each opening closes the
    /// Layers and Properties panels, as it collapses the timeline.
    pub scene_openings: u64,
    /// The rows, the top one first; the paper's row comes after them.
    pub rows: Vec<RowInfo>,
    /// The scene's frame markers, sorted by their first frame (the ruler is 50 tall with any, a
    /// strip of them over its numbers; 30 without).
    pub markers: Vec<markers::MarkerInfo>,
    pub background_visible: bool,
    /// The colour the paper's cell is drawn in: the paper's own colour (`0xRRGGBB`), not what its
    /// colour keys make of it at the current frame.
    pub paper_colour: u32,
    /// The paper's row is the selected one (the rows then have none selected): its whole cell
    /// framed (a [`crate::chrome::COLUMN_LINE`] accent line inside its edge) and the current
    /// frame's column not boxed on it.
    pub paper_selected: bool,
    /// The paper's row: its place (after the last row: its menu's and renaming's index), its name
    /// and whether it is locked.
    pub paper_index: u32,
    pub paper_name: String,
    pub paper_locked: bool,
    /// The lines keyframe mode's property rows take under the paper's row (as a row's
    /// `key_lines`).
    pub paper_key_lines: u32,
    /// The selected row's drawing on the current frame exists (the delete button shows).
    pub has_drawing: bool,
}

pub struct Editor {
    pub project: Project,
    history: History<Snapshot>,
    /// The most bytes of pictures the undo history may hold (see [`UNDO_BYTES_MOST`]).
    undo_budget: u64,
    /// The most bytes the effects' pictures kept for frames out of sight may hold (see
    /// [`kept_effects_budget_for`]).
    effects_budget: u64,
    /// The steps the budget has let go of (for the log).
    undo_dropped: u64,
    /// Where the undo history moves its oldest steps' pictures when it holds more than its budget
    /// (none: they are let go of).
    undo_store: Option<undo_store::UndoStore>,
    scene: usize,
    frame: u32,
    layer: usize,
    /// The drawing layer painted on, counted from the top of the drawing's stack.
    drawing_layer: usize,
    /// The rows and drawing layers selected beside the selected one (never it), and the drawings
    /// selected beside the current one, in the order they were added.
    secondary_rows: Vec<Id>,
    secondary_layers: Vec<Id>,
    secondary_drawings: Vec<Id>,
    tool: Tool,
    /// No tool in hand: an effect was added or picked while a tool that shows the layers without
    /// their effects was (see [`Editor::tool_resting`]).
    tool_resting: bool,
    /// The bone or mesh tool that gave way to the transform tool because its effect went out of
    /// sight (see [`Editor::tools_give_way`]): back in hand once the effect shows again.
    gave_way: Option<Tool>,
    /// Who asks for the next undo or redo ("a two-finger tap"), for the log.
    undo_asked: Option<&'static str>,
    /// Rows are being rasterized or merged on a thread of their own (see `crate::rasterize_job`): nothing
    /// else changes the project meanwhile.
    rasterizing: bool,
    /// The tool in hand before the last change of tool (the pen's button goes back to it).
    tool_before: Tool,
    /// Settings' Pen Button: what the pen's side button does.
    pen_button: PenButtonAction,
    /// The pen's buttons as last heard held: through its pointer's events, and as keys.
    pen_buttons_held: (bool, bool),
    /// The brushes, and the one each brush tool holds.
    library: BrushLibrary,
    tool_brushes: [ToolBrush; 3],
    /// The brush being edited in the brush editor.
    editing: Option<BrushEdit>,
    /// The brush editor's tab last picked: it opens on it while the brush has it.
    brush_tab: brush_editor::EditorTab,
    /// The library changed since it was last kept.
    library_changed: bool,
    /// Counts strokes, each one's random stamps seeded by it.
    strokes: u64,
    /// The paint load each brush's last stroke left (by the brush's id), for brushes that don't
    /// reload after a stroke; a brush picked starts afresh.
    loads_left: Vec<(String, f32)>,
    /// The pen's latest time (seconds), for the speed controls.
    pen_time: Option<f64>,
    /// A run of a pointer's moves is being taken in at once (a frame's): the line's reach to the
    /// pen is shown once, after the last of them (see [`Editor::moves_taken`]).
    moves_held: bool,
    /// The pen's latest tilt (0 upright to 1 flat) and the way it leans on the screen (radians,
    /// 0 toward the top, clockwise), for the tilt controls.
    pen_tilt: f32,
    pen_orientation: f32,
    fallback: BrushSettings,
    colour: Rgba,
    /// The second swatch, the hue kept while the colour is grey, and the colours painted with
    /// last (newest first).
    secondary: Rgba,
    hue: f32,
    recent: Vec<Swatch>,
    pub onion: OnionSkin,
    onion_enabled: bool,
    pub looping: Loop,
    magnetic: bool,
    /// Settings › General › Split Existing Drawings When Adding New Drawings.
    split_drawings: bool,
    /// Settings › General › Quick Layer Delete Button: the trash (and the delete key) deletes the
    /// selected rows rather than the selected layers.
    quick_delete_rows: bool,
    /// The open clip's own (Settings' Drawings rows edit them; each clip keeps its own, made by the
    /// workflow it was made for): the workflow (keyframing or traditional), a new drawing's length
    /// (frames) and whether new drawings start on the first frame rather than the current one.
    keyframing: bool,
    drawing_length: u32,
    first_frame_start: bool,
    /// Settings: the least smoothing a stroke gets, and whether pausing goes back to the frame
    /// playback started on (kept in `play_from`).
    min_smoothing: f32,
    /// Settings' Override Smoothing Settings: Show Gap, Catch Up When Stroke Ends and Adjust With
    /// Speed for every brush in place of its own (none: each brush's own).
    smoothing_overrides: Option<(bool, bool, bool)>,
    reset_on_pause: bool,
    /// Settings › General › Follow the Camera Layer During Playback.
    follow_camera: bool,
    play_from: u32,
    keyframe_mode: bool,
    /// The open scene's timeline frame width (interface units).
    frame_width: f32,
    /// The height the open clip's timeline was dragged to (interface units), none for its own.
    timeline_height: Option<f32>,
    /// A press on the timeline's header under way (it may drag the height).
    header_press: Option<timeline_drag::HeaderPress>,
    /// What each scene keeps of its own (by its clip's id) while another clip is open: its onion
    /// skin switch, loop, timeline mode, frame width and dragged height.
    scene_views: Vec<(Id, SceneView)>,
    /// The same for each symbol clip opened, by its clip's id.
    symbol_views: Vec<(Id, SceneView)>,
    /// Whose own the fields above hold: the clip open when they were last taken up.
    viewing: ViewOf,
    /// The export settings the project keeps.
    pub(crate) export: tooncraft_engine::projfile::ProjectExport,
    timeline_expanded: bool,
    /// Counts the scenes opened from the scenes popover (see [`TimelineInfo::scene_openings`]).
    scene_openings: u64,
    player: Player,
    /// What playback runs over while it plays (a change starts a new run where the frame is).
    play_key: Option<sound::PlayKey>,
    view: View,
    viewport: Viewport,
    /// The screen's real pixels to the inch, once told (see [`Editor::touch_growth`]).
    screen_ppi: Option<f32>,
    /// The view is the fitted one, and follows the screen's changes.
    fitted: bool,
    /// The Layers or Properties panel's column docked over the canvas's area (screen units, at
    /// its left and right): a fitted canvas is fitted beside it (see [`Editor::set_panel_column`]).
    panel: [f32; 2],
    /// The screen's height the keyboard covers at its bottom (screen units; see
    /// [`Editor::set_keyboard_cover`]).
    keyboard: f32,
    /// The view gliding to where a two-finger gesture's end put it (see [`VIEW_GLIDE`]).
    glide: Option<Glide>,
    /// The screen changed while a press was on the canvas: the fit waits for the press to end, so a
    /// stroke stays where it is drawn (the timeline growing under a first stroke moved the canvas).
    refit_after_press: bool,
    stroke: Option<Stroke>,
    /// Settings' Shape Assist, and the stroke under way it watches.
    shape_settings: shape_assist::ShapeAssistSettings,
    /// How long a key of the frames grid is held before it lifts to be dragged (Settings' Drag and
    /// Drop Hold Delay), seconds.
    keyframe_hold: f64,
    shaping: Option<shape_assist::Shaping>,
    /// The last stroke's shape kept for Shape Assist's Edit Shape.
    shape_edit: Option<shape_assist::ShapeEdit>,
    /// The pipette's loupe and the pointer moving it.
    pp: pipette::Pipette,
    /// The fill tool's settings, and whether they changed since they were last kept.
    fill: FillSettings,
    settings_changed: bool,
    /// A fill poured by the pointer that is still down (a gesture calls it off).
    filling: Option<FillPress>,
    retime: Option<Retime>,
    /// The last undo step's key while a slider keeps changing the same thing.
    merging: Option<MergeKey>,
    /// The canvas is shown mirrored across (x) or up and down (y).
    flip: (bool, bool),
    /// The pointer drawing is a finger (its speed read in coarser time steps).
    finger: bool,
    /// A picture another app copied, on the system's clipboard: its stamp, and whether it was
    /// copied after anything here (Paste takes it then).
    system_picture: Option<(u64, bool)>,
    /// A Paste asked for that picture (see [`Editor::take_system_paste`]).
    system_paste_wanted: bool,
    /// The lines round an area the fill found open (canvas points), and when it did (see
    /// [`Editor::fill_flash`]).
    fill_flash: Option<(Vec<Vec<Vec2>>, f64)>,
    /// Settings › Tools › Brush › Merge Vector Brush Strokes If Possible.
    merge_vector_strokes: bool,
    /// Settings' Only Erase Selected Path Layers.
    only_erase_paths: bool,
    /// Settings' Only Smudge Selected Path Layers.
    only_smudge_paths: bool,
    /// Settings › Tools › Automatic Pixel Edit Mode Switching (see
    /// [`Editor::pixel_edit_target`]). Off until the settings say (their default is on).
    pixel_edit_switching: bool,
    /// Settings › General › Umbrella Row Visibility is Always Visible: the header over a layer's
    /// own property rows shows whether or not it has effects.
    umbrella_always: bool,
    /// Settings › General › Only Show Properties with Keyframes.
    only_keyed_rows: bool,
    /// Settings' Vector Workflow Preference is Vector Group: a vector brush's strokes become path
    /// layers in groups.
    vector_groups: bool,
    /// Settings › Tools › Path › Create Vector Groups: a new path at the top level goes into a new
    /// open group.
    create_vector_groups: bool,
    /// Settings' Merge Down Pixel and Vector Layers After Pasting, and the one pasted layer to
    /// merge down when the transform tool is put away.
    merge_after_paste: bool,
    /// Settings › Drawing Layer Merge Behaviour (0 Separate, 1 Separate if Animated, 2 Always
    /// Rasterize): how the row menu's Merge Down joins two drawings.
    merge_behaviour: usize,
    merge_pasted: Option<Id>,
    /// A notice for the interface to show once.
    notice: Option<std::borrow::Cow<'static, str>>,
    /// How long the notice takes to fade when it isn't the usual time (an undo's).
    notice_fade: Option<f32>,
    /// Keyframe mode's picked property row and key; Settings' keyframe options and the easing new
    /// keys take.
    key_pick: keys::KeyPick,
    /// A press on a keyframe mode property row's label: a tap or a swipe (see `keys::swipe`).
    key_label: Option<keys::LabelPress>,
    /// Keyframe mode's groups of rows opened into their rows.
    key_groups_open: std::collections::HashSet<keys::KeyGroup>,
    /// Keyframe mode's rows hidden, by the timeline row they show under (its id).
    key_hidden: std::collections::HashMap<Id, std::collections::BTreeSet<keys::KeyTrack>>,
    /// The "no keyframes selected" alert is up (the curves button with no key to show).
    curves_alert: bool,
    /// The property row menu's Migrate Legacy Keyframes is asking first (for the layer its block
    /// shows).
    migrate_asking: Option<keys::KeyHome>,
    /// Settings' Show Keyframes for: All Layers (every row's property rows in keyframe mode).
    keys_for_all: bool,
    /// Settings' Only Show Properties of the Selected Effect.
    only_selected_effect: bool,
    auto_keys: bool,
    first_frame_key: bool,
    default_easing: tooncraft_engine::easing::Easing,
    /// Effects are shown (the timeline's FX switch), worked on within Settings' render quality
    /// (0 low … 3 ultra); the pictures they made for the frame last drawn.
    effects_enabled: bool,
    effect_quality: usize,
    /// Settings' Theme is Light: the canvas's surround and what is drawn over it follow.
    light: bool,
    effects: tooncraft_engine::effects::EffectCache,
    /// The effect whose settings card shows; the effect colour the picker edits in place of the
    /// brush's (the Properties tab it is on, and the effect), with the brush's hue kept.
    effect_pick: Option<Id>,
    /// The effects selected beside it (swiped in to the right), in the order they were added.
    secondary_effects: Vec<Id>,
    colour_target: Option<(effects::Well, f32)>,
    /// The gradient stop the picker edits, whether the colour picker is open (the gradient's
    /// canvas gizmo shows only then), a press on that gizmo and the stop whose Delete a press
    /// the canvas handed it made due (for the interface to offer).
    gradient_stop: usize,
    picker_open: bool,
    gradient_press: Option<gradients::GizmoPress>,
    gradient_delete: Option<u32>,
    /// The drawing guides' state beyond the project's (the Edit Guides page, a handle held, the
    /// stroke's hold).
    ge: guides::GuideEdit,
    /// The transform tool's options and its press under way.
    xf: transform::TransformState,
    /// The crop tool, while it is in hand (Settings › Info's Crop).
    crop: Option<crop::CropSession>,
    /// Where each canvas Apply Crop changed has its top left, in the pixels of the canvas it had
    /// when the project opened (by the window's offset each time): the scenes' (none) and each
    /// symbol clip's (its id); one never cropped at (0, 0). Undo and redo keep its content where
    /// it shows by it.
    origins: Vec<(Option<Id>, Vec2)>,
    /// The selection and the pixels it lifted.
    sel: selection::SelectionState,
    /// The path tool's options, the points it has selected and its press under way.
    pt: path_tool::PathToolState,
    /// The bone tool's options, the bone selected and its press under way.
    bt: bone_tool::BoneToolState,
    mt: mesh_tool::MeshToolState,
    wf: warp_effect::WarpEffectState,
    pf: perspective_effect::PerspectiveEffectState,
    /// The Bone Bindings page and Edit Bone Binding.
    bb: bone_bind::BindState,
    /// The text tool's press under way, the text being edited, the last tap (to count taps in a
    /// row) and Settings' Drag in Text Tool (a drag in a box selects).
    text_press: Option<text_edit::TextPress>,
    text_edit: Option<text_edit::TextEdit>,
    last_text_tap: Option<text_edit::LastTap>,
    caret_blink: Option<text_edit::CaretBlink>,
    text_drag_selects: bool,
    /// The onion skin's neighbour the transform tool moves out of its pegs (its distance), and
    /// the press moving it.
    peg_edit: Option<i32>,
    peg_drag: Option<pegs::PegDrag>,
    /// What Copy put by for Paste (kept while other projects are opened), and, once a project was
    /// opened since, put by with it: the clips, videos and sounds it needs from the project it was
    /// copied in (see `clipboard`).
    clipboard: Option<clipboard::Copied>,
    clipboard_stash: Option<clipboard::Stash>,
    /// Copied rows' parents in the transform hierarchy then (row, parent).
    clipboard_links: Vec<(Id, Id)>,
    /// The copied rows' and layers' file names in the project they were copied in (what bones
    /// bound to them name), by id.
    clipboard_names: std::collections::HashMap<Id, String>,
    /// A press on a row of the Layers panel or the timeline, and the drag it may become.
    drag: Option<reorder::ListDrag>,
    /// A row swiped to the left whose actions show (or are going back), and what the last one
    /// tapped left to the interface.
    reveals: Vec<reorder::Reveal>,
    swipe_outcome: Option<reorder::SwipeOutcome>,
    /// A locked group a move would have left or joined: the alert asking to unlock it.
    locked_prompt: Option<groups::LockedGroup>,
    /// The frames grid's press, its last tap and Select Multiple.
    grid: grid::GridState,
    /// The symbol clips entered to edit, the innermost last (none: the scene is open).
    entered: Vec<symbols::Entered>,
    /// What the pictures kept to draw quicker belong to (see `frame_work`).
    kept: frame_work::Kept,
    /// The pictures of symbol clips' frames made for the symbol layers shown.
    symbol_pictures: tooncraft_engine::symbol::SymbolPictures,
    /// The symbols' pictures a frame's made ones took the place of: let go of once the session is
    /// (see [`Editor::take_let_go`]).
    let_go: Option<tooncraft_engine::symbol::SymbolPictures>,
    /// The thread drawing symbol layers' frames past the GPU's budget ahead of need (see
    /// `symbols_ahead`), and whether the canvas leaves them to it (else it draws them itself).
    ahead: symbols_ahead::SymbolsAhead,
    drawn_ahead: bool,
    /// The scene, symbol clip and frame of the last frame drawn that owed symbols' frames to the
    /// thread; and one the thread drew that still owed them, drawn by the canvas itself next.
    owed_at: Option<((usize, Option<Id>), u32)>,
    ahead_inline: Option<((usize, Option<Id>), u32)>,
    /// The frame whose owed symbols' frames were last asked of the thread by name.
    owed_named: Option<((usize, Option<Id>), u32)>,
    /// Settings' symbol context (the clips a symbol was entered from, drawn behind it): shown,
    /// and how strongly; its picture, made when it is first drawn (shown while it is made again
    /// for the same place); and the frames of the symbols in it drawn on the way, kept for the
    /// next time it is made.
    symbol_context: (bool, f32),
    context_picture: Option<symbols::ContextShown>,
    context_symbols: tooncraft_engine::symbol::SymbolPictures,
    /// The thread making that picture while the canvas leaves it to it (with the symbols drawn
    /// ahead, see `context_ahead`), and the number of the picture last asked of it.
    context_ahead: context_ahead::ContextAhead,
    context_asked: Option<u64>,
    /// The Library sheet's tab, select mode and search.
    clip_library: clip_library::LibraryState,
    /// The smudge tool's Liquify: its settings, its session and its stroke.
    lq: liquify::LiquifyState,
    /// A smudge stroke over vector content under way.
    vsmudge: Option<Box<vector_smudge::VectorSmudge>>,
    /// The tool picked from the bar whose name shows over the canvas, and when.
    /// The tool just picked from the bar, when, and a bone or mesh mode's own words.
    tool_banner: Option<(Tool, f64, Option<&'static str>)>,
    revision: u64,
    /// How many of the revision's steps left the scene's sound as it was: playback's frames and the
    /// view's moves (see `heard_revision`).
    unheard: u64,
    /// Changes with what the frame shows, the view aside (see [`Editor::view_changed`]): a frame
    /// drawn again for a move of the view alone keeps its pictures and its composite.
    shown_revision: u64,
    /// The pictures the last frame was given were all there for this: what they belong to, the
    /// shown revision, and the scene, symbol clip and frame (see `frame_work`).
    pictures_current: Option<(frame_work::Kept, u64, frame_work::Place)>,
    /// The layers whose pictures a press called off (a stroke a second finger turned into a
    /// pinch), an undo or a redo brought back: until the next press each frame draws them as they
    /// are, unpacked at once if they were let go of meanwhile (away from the session: see
    /// `frame_work`), never a stand-in, for the canvas keeps showing what it showed for a
    /// stand-in's layer, and that was the picture before (see [`Editor::cancel_stroke`],
    /// [`Editor::restore`]).
    brought_back: std::collections::HashSet<Id>,
    /// A plugin's message under way: what it changes makes one step as it ends (see `plugin_edit`).
    plugin_step: Option<plugin_edit::PluginStep>,
    /// Strokes kept as steps, counted (for the plugins' `stroke.end`).
    strokes_kept: u64,
    /// Strokes started, counted (for the plugins' `stroke.start`).
    strokes_started: u64,
    /// Times the selection was set, counted (for the plugins' `selection.change`).
    selection_changes: u64,
    /// The area round the canvas as a plugin colours it (none: the theme's).
    surround_override: Option<u32>,
    /// The values of the app's own features plugins hold (`app.hold`).
    held: crate::app_values::Held,
    /// Brush engines outside the app (plugins'), asked as each paint stroke starts.
    stroke_engines: Option<std::sync::Arc<dyn outside::StrokeEngines>>,
    /// Clips' thumbnails the file of a project taken in came with, for the next save to write
    /// while those clips show the same, instead of drawing each (see `projfile::Thumbnails`).
    pub(crate) thumbnails_given: tooncraft_engine::projfile::Thumbnails,
}

/// A timeline frame width kept within the timeline's least and most (a width that isn't one: the
/// new scene's).
fn clamp_frame_width(w: f32) -> f32 {
    if w.is_finite() {
        w.clamp(crate::chrome::MIN_FRAME_WIDTH, crate::chrome::MAX_FRAME_WIDTH)
    } else {
        crate::chrome::FRAME_WIDTH
    }
}

/// A clip that keeps its own onion skin switch, loop, timeline mode and frame width: a scene (by
/// its place) or a symbol clip (by its id).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ViewOf {
    /// A scene, by its clip's id (its place in the list can change).
    Scene(Id),
    Symbol(Id),
}

/// The clip open in an editor: scene `scene`, or the symbol clip `symbol` entered.
pub(crate) fn open_clip(project: &mut Project, scene: usize, symbol: Option<Id>) -> Option<&mut Clip> {
    match symbol {
        Some(id) => project.symbol_mut(id).map(|s| &mut *s.clip),
        None => project.scenes.get_mut(scene),
    }
}

/// See [`open_clip`].
pub(crate) fn open_clip_of(project: &Project, scene: usize, symbol: Option<Id>) -> Option<&Clip> {
    match symbol {
        Some(id) => project.symbol(id).map(|s| &*s.clip),
        None => project.scenes.get(scene),
    }
}

/// Each drawing layer's picture's stamp in `project` (the scenes' and the symbol clips'), by the
/// layer's id: two the same hold the same pixels.
fn picture_stamps(project: &Project) -> std::collections::HashMap<Id, u64> {
    project.drawing_layers().map(|l| (l.id, l.pixels.stamp())).collect()
}

/// Moves the end of drawing `i` of `row` by `frames` (see [`Editor::retime_to`]).
fn retime_end_of(row: &mut AnimationLayer, i: usize, frames: i32, magnet: bool) {
    let Some((length, end)) = row.drawings.get(i).map(|d| (d.length, d.end())) else { return };
    let next = row.drawings.get(i + 1).map(|n| n.start);
    let mut change = i64::from(frames).max(1 - i64::from(length));
    if change > 0 {
        if let (false, Some(next)) = (magnet, next) {
            change = change.min(i64::from(next) - i64::from(end) - 1).max(0);
        }
        row.extend(i, change as u32);
    } else if change < 0 {
        // the later drawings come back with it when the next one touched it
        let pulls = magnet && next == Some(end + 1);
        for (k, d) in row.drawings.iter_mut().enumerate().skip(i) {
            if k == i {
                d.length = (i64::from(length) + change) as u32;
            } else if pulls {
                d.start = (i64::from(d.start) + change) as u32;
            }
        }
    }
}

/// Moves the start of drawing `i` of `row` by `frames`, its end staying put (see
/// [`Editor::retime_to`]); gives the new start. A piece of sound is trimmed: what it plays stays
/// where it was on the timeline, its start cut off (or given back, never before its sound's own).
fn retime_start_of(row: &mut AnimationLayer, i: usize, frames: i32, magnet: bool) -> Option<u32> {
    let (start, end) = row.drawings.get(i).map(|d| (d.start, d.end()))?;
    let before = i.checked_sub(1).and_then(|p| row.drawings.get(p)).map(|p| (p.start, p.end()));
    let floor = match before {
        Some((s, _)) if magnet => s + 1,
        Some((_, e)) => e + 1,
        None => 1,
    };
    // a piece of sound reaches back no further than its sound's first frame
    let played =
        row.drawings.get(i).and_then(|d| d.layers.iter().filter_map(|l| l.audio.as_ref()).map(|a| a.offset).min());
    let floor = played.map_or(floor, |offset| floor.max(start.saturating_sub(offset)));
    let new = (i64::from(start) + i64::from(frames)).clamp(i64::from(floor.min(start)), i64::from(end)) as u32;
    if let (Some((s, e)), true) = (before, magnet)
        && (e >= new || e + 1 == start)
        && let Some(p) = row.drawings.get_mut(i - 1)
    {
        // the drawing before gives up the frames taken or follows the start it touched
        p.length = new - s;
    }
    let d = row.drawings.get_mut(i)?;
    let moved = i64::from(new) - i64::from(start);
    for a in d.layers.iter_mut().filter_map(|l| l.audio.as_mut()) {
        a.offset = (i64::from(a.offset) + moved).clamp(0, i64::from(u32::MAX)) as u32;
    }
    d.start = new;
    d.length = end - new + 1;
    Some(new)
}

/// What changes in a row must share to make one undo step: what they change, on which layer, row or
/// effect, and which part of it (a control of an effect's, the keys eased; 0: no parts).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MergeKey {
    what: &'static str,
    id: Id,
    part: u64,
}

impl From<(&'static str, Id)> for MergeKey {
    fn from((what, id): (&'static str, Id)) -> MergeKey {
        MergeKey { what, id, part: 0 }
    }
}

/// Rows duplicated in `clip` (`(original, copy)` in `pairs`) linked into its transform hierarchy:
/// each copy at the end of the list of its original's parent, or of that parent's copy when it was
/// duplicated too (a copy of a row that followed nothing stays out).
pub(crate) fn link_duplicates(clip: &mut Clip, pairs: &[(Id, Id)]) {
    let before = clip.hierarchy.clone();
    clip.link_copies(
        pairs,
        |o| before.parent_of(o),
        |_, parent| pairs.iter().find(|(s, _)| *s == parent).map(|(_, c)| *c),
    );
}

impl Editor {
    pub fn new(project: Project) -> Editor {
        // the clip whose own the editor shows at first: the first scene
        let first = project.scenes.first().map_or(0, |c| c.id);
        let memory = budget_memory(memory_total(), usize::BITS);
        let mut e = Editor {
            project,
            history: History::new(UNDO_STEPS),
            undo_budget: undo_budget_for(memory),
            effects_budget: kept_effects_budget_for(memory),
            undo_dropped: 0,
            undo_store: None,
            scene: 0,
            frame: 1,
            layer: 0,
            drawing_layer: 0,
            secondary_rows: Vec::new(),
            secondary_layers: Vec::new(),
            secondary_drawings: Vec::new(),
            tool: Tool::Brush,
            tool_resting: false,
            gave_way: None,
            undo_asked: None,
            rasterizing: false,
            tool_before: Tool::Brush,
            pen_button: PenButtonAction::EraserAndBack,
            pen_buttons_held: (false, false),
            library: BrushLibrary::defaults(),
            tool_brushes: DEFAULT_HELD.map(ToolBrush::new),
            editing: None,
            brush_tab: brush_editor::EditorTab::Stroke,
            library_changed: false,
            strokes: 0,
            loads_left: Vec::new(),
            pen_time: None,
            moves_held: false,
            pen_tilt: 0.0,
            pen_orientation: NO_LEAN,
            fallback: BrushSettings::new_brush(),
            colour: Rgba::BLACK,
            secondary: Rgba::BLACK,
            hue: 0.0,
            recent: Vec::new(),
            onion: OnionSkin::default(),
            onion_enabled: false,
            looping: Loop::default(),
            magnetic: true,
            split_drawings: true,
            quick_delete_rows: false,
            keyframing: false,
            drawing_length: DEFAULT_DRAWING_LENGTH,
            first_frame_start: false,
            min_smoothing: 0.0,
            smoothing_overrides: None,
            reset_on_pause: false,
            follow_camera: true,
            play_from: 1,
            keyframe_mode: false,
            frame_width: crate::chrome::FRAME_WIDTH,
            timeline_height: None,
            header_press: None,
            scene_views: Vec::new(),
            symbol_views: Vec::new(),
            viewing: ViewOf::Scene(first),
            export: tooncraft_engine::projfile::ProjectExport::default(),
            timeline_expanded: false,
            scene_openings: 0,
            player: Player::default(),
            play_key: None,
            view: View::fit((1, 1), (1, 1)),
            viewport: Viewport::default(),
            screen_ppi: None,
            fitted: true,
            panel: [0.0; 2],
            keyboard: 0.0,
            glide: None,
            refit_after_press: false,
            stroke: None,
            shape_settings: shape_assist::ShapeAssistSettings::default(),
            keyframe_hold: grid::KEY_HOLD_SECONDS,
            shaping: None,
            shape_edit: None,
            pp: pipette::Pipette::default(),
            fill: FillSettings::default(),
            settings_changed: false,
            filling: None,
            retime: None,
            merging: None,
            flip: (false, false),
            finger: false,
            system_picture: None,
            system_paste_wanted: false,
            fill_flash: None,
            merge_vector_strokes: true,
            only_erase_paths: false,
            only_smudge_paths: false,
            pixel_edit_switching: false,
            umbrella_always: false,
            only_keyed_rows: false,
            vector_groups: false,
            create_vector_groups: false,
            merge_after_paste: false,
            merge_behaviour: 1,
            merge_pasted: None,
            notice: None,
            notice_fade: None,
            key_pick: keys::KeyPick::default(),
            key_label: None,
            key_groups_open: std::collections::HashSet::new(),
            key_hidden: std::collections::HashMap::new(),
            curves_alert: false,
            migrate_asking: None,
            keys_for_all: false,
            only_selected_effect: false,
            auto_keys: true,
            first_frame_key: true,
            default_easing: tooncraft_engine::easing::Easing::default(),
            effects_enabled: true,
            effect_quality: tooncraft_engine::effects::render::DEFAULT_QUALITY,
            light: false,
            effects: tooncraft_engine::effects::EffectCache::with_budget(kept_effects_budget_for(memory)),
            effect_pick: None,
            secondary_effects: Vec::new(),
            colour_target: None,
            gradient_stop: 0,
            picker_open: false,
            gradient_press: None,
            gradient_delete: None,
            ge: guides::GuideEdit::default(),
            xf: transform::TransformState::default(),
            crop: None,
            origins: Vec::new(),
            sel: selection::SelectionState::default(),
            pt: path_tool::PathToolState::default(),
            bt: bone_tool::BoneToolState::default(),
            mt: mesh_tool::MeshToolState::default(),
            wf: warp_effect::WarpEffectState::default(),
            pf: perspective_effect::PerspectiveEffectState::default(),
            bb: bone_bind::BindState::default(),
            text_press: None,
            text_edit: None,
            last_text_tap: None,
            caret_blink: None,
            text_drag_selects: false,
            peg_edit: None,
            peg_drag: None,
            clipboard: None,
            clipboard_stash: None,
            clipboard_links: Vec::new(),
            clipboard_names: std::collections::HashMap::new(),
            drag: None,
            reveals: Vec::new(),
            swipe_outcome: None,
            locked_prompt: None,
            grid: grid::GridState::default(),
            entered: Vec::new(),
            kept: frame_work::Kept::default(),
            symbol_pictures: tooncraft_engine::symbol::SymbolPictures::default().with_gpu(true),
            let_go: None,
            ahead: symbols_ahead::SymbolsAhead::default(),
            drawn_ahead: false,
            owed_at: None,
            ahead_inline: None,
            owed_named: None,
            symbol_context: (true, 0.5),
            context_picture: None,
            context_symbols: tooncraft_engine::symbol::SymbolPictures::default().within(symbols::CONTEXT_FRAMES_MOST),
            context_ahead: context_ahead::ContextAhead::default(),
            context_asked: None,
            clip_library: clip_library::LibraryState::default(),
            lq: liquify::LiquifyState::default(),
            vsmudge: None,
            tool_banner: None,
            revision: 1,
            unheard: 0,
            shown_revision: 1,
            pictures_current: None,
            brought_back: std::collections::HashSet::new(),
            plugin_step: None,
            strokes_kept: 0,
            strokes_started: 0,
            selection_changes: 0,
            surround_override: None,
            held: crate::app_values::Held::default(),
            stroke_engines: None,
            thumbnails_given: tooncraft_engine::projfile::Thumbnails::default(),
        };
        e.fit();
        e
    }

    pub(crate) fn changed(&mut self) {
        self.tools_give_way();
        self.revision = self.revision.wrapping_add(1);
        self.shown_revision = self.shown_revision.wrapping_add(1);
    }

    /// The bone tool works on the rig the Effects card has selected and the mesh tool on the Mesh
    /// effect selected: without it they give way to the transform tool. One whose effect went out of
    /// sight (a frame outside its drawing, another row) or away (its row deleted) comes back in hand
    /// once the effect shows again (the frame or row gone back to, the delete undone), unless a tool
    /// was picked, another effect selected or something transformed meanwhile. While playing, one
    /// whose effect is out of sight stays in hand: the frames go by, nothing is worked on.
    fn tools_give_way(&mut self) {
        let works = |e: &Editor, tool: Tool| match tool {
            Tool::Bone => e.rig_host().is_some(),
            Tool::Mesh => e.mesh_host().is_some(),
            _ => true,
        };
        let line = if !works(self, self.tool) {
            let tool = self.tool;
            let elsewhere = self.picked_effect_is_for(tool);
            if elsewhere && self.playing() {
                return;
            }
            let gone = self.effect_pick.is_some_and(|id| !self.has_effect(id));
            self.gave_way = (elsewhere || gone).then_some(tool);
            self.tool = Tool::Pointer;
            let why = match (elsewhere, gone) {
                (true, _) => "what it works on isn't shown here",
                (_, true) => "what it works on is gone",
                _ => "nothing for it is selected",
            };
            format!("the {} gave way to the transform tool: {why}", crate::applog::input::tool_name(tool))
        } else if self.tool == Tool::Pointer
            && let Some(tool) = self.gave_way.filter(|t| works(self, *t))
        {
            self.gave_way = None;
            self.tool = tool;
            format!("the {} back in hand: what it works on shows again", crate::applog::input::tool_name(tool))
        } else {
            return;
        };
        crate::applog::note_with(log::Level::Info, "tool", crate::applog::actions::TOOLS, &line);
    }

    /// Whether the effect selected is one `tool` works on (the bone tool's rig, the mesh tool's
    /// mesh), wherever in the open clip it is.
    pub(super) fn picked_effect_is_for(&self, tool: Tool) -> bool {
        use tooncraft_engine::effects::EffectKind;
        let Some(e) = self.effect_pick.and_then(|id| self.effect_anywhere(id)) else { return false };
        match tool {
            Tool::Bone => matches!(e.kind, EffectKind::Bones(_)),
            Tool::Mesh => matches!(e.kind, EffectKind::Mesh(_)),
            _ => false,
        }
    }

    /// Only the view moved (a pinch, a drag of the canvas, a glide): the screen is drawn again,
    /// what the frame shows stays as it is.
    fn view_changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.unheard = self.unheard.wrapping_add(1);
    }

    /// Playback stepped to another frame: shown as any change is, the scene's sound as it was.
    fn stepped(&mut self) {
        self.changed();
        self.unheard = self.unheard.wrapping_add(1);
    }

    /// What the scene's sound was gathered from: moves on with every change but playback's steps
    /// and the view's moves, which leave it as it was (gathering it again takes a walk over all the
    /// scene's frames).
    pub(crate) fn heard_revision(&self) -> u64 {
        self.revision.wrapping_sub(self.unheard)
    }

    /// The open scene's index.
    pub fn scene_index(&self) -> usize {
        self.scene
    }

    /// Changes whenever anything shown changes.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The clip open: the scene, or the symbol clip entered.
    pub fn clip(&self) -> Option<&Clip> {
        open_clip_of(&self.project, self.scene, self.open_symbol())
    }

    fn clip_mut(&mut self) -> Option<&mut Clip> {
        open_clip(&mut self.project, self.scene, self.entered.last().map(|e| e.clip))
    }

    /// The open clip's canvas: the project's, or a symbol clip's own.
    pub fn canvas_size(&self) -> (u32, u32) {
        match self.open_symbol().and_then(|id| self.project.symbol(id)) {
            Some(s) => (s.width, s.height),
            None => (self.project.width, self.project.height),
        }
    }

    pub fn frame(&self) -> u32 {
        self.frame
    }

    pub fn selected_layer(&self) -> usize {
        self.layer
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            project: self.project.clone(),
            scene: self.scene,
            open: self.open_symbol(),
            frame: self.frame,
            layer: self.layer,
            selection: self.sel.area.clone(),
            secondary: (self.secondary_rows.clone(), self.secondary_layers.clone(), self.secondary_drawings.clone()),
            liquify: self.liquify_snapshot(),
            liquify_step: false,
            origins: self.origins.clone(),
            keys: self.keys_now(),
            keys_other: None,
            boxes: (self.xf.cut.clone(), self.xf.points.clone()),
            held: 0,
            name: None,
        }
    }

    /// Keeps `before` (how things were before the change just made) as an undo step: what its
    /// pictures cost beside the project now counted, and the oldest steps let go of while the
    /// history holds more than its budget (the newest always kept).
    fn record_step(&mut self, name: Step, before: Snapshot) {
        // whatever the step did (a row retimed by its grip, a drawing made by a stroke), the rows
        // following others have their places as they are now, also once an undo comes back to them
        self.settle_groups();
        self.record_settled(name, before);
    }

    /// As [`Editor::record_step`], the groups settled already.
    fn record_settled(&mut self, name: Step, mut before: Snapshot) {
        // a step of its own ends a slider's run of merged changes
        self.merging = None;
        if matches!(
            name,
            Step::Stroke | Step::EraserStroke | Step::SmudgeStroke | Step::VectorStroke | Step::VectorEraserStroke
        ) {
            self.strokes_kept += 1;
        }
        // the transform tool used: it stays in hand where the bone tool gave way to it
        if matches!(name, Step::Transform | Step::Flip | Step::TransformReset | Step::Perspective | Step::Warp) {
            self.gave_way = None;
        }
        // a plugin's message makes one step of all it does (kept as it ends); one of the person's
        // meanwhile is a step of theirs, after what the plugin did till then
        if let Some(step) = self.plugin_step.as_mut().filter(|s| s.is_ours()) {
            step.taken += 1;
            self.shape_edit = None;
            return;
        }
        self.part_plugin_step(Some(&before.project));
        crate::applog::trail(
            "change",
            &format!(
                "{} at frame {}, row {}, with the {} (undo step {})",
                name.label(),
                self.frame,
                self.layer + 1,
                crate::applog::input::tool_name(self.tool),
                self.history.len() + 1
            ),
        );
        // a step taken: the shape kept for Edit Shape is no longer the last stroke's
        self.shape_edit = None;
        // a layer of no kind yet that something was put on keeps the kind it took
        if self.clip().is_some_and(|c| c.untyped_to_settle())
            && let Some(c) = self.clip_mut()
        {
            c.settle_untyped();
        }
        self.tell_taken_away(name, &before);
        before.name = Some(name);
        before.held = before.project.pixel_bytes_beyond(&self.project);
        self.history.record(before);
        self.bound_history();
    }

    /// How many of the oldest undo steps lie past the budget (the newest always kept).
    fn steps_past_budget(&self) -> usize {
        let steps = self.history.undo_steps();
        let mut total = 0u64;
        let mut keep = 0;
        for s in steps.iter().rev() {
            if keep > 0 && total.saturating_add(s.held) > self.undo_budget {
                break;
            }
            total = total.saturating_add(s.held);
            keep += 1;
        }
        steps.len() - keep
    }

    /// While the undo history's pictures hold more than its budget: the oldest steps' pictures
    /// moved out of memory into files (when it has a folder for them, with room), else those steps
    /// let go of.
    fn bound_history(&mut self) {
        let past = self.steps_past_budget();
        if past == 0 {
            return;
        }
        self.store_oldest_steps(past);
        let gone = self.steps_past_budget();
        if gone > 0 {
            let steps = self.history.undo_steps();
            let keep = steps.len() - gone;
            self.history.forget_oldest(gone);
            if self.undo_dropped == 0 {
                log::info!(
                    "the undo history keeps {keep} steps within {} MB of pictures ({} MB a step at most)",
                    self.undo_budget >> 20,
                    self.history.undo_steps().iter().map(|s| s.held).max().unwrap_or(0) >> 20
                );
            }
            self.undo_dropped += gone as u64;
        }
    }

    /// The bytes of pictures the undo history holds beyond the project.
    pub fn undo_bytes(&self) -> u64 {
        self.history.undo_steps().iter().map(|s| s.held).sum()
    }

    /// How many steps can be undone.
    pub fn undo_steps(&self) -> usize {
        self.history.len()
    }

    /// Keyframe mode's rows and keys selected now.
    fn keys_now(&self) -> KeysThen {
        keys::KeyPick { menu: None, ..self.key_pick.clone() }
    }

    /// Brings back how things were at `s`: an undo, a redo, or a press called off. The pictures
    /// it brings back show from the next frame on, whole (see `brought_back`).
    fn restore(&mut self, s: Snapshot) {
        // the pictures as they are, to tell which come back
        let stamps = picture_stamps(&self.project);
        // the drawing layer chosen stays chosen wherever it is now (it goes by what it is)
        let chosen = self.current_drawing().and_then(|d| d.layers.get(self.selected_drawing_layer())).map(|l| l.id);
        // folding a group is no step: it stays as it is
        let foldings = self.foldings();
        // the guides are no step either: they stay as they are
        let guides = self.project.guides.take();
        // nor is a name given (Info's Name, the Library's Rename): each stays as it is
        let names = Names::of(&self.project);
        // sounds decoded since keep their samples
        let decoded = std::mem::take(&mut self.project.sounds);
        // where the open canvas had its top left (a crop undone or redone moves it)
        let (open, origin) = (self.open_symbol(), self.origin(self.open_symbol()));
        self.origins = s.origins;
        self.project = s.project;
        self.project.guides = guides;
        sound::carry_decoded(&decoded, &mut self.project.sounds);
        names.keep(&mut self.project);
        self.refold(&foldings);
        // a step taken in another scene takes that scene's own back with it (each scene's own
        // goes by the scene, wherever it is in the list)
        self.scene = s.scene;
        if self.open_symbol().is_none() && self.view_of_open() != self.viewing {
            self.stash_view();
            self.take_view();
        }
        // a step taken in another clip opens that clip alone
        self.reopen_after_undo(s.open);
        self.forget_symbol_pictures();
        self.frame = s.frame;
        self.layer = s.layer;
        if let Some(k) = chosen.and_then(|id| self.current_drawing()?.layers.iter().position(|l| l.id == id)) {
            self.drawing_layer = k;
        }
        // the selected pixels are lifted again from what comes back
        self.sel.lift = None;
        self.sel.open = None;
        self.set_selection(s.selection);
        // the transform tool's boxes round cut paths and selected points as they were
        (self.xf.cut, self.xf.points) = s.boxes;
        self.clamp_place();
        // the rows and layers selected beside them come back as they were
        (self.secondary_rows, self.secondary_layers, self.secondary_drawings) = s.secondary;
        self.tidy_secondary();
        // a Liquify session's map comes back with its steps
        self.liquify_restore(s.liquify);
        // keyframe mode's rows and keys selected then (wherever they show now)
        self.key_pick = s.keys;
        // the same canvas open (not fitted again): its content stays where it shows
        if self.open_symbol() == open {
            self.keep_content_in_view(self.origin(open) - origin);
        }
        // a picture that comes back may have been let go of meanwhile (a phone short of memory,
        // the unpacking budget): a stand-in in its place would leave the canvas showing the one
        // it took the place of until it is unpacked
        let back = self.project.drawing_layers().filter(|l| stamps.get(&l.id) != Some(&l.pixels.stamp()));
        let ids: Vec<Id> = back.map(|l| l.id).collect();
        self.brought_back.extend(ids);
        // a pasted layer waiting to be merged down that went with the step is waited for no longer
        // (the next layer made takes its id, and would be merged in its place)
        if self.merge_pasted.is_some_and(|id| !self.project.drawing_layers().any(|l| l.id == id)) {
            self.merge_pasted = None;
        }
        self.changed();
    }

    /// Where canvas `of` (none: the scenes', else a symbol clip's) has its top left, in the pixels
    /// of the canvas it had when the project opened.
    pub(crate) fn origin(&self, of: Option<Id>) -> Vec2 {
        self.origins.iter().find(|(c, _)| *c == of).map_or(Vec2::ZERO, |(_, at)| *at)
    }

    /// The view moved to keep the content where it shows while the canvas's top left moves by
    /// `by` (canvas pixels).
    pub(crate) fn keep_content_in_view(&mut self, by: Vec2) {
        if by == Vec2::ZERO || !by.is_finite() {
            return;
        }
        let shift = Affine::translate(by);
        self.view = View::from_affine(shift.then(self.view.to_screen()));
        self.fitted = false;
    }

    /// Keeps the scene, the selected row and the frame in reach: the selected row's place at most
    /// one past the last row (the paper's row).
    fn clamp_place(&mut self) {
        self.scene = self.scene.min(self.project.scenes.len().saturating_sub(1));
        let rows = self.clip().map_or(0, |c| c.layers.len());
        self.layer = self.layer.min(rows);
        self.frame = self.frame.max(1);
    }

    /// Rows went from the list, which held `before`: the selected row stays selected wherever it is
    /// now (the paper too); when it went, the one now in its place.
    fn follow_selected_row(&mut self, before: &[Id]) {
        let Some(clip) = self.clip() else { return };
        let now = |id: &Id| clip.layers.iter().position(|r| r.id == *id);
        self.layer = match before.get(self.layer) {
            None => clip.layers.len(),
            Some(id) => now(id).unwrap_or_else(|| {
                let above = before.iter().take(self.layer).filter(|id| now(id).is_some()).count();
                above.min(clip.layers.len().saturating_sub(1))
            }),
        };
    }

    /// After a step that began with a row (not the paper) selected: a selected place past the last
    /// row (the bottom row taken away) comes back to the last row.
    fn keep_off_paper(&mut self, paper: bool) {
        let rows = self.clip().map_or(0, |c| c.layers.len());
        if !paper && self.layer >= rows {
            self.layer = rows.saturating_sub(1);
        }
    }

    /// Takes a step that can be undone: `f` changes the editor; if it reports a change, the editor
    /// as it was becomes an undo step.
    fn step(&mut self, name: Step, f: impl FnOnce(&mut Editor) -> bool) -> bool {
        // (rows being rasterized: nothing else changes until they are in)
        if self.rasterizing {
            return false;
        }
        // lifted pixels land before anything else changes
        self.finish_in_hand();
        let mut before = self.snapshot();
        let paper = self.paper_selected();
        let refused = tooncraft_engine::memory::refused_here();
        if f(self) {
            // a picture it read had no memory to be unpacked and read clear: what was made of that
            // would be saved over what the picture holds
            if tooncraft_engine::memory::refused_here() != refused {
                self.restore(before);
                self.memory_short();
                self.changed();
                return false;
            }
            self.keep_off_paper(paper);
            self.settle_groups();
            self.tidy_secondary();
            // redone, the step brings back the rows and keys selected after it
            before.keys_other = Some(self.keys_now());
            let changed = self.symbols_changed(&before.project);
            self.record_settled(name, before);
            self.forget_changed_symbols(changed);
            self.merging = None;
            self.changed();
            true
        } else {
            false
        }
    }

    /// Keeps what the open scene's groups pass on to what is in them as the lists now have it.
    fn settle_groups(&mut self) {
        if let Some(clip) = self.clip_mut() {
            clip.settle_groups();
        }
    }

    /// As [`Editor::step`], but changes of the same `key` in a row (a slider dragged) make one
    /// undo step.
    fn step_merging(&mut self, name: Step, key: impl Into<MergeKey>, f: impl FnOnce(&mut Editor) -> bool) -> bool {
        if self.rasterizing {
            return false;
        }
        let key = key.into();
        if self.merging != Some(key) || !self.history.can_undo() {
            let done = self.step(name, f);
            if done {
                self.merging = Some(key);
            }
            return done;
        }
        self.end_stroke();
        let symbols = self.project.symbols.clone();
        let changed = f(self);
        if changed {
            self.settle_groups();
            if !self.project.symbols.shares(&symbols) {
                let clips = symbols::changed_clips(&symbols, &self.project.symbols);
                self.forget_changed_symbols(symbols::SymbolsChange::Clips(clips));
            }
            let project = &self.project;
            if let Some(last) = self.history.last_undo_mut() {
                last.held = last.project.pixel_bytes_beyond(project);
            }
            self.bound_history();
            self.changed();
        }
        changed
    }

    /// A press goes down somewhere in the interface: what it changes makes an undo step of its own,
    /// not one with what the press before it changed (a slider let go and dragged again). Typing in
    /// a text goes on in its step.
    pub(crate) fn press_begins(&mut self) {
        if self.merging.is_some_and(|k| k.what != text_edit::TYPING) {
            self.merging = None;
        }
    }

    // ---- undo ----

    /// Who asks for the undo or redo that comes next ("a two-finger tap", "a key", "its button"),
    /// for the log's line of it.
    pub(crate) fn undo_asked_by(&mut self, who: &'static str) {
        self.undo_asked = Some(who);
    }

    pub fn undo(&mut self) -> bool {
        let who = self.undo_asked.take();
        if self.rasterizing {
            return false;
        }
        self.part_plugin_step(None);
        let what = self.take_back();
        self.tell_undo(false, who, what.as_deref());
        what.is_some()
    }

    pub fn redo(&mut self) -> bool {
        let who = self.undo_asked.take();
        if self.rasterizing {
            return false;
        }
        self.part_plugin_step(None);
        let what = self.take_again();
        self.tell_undo(true, who, what.as_deref());
        what.is_some()
    }

    /// What an undo does; what it took back, in the log's words (none: there was nothing to undo).
    pub(super) fn take_back(&mut self) -> Option<Cow<'static, str>> {
        // a slider moved after this makes a step of its own (not one merged into the step before)
        self.merging = None;
        // a grip still dragged ends here: its retiming is what is taken back
        self.retime_end();
        self.cancel_stroke();
        self.shape_edit = None;
        // while cropping, the crop tool's steps first
        if self.crop_undo() {
            return Some(Cow::Borrowed("a change of the crop rectangle"));
        }
        // an area being drawn goes first
        if self.sel.open.take().is_some() {
            self.changed();
            return Some(Cow::Borrowed("the area being drawn"));
        }
        // lifted pixels waiting to be dropped go back where they were first
        if self.reset_lift() {
            return Some(Cow::Borrowed("the move of the lifted pixels"));
        }
        let mut current = self.snapshot();
        if self.history.undo(&mut current) {
            // the step undone keeps its name to be redone by, and says so
            let name = current.name;
            if let Some(after) = self.history.last_redo_mut() {
                after.name = name;
            }
            self.step_notice(false, name);
            // a Liquify stroke undone is one to redo
            if current.liquify_step
                && let Some(after) = self.history.last_redo_mut()
            {
                after.liquify_step = true;
            }
            if let Some(after) = self.history.last_redo_mut() {
                after.held = current.held;
            }
            // redone, the step brings back the selection after it; undone again, the one before
            if let (Some(after), Some(keys)) = (self.history.last_redo_mut(), current.keys_other.take()) {
                after.keys_other = Some(current.keys.clone());
                after.keys = keys;
            }
            // a menu open on the canvas names its bone or point by its place in a list this may
            // change: it closes rather than act on what took that place
            self.close_transform_menu();
            self.restore(current);
            Some(step_name::told(name))
        } else {
            None
        }
    }

    /// What a redo does; what it did again, in the log's words (none: there was nothing to redo).
    fn take_again(&mut self) -> Option<Cow<'static, str>> {
        self.merging = None;
        self.retime_end();
        self.cancel_stroke();
        self.shape_edit = None;
        if self.crop_redo() {
            return Some(Cow::Borrowed("a change of the crop rectangle"));
        }
        // moved pixels waiting to be dropped land (what was undone before them is no longer to redo)
        if self.lift_pending() {
            self.drop_lift();
        }
        let mut current = self.snapshot();
        if self.history.redo(&mut current) {
            let name = current.name;
            if let Some(before) = self.history.last_undo_mut() {
                before.name = name;
            }
            self.step_notice(true, name);
            if current.liquify_step
                && let Some(before) = self.history.last_undo_mut()
            {
                before.liquify_step = true;
            }
            if let Some(before) = self.history.last_undo_mut() {
                before.held = current.held;
            }
            if let (Some(before), Some(keys)) = (self.history.last_undo_mut(), current.keys_other.take()) {
                before.keys_other = Some(current.keys.clone());
                before.keys = keys;
            }
            // a menu open on the canvas names its bone or point by its place in a list this may
            // change: it closes rather than act on what took that place
            self.close_transform_menu();
            self.restore(current);
            Some(step_name::told(name))
        } else {
            None
        }
    }

    /// Some pictures couldn't be unpacked for want of memory (they show clear): the notice says so.
    pub(crate) fn memory_short(&mut self) {
        self.notice = Some(Cow::Borrowed(MEMORY_SHORT));
    }

    /// The notice an undo (or a redo) of the step `name` shows, for a moment shorter than other
    /// notices'.
    fn step_notice(&mut self, redo: bool, name: Option<Step>) {
        if self.held.on(crate::app_values::UNDO_HIDDEN) {
            return;
        }
        self.notice = Some(Cow::Owned(step_name::notice(redo, name)));
        self.notice_fade = Some(crate::chrome::STEP_NOTICE_FADE);
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo() || self.lift_pending() || self.sel.open.is_some() || self.crop_can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo() || self.crop_can_redo()
    }

    // ---- tools ----

    pub fn tool(&self) -> Tool {
        self.tool
    }

    /// Whether no tool is in hand: an effect added or picked while the tool in hand showed the
    /// layers without their effects (a brush, the eraser, the smudge, the fill, the selection, text
    /// or path tool, or the transform tool on a pixel layer's pixels) puts it down, so the effect
    /// shows at once. The tool bar then shows none chosen and the top bar no options nor the
    /// canvas a box, a press on the canvas draws nothing, and any tool picked takes one up again.
    pub fn tool_resting(&self) -> bool {
        self.tool_resting
    }

    /// An effect added or picked shows at once: the FX switch turns on and, when the tool in hand
    /// shows the layers without their effects, the bone or mesh tool's add mode turns to its
    /// transform mode and any other tool is put down (see [`Editor::tool_resting`]). The bone or
    /// mesh tool left without its rig or mesh picked gives way to the transform tool first, so the
    /// tool looked at is the one in hand after the pick (the transform tool on a pixel layer works
    /// on its pixels, which shows it without its effects).
    pub(crate) fn show_effects_for_pick(&mut self) {
        self.tools_give_way();
        self.set_effects_enabled(true);
        if self.tool_resting || self.tool_shows_effects() {
            return;
        }
        match self.tool {
            Tool::Bone => self.bt.mode = bone_tool::BoneMode::Transform,
            Tool::Mesh => self.mt.mode = mesh_tool::MeshMode::Transform,
            _ => {
                self.tool_resting = true;
                self.tool_banner = None;
            }
        }
        self.changed();
    }

    /// Picks `tool`; true when it was already the tool (a second tap, which opens its options).
    pub fn tap_tool(&mut self, tool: Tool) -> bool {
        let again = self.pick_tool(tool);
        // a second tap on the transform tool's button selects round the layer's content, or
        // lets a selection go
        if again && tool == Tool::Pointer && self.sel.quick {
            self.quick_select();
        }
        again
    }

    /// Picks `tool` (a shortcut: nothing more when it is already in hand); true when it was.
    /// Pixels lifted by a selection drop when the tool changes.
    pub fn pick_tool(&mut self, tool: Tool) -> bool {
        // a tool put down for an effect: taken up again, a fresh pick (no second tap's options)
        if std::mem::take(&mut self.tool_resting) {
            self.changed();
            if self.tool == tool && self.crop.is_none() {
                return false;
            }
        }
        // a tool picked: the one that gave way isn't waited for
        self.gave_way = None;
        // the crop tool is put down by any tool taken up (its rectangle and steps go)
        let cropping = self.crop.is_some();
        // the transform tool lets an onion skin's neighbour go as another is taken up
        if tool != Tool::Pointer {
            self.leave_pegs();
        }
        self.end_crop();
        let again = self.tool == tool && !cropping;
        if !again {
            // the name of a tool picked before goes (the bar shows the new one's)
            self.tool_banner = None;
            let before = self.tool;
            // the pipette's colour becomes a recent one as it is put down
            if before == Tool::Pipette {
                self.pipette_put_down();
            }
            self.drop_lift();
            // a lasso waiting to be closed is closed
            self.commit_open_area();
            self.close_transform_menu();
            let leaving = self.tool == Tool::Pointer;
            // points the box moved: the selection goes with them
            if leaving {
                self.commit_points();
            }
            // the text being edited is let go
            self.text_edit = None;
            // the bone rows come and go with the bone tool (the pipette goes back to the tool before
            // it: the rows and keys selected stay selected)
            let aside = tool == Tool::Pipette || self.tool == Tool::Pipette;
            if (tool == Tool::Bone) != (self.tool == Tool::Bone) && !aside {
                self.key_pick = keys::KeyPick::default();
            }
            // a tool of the usual bar lets a selected rig go (its bar holds only the transform tool);
            // the pipette doesn't: a finger held still takes it up for a moment, and the tool it goes
            // back to works on the rig still. (One out of sight here goes too: its bar would come back
            // with the tool picked in hand)
            let keeps = matches!(tool, Tool::Pointer | Tool::Bone | Tool::Mesh | Tool::Pipette);
            if !keeps && (self.picked_effect_is_for(Tool::Bone) || self.picked_effect_is_for(Tool::Mesh)) {
                self.set_effect_pick(None);
            }
            self.tool_before = before;
            self.tool = tool;
            let taken = format!("the {} taken up", crate::applog::input::tool_name(tool));
            crate::applog::note_with(log::Level::Info, "tool", crate::applog::actions::TOOLS, &taken);
            // a Liquify session ends with the smudge tool (and one starts with it)
            self.liquify_settle();
            if tool == Tool::Path {
                self.path_tool_picked();
            }
            if tool == Tool::Pipette {
                self.pipette_taken_up(before);
            }
            self.changed();
            if leaving {
                self.merge_pasted_down();
            }
        }
        again
    }

    /// Which of the brush tools' slots `tool` uses (the brush's for a tool without one).
    fn slot(tool: Tool) -> usize {
        BRUSH_TOOLS.iter().position(|t| *t == tool).unwrap_or(0)
    }

    fn tool_brush(&self) -> &ToolBrush {
        let [brush, eraser, smudge] = &self.tool_brushes;
        match Editor::slot(self.tool) {
            1 => eraser,
            2 => smudge,
            _ => brush,
        }
    }

    fn tool_brush_mut(&mut self) -> Option<&mut ToolBrush> {
        self.tool_brushes.get_mut(Editor::slot(self.tool))
    }

    /// The brush the current tool holds (the brush tool's when the tool has none); while the
    /// brush editor is open, the brush as edited.
    pub fn brush(&self) -> &BrushSettings {
        if let Some(edit) = &self.editing {
            return &edit.working;
        }
        let id = &self.tool_brush().brush;
        self.library.find(id).and_then(|(c, b)| self.library.get(c, b)).unwrap_or(&self.fallback)
    }

    /// The size slider (0..1); while the smudge tool liquifies, Liquify's own, and the mesh tool's
    /// while it smudges.
    pub fn brush_size(&self) -> f32 {
        if self.liquify_active() {
            return self.lq.size;
        }
        if self.mesh_smudge_active() {
            return self.mt.size;
        }
        self.tool_brush().size
    }

    /// The size the slider gives in pixels, by the brush's range (Liquify's 1 … 512).
    pub fn brush_size_px(&self) -> f32 {
        if self.liquify_active() {
            return self.liquify_size_px();
        }
        if self.mesh_smudge_active() {
            return self.mesh_smudge_px();
        }
        self.brush().size_px(self.brush_size())
    }

    pub fn brush_strength(&self) -> f32 {
        if self.liquify_active() {
            return self.lq.strength;
        }
        if self.mesh_smudge_active() {
            return self.mt.strength;
        }
        self.tool_brush().strength
    }

    /// The size slider, 0..1.
    pub fn set_brush_size(&mut self, v: f32) {
        if !v.is_finite() {
            return;
        }
        if self.liquify_active() {
            self.lq.size = v.clamp(0.0, 1.0);
        } else if self.mesh_smudge_active() {
            self.mt.size = v.clamp(0.0, 1.0);
        } else if let Some(t) = self.tool_brush_mut() {
            t.size = v.clamp(0.0, 1.0);
        }
    }

    /// The size slider set to give `px` pixels, kept within the brush's range (Liquify's 1 … 512).
    pub fn set_brush_size_px(&mut self, px: f32) {
        if !px.is_finite() {
            return;
        }
        let v = if self.liquify_active() {
            self.liquify_slider_for_px(px)
        } else if self.mesh_smudge_active() {
            self.mesh_slider_for_px(px)
        } else {
            self.brush().slider_for_px(px)
        };
        self.set_brush_size(v);
    }

    /// The strength slider, 0..1.
    pub fn set_brush_strength(&mut self, v: f32) {
        if !v.is_finite() {
            return;
        }
        if self.liquify_active() {
            self.lq.strength = v.clamp(0.0, 1.0);
        } else if self.mesh_smudge_active() {
            self.mt.strength = v.clamp(0.0, 1.0);
        } else if let Some(t) = self.tool_brush_mut() {
            t.strength = v.clamp(0.0, 1.0);
        }
    }

    // ---- the brush library ----

    pub fn library(&self) -> &BrushLibrary {
        &self.library
    }

    /// Takes a library read from the user's folder, and which brush each tool holds (ids; one
    /// the library lacks keeps the default, or the library's first brush).
    pub fn set_library(&mut self, library: BrushLibrary, held: &[String]) {
        self.library = library;
        let first = self.library.collections.first().and_then(|c| c.brushes.first()).map(|b| b.id.clone());
        let lib = &self.library;
        let default_size =
            |id: &str| lib.find(id).and_then(|(c, b)| lib.get(c, b)).map_or(0.1, |b: &BrushSettings| b.default_size);
        for (k, t) in self.tool_brushes.iter_mut().enumerate() {
            if let Some(id) = held.get(k).filter(|id| lib.find(id).is_some()) {
                t.hold(id, default_size(id), false);
            } else if lib.find(&t.brush).is_none() {
                let default = DEFAULT_HELD.get(k).copied().unwrap_or(brushes::DEFAULT_BRUSH);
                let id =
                    if lib.find(default).is_some() { default.to_owned() } else { first.clone().unwrap_or_default() };
                t.hold(&id, default_size(&id), false);
            }
        }
        self.changed();
    }

    /// The editor's state as kept between runs (see [`crate::settings::EditorPrefs`]).
    pub fn editor_prefs(&self) -> crate::settings::EditorPrefs {
        crate::settings::EditorPrefs {
            tool: if Tool::ALL.contains(&self.tool) { self.tool } else { Tool::Pointer },
            colour: self.colour,
            secondary: self.secondary,
            snapping: self.transform_snapping(),
            nearest: self.resizing_filter().nearest(),
            mesh_mode: self.mt.mode.raw(),
            mesh_size: self.mt.size,
            mesh_strength: self.mt.strength,
            mesh_spacing: self.mt.spacing,
            brushes: self.tool_brushes.each_ref().map(ToolBrush::infos),
            collections: self.tool_brushes.each_ref().map(|t| t.collection.clone()),
        }
    }

    /// Takes up the editor's state kept from the last run.
    pub fn set_editor_prefs(&mut self, p: &crate::settings::EditorPrefs) {
        self.colour = p.colour.clamped();
        self.secondary = p.secondary.clamped();
        let (h, s, _) = self.colour.to_hsv();
        if s > 0.0 {
            self.hue = h;
        }
        self.set_transform_snapping(p.snapping);
        let filter = if p.nearest { tooncraft_engine::lift::ResizingFilter::Nearest } else { Default::default() };
        self.set_resizing_filter(filter);
        self.mt.mode = mesh_tool::MeshMode::from_raw(p.mesh_mode);
        self.set_mesh_prefs(p.mesh_size, p.mesh_strength, p.mesh_spacing);
        for ((t, infos), collection) in self.tool_brushes.iter_mut().zip(&p.brushes).zip(&p.collections) {
            t.collection.clone_from(collection);
            t.others = infos.clone();
            if let Some((size, strength)) = t.others.remove(&t.brush) {
                t.size = size.clamp(0.0, 1.0);
                t.strength = strength.clamp(0.0, 1.0);
            }
        }
        if Tool::ALL.contains(&p.tool) {
            self.pick_tool(p.tool);
        }
        self.changed();
    }

    /// The brush each brush tool holds (ids: brush, eraser, smudge).
    pub fn held_brushes(&self) -> Vec<String> {
        self.tool_brushes.iter().map(|t| t.brush.clone()).collect()
    }

    /// Whether the library or the brushes held changed since this was last asked (and clears
    /// it).
    pub fn take_library_changed(&mut self) -> bool {
        std::mem::take(&mut self.library_changed)
    }

    /// The current tool's brush: its collection and place in it.
    pub fn brush_place(&self) -> Option<(usize, usize)> {
        self.library.find(&self.tool_brush().brush)
    }

    /// The library popover opens: it shows the tool's own collection, the one last shown for it
    /// (each brush tool keeps its own), or the held brush's the first time.
    pub fn open_library(&mut self) {
        self.changed();
    }

    /// The collection the library shows for the current tool.
    pub fn shown_collection(&self) -> usize {
        self.shown_collection_of(Editor::slot(self.tool))
    }

    /// The collection the library shows for brush tool `slot` (0 brush, 1 eraser, 2 smudge): its
    /// own, else the collection of the brush it holds, else the first.
    pub(crate) fn shown_collection_of(&self, slot: usize) -> usize {
        let lib = &self.library;
        let Some(t) = self.tool_brushes.get(slot) else { return 0 };
        t.collection
            .as_deref()
            .and_then(|id| lib.collections.iter().position(|c| c.id == id))
            .or_else(|| lib.find(&t.brush).map(|(c, _)| c))
            .unwrap_or(0)
            .min(lib.collections.len().saturating_sub(1))
    }

    /// The current tool's library shows collection `index` from now on.
    pub fn show_collection(&mut self, index: usize) {
        let Some(id) = self.library.collections.get(index).map(|c| c.id.clone()) else { return };
        if let Some(t) = self.tool_brush_mut() {
            t.collection = Some(id);
        }
        self.changed();
    }

    /// The tool takes brush `index` of the shown collection; its size slider goes to the
    /// brush's default size.
    pub fn pick_brush(&mut self, index: usize) {
        let c = self.shown_collection();
        let Some(b) = self.library.get(c, index) else { return };
        let (id, size) = (b.id.clone(), b.default_size);
        let collection = self.library.collections.get(c).map(|c| c.id.clone());
        let mut was = None;
        if let Some(t) = self.tool_brush_mut() {
            t.collection = collection;
            if t.brush != id {
                was = Some(t.brush.clone());
                t.take(&id, size);
            }
        }
        // a brush picked in place of another starts with its paint load whole
        if let Some(was) = was {
            self.loads_left.retain(|(b, _)| *b != was && *b != id);
        }
        self.library_changed = true;
        self.changed();
    }

    // ---- the brush library's menus ----

    /// The library changed: the brushes held stay ones it has, and it is kept.
    fn library_edited(&mut self) {
        let held = self.held_brushes();
        let library = std::mem::replace(&mut self.library, BrushLibrary { collections: Vec::new() });
        self.set_library(library, &held);
        self.library_changed = true;
        self.changed();
    }

    /// New Brush: the new-brush settings at the top of the shown collection, taken by the tool.
    pub fn new_brush(&mut self) -> bool {
        if self.library.new_brush(self.shown_collection()).is_none() {
            return false;
        }
        self.library_edited();
        self.pick_brush(0);
        true
    }

    /// New Collection: an empty one at the top of the library, shown. Its place.
    pub fn new_collection(&mut self) -> usize {
        let c = self.library.new_collection();
        self.show_collection(c);
        self.library_edited();
        c
    }

    pub fn duplicate_library_brush(&mut self, collection: usize, index: usize) -> bool {
        let done = self.library.duplicate_brush(collection, index).is_some();
        if done {
            self.library_edited();
        }
        done
    }

    pub fn delete_library_brush(&mut self, collection: usize, index: usize) -> bool {
        let done = self.library.delete_brush(collection, index);
        if done {
            self.library_edited();
        }
        done
    }

    pub fn rename_library_brush(&mut self, collection: usize, index: usize, name: &str) -> bool {
        let done = self.library.rename_brush(collection, index, name);
        if done {
            self.library_edited();
        }
        done
    }

    pub fn reset_library_brush(&mut self, collection: usize, index: usize) -> bool {
        let done = self.library.reset_brush(collection, index);
        if done {
            self.library_edited();
        }
        done
    }

    /// A copy of collection `collection` at the top; the collection shown stays the same one.
    pub fn duplicate_collection(&mut self, collection: usize) -> bool {
        let done = self.library.duplicate_collection(collection).is_some();
        if done {
            self.library_edited();
        }
        done
    }

    /// Deletes collection `collection`; a tool whose library showed it shows the one after it
    /// (the one before when it was the last).
    pub fn delete_collection(&mut self, collection: usize) -> bool {
        let cols = &self.library.collections;
        let gone = cols.get(collection).map(|c| c.id.clone());
        let next = cols.get(collection + 1).or_else(|| collection.checked_sub(1).and_then(|c| cols.get(c)));
        let next = next.map(|c| c.id.clone());
        let done = self.library.delete_collection(collection);
        if done {
            for t in &mut self.tool_brushes {
                if t.collection.is_some() && t.collection == gone {
                    t.collection.clone_from(&next);
                }
            }
            self.library_edited();
        }
        done
    }

    /// Pictures `ids` were deleted: every brush of the library (and the brush being edited) that
    /// drew with one draws with the round shape or the plain grain in its place, kept so. True when
    /// a brush changed.
    pub fn retarget_textures(&mut self, ids: &[String]) -> bool {
        use tooncraft_engine::brush::{PLAIN_GRAIN, ROUND_SHAPE};
        fn retarget(b: &mut BrushSettings, ids: &[String]) -> bool {
            let mut changed = false;
            if ids.contains(&b.shape) {
                ROUND_SHAPE.clone_into(&mut b.shape);
                changed = true;
            }
            if ids.contains(&b.grain) {
                PLAIN_GRAIN.clone_into(&mut b.grain);
                changed = true;
            }
            if let Some(d) = b.dual.as_mut() {
                changed |= retarget(d, ids);
            }
            changed
        }
        let mut changed = false;
        for c in &mut self.library.collections {
            for b in &mut c.brushes {
                changed |= retarget(b, ids);
            }
        }
        self.edit_brush(|e| {
            retarget(&mut e.working, ids);
        });
        if changed {
            self.library_edited();
        }
        changed
    }

    pub fn rename_collection(&mut self, collection: usize, name: &str) -> bool {
        let done = self.library.rename_collection(collection, name);
        if done {
            self.library_edited();
        }
        done
    }

    /// Takes in what a brush file held (see [`BrushLibrary::import`]) and shows where it landed.
    pub fn import_brushes(&mut self, held: tooncraft_engine::brush::pack::Pack, file_stem: &str, at_top: bool) -> bool {
        let Some((c, _)) = self.library.import(held, file_stem, self.shown_collection(), at_top) else { return false };
        self.show_collection(c);
        self.library_edited();
        true
    }

    /// Edit from a brush's menu: the tool takes it and the brush editor opens on it.
    pub fn edit_library_brush(&mut self, collection: usize, index: usize) -> bool {
        if self.library.get(collection, index).is_none() {
            return false;
        }
        self.show_collection(collection);
        self.pick_brush(index);
        self.open_brush_editor()
    }

    // ---- the brush editor ----

    /// Opens the brush editor on the tool's brush.
    pub fn open_brush_editor(&mut self) -> bool {
        self.end_stroke();
        let Some((c, i)) = self.brush_place() else { return false };
        let Some(b) = self.library.get(c, i) else { return false };
        let mut edit = BrushEdit::new(c, i, b);
        edit.select_tab(self.brush_tab);
        self.editing = Some(edit);
        self.changed();
        true
    }

    /// The brush editor's tab last picked.
    pub fn brush_editor_tab(&self) -> brush_editor::EditorTab {
        self.brush_tab
    }

    /// The tab the brush editor opens on (while the brush has it).
    pub fn set_brush_editor_tab(&mut self, tab: brush_editor::EditorTab) {
        self.brush_tab = tab;
    }

    /// The open brush editor shows tab `tab` (one the brush has), and opens on it from now on.
    pub fn select_brush_editor_tab(&mut self, tab: brush_editor::EditorTab) {
        let mut shown = false;
        self.edit_brush(|b| {
            b.select_tab(tab);
            shown = b.tab == tab;
        });
        if shown {
            self.brush_tab = tab;
        }
    }

    pub fn brush_edit(&self) -> Option<&BrushEdit> {
        self.editing.as_ref()
    }

    /// Changes the brush being edited.
    pub fn edit_brush(&mut self, f: impl FnOnce(&mut BrushEdit)) {
        if let Some(edit) = self.editing.as_mut() {
            f(edit);
            self.changed();
        }
    }

    /// Done (`keep`) puts the edited brush in the library; Cancel drops it.
    pub fn close_brush_editor(&mut self, keep: bool) {
        let Some(edit) = self.editing.take() else { return };
        if keep
            && edit.working != *edit.original()
            && let Some(b) = self.library.get_mut(edit.collection, edit.index)
        {
            *b = edit.working.clone().clamped();
            self.library_changed = true;
        }
        self.changed();
    }

    /// A stroke on the scratch pad, at (`x`, `y`) pad pixels, in the theme's ink (white on the
    /// dark theme's pad, black on the light one's).
    pub fn scratch_stroke(&mut self, phase: crate::touch::Phase, x: f32, y: f32, pressure: f32) {
        use crate::touch::Phase;
        let size = self.brush_size_px();
        let strength = self.brush_strength();
        let ink = Rgba::from_rgb_hex(crate::chrome::theme_of(self.light).ink);
        let Some(edit) = self.editing.as_mut() else { return };
        if !(x.is_finite() && y.is_finite()) {
            return;
        }
        let p = if pressure.is_finite() && pressure > 0.0 { pressure.min(1.0) } else { 1.0 };
        match phase {
            Phase::Down => edit.scratch_begin(x, y, p, size, strength, ink),
            Phase::Move => edit.scratch_to(x, y, p),
            Phase::Up => {
                edit.scratch_to(x, y, p);
                edit.scratch_end();
            }
            Phase::Cancel => edit.scratch_end(),
        }
        self.changed();
    }

    /// The pen's time for the next samples (seconds), for the speed controls.
    pub fn set_pen_time(&mut self, time: f64) {
        self.pen_time = time.is_finite().then_some(time);
    }

    /// Whether the pointer that draws next is a finger (else a pen or the mouse).
    pub fn set_pointer_finger(&mut self, finger: bool) {
        self.finger = finger;
    }

    /// The view's turn as the canvas would show unmirrored, and whether exactly one of its flips is
    /// on: what a brush's base rotation, measured on the screen, is turned into the canvas by.
    fn view_turn(&self) -> (f32, bool) {
        let unflip = |x: bool, y: bool| tooncraft_engine::geom::Affine {
            a: if x { -1.0 } else { 1.0 },
            b: 0.0,
            c: 0.0,
            d: if y { -1.0 } else { 1.0 },
            e: 0.0,
            f: 0.0,
        };
        let (x, y) = self.flip;
        let plain = self.view.to_screen().then(unflip(x, y));
        (plain.rotation(), x != y)
    }

    /// The pen's tilt from upright (radians, a quarter turn when flat) and the way it leans on
    /// the screen (radians, 0 toward the top, clockwise) for the next samples; 0 and [`NO_LEAN`]
    /// for a finger or a pen that doesn't say.
    pub fn set_pen_angles(&mut self, tilt: f32, orientation: f32) {
        let right = std::f32::consts::FRAC_PI_2;
        self.pen_tilt = if tilt.is_finite() { (tilt / right).clamp(0.0, 1.0) } else { 0.0 };
        self.pen_orientation = if orientation.is_finite() { orientation } else { NO_LEAN };
    }

    /// The way the pen leans, turned from the screen to the canvas (the view may be turned or
    /// mirrored).
    fn canvas_orientation(&self) -> f32 {
        let (s, c) = self.pen_orientation.sin_cos();
        // the lean as a direction on the screen (y down), back through the view's turn and scale
        let m = self.view.to_screen();
        let Some(inv) = m.inverse() else { return self.pen_orientation };
        let (dx, dy) = (inv.a * s + inv.c * -c, inv.b * s + inv.d * -c);
        if !(dx.is_finite() && dy.is_finite()) || (dx == 0.0 && dy == 0.0) {
            return self.pen_orientation;
        }
        dx.atan2(-dy)
    }

    /// The colour the picker and the colour button show: an effect's while one of its wells is
    /// open, the bound layer's front colour while the colour button is bound to a text or path
    /// layer, else the brush's.
    pub fn colour(&self) -> Rgba {
        self.effect_colour()
            .or_else(|| self.colour_bound().and_then(|b| self.bound_colour(b, true)))
            .unwrap_or(self.colour)
    }

    /// What the colour button is bound to instead of the brush's colours: the selected layer,
    /// while the text tool is in hand and it is a text layer; while the transform tool is and it
    /// is a text or a path layer (or a group holding just one layer, a path layer: that path);
    /// while the path tool is and it is a path layer the tool can edit (or such a group's path).
    /// None while a Properties well has the picker.
    pub(super) fn colour_bound(&self) -> Option<Bound> {
        if self.colour_target.is_some() {
            return None;
        }
        let i = self.selected_drawing_layer();
        let l = self.current_drawing()?.layers.get(i)?;
        let path = match self.tool {
            Tool::Text | Tool::Pointer if l.is_text() => return Some(Bound::Text(l.id)),
            // a path layer hidden or locked (or on a hidden or locked row) is left to the brush
            Tool::Path if l.is_path() => self.editable_path().map(|_| l.id)?,
            Tool::Pointer | Tool::Path => self.path_or_lone_path(i)?,
            _ => return None,
        };
        let clear = |c: Option<Rgba>| c.is_none_or(|c| (c.a.clamp(0.0, 1.0) * 255.0).round() <= 0.0);
        let fill_first = clear(self.path_colour(path, true)) && !clear(self.path_colour(path, false));
        Some(Bound::Path { id: path, fill_first })
    }

    /// Drawing layer `i` when it is a path layer, or the one layer right inside it when it is a
    /// group holding just one, a path layer.
    fn path_or_lone_path(&self, i: usize) -> Option<Id> {
        let layers = &self.current_drawing()?.layers;
        let l = layers.get(i)?;
        if l.is_path() {
            return Some(l.id);
        }
        if !l.is_group() {
            return None;
        }
        match tooncraft_engine::groups::children(layers, i).as_slice() {
            [only] => layers.get(*only).filter(|c| c.is_path()).map(|c| c.id),
            _ => None,
        }
    }

    /// A bound layer's front (`front`) or back colour at the current frame (see [`Bound`]).
    fn bound_colour(&self, b: Bound, front: bool) -> Option<Rgba> {
        match b {
            Bound::Text(id) => self.text_colour(id, !front),
            Bound::Path { id, fill_first } => self.path_colour(id, front != fill_first),
        }
    }

    /// Sets a bound layer's front or back colour to `c`: as its well does (`exact`: alpha and all,
    /// for a swap).
    fn set_bound_colour(&mut self, b: Bound, front: bool, c: Rgba, exact: bool) -> bool {
        match b {
            Bound::Text(id) => self.set_text_colour(id, !front, c, exact),
            Bound::Path { id, fill_first } => self.set_path_colour(id, front != fill_first, c, exact),
        }
    }

    pub fn set_colour(&mut self, c: Rgba) {
        if self.colour_target.is_some() {
            self.set_target_colour(c);
            return;
        }
        if let Some(b) = self.colour_bound() {
            let (h, s, _) = c.to_hsv();
            if s > 0.0 {
                self.hue = h;
            }
            self.set_bound_colour(b, true, c, false);
            self.changed();
            return;
        }
        self.colour = c.clamped();
        let (h, s, _) = self.colour.to_hsv();
        // a grey has no hue of its own: the picker keeps the last one
        if s > 0.0 {
            self.hue = h;
        }
        self.changed();
    }

    /// The colour from hue (degrees), saturation and brightness: the picker's way.
    pub fn set_colour_hsv(&mut self, h: f32, s: f32, v: f32) {
        if self.colour_target.is_some() {
            if h.is_finite() {
                self.hue = h.clamp(0.0, 360.0);
            }
            self.set_target_colour(Rgba::from_hsv(h, s, v));
            return;
        }
        if let Some(b) = self.colour_bound() {
            if h.is_finite() {
                self.hue = h.clamp(0.0, 360.0);
            }
            self.set_bound_colour(b, true, Rgba::from_hsv(h, s, v), false);
            self.changed();
            return;
        }
        self.colour = Rgba::from_hsv(h, s, v);
        if h.is_finite() {
            self.hue = h.clamp(0.0, 360.0);
        }
        self.changed();
    }

    /// The picker's hue, saturation and brightness of the colour.
    pub fn colour_hsv(&self) -> (f32, f32, f32) {
        let (_, s, v) = self.colour().to_hsv();
        (self.hue, s, v)
    }

    /// The second colour: the bound layer's back colour, else the brush's second colour.
    pub fn secondary(&self) -> Rgba {
        self.colour_bound().and_then(|b| self.bound_colour(b, false)).unwrap_or(self.secondary)
    }

    /// Swaps the two swatches (a bound layer's two colours, alpha and all).
    pub fn swap_colours(&mut self) {
        // a path layer's stroke and fill, either a gradient: the two swapped whole
        if let Some(Bound::Path { id, .. }) = self.colour_bound()
            && let (Some(stroke), Some(fill)) = (self.path_paint(id, true), self.path_paint(id, false))
            && (stroke.gradient().is_some() || fill.gradient().is_some())
        {
            self.set_path_paint(id, true, fill);
            self.set_path_paint(id, false, stroke);
            self.changed();
            return;
        }
        if let Some(b) = self.colour_bound()
            && let (Some(front), Some(back)) = (self.bound_colour(b, true), self.bound_colour(b, false))
        {
            self.set_bound_colour(b, true, back, true);
            self.set_bound_colour(b, false, front, true);
            self.changed();
            return;
        }
        let primary = self.colour;
        self.set_colour(self.secondary);
        self.secondary = primary;
    }

    /// The recent colours the picker shows, newest first (the first ten of those kept): colours
    /// or gradients' stops.
    pub fn recent(&self) -> &[Swatch] {
        self.recent.get(..RECENT_COLOURS).unwrap_or(&self.recent)
    }

    /// Every recent colour kept, newest first (thirty at most).
    pub fn recent_kept(&self) -> &[Swatch] {
        &self.recent
    }

    /// The recent colours kept from before (the app's), newest first.
    pub fn set_recent(&mut self, colours: Vec<Swatch>) {
        self.recent = colours;
        self.recent.truncate(RECENT_KEPT);
        self.changed();
    }

    /// `value` goes to the front of the recent ones, the first that matches it taken out first
    /// (the same at 8 bits a part; a colour and a gradient always match, see [`Swatch::matches`]).
    fn remember(&mut self, value: Swatch) {
        if let Some(i) = self.recent.iter().position(|r| r.matches(&value)) {
            self.recent.remove(i);
        }
        self.recent.insert(0, value);
        self.recent.truncate(RECENT_KEPT);
    }

    /// The colour goes to the front of the recent ones.
    fn remember_colour(&mut self) {
        self.remember(Swatch::new(self.colour()));
    }

    /// What the picker shows: a path layer's gradient (its stops) while it edits one, else the
    /// colour.
    pub(crate) fn picker_value(&self) -> Swatch {
        match self.slot_gradient() {
            Some((_, g)) if !g.stops.is_empty() => Swatch::of_gradient(g.stops),
            _ => Swatch::new(self.colour()),
        }
    }

    /// A colour picker closed: what it ends on (a colour or a gradient's stops) joins the recent
    /// ones, whatever it was opened for; one opened for a well goes back to the brush's colour.
    pub fn colour_picker_closed(&mut self) {
        self.remember(self.picker_value());
        if self.colour_target.is_some() {
            self.end_effect_colour();
            return;
        }
        self.changed();
    }

    // ---- the view ----

    pub fn view(&self) -> View {
        self.view
    }

    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    /// The screen's real pixels to the inch (a number that can't be one is ignored).
    pub fn set_screen_ppi(&mut self, ppi: f32) {
        if ppi.is_finite() && ppi > 0.0 {
            self.screen_ppi = Some(ppi);
        }
    }

    /// How much small touch targets' reach grows on this screen at the interface's size, so a
    /// press takes them from as far away in millimetres as on the measured screen
    /// ([`crate::interface_size::touch_growth`]): 1 until the screen's pixels to the inch are told.
    pub fn touch_growth(&self) -> f32 {
        self.screen_ppi.map_or(1.0, |ppi| crate::interface_size::touch_growth(self.viewport.density, ppi))
    }

    /// Screen units per interface unit for how far a press reaches a handle on the canvas: the
    /// interface's density grown by [`Editor::touch_growth`] (what is drawn keeps the plain one).
    pub(crate) fn reach_density(&self) -> f32 {
        self.viewport.density.max(1e-3) * self.touch_growth()
    }

    /// The screen changed size or the bars moved: a fitted canvas is fitted again.
    pub fn set_viewport(&mut self, vp: Viewport) {
        let ok = |v: f32| v.is_finite() && v > 0.0;
        if !(ok(vp.width) && ok(vp.height) && ok(vp.density)) {
            return;
        }
        let insets = vp.insets.map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 });
        let vp = Viewport { insets, ..vp };
        if vp != self.viewport {
            self.viewport = vp;
            if self.fitted {
                if self.canvas_pressed() {
                    self.refit_after_press = true;
                } else {
                    self.fit();
                }
            }
            self.changed();
        }
    }

    /// A press on the canvas is under way: a stroke, a fill, or a tool's or the pipette's drag.
    fn canvas_pressed(&self) -> bool {
        self.stroke.is_some()
            || self.filling.is_some()
            || self.guide_pressing()
            || self.liquify_pressing()
            || self.vector_smudging()
            || self.transform_pressing()
            || self.selection_drawing()
            || self.path_pressing()
            || self.bone_pressing()
            || self.mesh_pressing()
            || self.text_pressing()
            || self.pipette_pressing()
    }

    /// The press has ended: a fit the screen asked for meanwhile is made now.
    fn refit_if_due(&mut self) {
        if self.refit_after_press && !self.canvas_pressed() {
            self.refit_after_press = false;
            if self.fitted {
                self.fit();
            }
        }
    }

    /// The whole canvas centred in the screen clear of the bars, a margin round it.
    pub fn fit(&mut self) {
        let vp = self.viewport;
        let m = FIT_MARGIN * vp.density;
        let [l, t, r, b] = vp.insets;
        // a docked panel's column is no room for the canvas
        let [pl, pr] = self.panel;
        let screen = (vp.width.round().max(1.0) as u32, vp.height.round().max(1.0) as u32);
        self.glide = None;
        self.view = View::fit_inside(self.canvas_size(), screen, [l + pl + m, t + m, r + pr + m, b + m]);
        let (fx, fy) = self.flip;
        self.mirror(fx, fy);
        self.fitted = true;
        self.changed();
    }

    /// The Layers or Properties panel's column now covers `left` and `right` of the canvas's area
    /// (screen units; 0 for none): a fitted canvas is fitted again in the room beside it (smaller
    /// when the room is narrower, centred in it) and again in the whole area as the panel goes; a
    /// canvas moved or zoomed by hand stays where it is, under the panel.
    pub fn set_panel_column(&mut self, left: f32, right: f32) {
        let clean = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        let panel = [clean(left), clean(right)];
        if panel != self.panel {
            self.panel = panel;
            if self.fitted {
                if self.canvas_pressed() {
                    self.refit_after_press = true;
                } else {
                    self.fit();
                }
            }
        }
    }

    /// Mirrors the view across and/or up and down, about the middle of the canvas's area.
    fn mirror(&mut self, across: bool, down: bool) {
        if !(across || down) {
            return;
        }
        let vp = self.viewport;
        let [l, t, r, b] = vp.insets;
        let (cx, cy) = (l + (vp.width - l - r) / 2.0, t + (vp.height - t - b) / 2.0);
        let (sx, sy) = (if across { -1.0 } else { 1.0 }, if down { -1.0 } else { 1.0 });
        let m = tooncraft_engine::geom::Affine { a: sx, b: 0.0, c: 0.0, d: sy, e: cx * (1.0 - sx), f: cy * (1.0 - sy) };
        self.view = View::from_affine(self.view.to_screen().then(m));
    }

    /// Flips the canvas across (Flip Canvas X) or up and down (Flip Canvas Y).
    pub fn flip_canvas(&mut self, across: bool) {
        if across {
            self.flip.0 = !self.flip.0;
        } else {
            self.flip.1 = !self.flip.1;
        }
        self.mirror(across, !across);
        self.changed();
    }

    pub fn flipped(&self) -> (bool, bool) {
        self.flip
    }

    /// Shows the canvas mirrored across (`x`) and up and down (`y`) or not.
    pub fn set_flip(&mut self, x: bool, y: bool) {
        let (fx, fy) = (self.flip.0 != x, self.flip.1 != y);
        if fx || fy {
            self.flip = (x, y);
            self.mirror(fx, fy);
            self.changed();
        }
    }

    /// Info › Thumbnail › Set to Current Frame: the project's thumbnail shows the scene's current
    /// frame (one undo step).
    pub fn set_thumbnail_frame(&mut self) -> bool {
        let (scene, frame) = (self.scene, self.frame);
        if self.clip().is_none_or(|c| c.thumbnail_frame == frame) {
            return false;
        }
        self.step(Step::ThumbnailFrame, |e| {
            let Some(c) = open_clip(&mut e.project, scene, e.entered.last().map(|x| x.clip)) else { return false };
            c.thumbnail_frame = frame;
            true
        })
    }

    /// Names the project (Info's Name).
    pub fn set_project_name(&mut self, name: String) {
        if self.project.name != name {
            self.project.name = name;
            self.changed();
        }
    }

    /// Settings › General › Default Drawing Length (frames).
    pub fn set_drawing_length(&mut self, frames: u32) {
        let frames = frames.clamp(1, tooncraft_engine::projfile::MOST_DRAWING_LENGTH);
        if self.drawing_length != frames {
            self.drawing_length = frames;
            self.changed();
        }
    }

    /// The open clip's own Default Drawing Length.
    pub fn drawing_length(&self) -> u32 {
        self.drawing_length
    }

    /// The open clip's own Start Frame of New Drawings: the first frame, else the current one.
    pub fn set_first_frame_start(&mut self, first: bool) {
        if self.first_frame_start != first {
            self.first_frame_start = first;
            self.changed();
        }
    }

    pub fn first_frame_start(&self) -> bool {
        self.first_frame_start
    }

    /// The workflow the open clip was made for (the New Project form's): keyframing, else
    /// traditional.
    pub fn keyframing(&self) -> bool {
        self.keyframing
    }

    /// Settings › Tools › Minimum Smoothing (0..1).
    pub fn set_min_smoothing(&mut self, smoothing: f32) {
        self.min_smoothing = if smoothing.is_finite() { smoothing.clamp(0.0, 1.0) } else { 0.0 };
    }

    /// Settings › Tools › Brush › Override Smoothing Settings: Show Gap, Catch Up When Stroke Ends
    /// and Adjust With Speed for every brush (none: each brush's own).
    pub fn set_smoothing_overrides(&mut self, overrides: Option<(bool, bool, bool)>) {
        self.smoothing_overrides = overrides;
    }

    /// The brush a stroke lays: the held one with its smoothing at least Settings' least and its
    /// smoothing switches overridden by Settings' when it says so (a dual brush's second brush
    /// alike).
    pub(crate) fn stroke_brush(&self) -> BrushSettings {
        let mut brush = self.brush().clone();
        let least = self.min_smoothing;
        let overrides = self.smoothing_overrides;
        let fit = |b: &mut BrushSettings| {
            b.smoothing = b.smoothing.max(least);
            if let Some((gap, catch_up, by_speed)) = overrides {
                (b.show_gap, b.catch_up, b.adjust_with_speed) = (gap, catch_up, by_speed);
            }
        };
        fit(&mut brush);
        // a dual brush's second brush smooths by its own smoothing, held to the same least
        if let Some(second) = brush.dual.as_mut() {
            fit(second);
        }
        brush
    }

    /// Settings › Effects › Effect Render Quality (0 low … 3 ultra).
    pub fn set_effect_quality(&mut self, quality: usize) {
        let quality = quality.min(tooncraft_engine::effects::render::QUALITY_CAPS.len() - 1);
        if quality != self.effect_quality {
            self.effect_quality = quality;
            // the effects inside symbols follow it: their frames kept were made at the quality
            // before, and are made again
            let cap = tooncraft_engine::effects::render::cap(quality);
            self.symbol_pictures.set_effect_cap(cap);
            self.set_context_effect_cap(cap);
            self.forget_symbol_pictures();
            self.changed();
        }
    }

    /// Settings › Appearance › Theme: Light (`true`) or Dark. The canvas is drawn again over the
    /// theme's surround.
    pub fn set_light_theme(&mut self, light: bool) {
        if light != self.light {
            self.light = light;
            self.changed();
        }
    }

    pub fn light_theme(&self) -> bool {
        self.light
    }

    /// The colour round the page: the theme's farthest ground.
    pub fn surround(&self) -> u32 {
        self.surround_override.unwrap_or(crate::chrome::theme_of(self.light).background0)
    }

    /// The values of the app's own features plugins hold (`app.hold`), as the features read them.
    pub(crate) fn held(&self) -> &crate::app_values::Held {
        &self.held
    }

    /// The brush engines outside the app (plugins') asked as each paint stroke starts.
    pub(crate) fn set_stroke_engines(&mut self, engines: Option<std::sync::Arc<dyn outside::StrokeEngines>>) {
        self.stroke_engines = engines;
    }

    /// Brush `id`'s value `key` among what its file keeps beside its settings (none: taken away):
    /// whether it is in the library. The library is kept.
    pub(crate) fn set_brush_extra(&mut self, id: &str, key: &str, value: Option<serde_json::Value>) -> bool {
        let Some((c, i)) = self.library.find(id) else { return false };
        let Some(b) = self.library.get_mut(c, i) else { return false };
        match value {
            Some(v) => {
                b.extra.insert(key.to_owned(), v);
            }
            None => {
                b.extra.remove(key);
            }
        }
        if let Some(edit) = self.editing.as_mut().filter(|e| e.working.id == id) {
            match b.extra.get(key) {
                Some(v) => {
                    edit.working.extra.insert(key.to_owned(), v.clone());
                }
                None => {
                    edit.working.extra.remove(key);
                }
            }
        }
        self.library_changed = true;
        self.changed();
        true
    }

    pub(crate) fn set_held(&mut self, held: crate::app_values::Held) {
        if self.held != held {
            self.held = held;
        }
    }

    /// The area round the canvas in a colour a plugin set (`ui.look`); none, the theme's.
    pub(crate) fn set_surround_override(&mut self, colour: Option<u32>) {
        if self.surround_override != colour {
            self.surround_override = colour;
            self.view_changed();
        }
    }

    /// Whether effects are shown on the canvas (the timeline's FX switch).
    pub fn effects_enabled(&self) -> bool {
        self.effects_enabled
    }

    pub fn set_effects_enabled(&mut self, on: bool) {
        if on != self.effects_enabled {
            self.effects_enabled = on;
            self.changed();
        }
    }

    /// Whether the FX button is lit: the switch on, and the tool in hand one that shows effects
    /// (or put down). The brushes, the eraser, the smudge, the fill, the selection, text and path
    /// tools show the layers as they are, effects switched off while they are in hand: the button
    /// isn't lit then, though the switch stays on.
    pub fn effects_lit(&self) -> bool {
        self.effects_enabled && (self.tool_resting() || self.tool_shows_effects())
    }

    /// The FX button tapped: lit, effects are hidden (the switch off); unlit under a tool that
    /// shows the layers as they are, they show at once as when an effect is picked (the switch on
    /// and the tool put down, see [`Editor::show_effects_for_pick`]); else the switch goes on.
    pub fn tap_effects(&mut self) {
        if self.effects_lit() {
            self.set_effects_enabled(false);
        } else if self.tool_resting() || self.tool_shows_effects() {
            self.set_effects_enabled(true);
        } else {
            self.show_effects_for_pick();
        }
    }

    /// Settings › General › Reset the Frame After Pausing Playback.
    pub fn set_reset_on_pause(&mut self, on: bool) {
        self.reset_on_pause = on;
    }

    /// Whether the open clip's paper `clip` shows on the canvas: when visible; a symbol's clip
    /// entered through a symbol layer, the clips round it drawn faintly behind, only with Include in
    /// Symbols on (as it shows inside the symbol); a scene's, and a clip opened on its own (a new
    /// one from the Library, or with nothing drawn behind it), as a scene's.
    pub(crate) fn paper_shown(&self, clip: &tooncraft_engine::project::Clip) -> bool {
        clip.background_visible && (!self.context_behind() || clip.background_in_symbols)
    }

    /// The colour the canvas view shows at screen point `at`: the paper and the visible rows'
    /// drawings (not the onion skin) on the page; off it the surround, with whatever of the layers
    /// reaches past the page over it; white on the page where nothing shows.
    pub fn sample(&self, at: Vec2) -> Option<Rgba> {
        let p = self.view.screen_to_canvas(at)?;
        let (w, h) = self.canvas_size();
        let on_page = p.x >= 0.0 && p.y >= 0.0 && p.x < w as f32 && p.y < h as f32;
        let clip = self.clip()?;
        let under = if !on_page {
            let s = Rgba::from_rgb_hex(self.surround());
            [s.r, s.g, s.b, 1.0]
        } else if self.paper_shown(clip) {
            let c = clip.paper_colour_at(self.frame);
            [c.r, c.g, c.b, 1.0]
        } else {
            [0.0; 4]
        };
        // the pixels under the point, wherever the layers' transforms put them, masks laid out
        let stack = tooncraft_engine::layered::frame_stack(clip, self.frame, None, self.effects_shown());
        let [r, g, b, a] = tooncraft_engine::layered::colour_at(&stack, under, p.x, p.y);
        Some(if a <= 0.0 { Rgba::WHITE } else { Rgba::new(r / a, g / a, b / a, 1.0) })
    }

    /// One step of a two-finger gesture (see [`View::gesture`]).
    pub fn gesture(&mut self, pivot: Vec2, pan: Vec2, scale: f32, rotation: f32) {
        // the canvas doesn't turn while cropping
        let rotation = if self.crop.is_some() { 0.0 } else { rotation };
        self.glide = None;
        self.view.gesture(pivot, pan, scale, rotation);
        self.fitted = false;
        self.view_changed();
    }

    /// A two-finger gesture ended: with `refit` the canvas fits the screen again, upright; else a
    /// turn within [`SQUARE_UP_WITHIN`] of square with the screen goes square, about the middle
    /// of the screen. Either way it glides there over [`VIEW_GLIDE`] as the clock steps it.
    pub fn gesture_end(&mut self, refit: bool) {
        let from = self.view;
        if refit {
            self.fit();
        } else {
            let vp = self.viewport;
            let middle = Vec2::new(vp.width / 2.0, vp.height / 2.0);
            // (as near as a plugin holds it, in hundredths of a radian)
            let within = self.held.get(crate::app_values::SQUARE_WITHIN).map_or(SQUARE_UP_WITHIN, |v| v as f32 / 100.0);
            if !self.view.square_up(middle, within) {
                return;
            }
        }
        let to = self.view;
        if to != from {
            self.view = from;
            self.glide = Some(Glide { from, to, start: None, shown: from });
        }
        self.changed();
    }

    /// Whether the view is gliding (and wants the clock to step it).
    pub fn view_gliding(&self) -> bool {
        self.glide.is_some()
    }

    /// Steps the view's glide to time `now`; true when the view changed. A change made to the view
    /// meanwhile calls the glide off.
    fn glide_tick(&mut self, now: f64) -> bool {
        let Some(mut g) = self.glide else { return false };
        if self.view != g.shown {
            self.glide = None;
            return false;
        }
        let start = *g.start.get_or_insert(now);
        let t = ((now - start) / VIEW_GLIDE).clamp(0.0, 1.0) as f32;
        let (w, h) = self.canvas_size();
        let middle = Vec2::new(w as f32 / 2.0, h as f32 / 2.0);
        let eased = tooncraft_engine::easing::Easing {
            kind: tooncraft_engine::easing::EaseKind::Cubic,
            mode: tooncraft_engine::easing::EaseMode::InOut,
            intensity: 1.0,
            ..Default::default()
        }
        .ease(t);
        let done = t >= 1.0 - 1e-6;
        let view = if done {
            g.to
        } else if t <= 0.0 {
            g.from
        } else {
            View::between(&g.from, &g.to, middle, eased)
        };
        g.shown = view;
        self.glide = if done { None } else { Some(g) };
        self.view = view;
        self.view_changed();
        true
    }

    /// A two-finger gesture called off: the view as it was before it (`before`).
    pub fn gesture_cancelled(&mut self, before: View) {
        self.glide = None;
        self.view = before;
        self.view_changed();
    }

    // ---- strokes ----

    /// The animation layer's drawing on the current frame, by index.
    fn current_drawing_index(&self) -> Option<usize> {
        // a video row's one drawing is its pictures', never drawn on
        self.clip()?.layers.get(self.layer).filter(|r| !r.is_video())?.drawing_at(self.frame)
    }

    /// A stroke starts at screen point `at`, `pressure` 0..1. False when the tool doesn't paint
    /// or the layer can't be painted (hidden or locked).
    pub fn stroke_begin(&mut self, at: Vec2, pressure: f32) -> bool {
        self.end_stroke();
        // (a press called off, an undo or a redo before: the frames since showed what it brought
        // back)
        self.brought_back.clear();
        // while Edit Shape shows, a press on one of its handles is its; any other ends it
        if self.shape_edit.is_some() && self.shape_edit_press(at) {
            return true;
        }
        // while cropping, a press is the crop tool's or nothing
        if self.crop.is_some() {
            return self.crop_press_begin(at);
        }
        // a guide's or the ruler's handle is taken before any tool
        if self.guide_press_begin(at) {
            return true;
        }
        // no tool in hand: nothing is drawn
        if self.tool_resting {
            return false;
        }
        // the gradient tool standing in (the picker floating beside the canvas): a press is its
        // handles' or nothing
        if self.gradient_tool_on() {
            return self.gradient_press(at * (1.0 / self.viewport.density.max(1e-3)));
        }
        // no memory to read what it would change: nothing is drawn over it
        if self.tool != Tool::Pipette && !self.chosen_layers_readable() {
            self.memory_short();
            return false;
        }
        // while it liquifies, the smudge tool's strokes are Liquify's
        self.liquify_settle();
        if self.tool == Tool::Smudge && self.liquify_active() {
            return self.liquify_begin(at, pressure);
        }
        // on a vector layer or a vector group the smudge pushes the shapes' points
        if self.tool == Tool::Smudge
            && let Some(targets) = self.vector_smudge_targets()
        {
            return self.vector_smudge_begin(at, pressure, targets);
        }
        let mode = match self.tool {
            Tool::Brush => PaintMode::Paint,
            Tool::Eraser | Tool::Smudge => PaintMode::Erase,
            Tool::Pipette => {
                // the loupe takes the colour under it, and moves with the pointer
                self.pipette_begin(at, self.pen_time.unwrap_or(0.0));
                return true;
            }
            // a group takes the fill only when it is a vector group (its path layers' fill)
            Tool::Fill
                if self.is_symbol_layer(self.selected_drawing_layer())
                    || (self.group_chosen()
                        && !self
                            .current_drawing()
                            .is_some_and(|d| d.is_vector_group(self.selected_drawing_layer()))) =>
            {
                return false;
            }
            Tool::Fill => return self.fill_begin(at),
            Tool::Pointer => return self.transform_begin(at),
            Tool::Selection => return self.selection_begin(at),
            Tool::Path => return self.path_begin(at),
            Tool::Text => return self.text_begin(at),
            Tool::Bone => return self.bone_begin(at),
            Tool::Mesh => return self.mesh_begin(at, pressure),
        };
        let first = self.view.screen_to_canvas(at);
        if !self.begin_paint_stroke(mode, first) {
            return false;
        }
        // Shape Assist watches the stroke for the pen to rest
        self.shaping_begin();
        self.stroke_to(at, pressure);
        true
    }

    /// Whether the pictures of the drawing layers chosen (what is in a group with it) can be read
    /// now (see [`Raster::is_readable`]).
    fn chosen_layers_readable(&self) -> bool {
        let Some(d) = self.current_drawing() else { return true };
        let chosen = self.selected_drawing_layer();
        let within = chosen..tooncraft_engine::groups::block_end(&d.layers, chosen);
        d.layers
            .iter()
            .enumerate()
            .filter(|(i, l)| within.contains(i) || self.secondary_layers.contains(&l.id))
            .all(|(_, l)| l.pixels.is_readable())
    }

    /// The page's stroke area (a quarter page past each edge, see
    /// [`tooncraft_engine::raster::stroke_area`]) where `back` (the map from the canvas to a
    /// layer's own pixels) puts it: the box round it there. A stroke lays within it besides its
    /// layer's own stroke area, so that on a layer moved, turned or scaled (or its row's group)
    /// nothing drawn on the page or a quarter page round it is cut (a tester's lines on a layer
    /// moved left ended inside the page's right edge, at the layer's own area's).
    fn page_stroke_area(&self, back: Affine) -> tooncraft_engine::geom::IRect {
        let (w, h) = self.canvas_size();
        let page = tooncraft_engine::raster::stroke_area(w, h);
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (x, y) in [(page.x0, page.y0), (page.x1, page.y0), (page.x0, page.y1), (page.x1, page.y1)] {
            let at = back.apply(Vec2::new(x as f32, y as f32));
            (x0, y0, x1, y1) = (x0.min(at.x), y0.min(at.y), x1.max(at.x), y1.max(at.y));
        }
        if ![x0, y0, x1, y1].iter().all(|v| v.is_finite()) {
            return tooncraft_engine::geom::IRect::EMPTY;
        }
        let side = |v: f32| v.clamp(-1.0e7, 1.0e7) as i32;
        tooncraft_engine::geom::IRect::new(side(x0.floor()), side(y0.floor()), side(x1.ceil()), side(y1.ceil()))
    }

    /// A brush, eraser or smudge stroke is set up on the selected layer (making the drawing or
    /// layer it needs), beginning at canvas point `first` where known. False when the layer can't
    /// be painted (hidden or locked).
    fn begin_paint_stroke(&mut self, mode: PaintMode, first: Option<Vec2>) -> bool {
        let Some(row) = self.clip().and_then(|c| c.layers.get(self.layer)) else { return false };
        // nothing is painted on a sound row
        if !row.visible || row.locked || !row.holds_drawings() || row.sound {
            return false;
        }
        // with a group chosen, a brush paints on a new layer (at the top of an open group, above a
        // folded one; a vector brush drawing path layers puts its own there); the eraser cuts a
        // vector group's paths; the smudge has nothing to work on
        let path_brush = self.tool == Tool::Brush && self.brush().mode != BrushMode::Pixel && self.vector_groups;
        let chosen = self.selected_drawing_layer();
        let group = self.current_drawing().filter(|d| d.layers.get(chosen).is_some_and(|l| l.is_group()));
        let path_erase = self.tool == Tool::Eraser && group.is_some_and(|d| d.is_vector_group(chosen));
        let on_new = group.is_some() && !path_brush && !path_erase;
        if on_new && mode == PaintMode::Erase {
            return false;
        }
        let before = self.snapshot();
        let chosen_before = self.drawing_layer;
        // (the new layer is part of the stroke's own step: called off, it goes with it)
        if on_new {
            if !self.new_layer_in_step() {
                return false;
            }
            self.settle_groups();
        }
        // a vector brush draws shapes; any other brush paints pixels
        let vector_brush = self.tool == Tool::Brush && self.brush().mode != BrushMode::Pixel;
        // painting on an empty frame makes a drawing there first, as Add Drawing does (erasing
        // and smudging make none)
        if self.current_drawing_index().is_none() {
            if mode == PaintMode::Erase {
                return false;
            }
            let mut drawing = self.project.new_drawing(self.frame, self.drawing_length.max(1));
            if vector_brush && let Some(first) = drawing.layers.first() {
                // its one layer, a vector one
                let name = first.name.clone();
                drawing.layers = vec![self.project.new_vector_layer(&name)];
            }
            self.add_on_row(self.layer, drawing);
        }
        // a layer of no kind yet takes a vector brush's in place: the stroke draws on it
        if vector_brush && !self.vector_groups {
            let k = self.drawing_layer;
            if let Some(l) = self.current_drawing_mut().and_then(|d| d.layers.get_mut(k))
                && l.is_untyped()
                && l.visible
                && !l.locked
            {
                l.vector = Some(tooncraft_engine::vector::VectorArt::default());
                l.untyped = false;
            }
        }
        let Some(d) = self.current_drawing_index() else { return false };
        let Some(drawing) = self.clip().and_then(|c| c.layers.get(self.layer)).and_then(|r| r.drawings.get(d)) else {
            return false;
        };
        let mut k = self.drawing_layer.min(drawing.layers.len().saturating_sub(1));
        let Some(target) = drawing.layers.get(k) else { return false };
        // (one the brush doesn't paint on isn't touched: the stroke gets a new layer beside it)
        if (!target.visible || target.locked) && self.paints_on(drawing, k) {
            self.project = before.project;
            return false;
        }
        let on_vector = target.is_vector();
        let on_path = target.is_path();
        let empty_path = target.path.as_ref().is_some_and(tooncraft_engine::vector::path_layer::PathArt::is_empty);
        // a brush on a symbol, a text or (but a vector brush's own) a path layer draws on a new layer
        let on_symbol = target.is_symbol() || on_path || target.is_text();
        // the smudge has nothing to smear on a vector, path or text layer; nothing erases a
        // symbol's or a text's picture
        if self.tool == Tool::Smudge && (on_vector || on_symbol || target.is_group()) {
            self.project = before.project;
            return false;
        }
        if self.tool == Tool::Eraser && (target.is_symbol() || target.is_text()) {
            self.project = before.project;
            return false;
        }
        // the Vector Group workflow: each vector stroke a path layer of its own (an empty one
        // selected is drawn into), but on a vector layer
        if vector_brush && self.vector_groups && !on_vector {
            if !empty_path {
                let behind = self.brush().draw_behind;
                let Some(at) = self.place_path_stroke(k, behind) else {
                    self.project = before.project;
                    return false;
                };
                k = at;
            }
        } else if self.tool == Tool::Brush && (on_symbol || vector_brush != on_vector) {
            // a vector brush on a pixel layer draws on a new vector layer above it, a pixel brush
            // on a vector layer on a new pixel layer above it; any brush on a symbol on a new layer
            let name = Project::free_name("Layer", drawing.layers.iter().map(|l| l.name.as_str()));
            // beside it, in the group it is in
            let depth = target.depth;
            let mut layer =
                if vector_brush { self.project.new_vector_layer(&name) } else { self.project.new_drawing_layer(&name) };
            layer.depth = depth;
            let Some(d) = self.current_drawing_mut() else { return false };
            d.layers.insert(k.min(d.layers.len()), layer);
            self.drawing_layer = k;
        }
        if self.current_drawing().and_then(|d| d.layers.get(k)).is_none() {
            self.project = before.project;
            self.drawing_layer = chosen_before;
            return false;
        }
        // the stroke lands in the layer's own pixels: through its transform undone, the brush as
        // large there as it shows on the canvas
        let world = self.drawing_layer_world(k).unwrap_or(Affine::IDENTITY);
        let Some(back) = world.inverse() else {
            self.project = before.project;
            self.drawing_layer = chosen_before;
            return false;
        };
        // what is drawn on the page and a quarter page round it is kept wherever the layer lies
        // (its own canvas moved, turned or scaled away from the page): its picture made to reach
        // over that first, as far as a picture may (past that, over the part round where the
        // stroke begins)
        let page_area = self.page_stroke_area(back);
        let (w, h) = self.canvas_size();
        let on_page = |p: &Vec2| p.x >= 0.0 && p.y >= 0.0 && p.x < w as f32 && p.y < h as f32;
        let start = first.filter(on_page).map(|p| back.apply(p));
        if let Some(l) = self.current_drawing_mut().and_then(|d| d.layers.get_mut(k)) {
            reach_for_stroke(&mut l.pixels, page_area, start);
        }
        let Some(target) = self.current_drawing().and_then(|d| d.layers.get(k)) else {
            self.project = before.project;
            self.drawing_layer = chosen_before;
            return false;
        };
        // with a selection, a pixel layer's stroke stays inside it
        let clip = if target.is_pixel() { self.layer_mask(k) } else { None };
        // a locked transparency keeps the layer's alpha as it is
        let alpha_locked = self.alpha_locked(k);
        let brush = self.stroke_brush();
        let scale = world.scale_factor().max(1e-6);
        let size = brush.size_px(self.brush_size()) / scale;
        // a brush a plugin's engine made is laid by it while it is on (on a pixel layer); else as
        // the app read it
        let engine = if target.is_pixel() && !vector_brush {
            let start_size = brush.size_px(brush.default_size) / scale;
            let canvas = [target.pixels.width() as f32, target.pixels.height() as f32];
            let seen_at = self.view.zoom() * scale / self.viewport.density.max(1e-3);
            self.outside_stroke(&brush, size, start_size, canvas, seen_at)
        } else {
            None
        };
        let (brush, mode) = match &engine {
            Some(e) => (e.brush.clone(), if e.erases { PaintMode::Erase } else { mode }),
            None => (brush, mode),
        };
        // an engine's brush whose stamps move paint smudges with the brush too
        let smudging =
            self.tool == Tool::Smudge || engine.as_ref().is_some_and(|e| e.smudges && mode != PaintMode::Erase);
        let mut held = None;
        let paint = if smudging {
            held = clip.map(|m| (m, target.pixels.clone()));
            let mut smudge = Smudge::new(&brush, self.brush_strength()).also_within(page_area);
            if let Some(e) = &engine {
                smudge = smudge.with_tips(e.tips);
            }
            Painter::Smudge(if alpha_locked { smudge.keeping_alpha() } else { smudge })
        } else {
            let mut p = StrokePaint::new(&target.pixels, self.colour, self.brush_strength(), &brush, mode)
                .also_within(page_area);
            if let Some(e) = &engine {
                p = p.with_tips(e.tips, e.second_tips).building(e.build, e.second_build);
            }
            if alpha_locked {
                p = p.keeping_alpha();
            }
            Painter::Paint(Box::new(match clip {
                Some(m) => p.held_in(m),
                None => p,
            }))
        };
        let vector = (target.vector.is_some() || target.is_path() || target.is_group()).then(|| {
            let kind = VectorStroke::kind_for(mode == PaintMode::Erase, &brush);
            VectorStroke::new(kind, &target.pixels, &brush, (self.colour, self.secondary), self.brush_strength(), size)
                .also_within(page_area)
        });
        let Some(drawing) = self.current_drawing().map(|d| d.id) else { return false };
        let drawing_layer = target.id;
        // the symmetry guide repeats a pixel brush's or eraser's stamps (in the layer's own pixels;
        // a smudge carries paint from stamp to stamp, so it isn't repeated)
        let copies = if vector.is_none() && !smudging { self.symmetry_copies(back) } else { Vec::new() };
        self.strokes = self.strokes.wrapping_add(1);
        // the ruler's hold and Drawing Assist, taken as the guides are now
        self.ge.assist = self.stroke_assist(back);
        let colours = Colours { primary: self.colour, secondary: self.secondary };
        let left = self.loads_left.iter().find(|(id, _)| *id == brush.id).map(|(_, l)| *l);
        let (view_turn, flipped) = self.view_turn();
        let builder = StrokeBuilder::new(&brush, size, colours, self.strokes).by_finger(self.finger).on_view(
            view_turn,
            flipped,
            world.rotation(),
        );
        let builder = match engine {
            Some(e) => builder.with_engine(e.engine),
            None => builder,
        };
        self.strokes_started += 1;
        self.stroke = Some(Stroke {
            builder: if smudging { builder.smudging(self.brush_strength()) } else { builder.carrying(left) },
            paint,
            scene: self.scene,
            symbol: self.open_symbol(),
            layer: self.layer,
            drawing,
            drawing_layer,
            before,
            chosen_before,
            vector,
            held,
            back,
            turn: world.rotation(),
            copies,
            tail: tooncraft_engine::geom::IRect::EMPTY,
            tail_at: None,
            wet_frame: None,
            wet_pending: Vec::new(),
            wet_samples: 0,
            cut_at: tooncraft_engine::raster::cut_here(),
            told_cut: false,
            first,
        });
        true
    }

    /// How the brush engine outside the app that made `brush` (a plugin's) lays a stroke of it at
    /// `size` pixels of the layer (the brush starting at `start_size`) on a layer `canvas` pixels
    /// in size, each spanning `seen_at` of the screen's points, if it is on and ready.
    fn outside_stroke(
        &self,
        brush: &BrushSettings,
        size: f32,
        start_size: f32,
        canvas: [f32; 2],
        seen_at: f32,
    ) -> Option<outside::EngineStroke> {
        let engines = self.stroke_engines.clone()?;
        let tool = match self.tool {
            Tool::Eraser => 1,
            Tool::Smudge => 2,
            _ => 0,
        };
        let start = outside::EngineStart {
            colour: self.colour,
            secondary: self.secondary,
            size,
            start_size,
            strength: self.brush_strength(),
            tool,
            pointer: u8::from(!self.finger),
            seed: u32::try_from(self.strokes.wrapping_add(1) & 0xFFFF_FFFF).unwrap_or(1),
            turn: self.view_turn().0,
            canvas,
            seen_at: Some(seen_at),
        };
        engines.stroke(brush, &start)
    }

    /// The brush or eraser stroke under way begins again as it began, all it laid taken back (for
    /// Shape Assist to lay its shape instead), with the same stamps' chances; not held to a guide.
    pub(super) fn restart_paint_stroke(&mut self) -> bool {
        let Some(old) = self.stroke.take() else { return false };
        let mode = if self.tool == Tool::Eraser { PaintMode::Erase } else { PaintMode::Paint };
        // the guides and sounds decoded since stay as they are
        let guides = self.project.guides.take();
        let decoded = std::mem::take(&mut self.project.sounds);
        self.project = old.before.project;
        self.project.guides = guides;
        sound::carry_decoded(&decoded, &mut self.project.sounds);
        self.drawing_layer = old.chosen_before;
        self.strokes = self.strokes.wrapping_sub(1);
        let begun = self.begin_paint_stroke(mode, old.first);
        self.ge.assist = None;
        self.changed();
        begun
    }

    /// The stroke goes on to screen point `at`.
    pub fn stroke_to(&mut self, at: Vec2, pressure: f32) {
        if self.gradient_pressed() {
            self.gradient_move(at * (1.0 / self.viewport.density.max(1e-3)));
            return;
        }
        if self.crop_pressing() {
            self.crop_to(at);
            return;
        }
        if self.pipette_pressing() {
            self.pipette_to(at, self.pen_time.unwrap_or(0.0));
            return;
        }
        if self.filling.is_some() {
            self.fill_drag(at);
            return;
        }
        if self.guide_pressing() {
            self.guide_press_to(at);
            return;
        }
        if self.liquify_pressing() {
            self.liquify_to(at, pressure);
            return;
        }
        if self.vector_smudging() {
            self.vector_smudge_to(at, pressure);
            return;
        }
        if self.transform_pressing() {
            self.transform_to(at);
            return;
        }
        if self.selection_drawing() {
            self.selection_to(at);
            return;
        }
        if self.path_pressing() {
            self.path_to(at);
            return;
        }
        if self.bone_pressing() {
            self.bone_to(at);
            return;
        }
        if self.mesh_pressing() {
            self.mesh_to(at, pressure);
            return;
        }
        if self.text_pressing() {
            self.text_to(at);
            return;
        }
        // a handle of Edit Shape held: its point follows the pen
        if self.stroke.is_some() && self.shape_edit_grabbing() {
            self.shape_edit_drag(at);
            return;
        }
        let Some(p) = self.view.screen_to_canvas(at) else { return };
        let Some(turn) = self.stroke.as_ref().map(|s| s.turn) else { return };
        let sample = Sample {
            tilt: self.pen_tilt,
            orientation: self.canvas_orientation() - turn,
            time: self.pen_time,
            ..Sample::new(p.x, p.y, pressure)
        };
        // a stroke Shape Assist turned into a shape: the shape follows the pen
        if self.shaping_input(at, sample) {
            return;
        }
        // held to the ruler or a guide: the samples it lets through, put on it
        let samples = match self.ge.assist.as_mut() {
            Some(a) => a.take(sample),
            None => vec![sample],
        };
        self.add_samples(samples);
        // inputs coming while the pen rests: it may have rested long enough
        if let Some(now) = self.pen_time {
            self.shape_check(now);
        }
    }

    /// Where the system expects the pen to be next (screen points and pressures, in order): the
    /// stroke's reach drawn on to them for showing only, taken away at the next sample (or the
    /// stroke's end). Not while the stroke is held to a ruler or guide or turned into a shape.
    pub fn stroke_predict(&mut self, points: &[(Vec2, f32)]) {
        if self.ge.assist.is_some() || self.shaped().is_some() || self.shape_edit_grabbing() {
            return;
        }
        let Some((turn, back)) = self.stroke.as_ref().filter(|s| s.vector.is_none()).map(|s| (s.turn, s.back)) else {
            return;
        };
        let orientation = self.canvas_orientation() - turn;
        let samples: Vec<Sample> = points
            .iter()
            .filter_map(|(at, pressure)| {
                let q = back.apply(self.view.screen_to_canvas(*at)?);
                Some(Sample { tilt: self.pen_tilt, orientation, ..Sample::new(q.x, q.y, *pressure) })
            })
            .collect();
        if let Some(stroke) = self.stroke.as_mut() {
            stroke.builder.predict(&samples);
        }
        self.show_tail(true);
    }

    /// A run of a pointer's moves is about to be taken in at once (a frame's): the line's reach to
    /// the pen waits for the last of them.
    pub(crate) fn moves_taking(&mut self) {
        self.moves_held = true;
    }

    /// The run of moves is taken in (and the system's guesses after it): the line's reach to the
    /// pen shown now, from where the stroke got to (once a frame, so every frame shows it reaching
    /// the latest sample).
    pub(crate) fn moves_taken(&mut self) {
        self.moves_held = false;
        if let Some(stroke) = self.stroke.as_mut() {
            stroke.tail_at = None;
        }
        self.show_tail(true);
    }

    /// Canvas samples into the stroke (in the layer's own pixels), painted, and the line's reach
    /// to the pen shown.
    fn add_samples(&mut self, samples: Vec<Sample>) {
        for sample in samples {
            let Some(stroke) = self.stroke.as_mut() else { return };
            let q = stroke.back.apply(Vec2::new(sample.x, sample.y));
            let dabs = stroke.builder.add(Sample { x: q.x, y: q.y, ..sample });
            // a wet stroke's stamps wait for the rest of their frame's
            let wet = match &stroke.paint {
                Painter::Smudge(_) => true,
                Painter::Paint(p) => p.is_wet() && stroke.vector.is_none(),
            };
            if wet && let Some(now) = sample.time {
                let (frame, start) = *stroke.wet_frame.get_or_insert((0, now));
                let this = ((now - start) / WET_FRAME).floor() as i64;
                if this != frame {
                    let waiting = std::mem::take(&mut stroke.wet_pending);
                    stroke.wet_frame = Some((this, start));
                    stroke.wet_pending = dabs;
                    stroke.wet_samples = 1;
                    self.paint_dabs(&waiting);
                } else {
                    stroke.wet_pending.extend(dabs);
                    stroke.wet_samples += 1;
                }
                continue;
            }
            self.paint_dabs(&dabs);
        }
        self.show_tail(true);
    }

    /// A pixel stroke with smoothing shows where its line will reach the pen, unless its brush
    /// (or Settings) shows the gap or it doesn't catch up: laid on the layer for showing only,
    /// taken away and laid again as the pen goes on (`again`), and taken away for good as the
    /// stroke ends. Not on vector layers, for smudges or wet brushes.
    fn show_tail(&mut self, again: bool) {
        // (a run of moves taken in at once shows it after its last)
        if again && self.moves_held {
            return;
        }
        let Some(stroke) = self.stroke.as_mut() else { return };
        if stroke.vector.is_some() {
            return;
        }
        let Painter::Paint(p) = &mut stroke.paint else { return };
        // shown again once a screen's frame at most (pens send samples faster: a big brush's
        // reach ahead is costly to lay)
        let now = self.pen_time;
        if again
            && let (Some(now), Some(at)) = (now, stroke.tail_at)
            && now >= at
            && now - at < TAIL_EVERY
        {
            return;
        }
        stroke.tail_at = now;
        let old = std::mem::replace(&mut stroke.tail, tooncraft_engine::geom::IRect::EMPTY);
        let dabs = if again && !p.is_wet() { stroke.builder.tail() } else { Vec::new() };
        if dabs.is_empty() && old.is_empty() {
            return;
        }
        let dabs = if stroke.copies.is_empty() { dabs } else { guides::with_copies(&dabs, &stroke.copies) };
        let (scene, layer, drawing, target) = (stroke.scene, stroke.layer, stroke.drawing, stroke.drawing_layer);
        let raster = open_clip(&mut self.project, scene, stroke.symbol)
            .and_then(|c| c.layers.get_mut(layer))
            .and_then(|r| r.drawings.iter_mut().find(|d| d.id == drawing))
            .and_then(|d| d.layers.iter_mut().find(|l| l.id == target))
            .map(|l| &mut l.pixels);
        if let Some(raster) = raster {
            stroke.tail = p.show_instead(&dabs, raster, old);
        }
        self.changed();
    }

    fn paint_dabs(&mut self, dabs: &[tooncraft_engine::brush::Dab]) {
        if dabs.is_empty() {
            return;
        }
        let Some(stroke) = self.stroke.as_mut() else { return };
        let mirrored;
        let dabs = if stroke.copies.is_empty() {
            dabs
        } else {
            mirrored = guides::with_copies(dabs, &stroke.copies);
            mirrored.as_slice()
        };
        if let Some(v) = stroke.vector.as_mut() {
            let (scene, layer, drawing, target) = (stroke.scene, stroke.layer, stroke.drawing, stroke.drawing_layer);
            let symbol = stroke.symbol;
            // (a line shows as it is, a trim over the canvas)
            let painted = !matches!(v.kind, VectorKind::Line | VectorKind::Trim);
            let rect = match &mut stroke.paint {
                Painter::Paint(p) if painted => p.add_dabs(dabs),
                _ => tooncraft_engine::geom::IRect::EMPTY,
            };
            let raster = open_clip(&mut self.project, scene, symbol)
                .and_then(|c| c.layers.get_mut(layer))
                .and_then(|r| r.drawings.iter_mut().find(|d| d.id == drawing))
                .and_then(|d| d.layers.iter_mut().find(|l| l.id == target))
                .map(|l| &mut l.pixels);
            if let Some(raster) = raster {
                v.add(dabs, raster);
                if let Painter::Paint(p) = &mut stroke.paint
                    && !rect.is_empty()
                {
                    p.apply_changed(raster, rect);
                }
            }
            self.tell_if_cut();
            self.changed();
            return;
        }
        // stamps wholly off the layer's area (its canvas, where its transform puts it) lay nothing:
        // the notice says so
        let outside = matches!(&stroke.paint, Painter::Paint(p) if p.outside(dabs));
        let rect = match &mut stroke.paint {
            Painter::Paint(p) => p.add_dabs(dabs),
            // a smudge works on the layer as it goes
            Painter::Smudge(_) => tooncraft_engine::geom::IRect::new(0, 0, 1, 1),
        };
        if outside {
            self.notice = Some(Cow::Borrowed(OUTSIDE_LAYER));
            self.notice_fade = Some(crate::chrome::OUTSIDE_NOTICE_FADE);
        }
        if rect.is_empty() {
            return;
        }
        let (scene, layer, drawing, target) = (stroke.scene, stroke.layer, stroke.drawing, stroke.drawing_layer);
        let raster = open_clip(&mut self.project, scene, stroke.symbol)
            .and_then(|c| c.layers.get_mut(layer))
            .and_then(|r| r.drawings.iter_mut().find(|d| d.id == drawing))
            .and_then(|d| d.layers.iter_mut().find(|l| l.id == target))
            .map(|l| &mut l.pixels);
        if let Some(raster) = raster {
            match &mut stroke.paint {
                Painter::Paint(p) => p.apply_changed(raster, rect),
                Painter::Smudge(s) => {
                    let touched = s.add_dabs(raster, dabs);
                    if let Some((mask, before)) = &stroke.held {
                        tooncraft_engine::selection::hold_in(raster, before, mask, touched);
                    }
                }
            }
        }
        self.tell_if_cut();
        self.changed();
    }

    /// The stroke under way has had pixels left out past the most its layer's picture may reach
    /// (a layer moved, turned or scaled far from the page): the notice says so, once a stroke.
    fn tell_if_cut(&mut self) {
        let Some(stroke) = self.stroke.as_mut() else { return };
        if stroke.told_cut || tooncraft_engine::raster::cut_here() == stroke.cut_at {
            return;
        }
        stroke.told_cut = true;
        self.notice = Some(Cow::Borrowed(PAST_REACH));
        self.notice_fade = Some(crate::chrome::OUTSIDE_NOTICE_FADE);
    }

    /// The stroke ends: it becomes an undo step. A pipette pick ends here: its colour joins the
    /// recent ones.
    pub fn stroke_end(&mut self) {
        self.end_press();
        self.refit_if_due();
    }

    fn end_press(&mut self) {
        if self.gradient_pressed() {
            self.gradient_delete = self.gradient_release();
            return;
        }
        if self.crop_pressing() {
            self.crop_end();
            return;
        }
        if self.guide_pressing() {
            self.guide_press_end();
            return;
        }
        if self.liquify_pressing() {
            self.liquify_stroke_end();
            return;
        }
        if self.vector_smudging() {
            self.vector_smudge_end();
            return;
        }
        if self.transform_pressing() {
            self.transform_end();
            return;
        }
        if self.selection_drawing() {
            self.selection_end();
            return;
        }
        if self.path_pressing() {
            self.path_end();
            return;
        }
        if self.bone_pressing() {
            self.bone_end();
            return;
        }
        if self.mesh_pressing() {
            self.mesh_end();
            return;
        }
        if self.text_pressing() {
            self.text_end();
            return;
        }
        if self.pipette_pressing() {
            self.pipette_end(self.pen_time.unwrap_or(0.0));
            return;
        }
        if let Some(press) = self.filling.take() {
            let before = press.before.clone();
            if press.stale {
                self.project = before.project.clone();
                self.pour_fill(press.at);
            }
            let i = self.selected_drawing_layer();
            if let Some(l) = self.current_drawing_mut().and_then(|d| d.layers.get_mut(i)) {
                l.settle_pivot();
                let id = l.id;
                self.recentre_holders(id);
            }
            let changed = self.symbols_changed(&before.project);
            self.record_step(Step::Fill, before);
            self.forget_changed_symbols(changed);
            self.changed();
        }
        // a shape that followed the pen is laid as it is now, and kept for Edit Shape
        self.shape_flush();
        let shaped = self.shaping.take().and_then(shape_assist::Shaping::into_shape);
        let edited = self.shape_edit_grabbing();
        // samples still waiting for a guide's line go on the line their way gives
        if let Some(mut held) = self.ge.assist.take() {
            let waiting = held.flush();
            self.add_samples(waiting);
        }
        // the line's shown reach goes: the stroke's end lays its own
        self.show_tail(false);
        let Some(mut stroke) = self.stroke.take() else { return };
        // a wet stroke's last frame goes down with its end
        let mut dabs = std::mem::take(&mut stroke.wet_pending);
        dabs.extend(stroke.builder.finish());
        // what the stroke left of the paint load, for the next stroke of a brush that doesn't
        // reload
        let brush = stroke.builder.brush();
        if !brush.load_after_stroke {
            let (id, left) = (brush.id.clone(), stroke.builder.load());
            self.loads_left.retain(|(b, _)| *b != id);
            self.loads_left.push((id, left));
        }
        let before = stroke.before.clone();
        let target = (stroke.scene, stroke.layer, stroke.drawing, stroke.drawing_layer);
        let symbol = stroke.symbol;
        let name = match (&stroke.paint, stroke.vector.as_ref().map(|v| v.kind)) {
            (_, Some(kind)) if kind.erases() => Step::VectorEraserStroke,
            (_, Some(_)) => Step::VectorStroke,
            (Painter::Smudge(_), None) => Step::SmudgeStroke,
            _ if self.tool == Tool::Eraser => Step::EraserStroke,
            _ => Step::Stroke,
        };
        self.stroke = Some(stroke);
        self.paint_dabs(&dabs);
        self.auto_fill_stroke();
        if let Some(mut stroke) = self.stroke.take()
            && let Some(v) = stroke.vector.as_mut()
        {
            v.follow(stroke.builder.path());
            let v = &*v;
            let placed = if v.kind == VectorKind::Trim { self.placed_for(stroke.back) } else { Default::default() };
            let merge = self.merge_vector_strokes;
            // the layers selected: the one stroked and those beside it
            let mut chosen = self.secondary_layers.clone();
            chosen.push(stroke.drawing_layer);
            let only = self.only_erase_paths.then_some(chosen.as_slice());
            let drawing = open_clip(&mut self.project, stroke.scene, stroke.symbol)
                .and_then(|c| c.layers.get_mut(stroke.layer))
                .and_then(|r| r.drawings.iter_mut().find(|d| d.id == stroke.drawing));
            let mut changed = false;
            if let Some(d) = drawing
                && let Some(i) = d.layers.iter().position(|l| l.id == stroke.drawing_layer)
            {
                changed = paths::finish_vector_stroke(v, d, i, merge, only, &placed);
            }
            // (its shapes drawn past the most the picture may reach: said once a stroke)
            if changed && !stroke.told_cut && tooncraft_engine::raster::cut_here() != stroke.cut_at {
                self.notice = Some(Cow::Borrowed(PAST_REACH));
                self.notice_fade = Some(crate::chrome::OUTSIDE_NOTICE_FADE);
            }
            if !changed {
                // nothing made or cut: as if the stroke never was
                self.drawing_layer = stroke.chosen_before;
                self.restore(before);
                return;
            }
        }
        self.stroke = None;
        // the pivot follows what the stroke made
        let (scene, row, drawing, layer) = target;
        if let Some(l) = open_clip(&mut self.project, scene, symbol)
            .and_then(|c| c.layers.get_mut(row))
            .and_then(|r| r.drawings.iter_mut().find(|d| d.id == drawing))
            .and_then(|d| d.layers.iter_mut().find(|l| l.id == layer))
        {
            l.settle_pivot();
        }
        // and so do the groups holding it
        self.recentre_holders(layer);
        let changed = self.symbols_changed(&before.project);
        self.record_step(name, before);
        if let Some(shape) = shaped {
            self.keep_shape(shape, edited);
        }
        self.forget_changed_symbols(changed);
        self.changed();
    }

    /// Where the current drawing's layers lie in the space of the one `back` takes the canvas to.
    fn placed_for(&self, back: Affine) -> paths::Placed {
        let layers = self.current_drawing().map(|d| d.layers.as_slice()).unwrap_or_default();
        let maps = layers.iter().enumerate().filter_map(|(k, l)| Some((l.id, self.drawing_layer_world(k)?.then(back))));
        paths::Placed { maps: maps.collect(), local: self.local_frame().unwrap_or(0) }
    }

    /// Where layer `index` of the current drawing shows on the canvas now: the map from its pixels.
    pub(crate) fn drawing_layer_world(&self, index: usize) -> Option<Affine> {
        let clip = self.clip()?;
        let row = clip.layers.get(self.layer)?;
        let d = row.drawings.get(row.drawing_at(self.frame)?)?;
        let l = d.layers.get(index)?;
        let local = i64::from(self.frame) - i64::from(d.start);
        Some(row.world_of(l, self.frame, local, clip.fps, self.effects_shown()))
    }

    fn end_stroke(&mut self) {
        // a drawing's grip still dragged: its retiming is a step of its own, before what comes next
        self.retime_end();
        if self.stroke.is_some()
            || self.vector_smudging()
            || self.filling.is_some()
            || self.guide_pressing()
            || self.liquify_pressing()
            || self.transform_pressing()
            || self.selection_drawing()
            || self.path_pressing()
            || self.bone_pressing()
            || self.mesh_pressing()
            || self.text_pressing()
            || self.crop_pressing()
        {
            self.stroke_end();
        }
    }

    /// The stroke is called off (a second finger came: a gesture, not a stroke): the editor goes
    /// back to how it was before it. A fill poured by that finger is taken back too. The pictures
    /// it brings back show from the next frame on, whole: one let go of while the press was under
    /// way (a phone's memory warning, the unpacking budget) is unpacked again at once rather than
    /// left to a stand-in, under which the canvas kept showing the stroke all through the pinch.
    pub fn cancel_stroke(&mut self) {
        // the current drawing's pictures as the press left them, to tell which it brings back
        let shown: Vec<(Id, u64)> = self
            .current_drawing()
            .map(|d| d.layers.iter().map(|l| (l.id, l.pixels.stamp())).collect())
            .unwrap_or_default();
        self.cancel_press();
        if let Some(d) = self.current_drawing() {
            let back =
                d.layers.iter().filter(|l| shown.iter().any(|&(id, stamp)| id == l.id && stamp != l.pixels.stamp()));
            let ids: Vec<Id> = back.map(|l| l.id).collect();
            self.brought_back.extend(ids);
        }
        self.refit_if_due();
    }

    fn cancel_press(&mut self) {
        self.gradient_cancel();
        self.crop_cancel();
        self.pipette_cancel();
        self.ge.assist = None;
        self.shaping = None;
        if self.shape_edit_grabbing() {
            self.shape_edit = None;
        }
        self.guide_press_cancel();
        self.liquify_cancel();
        self.vector_smudge_cancel();
        self.transform_cancel();
        self.selection_cancel();
        self.path_cancel();
        self.bone_cancel();
        self.mesh_cancel();
        self.text_cancel();
        if let Some(press) = self.filling.take() {
            let threshold = press.threshold_then;
            self.restore(press.before);
            self.set_fill_settings(FillSettings { threshold, ..self.fill });
        }
        if let Some(stroke) = self.stroke.take() {
            self.drawing_layer = stroke.chosen_before;
            self.restore(stroke.before);
        }
    }

    /// A brush, eraser or smudge stroke is being laid.
    pub(crate) fn painting(&self) -> bool {
        self.stroke.is_some()
    }

    /// How many of the last samples taken into the stroke under way have paint still to be laid: a
    /// wet brush's, a smudge's or Liquify's, waiting for the rest of their frame's (see
    /// [`WET_FRAME`]), and those waiting for a guide's line to be chosen. No frame shows them yet (for the stroke's
    /// line in the log: see `applog::stroke_lag`).
    pub(crate) fn samples_unlaid(&self) -> usize {
        let wet = self.stroke.as_ref().filter(|s| !s.wet_pending.is_empty()).map_or(0, |s| s.wet_samples);
        wet + self.ge.assist.as_ref().map_or(0, |a| a.samples_waiting()) + self.liquify_unlaid()
    }

    /// The vector layer a stroke under way is laid on: its picture shows the stroke, its shapes
    /// take it only when the pen lifts.
    pub(crate) fn vector_stroked(&self) -> Option<Id> {
        self.stroke.as_ref().filter(|s| s.vector.is_some()).map(|s| s.drawing_layer)
    }

    pub fn stroking(&self) -> bool {
        self.stroke.is_some()
            || self.filling.is_some()
            || self.liquify_pressing()
            || self.transform_pressing()
            || self.selection_drawing()
            || self.path_pressing()
            || self.bone_pressing()
            || self.mesh_smudging()
    }

    // ---- the fill tool ----

    pub fn fill_settings(&self) -> FillSettings {
        self.fill
    }

    /// The fill tool's settings (kept between runs by the session).
    pub fn set_fill_settings(&mut self, s: FillSettings) {
        let s = s.clamped();
        if s != self.fill {
            self.fill = s;
            self.settings_changed = true;
            self.changed();
        }
    }

    /// The top bar's Threshold slider, 0..1 (the threshold out of 255).
    pub fn fill_threshold(&self) -> f32 {
        f32::from(self.fill.threshold) / 255.0
    }

    pub fn set_fill_threshold(&mut self, slider: f32) {
        if slider.is_finite() {
            let threshold = (slider.clamp(0.0, 1.0) * 255.0).round() as u8;
            self.set_fill_settings(FillSettings { threshold, ..self.fill });
        }
    }

    /// Whether the settings changed since this was last asked (and clears it).
    pub fn take_settings_changed(&mut self) -> bool {
        std::mem::take(&mut self.settings_changed)
    }

    /// Where a fill of drawing layer `target` (by id) finds its area: the layers, the lowest first,
    /// the colour under them (premultiplied), and whether it is the layer filled alone. A fill
    /// reference that isn't what is filled overrides the source: a row marked as one (its drawing
    /// on the current frame), else a layer of the drawing filled; otherwise every visible layer of
    /// the visible rows over the paper, or the layer itself.
    fn fill_source(&self, target: Id) -> FillSource<'_> {
        let Some(clip) = self.clip() else { return (Vec::new(), [0; 4], false) };
        let frame = self.frame;
        fn drawing_of(row: &AnimationLayer, frame: u32) -> Option<&Drawing> {
            row.drawing_at(frame).and_then(|i| row.drawings.get(i))
        }
        // every source as it lies under the target layer's own pixels
        let target_back = self
            .drawing_layer_world(self.selected_drawing_layer())
            .and_then(|m| m.inverse())
            .unwrap_or(Affine::IDENTITY);
        let (w, h) = self.canvas_size();
        let how = Under { frame, fps: clip.fps, fx: self.effects_shown(), back: target_back, size: (w, h) };
        if let Some((i, row)) = clip.layers.iter().enumerate().find(|(_, r)| r.fill_reference)
            && i != self.layer
        {
            let stack = drawing_of(row, frame).map_or_else(Vec::new, |d| {
                d.layers
                    .iter()
                    .rev()
                    .filter(|l| l.visible)
                    .map(|l| (how.under(row, d, l), l.opacity_at(i64::from(frame) - i64::from(d.start))))
                    .collect()
            });
            return (stack, [0; 4], false);
        }
        let current_row = clip.layers.get(self.layer);
        let current = current_row.and_then(|r| drawing_of(r, frame));
        if let (Some(row), Some(d)) = (current_row, current)
            && let Some(reference) = d.layers.iter().find(|l| l.fill_reference)
            && reference.id != target
        {
            return (vec![(how.under(row, d, reference), 1.0)], [0; 4], false);
        }
        if self.fill.all_layers {
            let mut out = Vec::new();
            for row in clip.layers.iter().rev().filter(|r| r.visible) {
                let Some(d) = drawing_of(row, frame) else { continue };
                let local = i64::from(frame) - i64::from(d.start);
                for l in d.layers.iter().rev().filter(|l| l.visible || l.id == target) {
                    out.push((how.under(row, d, l), (row.opacity * l.opacity_at(local)).clamp(0.0, 1.0)));
                }
            }
            let paper = if self.paper_shown(clip) { clip.paper_colour_at(frame).premultiplied_bytes() } else { [0; 4] };
            return (out, paper, false);
        }
        let own = current.and_then(|d| d.layers.iter().find(|l| l.id == target));
        (own.map(|l| (Cow::Borrowed(&l.pixels), 1.0)).into_iter().collect(), [0; 4], true)
    }

    /// The fill tool goes down at screen point `at`: the area under it takes the colour on the
    /// selected layer at once (one undo step, taken when the pointer lifts). False off the canvas,
    /// or where the layer may not be filled (hidden or locked, or empty for an erasing fill).
    fn fill_begin(&mut self, at: Vec2) -> bool {
        let before = self.snapshot();
        let started = std::time::Instant::now();
        if !self.pour_fill(at) {
            self.project = before.project;
            return false;
        }
        let now = self.pen_time.unwrap_or(0.0);
        let threshold = self.fill.threshold;
        self.filling = Some(FillPress {
            before,
            at,
            down: now,
            threshold_then: threshold,
            threshold: f32::from(threshold),
            last: None,
            poured: now,
            took: started.elapsed().as_secs_f64(),
            stale: false,
        });
        self.changed();
        true
    }

    /// The fill tool's pointer moves: held long enough, a drag across changes the threshold (the
    /// faster, the more) and the fill is poured again from where it was, now and then.
    fn fill_drag(&mut self, at: Vec2) {
        let now = self.pen_time.unwrap_or(0.0);
        let vp = self.viewport;
        let Some(press) = self.filling.as_mut() else { return };
        if now - press.down < FILL_HOLD {
            return;
        }
        let Some((x0, t0)) = press.last.replace((at.x, now)) else { return };
        let density = vp.density.max(1e-3);
        let dx = (at.x - x0) / density;
        let dt = ((now - t0) as f32).max(1e-3);
        let across = (0.7 * vp.width / density).max(1.0);
        press.threshold = (press.threshold + dx * (dx.abs() / dt / 400.0) / across * 255.0).clamp(0.0, 255.0);
        let threshold = press.threshold.round() as u8;
        if threshold == self.fill.threshold {
            return;
        }
        // only pixel fills change with the threshold (a path fill has moved the selection)
        let pixels = self
            .current_drawing()
            .and_then(|d| d.layers.get(self.selected_drawing_layer()))
            .is_some_and(|l| l.is_pixel());
        let Some(press) = self.filling.as_mut().filter(|_| pixels) else { return };
        press.stale = true;
        // the previews come no closer than twice the time a fill takes (a tenth to a second)
        let due = press.poured + (2.0 * press.took).clamp(0.1, 1.0);
        let (spot, before) = (press.at, press.before.project.clone());
        self.set_fill_settings(FillSettings { threshold, ..self.fill });
        if now < due {
            return;
        }
        let started = std::time::Instant::now();
        self.project = before;
        self.pour_fill(spot);
        if let Some(press) = self.filling.as_mut() {
            press.poured = now;
            press.took = started.elapsed().as_secs_f64();
            press.stale = false;
        }
        self.changed();
    }

    /// Pours the fill at screen point `at` into the selected layer (making a drawing on an empty
    /// frame); false when nothing could be filled (the project may have changed then: the caller
    /// puts it back).
    fn pour_fill(&mut self, at: Vec2) -> bool {
        let Some(on_canvas) = self.view.screen_to_canvas(at) else { return false };
        let (w, h) = self.canvas_size();
        let Some(row) = self.clip().and_then(|c| c.layers.get(self.layer)) else { return false };
        if !row.visible || row.locked || !row.holds_drawings() {
            return false;
        }
        let erasing = self.fill.blend == FillBlend::Erase;
        // filling an empty frame makes a drawing there first, as Add Drawing does
        if self.current_drawing_index().is_none() {
            if erasing {
                return false;
            }
            let drawing = self.project.new_drawing(self.frame, self.drawing_length.max(1));
            self.add_on_row(self.layer, drawing);
        }
        // a path layer or a vector group: the vector fill's path layers
        let k = self.selected_drawing_layer();
        let paths = self.current_drawing().is_some_and(|d| {
            d.layers.get(k).is_some_and(|l| l.visible && !l.locked && (l.is_path() || d.is_vector_group(k)))
        });
        if paths {
            return !erasing && self.path_fill(k, on_canvas);
        }
        let target = self
            .current_drawing()
            .and_then(|d| d.layers.get(self.drawing_layer.min(d.layers.len().saturating_sub(1))))
            // a text's picture is its text's
            .filter(|l| l.visible && !l.locked && !l.is_text())
            .map(|l| (l.id, l.pixels.is_clear(), l.is_vector()));
        let Some((target, empty, vector)) = target else { return false };
        // the tap as it lies on the layer's own pixels (its transform undone)
        let world = self.drawing_layer_world(self.selected_drawing_layer()).unwrap_or(Affine::IDENTITY);
        let Some(p) = world.inverse().map(|b| b.apply(on_canvas)) else { return false };
        if !(p.x >= 0.0 && p.y >= 0.0 && p.x < w as f32 && p.y < h as f32) {
            return false;
        }
        let seed = (p.x as u32, p.y as u32);
        if vector {
            return self.vector_fill(target, p);
        }
        // erasing a layer with nothing on it does nothing, nor erasing one whose transparency is
        // locked
        let alpha_locked = self.alpha_locked(self.selected_drawing_layer());
        if erasing && (empty || alpha_locked) {
            return false;
        }
        let (settings, colour) = (self.fill, self.colour);
        let (layers, under, alone) = self.fill_source(target);
        let sources: Vec<(&Raster, f32)> = layers.iter().map(|(r, o)| (r.as_ref(), *o)).collect();
        let area = fill::find_area(&sources, under, w, h, seed, colour, erasing, &settings);
        drop(sources);
        drop(layers);
        let Some(area) = area.filter(|a| !a.coverage.is_empty()) else { return false };
        let how = match settings.blend {
            // with the transparency locked, Automatic pours in front, without recolouring
            FillBlend::Automatic if alpha_locked => Pour::InFront,
            _ => Pour::for_fill(&settings, area.tapped, alone),
        };
        // with a selection, the fill stays inside it
        let held = self.layer_mask(self.selected_drawing_layer());
        let Some(raster) = self
            .current_drawing_mut()
            .and_then(|d| d.layers.iter_mut().find(|l| l.id == target))
            .map(|l| &mut l.pixels)
        else {
            return false;
        };
        let before = held.as_ref().map(|_| raster.clone());
        let touched = if alpha_locked {
            fill::pour_keeping_alpha(raster, &area.coverage, colour, how)
        } else {
            fill::pour(raster, &area.coverage, colour, how)
        };
        if let (Some(mask), Some(before)) = (&held, &before) {
            tooncraft_engine::selection::hold_in(raster, before, mask, touched);
        }
        true
    }

    /// Makes row `index` the scene's fill reference, or no longer one if it is (one at most: the
    /// others stop being one). One undo step.
    pub fn toggle_row_fill_reference(&mut self, index: usize) -> bool {
        self.step(Step::FillReference, |e| {
            let Some(clip) = e.clip_mut() else { return false };
            let Some(on) = clip.layers.get(index).map(|r| !r.fill_reference) else { return false };
            for (i, r) in clip.layers.iter_mut().enumerate() {
                r.fill_reference = on && i == index;
            }
            true
        })
    }

    /// Makes layer `index` of the current drawing its fill reference, or no longer one if it is
    /// (one at most in the drawing). One undo step.
    pub fn toggle_layer_fill_reference(&mut self, index: usize) -> bool {
        self.step(Step::FillReference, |e| {
            let Some(d) = e.current_drawing_mut() else { return false };
            let Some(on) = d.layers.get(index).map(|l| !l.fill_reference) else { return false };
            for (i, l) in d.layers.iter_mut().enumerate() {
                l.fill_reference = on && i == index;
            }
            true
        })
    }

    // ---- the timeline ----

    /// The last frame the timeline reaches.
    pub fn reach(&self) -> u32 {
        self.clip().map_or(1, Clip::length).saturating_add(ROOM_PAST_END)
    }

    pub fn go_to_frame(&mut self, frame: u32) {
        self.end_stroke();
        // setting the frame (to the same one too) drops what is selected beside the selection
        if !self.playing() {
            self.clear_secondary();
        }
        let f = frame.clamp(1, self.reach());
        if f != self.frame {
            self.drop_lift();
            // a slider moved on another frame is another undo step (its key is another one)
            if !self.playing() {
                self.merging = None;
            }
            self.frame = f;
            self.changed();
            // a Liquify session ends with its drawing
            self.liquify_settle();
        }
    }

    /// To the last frame of the scene's drawings.
    pub fn go_to_last_frame(&mut self) {
        self.go_to_frame(self.length());
    }

    pub fn previous_frame(&mut self) {
        self.go_to_frame(self.frame.saturating_sub(1).max(1));
    }

    pub fn next_frame(&mut self) {
        self.go_to_frame(self.frame.saturating_add(1));
    }

    /// Starts retiming the selected row's drawing on the current frame by its end grip (`end`)
    /// or its start grip, with the drawings selected beside it. False when there is no drawing there.
    pub fn retime_begin(&mut self, end: bool) -> bool {
        let Some(id) = self.current_drawing_id() else { return false };
        self.retime_drawing_begin(id, end)
    }

    /// Starts retiming drawing `id` (the current one or one selected beside it) by its end grip
    /// (`end`) or its start grip: every selected drawing moves its end (or start) as far.
    pub fn retime_drawing_begin(&mut self, id: Id, end: bool) -> bool {
        self.end_stroke();
        if self.selected_group_cell() == Some(id) {
            return self.retime_group_begin(end);
        }
        let current = self.current_drawing_id();
        let selected = |d: Id| Some(d) == current || self.secondary_drawings.contains(&d);
        let exists = |d: Id| self.clip().is_some_and(|c| c.layers.iter().any(|r| r.drawing_index(d).is_some()));
        if !selected(id) || !exists(id) {
            return false;
        }
        let mut drawings = vec![id];
        drawings.extend(
            current.into_iter().chain(self.secondary_drawings.iter().copied()).filter(|d| *d != id && exists(*d)),
        );
        self.retime = Some(Retime { before: self.snapshot(), drawings, group: None, end, frames: 0 });
        true
    }

    /// The grip has been dragged `frames` frames from where it was (negative to the left), each
    /// drawing keeping at least one frame.
    ///
    /// - The end grip lengthens or shortens each drawing. With the magnet on, a longer one pushes
    ///   the later drawings along as far as it runs into them, and a shorter one that the next
    ///   drawing touched pulls every later drawing back with it. With the magnet off it only
    ///   grows into free frames and leaves a gap when it shrinks.
    /// - The start grip moves each start, the end staying put. With the magnet on, the drawing
    ///   before follows a start it touched and gives up frames (keeping one) to a start moved
    ///   into it; with the magnet off a start never passes it and leaves a gap.
    pub fn retime_to(&mut self, frames: i32) {
        let Some(r) = self.retime.as_mut() else { return };
        if r.frames == frames {
            return;
        }
        r.frames = frames;
        let r = r.clone();
        self.project = r.before.project.clone();
        if let Some(g) = r.group {
            self.retime_group_to(g, r.end, frames);
            self.settle_groups();
            self.changed();
            return;
        }
        let (scene, magnet) = (self.scene, self.magnetic);
        let Some(clip) = open_clip(&mut self.project, scene, self.entered.last().map(|e| e.clip)) else { return };
        let mut held_start = None;
        for row in &mut clip.layers {
            // this row's retimed drawings, in order
            let mut mine: Vec<usize> = (0..row.drawings.len())
                .filter(|&i| row.drawings.get(i).is_some_and(|d| r.drawings.contains(&d.id)))
                .collect();
            if mine.is_empty() {
                continue;
            }
            if r.end {
                // the last first, so each push carries those after it whole
                mine.reverse();
                for i in mine {
                    retime_end_of(row, i, frames, magnet);
                }
            } else {
                for i in mine {
                    if let Some(start) = retime_start_of(row, i, frames, magnet)
                        && row.drawings.get(i).map(|d| d.id) == r.drawings.first().copied()
                    {
                        held_start = Some(start);
                    }
                }
            }
        }
        // one drawing alone keeps the current frame on its start
        if let (Some(start), 1) = (held_start, r.drawings.len()) {
            self.frame = start;
        }
        // what follows these rows goes on doing so on the frames they have now
        self.settle_groups();
        self.changed();
    }

    /// The grip is let go: the retiming becomes one undo step (none if nothing changed).
    pub fn retime_end(&mut self) {
        if let Some(r) = self.retime.take()
            && r.frames != 0
        {
            self.record_step(Step::Timing, r.before);
            self.forget_symbol_pictures();
            self.changed();
        }
    }

    /// Goes to the start of the drawing before the current one on the selected row.
    pub fn previous_drawing(&mut self) -> bool {
        let Some(row) = self.clip().and_then(|c| c.layers.get(self.layer)) else { return false };
        let target = match row.drawing_at(self.frame) {
            // inside a drawing: back to its start first
            Some(i) => row.drawings.get(i).filter(|d| d.start < self.frame).map(|d| d.start).or_else(|| {
                let p = i.checked_sub(1)?;
                row.drawings.get(p).map(|d| d.start)
            }),
            None => row.drawing_before(self.frame).and_then(|i| row.drawings.get(i)).map(|d| d.start),
        };
        match target {
            Some(f) => {
                self.go_to_frame(f);
                true
            }
            None => false,
        }
    }

    /// Goes to the start of the drawing after the current one on the selected row.
    pub fn next_drawing(&mut self) -> bool {
        let Some(row) = self.clip().and_then(|c| c.layers.get(self.layer)) else { return false };
        let target = row.drawing_after(self.frame).and_then(|i| row.drawings.get(i)).map(|d| d.start);
        match target {
            Some(f) => {
                self.go_to_frame(f);
                true
            }
            None => false,
        }
    }

    pub fn select_layer(&mut self, index: usize) {
        self.end_stroke();
        if index < self.clip().map_or(0, |c| c.layers.len()) && index != self.layer {
            self.clear_secondary();
            // keyframe mode's selected keys are the row's it leaves (its selected property rows stay
            // with it)
            self.key_pick.keys.clear();
            self.drop_lift();
            self.commit_points();
            self.let_points_go();
            self.layer = index;
            self.drawing_layer = 0;
            self.changed();
            self.liquify_settle();
        }
    }

    /// The selected rows a drawing can go on: the selected one, then those selected beside it (not
    /// groups, nor sound rows: Add Drawing and Duplicate Drawing pass a sound row by), by place
    /// among the scene's rows.
    fn drawing_rows(&self) -> Vec<usize> {
        let Some(clip) = self.clip() else { return Vec::new() };
        let beside = self.secondary_rows.iter().filter_map(|id| clip.layers.iter().position(|r| r.id == *id));
        let mut rows: Vec<usize> = std::iter::once(self.layer).chain(beside).collect();
        rows.dedup();
        rows.retain(|&k| clip.layers.get(k).is_some_and(|r| r.holds_drawings() && !r.sound));
        rows
    }

    /// Adds a blank drawing on each selected row for the current frame (splitting the drawing
    /// there or following it, as Settings' split option says; on an empty frame, there); the
    /// current frame moves to the selected row's. One undo step.
    pub fn add_drawing(&mut self) -> bool {
        self.step(Step::NewDrawing, |e| {
            let mut done = false;
            for row in e.drawing_rows() {
                let drawing = e.project.new_drawing(e.frame, e.drawing_length.max(1));
                done |= e.add_on_row(row, drawing);
            }
            done && e.clear_secondary_in_step()
        })
    }

    /// Copies the drawing on the current frame (or, on an empty frame, the one before it) of each
    /// selected row as Add Drawing places a new one, a copy that takes the rest of a drawing playing
    /// on from there (see [`Editor::copy_for_frame`]); the current frame moves to the selected
    /// row's copy. One undo step. With two drawings or more selected, each row's selected drawings are
    /// pasted again after themselves instead (see `clipboard`).
    pub fn duplicate_drawing(&mut self) -> bool {
        if self.chosen_drawings().len() >= 2 {
            return self.duplicate_chosen_drawings();
        }
        self.step(Step::DrawingDuplicated, |e| {
            let mut done = false;
            for k in e.drawing_rows() {
                let row = e.clip().and_then(|c| c.layers.get(k));
                let source = row.and_then(|r| r.drawing_at(e.frame).or_else(|| r.drawing_before(e.frame)));
                let Some(d) = source.and_then(|i| row?.drawings.get(i)).cloned() else { continue };
                let copy = e.copy_for_frame(&d);
                done |= e.add_on_row(k, copy);
            }
            done && e.clear_secondary_in_step()
        })
    }

    /// The drawing menu's Add Drawing, and the empty frame's Add Drawing and Duplicate Drawing: a
    /// new drawing (blank, or with `copy` a copy of the one on the current frame or before it) on
    /// the selected row alone, placed as Add Drawing places one; the current frame stays. One undo
    /// step. Nothing on a sound row.
    pub fn add_drawing_here(&mut self, copy: bool) -> bool {
        if self.clip().and_then(|c| c.layers.get(self.layer)).is_some_and(|r| r.sound) {
            return false;
        }
        self.step(Step::NewDrawing, |e| {
            let (k, frame) = (e.layer, e.frame);
            let drawing = if copy {
                let row = e.clip().and_then(|c| c.layers.get(k));
                let source = row.and_then(|r| r.drawing_at(frame).or_else(|| r.drawing_before(frame)));
                let Some(d) = source.and_then(|i| row?.drawings.get(i)).cloned() else { return false };
                e.copy_for_frame(&d)
            } else {
                e.project.new_drawing(frame, e.drawing_length.max(1))
            };
            let done = e.add_on_row(k, drawing);
            e.frame = frame;
            done && e.clear_secondary_in_step()
        })
    }

    /// The drawing menu's Split Drawing: the drawing on the current frame is cut there, a copy of it
    /// taking the rest (whatever Settings' split option says) and playing on from there (see
    /// [`Editor::copy_for_frame`]). On a sound row, Split Audio Clip (its sound going on where the first part stops).
    pub fn split_drawing(&mut self) -> bool {
        if self.clip().and_then(|c| c.layers.get(self.layer)).is_some_and(|r| r.sound) {
            return self.split_sound();
        }
        let split = self.split_drawings;
        self.split_drawings = true;
        let done = self.step(Step::DrawingSplit, |e| {
            let k = e.layer;
            let row = e.clip().and_then(|c| c.layers.get(k));
            let source = row.and_then(|r| r.drawing_at(e.frame).or_else(|| r.drawing_before(e.frame)));
            let Some(d) = source.and_then(|i| row?.drawings.get(i)).cloned() else { return false };
            let copy = e.copy_for_frame(&d);
            e.add_on_row(k, copy) && e.clear_secondary_in_step()
        });
        self.split_drawings = split;
        done
    }

    /// A copy of drawing `d` to put on its row for the current frame. Where that cuts `d` in two (the
    /// frame in it, Settings' split option on), the copy takes the rest from the cut: its keys stay
    /// on the frames they were on, and a symbol in it (a video or a clip put in the scene) runs on
    /// from where it was (see [`Editor::run_on`]).
    fn copy_for_frame(&mut self, d: &Drawing) -> Drawing {
        let mut copy = self.project.copy_drawing(d);
        if self.split_drawings && d.covers(self.frame) && d.length >= 2 {
            let cut = if self.frame > d.start { self.frame } else { self.frame + 1 };
            copy.shift_keys(-i64::from(cut - d.start));
            self.run_on(d, &mut copy, cut - d.start);
        }
        copy
    }

    /// The symbol layers of `copy` (a copy of drawing `d`, taking it on `moved` frames into it)
    /// made to start at the frame of their clip `d`'s showed there, so a video or a clip cut in two
    /// plays on across the cut rather than from its Time again (GitHub #91); its sound with it.
    /// Those with Time keys already do (their keys moved with the rest).
    pub(super) fn run_on(
        &self,
        d: &tooncraft_engine::project::Drawing,
        copy: &mut tooncraft_engine::project::Drawing,
        moved: u32,
    ) {
        let Some(rate) = self.clip().map(|c| c.rate()) else { return };
        for (l, c) in d.layers.iter().zip(copy.layers.iter_mut()) {
            let (Some(u), Some(own)) = (l.symbol.as_ref(), c.symbol.as_mut()) else { continue };
            if l.keyframes.channel(tooncraft_engine::symbol::TIME).is_some() {
                continue;
            }
            let Some(s) = self.project.symbol(u.clip) else { continue };
            own.time = u.time_from(moved, rate, s.clip.rate(), s.clip.length());
        }
    }

    /// Whether the chosen row, or the chosen layer of its drawing, is a group.
    fn group_chosen(&self) -> bool {
        let row = self.clip().and_then(|c| c.layers.get(self.layer));
        row.is_some_and(AnimationLayer::is_group)
            || self
                .current_drawing()
                .and_then(|d| d.layers.get(self.selected_drawing_layer()))
                .is_some_and(|l| l.is_group())
    }

    /// Puts `drawing` on row `layer` for the current frame as Add Drawing does; on the selected
    /// row, the current frame goes to it.
    fn add_on_row(&mut self, layer: usize, drawing: Drawing) -> bool {
        let (scene, frame, split, magnet) = (self.scene, self.frame, self.split_drawings, self.magnetic);
        let Some(row) = open_clip(&mut self.project, scene, self.entered.last().map(|e| e.clip))
            .and_then(|c| c.layers.get_mut(layer))
        else {
            return false;
        };
        if !row.holds_drawings() {
            return false;
        }
        let at = row.add_drawing(frame, drawing, split, magnet);
        if layer == self.layer {
            self.frame = at;
        }
        true
    }

    /// Settings › General: whether adding a drawing splits the drawing on the current frame.
    pub fn set_split_drawings(&mut self, on: bool) {
        if self.split_drawings != on {
            self.settings_changed = true;
        }
        self.split_drawings = on;
    }

    pub fn split_drawings(&self) -> bool {
        self.split_drawings
    }

    /// Settings › General › Quick Layer Delete Button: Delete Animation Layer (`rows`) or Delete
    /// Drawing Layer.
    pub fn set_quick_delete_rows(&mut self, rows: bool) {
        self.quick_delete_rows = rows;
    }

    /// Lengthens the drawing on the current frame of each selected row by a frame, every later
    /// drawing on the row moving along a frame (the gaps kept). On an empty frame the drawing before stretches
    /// to it; with none before, a new drawing fills the row from its first frame to it. One undo
    /// step. With a sound row or a row holding no drawings (a group of rows, a camera, a video or
    /// a transform row) among the selected rows, nothing: pieces of sound keep their lengths and
    /// no drawing goes on such a row.
    pub fn extend_drawing(&mut self) -> bool {
        if self.row_without_drawings_chosen() {
            return false;
        }
        self.step(Step::DrawingExtended, |e| {
            let (rows, frame) = (e.drawing_rows(), e.frame);
            let mut done = false;
            for k in rows {
                let fresh = e
                    .clip()
                    .and_then(|c| c.layers.get(k))
                    .is_some_and(|r| r.drawing_at(frame).is_none() && r.drawing_before(frame).is_none())
                    .then(|| e.project.new_drawing(1, frame));
                let Some(row) = e.clip_mut().and_then(|c| c.layers.get_mut(k)) else { continue };
                if let Some(i) = row.drawing_at(frame) {
                    row.extend_moving_later(i, 1);
                } else if let Some((i, end)) =
                    row.drawing_before(frame).and_then(|i| row.drawings.get(i).map(|d| (i, d.end())))
                {
                    row.extend(i, frame - end);
                } else if let Some(d) = fresh {
                    row.insert(d);
                } else {
                    continue;
                }
                done = true;
            }
            done
        })
    }

    /// Whether a sound row, or a row holding no drawings (a group of rows, a camera, a video or a
    /// transform row), is the selected row or one selected beside it.
    fn row_without_drawings_chosen(&self) -> bool {
        let Some(clip) = self.clip() else { return false };
        clip.layers
            .iter()
            .enumerate()
            .any(|(k, r)| (r.sound || !r.holds_drawings()) && (k == self.layer || self.secondary_rows.contains(&r.id)))
    }

    /// Deletes the drawing on the current frame of the selected row; with the magnet on, the
    /// later drawings close the gap.
    pub fn delete_drawing(&mut self) -> bool {
        self.step(Step::DrawingDeleted, |e| {
            let Some(i) = e.current_drawing_index() else { return false };
            let (layer, magnet) = (e.layer, e.magnetic);
            e.clip_mut().and_then(|c| c.layers.get_mut(layer)).and_then(|r| r.delete_drawing(i, magnet)).is_some()
                && e.clear_secondary_in_step()
        })
    }

    /// Adds an animation layer above the selected one (at the top of it when it is an open group)
    /// and selects it.
    pub fn add_layer(&mut self) -> bool {
        self.step(Step::NewRow, |e| {
            let name = {
                let Some(clip) = e.clip() else { return false };
                Project::free_name("Layer", clip.layers.iter().map(|l| l.name.as_str()))
            };
            let mut row = e.project.new_animation_layer(&name);
            let at = e.layer;
            let Some(clip) = e.clip_mut() else { return false };
            let (place, depth) = groups::place_new(&clip.layers, at);
            row.depth = depth;
            clip.layers.insert(place.min(clip.layers.len()), row);
            e.layer = place;
            e.drawing_layer = 0;
            e.clear_secondary_in_step()
        })
    }

    // ---- the current drawing's own layers (the Layers panel) ----

    pub(crate) fn current_drawing(&self) -> Option<&Drawing> {
        self.clip()?.layers.get(self.layer)?.drawings.get(self.current_drawing_index()?)
    }

    pub(crate) fn current_drawing_mut(&mut self) -> Option<&mut Drawing> {
        let i = self.current_drawing_index()?;
        let (scene, layer) = (self.scene, self.layer);
        open_clip(&mut self.project, scene, self.entered.last().map(|e| e.clip))?
            .layers
            .get_mut(layer)?
            .drawings
            .get_mut(i)
    }

    /// The drawing layer painted on, counted from the top of the current drawing's stack.
    pub fn selected_drawing_layer(&self) -> usize {
        self.current_drawing().map_or(0, |d| self.drawing_layer.min(d.layers.len().saturating_sub(1)))
    }

    /// Where the layer whose id is `layer` is in the current drawing's list, if it is that one's.
    pub(crate) fn place_of_layer(&self, layer: u64) -> Option<usize> {
        self.current_drawing()?.layers.iter().position(|l| l.id == layer)
    }

    /// The current drawing's layers as the Layers panel shows them, the top one first (none on an
    /// empty frame; none inside a folded group).
    pub fn drawing_layers(&self) -> Vec<DrawingLayerInfo> {
        let sel = self.selected_drawing_layer();
        self.current_drawing().map_or_else(Vec::new, |d| {
            tooncraft_engine::groups::shown(&d.layers)
                .into_iter()
                .filter_map(|i| d.layers.get(i).map(|l| (i, l)))
                .map(|(i, l)| DrawingLayerInfo {
                    id: l.id,
                    index: i as u32,
                    secondary: self.secondary_layers.contains(&l.id),
                    name: l.name.clone(),
                    visible: l.visible,
                    locked: l.locked,
                    fill_reference: l.fill_reference,
                    alpha_lock: l.alpha_lock,
                    clipped: l.masking.clipped,
                    guide: l.masking.guide,
                    selected: i == sel,
                    version: self.layer_thumbnail_version(d, i),
                    vector: l.is_vector(),
                    group: l.is_group(),
                    symbol: l.is_symbol(),
                    path: l.is_path(),
                    text: l.is_text(),
                    vector_group: d.is_vector_group(i),
                    collapsed: l.group.is_some_and(|g| g.collapsed),
                    depth: l.depth as u32,
                    untyped: l.is_untyped(),
                    kind_label: match () {
                        _ if l.is_untyped() => "Layer",
                        _ if l.is_group() => "Group Layer",
                        _ if l.is_vector() => "Vector Layer",
                        _ if l.is_symbol() => "Symbol Layer",
                        _ if l.is_path() => "Path Layer",
                        _ if l.is_text() => "Text Layer",
                        _ if l.is_audio() => "Audio Clip",
                        _ => "Pixel Layer",
                    }
                    .to_owned(),
                    badge: layer_badge(l, d.is_vector_group(i)),
                })
                .collect()
        })
    }

    /// The Properties panel's segments: the selected drawing layer's kind and "Animation Layer";
    /// none for a group of rows (the panel shows the group alone, its Transform card included).
    /// Whether the Properties panel shows its header alone (no tabs, no cards): the selected row is
    /// a row of drawings with none on the current frame.
    pub fn properties_blank(&self) -> bool {
        let Some(row) = self.clip().and_then(|c| c.layers.get(self.layer)) else { return false };
        row.holds_drawings() && !row.sound && !row.is_video() && row.drawing_at(self.frame).is_none()
    }

    /// Whether the Properties panel's layer tab shows no cards: the selected drawing layer is of
    /// no kind yet (its tab reads "Layer"; no Effects, Blending or Transform card until something
    /// is put on it).
    pub fn properties_untyped(&self) -> bool {
        !self.paper_selected()
            && self
                .current_drawing()
                .and_then(|d| d.layers.get(self.selected_drawing_layer()))
                .is_some_and(|l| l.is_untyped())
    }

    pub fn property_tabs(&self) -> Vec<String> {
        // a group of rows, the camera and the paper show alone
        if self.paper_selected()
            || self.clip().and_then(|c| c.layers.get(self.layer)).is_some_and(|r| !r.holds_drawings())
        {
            return Vec::new();
        }
        let kind = self
            .drawing_layers()
            .into_iter()
            .find(|l| l.selected)
            .map_or_else(|| "Pixel Layer".to_owned(), |l| l.kind_label);
        vec![kind, "Animation Layer".to_owned()]
    }

    /// Changes whenever layer `i`'s thumbnail would: a group's whenever any layer in it changes,
    /// another's with its own picture alone (moving it makes none again).
    fn layer_thumbnail_version(&self, d: &Drawing, i: usize) -> u64 {
        match d.layers.get(i) {
            Some(l) if l.is_group() => {
                let end = tooncraft_engine::groups::block_end(&d.layers, i);
                let inside = Drawing { layers: d.layers.get(i..end).unwrap_or_default().to_vec(), ..d.clone() };
                tooncraft_engine::thumbnail::version(&inside)
            }
            Some(l) => tooncraft_engine::thumbnail::picture_version(l),
            None => 0,
        }
    }

    /// Layer `index`'s thumbnail, `width` x `height` pixels: a group's shows what is in it laid
    /// together.
    pub fn drawing_layer_thumbnail(&self, index: usize, width: u32, height: u32) -> Option<Vec<u8>> {
        layer_thumbnail(self.current_drawing()?, index, width, height)
    }

    /// What layer `i` of `d`'s thumbnail is made from (the layer with what it holds, alone in its
    /// drawing: the first of them), and its version now.
    pub(crate) fn layer_thumbnail_source(&self, d: &Drawing, i: usize) -> Option<(Drawing, u64)> {
        let end = if d.layers.get(i)?.is_group() { tooncraft_engine::groups::block_end(&d.layers, i) } else { i + 1 };
        let layers = d.layers.get(i..end)?.to_vec();
        Some((Drawing { layers, ..d.clone() }, self.layer_thumbnail_version(d, i)))
    }
}

/// Layer `index` of drawing `d` as a thumbnail, `width` x `height` pixels: a group's shows what is
/// in it laid together.
pub(crate) fn layer_thumbnail(d: &Drawing, index: usize, width: u32, height: u32) -> Option<Vec<u8>> {
    let layer = d.layers.get(index)?;
    if !layer.is_group() {
        return Some(tooncraft_engine::thumbnail::render_layer(layer, width, height));
    }
    // the group whole, whether it shows or not, as if alone in its drawing
    let end = tooncraft_engine::groups::block_end(&d.layers, index);
    let mut layers = d.layers.get(index..end).unwrap_or_default().to_vec();
    if let Some(g) = layers.first_mut() {
        (g.visible, g.opacity, g.masking) = (true, 1.0, Masking::default());
    }
    let depth = layer.depth;
    for l in &mut layers {
        l.depth -= depth;
    }
    let mut inside = Drawing { layers, ..d.clone() };
    inside.settle_groups();
    Some(tooncraft_engine::thumbnail::render(&inside, width, height))
}

impl Editor {
    pub fn select_drawing_layer(&mut self, index: usize) {
        if index < self.current_drawing().map_or(0, |d| d.layers.len()) && index != self.drawing_layer {
            self.secondary_layers.clear();
            self.end_stroke();
            self.drop_lift();
            self.commit_points();
            self.let_points_go();
            self.drawing_layer = index;
            self.changed();
            self.liquify_settle();
        }
    }

    /// Changes layer `index` of the current drawing by `f` as an undo step; `f` reports a change.
    fn edit_drawing_layer(
        &mut self,
        name: Step,
        index: usize,
        f: impl FnOnce(&mut tooncraft_engine::project::DrawingLayer) -> bool,
    ) -> bool {
        self.step(name, |e| e.current_drawing_mut().and_then(|d| d.layers.get_mut(index)).is_some_and(f))
    }

    /// Adds a pixel layer above the selected one in the current drawing (at the top of it when it
    /// is an open group), and selects it. On an empty frame, a drawing is made there as Add Drawing
    /// makes one, and its own layer is the new one.
    pub fn add_drawing_layer(&mut self) -> bool {
        self.step(Step::NewLayer, Editor::new_layer_in_step)
    }

    /// The Layers panel's "+", inside an undo step.
    fn new_layer_in_step(&mut self) -> bool {
        if self.current_drawing_index().is_none() {
            return self.drawing_here_in_step(true);
        }
        let Some(d) = self.current_drawing() else { return false };
        let name = Project::free_name("Layer", d.layers.iter().map(|l| l.name.as_str()));
        let at = self.selected_drawing_layer();
        // of no kind yet: it takes the kind of what is first put on it
        let mut layer = self.project.new_untyped_layer(&name);
        let Some(d) = self.current_drawing_mut() else { return false };
        let (place, depth) = groups::place_new(&d.layers, at);
        layer.depth = depth;
        d.layers.insert(place.min(d.layers.len()), layer);
        self.drawing_layer = place;
        self.clear_secondary_in_step()
    }

    /// The Layers panel's "+" on an empty frame, inside its undo step: a drawing on the selected
    /// row made there as Add Drawing makes one, its one layer selected (`untyped`, of no kind yet,
    /// as "+" › Layer makes one). False on a row that takes no drawings or is locked.
    fn drawing_here_in_step(&mut self, untyped: bool) -> bool {
        let k = self.layer;
        if !self.clip().and_then(|c| c.layers.get(k)).is_some_and(|r| r.holds_drawings() && !r.locked) {
            return false;
        }
        let mut drawing = self.project.new_drawing(self.frame, self.drawing_length.max(1));
        if untyped && let Some(first) = drawing.layers.first() {
            let name = first.name.clone();
            drawing.layers = vec![self.project.new_untyped_layer(&name)];
        }
        if !self.add_on_row(k, drawing) {
            return false;
        }
        self.drawing_layer = 0;
        self.clear_secondary_in_step()
    }

    pub fn set_drawing_layer_visible(&mut self, index: usize, visible: bool) -> bool {
        self.edit_drawing_layer(Step::Visibility, index, |l| std::mem::replace(&mut l.visible, visible) != visible)
    }

    /// The selected drawing layer's opacity on the current frame, 0..1: its keys' there when it
    /// has some (none on an empty frame).
    pub fn drawing_layer_opacity(&self) -> Option<f32> {
        let l = self.current_drawing()?.layers.get(self.selected_drawing_layer())?;
        let local = self.local_frame().unwrap_or(0);
        match keys::value_at(l, tooncraft_engine::keyframes::OPACITY, local) {
            Some(tooncraft_engine::keyframes::KeyValue::Float(v)) => Some(v.clamp(0.0, 1.0)),
            _ => Some(l.opacity),
        }
    }

    /// Sets the selected drawing layer's opacity: one undo step while it is dragged (`done` on the
    /// last change).
    pub fn set_drawing_layer_opacity(&mut self, opacity: f32) -> bool {
        let v = if opacity.is_finite() { opacity.clamp(0.0, 1.0) } else { return false };
        let i = self.selected_drawing_layer();
        let Some(id) = self.current_drawing().and_then(|d| d.layers.get(i)).map(|l| l.id) else { return false };
        let keying = self.opacity_keying();
        self.step_merging(Step::Opacity, ("drawing layer opacity", id), |e| {
            e.current_drawing_mut()
                .and_then(|d| d.layers.get_mut(i))
                .is_some_and(|l| keying.apply(&mut l.keyframes, &mut l.opacity, v))
        })
    }

    /// The selected row's opacity on the current frame, 0..1 (a group of rows' keys' there when it
    /// has some).
    pub fn layer_opacity(&self) -> f32 {
        self.clip().and_then(|c| c.layers.get(self.layer)).map_or(1.0, |r| r.opacity_at(self.frame))
    }

    /// Sets the selected row's opacity: a row of drawings' for all its frames, a group of rows'
    /// keyed as a drawing layer's is.
    pub fn set_layer_opacity(&mut self, opacity: f32) -> bool {
        let v = if opacity.is_finite() { opacity.clamp(0.0, 1.0) } else { return false };
        let i = self.layer;
        let Some(id) = self.clip().and_then(|c| c.layers.get(i)).map(|r| r.id) else { return false };
        let keying = self.row_opacity_keying();
        self.step_merging(Step::Opacity, ("layer opacity", id), |e| {
            e.clip_mut()
                .and_then(|c| c.layers.get_mut(i))
                .is_some_and(|r| keying.apply(&mut r.keyframes, &mut r.opacity, v))
        })
    }

    pub fn set_drawing_layer_locked(&mut self, index: usize, locked: bool) -> bool {
        self.edit_drawing_layer(Step::Lock, index, |l| std::mem::replace(&mut l.locked, locked) != locked)
    }

    pub fn rename_drawing_layer(&mut self, index: usize, name: &str) -> bool {
        let name = name.trim().to_owned();
        self.edit_drawing_layer(Step::LayerRenamed, index, |l| {
            !name.is_empty() && std::mem::replace(&mut l.name, name.clone()) != name
        })
    }

    /// Clears layer `index` (see [`clear_drawn`]); a group loses what is in it.
    pub fn clear_drawing_layer(&mut self, index: usize) -> bool {
        let done = self.step(Step::LayerCleared, |e| {
            let Some(d) = e.current_drawing_mut() else { return false };
            if d.layers.get(index).is_some_and(|l| l.is_group()) {
                let end = tooncraft_engine::groups::block_end(&d.layers, index);
                return d.layers.drain(index + 1..end).count() > 0;
            }
            d.layers.get_mut(index).is_some_and(clear_drawn)
        });
        if done {
            self.drawing_layer = self.selected_drawing_layer();
        }
        done
    }

    /// Deletes layer `index` (a group with what is in it); a drawing keeps at least one layer. The
    /// selection stays where it was (on the layer under, when it was among those deleted).
    pub fn delete_drawing_layer(&mut self, index: usize) -> bool {
        let chosen = self.current_drawing().and_then(|d| d.layers.get(self.selected_drawing_layer())).map(|l| l.id);
        self.step(Step::LayerDeleted, |e| match e.current_drawing_mut() {
            Some(d) if index < d.layers.len() => {
                let end = tooncraft_engine::groups::block_end(&d.layers, index);
                if end - index >= d.layers.len() {
                    return false;
                }
                d.layers.drain(index..end);
                let last = d.layers.len().saturating_sub(1);
                e.drawing_layer = d.layers.iter().position(|l| Some(l.id) == chosen).unwrap_or(index.min(last));
                e.clear_secondary_in_step()
            }
            _ => false,
        })
    }

    /// Copies layer `index` (a group with what is in it, all with new ids) above it, beside it, and
    /// selects the copy.
    pub fn duplicate_drawing_layer(&mut self, index: usize) -> bool {
        self.step(Step::LayerDuplicated, |e| {
            let Some(d) = e.current_drawing() else { return false };
            let end = tooncraft_engine::groups::block_end(&d.layers, index);
            let Some(block) = d.layers.get(index..end).map(<[_]>::to_vec).filter(|b| !b.is_empty()) else {
                return false;
            };
            let copies = groups::copy_layers(&mut e.project, &block);
            let Some(d) = e.current_drawing_mut() else { return false };
            d.layers.splice(index..index, copies);
            e.drawing_layer = index;
            e.clear_secondary_in_step()
        })
    }

    // ---- a timeline row's menu, the drawing menu, scenes ----

    fn edit_row(&mut self, name: Step, index: usize, f: impl FnOnce(&mut AnimationLayer) -> bool) -> bool {
        self.step(name, |e| e.clip_mut().and_then(|c| c.layers.get_mut(index)).is_some_and(f))
    }

    /// Renames row `index` (the paper's row at the place after the last).
    pub fn rename_layer(&mut self, index: usize, name: &str) -> bool {
        if self.is_paper_row(index) {
            return self.rename_paper(name);
        }
        let name = name.trim().to_owned();
        self.edit_row(Step::RowRenamed, index, |r| {
            !name.is_empty() && std::mem::replace(&mut r.name, name.clone()) != name
        })
    }

    pub fn set_layer_locked(&mut self, index: usize, locked: bool) -> bool {
        self.edit_row(Step::Lock, index, |r| std::mem::replace(&mut r.locked, locked) != locked)
    }

    /// The row's own onion skin: it shows its neighbours even while another row is selected.
    pub fn set_layer_onion_skin(&mut self, index: usize, on: bool) -> bool {
        self.edit_row(Step::OnionSkin, index, |r| std::mem::replace(&mut r.onion_skin, on) != on)
    }

    /// Clears every drawing on the row (the drawings stay, empty; see [`clear_drawn`]).
    pub fn clear_layer(&mut self, index: usize) -> bool {
        self.edit_row(Step::RowCleared, index, |r| {
            if r.is_group() {
                return false;
            }
            let mut had = false;
            for l in r.drawings.iter_mut().flat_map(|d| d.layers.iter_mut()) {
                had |= clear_drawn(l);
            }
            had
        })
    }

    /// Copies the row (its drawings with new ids) above it, and selects the copy.
    pub fn duplicate_layer(&mut self, index: usize) -> bool {
        self.step(Step::RowDuplicated, |e| {
            let Some(c) = e.clip() else { return false };
            let end = tooncraft_engine::groups::block_end(&c.layers, index);
            // the camera is never copied (a scene has one)
            let Some(block) = c
                .layers
                .get(index..end)
                .map(<[_]>::to_vec)
                .filter(|b| !b.is_empty() && !b.iter().any(|r| r.is_camera()))
            else {
                return false;
            };
            let copies = groups::copy_rows(&mut e.project, &block);
            let pairs: Vec<(Id, Id)> = block.iter().zip(&copies).map(|(o, c)| (o.id, c.id)).collect();
            let Some(clip) = e.clip_mut() else { return false };
            clip.layers.splice(index..index, copies);
            link_duplicates(clip, &pairs);
            e.layer = index;
            e.clear_secondary_in_step()
        })
    }

    /// Deletes the row (a group with what is in it); a scene keeps at least one. In the transform
    /// hierarchy what followed it follows nothing now.
    pub fn delete_layer(&mut self, index: usize) -> bool {
        let done = self.step(Step::RowDeleted, |e| match e.clip_mut() {
            Some(c) if index < c.layers.len() => {
                let end = tooncraft_engine::groups::block_end(&c.layers, index);
                if end - index >= c.layers.len() {
                    return false;
                }
                let before: Vec<Id> = c.layers.iter().map(|r| r.id).collect();
                let gone: Vec<Id> = c.layers.drain(index..end).map(|r| r.id).collect();
                c.drop_from_hierarchy(&gone);
                e.follow_selected_row(&before);
                true
            }
            _ => false,
        });
        if done {
            self.clamp_place();
            self.clear_secondary();
        }
        done
    }

    /// Clears the drawing on the current frame of the selected row.
    pub fn clear_drawing(&mut self) -> bool {
        self.step(Step::DrawingCleared, |e| {
            let Some(d) = e.current_drawing_mut() else { return false };
            let mut had = false;
            for l in &mut d.layers {
                had |= clear_drawn(l);
            }
            had
        })
    }

    /// The scenes' names, and which is open.
    pub fn scenes(&self) -> (Vec<String>, usize) {
        (self.project.scenes.iter().map(|c| c.name.clone()).collect(), self.scene)
    }

    /// Adds a scene after the last and opens it: an empty clip at the open one's rate, with a new
    /// scene's own (no onion skin or loop, frames, the frame width a new scene has). The editor
    /// opens on it as on a scene picked (the timeline collapsed, the panels closed) but stays on
    /// the frame it was on.
    pub fn add_scene(&mut self) -> bool {
        let done = self.step(Step::NewScene, |e| {
            let name = Project::free_name("Scene", e.project.scenes.iter().map(|c| c.name.as_str()));
            let fps = e.fps();
            let scene = e.project.new_empty_scene(&name, fps);
            // its own as a new clip of the open one's workflow
            let own = (scene.id, SceneView::for_workflow(fps, e.keyframing));
            e.project.scenes.push(scene);
            e.stash_view();
            e.scene_views.push(own);
            // (the selection is the scene's left: undone, it comes back)
            e.set_selection(None);
            e.scene = e.project.scenes.len() - 1;
            e.entered.clear();
            e.take_view();
            e.layer = 0;
            e.drawing_layer = 0;
            true
        });
        if done {
            self.scene_opened();
        }
        done
    }

    /// Counts the scenes opened from the scenes popover.
    pub fn scene_openings(&self) -> u64 {
        self.scene_openings
    }

    /// A scene opened from the scenes popover: the editor is laid out afresh, the timeline
    /// collapsed and the panels closed.
    fn scene_opened(&mut self) {
        self.timeline_expanded = false;
        self.scene_openings += 1;
        self.changed();
    }

    /// Opens scene `index` at its first frame, the timeline collapsed and the panels closed (as
    /// the editor opens on any scene).
    pub fn select_scene(&mut self, index: usize) {
        if index < self.project.scenes.len() && (index != self.scene || !self.entered.is_empty()) {
            self.finish_in_hand();
            self.set_selection(None);
            self.player.pause();
            if !self.entered.is_empty() {
                self.entered.clear();
                self.forget_symbol_pictures();
                self.fit();
            }
            self.stash_view();
            self.scene = index;
            self.take_view();
            self.frame = 1;
            self.layer = 0;
            self.drawing_layer = 0;
            self.scene_opened();
            self.liquify_settle();
        }
    }

    /// The scenes popover's Rename (the scene's name edited in place): scene `index` named `name`
    /// (trimmed; a blank name leaves it). One undo step.
    pub fn rename_scene(&mut self, index: usize, name: &str) -> bool {
        let name = name.trim().to_owned();
        if name.is_empty() {
            return false;
        }
        self.step(Step::SceneRenamed, |e| {
            e.project.scenes.get_mut(index).is_some_and(|c| std::mem::replace(&mut c.name, name.clone()) != name)
        })
    }

    /// The scenes popover's Duplicate: a copy of scene `index` (under the same name, everything in
    /// it new) right after it, the open scene staying open. One undo step.
    pub fn duplicate_scene(&mut self, index: usize) -> bool {
        let open = self.scene;
        self.step(Step::SceneDuplicated, |e| {
            let Some(at) = e.project.duplicate_scene(index) else { return false };
            if open >= at {
                e.scene = open + 1;
            }
            true
        })
    }

    /// The scenes popover's Delete: scene `index` goes. A project keeps a scene: the last one
    /// deleted, a new empty one takes its place. The open scene deleted, the one now in its place
    /// opens (the one before when it was the last) as a scene picked does. One undo step.
    pub fn delete_scene(&mut self, index: usize) -> bool {
        if index >= self.project.scenes.len() {
            return false;
        }
        let open = self.scene;
        let fps = self.project.scenes.get(index).map_or(tooncraft_engine::project::DEFAULT_FPS, |c| c.fps);
        if open == index {
            self.end_stroke();
            self.player.pause();
        }
        let done = self.step(Step::SceneDeleted, |e| {
            e.project.scenes.remove(index);
            if e.project.scenes.is_empty() {
                let name = Project::free_name("Scene", std::iter::empty());
                let scene = e.project.new_empty_scene(&name, fps);
                e.project.scenes.push(scene);
            }
            if open > index {
                e.scene = open - 1;
            } else if open == index {
                e.set_selection(None);
                e.entered.clear();
                e.scene = index.min(e.project.scenes.len() - 1);
                e.frame = 1;
                e.layer = 0;
                e.drawing_layer = 0;
            }
            true
        });
        if done && open == index {
            self.forget_symbol_pictures();
            // the deleted scene's own stays kept (undo brings it back): the next one's taken up
            self.take_view();
            self.scene_opened();
            self.liquify_settle();
        }
        done
    }

    /// The scenes popover's drag: scene `from` moved to place `to` of the list, the open scene
    /// staying open wherever it goes. One undo step.
    pub fn move_scene(&mut self, from: usize, to: usize) -> bool {
        let n = self.project.scenes.len();
        if from >= n || to >= n || from == to {
            return false;
        }
        let open = self.project.scenes.get(self.scene).map(|c| c.id);
        self.step(Step::SceneMoved, |e| {
            let moved = e.project.scenes.remove(from);
            e.project.scenes.insert(to, moved);
            if let Some(i) = open.and_then(|id| e.project.scenes.iter().position(|c| c.id == id)) {
                e.scene = i;
            }
            true
        })
    }

    /// The onion skin switch, loop, timeline mode, frame width and dragged timeline height the
    /// editor shows now.
    fn live_view(&self) -> SceneView {
        SceneView {
            onion_enabled: self.onion_enabled,
            looping: self.looping,
            keyframe_mode: self.keyframe_mode,
            frame_width: self.frame_width,
            timeline_height: self.timeline_height,
            keyframing: self.keyframing,
            drawing_length: self.drawing_length,
            first_frame_start: self.first_frame_start,
        }
    }

    /// The clip open now, as the clip whose own the editor shows.
    fn view_of_open(&self) -> ViewOf {
        match self.open_symbol() {
            Some(id) => ViewOf::Symbol(id),
            None => self.scene_view_of(self.scene),
        }
    }

    /// Scene `index`, as the clip whose own the editor shows.
    fn scene_view_of(&self, index: usize) -> ViewOf {
        ViewOf::Scene(self.project.scenes.get(index).map_or(0, |c| c.id))
    }

    /// What clip `of` keeps of its own (one with none kept: a new scene's).
    fn kept_view(&self, of: ViewOf) -> SceneView {
        match of {
            ViewOf::Scene(id) => self.scene_views.iter().find(|(s, _)| *s == id).map(|(_, v)| *v).unwrap_or_default(),
            ViewOf::Symbol(id) => self.symbol_views.iter().find(|(s, _)| *s == id).map(|(_, v)| *v).unwrap_or_default(),
        }
    }

    /// The own the editor shows kept for the clip it belongs to, while another opens.
    fn stash_view(&mut self) {
        let view = self.live_view();
        match self.viewing {
            ViewOf::Scene(id) => match self.scene_views.iter_mut().find(|(s, _)| *s == id) {
                Some((_, v)) => *v = view,
                None => self.scene_views.push((id, view)),
            },
            ViewOf::Symbol(id) => match self.symbol_views.iter_mut().find(|(s, _)| *s == id) {
                Some((_, v)) => *v = view,
                None => self.symbol_views.push((id, view)),
            },
        }
    }

    /// The open clip's own taken up (a clip with none kept: a new scene's).
    fn take_view(&mut self) {
        // another clip open: the crop tool's rectangle was the other's
        self.crop = None;
        self.viewing = self.view_of_open();
        let view = self.kept_view(self.viewing);
        self.onion_enabled = view.onion_enabled;
        self.looping = view.looping;
        self.keyframe_mode = view.keyframe_mode;
        self.frame_width = clamp_frame_width(view.frame_width);
        self.timeline_height = view.timeline_height.filter(|h| h.is_finite());
        self.header_press = None;
        self.keyframing = view.keyframing;
        self.drawing_length = view.drawing_length.max(1);
        self.first_frame_start = view.first_frame_start;
    }

    /// When the open clip changed (a symbol entered or left): the last one's own kept and the
    /// open one's taken up, as each clip keeps its own onion skin switch, loop, timeline mode and
    /// frame width.
    pub(crate) fn sync_view(&mut self) {
        if self.view_of_open() != self.viewing {
            self.stash_view();
            self.take_view();
        }
    }

    /// The open scene's timeline frame width (interface units).
    pub fn frame_width(&self) -> f32 {
        self.frame_width
    }

    /// The open scene's timeline frame width set (kept within the timeline's least and most).
    pub fn set_frame_width(&mut self, width: f32) {
        let w = clamp_frame_width(width);
        if w != self.frame_width {
            self.frame_width = w;
            self.changed();
        }
    }

    // ---- the project file ----

    /// Opens `project` in place of the one open, where `state` says the editor was in it: a fresh
    /// undo history, playback stopped, the canvas fitted unflipped.
    pub fn open(&mut self, project: Project, state: &EditState) {
        self.stroke = None;
        // a Liquify session belongs to the project it was on
        self.liquify_drop();
        self.pp = pipette::Pipette::default();
        self.retime = None;
        self.merging = None;
        self.merge_pasted = None;
        // a plugin's message still under way began in the project left: what it kept of that one
        // is no step of this one's (undone, it would put the project left in this one's place)
        self.plugin_step = None;
        self.player.pause();
        self.history = History::new(UNDO_STEPS);
        // what was copied takes along what it needs of the project it leaves
        self.stash_clipboard();
        self.project = project;
        // (thumbnails an import gave belong to the project it came into)
        self.thumbnails_given = tooncraft_engine::projfile::Thumbnails::default();
        // a project with no scene (a part of one the Library exported) opens on a new empty one
        if self.project.scenes.is_empty() {
            let fps = self.project.symbols.first().map_or(tooncraft_engine::project::DEFAULT_FPS, |s| s.clip.fps);
            let scene = self.project.new_empty_scene("Scene 1", fps);
            self.project.scenes.push(scene);
        }
        self.migrate_asking = None;
        self.origins.clear();
        self.entered.clear();
        self.forget_symbol_pictures();
        // pictures made for the project left aren't taken in
        self.kept.project = frame_work::fresh();
        self.clear_effects();
        // a project opens with nothing selected (what was copied stays, for Paste)
        self.sel.lift = None;
        self.sel.open = None;
        self.sel.preview = None;
        self.sel.asking = None;
        self.set_selection(None);
        self.scene = state.scene;
        self.layer = state.layer;
        self.drawing_layer = state.drawing_layer;
        self.clamp_place();
        self.frame = state.frame.clamp(1, self.reach());
        self.secondary_rows = state.secondary_rows.clone();
        self.secondary_layers = state.secondary_layers.clone();
        self.secondary_drawings = state.secondary_drawings.clone();
        self.tidy_secondary();
        self.onion = state.onion;
        self.onion_enabled = state.onion_enabled;
        self.looping = state.looping;
        self.magnetic = state.magnetic;
        self.keyframe_mode = state.keyframe_mode;
        // each scene's own as the file kept them (the open one's as above), and each symbol clip's
        self.scene_views = self.project.scenes.iter().enumerate().map(|(i, c)| (c.id, state.scene_view(i))).collect();
        self.symbol_views =
            state.symbol_views.iter().filter(|(id, _)| self.project.symbol(*id).is_some()).copied().collect();
        self.viewing = self.scene_view_of(self.scene);
        self.frame_width = clamp_frame_width(state.scene_view(self.scene).frame_width);
        self.timeline_height = state.scene_view(self.scene).timeline_height;
        let own = state.scene_view(self.scene);
        self.keyframing = own.keyframing;
        self.drawing_length = own.drawing_length.max(1);
        self.first_frame_start = own.first_frame_start;
        self.header_press = None;
        // a project opens with its timeline collapsed, however the project before left it (it isn't
        // kept with the project: opened again, it is collapsed)
        self.timeline_expanded = false;
        self.effects_enabled = state.effects_enabled;
        self.export = state.export;
        // keyframe mode's hidden rows and open groups as the file keeps them; the effect, rows and
        // keys selected as it keeps them
        self.take_kept_tracks(&state.hidden_tracks, &state.open_tracks);
        self.effect_pick = state.selected_effect.filter(|id| self.has_effect(*id));
        self.gave_way = None;
        self.key_pick = keys::KeyPick::default();
        self.take_kept_key_picks(&state.key_rows, &state.key_picks);
        // the selected path layer's selected points as the file keeps them
        self.take_kept_points(&state.selected_points);
        // the animation clip the editor was in when the project was left opens again, alone (its
        // breadcrumb leads to the first scene), at its own frame, row and layer
        if let Some(clip) = state.clip.filter(|id| self.project.symbol(*id).is_some()) {
            self.entered.push(symbols::Entered {
                clip,
                parent_frame: 1,
                parent_view: self.view,
                parent_fitted: true,
                parent_layer: 0,
                parent_drawing_layer: 0,
                through: None,
                alone: true,
            });
            self.sync_view();
            self.layer = state.layer;
            self.drawing_layer = state.drawing_layer;
            self.clamp_place();
            self.frame = state.frame.clamp(1, self.reach());
            self.secondary_rows = state.secondary_rows.clone();
            self.secondary_layers = state.secondary_layers.clone();
            self.secondary_drawings = state.secondary_drawings.clone();
            self.tidy_secondary();
            self.take_kept_points(&state.selected_points);
            self.open_clip_changed();
        }
        // the flips are settings, not the project's: the next project shows flipped as this one
        // did (a drawing made upright on a flipped canvas comes back upright)
        self.ge = guides::GuideEdit::default();
        self.fit();
        self.changed();
    }

    /// Where the editor is in its project, as the project file keeps it.
    pub fn edit_state(&self) -> EditState {
        // the clip open is the one kept: an animation clip's own place, else the scene's (where
        // the editor is in it, a symbol entered from it or not)
        let clip = self.open_symbol();
        let (frame, layer, drawing_layer) = match clip {
            Some(_) => (self.frame, self.layer, self.selected_drawing_layer()),
            None => self.scene_place(),
        };
        // each clip's own: what the editor shows for the clip open, what was kept for the others
        let own = |of: ViewOf| if of == self.viewing { self.live_view() } else { self.kept_view(of) };
        let scene = own(self.scene_view_of(self.scene));
        let mut symbol_views = self.symbol_views.clone();
        if let ViewOf::Symbol(id) = self.viewing {
            match symbol_views.iter_mut().find(|(s, _)| *s == id) {
                Some((_, v)) => *v = self.live_view(),
                None => symbol_views.push((id, self.live_view())),
            }
        }
        let (hidden_tracks, open_tracks) = self.kept_tracks();
        // what is selected in the scene (not in a symbol opened in it)
        let in_scene = self.open_symbol().is_none();
        let (key_rows, key_picks) = if in_scene { self.kept_key_picks() } else { Default::default() };
        EditState {
            scene: self.scene,
            clip,
            frame,
            layer,
            drawing_layer,
            onion: self.onion,
            onion_enabled: scene.onion_enabled,
            looping: scene.looping,
            magnetic: self.magnetic,
            keyframe_mode: scene.keyframe_mode,
            effects_enabled: self.effects_enabled,
            export: self.export,
            secondary_rows: self.secondary_rows.clone(),
            secondary_layers: self.secondary_layers.clone(),
            secondary_drawings: self.secondary_drawings.clone(),
            // the session's own (the backup reminder's), set as it saves
            minutes_open: 0,
            scene_views: (0..self.project.scenes.len()).map(|i| own(self.scene_view_of(i))).collect(),
            symbol_views,
            hidden_tracks,
            open_tracks,
            selected_points: self.kept_points(),
            selected_effect: self.effect_pick.filter(|_| in_scene),
            key_rows,
            key_picks,
        }
    }

    pub fn set_layer_visible(&mut self, index: usize, visible: bool) -> bool {
        self.step(Step::Visibility, |e| match e.clip_mut().and_then(|c| c.layers.get_mut(index)) {
            Some(row) if row.visible != visible => {
                row.visible = visible;
                true
            }
            _ => false,
        })
    }

    pub fn set_background_visible(&mut self, visible: bool) -> bool {
        self.step(Step::Visibility, |e| match e.clip_mut() {
            Some(c) if c.background_visible != visible => {
                c.background_visible = visible;
                true
            }
            _ => false,
        })
    }

    /// Sets the open clip's frame rate (1 to 60, whole: a rate read that wasn't whole is let go
    /// of): one undo step, changes in a row (the FPS slider dragged) merging into it.
    pub fn set_fps(&mut self, fps: u32) -> bool {
        let fps = fps.clamp(MIN_FPS, MAX_FPS);
        let Some(id) = self.clip().map(|c| c.id) else { return false };
        self.step_merging(Step::FrameRate, ("frame rate", id), |e| match e.clip_mut() {
            Some(c) if c.fps != fps => {
                c.fps = fps;
                c.exact_fps = None;
                true
            }
            _ => false,
        })
    }

    pub fn set_onion_skin(&mut self, on: bool) {
        if self.onion_enabled != on {
            self.onion_enabled = on;
            self.changed();
        }
    }

    pub fn set_onion_settings(&mut self, o: OnionSkin) {
        if self.onion != o {
            self.onion = o;
            self.changed();
        }
    }

    pub fn set_looping(&mut self, on: bool) {
        self.looping.enabled = on;
        self.changed();
    }

    /// The loop popover's Start (`start`) or End field as it shows: the frame set; unset, 0 for the
    /// start and the clip's length for the end.
    pub fn loop_field(&self, start: bool) -> u32 {
        let lp = self.looping;
        if start { lp.start.unwrap_or(0) } else { lp.end.unwrap_or_else(|| self.length()) }
    }

    /// A whole number typed into the loop popover's Start (`start`) or End field sets it (a frame
    /// from 1); anything else leaves it as it was. Whether it was taken.
    pub fn type_loop_field(&mut self, start: bool, text: &str) -> bool {
        let Ok(n) = text.trim().parse::<i64>() else { return false };
        let n = n.clamp(1, i64::from(u32::MAX)) as u32;
        let mut lp = self.looping;
        if start {
            lp.start = Some(n);
        } else {
            lp.end = Some(n);
        }
        self.set_loop(lp);
        true
    }

    pub fn set_loop(&mut self, lp: Loop) {
        self.looping = lp;
        self.changed();
    }

    pub fn set_magnetic(&mut self, on: bool) {
        self.magnetic = on;
        self.changed();
    }

    pub fn set_keyframe_mode(&mut self, on: bool) {
        // the transform tool goes from a pixel layer's pixels to its transform: what it lifted
        // with no selection lands first
        if on != self.keyframe_mode && self.sel.area.is_none() && self.sel.lift.is_some() {
            self.drop_lift();
        }
        self.keyframe_mode = on;
        self.changed();
    }

    /// Settings › Tools › Automatic Pixel Edit Mode Switching (see [`Editor::pixel_edit_target`]):
    /// turned off, pixels it lifted with no selection land.
    pub fn set_pixel_edit_switching(&mut self, on: bool) {
        if on != self.pixel_edit_switching {
            if self.sel.area.is_none() && self.sel.lift.is_some() {
                self.drop_lift();
            }
            self.pixel_edit_switching = on;
            self.changed();
        }
    }

    /// Settings › General › Umbrella Row Visibility (Always Visible: `always`) and Only Show
    /// Properties with Keyframes (`only_keyed`), for keyframe mode's property rows.
    pub fn set_key_row_settings(&mut self, always: bool, only_keyed: bool) {
        if (always, only_keyed) != (self.umbrella_always, self.only_keyed_rows) {
            self.umbrella_always = always;
            self.only_keyed_rows = only_keyed;
            self.changed();
        }
    }

    pub fn set_timeline_expanded(&mut self, on: bool) {
        self.timeline_expanded = on;
        self.changed();
    }

    pub fn timeline_expanded(&self) -> bool {
        self.timeline_expanded
    }

    // ---- playback ----

    pub fn playing(&self) -> bool {
        self.player.is_playing()
    }

    /// The open clip's frames a second (24 with none).
    pub(crate) fn fps(&self) -> u32 {
        self.clip().map_or(24, |c| c.fps)
    }

    /// The open clip's frames a second as its time runs (see [`Clip::rate`]).
    fn rate(&self) -> f64 {
        self.clip().map_or(24.0, Clip::rate)
    }

    fn length(&self) -> u32 {
        self.clip().map_or(1, Clip::length)
    }

    /// Plays from the current frame, or pauses, at time `now` (seconds).
    pub fn play_pause(&mut self, now: f64) {
        if self.lift_pending() {
            self.finish_in_hand();
        } else {
            self.end_stroke();
        }
        let at = self.frame;
        crate::applog::trail(
            "playback",
            &format!("{} at frame {at}", if self.player.is_playing() { "paused" } else { "played" }),
        );
        if self.player.is_playing() {
            self.player.pause();
            self.clear_secondary();
            if self.reset_on_pause {
                self.frame = self.play_from.clamp(1, self.reach());
            }
        } else {
            self.play_from = self.frame;
            let (rate, len, lp) = (self.rate(), self.length(), self.looping);
            self.frame = self.player.play(now, self.frame, rate, len, &lp);
            self.play_key = Some(self.play_key_now());
        }
        self.changed();
    }

    /// Steps playback to time `now` (and a Liquify stroke under way, and the view's glide); true
    /// when the frame or the view changed.
    pub fn tick(&mut self, now: f64) -> bool {
        self.tick_heard(now, None)
    }

    /// [`Editor::tick`], with how much of playback's sound has been heard (by the deck): while
    /// sound plays, the frame shown is the one that sound belongs to.
    pub(crate) fn tick_heard(&mut self, now: f64, heard: Option<crate::sound::Heard>) -> bool {
        let liquified = self.liquify_tick(now) | self.glide_tick(now);
        if !self.player.is_playing() {
            return liquified;
        }
        let (rate, len, lp) = (self.rate(), self.length(), self.looping);
        let was_playing = self.player.is_playing();
        let heard = heard.filter(|h| h.run == self.player.run()).map(|h| h.seconds);
        let f = self.player.tick_heard(now, self.frame, rate, len, &lp, heard);
        let changed = f != self.frame || was_playing != self.player.is_playing();
        if !self.player.is_playing() {
            self.clear_secondary();
        }
        self.frame = f;
        if changed {
            self.stepped();
        }
        changed
    }

    pub fn fast_reverse(&mut self) {
        self.jump_to(self.looping.reverse_target(self.frame));
    }

    pub fn fast_forward(&mut self) {
        self.jump_to(self.looping.forward_target(self.frame, self.length()));
    }

    /// Playback stops and the frame goes to `frame`, as by any other way there: a drag still held
    /// ends first, on the frame it was made on.
    fn jump_to(&mut self, frame: u32) {
        self.player.pause();
        self.go_to_frame(frame);
        self.changed();
    }

    // ---- what the interfaces show ----

    pub fn timeline(&self) -> TimelineInfo {
        let clip = self.clip();
        let selected_drawing = self.current_drawing_index();
        let selected_group = self.selected_group_cell();
        // keyframe mode's lines under each row whose properties show
        let key_lines = if self.keyframe_mode { self.key_block_lines() } else { Vec::new() };
        let lines_under = |i: usize| key_lines.iter().find(|(r, _)| *r == i).map_or(0, |(_, n)| *n);
        let rows = clip.map_or_else(Vec::new, |c| {
            tooncraft_engine::groups::shown(&c.layers)
                .into_iter()
                .filter_map(|i| c.layers.get(i).map(|row| (i, row)))
                .map(|(i, row)| RowInfo {
                    index: i as u32,
                    id: row.id,
                    secondary: self.secondary_rows.contains(&row.id),
                    depth: row.depth as u32,
                    group: row.is_group(),
                    collapsed: row.group.is_some_and(|g| g.collapsed),
                    span_start: row.group.and_then(|g| g.start).unwrap_or(1),
                    span_end: row.group.and_then(|g| g.end).unwrap_or(0),
                    group_selected: selected_group == Some(row.id),
                    group_version: if row.is_group() { tooncraft_engine::thumbnail::group_version(c, i) } else { 0 },
                    group_loop: cell_strip::group_loop(c, i),
                    camera: row.is_camera(),
                    transform_layer: row.is_transform_layer(),
                    video: row.is_video(),
                    sound: row.sound,
                    muted: row.muted,
                    name: row.name.clone(),
                    visible: row.visible,
                    locked: row.locked,
                    onion_skin: row.onion_skin,
                    fill_reference: row.fill_reference,
                    alpha_lock: row.alpha_lock,
                    clipped: row.masking.clipped,
                    guide: row.masking.guide,
                    selected: i == self.layer,
                    cells: row
                        .drawings
                        .iter()
                        .filter(|_| !row.is_video())
                        .enumerate()
                        .map(|(j, d)| CellInfo {
                            id: d.id,
                            version: tooncraft_engine::thumbnail::version(d),
                            start: d.start,
                            length: d.length,
                            clear: d.is_clear(),
                            held_from: tooncraft_engine::thumbnail::held_from(d),
                            selected: i == self.layer && Some(j) == selected_drawing,
                            secondary: self.secondary_drawings.contains(&d.id),
                        })
                        .collect(),
                    key_lines: lines_under(i),
                })
                .collect()
        });
        TimelineInfo {
            frame: self.frame,
            length: self.length(),
            reach: self.reach(),
            fps: self.fps(),
            scene_name: clip.map_or_else(String::new, |c| c.name.clone()),
            playing: self.playing(),
            onion_skin: self.onion_enabled,
            onion_pegs: self.onion_enabled && self.onion.pegs_active(),
            looping: self.looping.enabled,
            loop_first: self.looping.start.unwrap_or(1),
            loop_last: self.looping.end.unwrap_or_else(|| self.length()),
            magnetic: self.magnetic,
            keyframe_mode: self.keyframe_mode,
            frame_width: self.frame_width,
            dragged_height: self.timeline_height,
            has_effects: clip.is_some_and(|c| {
                !c.paper.effects.is_empty()
                    || c.layers.iter().any(|r| {
                        !r.effects.is_empty()
                            || r.drawings.iter().flat_map(|d| &d.layers).any(|l| !l.effects.is_empty())
                    })
            }),
            effects_enabled: self.effects_enabled,
            effects_lit: self.effects_lit(),
            expanded: self.timeline_expanded,
            scene_openings: self.scene_openings,
            rows,
            markers: self.markers(),
            background_visible: clip.is_some_and(|c| c.background_visible),
            paper_colour: clip.map_or(0xFFFFFF, |c| c.background.rgb_hex()),
            paper_selected: self.paper_selected(),
            paper_index: clip.map_or(0, |c| c.layers.len() as u32),
            paper_name: clip.map_or_else(String::new, |c| c.paper.name.clone()),
            paper_locked: clip.is_some_and(|c| c.paper.locked),
            paper_key_lines: clip.map_or(0, |c| lines_under(c.layers.len())),
            has_drawing: selected_drawing.is_some(),
        }
    }

    /// The frame to draw: the paper, then each visible row from the bottom up, with the onion
    /// skin's neighbours behind or in front of the selected row's drawing (and any row that has
    /// its own onion skin on), never while playing. Layers and rows with effects show what their
    /// effects make of them (while effects are shown).
    pub fn render_frame(&mut self) -> Frame<'_> {
        // a shape following the pen is drawn once a frame
        self.shape_flush();
        self.update_lift_preview();
        self.liquify_update_preview();
        self.show_symbols();
        let cap = tooncraft_engine::effects::render::cap(self.effect_quality);
        self.hold_bends();
        match open_clip_of(&self.project, self.scene, self.entered.last().map(|e| e.clip)) {
            Some(clip) if self.effects_shown() => self.effects.update(clip, self.frame, cap, &self.project.file),
            // hidden: their pictures put aside for when they show again
            Some(_) => self.effects.set_aside(),
            None => self.clear_effects(),
        }
        let this = &*self;
        this.frame_layers()
    }

    /// What each effect run since the last ask took, with what it ran on (for the log's slow
    /// frames).
    pub(crate) fn take_effect_times(&mut self) -> Vec<tooncraft_engine::effects::EffectTime> {
        self.effects.take_times()
    }

    /// Drawing layer `id` as the canvas shows it at `frame`, under its effects and the rigs round it
    /// (its own pixels when nothing changes it).
    #[cfg(test)]
    pub(crate) fn layer_shown(&mut self, id: Id, frame: u32) -> Option<&Raster> {
        // (going to a frame, the same one too, ends a press)
        if self.frame != frame {
            self.go_to_frame(frame);
        }
        assert!(self.effects_shown(), "frame {frame}");
        self.render_frame();
        let own = || self.project.drawing_layers().find(|l| l.id == id).map(|l| &l.pixels);
        self.effects.get(id).or_else(own)
    }

    /// The memory the effects' pictures kept for frames out of sight hold, and their budget.
    #[cfg(test)]
    pub(crate) fn effects_kept(&self) -> (u64, u64) {
        (self.effects.kept_bytes(), self.effects_budget)
    }

    /// Keeps the effects' pictures of frames out of sight within `bytes` (a smaller device's, or
    /// one with little memory free).
    pub(crate) fn set_effects_budget(&mut self, bytes: u64) {
        if self.effects_budget != bytes {
            self.effects_budget = bytes;
            self.effects.set_budget(bytes);
        }
    }

    /// Keeps the undo history's pictures in memory within `bytes` from now on (what is past it
    /// moved to files, as [`Editor::record_step`] does).
    pub(crate) fn set_undo_budget(&mut self, bytes: u64) {
        if self.undo_budget != bytes {
            self.undo_budget = bytes;
            self.bound_history();
        }
    }

    /// Lets go of the pictures kept only to draw quicker (the effects' and the symbols'): for when
    /// the system is short of memory. They are made again when next drawn.
    pub(crate) fn trim_caches(&mut self) {
        self.clear_effects();
        self.forget_symbol_pictures();
        // (the picture behind an open symbol too, not shown on while it is made again)
        self.context_picture = None;
    }

    fn frame_layers(&self) -> Frame<'_> {
        self.frame_layers_at(self.frame)
    }

    /// How many layers' pictures are drawn whole until the next press (see `brought_back`).
    #[cfg(test)]
    pub(crate) fn brought_back_count(&self) -> usize {
        self.brought_back.len()
    }

    /// The pictures brought back (see `brought_back`) that the frame shown now draws still packed:
    /// for the frame's work to unpack away from the session (see `frame_work`).
    fn brought_back_packed(&self) -> Vec<std::sync::Arc<tooncraft_engine::raster::Packed>> {
        if self.brought_back.is_empty() {
            return Vec::new();
        }
        let Some(clip) = self.clip() else { return Vec::new() };
        clip.layers
            .iter()
            .filter_map(|row| row.drawing_at(self.frame).and_then(|j| row.drawings.get(j)))
            .flat_map(|d| &d.layers)
            .filter(|l| self.brought_back.contains(&l.id))
            // (as the frame reads them: not a symbol's or a layer under effects the GPU runs,
            // whose pictures it never reads, nor one Liquify shows through its map)
            .filter(|l| {
                l.symbol.is_none() && self.effects.nested(l.id).is_none() && self.liquify_preview(l.id).is_none()
            })
            .filter_map(|l| l.pixels.packed_part().filter(|p| !p.is_unpacked()))
            .collect()
    }

    /// The frame `frame` of the open clip as it shows (see [`Editor::render_frame`]), with the
    /// pictures kept as they are.
    fn frame_layers_at(&self, frame: u32) -> Frame<'_> {
        let Some(clip) = self.clip() else {
            return Frame {
                canvas: self.canvas_size(),
                paper: None,
                paper_infinite: false,
                layers: Vec::new(),
                selection: None,
                revision: self.shown_revision,
            };
        };
        let length = clip.length();
        let (fps, fx) = (clip.fps, self.effects_shown());
        let lifted = self.sel.lift.as_ref().filter(|lift| lift.moved());
        // the clips a symbol open was entered from, faintly behind it
        let mut layers: Vec<FrameItem<'_>> = self
            .symbol_context_picture()
            .map(|(pixels, opacity)| {
                Layered::One(FrameLayer {
                    nested: None,
                    id: symbols::CONTEXT_ID,
                    pixels,
                    opacity,
                    tint: None,
                    transform: UNMOVED,
                    nearest: false,
                    blend: BlendMode::Normal,
                })
            })
            .into_iter()
            .collect();
        // a group (of layers or of rows) with effects: their picture, on the canvas as it is
        let effected = |id, opacity, blend| {
            let pixels = self.effects.get(id)?;
            // (under effects the GPU runs, its frame carrying them: their picture is never read)
            Some(vec![Layered::One(FrameLayer {
                nested: self.effects.nested(id),
                id,
                pixels,
                opacity,
                tint: None,
                transform: UNMOVED,
                nearest: false,
                blend,
            })])
        };
        // (guides show on the canvas while working, never in what the work renders)
        let rows = clip_part_with_guides(
            clip,
            frame,
            0..clip.layers.len(),
            |row, time| {
                let i = clip.layers.iter().position(|r| r.id == row.id).unwrap_or(usize::MAX);
                let ghosts = if self.onion_enabled && !self.playing() && (i == self.layer || row.onion_skin) {
                    self.onion.ghosts(row, time.frame, length)
                } else {
                    Vec::new()
                };
                let order = self.onion.order;
                let mut items = Vec::new();
                if order == OnionOrder::Behind {
                    ghost_layers(row, &ghosts, (time.frame, fps), &self.onion, &mut items);
                }
                if let Some(shown) = self.effects.get(row.id) {
                    items.push(Layered::One(FrameLayer {
                        nested: self.effects.nested(row.id),
                        id: row.id,
                        pixels: shown,
                        opacity: row.opacity,
                        tint: None,
                        transform: UNMOVED,
                        nearest: false,
                        blend: row.blend.mode(),
                    }));
                } else if let Some(d) = row.drawing_at(time.frame).and_then(|j| row.drawings.get(j)) {
                    let local = i64::from(time.frame) - i64::from(d.start);
                    let shown = 0..d.layers.len();
                    let content = drawing_part_with_guides(
                        d,
                        local,
                        shown,
                        |l| {
                            let m = self.effects.world(row, l, time, local, fps, fx);
                            let (opacity, blend) = (l.opacity_at(local), l.blend.mode());
                            let transform = [m.a, m.b, m.c, m.d, m.e, m.f];
                            let layer = |id, pixels, transform, nearest| {
                                Layered::One(FrameLayer {
                                    nested: None,
                                    id,
                                    pixels,
                                    opacity,
                                    tint: None,
                                    transform,
                                    nearest,
                                    blend,
                                })
                            };
                            let Some(lift) = lifted.filter(|lift| lift.layer == l.id) else {
                                let effected = self.effects.get(l.id);
                                // a symbol laid out for the GPU shows its frame composited there (its
                                // picture, drawn when read, is never read for it); under effects the
                                // GPU runs, the frame carrying them (their picture is never read either)
                                let nested = self
                                    .effects
                                    .nested(l.id)
                                    .or_else(|| {
                                        l.symbol.as_ref().and_then(|u| u.nested.as_ref()).filter(|_| effected.is_none())
                                    })
                                    .filter(|_| self.liquify_preview(l.id).is_none());
                                // a layer Liquify works on shows through its map
                                // (a picture still packed: a clear one in its place until it is unpacked;
                                // playing, or brought back by a press called off, an undo or a redo,
                                // unpacked now: every frame shows whole)
                                // (under effects the processor ran, their picture shows: its own isn't read,
                                // a symbol's whole frame drawn for nothing with the session held)
                                let pixels = self.liquify_preview(l.id).unwrap_or_else(|| {
                                    if nested.is_some() || effected.is_some() {
                                        &l.pixels
                                    } else if self.playing() || self.brought_back.contains(&l.id) {
                                        tooncraft_engine::unpack::ready_now(&l.pixels)
                                    } else {
                                        tooncraft_engine::unpack::ready_or_placeholder(&l.pixels)
                                    }
                                });
                                let shown = effected.unwrap_or(pixels);
                                let layer = |id, pixels, transform, nearest| match layer(id, pixels, transform, nearest)
                                {
                                    Layered::One(f) => Layered::One(FrameLayer { nested, ..f }),
                                    other => other,
                                };
                                // a symbol whose clip's paper fills everything: that paper under it
                                // (its own effects' picture holds it already)
                                let fills = l.symbol.as_ref().and_then(|u| u.fills.as_ref());
                                if let Some(paper) = fills.filter(|_| effected.is_none()) {
                                    let m = tooncraft_engine::symbol::FILL_EVERYWHERE;
                                    let plain = |id, pixels, transform, nearest| {
                                        Layered::One(FrameLayer {
                                            nested: None,
                                            id,
                                            pixels,
                                            opacity: 1.0,
                                            tint: None,
                                            transform,
                                            nearest,
                                            blend: BlendMode::Normal,
                                        })
                                    };
                                    let under = plain(l.id | FILL_BIT, paper, [m.a, m.b, m.c, m.d, m.e, m.f], true);
                                    let over = match plain(l.id, shown, transform, false) {
                                        Layered::One(f) => Layered::One(FrameLayer { nested, ..f }),
                                        other => other,
                                    };
                                    return tooncraft_engine::layered::grouped(l.blend, opacity, vec![under, over]);
                                }
                                return vec![layer(l.id, shown, transform, false)];
                            };
                            // what the layer keeps, and the lifted pixels where they go (bent: as drawn where
                            // they show on the layer)
                            let rest = layer(selection::REST_ID, &lift.rest, transform, false);
                            let nearest = self.sel.filter.nearest();
                            let moving = match self.sel.preview.as_ref().filter(|_| !lift.distortion.is_flat()) {
                                Some((_, bent)) => layer(selection::LIFTED_ID, bent, transform, nearest),
                                None => {
                                    let moved = lift.matrix().then(m);
                                    let to = [moved.a, moved.b, moved.c, moved.d, moved.e, moved.f];
                                    layer(selection::LIFTED_ID, &lift.pixels, to, nearest)
                                }
                            };
                            vec![rest, moving]
                        },
                        |g, op| effected(g.id, op, g.blend.mode()),
                    );
                    items.extend(row_items(row, content));
                }
                if order == OnionOrder::InFront {
                    ghost_layers(row, &ghosts, (time.frame, fps), &self.onion, &mut items);
                }
                items
            },
            |g, op| effected(g.id, op, g.blend.mode()),
        );
        layers.extend(rows);
        let paper = self.paper_shown(clip).then(|| clip.paper_colour_at(frame)).map(|c| [c.r, c.g, c.b]);
        let selection = self.selection_shown().map(|(mask, strength)| FrameSelection {
            id: selection::MASK_ID,
            pixels: mask,
            transform: UNMOVED,
            strength,
            time: 0.0,
        });
        Frame {
            canvas: self.canvas_size(),
            paper,
            paper_infinite: clip.background_infinite,
            layers,
            selection,
            revision: self.shown_revision,
        }
    }
}

/// Whether layer `index` of `layers` can be merged onto the one under it, side by side in one
/// group: layers or groups alike (a group merged whole, as it shows).
pub(crate) fn merges_down(layers: &[tooncraft_engine::project::DrawingLayer], index: usize) -> bool {
    let lower_at = tooncraft_engine::groups::block_end(layers, index);
    matches!((layers.get(index), layers.get(lower_at)), (Some(upper), Some(lower)) if upper.depth == lower.depth)
}

/// A fill's sources: the pictures (placed under the layer filled) with their opacities, the colour
/// under them, and whether it is the layer filled alone.
type FillSource<'a> = (Vec<(Cow<'a, Raster>, f32)>, [u8; 4], bool);

/// How a fill's sources are brought under the layer filled: at the frame, through each one's
/// transform and the filled layer's undone.
struct Under {
    frame: u32,
    fps: u32,
    fx: bool,
    back: Affine,
    size: (u32, u32),
}

impl Under {
    fn under<'a>(
        &self,
        row: &AnimationLayer,
        d: &Drawing,
        l: &'a tooncraft_engine::project::DrawingLayer,
    ) -> Cow<'a, Raster> {
        let local = i64::from(self.frame) - i64::from(d.start);
        let m = row.world_of(l, self.frame, local, self.fps, self.fx).then(self.back);
        if tooncraft_engine::transform::is_identity(m) {
            Cow::Borrowed(&l.pixels)
        } else {
            Cow::Owned(place(&l.pixels, m, self.size.0, self.size.1, false))
        }
    }
}

/// The layers of the onion skin's neighbours on `row`, in drawing order, each where its transform
/// puts it on its drawing's frame nearest to scene frame `frame` (its last before it, its first
/// after it).
fn ghost_layers<'a>(
    row: &'a AnimationLayer,
    ghosts: &[Ghost],
    (frame, fps): (u32, u32),
    onion: &OnionSkin,
    out: &mut Vec<FrameItem<'a>>,
) {
    for g in ghosts {
        // out of its pegs: moved on the canvas by its distance's transform
        let peg = onion.peg(g.distance);
        let Some(d) = row.drawings.get(g.drawing) else { continue };
        let local = (i64::from(frame) - i64::from(d.start)).clamp(0, i64::from(d.length.max(1)) - 1);
        let shown = u32::try_from(i64::from(d.start) + local).unwrap_or(d.start);
        let items = drawing_items(d, local, |l| {
            let m = row.world_of(l, shown, local, fps, false);
            let m = peg.map_or(m, |p| m.then(p));
            vec![Layered::One(FrameLayer {
                nested: l.symbol.as_ref().and_then(|u| u.nested.as_ref()),
                id: l.id,
                pixels: &l.pixels,
                opacity: l.opacity_at(local),
                tint: None,
                transform: [m.a, m.b, m.c, m.d, m.e, m.f],
                nearest: false,
                blend: l.blend.mode(),
            })]
        });
        out.push(Layered::Group {
            items,
            opacity: g.opacity * row.opacity,
            blend: BlendMode::Normal,
            tint: g.tint.map(|t| [t.r, t.g, t.b]),
        });
    }
}

#[cfg(test)]
mod brush_size_tests;
#[cfg(test)]
mod dont_loop_tests;
#[cfg(test)]
mod in_hand_tests;

#[cfg(test)]
mod stock_brush_timing_tests;
#[cfg(test)]
mod wrong_place_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn editor() -> Editor {
        let mut e = Editor::new(Project::new("t", 200, 100, 24));
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        e
    }

    fn spans(e: &Editor) -> Vec<(u32, u32)> {
        e.timeline().rows[e.selected_layer()].cells.iter().map(|c| (c.start, c.length)).collect()
    }

    /// A stroke across the canvas's middle, in screen units.
    fn scribble(e: &mut Editor) {
        let v = e.view().to_screen();
        let a = v.apply(Vec2::new(50.0, 50.0));
        let b = v.apply(Vec2::new(150.0, 50.0));
        assert!(e.stroke_begin(a, 1.0));
        e.stroke_to(b, 1.0);
        e.stroke_end();
    }

    fn painted(e: &Editor) -> bool {
        let clip = e.clip().unwrap();
        let row = &clip.layers[e.selected_layer()];
        row.drawing_at(e.frame()).is_some_and(|i| !row.drawings[i].is_clear())
    }

    /// The current drawing's layer painted all over in `shade`, as one undo step.
    fn fill_all(e: &mut Editor, shade: u8) {
        assert!(e.step(Step::Fill, |e| {
            let Some(d) = e.current_drawing_mut() else { return false };
            let px = &mut d.layers[0].pixels;
            let (cols, rows) = px.grid();
            for ty in 0..rows {
                for tx in 0..cols {
                    px.tile_mut(tx, ty).unwrap().px.fill(shade);
                }
            }
            true
        }));
    }

    #[test]
    fn the_undo_history_keeps_its_pictures_within_its_budget_letting_the_oldest_steps_go() {
        let tile = tooncraft_engine::raster::TILE_BYTES as u64;
        // a 1024² layer: 256 tiles, 4 MB a whole-layer step
        let mut e = Editor::new(Project::new("u", 1024, 1024, 24));
        let step = 256 * tile;
        e.undo_budget = 10 * step;
        let started = std::time::Instant::now();
        for shade in 1..=30 {
            fill_all(&mut e, shade);
        }
        let took = started.elapsed();
        // by the count alone it held 30 steps, 120 MB; now ten, 40 MB
        println!(
            "30 whole-layer steps: {} kept, {} MB held (by count alone {} MB); 30 steps measured and kept in {} ms",
            e.undo_steps(),
            e.undo_bytes() >> 20,
            (30 * step) >> 20,
            took.as_millis()
        );
        assert_eq!(e.undo_steps(), 10);
        assert_eq!(e.undo_bytes(), 10 * step);
        // each undone brings its picture back, back to the oldest kept (shade 20), no further
        for shade in (20..=29).rev() {
            assert!(e.undo());
            assert_eq!(e.current_drawing().unwrap().layers[0].pixels.pixel(5, 5), [shade; 4]);
        }
        assert!(!e.undo());
        // redone and undone, each step keeps its cost
        for _ in 0..10 {
            assert!(e.redo());
        }
        assert_eq!(e.undo_bytes(), 10 * step);
        // a step that changes nothing of the pictures costs nothing, and a budget smaller than one
        // step still keeps the newest
        assert!(e.step(Step::SceneRenamed, |e| {
            e.project.name = "renamed".into();
            true
        }));
        assert_eq!((e.undo_steps(), e.undo_bytes()), (11, 10 * step));
        e.undo_budget = step / 2;
        fill_all(&mut e, 99);
        assert_eq!((e.undo_steps(), e.undo_bytes()), (1, step));
        assert!(e.undo());
        assert_eq!(e.current_drawing().unwrap().layers[0].pixels.pixel(5, 5), [30; 4]);
    }

    #[test]
    fn the_kept_effects_budget_is_a_sixteenth_of_the_devices_memory_within_its_bounds() {
        let gb = 1u64 << 30;
        assert_eq!(kept_effects_budget_for(None), KEPT_EFFECTS_MOST);
        assert_eq!(kept_effects_budget_for(Some(4 * gb)), 256 << 20);
        assert_eq!(kept_effects_budget_for(Some(gb / 2)), KEPT_EFFECTS_LEAST);
        assert_eq!(kept_effects_budget_for(Some(12 * gb)), KEPT_EFFECTS_MOST);
        // a whole 2048² picture holds 16 MB: a 12 GB tablet keeps 32 of them
        assert_eq!(kept_effects_budget_for(Some(12 * gb)) / (2048 * 2048 * 4), 32);
    }

    #[test]
    fn the_undo_budget_is_an_eighth_of_the_devices_memory_within_its_bounds() {
        let gb = 1u64 << 30;
        assert_eq!(undo_budget_for(None), UNDO_BYTES_MOST);
        assert_eq!(undo_budget_for(Some(4 * gb)), 512 << 20);
        assert_eq!(undo_budget_for(Some(gb)), UNDO_BYTES_LEAST);
        assert_eq!(undo_budget_for(Some(16 * gb)), UNDO_BYTES_MOST);
        // 100 whole-layer steps on a 4096² canvas held 6.4 GB by the count alone
        let whole = 4096u64 * 4096 * 4;
        assert_eq!((100 * whole) >> 20, 6400);
        assert_eq!(undo_budget_for(Some(4 * gb)) / whole, 8);
    }

    #[test]
    fn a_32_bit_build_counts_its_budgets_on_no_more_memory_than_it_can_reach() {
        let gb = 1u64 << 30;
        // a 64-bit build: the device's memory
        assert_eq!(budget_memory(Some(16 * gb), 64), Some(16 * gb));
        assert_eq!(budget_memory(None, 64), None);
        // a 32-bit build on a tablet of 8 GB: 3 GB, the history 384 MB and the kept effects 192 MB
        let m = budget_memory(Some(8 * gb), 32);
        assert_eq!(m, Some(3 * gb));
        assert_eq!(undo_budget_for(m), 384 << 20);
        assert_eq!(kept_effects_budget_for(m), 192 << 20);
        // one of 2 GB keeps its own; none known counts as 3 GB, not as the most
        assert_eq!(budget_memory(Some(2 * gb), 32), Some(2 * gb));
        assert_eq!(undo_budget_for(budget_memory(None, 32)), 384 << 20);
        // with video decoding at its highest, the three stay under half the 4 GB such a build
        // reaches; counted on the tablet's 8 GB they took 2.5 GB
        let video = crate::video::decoding_memory(2).bytes as u64;
        let together = |m| undo_budget_for(m) + kept_effects_budget_for(m) + video;
        assert_eq!(together(m) >> 20, 1600);
        assert!(together(m) < 2 * gb);
        assert_eq!(together(Some(8 * gb)) >> 20, 2560);
        // this build: as wide as its pointers
        let wide = cfg!(target_pointer_width = "64");
        assert_eq!(budget_memory(Some(16 * gb), usize::BITS) == Some(16 * gb), wide);
    }

    #[test]
    fn the_canvas_is_fitted_clear_of_the_bars_with_a_margin() {
        let mut e = editor();
        e.set_viewport(Viewport { width: 644.0, height: 983.0, density: 1.0, insets: [0.0; 4] });
        // 200 x 100 in 544 wide: zoom 2.72, centred
        assert!((e.view().zoom() - 2.72).abs() < 1e-3);
        let corner = e.view().to_screen().apply(Vec2::ZERO);
        assert!((corner.x - 50.0).abs() < 1e-3 && (corner.y - (983.0 - 272.0) / 2.0).abs() < 1e-2);
        // once moved by hand, a new screen size leaves it be
        e.gesture(Vec2::ZERO, Vec2::new(5.0, 0.0), 1.0, 0.0);
        let moved = e.view();
        e.set_viewport(Viewport { width: 700.0, height: 983.0, density: 1.0, insets: [0.0; 4] });
        assert_eq!(e.view(), moved);
    }

    /// The measured landscape screen (1133 × 744): a 1920 × 1080 canvas fitted 932 wide in the
    /// middle (566.5) with the timeline folded; the Layers panel's 300 column docked: fitted again
    /// beside it, 633 wide in the middle of the room (416.5); as measured, and back as the panel
    /// goes. With the timeline open (244 tall) it keeps its 622 and moves to 416.5. In portrait
    /// (744 wide) 544 becomes 244 (middle 222). A view zoomed by hand stays where it is.
    #[test]
    fn a_docked_panel_refits_a_fitted_canvas_in_the_room_beside_it() {
        let middle = |e: &Editor| {
            let m = e.view().to_screen();
            (m.apply(Vec2::ZERO).x + m.apply(Vec2::new(1920.0, 1080.0)).x) / 2.0
        };
        let wide = |e: &Editor| {
            e.view().to_screen().apply(Vec2::new(1920.0, 0.0)).x - e.view().to_screen().apply(Vec2::ZERO).x
        };
        let mut e = Editor::new(Project::new("t", 1920, 1080, 24));
        e.set_viewport(Viewport { width: 1133.0, height: 744.0, density: 1.0, insets: [50.0, 50.0, 50.0, 70.0] });
        assert!((middle(&e) - 566.5).abs() < 0.01 && (wide(&e) - 932.0).abs() < 0.5, "{}", wide(&e));
        e.set_panel_column(0.0, 300.0);
        assert!((middle(&e) - 416.5).abs() < 0.01 && (wide(&e) - 633.0).abs() < 0.5, "{}", wide(&e));
        // Layers to Properties: the same column, nothing moves
        e.set_panel_column(0.0, 300.0);
        assert!((middle(&e) - 416.5).abs() < 0.01);
        e.set_panel_column(0.0, 0.0);
        assert!((middle(&e) - 566.5).abs() < 0.01 && (wide(&e) - 932.0).abs() < 0.5);
        // left-handed: the column on the left, the canvas beside it on the right
        e.set_panel_column(300.0, 0.0);
        assert!((middle(&e) - 716.5).abs() < 0.01);
        e.set_panel_column(0.0, 0.0);
        // the timeline open: height-bound, 622 wide either way, moved beside the column
        e.set_viewport(Viewport { width: 1133.0, height: 744.0, density: 1.0, insets: [50.0, 50.0, 50.0, 244.0] });
        assert!((wide(&e) - 622.0).abs() < 1.0);
        e.set_panel_column(0.0, 300.0);
        assert!((middle(&e) - 416.5).abs() < 0.01 && (wide(&e) - 622.0).abs() < 1.0);
        e.set_panel_column(0.0, 0.0);
        // zoomed by hand: the panel leaves it where it is
        e.gesture(Vec2::new(566.0, 300.0), Vec2::ZERO, 1.3, 0.0);
        let before = e.view();
        e.set_panel_column(0.0, 300.0);
        assert_eq!(e.view(), before);
        e.set_panel_column(0.0, 0.0);
        assert_eq!(e.view(), before);
        // portrait: 544 wide fitted becomes 244 in the room beside the column (middle 222)
        let mut p = Editor::new(Project::new("t", 1920, 1080, 24));
        p.set_viewport(Viewport { width: 744.0, height: 1133.0, density: 1.0, insets: [50.0, 50.0, 50.0, 100.0] });
        assert!((wide(&p) - 544.0).abs() < 0.5);
        p.set_panel_column(0.0, 300.0);
        assert!((middle(&p) - 222.0).abs() < 0.01 && (wide(&p) - 244.0).abs() < 0.5, "{}", wide(&p));
    }

    #[test]
    fn the_canvas_stays_put_under_a_stroke_while_the_screen_changes_and_fits_after() {
        let mut e = editor();
        let before = e.view();
        let v = before.to_screen();
        let (a, b, c) =
            (v.apply(Vec2::new(40.0, 50.0)), v.apply(Vec2::new(100.0, 50.0)), v.apply(Vec2::new(160.0, 50.0)));
        assert!(e.stroke_begin(a, 1.0));
        e.stroke_to(b, 1.0);
        // the timeline grows under the first stroke: 60 units off the bottom
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0, 0.0, 0.0, 60.0] });
        assert_eq!(e.view(), before);
        e.stroke_to(c, 1.0);
        e.stroke_end();
        // the stroke is one straight line along canvas row 50 (the samples after the change
        // weren't moved by a new fit)
        let clip = e.clip().unwrap();
        let row = &clip.layers[e.selected_layer()];
        let d = &row.drawings[row.drawing_at(e.frame()).unwrap()];
        let px = &d.layers[0].pixels;
        let ink = |x: u32, y: u32| px.pixel(x, y)[3] > 0;
        assert!(ink(150, 50) && ink(70, 50));
        assert!((0..200).all(|x| !ink(x, 20) && !ink(x, 80)));
        // and the fit comes once it ends: centred in the 140 left
        assert_ne!(e.view(), before);
        let corner = e.view().to_screen().apply(Vec2::ZERO);
        let top = (140.0 - 100.0 * e.view().zoom()) / 2.0;
        assert!((corner.y - top).abs() < 1e-2, "{corner:?} {top}");
        // a stroke called off does the same
        assert!(e.stroke_begin(e.view().to_screen().apply(Vec2::new(40.0, 50.0)), 1.0));
        let held = e.view();
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        assert_eq!(e.view(), held);
        e.cancel_stroke();
        assert_ne!(e.view(), held);
    }

    #[test]
    fn a_stroke_paints_the_current_drawing_and_undo_takes_it_back() {
        let mut e = editor();
        scribble(&mut e);
        assert!(painted(&e));
        assert!(e.can_undo());
        assert!(e.undo());
        assert!(!painted(&e));
        assert!(e.redo());
        assert!(painted(&e));
    }

    #[test]
    fn painting_an_empty_frame_makes_a_drawing_there_in_the_same_step() {
        let mut e = editor();
        e.go_to_frame(4);
        assert!(!e.timeline().has_drawing);
        scribble(&mut e);
        // made as Add Drawing makes one: the magnet stretches the drawing before to meet it
        assert_eq!(spans(&e), vec![(1, 3), (4, 1)]);
        assert!(painted(&e));
        e.undo();
        assert_eq!(spans(&e), vec![(1, 1)]);
        // the eraser makes nothing
        e.tap_tool(Tool::Eraser);
        let at = e.view().to_screen().apply(Vec2::new(50.0, 50.0));
        assert!(!e.stroke_begin(at, 1.0));
    }

    #[test]
    fn a_called_off_stroke_leaves_nothing() {
        let mut e = editor();
        e.go_to_frame(3);
        let at = e.view().to_screen().apply(Vec2::new(50.0, 50.0));
        assert!(e.stroke_begin(at, 1.0));
        assert!(painted(&e));
        e.cancel_stroke();
        assert!(!e.timeline().has_drawing);
        assert!(!e.can_undo());
    }

    #[test]
    fn erasing_takes_paint_off() {
        let mut e = editor();
        scribble(&mut e);
        e.tap_tool(Tool::Eraser);
        e.set_brush_size(1.0);
        let v = e.view().to_screen();
        assert!(e.stroke_begin(v.apply(Vec2::new(0.0, 50.0)), 1.0));
        e.stroke_to(v.apply(Vec2::new(200.0, 50.0)), 1.0);
        e.stroke_end();
        assert!(!painted(&e));
        // the brush keeps its own size
        e.tap_tool(Tool::Brush);
        assert_eq!(e.brush_size(), 0.1);
    }

    #[test]
    fn a_hidden_or_locked_row_takes_no_paint() {
        let mut e = editor();
        e.set_layer_visible(0, false);
        let at = e.view().to_screen().apply(Vec2::new(50.0, 50.0));
        assert!(!e.stroke_begin(at, 1.0));
        e.set_layer_visible(0, true);
        e.project.scenes[0].layers[0].locked = true;
        assert!(!e.stroke_begin(at, 1.0));
    }

    #[test]
    fn add_drawing_goes_after_the_drawing_starting_here_or_splits_one_running_through() {
        let mut e = editor();
        assert!(e.add_drawing());
        assert_eq!((spans(&e), e.frame()), (vec![(1, 1), (2, 1)], 2));
        e.extend_drawing();
        e.extend_drawing();
        assert_eq!(spans(&e), vec![(1, 1), (2, 3)]);
        // frame 3 is inside the long drawing: it ends before the new one, which takes the rest
        e.go_to_frame(3);
        e.add_drawing();
        assert_eq!((spans(&e), e.frame()), (vec![(1, 1), (2, 1), (3, 2)], 3));
        // on an empty frame, there, the drawing before stretching to it (the magnet is on)
        e.go_to_frame(9);
        e.add_drawing();
        assert_eq!(spans(&e), vec![(1, 1), (2, 1), (3, 6), (9, 1)]);
        for _ in 0..4 {
            e.undo();
        }
        assert_eq!(spans(&e), vec![(1, 1), (2, 1)]);
    }

    #[test]
    fn split_drawing_keeps_each_frame_s_keyed_values_in_the_copy() {
        use tooncraft_engine::easing::Easing;
        use tooncraft_engine::keyframes::{FLOAT, KeyValue, OPACITY};
        let mut e = editor();
        for _ in 0..9 {
            e.extend_drawing();
        }
        assert_eq!(spans(&e), vec![(1, 10)]);
        let keys = &mut e.project.scenes[0].layers[0].drawings[0].layers[0].keyframes;
        let ch = keys.channel_mut(OPACITY, FLOAT).unwrap();
        ch.set(0, KeyValue::Float(0.0), &Easing::default());
        ch.set(9, KeyValue::Float(0.9), &Easing::default());
        let seen = |e: &Editor, frame: u32| {
            let row = &e.clip().unwrap().layers[0];
            let d = &row.drawings[row.drawing_at(frame).unwrap()];
            d.layers[0].keyframes.float_at(OPACITY, i64::from(frame - d.start)).unwrap()
        };
        let before: Vec<f32> = (1..=10).map(|f| seen(&e, f)).collect();
        e.go_to_frame(6);
        assert!(e.split_drawing());
        assert_eq!(spans(&e), vec![(1, 5), (6, 5)]);
        // the copy goes on from where the drawing was cut, not from its keys' start
        let after: Vec<f32> = (1..=10).map(|f| seen(&e, f)).collect();
        assert_eq!(after, before);
        // on its first frame, the copy takes all but that frame
        e.undo();
        e.go_to_frame(1);
        assert!(e.split_drawing());
        assert_eq!(spans(&e), vec![(1, 1), (2, 9)]);
        assert_eq!((1..=10).map(|f| seen(&e, f)).collect::<Vec<_>>(), before);
    }

    /// Duplicate with the split option on cuts the drawing the frame is in, as Split Drawing does: the
    /// copy's keys go on from the cut. With it off the copy goes after the drawing, from its start.
    #[test]
    fn duplicate_cutting_a_drawing_keeps_each_frame_s_keyed_values() {
        use tooncraft_engine::easing::Easing;
        use tooncraft_engine::keyframes::{FLOAT, KeyValue, OPACITY};
        let mut e = editor();
        for _ in 0..9 {
            e.extend_drawing();
        }
        let keys = &mut e.project.scenes[0].layers[0].drawings[0].layers[0].keyframes;
        let ch = keys.channel_mut(OPACITY, FLOAT).unwrap();
        ch.set(0, KeyValue::Float(0.0), &Easing::default());
        ch.set(9, KeyValue::Float(0.9), &Easing::default());
        let seen = |e: &Editor| -> Vec<f32> {
            let row = &e.clip().unwrap().layers[0];
            let at = |d: &Drawing, i: u32| d.layers[0].keyframes.float_at(OPACITY, i64::from(i)).unwrap();
            row.drawings.iter().flat_map(|d| (0..d.length).map(move |i| at(d, i))).collect()
        };
        let before = seen(&e);
        e.go_to_frame(6);
        assert!(e.duplicate_drawing());
        assert_eq!(spans(&e), vec![(1, 5), (6, 5)]);
        assert_eq!(seen(&e), before);
        assert!(e.undo());
        e.set_split_drawings(false);
        assert!(e.duplicate_drawing());
        assert_eq!(spans(&e), vec![(1, 10), (11, 10)]);
        assert_eq!(seen(&e), [before.clone(), before].concat());
    }

    #[test]
    fn extend_on_a_later_empty_frame_stretches_the_drawing_before_to_it() {
        let mut e = editor();
        e.add_drawing();
        // on a drawing: a frame longer, the next one pushed along
        e.go_to_frame(1);
        assert!(e.extend_drawing());
        assert_eq!(spans(&e), vec![(1, 2), (3, 1)]);
        // on an empty frame further on: the drawing before reaches it, in one step
        e.go_to_frame(8);
        assert!(e.extend_drawing());
        assert_eq!((spans(&e), e.frame()), (vec![(1, 2), (3, 6)], 8));
        assert!(e.undo());
        assert_eq!(spans(&e), vec![(1, 2), (3, 1)]);
        // with no drawing before the frame, a new one fills the row up to it
        e.add_layer();
        e.go_to_frame(1);
        assert!(e.delete_drawing());
        assert!(spans(&e).is_empty());
        e.go_to_frame(4);
        assert!(e.extend_drawing());
        assert_eq!(spans(&e), vec![(1, 4)]);
        assert!(e.undo());
        assert!(spans(&e).is_empty());
    }

    #[test]
    fn duplicate_copies_the_picture_after_it_and_moves_there() {
        let mut e = editor();
        scribble(&mut e);
        e.extend_drawing();
        // on the first frame of a two-frame drawing: split after it, the copy takes the rest
        assert!(e.duplicate_drawing());
        assert_eq!((spans(&e), e.frame()), (vec![(1, 1), (2, 1)], 2));
        assert!(painted(&e));
        let row = &e.clip().unwrap().layers[0];
        assert_ne!(row.drawings[0].id, row.drawings[1].id);
        // with the split off, a copy keeps its length after the original
        e.set_split_drawings(false);
        e.go_to_frame(2);
        e.extend_drawing();
        assert!(e.duplicate_drawing());
        assert_eq!((spans(&e), e.frame()), (vec![(1, 1), (2, 2), (4, 2)], 4));
        // on an empty frame, a copy of the drawing before it (which stretches to it: the magnet)
        e.go_to_frame(9);
        assert!(e.duplicate_drawing());
        assert_eq!(spans(&e), vec![(1, 1), (2, 2), (4, 5), (9, 2)]);
    }

    #[test]
    fn delete_removes_the_current_drawing_and_leaves_its_frames_empty() {
        let mut e = editor();
        e.add_drawing();
        e.add_drawing();
        e.go_to_frame(2);
        // the magnet is on: the drawing after closes the gap
        assert!(e.delete_drawing());
        assert_eq!(spans(&e), vec![(1, 1), (2, 1)]);
        e.undo();
        e.set_magnetic(false);
        e.go_to_frame(2);
        assert!(e.delete_drawing());
        assert_eq!(spans(&e), vec![(1, 1), (3, 1)]);
        e.go_to_frame(2);
        assert!(!e.delete_drawing());
    }

    #[test]
    fn new_layers_go_above_the_selected_one_with_the_next_free_name() {
        let mut e = editor();
        e.add_layer();
        let t = e.timeline();
        assert_eq!(t.rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), vec!["Layer 2", "Layer 1"]);
        assert!(t.rows[0].selected);
        e.select_layer(1);
        e.add_layer();
        assert_eq!(e.timeline().rows[1].name, "Layer 3");
        e.undo();
        assert_eq!(e.timeline().rows.len(), 2);
    }

    #[test]
    fn playback_runs_at_the_clip_rate_and_stops_at_the_end() {
        let mut e = editor();
        e.add_drawing();
        e.add_drawing();
        assert_eq!(e.frame(), 3);
        e.play_pause(0.0);
        assert_eq!(e.frame(), 1);
        assert!(e.tick(1.01 / 24.0));
        assert_eq!(e.frame(), 2);
        e.tick(3.0 / 24.0 + 0.001);
        assert_eq!(e.frame(), 3);
        assert!(!e.playing());
        e.set_fps(99);
        assert_eq!(e.timeline().fps, 60);
        e.fast_reverse();
        assert_eq!(e.frame(), 1);
        e.fast_forward();
        assert_eq!(e.frame(), 3);
    }

    #[test]
    fn the_fps_slider_dragged_between_drawing_steps_is_one_undo_step_so_undo_and_redo_reach_them() {
        let mut e = editor();
        let cells = |e: &Editor| spans(e).len();
        // a drawing added, the FPS slider dragged from 24 down to 12 a frame rate at a time (as the
        // popover's slider sends each whole number it passes), another drawing added
        e.add_drawing();
        let after_first = e.undo_steps();
        let drawn = cells(&e);
        for fps in (12..24).rev() {
            assert!(e.set_fps(fps));
        }
        assert_eq!(e.timeline().fps, 12);
        // one step for the whole drag (8d0c3cf made one a frame rate: 12)
        assert_eq!(e.undo_steps(), after_first + 1);
        e.add_drawing();
        let all = e.undo_steps();
        assert_eq!(all, after_first + 2);
        assert_eq!(cells(&e), drawn + 1);
        // undo, a click each: the second drawing, then the drag (24 again), then the first drawing
        assert!(e.undo());
        assert_eq!((cells(&e), e.timeline().fps), (drawn, 12));
        assert!(e.undo());
        assert_eq!((cells(&e), e.timeline().fps), (drawn, 24));
        assert!(e.undo());
        assert_eq!(cells(&e), drawn - 1);
        // redo, a click each: the first drawing, the frame rate, the second drawing
        assert!(e.redo());
        assert_eq!((cells(&e), e.timeline().fps), (drawn, 24));
        assert!(e.redo());
        assert_eq!((cells(&e), e.timeline().fps), (drawn, 12));
        assert!(e.redo());
        assert_eq!((cells(&e), e.timeline().fps), (drawn + 1, 12));
        assert!(!e.redo());
        // undone, then dragged again: a step of its own (not merged into the one before it), the
        // redo it replaces gone
        assert!(e.undo());
        assert!(e.set_fps(30));
        assert!(e.set_fps(31));
        assert_eq!(e.undo_steps(), all);
        assert!(!e.redo());
        assert!(e.undo());
        assert_eq!((cells(&e), e.timeline().fps), (drawn, 12));
        // a step between two drags ends the first: the second is its own step
        assert!(e.set_fps(20));
        e.add_drawing();
        let before = e.undo_steps();
        assert!(e.set_fps(21));
        assert!(e.set_fps(22));
        assert_eq!(e.undo_steps(), before + 1);
        assert!(e.undo());
        assert_eq!((cells(&e), e.timeline().fps), (drawn + 1, 20));
    }

    #[test]
    fn a_clip_at_a_rate_that_isnt_whole_plays_at_it_until_a_whole_one_is_set() {
        let mut e = editor();
        let rate = 30_000.0 / 1001.0;
        if let Some(c) = e.clip_mut() {
            c.fps = 30;
            c.exact_fps = Some(rate);
        }
        assert_eq!((e.fps(), e.rate()), (30, rate));
        assert_eq!(e.sound_cue().rate, rate);
        // playing: frame 2 is due a 29.97th of a second in, not a 30th
        for _ in 0..3 {
            e.add_drawing();
        }
        e.go_to_frame(1);
        e.play_pause(0.0);
        e.tick(1.0 / 30.0 + 1e-6);
        assert_eq!(e.frame, 1);
        e.tick(1.0 / rate + 1e-6);
        assert_eq!(e.frame, 2);
        e.play_pause(1.0);
        e.go_to_frame(1);
        // the FPS slider sets a whole rate, the other let go of; undo brings it back
        assert!(e.set_fps(24));
        assert_eq!((e.rate(), e.clip().and_then(|c| c.exact_fps)), (24.0, None));
        assert!(e.set_fps(30));
        assert_eq!(e.rate(), 30.0);
        assert!(e.undo());
        assert_eq!(e.rate(), rate);
    }

    #[test]
    fn the_frame_shows_onion_skin_round_the_selected_row_only_when_on() {
        let mut e = editor();
        scribble(&mut e);
        e.add_drawing();
        scribble(&mut e);
        e.add_drawing();
        let plain = e.render_frame();
        assert_eq!(plain.layers.len(), 1);
        assert_eq!(plain.paper, Some([1.0, 1.0, 1.0]));
        e.set_onion_skin(true);
        let f = e.render_frame();
        // frame 3: drawings 2 and 1 behind, the farthest first, each a group tinted red
        assert_eq!(f.leaves().len(), 3);
        let ghost = |item: &FrameItem<'_>| match item {
            Layered::Group { opacity, tint, .. } => Some((*opacity, tint.is_some())),
            _ => None,
        };
        let (Some((far, true)), Some((near, true)), None) =
            (ghost(&f.layers[0]), ghost(&f.layers[1]), ghost(&f.layers[2]))
        else {
            panic!("ghosts behind")
        };
        assert!(far < near);
        e.onion.order = OnionOrder::InFront;
        let f = e.render_frame();
        assert!(ghost(&f.layers[0]).is_none() && ghost(&f.layers[2]).is_some());
        // a hidden row and a hidden paper show nothing
        e.set_layer_visible(0, false);
        e.set_background_visible(false);
        let f = e.render_frame();
        assert!(f.leaves().is_empty() && f.paper.is_none());
    }

    #[test]
    fn an_infinite_paper_fills_the_view_and_a_symbols_fills_round_it_once_included() {
        let mut e = editor();
        assert!(!e.render_frame().paper_infinite);
        e.clip_mut().unwrap().background_infinite = true;
        let f = e.render_frame();
        assert_eq!((f.paper, f.paper_infinite), (Some([1.0, 1.0, 1.0]), true));
        // a symbol of a drawing: its clip's paper (infinite) shows round it only once included
        scribble(&mut e);
        let id = e.current_drawing_id().unwrap();
        assert!(e.create_symbol_from_drawing(0, id));
        let fills = |e: &mut Editor| e.render_frame().leaves().iter().any(|l| l.id & FILL_BIT != 0);
        assert!(!fills(&mut e));
        e.project.symbols[0].clip.background_in_symbols = true;
        e.forget_symbol_pictures();
        assert!(fills(&mut e));
        // a page paper (not infinite) shows inside the symbol's own picture instead
        e.project.symbols[0].clip.background_infinite = false;
        e.forget_symbol_pictures();
        assert!(!fills(&mut e));
    }

    #[test]
    fn a_symbols_clip_edited_on_its_own_shows_its_paper_only_once_included() {
        let mut e = editor();
        scribble(&mut e);
        let id = e.current_drawing_id().unwrap();
        assert!(e.create_symbol_from_drawing(0, id));
        // Edit Clip: its paper (white, infinite, visible) not drawn while not included
        assert!(e.edit_clip(0));
        assert!(e.open_symbol().is_some());
        let clip = e.clip().unwrap();
        assert!(clip.background_visible && clip.background_infinite && !clip.background_in_symbols);
        assert_eq!(e.render_frame().paper, None);
        // Include in Symbols: drawn, filling the view
        e.clip_mut().unwrap().background_in_symbols = true;
        let f = e.render_frame();
        assert_eq!((f.paper, f.paper_infinite), (Some([1.0, 1.0, 1.0]), true));
        // a scene's paper shows whatever its switch
        let mut e = editor();
        assert!(!e.clip().unwrap().background_in_symbols);
        assert!(e.render_frame().paper.is_some());
    }

    #[test]
    fn every_change_moves_the_revision_on() {
        let mut e = editor();
        let r = e.revision();
        e.next_frame();
        assert_ne!(e.revision(), r);
        let r = e.revision();
        e.go_to_frame(2);
        assert_eq!(e.revision(), r);
        e.go_to_frame(0);
        assert_eq!(e.frame(), 1);
        e.go_to_frame(10_000);
        assert_eq!(e.frame(), 41);
    }

    #[test]
    fn the_picker_keeps_its_hue_through_greys_and_its_closing_colours_are_the_recent_ones() {
        let mut e = editor();
        e.set_colour_hsv(200.0, 0.0, 0.5);
        assert_eq!(e.colour_hsv().0, 200.0);
        e.set_colour(Rgba::WHITE);
        assert_eq!(e.colour_hsv().0, 200.0);
        e.set_colour(Rgba::from_rgb_hex(0x00FF00));
        assert!((e.colour_hsv().0 - 120.0).abs() < 1e-3);
        // strokes add nothing; a picker closing adds the colour it ends on, once
        scribble(&mut e);
        assert!(e.recent().is_empty());
        e.colour_picker_closed();
        e.set_colour(Rgba::from_rgb_hex(0x0000FF));
        e.set_colour(Rgba::from_rgb_hex(0xFF0000));
        e.colour_picker_closed();
        let recent: Vec<u32> = e.recent().iter().map(|c| c.rgb_hex()).collect();
        assert_eq!(recent, vec![0xFF0000, 0x00FF00]);
        // a repeat moves to the front; thirty are kept, ten shown
        e.set_colour(Rgba::from_rgb_hex(0x00FF00));
        e.colour_picker_closed();
        assert_eq!(e.recent()[0].rgb_hex(), 0x00FF00);
        assert_eq!(e.recent().len(), 2);
        for k in 0..40u32 {
            e.set_colour(Rgba::from_rgb_hex(k * 0x050505));
            e.colour_picker_closed();
        }
        assert_eq!((e.recent().len(), e.recent_kept().len()), (10, 30));
        e.set_colour(Rgba::from_rgb_hex(0xFF0000));
        e.swap_colours();
        assert_eq!((e.colour().rgb_hex(), e.secondary().rgb_hex()), (0x000000, 0xFF0000));
    }

    #[test]
    fn flipping_mirrors_the_view_and_survives_a_refit() {
        let mut e = editor();
        let before = e.view().to_screen().apply(Vec2::new(0.0, 50.0));
        e.flip_canvas(true);
        let after = e.view().to_screen().apply(Vec2::new(0.0, 50.0));
        // the canvas's left edge now shows on the right, at the same height
        assert!(after.x > before.x + 100.0 && (after.y - before.y).abs() < 1e-3);
        e.fit();
        assert!((e.view().to_screen().apply(Vec2::new(0.0, 50.0)).x - after.x).abs() < 1e-3);
        e.flip_canvas(true);
        assert!((e.view().to_screen().apply(Vec2::new(0.0, 50.0)).x - before.x).abs() < 1e-3);
        assert_eq!(e.flipped(), (false, false));
    }

    #[test]
    fn a_flip_stays_on_for_the_project_opened_next() {
        let mut e = editor();
        e.flip_canvas(false);
        let (project, state) = (e.project.clone(), e.edit_state());
        e.open(project, &state);
        assert_eq!(e.flipped(), (false, true));
        // the canvas's top edge still shows below its bottom edge
        let v = e.view().to_screen();
        assert!(v.apply(Vec2::new(0.0, 0.0)).y > v.apply(Vec2::new(0.0, 100.0)).y + 50.0);
    }

    #[test]
    fn the_row_menu_renames_locks_duplicates_clears_and_deletes() {
        let mut e = editor();
        scribble(&mut e);
        assert!(e.rename_layer(0, "Walk"));
        assert!(e.set_layer_locked(0, true));
        let at = e.view().to_screen().apply(Vec2::new(50.0, 50.0));
        assert!(!e.stroke_begin(at, 1.0), "a locked row takes no paint");
        e.set_layer_locked(0, false);
        assert!(e.set_layer_onion_skin(0, true));
        assert!(e.duplicate_layer(0));
        let t = e.timeline();
        assert_eq!(t.rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), vec!["Walk", "Walk"]);
        assert_ne!(t.rows[0].cells[0].id, t.rows[1].cells[0].id);
        assert!(!t.rows[0].cells[0].clear);
        assert!(e.clear_layer(0));
        assert!(e.timeline().rows[0].cells[0].clear && !e.timeline().rows[1].cells[0].clear);
        assert!(e.delete_layer(0));
        assert!(!e.delete_layer(0), "a scene keeps one row");
        assert!(e.clear_drawing());
        assert!(e.timeline().rows[0].cells[0].clear);
    }

    #[test]
    fn scenes_are_added_after_the_last_and_open_on_their_own_timeline() {
        let mut e = editor();
        scribble(&mut e);
        e.set_timeline_expanded(true);
        assert!(e.add_scene());
        let (names, open) = e.scenes();
        assert_eq!((names, open), (vec!["Scene 1".to_owned(), "Scene 2".to_owned()], 1));
        assert!(!e.timeline_expanded());
        // its row has no drawing yet (an empty frame 1, no trash) until one is drawn
        assert!(e.timeline().rows[0].cells.is_empty());
        assert!(!e.trash_shown(None));
        assert_eq!(e.timeline().scene_name, "Scene 2");
        e.select_scene(0);
        assert!(!e.timeline().rows[0].cells[0].clear);
        e.undo();
        assert_eq!(e.scenes().0.len(), 1);
    }

    #[test]
    fn a_stroke_on_an_empty_frame_adds_its_drawing_as_add_drawing_does() {
        // strokes on frames 1, 3 and 5 with the magnet on (the app's own project shows drawings
        // 1-2, 3-4 and 5): each drawing before stretches to meet the new one
        let mut e = editor();
        for f in [1, 3, 5] {
            e.go_to_frame(f);
            scribble(&mut e);
        }
        assert_eq!(spans(&e), vec![(1, 2), (3, 2), (5, 1)]);
        assert_eq!(e.frame(), 5);
        // the stretch is part of the stroke's undo step
        assert!(e.undo());
        assert_eq!(spans(&e), vec![(1, 2), (3, 1)]);
        // with the magnet off the gaps stay
        let mut e = editor();
        e.set_magnetic(false);
        for f in [1, 3, 5] {
            e.go_to_frame(f);
            scribble(&mut e);
        }
        assert_eq!(spans(&e), vec![(1, 1), (3, 1), (5, 1)]);
        // the new drawing takes the default drawing length
        let mut e = editor();
        e.set_drawing_length(2);
        scribble(&mut e);
        e.go_to_frame(5);
        scribble(&mut e);
        assert_eq!(spans(&e), vec![(1, 4), (5, 2)]);
    }

    #[test]
    fn opening_a_scene_collapses_the_timeline_and_closes_the_panels_and_adding_one_keeps_the_frame() {
        let mut e = editor();
        scribble(&mut e);
        e.go_to_frame(5);
        e.set_timeline_expanded(true);
        let before = e.timeline().scene_openings;
        // "+": the new scene opens collapsed, the panels closed, on the frame the editor was on
        assert!(e.add_scene());
        let tl = e.timeline();
        assert_eq!((tl.scene_name.as_str(), tl.frame, tl.expanded), ("Scene 2", 5, false));
        assert_eq!(tl.scene_openings, before + 1);
        // a scene picked: its first frame, collapsed, the panels closed
        e.go_to_frame(3);
        e.set_timeline_expanded(true);
        e.select_scene(0);
        let tl = e.timeline();
        assert_eq!((tl.scene_name.as_str(), tl.frame, tl.expanded), ("Scene 1", 1, false));
        assert_eq!(tl.scene_openings, before + 2);
        // the open one picked again: nothing changes
        e.set_timeline_expanded(true);
        e.select_scene(0);
        assert_eq!((e.timeline().expanded, e.timeline().scene_openings), (true, before + 2));
    }

    #[test]
    fn each_clip_keeps_the_drawing_length_and_start_its_workflow_gave_it() {
        use tooncraft_engine::projfile::{EditState, SceneView};
        // a keyframing project at 24 fps: its scene's drawings five seconds long from the first
        // frame, the timeline frame by frame
        let mut e = editor();
        let own = SceneView::for_workflow(24, true);
        e.open(e.project.clone(), &EditState { scene_views: vec![own], ..EditState::default() });
        assert_eq!((e.keyframing(), e.drawing_length(), e.first_frame_start()), (true, 120, true));
        assert!(!e.timeline().keyframe_mode);
        assert!((e.frame_width() - 960.0 / 204.0).abs() < 1e-4);
        // a new scene of a keyframing scene is one too; set apart, each keeps its own
        assert!(e.add_scene());
        assert_eq!((e.keyframing(), e.drawing_length()), (true, 120));
        e.set_drawing_length(8);
        e.set_first_frame_start(false);
        e.select_scene(0);
        assert_eq!((e.drawing_length(), e.first_frame_start()), (120, true));
        e.select_scene(1);
        assert_eq!((e.drawing_length(), e.first_frame_start()), (8, false));
        // a new drawing takes its clip's length
        assert!(e.add_drawing());
        assert_eq!(e.timeline().rows[0].cells.first().map(|c| c.length), Some(8));
        // and the file keeps them
        let st = e.edit_state();
        assert_eq!((st.scene_views[0].drawing_length, st.scene_views[1].drawing_length), (120, 8));
        // a traditional project's: one frame from the current one
        let t = editor();
        assert_eq!((t.keyframing(), t.drawing_length(), t.first_frame_start()), (false, 1, false));
    }

    #[test]
    fn each_scene_keeps_its_own_loop_onion_skin_timeline_mode_and_frame_width() {
        let mut e = editor();
        e.set_onion_skin(true);
        e.set_looping(true);
        e.set_keyframe_mode(true);
        e.set_frame_width(30.0);
        assert!(e.add_scene());
        // a new scene has none of them on, and the frame width a new scene has
        let tl = e.timeline();
        assert!(!tl.onion_skin && !tl.looping && !tl.keyframe_mode);
        assert_eq!(tl.frame_width, 80.0);
        // kept within the timeline's most
        e.set_frame_width(500.0);
        assert_eq!(e.frame_width(), crate::chrome::MAX_FRAME_WIDTH);
        // back to the first: its own again; and the second's when it opens again
        e.select_scene(0);
        let tl = e.timeline();
        assert!(tl.onion_skin && tl.looping && tl.keyframe_mode);
        assert_eq!(tl.frame_width, 30.0);
        e.select_scene(1);
        assert_eq!((e.timeline().looping, e.frame_width()), (false, crate::chrome::MAX_FRAME_WIDTH));
        // as the project file keeps them
        let st = e.edit_state();
        assert_eq!(st.scene_views.len(), 2);
        assert!(st.scene_views[0].onion_enabled && st.scene_views[0].looping.enabled);
        assert_eq!(
            (st.scene_views[0].frame_width, st.scene_views[1].frame_width),
            (30.0, crate::chrome::MAX_FRAME_WIDTH)
        );
        assert!(!st.scene_views[1].onion_enabled && !st.scene_views[1].keyframe_mode);
        // opened again from that state, the open scene's come up, the other's when it opens
        let mut f = editor();
        f.open(e.project.clone(), &st);
        assert_eq!(
            (f.scene_index(), f.frame_width(), f.timeline().looping),
            (1, crate::chrome::MAX_FRAME_WIDTH, false)
        );
        f.select_scene(0);
        assert_eq!((f.frame_width(), f.timeline().onion_skin), (30.0, true));
        // undoing the new scene goes back to the first with its own
        let mut g = editor();
        g.set_looping(true);
        assert!(g.add_scene());
        assert!(!g.timeline().looping);
        assert!(g.undo());
        assert_eq!((g.scene_index(), g.timeline().looping), (0, true));
    }

    #[test]
    fn a_stroke_is_drawn_ahead_to_where_the_pen_is_expected_and_never_laid_there() {
        fn alpha(e: &Editor, x: u32, y: u32) -> u8 {
            e.current_drawing().unwrap().layers[e.selected_drawing_layer()].pixels.pixel(x, y)[3]
        }
        let mut e = editor();
        e.tap_tool(Tool::Brush);
        let id = e.tool_brush().brush.clone();
        if let Some((c, b)) = e.library.find(&id)
            && let Some(b) = e.library.get_mut(c, b)
        {
            b.smoothing = 0.0;
            b.show_gap = false;
            b.catch_up = true;
            b.wetness = 0.0;
        }
        let v = e.view().to_screen();
        let at = |x: f32| v.apply(Vec2::new(x, 50.0));
        assert!(e.stroke_begin(at(20.0), 1.0));
        for x in [24.0, 28.0, 32.0, 36.0, 40.0] {
            e.stroke_to(at(x), 1.0);
        }
        assert!(alpha(&e, 40, 50) > 0);
        assert_eq!(alpha(&e, 70, 50), 0);
        // the system's guesses: shown on to 70 ahead of the pen at 40
        e.stroke_predict(&[(at(55.0), 1.0), (at(70.0), 1.0)]);
        assert!(alpha(&e, 60, 50) > 0 && alpha(&e, 69, 50) > 0, "drawn ahead");
        // the next real sample takes their place: the pen turned back toward 44
        e.stroke_to(at(44.0), 1.0);
        assert_eq!(alpha(&e, 69, 50), 0, "the guess is taken away");
        assert!(alpha(&e, 44, 50) > 0);
        // guessed again, then the stroke ends short of the guess: nothing of it stays
        e.stroke_predict(&[(at(80.0), 1.0)]);
        assert!(alpha(&e, 75, 50) > 0);
        e.stroke_end();
        assert_eq!(alpha(&e, 75, 50), 0);
        assert!(alpha(&e, 44, 50) > 0);
        // no stroke under way: a guess does nothing
        e.stroke_predict(&[(at(150.0), 1.0)]);
        assert_eq!(alpha(&e, 150, 50), 0);
    }

    #[test]
    fn a_smoothed_stroke_shows_its_line_reaching_the_pen_unless_the_gap_is_shown() {
        // the layer's alpha at canvas (x, y)
        fn alpha(e: &Editor, x: u32, y: u32) -> u8 {
            e.current_drawing().unwrap().layers[e.selected_drawing_layer()].pixels.pixel(x, y)[3]
        }
        let run = |overrides: Option<(bool, bool, bool)>| {
            let mut e = editor();
            e.tap_tool(Tool::Brush);
            let id = e.tool_brush().brush.clone();
            if let Some((c, b)) = e.library.find(&id)
                && let Some(b) = e.library.get_mut(c, b)
            {
                b.smoothing = 0.6;
                b.show_gap = false;
                b.catch_up = true;
                b.wetness = 0.0;
            }
            e.set_smoothing_overrides(overrides);
            let v = e.view().to_screen();
            let at = |x: f32| v.apply(Vec2::new(x, 50.0));
            assert!(e.stroke_begin(at(20.0), 1.0));
            for k in 1..=120 {
                e.stroke_to(at(20.0 + k as f32), 1.0);
            }
            // the line lags far behind the pen at 140; is it shown reaching it?
            let near_pen = alpha(&e, 138, 50);
            e.stroke_end();
            (near_pen, alpha(&e, 138, 50), e)
        };
        let (shown, after, mut e) = run(None);
        assert!(shown > 0, "the reach shows near the pen");
        assert!(after > 0, "the end catches up for real");
        // undone: nothing of the shown reach is left behind
        assert!(e.undo());
        assert_eq!(alpha(&e, 138, 50), 0);
        // Settings' Show Smoothing Gap (or no catching up): the gap shows
        let (gap, after, _) = run(Some((true, true, true)));
        assert_eq!(gap, 0);
        assert!(after > 0);
        let (gap, after, _) = run(Some((false, false, true)));
        assert_eq!((gap, after), (0, 0), "no catching up: the line ends where it reached");
    }

    #[test]
    fn a_brush_that_doesnt_reload_starts_its_next_stroke_where_the_last_left_off() {
        let mut e = editor();
        e.tap_tool(Tool::Brush);
        let id = e.tool_brush().brush.clone();
        if let Some((c, b)) = e.library.find(&id)
            && let Some(b) = e.library.get_mut(c, b)
        {
            b.fall_off = 1.0;
            b.load_after_stroke = false;
            b.smoothing = 0.0;
            b.spacing = 0.1;
        }
        let v = e.view().to_screen();
        let at = |x: f32, y: f32| v.apply(Vec2::new(x, y));
        // a long stroke back and forth along y 30 drains the paint
        assert!(e.stroke_begin(at(20.0, 30.0), 1.0));
        for pass in 0..40 {
            let (a, z) = if pass % 2 == 0 { (20.0, 180.0) } else { (180.0, 20.0) };
            for k in 1..=160 {
                e.stroke_to(at(a + (z - a) * k as f32 / 160.0, 30.0), 1.0);
            }
        }
        e.stroke_end();
        let left = e.loads_left.iter().find(|(b, _)| *b == id).map(|(_, l)| *l).unwrap();
        assert!(left < 0.15, "{left}");
        // the next stroke takes it up again
        let pixel = |e: &Editor, x: f32, y: f32| {
            let d = e.current_drawing().unwrap();
            let p = e.view().to_screen().inverse().unwrap().apply(at(x, y));
            d.layers[0].pixels.pixel(p.x as u32, p.y as u32)[3]
        };
        assert!(e.stroke_begin(at(20.0, 70.0), 1.0));
        for k in 1..=160 {
            e.stroke_to(at(20.0 + k as f32, 70.0), 1.0);
        }
        e.stroke_end();
        let faint = pixel(&e, 120.0, 70.0);
        assert!(faint < 200, "{faint}");
        // a brush picked in place of it starts whole: picking it back gives a whole stroke again
        let (c, mine) = e.library.find(&id).unwrap();
        e.show_collection(c);
        let other = if mine == 0 { 1 } else { 0 };
        e.pick_brush(other);
        e.pick_brush(mine);
        assert!(!e.loads_left.iter().any(|(b, _)| *b == id));
        assert!(e.stroke_begin(at(20.0, 90.0), 1.0));
        for k in 1..=160 {
            e.stroke_to(at(20.0 + k as f32, 90.0), 1.0);
        }
        e.stroke_end();
        assert!(pixel(&e, 120.0, 90.0) > 250);
    }

    #[test]
    fn dragging_the_grips_retimes_the_drawing_in_one_step() {
        let mut e = editor();
        e.add_drawing();
        e.add_drawing();
        e.go_to_frame(2);
        assert!(e.retime_begin(true));
        e.retime_to(1);
        e.retime_to(2);
        // the middle drawing three frames long, the last one pushed along
        assert_eq!(spans(&e), vec![(1, 1), (2, 3), (5, 1)]);
        e.retime_end();
        e.undo();
        assert_eq!(spans(&e), vec![(1, 1), (2, 1), (3, 1)]);
        e.redo();
        // the start grip: the drawing before keeps a frame, the end staying put
        e.go_to_frame(2);
        assert!(e.retime_begin(false));
        e.retime_to(-3);
        assert_eq!(spans(&e), vec![(1, 1), (2, 3), (5, 1)]);
        // the drawing before follows the start it touched (the magnet is on)
        e.retime_to(1);
        assert_eq!((spans(&e), e.frame()), (vec![(1, 2), (3, 2), (5, 1)], 3));
        e.retime_end();
        // shrinking pulls the touching drawings after back; nothing dragged makes no step
        e.go_to_frame(3);
        e.retime_begin(true);
        e.retime_to(-5);
        assert_eq!(spans(&e), vec![(1, 2), (3, 1), (4, 1)]);
        e.retime_end();
        e.retime_begin(true);
        e.retime_end();
        e.undo();
        assert_eq!(spans(&e), vec![(1, 2), (3, 2), (5, 1)]);
        e.go_to_frame(20);
        assert!(!e.retime_begin(true));
    }

    #[test]
    fn with_the_magnet_retimed_drawings_stay_together_and_without_it_keep_their_gaps() {
        let mut e = editor();
        for _ in 0..3 {
            e.add_drawing();
        }
        // the drawings on frames 2 and 3 selected, both two frames longer, then shorter again
        e.go_to_frame(2);
        let third = e.clip().map(|c| c.layers[e.selected_layer()].drawings[2].id).unwrap();
        e.secondary_drawings.push(third);
        assert!(e.retime_begin(true));
        e.retime_to(2);
        e.retime_end();
        assert_eq!(spans(&e), vec![(1, 1), (2, 3), (5, 3), (8, 1)]);
        assert!(e.retime_begin(true));
        e.retime_to(-2);
        e.retime_end();
        assert_eq!(spans(&e), vec![(1, 1), (2, 1), (3, 1), (4, 1)]);
        // the start grip takes frames from the drawing before, which keeps one
        e.go_to_frame(3);
        e.secondary_drawings.clear();
        assert!(e.retime_begin(false));
        e.retime_to(-4);
        e.retime_end();
        assert_eq!(spans(&e), vec![(1, 1), (2, 1), (3, 1), (4, 1)]);
        e.go_to_frame(2);
        e.secondary_drawings.push(third);
        assert!(e.retime_begin(true));
        e.retime_to(2);
        e.retime_end();
        // without the magnet: gaps when shorter, only free frames when longer, starts never
        // into the drawing before
        e.set_magnetic(false);
        assert!(e.retime_begin(true));
        e.retime_to(-2);
        e.retime_end();
        assert_eq!(spans(&e), vec![(1, 1), (2, 1), (5, 1), (8, 1)]);
        assert!(e.retime_begin(true));
        e.retime_to(5);
        e.retime_end();
        assert_eq!(spans(&e), vec![(1, 1), (2, 3), (5, 3), (8, 1)]);
        assert!(e.retime_begin(false));
        e.retime_to(-3);
        assert_eq!(spans(&e), vec![(1, 1), (2, 3), (5, 3), (8, 1)]);
        e.retime_to(1);
        e.retime_end();
        assert_eq!(spans(&e), vec![(1, 1), (3, 2), (6, 2), (8, 1)]);
    }

    #[test]
    fn layer_and_row_opacities_multiply_into_the_frame() {
        let mut e = editor();
        assert_eq!(e.drawing_layer_opacity(), Some(1.0));
        assert!(e.set_drawing_layer_opacity(0.7));
        assert!(e.set_drawing_layer_opacity(0.5));
        assert!(e.set_layer_opacity(0.4));
        assert!(!e.set_layer_opacity(f32::NAN));
        // the row below full opacity lays its drawing as one group at its opacity
        let f = e.render_frame();
        assert!((f.leaves()[0].opacity - 0.5).abs() < 1e-6);
        assert!(matches!(f.layers.as_slice(), [Layered::Group { opacity, .. }] if (*opacity - 0.4).abs() < 1e-6));
        e.undo();
        assert_eq!(e.layer_opacity(), 1.0);
        // the dragged slider was one step
        e.undo();
        assert_eq!(e.drawing_layer_opacity(), Some(1.0));
        e.go_to_frame(5);
        assert_eq!(e.drawing_layer_opacity(), None);
    }

    fn names(e: &Editor) -> Vec<String> {
        e.drawing_layers().iter().map(|l| l.name.clone()).collect()
    }

    #[test]
    fn a_drawing_has_its_own_layers_to_add_select_and_paint() {
        let mut e = editor();
        assert_eq!(names(&e), vec!["Layer 1"]);
        assert!(e.add_drawing_layer());
        assert_eq!(names(&e), vec!["Layer 2", "Layer 1"]);
        assert!(e.drawing_layers()[0].selected);
        // + › Layer makes a layer of no kind yet: "Layer", no badge, no cards, Rasterize and no
        // Clear or Lock Transparency in its menu (the first one is a pixel layer, badged)
        let new = &e.drawing_layers()[0];
        assert_eq!((new.kind_label.as_str(), new.untyped), ("Layer", true));
        assert!(!new.text && !new.vector && !new.path);
        assert!(!e.drawing_layers()[1].untyped);
        assert_eq!(e.drawing_layers()[1].badge, crate::icons::Icon::BadgePixel);
        assert_eq!(e.property_tabs(), ["Layer", "Animation Layer"]);
        assert!(e.properties_untyped());
        assert!(e.can_rasterize_layer(0));
        // strokes go on the selected layer, which takes the pixel brush's kind and keeps it
        scribble(&mut e);
        let d = &e.clip().unwrap().layers[0].drawings[0];
        assert!(!d.layers[0].pixels.is_clear() && d.layers[1].pixels.is_clear());
        assert!(!d.layers[0].untyped);
        let typed = &e.drawing_layers()[0];
        assert_eq!(
            (typed.kind_label.as_str(), typed.badge, typed.untyped),
            ("Pixel Layer", crate::icons::Icon::BadgePixel, false)
        );
        assert!(!e.properties_untyped() && !e.can_rasterize_layer(0));
        // undone, it is of no kind again; redone, a pixel layer
        assert!(e.undo());
        assert!(e.drawing_layers()[0].untyped);
        assert!(e.redo());
        assert!(!e.drawing_layers()[0].untyped);
        e.select_drawing_layer(1);
        scribble(&mut e);
        // another drawing has its own stack
        e.add_drawing();
        assert_eq!(names(&e), vec!["Layer 1"]);
        // an empty frame has none
        e.go_to_frame(9);
        assert!(e.drawing_layers().is_empty());
    }

    #[test]
    fn the_layers_panel_add_on_an_empty_frame_makes_a_drawing_there() {
        let mut e = editor();
        let drawings = |e: &Editor| e.clip().unwrap().layers[e.selected_layer()].drawings.len();
        e.go_to_frame(9);
        assert!(e.drawing_layers().is_empty() && drawings(&e) == 1);
        // + › Layer: a drawing on the frame, its one layer the new one, of no kind yet and chosen
        assert!(e.add_drawing_layer());
        assert_eq!(names(&e), vec!["Layer 1"]);
        let l = &e.drawing_layers()[0];
        assert!(l.selected && l.untyped);
        assert_eq!(drawings(&e), 2);
        assert!(e.timeline().rows[e.selected_layer()].cells.iter().any(|c| c.start == 9));
        // one undo step takes it all away
        assert!(e.undo());
        assert!(e.drawing_layers().is_empty() && drawings(&e) == 1);
        // + › Group: the drawing, and the group chosen above its layer
        assert!(e.add_layer_group());
        assert_eq!(names(&e), vec!["Group", "Layer 1"]);
        assert!(e.drawing_layers().iter().any(|l| l.selected && l.group));
        assert!(e.undo());
        assert!(e.drawing_layers().is_empty() && drawings(&e) == 1);
        // a locked row takes no drawing
        assert!(e.set_layer_locked(e.selected_layer(), true));
        assert!(!e.add_drawing_layer() && !e.add_layer_group());
        assert!(e.drawing_layers().is_empty() && drawings(&e) == 1);
    }

    /// With no memory to unpack a layer's picture (it shows clear) nothing is drawn on it or made of
    /// it: the clear picture would be saved over the drawing.
    #[test]
    fn a_picture_there_is_no_memory_for_is_never_drawn_over() {
        let mut e = editor();
        let source = tooncraft_engine::raster::PackedSource {
            bytes: std::sync::Arc::new(
                tooncraft_engine::texture::encode(&tooncraft_engine::texture::Texture {
                    width: 90,
                    height: 70,
                    pixels: [20, 40, 60, 255].repeat(90 * 70),
                })
                .unwrap(),
            ),
            at: (30, 10),
            area: (90, 70),
        };
        let pixels = Raster::packed(200, 100, source);
        let whole = pixels.read_rect(pixels.bounds());
        let layer = &mut e.current_drawing_mut().unwrap().layers[0];
        layer.pixels = pixels;
        layer.untyped = false;
        let now = |e: &Editor| {
            let p = &e.current_drawing().unwrap().layers.last().unwrap().pixels;
            p.read_rect(p.bounds())
        };
        let let_go = |e: &Editor| {
            let p = e.current_drawing().unwrap().layers.last().unwrap().pixels.packed_part();
            assert!(p.unwrap().let_go());
        };
        let_go(&e);
        let steps = e.history.len();
        let at = e.view().to_screen().apply(Vec2::new(50.0, 50.0));
        tooncraft_engine::memory::refuse_over_here(Some(1000));
        for tool in [Tool::Brush, Tool::Eraser, Tool::Fill, Tool::Pointer] {
            e.pick_tool(tool);
            e.notice = None;
            assert!(!e.stroke_begin(at, 1.0), "{tool:?}");
            assert_eq!(e.notice.as_deref(), Some(MEMORY_SHORT), "{tool:?}");
        }
        e.pick_tool(Tool::Brush);
        e.flip_layer(true);
        tooncraft_engine::memory::refuse_over_here(None);
        assert_eq!(e.history.len(), steps);
        assert_eq!(now(&e), whole);
        // nor merged onto the layer below it
        assert!(e.add_drawing_layer());
        scribble(&mut e);
        let_go(&e);
        tooncraft_engine::memory::refuse_over_here(Some(1000));
        assert!(!e.merge_down(0));
        tooncraft_engine::memory::refuse_over_here(None);
        assert_eq!((e.drawing_layers().len(), now(&e)), (2, whole));
        // with room again, as ever
        e.select_drawing_layer(1);
        scribble(&mut e);
    }

    /// A layer's menu (or its name field) opened as it plays is that layer's: once another drawing
    /// has come in, it does nothing to the layer in the same place there.
    #[test]
    fn a_layer_menu_never_acts_on_another_drawings_layer() {
        let s = crate::Session::new();
        let first = s.drawing_layers()[0].id;
        s.add_drawing();
        s.add_drawing_layer();
        let there = || s.drawing_layers().iter().map(|l| (l.id, l.name.clone(), l.locked)).collect::<Vec<_>>();
        let before = there();
        assert!(before.len() == 2 && before.iter().all(|l| l.0 != first));
        assert!(!s.layer_action_on(first, crate::LayerAction::Delete));
        assert!(!s.layer_action_on(first, crate::LayerAction::Lock));
        assert!(!s.rename_layer_on(first, "Ink".into()));
        assert_eq!(there(), before);
        // on its own drawing's: as ever, wherever in the list it is
        assert!(s.rename_layer_on(before[1].0, "Ink".into()));
        assert!(s.layer_action_on(before[1].0, crate::LayerAction::Lock));
        assert_eq!(there()[1], (before[1].0, "Ink".to_owned(), true));
        assert!(s.layer_action_on(before[0].0, crate::LayerAction::Delete));
        assert_eq!(there().len(), 1);
    }

    #[test]
    fn layer_actions_hide_lock_rename_duplicate_clear_delete_and_merge() {
        let mut e = editor();
        scribble(&mut e);
        e.add_drawing_layer();
        assert!(e.set_drawing_layer_visible(1, false));
        assert!(!e.drawing_layers()[1].visible);
        assert!(e.set_drawing_layer_locked(0, true));
        let at = e.view().to_screen().apply(Vec2::new(50.0, 50.0));
        assert!(!e.stroke_begin(at, 1.0), "a locked layer takes no paint");
        e.set_drawing_layer_locked(0, false);
        assert!(e.rename_drawing_layer(0, "  Ink "));
        assert!(!e.rename_drawing_layer(0, "   "));
        assert_eq!(names(&e), vec!["Ink", "Layer 1"]);
        assert!(e.duplicate_drawing_layer(1));
        assert_eq!(names(&e), vec!["Ink", "Layer 1", "Layer 1"]);
        assert_ne!(e.drawing_layers()[1].id, e.drawing_layers()[2].id);
        assert!(e.clear_drawing_layer(1));
        assert!(!e.clear_drawing_layer(1), "already clear");
        // the empty top layer merges onto the cleared copy
        assert!(e.merge_down(0));
        assert_eq!(names(&e).len(), 2);
        assert!(!e.merge_down(1), "nothing below the bottom layer");
        assert!(e.delete_drawing_layer(0));
        assert!(!e.delete_drawing_layer(0), "a drawing keeps one layer");
        // the painted original is all that is left
        assert!(!e.clip().unwrap().layers[0].drawings[0].layers[0].pixels.is_clear());
        while e.undo() {}
        assert_eq!(names(&e), vec!["Layer 1"]);
    }

    #[test]
    fn merging_down_paints_the_upper_layer_onto_the_lower() {
        let mut e = editor();
        e.add_drawing_layer();
        scribble(&mut e);
        assert!(e.merge_down(0));
        let d = &e.clip().unwrap().layers[0].drawings[0];
        assert_eq!(d.layers.len(), 1);
        assert!(!d.layers[0].pixels.is_clear());
        assert_eq!(e.selected_drawing_layer(), 0);
        assert!(e.drawing_layer_thumbnail(0, 20, 10).unwrap().iter().any(|v| *v > 0));
    }

    /// Paints a black ring on the selected drawing layer of the current drawing, round the
    /// canvas's middle (canvas pixels 60..140 across, 20..80 down, 3 thick).
    fn ring(e: &mut Editor) {
        let d = e.current_drawing_mut().unwrap();
        let mut px = vec![0u8; 200 * 100 * 4];
        for y in 20..80usize {
            for x in 60..140usize {
                if !(63..137).contains(&x) || !(23..77).contains(&y) {
                    px[(y * 200 + x) * 4 + 3] = 255;
                }
            }
        }
        d.layers[0].pixels.paste(0, 0, 200, 100, &px);
    }

    /// The fill tool down and up at canvas point (`x`, `y`).
    fn fill_tap(e: &mut Editor, x: f32, y: f32) -> bool {
        let at = e.view().to_screen().apply(Vec2::new(x, y));
        let done = e.stroke_begin(at, 1.0);
        e.stroke_end();
        done
    }

    fn pixel(e: &Editor, x: u32, y: u32) -> [u8; 4] {
        e.current_drawing().map_or([0; 4], |d| d.layers[0].pixels.pixel(x, y))
    }

    #[test]
    fn the_fill_tool_fills_inside_the_lines_behind_their_edges_and_undoes_in_one_step() {
        let mut e = editor();
        ring(&mut e);
        e.set_colour(Rgba::from_rgb_hex(0xFF0000));
        e.tap_tool(Tool::Fill);
        let steps = e.history.len();
        assert!(fill_tap(&mut e, 100.0, 50.0));
        assert_eq!(e.history.len(), steps + 1);
        assert_eq!(pixel(&e, 100, 50), [255, 0, 0, 255]);
        assert_eq!(pixel(&e, 61, 50), [0, 0, 0, 255]);
        assert_eq!(pixel(&e, 10, 10), [0; 4]);
        // tapping the red again with another colour recolours it
        e.set_colour(Rgba::from_rgb_hex(0x0000FF));
        assert!(fill_tap(&mut e, 100.0, 50.0));
        assert_eq!(pixel(&e, 100, 50), [0, 0, 255, 255]);
        assert!(e.undo());
        assert_eq!(pixel(&e, 100, 50), [255, 0, 0, 255]);
        // off the canvas, nothing
        assert!(!fill_tap(&mut e, -5.0, 50.0));
    }

    #[test]
    fn erasing_by_fill_needs_something_to_erase_and_a_locked_layer_takes_no_fill() {
        let mut e = editor();
        e.tap_tool(Tool::Fill);
        e.set_fill_settings(FillSettings { blend: FillBlend::Erase, ..FillSettings::default() });
        assert!(!fill_tap(&mut e, 100.0, 50.0));
        assert!(!e.can_undo());
        ring(&mut e);
        assert!(fill_tap(&mut e, 61.0, 50.0));
        assert_eq!(pixel(&e, 61, 50), [0; 4]);
        e.set_fill_settings(FillSettings::default());
        e.set_drawing_layer_locked(0, true);
        assert!(!fill_tap(&mut e, 100.0, 50.0));
    }

    #[test]
    fn the_source_can_be_every_layer_or_the_fill_reference() {
        let mut e = editor();
        ring(&mut e);
        // a second row above, empty, selected: on its own layer the fill runs everywhere
        e.add_layer();
        e.tap_tool(Tool::Fill);
        let filled = |e: &Editor, x: u32, y: u32| pixel(e, x, y)[3] > 0;
        assert!(fill_tap(&mut e, 100.0, 50.0));
        assert!(filled(&e, 10, 10));
        e.undo();
        // seen with every layer, the ring below bounds it
        e.set_fill_settings(FillSettings { all_layers: true, ..FillSettings::default() });
        assert!(fill_tap(&mut e, 100.0, 50.0));
        assert!(filled(&e, 100, 50) && !filled(&e, 10, 10));
        e.undo();
        // the ring's row as the fill reference does the same with the source on the layer
        e.set_fill_settings(FillSettings::default());
        let ring_row = 1;
        assert!(e.toggle_row_fill_reference(ring_row));
        assert!(e.timeline().rows[ring_row].fill_reference);
        assert!(fill_tap(&mut e, 100.0, 50.0));
        assert!(filled(&e, 100, 50) && !filled(&e, 10, 10));
        // one reference at most; toggling it again takes it away
        assert!(e.toggle_row_fill_reference(0));
        assert!(e.timeline().rows[0].fill_reference && !e.timeline().rows[ring_row].fill_reference);
        assert!(e.toggle_row_fill_reference(0));
        assert!(e.timeline().rows.iter().all(|r| !r.fill_reference));
        // and a drawing's layer can be its drawing's reference
        assert!(e.toggle_layer_fill_reference(0));
        assert!(e.drawing_layers()[0].fill_reference);
    }

    #[test]
    fn holding_the_fill_down_and_dragging_across_changes_the_threshold() {
        let mut e = editor();
        e.tap_tool(Tool::Fill);
        let at = e.view().to_screen().apply(Vec2::new(100.0, 50.0));
        e.set_pen_time(0.0);
        assert!(e.stroke_begin(at, 1.0));
        // before the hold, moving does nothing
        e.set_pen_time(0.2);
        e.stroke_to(at + Vec2::new(100.0, 0.0), 1.0);
        assert_eq!(e.fill_settings().threshold, 90);
        e.set_pen_time(0.6);
        e.stroke_to(at, 1.0);
        e.set_pen_time(0.7);
        e.stroke_to(at + Vec2::new(60.0, 0.0), 1.0);
        let raised = e.fill_settings().threshold;
        assert!(raised > 90, "{raised}");
        e.set_pen_time(0.8);
        e.stroke_to(at, 1.0);
        assert!(e.fill_settings().threshold < raised);
        e.stroke_end();
        assert!(e.can_undo());
        // a gesture calling it off puts the threshold back (another colour: the canvas is black now)
        let before = e.fill_settings().threshold;
        e.set_colour(Rgba::from_rgb_hex(0xFF0000));
        e.set_pen_time(2.0);
        assert!(e.stroke_begin(at, 1.0));
        e.set_pen_time(2.6);
        e.stroke_to(at, 1.0);
        e.set_pen_time(2.7);
        e.stroke_to(at + Vec2::new(80.0, 0.0), 1.0);
        e.cancel_stroke();
        assert_eq!(e.fill_settings().threshold, before);
    }

    /// The middle row's alpha (0..1, every 25 pixels from x 150) after a 100-pixel smudge slowly
    /// across 60-pixel stripes 120 apart, a sample a millisecond (with times, or none).
    fn smudged_band(timed: bool) -> Vec<f32> {
        let mut e = Editor::new(Project::new("t", 960, 240, 24));
        e.set_viewport(Viewport { width: 960.0, height: 240.0, density: 1.0, insets: [0.0; 4] });
        let mut px = vec![0u8; 960 * 240 * 4];
        for y in 0..240usize {
            for x in 0..960usize {
                if x % 120 >= 40 && x % 120 < 100 {
                    px[(y * 960 + x) * 4..][..4].copy_from_slice(&[20, 20, 20, 255]);
                }
            }
        }
        e.current_drawing_mut().unwrap().layers[0].pixels.paste(0, 0, 960, 240, &px);
        e.tap_tool(Tool::Smudge);
        e.set_brush_size_px(100.0);
        let v = e.view().to_screen();
        // 760 pixels in 2.5 s, as the slow stroke measured on the reference
        for ms in 0..=2500u32 {
            if timed {
                e.set_pen_time(f64::from(ms) / 1000.0);
            }
            let at = v.apply(Vec2::new(150.0 + 760.0 * ms as f32 / 2500.0, 120.0));
            if ms == 0 {
                assert!(e.stroke_begin(at, 1.0));
            } else {
                e.stroke_to(at, 1.0);
            }
        }
        e.stroke_end();
        (0..30).map(|k| f32::from(pixel(&e, 150 + 25 * k, 120)[3]) / 255.0).collect()
    }

    #[test]
    fn a_smudge_lays_a_frames_stamps_together_and_smears_the_paint_evenly() {
        // measured on the reference (100 px Hard Spray, 0.3 px a millisecond across stripes half
        // covering): the band rises to 0.78 about 300 px in, then settles at 0.52, flat to 0.01;
        // stamps laid a sample at a time (a sample a millisecond) rose to 0.93 within 250 px and
        // rippled with the stripes, a frame's together (1/60 s) to 0.79, flat at 0.50 after.
        let spread = |b: &[f32]| {
            let tail = &b[23..30];
            tail.iter().copied().fold(f32::MIN, f32::max) - tail.iter().copied().fold(f32::MAX, f32::min)
        };
        let peak = |b: &[f32]| b.iter().copied().fold(0.0f32, f32::max);
        let framed = smudged_band(true);
        let each = smudged_band(false);
        assert!(peak(&framed) < 0.84 && peak(&framed) > 0.7, "{framed:?}");
        assert!(spread(&framed) < 0.02 && (framed[29] - 0.52).abs() < 0.05, "{framed:?}");
        assert!(peak(&each) > peak(&framed) + 0.05 && spread(&each) > spread(&framed), "{each:?} {framed:?}");
    }

    #[test]
    fn a_smudge_stroke_drags_paint_on_the_layer_as_one_step() {
        let mut e = editor();
        ring(&mut e);
        e.tap_tool(Tool::Smudge);
        let before = pixel(&e, 70, 50);
        assert_eq!(before, [0; 4]);
        let v = e.view().to_screen();
        let steps = e.history.len();
        assert!(e.stroke_begin(v.apply(Vec2::new(55.0, 50.0)), 1.0));
        for x in [60.0, 65.0, 70.0, 75.0, 80.0] {
            e.stroke_to(v.apply(Vec2::new(x, 50.0)), 1.0);
        }
        e.stroke_end();
        assert_eq!(e.history.len(), steps + 1);
        // the ring's left side (x 60 to 62) dragged along to the right, inside the ring
        let dragged: Vec<u32> = (63..100).filter(|&x| pixel(&e, x, 50)[3] > 0).collect();
        assert!(!dragged.is_empty(), "{:?}", (60..100).map(|x| pixel(&e, x, 50)[3]).collect::<Vec<_>>());
        // on an empty frame there is nothing to smudge
        e.go_to_frame(5);
        assert!(!e.stroke_begin(v.apply(Vec2::new(55.0, 50.0)), 1.0));
    }

    /// A stroke past the page keeps what it lays there as far as a quarter of the page past each
    /// edge (the 200 × 100 canvas: 50 left and right, 25 above and below), is cut there and the
    /// page itself is left untouched, through undo and redo; one wholly past that (where the
    /// layer's transform puts it) lays nothing and the notice says so, fading over half a second;
    /// one on the page says nothing.
    #[test]
    fn a_stroke_past_the_page_is_kept_and_one_past_the_layers_area_says_so() {
        let mut e = editor();
        e.set_brush_size_px(10.0);
        let named = |e: &mut Editor| e.take_timed_notice().map(|(t, fade)| (t.into_owned(), fade));
        let line = |e: &mut Editor, y: f32| {
            let v = e.view().to_screen();
            assert!(e.stroke_begin(v.apply(Vec2::new(40.0, y)), 1.0));
            e.stroke_to(v.apply(Vec2::new(160.0, y)), 1.0);
            e.stroke_end();
        };
        let layer = |e: &Editor| e.current_drawing().map(|d| d.layers[0].pixels.clone()).unwrap();
        line(&mut e, -15.0);
        assert_eq!(named(&mut e), None);
        let kept = layer(&e);
        assert_eq!(kept.stroke_area(), tooncraft_engine::geom::IRect::new(-50, -25, 250, 125));
        assert!(kept.pixel_at(100, -15)[3] > 200, "{:?}", kept.pixel_at(100, -15));
        assert!(kept.read_rect(kept.bounds()).iter().all(|&v| v == 0));
        // one along the area's top edge: cut there
        line(&mut e, -24.0);
        assert_eq!(named(&mut e), None);
        let cut = layer(&e);
        assert!(cut.pixel_at(100, -25)[3] > 200, "{:?}", cut.pixel_at(100, -25));
        assert_eq!(cut.pixel_at(100, -26), [0; 4]);
        assert_eq!(cut.content_bounds().y0, -25);
        // undone and done again
        e.undo();
        assert_eq!(layer(&e).pixel_at(100, -25), [0; 4]);
        assert!(layer(&e).pixel_at(100, -15)[3] > 200);
        e.redo();
        assert!(layer(&e).pixel_at(100, -25)[3] > 200);
        // wholly past the area: nothing laid, and told
        line(&mut e, -60.0);
        assert_eq!(named(&mut e), Some((OUTSIDE_LAYER.to_owned(), 0.5)));
        assert_eq!(layer(&e).pixel_at(100, -60), [0; 4]);
        line(&mut e, 50.0);
        assert_eq!(named(&mut e), None);
        assert!(painted(&e));
        // the layer moved 60 to the right: the line (x 40 to 160 on the page) starts past the
        // layer's canvas, within its area, and says nothing; moved 300, it is past the layer's own
        // area but on the page, which is kept wherever the layer lies: laid there and nothing
        // said; past the page's area and the layer's both, the notice is told (for a pen sample
        // whose stamps all lie past them)
        assert!(e.add_drawing_layer());
        let i = e.selected_drawing_layer();
        let moved = |e: &mut Editor, x: f32| {
            if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(i)) {
                l.transform = tooncraft_engine::transform::Transform {
                    position: Vec2::new(x, 0.0),
                    ..tooncraft_engine::transform::Transform::default()
                };
            }
        };
        moved(&mut e, 60.0);
        line(&mut e, 50.0);
        assert_eq!(named(&mut e), None);
        let on = e.current_drawing().map(|d| d.layers[i].pixels.clone()).unwrap();
        assert!(on.pixel_at(-10, 50)[3] > 200, "{:?}", on.pixel_at(-10, 50));
        moved(&mut e, 300.0);
        line(&mut e, 50.0);
        assert_eq!(named(&mut e), None);
        let on = e.current_drawing().map(|d| d.layers[i].pixels.clone()).unwrap();
        // (x 40 to 160 on the page: -260 to -140 in the layer's own pixels)
        assert!(on.pixel_at(-200, 50)[3] > 200, "{:?}", on.pixel_at(-200, 50));
        assert!(on.pixel_at(-143, 50)[3] > 200, "{:?}", on.pixel_at(-143, 50));
        line(&mut e, -60.0);
        assert_eq!(named(&mut e), Some((OUTSIDE_LAYER.to_owned(), crate::chrome::OUTSIDE_NOTICE_FADE)));
        let on = e.current_drawing().map(|d| d.layers[i].pixels.clone()).unwrap();
        assert_eq!(on.pixel_at(-200, -60), [0; 4]);
    }

    /// A tester's video: what was drawn past the page wouldn't erase. The eraser reaches all the
    /// layer keeps past the page (the 200 × 100 canvas: a stroke's part to 50 past its right edge,
    /// a picture dropped farther, anywhere within the layer's reach), from a stroke begun past the
    /// page too, and leaves the rest; undone, it comes back. Passing over nothing out there makes
    /// no tile.
    #[test]
    fn the_eraser_reaches_all_the_layer_keeps_past_the_page() {
        let mut e = editor();
        e.set_brush_size_px(10.0);
        let line = |e: &mut Editor, from: Vec2, to: Vec2| {
            let v = e.view().to_screen();
            assert!(e.stroke_begin(v.apply(from), 1.0));
            for i in 1..=40 {
                e.stroke_to(v.apply(from + (to - from) * (i as f32 / 40.0)), 1.0);
            }
            e.stroke_end();
        };
        let layer = |e: &Editor| e.current_drawing().map(|d| d.layers[0].pixels.clone()).unwrap();
        line(&mut e, Vec2::new(150.0, 50.0), Vec2::new(240.0, 50.0));
        assert!(layer(&e).pixel_at(230, 50)[3] > 200);
        // a picture lying past the stroke area (as a selection dropped there leaves one)
        if let Some(d) = e.current_drawing_mut() {
            d.layers[0].pixels.paste_any(300, 40, 20, 20, &[0, 0, 0, 255].repeat(400));
        }
        assert_eq!(layer(&e).pixel_at(310, 50), [0, 0, 0, 255]);
        e.pick_tool(Tool::Eraser);
        e.set_brush_size_px(10.0);
        // begun past the page, down across the stroke's part there
        line(&mut e, Vec2::new(230.0, 20.0), Vec2::new(230.0, 80.0));
        assert!(layer(&e).pixel_at(230, 50)[3] < 8, "{:?}", layer(&e).pixel_at(230, 50));
        assert!(layer(&e).pixel_at(170, 50)[3] > 200);
        // down across the picture farther out
        line(&mut e, Vec2::new(310.0, 20.0), Vec2::new(310.0, 80.0));
        assert!(layer(&e).pixel_at(310, 50)[3] < 8, "{:?}", layer(&e).pixel_at(310, 50));
        assert_eq!(layer(&e).pixel_at(300, 50), [0, 0, 0, 255]);
        assert_eq!(layer(&e).pixel_at(319, 50), [0, 0, 0, 255]);
        assert!(e.undo());
        assert_eq!(layer(&e).pixel_at(310, 50), [0, 0, 0, 255]);
        // over nothing, farther still: no tile made there
        line(&mut e, Vec2::new(400.0, 0.0), Vec2::new(400.0, 100.0));
        let column = 400 / tooncraft_engine::raster::TILE as i32;
        assert!(layer(&e).beyond_tiles().is_none_or(|b| !b.keys().any(|&(tx, _)| tx == column)));
    }

    #[test]
    fn undo_and_redo_name_the_step_they_took_back_or_took_again() {
        let mut e = editor();
        let named = |e: &mut Editor| e.take_timed_notice().map(|(t, fade)| (t.into_owned(), fade));
        let step = |t: &str| Some((t.to_owned(), crate::chrome::STEP_NOTICE_FADE));
        scribble(&mut e);
        assert!(e.add_drawing_layer());
        e.pick_tool(Tool::Eraser);
        scribble(&mut e);
        assert_eq!(named(&mut e), None, "steps taken show nothing");
        assert!(e.undo());
        assert_eq!(named(&mut e), step("Undone: Erasing"));
        assert!(e.undo());
        assert_eq!(named(&mut e), step("Undone: New Layer"));
        assert!(e.undo());
        assert_eq!(named(&mut e), step("Undone: Stroke"));
        // nothing left: no notice
        assert!(!e.undo());
        assert_eq!(named(&mut e), None);
        assert!(e.redo());
        assert_eq!(named(&mut e), step("Redone: Stroke"));
        assert!(e.redo());
        assert_eq!(named(&mut e), step("Redone: New Layer"));
        // undone again after a redo, the step keeps its name
        assert!(e.undo());
        assert_eq!(named(&mut e), step("Undone: New Layer"));
        assert!(e.redo() && e.redo());
        assert_eq!(named(&mut e), step("Redone: Erasing"));
        assert!(!e.redo());
        assert_eq!(named(&mut e), None);
        // a slider dragged makes one step under the slider's name
        for o in [0.9, 0.7, 0.5] {
            assert!(e.set_drawing_layer_opacity(o));
        }
        assert!(e.undo());
        assert_eq!(named(&mut e), step("Undone: Opacity"));
        assert!(e.undo());
        assert_eq!(named(&mut e), step("Undone: Erasing"));
        // other notices keep their own, longer fade
        e.notice = Some(Cow::Borrowed(vector::OPEN_AREA));
        assert_eq!(named(&mut e), Some((vector::OPEN_AREA.to_owned(), crate::chrome::NOTICE_SECONDS)));
    }
}
