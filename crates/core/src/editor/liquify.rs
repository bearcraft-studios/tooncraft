//! Liquify: the smudge tool's other way of working, on a pixel layer.
//!
//! The Liquify button in the smudge tool's top bar (shown while a pixel layer is selected) turns
//! it on and off. While it is on, strokes of the smudge tool push, twirl, pinch, expand or
//! restore the selected layer instead of smudging it, with Liquify's own size and strength, and a
//! second tap on the tool opens Liquify's popover (the modes, the filter, the intensity, Reset)
//! instead of the brush library.
//!
//! What the strokes do is kept in a session over the layer: a map of offsets that the layer is
//! shown through while the session lasts, each stroke (and Reset) an undo step that takes the map
//! back. The session ends when Liquify is turned off, the tool changes, or another layer or
//! drawing is selected: then those steps are gone and one step draws the layer through the map
//! for good. The pen's places come in stretches (what a frame of the display brings), each cut
//! into pieces and laid, with the symmetry guide's copies, held to the ruler or a guide's line;
//! while the pen rests the twirls, Pinch and Expand keep working, sixty times a second.

use crate::editor::Step;
use tooncraft_engine::brush::Sample;
use tooncraft_engine::geom::{Affine, IRect, Vec2};
use tooncraft_engine::liquify::{
    self, LiquifyBrush, LiquifyFilter, LiquifyMode, MAX_SIZE, MIN_SIZE, OffsetMap, REPEAT_AFTER, REPEAT_EVERY,
};
use tooncraft_engine::project::{DrawingLayer, Id, Project};
use tooncraft_engine::raster::Raster;
use tooncraft_engine::selection::Selection;

use super::effects::{EffectCard, EffectControl, EffectRow, EffectRowKind};
use super::guides::Assist;
use super::{Editor, Snapshot, Tool, open_clip, open_clip_of};

/// Liquify's size slider at first: 180 pixels of its 1 … 512.
pub const DEFAULT_SIZE_SLIDER: f32 = (liquify::DEFAULT_SIZE - MIN_SIZE) / (MAX_SIZE - MIN_SIZE);

/// The popover's card of settings under the modes (its id among the cards).
pub const LIQUIFY_CARD: u64 = u64::MAX - 9;

/// At most this many repeats are caught up in one frame (a frame late by more is let go).
const MOST_REPEATS: u32 = 6;

/// The layer a session works on: where it is (the scene, by its clip's id, or the symbol clip
/// open), its row, its drawing and itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LiquifyTarget {
    scene: Id,
    symbol: Option<Id>,
    row: Id,
    drawing: Id,
    layer: Id,
}

/// A session over one layer: the offsets laid so far, the pixels they may have moved, the
/// intensity they are shown at, the selection's mask, and the layer as shown through them.
#[derive(Clone, Debug)]
pub(crate) struct LiquifySession {
    id: u64,
    target: LiquifyTarget,
    map: OffsetMap,
    region: IRect,
    intensity: f32,
    /// The selection the mask was made from, and the mask (over the layer's pixels).
    selection: Option<Selection>,
    mask: Option<Raster>,
    /// The layer drawn through the map, and whether it must be drawn again whole.
    preview: Option<Raster>,
    stale: bool,
}

/// The session's layer drawn through its map again, away from the session (a whole layer
/// resampled): what it is drawn from, and the picture once drawn.
#[derive(Debug)]
pub(crate) struct LiquifyWork {
    session: u64,
    source: Raster,
    map: OffsetMap,
    region: IRect,
    intensity: f32,
    filter: LiquifyFilter,
    mask: Option<Raster>,
    preview: Option<Raster>,
}

impl LiquifyWork {
    pub(super) fn run(&mut self) {
        let mut preview = self.source.clone();
        liquify::resample(
            &self.source,
            &self.map,
            self.region,
            self.intensity,
            self.filter,
            self.mask.as_ref(),
            &mut preview,
        );
        self.preview = Some(preview);
    }
}

/// A Liquify stroke under way.
#[derive(Clone, Debug)]
struct LiquifyPress {
    /// The editor before the stroke: its undo step.
    before: Snapshot,
    /// The canvas into the layer's pixels, and the symmetry guide's copies there.
    back: Affine,
    copies: Vec<Affine>,
    brush: LiquifyBrush,
    /// Where the last stretch ended (the layer's pixels) and the pressure there; none before the
    /// first place.
    last: Option<(Vec2, f32)>,
    /// The pen's latest place not laid yet, and the pen's time the stretch began (none: each
    /// place a stretch of its own).
    pending: Option<(Vec2, f32)>,
    since: Option<f64>,
    /// How many places the stretch waiting is of.
    unlaid: usize,
    /// When the pen last brought a place, and when the next repeat is due (the editor's clock).
    real: f64,
    next_repeat: f64,
    /// Held to the ruler or a guide's line.
    assist: Option<Assist>,
    /// What the stroke may have changed, and how many pieces it has laid.
    changed: IRect,
    laid: u64,
}

/// Liquify's settings, its session and its stroke.
#[derive(Clone, Debug)]
pub(crate) struct LiquifyState {
    pub(crate) on: bool,
    pub(crate) mode: LiquifyMode,
    pub(crate) filter: LiquifyFilter,
    /// Its own size and strength sliders (0..1).
    pub(crate) size: f32,
    pub(crate) strength: f32,
    session: Option<LiquifySession>,
    press: Option<LiquifyPress>,
    next_id: u64,
    /// The editor's clock (seconds), as the pointer and the frames bring it.
    pub(super) now: f64,
}

impl Default for LiquifyState {
    fn default() -> LiquifyState {
        LiquifyState {
            on: false,
            mode: LiquifyMode::Push,
            filter: LiquifyFilter::Bilinear,
            size: DEFAULT_SIZE_SLIDER,
            strength: 1.0,
            session: None,
            press: None,
            next_id: 1,
            now: 0.0,
        }
    }
}

/// What an undo step keeps of Liquify: the session it was taken in and its map then.
pub(crate) type LiquifySnapshot = Option<(u64, OffsetMap)>;

/// One of the popover's mode rows.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LiquifyModeRow {
    /// The mode's number (0 Push … 5 Reconstruct).
    pub mode: u32,
    pub label: String,
    pub icon: crate::icons::Icon,
    pub chosen: bool,
}

/// Whether `control` is one of the Liquify popover's.
pub(crate) fn is_liquify_control(control: EffectControl) -> bool {
    matches!(control, EffectControl::LiquifyFilter | EffectControl::LiquifyIntensity | EffectControl::LiquifyReset)
}

/// The icon of mode `mode`.
pub fn mode_icon(mode: LiquifyMode) -> crate::icons::Icon {
    use crate::icons::Icon;
    match mode {
        LiquifyMode::Push => Icon::LiquifyPush,
        LiquifyMode::TwirlRight => Icon::LiquifyTwirlRight,
        LiquifyMode::TwirlLeft => Icon::LiquifyTwirlLeft,
        LiquifyMode::Pinch => Icon::LiquifyPinch,
        LiquifyMode::Expand => Icon::LiquifyExpand,
        LiquifyMode::Reconstruct => Icon::LiquifyReconstruct,
    }
}

/// Where the scene of `t` is in the list now: a scene moved, duplicated or deleted before it
/// changes its place while the session lasts. (A symbol clip is found by its own id.)
fn scene_of(project: &Project, t: &LiquifyTarget) -> Option<usize> {
    match t.symbol {
        Some(_) => Some(0),
        None => project.scenes.iter().position(|c| c.id == t.scene),
    }
}

fn target_layer<'a>(project: &'a Project, t: &LiquifyTarget) -> Option<&'a DrawingLayer> {
    open_clip_of(project, scene_of(project, t)?, t.symbol)?
        .layers
        .iter()
        .find(|r| r.id == t.row)?
        .drawings
        .iter()
        .find(|d| d.id == t.drawing)?
        .layers
        .iter()
        .find(|l| l.id == t.layer)
}

fn target_layer_mut<'a>(project: &'a mut Project, t: &LiquifyTarget) -> Option<&'a mut DrawingLayer> {
    let scene = scene_of(project, t)?;
    open_clip(project, scene, t.symbol)?
        .layers
        .iter_mut()
        .find(|r| r.id == t.row)?
        .drawings
        .iter_mut()
        .find(|d| d.id == t.drawing)?
        .layers
        .iter_mut()
        .find(|l| l.id == t.layer)
}

impl Editor {
    // ---- the button and the settings ----

    /// Whether the smudge tool shows its Liquify button: a pixel layer is selected.
    pub fn liquify_shown(&self) -> bool {
        self.tool == Tool::Smudge
            && self
                .current_drawing()
                .and_then(|d| d.layers.get(self.selected_drawing_layer()))
                .is_some_and(|l| l.is_pixel())
    }

    /// Whether the Liquify button is lit (Liquify is on, whatever is selected).
    pub fn liquify_on(&self) -> bool {
        self.lq.on
    }

    /// Whether the smudge tool liquifies now: Liquify is on and a pixel layer is selected.
    pub fn liquify_active(&self) -> bool {
        self.lq.on && self.liquify_shown()
    }

    /// The Liquify button: turns Liquify on or off (a session running ends, its work kept).
    pub fn toggle_liquify(&mut self) -> bool {
        if self.tool != Tool::Smudge {
            return false;
        }
        self.liquify_stroke_end();
        self.liquify_end();
        self.lq.on = !self.lq.on;
        self.liquify_settle();
        self.changed();
        true
    }

    pub fn liquify_mode(&self) -> LiquifyMode {
        self.lq.mode
    }

    /// Picks a mode (the session goes on).
    pub fn set_liquify_mode(&mut self, mode: LiquifyMode) {
        if self.lq.mode != mode {
            self.lq.mode = mode;
            self.changed();
        }
    }

    pub fn liquify_filter(&self) -> LiquifyFilter {
        self.lq.filter
    }

    /// Picks the filter: the layer is shown through it at once.
    pub fn set_liquify_filter(&mut self, filter: LiquifyFilter) {
        if self.lq.filter != filter {
            self.lq.filter = filter;
            if let Some(s) = self.lq.session.as_mut() {
                s.stale = true;
            }
            self.changed();
        }
    }

    /// The session's intensity (0..1; 1 with none running).
    pub fn liquify_intensity(&self) -> f32 {
        self.lq.session.as_ref().map_or(1.0, |s| s.intensity)
    }

    /// Sets the session's intensity: the layer is shown through the map that much.
    pub fn set_liquify_intensity(&mut self, v: f32) -> bool {
        self.liquify_settle();
        let Some(s) = self.lq.session.as_mut() else { return false };
        let v = if v.is_finite() { v.clamp(0.0, 1.0) } else { return false };
        if s.intensity == v {
            return false;
        }
        s.intensity = v;
        s.stale = true;
        self.changed();
        true
    }

    /// Reset: every offset of the session back to nothing (an undo step).
    pub fn liquify_reset(&mut self) -> bool {
        self.liquify_settle();
        if self.lq.press.is_some() || self.lq.session.as_ref().is_none_or(|s| s.map.is_identity()) {
            return false;
        }
        let mut before = self.snapshot();
        before.liquify_step = true;
        if let Some(s) = self.lq.session.as_mut() {
            s.map.clear();
            s.stale = true;
        }
        self.record_step(Step::LiquifyReset, before);
        self.merging = None;
        self.changed();
        true
    }

    /// Liquify's size in pixels of the layer: whole pixels from 1 to 512 along its slider.
    pub fn liquify_size_px(&self) -> f32 {
        (MIN_SIZE + (MAX_SIZE - MIN_SIZE) * self.lq.size.clamp(0.0, 1.0)).round()
    }

    /// The size slider's place that gives `px` pixels.
    pub(crate) fn liquify_slider_for_px(&self, px: f32) -> f32 {
        ((px - MIN_SIZE) / (MAX_SIZE - MIN_SIZE)).clamp(0.0, 1.0)
    }

    /// The popover's mode rows.
    pub fn liquify_modes(&self) -> Vec<LiquifyModeRow> {
        LiquifyMode::ALL
            .iter()
            .map(|m| LiquifyModeRow {
                mode: m.raw(),
                label: m.label().to_owned(),
                icon: mode_icon(*m),
                chosen: *m == self.lq.mode,
            })
            .collect()
    }

    /// The popover's card under the modes: Filter, Intensity and Reset.
    pub fn liquify_card(&self) -> EffectCard {
        let intensity = self.liquify_intensity();
        let row = |control, label: &str, kind, height| EffectRow { control, label: label.to_owned(), kind, height };
        let theme = crate::chrome::theme_of(self.light);
        EffectCard {
            id: LIQUIFY_CARD,
            title: String::new(),
            rows: vec![
                row(
                    EffectControl::LiquifyFilter,
                    "Filter",
                    EffectRowKind::Choice {
                        options: LiquifyFilter::ALL.iter().map(|f| f.label().to_owned()).collect(),
                        chosen: self.lq.filter.raw(),
                    },
                    47.0,
                ),
                row(
                    EffectControl::LiquifyIntensity,
                    "Intensity",
                    EffectRowKind::Slider {
                        value: intensity,
                        min: 0.0,
                        max: 1.0,
                        text: format!("{}%", (intensity * 100.0).round()),
                        bipolar: false,
                        unit: crate::chrome::slider::ValueUnit::Percent,
                    },
                    63.0,
                ),
                row(
                    EffectControl::LiquifyReset,
                    "Reset",
                    EffectRowKind::Button {
                        fill: crate::chrome::over(theme.foreground, 0.2, theme.background3),
                        ink: crate::chrome::over(theme.foreground, 0.9, theme.background3),
                    },
                    50.0,
                ),
            ],
        }
    }

    pub(super) fn set_liquify_number(&mut self, control: EffectControl, value: f32) -> bool {
        control == EffectControl::LiquifyIntensity && self.set_liquify_intensity(value)
    }

    pub(super) fn choose_liquify_option(&mut self, control: EffectControl, index: usize) -> bool {
        if control != EffectControl::LiquifyFilter {
            return false;
        }
        let Some(f) = LiquifyFilter::ALL.get(index).copied() else { return false };
        let changed = f != self.lq.filter;
        self.set_liquify_filter(f);
        changed
    }

    pub(super) fn press_liquify_button(&mut self, control: EffectControl) -> bool {
        control == EffectControl::LiquifyReset && self.liquify_reset()
    }

    /// The settings kept between runs.
    pub(crate) fn liquify_prefs(&self) -> crate::settings::LiquifyPrefs {
        crate::settings::LiquifyPrefs {
            on: self.lq.on,
            mode: self.lq.mode.raw(),
            filter: self.lq.filter.raw(),
            size: self.lq.size,
            strength: self.lq.strength,
        }
    }

    pub(crate) fn set_liquify_prefs(&mut self, p: &crate::settings::LiquifyPrefs) {
        self.lq.on = p.on;
        self.lq.mode = LiquifyMode::from_raw(p.mode);
        self.lq.filter = LiquifyFilter::from_raw(p.filter);
        self.lq.size = if p.size.is_finite() { p.size.clamp(0.0, 1.0) } else { DEFAULT_SIZE_SLIDER };
        self.lq.strength = if p.strength.is_finite() { p.strength.clamp(0.0, 1.0) } else { 1.0 };
    }

    // ---- the session ----

    /// The layer Liquify works on now: the selected pixel layer while the smudge tool liquifies.
    fn liquify_target(&self) -> Option<LiquifyTarget> {
        if !self.liquify_active() {
            return None;
        }
        let row = self.clip()?.layers.get(self.layer)?;
        let d = self.current_drawing()?;
        let l = d.layers.get(self.selected_drawing_layer())?;
        let scene = self.project.scenes.get(self.scene)?.id;
        Some(LiquifyTarget { scene, symbol: self.open_symbol(), row: row.id, drawing: d.id, layer: l.id })
    }

    /// Ends a session whose layer is no longer the one Liquify works on (its work kept), and
    /// starts one when Liquify works on a layer without one.
    pub(crate) fn liquify_settle(&mut self) {
        let want = self.liquify_target();
        if self.lq.session.as_ref().is_some_and(|s| Some(s.target) != want) {
            self.liquify_stroke_end();
            self.liquify_end();
        }
        let Some(target) = want else { return };
        if self.lq.session.is_none() {
            let Some(l) = target_layer(&self.project, &target) else { return };
            let map = OffsetMap::new(l.pixels.width(), l.pixels.height());
            let id = self.lq.next_id;
            self.lq.next_id = self.lq.next_id.wrapping_add(1);
            self.lq.session = Some(LiquifySession {
                id,
                target,
                map,
                region: IRect::EMPTY,
                intensity: 1.0,
                selection: None,
                mask: None,
                preview: None,
                stale: true,
            });
        }
        // the selection's mask follows the selection
        let area = self.sel.area.clone();
        if self.lq.session.as_ref().is_some_and(|s| s.selection != area) {
            let mask = self.layer_mask(self.selected_drawing_layer());
            if let Some(s) = self.lq.session.as_mut() {
                s.selection = area;
                s.mask = mask;
                s.stale = true;
            }
        }
    }

    /// Ends a Liquify stroke and session now, their work kept (the project is about to be left
    /// or exported).
    pub fn liquify_finish(&mut self) {
        self.liquify_stroke_end();
        self.liquify_end();
    }

    /// Lets a session and its stroke go without keeping anything (another project opens).
    pub(super) fn liquify_drop(&mut self) {
        self.lq.press = None;
        self.lq.session = None;
    }

    /// Whether a Liquify session is running.
    pub fn liquify_running(&self) -> bool {
        self.lq.session.is_some()
    }

    /// Ends the session: its stroke steps are gone from undo and redo, and (when the map moves
    /// anything at its intensity) one step draws the layer through it for good.
    pub(crate) fn liquify_end(&mut self) {
        self.lq.press = None;
        let Some(s) = self.lq.session.take() else { return };
        self.history.retain(|snap| !snap.liquify_step);
        self.history.for_each_mut(|snap| snap.liquify = None);
        if s.intensity <= 0.0 || s.region.is_empty() || s.map.is_identity() {
            self.changed();
            return;
        }
        let before = self.snapshot();
        let filter = self.lq.filter;
        let Some(layer) = target_layer_mut(&mut self.project, &s.target).filter(|l| l.is_pixel()) else {
            self.changed();
            return;
        };
        let source = layer.pixels.clone();
        liquify::resample(&source, &s.map, s.region, s.intensity, filter, s.mask.as_ref(), &mut layer.pixels);
        if layer.pixels == source {
            self.changed();
            return;
        }
        layer.settle_pivot();
        let open_scene = self.project.scenes.get(self.scene).map(|c| c.id);
        if open_scene == Some(s.target.scene) && s.target.symbol == self.open_symbol() {
            self.recentre_holders(s.target.layer);
        }
        self.record_step(Step::Liquify, before);
        self.forget_symbol_pictures();
        self.merging = None;
        self.changed();
    }

    /// Whether a session's map moves anything of its layer.
    pub(super) fn liquify_moves(&self) -> bool {
        self.lq.session.as_ref().is_some_and(|s| s.intensity > 0.0 && !s.region.is_empty() && !s.map.is_identity())
    }

    /// Draws the session's layer through its map in the project, the session left as it is (for a
    /// save while it goes on: see [`Editor::project_to_keep`]).
    pub(super) fn land_liquify(&mut self) {
        let filter = self.lq.filter;
        let Some(s) = self.lq.session.as_ref() else { return };
        let Some(layer) = target_layer_mut(&mut self.project, &s.target).filter(|l| l.is_pixel()) else { return };
        // the picture shown is it, where it is up to date
        if let Some(shown) = s.preview.as_ref().filter(|_| !s.stale) {
            layer.pixels = shown.clone();
        } else {
            let source = layer.pixels.clone();
            liquify::resample(&source, &s.map, s.region, s.intensity, filter, s.mask.as_ref(), &mut layer.pixels);
        }
        layer.settle_pivot();
        let id = s.target.layer;
        self.recentre_holders(id);
    }

    /// The session's map as an undo step keeps it.
    pub(super) fn liquify_snapshot(&self) -> LiquifySnapshot {
        self.lq.session.as_ref().map(|s| (s.id, s.map.clone()))
    }

    /// An undo step coming back: its map, when it was taken in this session; the layer is shown
    /// again whole either way (its pixels may have changed).
    pub(super) fn liquify_restore(&mut self, kept: LiquifySnapshot) {
        let Some(s) = self.lq.session.as_mut() else { return };
        if let Some((id, map)) = kept
            && id == s.id
        {
            s.map = map;
        }
        s.stale = true;
    }

    /// The layer shown through the map for layer `id`, while a session works on it.
    pub(super) fn liquify_preview(&self, id: Id) -> Option<&Raster> {
        self.lq.session.as_ref().filter(|s| s.target.layer == id).and_then(|s| s.preview.as_ref())
    }

    /// What drawing the session's layer through its map again takes, when it must be (see
    /// [`LiquifyWork`]): quick, for while the session is held.
    pub(super) fn liquify_work(&self) -> Option<LiquifyWork> {
        let s = self.lq.session.as_ref().filter(|s| s.stale || s.preview.is_none())?;
        let source = target_layer(&self.project, &s.target)?;
        Some(LiquifyWork {
            session: s.id,
            source: source.pixels.clone(),
            map: s.map.clone(),
            region: s.region,
            intensity: s.intensity,
            filter: self.lq.filter,
            mask: s.mask.clone(),
            preview: None,
        })
    }

    /// Takes the layer `work` drew through the map: the session's to show, and up to date when
    /// the session, its layer and its map are as they were when the work was taken (else it is
    /// drawn again next time). Whether nothing was left to draw again.
    pub(super) fn liquify_take(&mut self, work: LiquifyWork) -> bool {
        let filter = self.lq.filter;
        let Some(s) = self.lq.session.as_mut().filter(|s| s.id == work.session) else { return true };
        let Some(preview) = work.preview else { return false };
        let same = target_layer(&self.project, &s.target).is_some_and(|l| l.pixels.shares_all(&work.source))
            && s.map == work.map
            && s.region == work.region
            && s.intensity == work.intensity
            && filter == work.filter
            && s.mask == work.mask;
        s.preview = Some(preview);
        if same {
            s.stale = false;
        }
        same
    }

    /// Whether the session's layer waits to be drawn through its map again.
    pub(super) fn liquify_stale(&self) -> bool {
        self.lq.session.as_ref().is_some_and(|s| s.stale || s.preview.is_none())
    }

    /// Draws the session's layer through its map again where it must be.
    pub(super) fn liquify_update_preview(&mut self) {
        self.liquify_settle();
        let filter = self.lq.filter;
        let Some(s) = self.lq.session.as_mut().filter(|s| s.stale || s.preview.is_none()) else { return };
        let Some(source) = target_layer(&self.project, &s.target) else { return };
        let mut preview = source.pixels.clone();
        liquify::resample(&source.pixels, &s.map, s.region, s.intensity, filter, s.mask.as_ref(), &mut preview);
        s.preview = Some(preview);
        s.stale = false;
    }

    // ---- strokes ----

    /// Whether a Liquify stroke is under way.
    pub(super) fn liquify_pressing(&self) -> bool {
        self.lq.press.is_some()
    }

    /// The editor's clock now (seconds): when the pen's places come and the frames show.
    pub fn set_now(&mut self, now: f64) {
        if now.is_finite() {
            self.lq.now = now;
        }
    }

    /// A Liquify stroke starts at screen point `at`. False when the layer can't take it (its row
    /// or itself hidden or locked).
    pub(super) fn liquify_begin(&mut self, at: Vec2, pressure: f32) -> bool {
        self.liquify_settle();
        let k = self.selected_drawing_layer();
        let Some(row) = self.clip().and_then(|c| c.layers.get(self.layer)) else { return false };
        let Some(layer) = self.current_drawing().and_then(|d| d.layers.get(k)) else { return false };
        if !row.visible || row.locked || !layer.visible || layer.locked || self.lq.session.is_none() {
            return false;
        }
        let world = self.drawing_layer_world(k).unwrap_or(Affine::IDENTITY);
        let Some(back) = world.inverse() else { return false };
        // on a canvas mirrored one way the twirls trade places, to turn as they say on the screen
        let mode = if self.flip.0 != self.flip.1 { self.lq.mode.mirrored() } else { self.lq.mode };
        let brush = LiquifyBrush { mode, size: self.liquify_size_px(), strength: self.lq.strength };
        let copies = self.symmetry_copies(back);
        let assist = self.liquify_assist(back);
        let before = self.snapshot();
        let now = self.lq.now;
        self.lq.press = Some(LiquifyPress {
            before,
            back,
            copies,
            brush,
            last: None,
            pending: None,
            since: None,
            unlaid: 0,
            real: now,
            next_repeat: now + REPEAT_EVERY,
            assist,
            changed: IRect::EMPTY,
            laid: 0,
        });
        self.liquify_to(at, pressure);
        true
    }

    /// The stroke goes on to screen point `at`.
    pub(super) fn liquify_to(&mut self, at: Vec2, pressure: f32) {
        let Some(p) = self.view.screen_to_canvas(at) else { return };
        let sample = Sample::new(p.x, p.y, pressure);
        let Some(press) = self.lq.press.as_mut() else { return };
        press.real = self.lq.now;
        let samples = match press.assist.as_mut() {
            Some(a) => a.take(sample),
            None => vec![sample],
        };
        for s in samples {
            self.liquify_place(Vec2::new(s.x, s.y), s.pressure);
        }
    }

    /// One place of the pen (canvas pixels): the stretch's end so far (the first also its
    /// start); a stretch is laid once the pen's time has gone a frame on (at once without times).
    fn liquify_place(&mut self, canvas: Vec2, pressure: f32) {
        let time = self.pen_time;
        let Some(press) = self.lq.press.as_mut() else { return };
        let q = press.back.apply(canvas);
        let pressure = if pressure.is_finite() { pressure.clamp(0.0, 1.0) } else { 1.0 };
        // the first stretch starts where the stroke does (a tap lays it at one place)
        if press.last.is_none() {
            press.last = Some((q, pressure));
            press.since = time;
        }
        press.pending = Some((q, pressure));
        press.unlaid += 1;
        let due = match (press.since, time) {
            (Some(since), Some(t)) => t - since >= REPEAT_EVERY - 1e-6,
            _ => true,
        };
        if due {
            press.since = time;
            self.liquify_flush();
        }
    }

    /// How many of the pen's last places are still to be laid: the stretch waiting for its frame's
    /// time, and those waiting for a guide's line to be chosen (see `Editor::samples_unlaid`).
    pub(super) fn liquify_unlaid(&self) -> usize {
        self.lq.press.as_ref().map_or(0, |p| p.unlaid + p.assist.as_ref().map_or(0, Assist::samples_waiting))
    }

    /// Lays the stretch waiting, if any.
    fn liquify_flush(&mut self) {
        let Some(press) = self.lq.press.as_mut() else { return };
        press.unlaid = 0;
        let Some(end) = press.pending.take() else { return };
        let Some(start) = press.last.replace(end) else { return };
        self.liquify_lay(start, end);
    }

    /// Lays the stretch from `a` to `b` (pixels of the layer, with their pressures): its pieces,
    /// each with the symmetry guide's copies first, and shows the layer through the map there.
    fn liquify_lay(&mut self, (a, pa): (Vec2, f32), (b, pb): (Vec2, f32)) {
        let filter = self.lq.filter;
        let Some(press) = self.lq.press.as_mut() else { return };
        let Some(s) = self.lq.session.as_mut() else { return };
        let Some(source) = target_layer(&self.project, &s.target) else { return };
        let brush = press.brush;
        let mut changed = IRect::EMPTY;
        for piece in liquify::pieces(a, b, pa, pb, brush.size) {
            for m in press.copies.iter().copied().chain(std::iter::once(Affine::IDENTITY)) {
                let copy = liquify::Piece { a: m.apply(piece.a), b: m.apply(piece.b), ..piece };
                let rect = s.map.lay(&copy, &brush, s.mask.as_ref());
                if rect.is_empty() {
                    continue;
                }
                changed = changed.union(rect);
                if !s.stale
                    && let Some(preview) = s.preview.as_mut()
                {
                    liquify::resample(&source.pixels, &s.map, rect, s.intensity, filter, s.mask.as_ref(), preview);
                }
            }
        }
        if changed.is_empty() {
            return;
        }
        s.region = s.region.union(changed);
        press.changed = press.changed.union(changed);
        press.laid += 1;
        self.changed();
    }

    /// The stroke ends: what the pen brought last is laid, and the stroke becomes an undo step.
    pub(super) fn liquify_stroke_end(&mut self) {
        if self.lq.press.is_none() {
            return;
        }
        let waiting = self.lq.press.as_mut().and_then(|p| p.assist.as_mut()).map(Assist::flush).unwrap_or_default();
        for s in waiting {
            self.liquify_place(Vec2::new(s.x, s.y), s.pressure);
        }
        self.liquify_flush();
        let Some(press) = self.lq.press.take() else { return };
        if press.changed.is_empty() {
            return;
        }
        let mut before = press.before;
        before.liquify_step = true;
        self.record_step(Step::Liquify, before);
        self.merging = None;
        self.changed();
    }

    /// The stroke is called off: the map as it was before it.
    pub(super) fn liquify_cancel(&mut self) {
        let Some(press) = self.lq.press.take() else { return };
        if !press.changed.is_empty() {
            self.liquify_restore(press.before.liquify);
            self.changed();
        }
    }

    /// The frame shows at the editor's clock `now`: what the pen brought this frame is laid, and
    /// while the pen rests the twirls, Pinch and Expand go on, sixty times a second. True when
    /// anything changed.
    pub(super) fn liquify_tick(&mut self, now: f64) -> bool {
        self.set_now(now);
        let Some(press) = self.lq.press.as_ref() else { return false };
        let had = press.laid;
        // a frame has gone: the stretch the pen brought in it is laid
        if press.pending.is_some() {
            if let Some(p) = self.lq.press.as_mut() {
                p.since = self.pen_time;
            }
            self.liquify_flush();
        }
        let mut repeats = 0;
        while let Some(press) = self.lq.press.as_mut()
            && press.next_repeat <= now
        {
            let due = press.next_repeat - press.real > REPEAT_AFTER && press.brush.mode.repeats();
            press.next_repeat += REPEAT_EVERY;
            if due && let Some(at) = press.last {
                self.liquify_lay(at, at);
            }
            repeats += 1;
            if repeats >= MOST_REPEATS {
                if let Some(press) = self.lq.press.as_mut() {
                    press.next_repeat = now + REPEAT_EVERY;
                }
                break;
            }
        }
        self.lq.press.as_ref().is_some_and(|p| p.laid != had)
    }

    /// Whether the frames should keep coming for Liquify (a stroke is under way).
    pub fn liquify_wants_frames(&self) -> bool {
        self.lq.press.is_some()
    }
}

#[cfg(test)]
mod tests;
