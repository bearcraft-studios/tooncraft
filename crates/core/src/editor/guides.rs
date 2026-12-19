//! The drawing guides and the ruler in the editor: the menu's Enable / Disable Guides and Ruler
//! and Edit Guides (the Properties column's page with Cancel and Done), the guide's and the ruler's
//! lines over the canvas, their handles while the page is open (and the ruler's band, dragged to
//! move it), and the help they give strokes (the ruler's hold, Drawing Assist, the symmetry's
//! copies). None of it is an undo step.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};

use tooncraft_engine::brush::{Dab, Sample};
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::geom::{Affine, Vec2};
use tooncraft_engine::guides::assist::{self, Constraint};
use tooncraft_engine::guides::lines::{self, Rect};
use tooncraft_engine::guides::shapes::{self, turned};
use tooncraft_engine::guides::{GuideKind, GuideSettings, Guides, PerspectiveMode, RulerKind, SymmetryMode, symmetry};

use super::Editor;
use super::effects::{EffectCard, EffectControl, EffectRow, EffectRowKind, Format, button, colour, row, slider};

/// The Edit Guides page's cards' id (they belong to no layer).
pub const GUIDES_CARD: u64 = u64::MAX - 7;
/// The guides' lines' widths on the screen (interface units): the grids', the rings' and the
/// stems' 1, the perspective's, the horizon's and the symmetry's axes' 2; the ruler's edge lines'.
pub const THIN_LINE: f32 = 1.0;
pub const THICK_LINE: f32 = 2.0;
pub const RULER_EDGE: f32 = 0.5;
/// Lines of a family closer together than this on the screen (interface units) aren't drawn.
pub const LEAST_SPACING: f32 = 2.0;
/// A handle's look (16 pt across, its ring 1.75 pt, the light disc 10 pt) and its touch area (a
/// square 40 pt across).
pub const HANDLE_OUTER: f32 = 16.0;
pub const HANDLE_INNER: f32 = 10.0;
pub const HANDLE_RING_WIDTH: f32 = 1.75;
pub const HANDLE_BACK: u32 = 0x181818;
pub const HANDLE_RING: u32 = 0x979797;
pub const HANDLE_FILL: u32 = 0xF0F0F0;
pub const HANDLE_REACH: f32 = 20.0;
/// The grids' and the symmetry's turning handle's distance from the origin on the screen.
pub const ROTATION_HANDLE: f32 = 200.0;
/// The shapes' turning handle below their middle, in their heights; the ruler's in its band
/// width (a line) or its height.
pub const SHAPE_ROTATION: f32 = 0.7;
pub const RULER_ROTATION: f32 = 0.9;
/// Handle Snapping: points pull to the page's edges and middle lines within this distance on the
/// screen, a width and height within twice it become one, guides turn to every eighth of a turn
/// within the first angle and the ruler within the second.
pub const SNAP_REACH: f32 = 8.0;
pub const GUIDE_TURN_SNAP: f32 = PI / 100.0;
pub const RULER_TURN_SNAP: f32 = PI / 50.0;
/// The ruler's band is taken to move it this far in from its edges (interface units).
pub const RULER_BODY_MARGIN: f32 = 20.0;
/// Two fingers on the ruler's band turn it to every eighth of a turn within this angle (whatever
/// Handle Snapping says).
pub const RULER_PINCH_SNAP: f32 = PI / 100.0;
/// The ruler's band shows edge lines up to this width on the screen, then ticks: from each width,
/// one every so many of its units, so long (in band widths) from each edge.
pub const RULER_EDGES_UP_TO: f32 = 25.0;
pub const RULER_TICKS: [(f32, f32, f32); 3] = [(25.0, 40.0, 0.24), (50.0, 20.0, 0.14), (100.0, 10.0, 0.08)];
/// The ruler's ticks' grey.
pub const TICK_GREY: f32 = 0.3;
/// Perspective: the fan lines fade out within this distance of the horizon, the third point's
/// fade to a fifth within this distance of it (interface units).
pub const HORIZON_FADE: f32 = 200.0;
pub const THIRD_POINT_FADE: f32 = 50.0;

/// The guides' state in the editor beyond the project's: the guides when the Edit Guides page
/// opened (for Cancel), a handle held, and the hold the stroke under way keeps.
#[derive(Clone, Debug, Default)]
pub(crate) struct GuideEdit {
    before: Option<Option<Guides>>,
    press: Option<HandlePress>,
    pub(super) assist: Option<Assist>,
    pinch: Option<RulerPinch>,
}

/// Two fingers moving and turning the ruler: the guides as they began, and the fingers' middle and
/// the way from the first to the second then (on the canvas).
#[derive(Clone, Debug)]
struct RulerPinch {
    from: Guides,
    middle: Vec2,
    angle: f32,
}

/// What a press on the guides moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Handle {
    Origin,
    Point2,
    Point3,
    Rotation,
    Right,
    Top,
    RulerRight,
    RulerTop,
    RulerRotation,
    /// The ruler's band itself (dragged to move the ruler).
    RulerBody,
}

#[derive(Clone, Debug)]
struct HandlePress {
    handle: Handle,
    from: Guides,
    at: Vec2,
}

/// The editor menu's guide rows' words: Enable or Disable Guides, Enable or Disable Ruler.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct GuideMenu {
    pub guides: String,
    pub ruler: String,
}

/// A line or outline the guides draw over the canvas, interface units: its points (`[x, y]`
/// each, joined in order, back to the first when `closed`), colour (straight alpha) and width.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct GuidePath {
    pub points: Vec<f32>,
    pub closed: bool,
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
    pub width: f32,
}

/// A filled shape the ruler draws (its band, or its ellipse or rectangle), interface units.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct GuideFill {
    pub points: Vec<f32>,
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

/// A handle the guides are moved by, interface units: where it is and whether it is held.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct GuideHandle {
    pub x: f32,
    pub y: f32,
    pub held: bool,
}

/// What the canvas shows of the guide and the ruler: the guide's lines, the ruler's fills and its
/// lines over them, and the handles over all. A handle is a dark disc `handle_outer` across
/// (`handle_back`) edged by a ring `handle_ring_width` wide (`handle_ring`) just inside it, with a
/// light disc `handle_inner` across (`handle_fill`) in its middle (colours `0xRRGGBB`).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct GuideOverlay {
    pub paths: Vec<GuidePath>,
    pub fills: Vec<GuideFill>,
    pub ruler_paths: Vec<GuidePath>,
    pub handles: Vec<GuideHandle>,
    pub handle_outer: f32,
    pub handle_inner: f32,
    pub handle_ring_width: f32,
    pub handle_back: u32,
    pub handle_ring: u32,
    pub handle_fill: u32,
}

/// The Edit Guides page's frame below the Properties title (interface units from the column's
/// top left): Cancel (the theme's `disabled` fill) and Done (`accent2`) side by side, their labels
/// in `button_text`, then the cards.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct GuidePageLooks {
    pub button_top: f32,
    pub button_height: f32,
    pub button_inset: f32,
    pub button_gap: f32,
    pub button_radius: f32,
    pub label_size: f32,
    pub cards_top: f32,
}

/// The Edit Guides page's frame (measured: buttons 137 × 34 at 8.5 in, 9 apart, the first card 100
/// below the column's top).
#[uniffi::export]
pub fn guide_page_looks() -> GuidePageLooks {
    GuidePageLooks {
        button_top: 50.0,
        button_height: 34.0,
        button_inset: 8.5,
        button_gap: 9.0,
        button_radius: 8.0,
        label_size: 17.0,
        cards_top: 100.0,
    }
}

pub(crate) fn is_guide_control(control: EffectControl) -> bool {
    use EffectControl as C;
    matches!(
        control,
        C::GuidesEnabled
            | C::GuideType
            | C::GuideSize
            | C::GuideOpacity
            | C::GuideColour
            | C::GuideColour2
            | C::GuideColour3
            | C::GuidePerspectiveMode
            | C::GuideSymmetryMode
            | C::GuideRotationalSymmetry
            | C::GuideAssist
            | C::RulerEnabled
            | C::RulerType
            | C::RulerColour
            | C::GuideHandleSnapping
            | C::GuideReset
    )
}

pub(super) const RULER_SLOT: usize = 3;

/// The well a colour control opens: the chosen guide's three, then the ruler's.
pub(crate) fn colour_slot(control: EffectControl) -> Option<usize> {
    match control {
        EffectControl::GuideColour => Some(0),
        EffectControl::GuideColour2 => Some(1),
        EffectControl::GuideColour3 => Some(2),
        EffectControl::RulerColour => Some(RULER_SLOT),
        _ => None,
    }
}

fn choice(control: EffectControl, label: &str, options: Vec<&str>, chosen: usize) -> EffectRow {
    let options = options.into_iter().map(str::to_owned).collect();
    row(control, label, EffectRowKind::Choice { options, chosen: chosen as u32 })
}

impl Editor {
    /// The project's guides (as a new project has them when it has none yet).
    pub fn guides(&self) -> Guides {
        self.project.guides.clone().unwrap_or_else(|| Guides::new((self.project.width, self.project.height)))
    }

    /// Changes the guides with `f` (made as a new project has them first); true (and the canvas
    /// redrawn) when that changed them.
    fn change_guides(&mut self, f: impl FnOnce(&mut Guides)) -> bool {
        let before = self.project.guides.clone();
        let mut now = self.guides();
        f(&mut now);
        if before.as_ref() == Some(&now) {
            return false;
        }
        self.project.guides = Some(now);
        self.changed();
        true
    }

    /// The menu's words for the guides' and the ruler's rows.
    pub fn guide_menu(&self) -> GuideMenu {
        let g = self.project.guides.as_ref();
        let on = |b: bool| if b { "Disable" } else { "Enable" };
        GuideMenu {
            guides: format!("{} Guides", on(g.is_some_and(|g| g.enabled))),
            ruler: format!("{} Ruler", on(g.is_some_and(|g| g.ruler_enabled))),
        }
    }

    /// The menu's Enable / Disable Guides (and its key).
    pub fn toggle_guides(&mut self) -> bool {
        self.change_guides(|g| g.enabled = !g.enabled)
    }

    /// The menu's Enable / Disable Ruler (and its key).
    pub fn toggle_ruler(&mut self) -> bool {
        self.change_guides(|g| g.ruler_enabled = !g.ruler_enabled)
    }

    /// Whether the Edit Guides page is open.
    pub fn editing_guides(&self) -> bool {
        self.ge.before.is_some()
    }

    /// The menu's Edit Guides (and its key): the guides come on unless the ruler is, then the page
    /// opens (the interface shows the Properties column) with what Cancel goes back to.
    pub fn edit_guides(&mut self) {
        self.change_guides(|g| {
            if !g.enabled && !g.ruler_enabled {
                g.enabled = true;
            }
        });
        if self.ge.before.is_none() {
            self.ge.before = Some(self.project.guides.clone());
        }
        self.changed();
    }

    /// The page's Done: the guides stay as edited.
    pub fn guides_done(&mut self) {
        if self.ge.before.take().is_some() {
            self.changed();
        }
    }

    /// The page's Cancel: the guides go back to how they were when it opened.
    pub fn guides_cancel(&mut self) {
        if let Some(before) = self.ge.before.take() {
            self.project.guides = before;
            self.changed();
        }
    }

    /// The Edit Guides page's cards: Drawing Guides (its rows the chosen kind's), Ruler, and an
    /// untitled one with Handle Snapping and Reset.
    pub fn guide_cards(&self) -> Vec<EffectCard> {
        use EffectControl as C;
        let g = self.guides();
        let s = g.selected();
        let mut rows = vec![row(C::GuidesEnabled, "Enabled", EffectRowKind::Toggle { on: g.enabled })];
        if g.enabled {
            let kinds = GuideKind::ALL.iter().map(|k| k.label()).collect();
            rows.push(choice(C::GuideType, "Type", kinds, g.kind.index()));
            match g.kind {
                GuideKind::Perspective => {
                    let modes = PerspectiveMode::ALL.iter().map(|m| m.label()).collect();
                    rows.push(choice(C::GuidePerspectiveMode, "Perspective Mode", modes, s.perspective as usize));
                }
                GuideKind::Grid | GuideKind::Isometric => {
                    let most = self.project.width.min(self.project.height).max(1) as f32;
                    rows.push(slider(C::GuideSize, "Size", s.size as f32, (1.0, most), Format::Px(0)));
                }
                GuideKind::Symmetry => {
                    let modes = SymmetryMode::ALL.iter().map(|m| m.label()).collect();
                    rows.push(choice(C::GuideSymmetryMode, "Symmetry Mode", modes, s.symmetry as usize));
                    let on = s.rotational;
                    rows.push(row(C::GuideRotationalSymmetry, "Rotational Symmetry", EffectRowKind::Toggle { on }));
                }
                GuideKind::Ellipse | GuideKind::Rectangle => {}
            }
            rows.push(slider(C::GuideOpacity, "Opacity", s.opacity, (0.0, 1.0), Format::Percent(0)));
            let wells = if g.kind == GuideKind::Perspective { s.perspective.points() } else { 1 };
            let controls = [C::GuideColour, C::GuideColour2, C::GuideColour3];
            for (control, c) in controls.into_iter().zip(s.colours).take(wells) {
                rows.push(colour(control, "Color", c, false));
            }
            if g.kind != GuideKind::Symmetry {
                rows.push(row(C::GuideAssist, "Drawing Assist", EffectRowKind::Toggle { on: g.assist }));
            }
        }
        let mut ruler = vec![row(C::RulerEnabled, "Enabled", EffectRowKind::Toggle { on: g.ruler_enabled })];
        if g.ruler_enabled {
            let kinds = RulerKind::ALL.iter().map(|k| k.label()).collect();
            ruler.push(choice(C::RulerType, "Type", kinds, g.ruler_kind as usize));
            ruler.push(colour(C::RulerColour, "Color", g.ruler_colour, true));
        }
        let theme = crate::chrome::theme_of(self.light);
        vec![
            EffectCard { id: GUIDES_CARD, title: "Drawing Guides".to_owned(), rows },
            EffectCard { id: GUIDES_CARD, title: "Ruler".to_owned(), rows: ruler },
            EffectCard {
                id: GUIDES_CARD,
                title: String::new(),
                rows: vec![
                    row(C::GuideHandleSnapping, "Handle Snapping", EffectRowKind::Toggle { on: self.xf.snapping }),
                    button(C::GuideReset, "Reset", theme.disabled, theme.button_text),
                ],
            },
        ]
    }

    /// A slider of the page moved: Size (whole pixels, 1 to the canvas's shorter side), Opacity.
    pub(super) fn set_guide_number(&mut self, control: EffectControl, value: f32) -> bool {
        if !value.is_finite() {
            return false;
        }
        let most = self.project.width.min(self.project.height).max(1) as f32;
        match control {
            EffectControl::GuideSize => {
                let v = value.clamp(1.0, most).trunc() as i64;
                self.change_guides(|g| g.selected_mut().size = v)
            }
            EffectControl::GuideOpacity => {
                let v = value.clamp(0.0, 1.0);
                self.change_guides(|g| g.selected_mut().opacity = v)
            }
            _ => false,
        }
    }

    /// A switch of the page. Handle Snapping is the tools' snapping (the magnet).
    pub(super) fn set_guide_flag(&mut self, control: EffectControl, on: bool) -> bool {
        match control {
            EffectControl::GuidesEnabled => self.change_guides(|g| g.enabled = on),
            EffectControl::RulerEnabled => self.change_guides(|g| g.ruler_enabled = on),
            EffectControl::GuideAssist => self.change_guides(|g| g.assist = on),
            EffectControl::GuideRotationalSymmetry => self.change_guides(|g| g.selected_mut().rotational = on),
            EffectControl::GuideHandleSnapping => {
                let changed = self.xf.snapping != on;
                self.set_transform_snapping(on);
                if changed {
                    self.settings_changed = true;
                }
                changed
            }
            _ => false,
        }
    }

    /// A list of the page picked from: each kind keeps its own settings.
    pub(super) fn choose_guide_option(&mut self, control: EffectControl, index: usize) -> bool {
        match control {
            EffectControl::GuideType => match GuideKind::ALL.get(index) {
                Some(&k) => self.change_guides(|g| g.kind = k),
                None => false,
            },
            EffectControl::GuidePerspectiveMode => match PerspectiveMode::ALL.get(index) {
                Some(&m) => self.change_guides(|g| g.selected_mut().perspective = m),
                None => false,
            },
            EffectControl::GuideSymmetryMode => match SymmetryMode::ALL.get(index) {
                Some(&m) => self.change_guides(|g| g.selected_mut().symmetry = m),
                None => false,
            },
            EffectControl::RulerType => match RulerKind::ALL.get(index) {
                Some(&k) => self.change_guides(|g| g.ruler_kind = k),
                None => false,
            },
            _ => false,
        }
    }

    /// The page's Reset: the chosen kind's settings as a new project has them.
    pub(super) fn press_guide_button(&mut self, control: EffectControl) -> bool {
        if control != EffectControl::GuideReset {
            return false;
        }
        let canvas = (self.project.width, self.project.height);
        self.change_guides(|g| {
            let kind = g.kind;
            *g.selected_mut() = GuideSettings::new(kind, canvas);
        })
    }

    /// Opens colour well `slot` (the chosen guide's 0 to 2, the ruler's 3): the colour picker edits
    /// it until [`Editor::end_effect_colour`].
    pub fn edit_guide_colour(&mut self, slot: usize) -> bool {
        let Some(c) = self.guide_colour(slot) else { return false };
        let brush_hue = self.colour_target.map_or(self.hue, |(_, h)| h);
        self.colour_target = Some((super::effects::Well::Guide { slot }, brush_hue));
        let (h, s, _) = c.to_hsv();
        if s > 0.0 {
            self.hue = h;
        }
        self.changed();
        true
    }

    pub(super) fn guide_colour(&self, slot: usize) -> Option<Rgba> {
        let g = self.guides();
        if slot == RULER_SLOT { Some(g.ruler_colour) } else { g.selected().colours.get(slot).copied() }
    }

    /// Sets colour well `slot` (the guide's opaque, the ruler's with its alpha).
    pub(super) fn set_guide_colour(&mut self, slot: usize, c: Rgba) -> bool {
        let c = c.clamped();
        self.change_guides(|g| {
            if slot == RULER_SLOT {
                g.ruler_colour = c;
            } else if let Some(at) = g.selected_mut().colours.get_mut(slot) {
                *at = c.with_alpha(1.0);
            }
        })
    }
}

// ---- what the canvas shows ----

/// What the overlay is built from: the canvas-to-screen map, the screen's rectangle (screen
/// units) and the screen units an interface unit takes.
struct OnScreen {
    view: Affine,
    rect: Rect,
    density: f32,
}

impl OnScreen {
    fn point(&self, p: Vec2) -> Vec2 {
        self.view.apply(p)
    }

    /// A canvas direction on the screen (unit length).
    fn direction(&self, d: Vec2) -> Vec2 {
        (self.view.apply(d) - self.view.apply(Vec2::ZERO)).normalized_or(Vec2::new(1.0, 0.0))
    }

    /// Canvas pixels to screen units.
    fn zoom(&self) -> f32 {
        self.view.scale_factor().max(1e-6)
    }

    /// Interface units to canvas pixels.
    fn units(&self, u: f32) -> f32 {
        u * self.density / self.zoom()
    }

    fn path(&self, pts: &[Vec2], closed: bool, c: Rgba, width: f32) -> GuidePath {
        let u = 1.0 / self.density;
        let points = pts.iter().flat_map(|p| [p.x * u, p.y * u]).collect();
        GuidePath { points, closed, r: c.r, g: c.g, b: c.b, a: c.a, width }
    }

    fn fill(&self, pts: &[Vec2], c: Rgba) -> GuideFill {
        let u = 1.0 / self.density;
        GuideFill { points: pts.iter().flat_map(|p| [p.x * u, p.y * u]).collect(), r: c.r, g: c.g, b: c.b, a: c.a }
    }

    /// The parallel lines of a family (screen), through canvas point `o`, along canvas way `d`,
    /// `spacing` canvas pixels apart (measured square to them).
    fn family(&self, o: Vec2, d: Vec2, spacing: f32) -> Vec<(Vec2, Vec2)> {
        let least = LEAST_SPACING * self.density;
        lines::parallel(self.point(o), self.direction(d), spacing * self.zoom(), least, self.rect)
    }

    /// The screen's corners on the canvas.
    fn corners_on_canvas(&self) -> Vec<Vec2> {
        let Some(back) = self.view.inverse() else { return Vec::new() };
        self.rect.corners().iter().map(|c| back.apply(*c)).collect()
    }
}

/// The segment `(a, b)` cut into pieces about `step` long, each with `f` (0..1) at its middle;
/// neighbours of one strength joined.
fn faded(a: Vec2, b: Vec2, f: &dyn Fn(Vec2) -> f32, step: f32) -> Vec<(Vec2, Vec2, f32)> {
    let n = ((a.distance(b) / step.max(1e-3)).ceil() as usize).clamp(1, 64);
    let mut out: Vec<(Vec2, Vec2, f32)> = Vec::new();
    for k in 0..n {
        let (p, q) = (a.lerp(b, k as f32 / n as f32), a.lerp(b, (k + 1) as f32 / n as f32));
        let v = f(p.lerp(q, 0.5)).clamp(0.0, 1.0);
        match out.last_mut() {
            Some(last) if (last.2 - v).abs() < 1e-3 => last.1 = q,
            _ => out.push((p, q, v)),
        }
    }
    out
}

fn saturate(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

impl Editor {
    fn on_screen(&self) -> OnScreen {
        let vp = self.viewport;
        OnScreen {
            view: self.shown_view(),
            rect: Rect::new(Vec2::ZERO, Vec2::new(vp.width.max(1.0), vp.height.max(1.0))),
            density: vp.density.max(1e-3),
        }
    }

    /// What the canvas shows of the guide and the ruler while either is on (the scene's canvas:
    /// none inside a symbol's clip).
    pub fn guide_overlay(&self) -> Option<GuideOverlay> {
        let g = self.project.guides.as_ref()?;
        if !(g.enabled || g.ruler_enabled) || !self.entered.is_empty() {
            return None;
        }
        let at = self.on_screen();
        let paths = if g.enabled { guide_lines(g, &at) } else { Vec::new() };
        let (fills, mut ruler_paths) = if g.ruler_enabled { ruler_shapes(g, &at) } else { (Vec::new(), Vec::new()) };
        // while editing, a black stem joins a turning handle to its shape
        if self.editing_guides() {
            let stem = |from: Vec2, to: Vec2| at.path(&[at.point(from), at.point(to)], false, Rgba::BLACK, THIN_LINE);
            let s = g.selected();
            if g.enabled && matches!(g.kind, GuideKind::Ellipse | GuideKind::Rectangle) {
                let r = s.rotation;
                ruler_paths.push(stem(
                    s.origin + turned(Vec2::new(0.0, SHAPE_ROTATION * s.shape_size.y), r),
                    s.origin + turned(Vec2::new(0.0, s.shape_size.y / 2.0), r),
                ));
            }
            if g.ruler_enabled {
                let (o, r) = (g.ruler_origin, g.ruler_rotation);
                let (handle, edge) = match g.ruler_kind {
                    RulerKind::Line => (RULER_ROTATION * g.ruler_line_width, g.ruler_line_width / 2.0),
                    _ => (SHAPE_ROTATION * g.ruler_shape_size.y, g.ruler_shape_size.y / 2.0),
                };
                ruler_paths.push(stem(o + turned(Vec2::new(0.0, handle), r), o + turned(Vec2::new(0.0, edge), r)));
            }
        }
        let held = self.ge.press.as_ref().map(|p| p.handle);
        let handles = self
            .guide_handles()
            .into_iter()
            .map(|(h, p)| GuideHandle { x: p.x / at.density, y: p.y / at.density, held: held == Some(h) })
            .collect();
        Some(GuideOverlay {
            paths,
            fills,
            ruler_paths,
            handles,
            handle_outer: HANDLE_OUTER,
            handle_inner: HANDLE_INNER,
            handle_ring_width: HANDLE_RING_WIDTH,
            handle_back: HANDLE_BACK,
            handle_ring: HANDLE_RING,
            handle_fill: HANDLE_FILL,
        })
    }
}

/// The chosen guide's lines over the whole screen.
fn guide_lines(g: &Guides, at: &OnScreen) -> Vec<GuidePath> {
    let s = g.selected();
    let (o, r) = (s.origin, s.rotation);
    let ink = s.colours[0].with_alpha(s.opacity.clamp(0.0, 1.0));
    let size = s.size.max(1) as f32;
    let (families, width): (Vec<Vec<(Vec2, Vec2)>>, f32) = match g.kind {
        GuideKind::Grid => {
            let ways = [Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0)];
            (ways.iter().map(|d| at.family(o, turned(*d, r), size)).collect(), THIN_LINE)
        }
        // upright lines, then the two families at thirty degrees, all `size` apart
        GuideKind::Isometric => {
            let (c, sn) = (30f32.to_radians().cos(), 30f32.to_radians().sin());
            let ways = [Vec2::new(0.0, 1.0), Vec2::new(c, sn), Vec2::new(c, -sn)];
            (ways.iter().map(|d| at.family(o, turned(*d, r), size)).collect(), THIN_LINE)
        }
        GuideKind::Symmetry => {
            let axes = symmetry::axes(s).into_iter();
            (
                axes.map(|d| lines::line(at.point(o), at.direction(d), at.rect).into_iter().collect()).collect(),
                THICK_LINE,
            )
        }
        GuideKind::Ellipse | GuideKind::Rectangle => return rings(g, at),
        GuideKind::Perspective => return perspective(g, at),
    };
    families.into_iter().flatten().map(|(a, b)| at.path(&[a, b], false, ink, width)).collect()
}

/// The ellipse's or rectangle's rings: the shape and its likes round the same middle, a hundred
/// pixels apart for a circle, out past the screen.
fn rings(g: &Guides, at: &OnScreen) -> Vec<GuidePath> {
    let s = g.selected();
    let (o, r) = (s.origin, s.rotation);
    let half = Vec2::new(s.shape_size.x.abs().max(1e-3), s.shape_size.y.abs().max(1e-3)) * 0.5;
    let ink = s.colours[0].with_alpha(s.opacity.clamp(0.0, 1.0));
    let sigma = 50.0 * std::f32::consts::SQRT_2 * Vec2::new(1.0 / half.x, 1.0 / half.y).length();
    let far = at.corners_on_canvas().iter().map(|c| c.distance(o)).fold(0.0, f32::max);
    let least = half.x.min(half.y);
    let lo = (-1.0 / sigma).floor() as i64 + 1;
    let hi = (((far / least - 1.0) / sigma).ceil() as i64 + 1).min(lo + 400);
    let mut out = Vec::new();
    for n in lo..=hi {
        let k = 1.0 + n as f32 * sigma;
        if k <= 0.0 || least * k * at.zoom() < LEAST_SPACING * at.density {
            continue;
        }
        let h = half * k;
        let pts: Vec<Vec2> = if g.kind == GuideKind::Ellipse {
            let steps = ((h.x.max(h.y) * at.zoom() / at.density).sqrt() * 6.0).clamp(24.0, 256.0) as usize;
            shapes::ellipse_points(o, h, r, steps)
        } else {
            shapes::rectangle_corners(o, h, r).to_vec()
        };
        let screen: Vec<Vec2> = pts.iter().map(|p| at.point(*p)).collect();
        out.push(at.path(&screen, true, ink, THIN_LINE));
    }
    out
}

/// The perspective guide: each vanishing point's fan of forty lines (the third's thirty, six
/// degrees apart), fading out near the horizon (the third's near its point too), and the horizon
/// through the first along the guide's turn.
fn perspective(g: &Guides, at: &OnScreen) -> Vec<GuidePath> {
    let s = g.selected();
    let r = s.rotation;
    let op = s.opacity.clamp(0.0, 1.0);
    let horizon_at = at.point(s.origin);
    let horizon_way = at.direction(turned(Vec2::new(1.0, 0.0), r));
    let normal = Vec2::new(-horizon_way.y, horizon_way.x);
    let fade = HORIZON_FADE * at.density;
    let from_horizon = move |p: Vec2| saturate((p - horizon_at).dot(normal).abs() / fade);
    let mut out = Vec::new();
    // the first two points' fans: tilted from square to the horizon, closer together toward it
    let tilt = |a: f32| a * PI / 20.0 - a * (a - 1.0) * PI / 760.0;
    let mut tilts = vec![0.0, FRAC_PI_2];
    for a in 1..20 {
        let t = tilt(a as f32);
        tilts.extend([t, -t]);
    }
    let points = [s.origin, s.origin2, s.origin3];
    for (vp, ink) in points.iter().zip(s.colours).take(s.perspective.points().min(2)) {
        let p = at.point(*vp);
        for t in &tilts {
            let d = at.direction(turned(Vec2::new(0.0, 1.0), r + t));
            let Some((a, b)) = lines::line(p, d, at.rect) else { continue };
            for (a, b, v) in faded(a, b, &from_horizon, fade / 8.0) {
                if v > 0.0 {
                    out.push(at.path(&[a, b], false, ink.with_alpha(op * v), THICK_LINE));
                }
            }
        }
    }
    if s.perspective == PerspectiveMode::ThreePoint {
        let p = at.point(s.origin3);
        let near = THIRD_POINT_FADE * at.density;
        let f = |q: Vec2| from_horizon(q) * (0.2 + 0.8 * saturate(q.distance(p) / near));
        for k in 0..30 {
            let d = at.direction(turned(Vec2::new(1.0, 0.0), r + (k as f32 * 6.0).to_radians()));
            let Some((a, b)) = lines::line(p, d, at.rect) else { continue };
            for (a, b, v) in faded(a, b, &f, near / 4.0) {
                if v > 0.0 {
                    out.push(at.path(&[a, b], false, s.colours[2].with_alpha(op * v), THICK_LINE));
                }
            }
        }
    }
    if let Some((a, b)) = lines::line(horizon_at, horizon_way, at.rect) {
        out.push(at.path(&[a, b], false, s.colours[0].with_alpha(0.2 + 0.8 * op), THICK_LINE));
    }
    out
}

/// The ruler: a line ruler's band across the screen with its edge lines (narrow) or ticks (wide),
/// an ellipse or rectangle ruler filled with its outline.
fn ruler_shapes(g: &Guides, at: &OnScreen) -> (Vec<GuideFill>, Vec<GuidePath>) {
    let (o, r) = (g.ruler_origin, g.ruler_rotation);
    let c = g.ruler_colour;
    let mut fills = Vec::new();
    let mut paths = Vec::new();
    if g.ruler_kind != RulerKind::Line {
        let half = g.ruler_shape_size * 0.5;
        let pts = if g.ruler_kind == RulerKind::Ellipse {
            shapes::ellipse_points(o, half, r, 96)
        } else {
            shapes::rectangle_corners(o, half, r).to_vec()
        };
        let screen: Vec<Vec2> = pts.iter().map(|p| at.point(*p)).collect();
        fills.push(at.fill(&screen, c));
        paths.push(at.path(&screen, true, c.with_alpha(1.0), RULER_EDGE));
        return (fills, paths);
    }
    let w = g.ruler_line_width.abs();
    let along = turned(Vec2::new(1.0, 0.0), r);
    let n = turned(Vec2::new(0.0, 1.0), r);
    // the band on the screen: the screen cut by both edges
    let (sa, sb) = (at.point(o - n * (w / 2.0)), at.point(o + n * (w / 2.0)));
    let band = lines::strip(&at.rect.corners(), sa, sb);
    if band.len() >= 3 {
        fills.push(at.fill(&band, c));
    }
    let width = sa.distance(sb) / at.density;
    let way = at.direction(along);
    if width <= RULER_EDGES_UP_TO {
        // a soft line just inside each edge
        let inward = (sb - sa).normalized_or(Vec2::new(0.0, 1.0)) * (RULER_EDGE / 2.0 * at.density);
        for e in [sa + inward, sb - inward] {
            if let Some((a, b)) = lines::line(e, way, at.rect) {
                paths.push(at.path(&[a, b], false, c.with_alpha(0.2), RULER_EDGE));
            }
        }
        return (fills, paths);
    }
    let grey = Rgba::new(TICK_GREY, TICK_GREY, TICK_GREY, 1.0);
    let ends: Vec<f32> = at.corners_on_canvas().iter().map(|q| (*q - o).dot(along)).collect();
    let lo = ends.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = ends.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    for (from, every, length) in RULER_TICKS {
        if width <= from || !(lo.is_finite() && hi.is_finite()) || (hi - lo) / every > lines::MOST_LINES as f32 {
            continue;
        }
        let mut k = (lo / every).floor();
        while k * every <= hi {
            let x = o + along * (k * every);
            for side in [-1.0f32, 1.0] {
                let edge = x + n * (side * w / 2.0);
                let inner = edge - n * (side * length * w);
                paths.push(at.path(&[at.point(edge), at.point(inner)], false, grey, THIN_LINE));
            }
            k += 1.0;
        }
    }
    (fills, paths)
}

// ---- the handles ----

impl Editor {
    pub(super) fn guide_pressing(&self) -> bool {
        self.ge.press.is_some()
    }

    /// The handles shown while the Edit Guides page is open (screen units), in the order a press
    /// takes them.
    fn guide_handles(&self) -> Vec<(Handle, Vec2)> {
        let Some(g) = self.project.guides.as_ref() else { return Vec::new() };
        if !self.editing_guides() || !self.entered.is_empty() {
            return Vec::new();
        }
        let at = self.on_screen();
        let mut out = Vec::new();
        if g.enabled {
            let s = g.selected();
            let (o, r) = (s.origin, s.rotation);
            out.push((Handle::Origin, o));
            if g.kind == GuideKind::Perspective {
                if s.perspective.points() > 1 {
                    out.push((Handle::Point2, s.origin2));
                }
                if s.perspective.points() > 2 {
                    out.push((Handle::Point3, s.origin3));
                }
            } else {
                let far = at.units(ROTATION_HANDLE);
                let arm = match g.kind {
                    GuideKind::Ellipse | GuideKind::Rectangle => Vec2::new(0.0, SHAPE_ROTATION * s.shape_size.y),
                    GuideKind::Symmetry => Vec2::new(far, 0.0),
                    _ => Vec2::new(0.0, far),
                };
                out.push((Handle::Rotation, o + turned(arm, r)));
            }
            if matches!(g.kind, GuideKind::Ellipse | GuideKind::Rectangle) {
                out.push((Handle::Right, o + turned(Vec2::new(s.shape_size.x / 2.0, 0.0), r)));
                out.push((Handle::Top, o + turned(Vec2::new(0.0, -s.shape_size.y / 2.0), r)));
            }
        }
        if g.ruler_enabled {
            let (o, r, size) = (g.ruler_origin, g.ruler_rotation, g.ruler_shape_size);
            if g.ruler_kind != RulerKind::Line {
                out.push((Handle::RulerRight, o + turned(Vec2::new(size.x / 2.0, 0.0), r)));
                out.push((Handle::RulerTop, o + turned(Vec2::new(0.0, -size.y / 2.0), r)));
            }
            let d = match g.ruler_kind {
                RulerKind::Line => RULER_ROTATION * g.ruler_line_width,
                _ => SHAPE_ROTATION * size.y,
            };
            out.push((Handle::RulerRotation, o + turned(Vec2::new(0.0, d), r)));
        }
        out.into_iter().map(|(h, p)| (h, at.point(p))).collect()
    }

    /// Whether screen point `at` is on the ruler's band (far enough in from its edges to take it).
    fn on_ruler_body(&self, at: Vec2) -> bool {
        let Some(g) = self.project.guides.as_ref().filter(|g| g.ruler_enabled) else { return false };
        if !self.entered.is_empty() {
            return false;
        }
        let s = self.on_screen();
        let Some(p) = s.view.inverse().map(|m| m.apply(at)) else { return false };
        let margin = s.units(RULER_BODY_MARGIN);
        let l = turned(p - g.ruler_origin, -g.ruler_rotation);
        let half = g.ruler_shape_size * 0.5;
        match g.ruler_kind {
            RulerKind::Line => l.y.abs() <= g.ruler_line_width / 2.0 - margin,
            RulerKind::Ellipse => {
                let (a, b) = (half.x.abs() - margin, half.y.abs() - margin);
                a > 0.0 && b > 0.0 && (l.x / a).powi(2) + (l.y / b).powi(2) <= 1.0
            }
            RulerKind::Rectangle => l.x.abs() <= half.x.abs() - margin && l.y.abs() <= half.y.abs() - margin,
        }
    }

    /// The handle (or the ruler's band) a press at screen point `at` takes, if any.
    fn guide_handle_at(&self, at: Vec2) -> Option<Handle> {
        let reach = HANDLE_REACH * self.reach_density();
        let handle = self
            .guide_handles()
            .into_iter()
            .find(|(_, p)| (p.x - at.x).abs() <= reach && (p.y - at.y).abs() <= reach)
            .map(|(h, _)| h);
        handle.or_else(|| self.on_ruler_body(at).then_some(Handle::RulerBody))
    }

    /// Whether a press at screen point `at` would take a guide's handle or the ruler (a finger
    /// takes them whatever the drawing settings say).
    pub fn guide_takes(&self, at: Vec2) -> bool {
        self.guide_handle_at(at).is_some()
    }

    /// A press at screen point `at` takes a handle or the ruler's band; false when it is on none.
    pub(super) fn guide_press_begin(&mut self, at: Vec2) -> bool {
        let Some(handle) = self.guide_handle_at(at) else { return false };
        self.ge.press = Some(HandlePress { handle, from: self.guides(), at });
        self.changed();
        true
    }

    /// The held handle follows screen point `at`.
    pub(super) fn guide_press_to(&mut self, at: Vec2) {
        let Some(press) = self.ge.press.clone() else { return };
        let s = self.on_screen();
        let Some(back) = s.view.inverse() else { return };
        let p = back.apply(at);
        let snap = self.xf.snapping;
        let reach = s.units(SNAP_REACH);
        let canvas = Vec2::new(self.project.width as f32, self.project.height as f32);
        let mut g = press.from.clone();
        let kind = g.kind;
        let (first, second) = (g.selected().origin, g.selected().origin2);
        let perspective = kind == GuideKind::Perspective;
        let snapped = |p: Vec2, other: Option<Vec2>| if snap { snap_point(p, canvas, other, reach) } else { p };
        let equal = |mine: f32, other: f32| if snap && (mine - other).abs() < 2.0 * reach { other } else { mine };
        let set = g.selected_mut();
        match press.handle {
            Handle::Origin => set.origin = snapped(p, perspective.then_some(second)),
            Handle::Point2 => set.origin2 = snapped(p, Some(first)),
            Handle::Point3 => set.origin3 = snapped(p, None),
            Handle::Rotation => {
                let d = p - set.origin;
                let r = d.y.atan2(d.x) - if kind == GuideKind::Symmetry { 0.0 } else { FRAC_PI_2 };
                set.rotation = if snap { snap_turn(r, GUIDE_TURN_SNAP) } else { r };
            }
            Handle::Right => set.shape_size.x = equal(2.0 * p.distance(set.origin), set.shape_size.y),
            Handle::Top => set.shape_size.y = equal(2.0 * p.distance(set.origin), set.shape_size.x),
            Handle::RulerRight => {
                g.ruler_shape_size.x = equal(2.0 * p.distance(g.ruler_origin), g.ruler_shape_size.y);
            }
            Handle::RulerTop => {
                g.ruler_shape_size.y = equal(2.0 * p.distance(g.ruler_origin), g.ruler_shape_size.x);
            }
            Handle::RulerRotation => {
                let d = p - g.ruler_origin;
                let r = d.y.atan2(d.x) - FRAC_PI_2;
                g.ruler_rotation = if snap { snap_turn(r, RULER_TURN_SNAP) } else { r };
            }
            Handle::RulerBody => g.ruler_origin = press.from.ruler_origin + (p - back.apply(press.at)),
        }
        // two and three points' horizon runs from the first point to the second
        let set = g.selected_mut();
        if perspective && set.perspective != PerspectiveMode::OnePoint {
            let d = set.origin2 - set.origin;
            if d.length() > 1e-6 {
                set.rotation = d.y.atan2(d.x);
            }
        }
        if self.project.guides.as_ref() != Some(&g) {
            self.project.guides = Some(g);
            self.changed();
        }
    }

    pub(super) fn guide_press_end(&mut self) {
        if self.ge.press.take().is_some() {
            self.changed();
        }
    }

    /// The canvas points under screen points `a` and `b`: their middle, and the way from `a` to `b`.
    fn finger_pair(&self, a: Vec2, b: Vec2) -> Option<(Vec2, f32)> {
        let back = self.on_screen().view.inverse()?;
        let (p, q) = (back.apply(a), back.apply(b));
        let d = q - p;
        let angle = d.y.atan2(d.x);
        (p.is_finite() && q.is_finite() && angle.is_finite()).then(|| (p.lerp(q, 0.5), angle))
    }

    /// Whether fingers at screen points `a` and `b` are both on the ruler's band (to move and turn it).
    pub(crate) fn ruler_pinch_takes(&self, a: Vec2, b: Vec2) -> bool {
        self.on_ruler_body(a) && self.on_ruler_body(b)
    }

    /// Whether a press holds the ruler or one of its handles.
    pub(crate) fn ruler_pressing(&self) -> bool {
        self.ge.press.as_ref().is_some_and(|p| {
            matches!(p.handle, Handle::RulerBody | Handle::RulerRight | Handle::RulerTop | Handle::RulerRotation)
        })
    }

    /// Two fingers came down at screen points `a` and `b`: both on the ruler's band, they move and
    /// turn it from now on (a press on it lets go where it got to). False when they aren't.
    pub(crate) fn ruler_pinch_begin(&mut self, a: Vec2, b: Vec2) -> bool {
        if !self.ruler_pinch_takes(a, b) {
            return false;
        }
        let Some((middle, angle)) = self.finger_pair(a, b) else { return false };
        self.ge.press = None;
        self.ge.pinch = Some(RulerPinch { from: self.guides(), middle, angle });
        self.changed();
        true
    }

    /// Whether two fingers move and turn the ruler.
    pub(crate) fn ruler_pinching(&self) -> bool {
        self.ge.pinch.is_some()
    }

    /// The two fingers are at screen points `a` and `b`: the ruler moves with their middle and
    /// turns as the way between them turns, about their middle (an eighth of a turn taken within
    /// [`RULER_PINCH_SNAP`]); never larger or smaller.
    pub(crate) fn ruler_pinch_to(&mut self, a: Vec2, b: Vec2) {
        let Some(pinch) = self.ge.pinch.clone() else { return };
        let Some((middle, angle)) = self.finger_pair(a, b) else { return };
        let mut g = pinch.from.clone();
        let free = pinch.from.ruler_rotation + (angle - pinch.angle);
        g.ruler_rotation = snap_turn(free, RULER_PINCH_SNAP);
        let turn = g.ruler_rotation - pinch.from.ruler_rotation;
        g.ruler_origin = middle + turned(pinch.from.ruler_origin - pinch.middle, turn);
        if self.project.guides.as_ref() != Some(&g) {
            self.project.guides = Some(g);
            self.changed();
        }
    }

    /// A finger lifted: the ruler stays where the two put it (`keep`), or goes back where it was.
    pub(crate) fn ruler_pinch_end(&mut self, keep: bool) {
        let Some(pinch) = self.ge.pinch.take() else { return };
        if !keep {
            self.project.guides = Some(pinch.from);
        }
        self.changed();
    }

    /// A gesture calls the press off: the guides as they were.
    pub(super) fn guide_press_cancel(&mut self) {
        if let Some(press) = self.ge.press.take() {
            self.project.guides = Some(press.from);
            self.changed();
        }
    }
}

/// `r` pulled to the nearest eighth of a turn when within `within`.
fn snap_turn(r: f32, within: f32) -> f32 {
    let near = (r / FRAC_PI_4).round() * FRAC_PI_4;
    if (r - near).abs() < within { near } else { r }
}

/// `p` pulled (each way on its own) to the page's edges and middle lines, and to `other`, within
/// `reach` canvas pixels.
fn snap_point(p: Vec2, canvas: Vec2, other: Option<Vec2>, reach: f32) -> Vec2 {
    let pull = |v: f32, side: f32, extra: Option<f32>| {
        [0.0, side / 2.0, side]
            .into_iter()
            .chain(extra)
            .map(|t| (t, (v - t).abs()))
            .filter(|(_, d)| *d < reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(v, |(t, _)| t)
    };
    Vec2::new(pull(p.x, canvas.x, other.map(|o| o.x)), pull(p.y, canvas.y, other.map(|o| o.y)))
}

// ---- what strokes get ----

/// A stroke held to the ruler or a guide: what it keeps to once known, and while a guide's line
/// is still being chosen, the samples waiting for it (canvas space) and how far they have gone.
#[derive(Clone, Debug)]
pub(crate) struct Assist {
    guides: Guides,
    /// The layer's pixels a canvas pixel takes; the ruler's reach in canvas pixels.
    scale: f32,
    reach: f32,
    first: Option<Vec2>,
    last: Vec2,
    gone: f32,
    waiting: Vec<Sample>,
    held: Option<Constraint>,
}

impl Editor {
    /// The hold a stroke starting now gets (none without the ruler, or guides with Drawing
    /// Assist): `back` maps the canvas into the layer's own pixels.
    pub(super) fn stroke_assist(&self, back: Affine) -> Option<Assist> {
        let g = self.project.guides.as_ref().filter(|g| g.ruler_enabled || (g.enabled && g.assist))?;
        if !self.entered.is_empty() {
            return None;
        }
        Some(Assist {
            guides: g.clone(),
            scale: back.scale_factor(),
            reach: self.on_screen().units(assist::RULER_REACH),
            first: None,
            last: Vec2::ZERO,
            gone: 0.0,
            waiting: Vec::new(),
            held: None,
        })
    }
}

impl Editor {
    /// The hold a Liquify stroke starting now gets: the ruler's, or a guide's whatever Drawing
    /// Assist says (Liquify keeps to the guides always).
    pub(super) fn liquify_assist(&self, back: Affine) -> Option<Assist> {
        let g = self.project.guides.as_ref().filter(|g| g.ruler_enabled || g.enabled)?;
        if !self.entered.is_empty() {
            return None;
        }
        let mut guides = g.clone();
        guides.assist = true;
        Some(Assist {
            guides,
            scale: back.scale_factor(),
            reach: self.on_screen().units(assist::RULER_REACH),
            first: None,
            last: Vec2::ZERO,
            gone: 0.0,
            waiting: Vec::new(),
            held: None,
        })
    }
}

impl Assist {
    fn put(&self, s: Sample) -> Sample {
        match self.held {
            Some(c) => {
                let q = c.apply(Vec2::new(s.x, s.y));
                Sample { x: q.x, y: q.y, ..s }
            }
            None => s,
        }
    }

    /// The samples to draw now for sample `s` (canvas space): `s` put on what the stroke keeps
    /// to; none while a guide's line is still being chosen; all those waiting once it is.
    pub(super) fn take(&mut self, s: Sample) -> Vec<Sample> {
        let p = Vec2::new(s.x, s.y);
        let Some(first) = self.first else {
            self.first = Some(p);
            self.last = p;
            let g = &self.guides;
            self.held = assist::ruler_constraint(g, p, self.reach);
            let guided = self.held.is_none() && g.enabled && g.assist && g.kind != GuideKind::Symmetry;
            if guided && matches!(g.kind, GuideKind::Ellipse | GuideKind::Rectangle) {
                // a shape's hold is known at once
                self.held = assist::guide_constraint(g, p, p);
            } else if guided {
                // a line's waits for the way the stroke goes
                self.waiting.push(s);
                return Vec::new();
            }
            return vec![self.put(s)];
        };
        if self.waiting.is_empty() {
            return vec![self.put(s)];
        }
        self.gone += self.last.distance(p) * self.scale;
        self.last = p;
        self.waiting.push(s);
        if self.gone < assist::LOCK_LENGTH {
            return Vec::new();
        }
        self.held = assist::guide_constraint(&self.guides, first, p);
        self.flush()
    }

    /// How many samples wait for the line to be chosen.
    pub(super) fn samples_waiting(&self) -> usize {
        self.waiting.len()
    }

    /// The samples still waiting (the stroke ends before its line was fixed): put on the line its
    /// way so far gives.
    pub(super) fn flush(&mut self) -> Vec<Sample> {
        if self.waiting.is_empty() {
            return Vec::new();
        }
        if self.held.is_none()
            && let Some(first) = self.first
        {
            self.held = assist::guide_constraint(&self.guides, first, self.last);
        }
        let waiting = std::mem::take(&mut self.waiting);
        waiting.into_iter().map(|s| self.put(s)).collect()
    }
}

impl Editor {
    /// The symmetry guide's copies of a stroke on a layer whose own pixels the canvas maps into by
    /// `back`: each copy's map in those pixels (the stroke itself left out); none unless the
    /// symmetry guide is on.
    pub(super) fn symmetry_copies(&self, back: Affine) -> Vec<Affine> {
        let Some(g) = self.project.guides.as_ref().filter(|g| g.enabled && g.kind == GuideKind::Symmetry) else {
            return Vec::new();
        };
        if !self.entered.is_empty() {
            return Vec::new();
        }
        let Some(forth) = back.inverse() else { return Vec::new() };
        symmetry::transforms(g.selected()).into_iter().skip(1).map(|m| forth.then(m).then(back)).collect()
    }
}

/// `dabs` with each copy's stamps after them: each stamp moved by the copy's map, its turn with it.
pub(super) fn with_copies(dabs: &[Dab], copies: &[Affine]) -> Vec<Dab> {
    let mut out = dabs.to_vec();
    for m in copies {
        let origin = m.apply(Vec2::ZERO);
        for d in dabs {
            let at = m.apply(Vec2::new(d.x, d.y));
            let way = m.apply(Vec2::new(d.angle.cos(), d.angle.sin())) - origin;
            out.push(Dab { x: at.x, y: at.y, angle: way.y.atan2(way.x), ..*d });
        }
    }
    out
}

#[cfg(test)]
mod tests;
