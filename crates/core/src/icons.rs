//! The interface's icons (our own drawings, `tools/icons`), as outlines in a 50-unit box, so both
//! interfaces paint the same ones: each scales the box to its button and fills the outlines in the
//! icon's colour.

mod drawn;

/// Every icon the apps show (each one's idea is in `docs/icons/STYLE_GUIDE.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum Icon {
    Burger,
    Pointer,
    Selection,
    Brush,
    Eraser,
    Smudge,
    Fill,
    Pipette,
    Text,
    Path,
    Layers,
    Properties,
    Trash,
    Undo,
    Redo,
    PreviousFrame,
    NextFrame,
    Onion,
    /// The onion skin's out-of-peg buttons: a neighbour moved off its pegs, and on them.
    PegsOff,
    PegsOn,
    Loop,
    FastReverse,
    Play,
    Pause,
    FastForward,
    Eject,
    UnEject,
    Add,
    Magnet,
    Hierarchy,
    Keyframe,
    Eye,
    EyeClosed,
    Fullscreen,
    Disclosure,
    /// The projects screen: the view modes, add folder, the search field, back, a tick, a folder's
    /// back and front, a file that can't be read.
    Grid,
    List,
    AddFolder,
    Search,
    Back,
    Tick,
    FolderBack,
    FolderFront,
    Damaged,
    /// The brush library's collections: Sketching, Inking, Painting, Vector, Texture.
    CollectionPencil,
    CollectionNib,
    CollectionBrush,
    CollectionVector,
    CollectionTexture,
    /// The brush editor's tabs.
    TabStroke,
    TabShape,
    TabGrain,
    TabScatter,
    TabSize,
    TabOpacity,
    TabRotation,
    TabDualBrush,
    TabWetMix,
    TabColour,
    TabGeneral,
    /// A row that opens a list, pointing right.
    Chevron,
    /// The colour picker's tabs: Classic, Wheel, Values, Palettes.
    ColourClassic,
    ColourWheel,
    ColourValues,
    ColourPalettes,
    /// A palette's menu: make it the current one, rename, share, import.
    ActionSelect,
    ActionRename,
    ActionShare,
    ActionImport,
    /// A tool option opening more settings.
    More,
    /// The brush library's menus: duplicate, a new collection (and the editor menu's Projects and
    /// Library).
    ActionDuplicate,
    ActionGroup,
    /// Settings' tabs: General (and the editor menu's Settings), Import, Appearance, Gestures,
    /// Keyboard, Backup, Info, Plugins.
    SettingsGeneral,
    SettingsImport,
    SettingsAppearance,
    SettingsGestures,
    SettingsKeyboard,
    SettingsBackup,
    SettingsInfo,
    SettingsPlugins,
    /// Info's Crop button.
    Crop,
    /// A shortcut's clear button.
    ClearKeys,
    /// A locked row's marker.
    LockClosed,
    /// A row or layer whose transparency is locked.
    AlphaLock,
    /// A vector layer's badge.
    BadgeVector,
    /// A symbol layer's badge.
    BadgeSymbol,
    /// The camera's row, in every frame of its cell.
    Camera,
    /// A vector group's badge.
    BadgeVectorGroup,
    /// A pixel layer's badge.
    BadgePixel,
    /// The easing popover's button; and a property row's remove button.
    Curves,
    Cross,
    /// The export types: Video, GIF, Image, Image Sequence, PSD, Project.
    ExportVideo,
    ExportGif,
    ExportImage,
    ExportSequence,
    ExportPsd,
    ExportProject,
    ScaleUniform,
    ScaleFreeform,
    ScalePerspective,
    ScaleWarp,
    FlipAcross,
    FlipDown,
    Pivot,
    ResetTransform,
    /// The transform menu's Enter Group and Merge Down.
    EnterGroup,
    MergeDown,
    /// The right bar's button letting the selection go.
    ClearSelection,
    /// The resizing filters: Nearest, Bilinear.
    FilterNearest,
    FilterBilinear,
    /// The selection tool's options: take away; the modes: freehand, rectangle, ellipse.
    Subtract,
    SelectFreehand,
    SelectRectangle,
    SelectEllipse,
    /// The selection's More menu: copy, cut, paste, invert, soft edge.
    ActionCopy,
    ActionCut,
    ActionPaste,
    Invert,
    SoftEdge,
    /// A layer masked by the one under it; Create Mask.
    ClippingMask,
    Mask,
    /// A group's folding triangle: folded, open.
    DisclosureClosed,
    DisclosureOpen,
    /// A motion path key's menu: a corner; a curve's point with its handles equally long, of two
    /// lengths, or bent apart.
    PointCorner,
    PointSymmetric,
    PointAsymmetric,
    PointDisconnected,
    /// The path tool's modes: ellipse, rectangle, rounded rectangle.
    ShapeEllipse,
    ShapeRectangle,
    ShapeRounded,
    /// The point menu's Open Path and Close Path.
    OpenPath,
    ClosePath,
    /// The bone bar: back, add, transform.
    ToolBack,
    AddBone,
    TransformBone,
    /// The bone menu: position editing, scale editing.
    BonePosition,
    BoneScale,
    /// The bone menu's and the binding menu's binding rows.
    BoneBinding,
    /// The Bone Hierarchy page's rows.
    HierarchyArrow,
    /// The mesh bar: add, cut, transform, smudge.
    MeshAdd,
    MeshCut,
    MeshTransform,
    MeshSmudge,
    /// The smudge tool's Liquify button.
    Liquify,
    /// Liquify's modes: push, twirl right and left, pinch, expand, reconstruct.
    LiquifyPush,
    LiquifyTwirlRight,
    LiquifyTwirlLeft,
    LiquifyPinch,
    LiquifyExpand,
    LiquifyReconstruct,
    /// Shape Assist's Edit Shape: a line with a ring to grab at each end.
    EditShape,
    /// A sound row's speaker, in place of the eye: on, and muted.
    SoundOn,
    SoundOff,
    /// Audio in the Add menu.
    Audio,
    /// The Audio Recording sheet's button: to record; while recording, to stop.
    Microphone,
    Stop,
    /// The editor menu's Help, Enable Guides and Enable Ruler.
    Help,
    Guides,
    Ruler,
    /// A path's stroke list rows: the stroke inside, across or outside the path; its ends butt,
    /// round or square; its corners mitred, round or bevelled.
    AlignInside,
    AlignCenter,
    AlignOutside,
    CapButt,
    CapRound,
    CapSquare,
    JoinMiter,
    JoinRound,
    JoinBevel,
    /// The onion skin's link between its two opacities: on and off.
    Linked,
    Unlinked,
    /// The row and layer menus' Lock (an open padlock; Unlock shows [`Icon::LockClosed`]), Focus,
    /// Merge All Visible and Clear.
    LockOpen,
    Focus,
    MergeAll,
    ClearLayer,
    /// Each kind of effect's, in the Add Effect page's list and on the Effects card's rows (see
    /// [`effect_icon`]).
    EffectBlur,
    EffectShadow,
    EffectPixelate,
    EffectChromaKey,
    EffectAdjustments,
    EffectSharpness,
    EffectHalftone,
    EffectTurbulence,
    EffectNoise,
    EffectOrient,
    EffectSpin,
    EffectParallax,
    EffectBones,
    EffectMesh,
    EffectPerspective,
    EffectWarp,
    EffectStroke,
}

/// The icon of an effect of record kind `kind`; none for a kind the app doesn't make.
#[uniffi::export]
pub fn effect_icon(kind: i64) -> Option<Icon> {
    use tooncraft_engine::effects as fx;
    Some(match kind {
        fx::GAUSSIAN_BLUR => Icon::EffectBlur,
        fx::DROP_SHADOW => Icon::EffectShadow,
        fx::PIXELATE => Icon::EffectPixelate,
        fx::CHROMA_KEY => Icon::EffectChromaKey,
        fx::ADJUSTMENTS => Icon::EffectAdjustments,
        fx::SHARPNESS => Icon::EffectSharpness,
        fx::HALFTONE => Icon::EffectHalftone,
        fx::TURBULENT_DISPLACE => Icon::EffectTurbulence,
        fx::NOISE => Icon::EffectNoise,
        fx::ORIENT => Icon::EffectOrient,
        fx::SPIN => Icon::EffectSpin,
        fx::PARALLAX => Icon::EffectParallax,
        fx::BONES => Icon::EffectBones,
        fx::MESH => Icon::EffectMesh,
        fx::PERSPECTIVE => Icon::EffectPerspective,
        fx::WARP => Icon::EffectWarp,
        fx::STROKE => Icon::EffectStroke,
        _ => return None,
    })
}

/// One part of an icon: closed outlines in the 50-unit box (`points` as `[x0, y0, x1, y1, ...]`;
/// each outline ends at the point counted in `ends`), filled by the even-odd rule, so a part's holes
/// are its own, in the icon's colour at `alpha`.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct IconShape {
    pub points: Vec<f32>,
    pub ends: Vec<u32>,
    pub alpha: f32,
}

/// The parts of `icon`, back to front: our own drawings (`tools/icons`, their ideas in
/// `docs/icons/STYLE_GUIDE.md`), each scaled into its slot (`assets/icons/slots.tsv`).
#[uniffi::export]
pub fn icon_shapes(icon: Icon) -> Vec<IconShape> {
    drawn::parts(icon)
        .iter()
        .map(|p| IconShape {
            points: p.points.to_vec(),
            ends: p.ends.iter().map(|&e| u32::from(e)).collect(),
            alpha: p.alpha,
        })
        .collect()
}

/// The box `icon`'s ink fills in the 50-unit box: `[x0, y0, x1, y1]`.
pub fn icon_ink(icon: Icon) -> [f32; 4] {
    let mut ink = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for part in drawn::parts(icon) {
        for &[x, y] in part.points.as_chunks::<2>().0 {
            ink = [ink[0].min(x), ink[1].min(y), ink[2].max(x), ink[3].max(y)];
        }
    }
    ink
}

/// `icon` as coverage, `size` pixels square (the 50-unit box scaled to it): how much of each pixel,
/// row by row, its parts cover at their alphas (0..255), for an interface that paints it as a
/// picture tinted with its colour.
pub fn icon_mask(icon: Icon, size: u32) -> Vec<u8> {
    use tooncraft_engine::geom::{IRect, Vec2};
    use tooncraft_engine::vector::scan::{FillRule, coverage};
    let side = size.min(4096) as usize;
    let k = side as f32 / 50.0;
    let mut out = vec![0.0f32; side * side];
    for part in drawn::parts(icon) {
        let mut outlines = Vec::new();
        let mut from = 0usize;
        for &end in part.ends {
            let end = usize::from(end);
            let ring: Vec<Vec2> = part
                .points
                .get(from * 2..end * 2)
                .unwrap_or_default()
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&[x, y]| Vec2::new(x * k, y * k))
                .collect();
            outlines.push(ring);
            from = end;
        }
        let cover = coverage(&outlines, FillRule::EvenOdd, IRect::new(0, 0, side as i32, side as i32));
        for (i, v) in out.iter_mut().enumerate() {
            let a = cover.at((i % side) as i32, (i / side) as i32) * part.alpha;
            // this part over what is under it, in the one colour
            *v = a + *v * (1.0 - a);
        }
    }
    out.into_iter().map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8).collect()
}

/// The tools' icons, in the left bar's order.
#[uniffi::export]
pub fn tool_icon(tool: crate::Tool) -> Icon {
    match tool {
        crate::Tool::Pointer => Icon::Pointer,
        crate::Tool::Selection => Icon::Selection,
        crate::Tool::Brush => Icon::Brush,
        crate::Tool::Eraser => Icon::Eraser,
        crate::Tool::Smudge => Icon::Smudge,
        crate::Tool::Fill => Icon::Fill,
        crate::Tool::Pipette => Icon::Pipette,
        crate::Tool::Text => Icon::Text,
        crate::Tool::Path => Icon::Path,
        crate::Tool::Bone => Icon::TransformBone,
        crate::Tool::Mesh => Icon::MeshTransform,
    }
}

/// The tools of the left bar, top to bottom.
#[uniffi::export]
pub fn tools() -> Vec<crate::Tool> {
    crate::Tool::ALL.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each slot in `assets/icons/slots.tsv`: its name, ink box and weight.
    fn slots() -> Vec<(String, [f32; 4], f32)> {
        include_str!("../../../assets/icons/slots.tsv")
            .lines()
            .filter(|l| !l.starts_with('#') && !l.starts_with("name\t") && !l.trim().is_empty())
            .map(|l| {
                let f: Vec<&str> = l.split('\t').collect();
                let n = |k: usize| f[k].parse::<f32>().unwrap();
                (f[0].to_owned(), [n(1), n(2), n(3), n(4)], n(5))
            })
            .collect()
    }

    #[test]
    fn every_icon_is_drawn_in_closed_outlines_inside_its_box() {
        assert_eq!(drawn::ALL.len(), 191);
        for &icon in drawn::ALL {
            let shapes = icon_shapes(icon);
            assert!(!shapes.is_empty(), "{icon:?}");
            for s in shapes {
                assert!(s.alpha > 0.0 && s.alpha <= 1.0, "{icon:?}");
                assert_eq!(s.points.len() % 2, 0, "{icon:?}");
                assert!(s.points.iter().all(|v| (0.0..=50.0).contains(v)), "{icon:?}");
                // each outline has three points or more, the last ending where the points do
                let mut from = 0;
                for &end in &s.ends {
                    assert!(end >= from + 3, "{icon:?}");
                    from = end;
                }
                assert_eq!(from as usize, s.points.len() / 2, "{icon:?}");
            }
        }
        assert_eq!(tools().len(), 9);
        assert_eq!(tool_icon(crate::Tool::Path), Icon::Path);
        assert_eq!(tool_icon(crate::Tool::Bone), Icon::TransformBone);
    }

    #[test]
    fn every_icon_fills_its_slot_keeping_its_proportions() {
        // the slots are the measured places of the icons' ink: a drawing stays inside its slot and
        // reaches across it one way or the other, centred the other way
        let slots = slots();
        assert_eq!(slots.len(), drawn::ALL.len());
        for &icon in drawn::ALL {
            let name = format!("{icon:?}");
            let (_, slot, _) = slots.iter().find(|(n, ..)| *n == name).unwrap();
            let ink = icon_ink(icon);
            let t = 0.06;
            assert!(ink[0] >= slot[0] - t && ink[1] >= slot[1] - t, "{name}: {ink:?} in {slot:?}");
            assert!(ink[2] <= slot[2] + t && ink[3] <= slot[3] + t, "{name}: {ink:?} in {slot:?}");
            let across = (ink[2] - ink[0]) >= (slot[2] - slot[0]) - 2.0 * t;
            let down = (ink[3] - ink[1]) >= (slot[3] - slot[1]) - 2.0 * t;
            assert!(across || down, "{name}: {ink:?} fills {slot:?} neither way");
            let (cx, cy) = ((ink[0] + ink[2]) / 2.0, (ink[1] + ink[3]) / 2.0);
            assert!((cx - (slot[0] + slot[2]) / 2.0).abs() < 0.1, "{name}: off centre across");
            assert!((cy - (slot[1] + slot[3]) / 2.0).abs() < 0.1, "{name}: off centre down");
        }
    }

    #[test]
    fn no_two_icons_are_drawn_alike() {
        for (k, &a) in drawn::ALL.iter().enumerate() {
            for &b in &drawn::ALL[k + 1..] {
                assert_ne!(icon_shapes(a), icon_shapes(b), "{a:?} and {b:?}");
            }
        }
    }

    #[test]
    fn redo_is_undo_mirrored() {
        // the one arrow, its head back for Undo and forward for Redo, in mirrored slots
        let (u, r) = (icon_ink(Icon::Undo), icon_ink(Icon::Redo));
        assert!((u[0] - (50.0 - r[2])).abs() < 0.05 && (u[2] - (50.0 - r[0])).abs() < 0.05, "{u:?} {r:?}");
        assert!((u[1] - r[1]).abs() < 0.05 && (u[3] - r[3]).abs() < 0.05);
        let (mu, mr) = (icon_mask(Icon::Undo, 50), icon_mask(Icon::Redo, 50));
        let mut worst = 0u8;
        for y in 0..50 {
            for x in 0..50 {
                worst = worst.max(mu[y * 50 + x].abs_diff(mr[y * 50 + 49 - x]));
            }
        }
        // the same picture to a pixel's edge
        assert!(worst < 40, "{worst}");
        let ink: u32 = mu.iter().map(|&v| u32::from(v)).sum();
        let mirrored: u32 = mr.iter().map(|&v| u32::from(v)).sum();
        assert!((ink as f32 / mirrored as f32 - 1.0).abs() < 0.01);
    }

    #[test]
    fn a_mask_covers_what_the_outlines_hold() {
        // Stop is a square: its mask's ink is its area, scaled from the box to the pixels
        let size = 100u32;
        let k = size as f32 / 50.0;
        let [x0, y0, x1, y1] = icon_ink(Icon::Stop);
        let mask = icon_mask(Icon::Stop, size);
        assert_eq!(mask.len(), (size * size) as usize);
        let ink: f32 = mask.iter().map(|&v| f32::from(v) / 255.0).sum();
        let area = (x1 - x0) * (y1 - y0) * k * k;
        // a square with its corners rounded holds a little less than its box
        assert!(ink < area && ink > area * 0.95, "{ink} of {area}");
        // inside it solid, far outside it empty
        let at = |x: f32, y: f32| mask[(y * k) as usize * size as usize + (x * k) as usize];
        assert_eq!(at((x0 + x1) / 2.0, (y0 + y1) / 2.0), 255);
        assert_eq!(at(2.0, 2.0), 0);
        // a hole is a hole: the mask icon's window is empty in its middle
        let [mx0, my0, mx1, my1] = icon_ink(Icon::Mask);
        let mask = icon_mask(Icon::Mask, size);
        let middle = mask[((my0 + my1) / 2.0 * k) as usize * size as usize + ((mx0 + mx1) / 2.0 * k) as usize];
        assert_eq!(middle, 0);
        // a faint part shows faint: the layers' back sheet
        let layers = icon_shapes(Icon::Layers);
        assert!(layers.iter().any(|s| s.alpha < 1.0) && layers.last().is_some_and(|s| s.alpha == 1.0));
    }

    #[test]
    fn the_eye_fits_the_measured_eye() {
        // a row's eye is drawn in a 38-point button; the measured eye's ink is 22 x 16 points, and
        // ours fills that box across or down, centred in the button
        let pt = 38.0 / 50.0;
        let [x0, y0, x1, y1] = icon_ink(Icon::Eye);
        let (w, h) = ((x1 - x0) * pt, (y1 - y0) * pt);
        assert!(w <= 22.1 && h <= 16.1, "{w} x {h}");
        assert!(w >= 21.9 || h >= 15.9, "{w} x {h}");
        assert!(((x0 + x1) / 2.0 - 25.0).abs() < 0.1 && ((y0 + y1) / 2.0 - 25.0).abs() < 0.1);
        // the closed eye in the same place
        let [c0, _, c1, _] = icon_ink(Icon::EyeClosed);
        assert!(((c0 + c1) / 2.0 - 25.0).abs() < 0.1);
    }

    #[test]
    fn the_slots_weigh_the_lines_as_before() {
        // a line icon's slot keeps the weight its lines had where it is shown; a solid one has none
        let slots = slots();
        let weight = |n: &str| slots.iter().find(|(k, ..)| k == n).map(|s| s.2).unwrap();
        assert_eq!(weight("Play"), 0.0);
        assert_eq!(weight("Add"), 1.6);
        assert_eq!(weight("Eye"), 2.63);
        assert!(slots.iter().all(|s| (0.0..=4.0).contains(&s.2)));
    }
}
