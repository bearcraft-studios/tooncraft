//! What each undo step is called. An undo or a redo shows a short notice over the canvas naming
//! the step it took back or took again; a step without a name shows the bare word. The log has a
//! line of each undo and redo, and of each step that takes drawings away, by the same names.

use std::borrow::Cow;

use super::{Editor, Snapshot};
use crate::save_guard::Counts;

/// What an undo step did, for the notice an undo or a redo shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    // painting and the tools
    Stroke,
    EraserStroke,
    SmudgeStroke,
    VectorStroke,
    VectorEraserStroke,
    Fill,
    Liquify,
    LiquifyReset,
    Selection,
    SoftEdge,
    PixelsCleared,
    SelectionCopied,
    SelectionCut,
    Transform,
    Flip,
    TransformReset,
    Perspective,
    Warp,
    Crop,
    Mesh,
    Bone,
    BoneBinding,
    BoneHierarchy,
    PathEdit,
    PointDeleted,
    Shape,
    TextEdit,
    TextStyle,
    TextColour,
    NewTextLayer,
    // drawings and frames
    NewDrawing,
    DrawingDuplicated,
    DrawingSplit,
    DrawingExtended,
    DrawingDeleted,
    DrawingCleared,
    DrawingsReversed,
    DrawingsMoved,
    Timing,
    DrawingsPasted,
    DrawingsLooped,
    ExtendedToEnd,
    ThumbnailFrame,
    // a drawing's layers
    NewLayer,
    LayerDeleted,
    LayerDuplicated,
    LayerCleared,
    LayerRenamed,
    Visibility,
    Lock,
    Opacity,
    BlendMode,
    TransparencyLock,
    Mask,
    MaskCreated,
    Guide,
    MergedDown,
    VisibleMerged,
    Rasterized,
    LayersSeparated,
    NewGroup,
    OrderChanged,
    LayersPasted,
    NewVectorLayer,
    NewVectorGroup,
    VectorGroupsConverted,
    PathStyle,
    PathColour,
    FillReference,
    Duplicated,
    Deleted,
    // the timeline's rows
    NewRow,
    RowDeleted,
    RowDuplicated,
    RowCleared,
    RowRenamed,
    OnionSkin,
    RowsPasted,
    RowsMerged,
    Mute,
    LoopMode,
    NewTransformLayer,
    Hierarchy,
    // keyframes
    Keyframes,
    Easing,
    KeysConverted,
    // effects
    NewEffect,
    EffectSetting,
    EffectOrder,
    EffectDeleted,
    EffectRenamed,
    EffectsPasted,
    EffectsRasterized,
    // the camera, the paper, scenes
    NewCamera,
    Camera,
    Paper,
    NewScene,
    SceneRenamed,
    SceneDuplicated,
    SceneDeleted,
    SceneMoved,
    FrameRate,
    Markers,
    // symbols and the library
    SymbolCreated,
    Symbol,
    SymbolInserted,
    NewClip,
    ClipRenamed,
    LibraryDuplicated,
    LibraryDeleted,
    LibraryCut,
    LibraryPasted,
    NewFolder,
    LibraryMoved,
    // bringing things in
    Import,
    PsdImport,
    SvgImport,
    SoundAdded,
    SoundSplit,
    Volume,
    SoundOffset,
    MediaDeleted,
    // what a plugin did, one step a message
    Plugin,
}

impl Step {
    /// The step's name as the notice shows it.
    pub fn label(self) -> &'static str {
        use Step as S;
        match self {
            S::Stroke => "Stroke",
            S::EraserStroke => "Erasing",
            S::SmudgeStroke => "Smudging",
            S::VectorStroke => "Vector Stroke",
            S::VectorEraserStroke => "Vector Erasing",
            S::Fill => "Fill",
            S::Liquify => "Liquify",
            S::LiquifyReset => "Liquify Reset",
            S::Selection => "Selection",
            S::SoftEdge => "Soft Edge",
            S::PixelsCleared => "Pixels Cleared",
            S::SelectionCopied => "Selection Copied",
            S::SelectionCut => "Selection Cut",
            S::Transform => "Transform",
            S::Flip => "Flip",
            S::TransformReset => "Transform Reset",
            S::Perspective => "Perspective",
            S::Warp => "Warp",
            S::Crop => "Crop",
            S::Mesh => "Mesh",
            S::Bone => "Bone",
            S::BoneBinding => "Bone Binding",
            S::BoneHierarchy => "Bone Order",
            S::PathEdit => "Path Edit",
            S::PointDeleted => "Point Deleted",
            S::Shape => "Shape",
            S::TextEdit => "Text",
            S::TextStyle => "Text Style",
            S::TextColour => "Text Colour",
            S::NewTextLayer => "New Text Layer",
            S::NewDrawing => "New Drawing",
            S::DrawingDuplicated => "Drawing Duplicated",
            S::DrawingSplit => "Drawing Split",
            S::DrawingExtended => "Drawing Extended",
            S::DrawingDeleted => "Drawing Deleted",
            S::DrawingCleared => "Drawing Cleared",
            S::DrawingsReversed => "Drawings Reversed",
            S::DrawingsMoved => "Drawings Moved",
            S::Timing => "Timing",
            S::DrawingsPasted => "Drawings Pasted",
            S::DrawingsLooped => "Drawings Looped",
            S::ExtendedToEnd => "Extended to End",
            S::ThumbnailFrame => "Thumbnail Frame",
            S::NewLayer => "New Layer",
            S::LayerDeleted => "Layer Deleted",
            S::LayerDuplicated => "Layer Duplicated",
            S::LayerCleared => "Layer Cleared",
            S::LayerRenamed => "Layer Renamed",
            S::Visibility => "Visibility",
            S::Lock => "Lock",
            S::Opacity => "Opacity",
            S::BlendMode => "Blend Mode",
            S::TransparencyLock => "Transparency Lock",
            S::Mask => "Mask",
            S::MaskCreated => "Mask Created",
            S::Guide => "Guide",
            S::MergedDown => "Merged Down",
            S::VisibleMerged => "Visible Merged",
            S::Rasterized => "Rasterized",
            S::LayersSeparated => "Layers Separated",
            S::NewGroup => "New Group",
            S::OrderChanged => "Order",
            S::LayersPasted => "Layers Pasted",
            S::NewVectorLayer => "New Vector Layer",
            S::NewVectorGroup => "New Vector Group",
            S::VectorGroupsConverted => "Vector Groups Converted",
            S::PathStyle => "Path Style",
            S::PathColour => "Path Colour",
            S::FillReference => "Fill Reference",
            S::Duplicated => "Duplicated",
            S::Deleted => "Deleted",
            S::NewRow => "New Row",
            S::RowDeleted => "Row Deleted",
            S::RowDuplicated => "Row Duplicated",
            S::RowCleared => "Row Cleared",
            S::RowRenamed => "Row Renamed",
            S::OnionSkin => "Onion Skin",
            S::RowsPasted => "Rows Pasted",
            S::RowsMerged => "Rows Merged",
            S::Mute => "Mute",
            S::LoopMode => "Loop Mode",
            S::NewTransformLayer => "New Transform Layer",
            S::Hierarchy => "Parenting",
            S::Keyframes => "Keyframes",
            S::Easing => "Easing",
            S::KeysConverted => "Keys Converted",
            S::NewEffect => "New Effect",
            S::EffectSetting => "Effect Setting",
            S::EffectOrder => "Effect Order",
            S::EffectDeleted => "Effect Deleted",
            S::EffectRenamed => "Effect Renamed",
            S::EffectsPasted => "Effects Pasted",
            S::EffectsRasterized => "Effects Rasterized",
            S::NewCamera => "New Camera",
            S::Camera => "Camera",
            S::Paper => "Paper",
            S::NewScene => "New Scene",
            S::SceneRenamed => "Scene Renamed",
            S::SceneDuplicated => "Scene Duplicated",
            S::SceneDeleted => "Scene Deleted",
            S::SceneMoved => "Scene Moved",
            S::FrameRate => "Frame Rate",
            S::Markers => "Markers",
            S::SymbolCreated => "Symbol Created",
            S::Symbol => "Symbol",
            S::SymbolInserted => "Symbol Inserted",
            S::NewClip => "New Clip",
            S::ClipRenamed => "Clip Renamed",
            S::LibraryDuplicated => "Library Duplicated",
            S::LibraryDeleted => "Library Deleted",
            S::LibraryCut => "Library Cut",
            S::LibraryPasted => "Library Pasted",
            S::NewFolder => "New Folder",
            S::LibraryMoved => "Library Moved",
            S::Import => "Import",
            S::PsdImport => "PSD Import",
            S::SvgImport => "SVG Import",
            S::SoundAdded => "Sound Added",
            S::SoundSplit => "Sound Split",
            S::Volume => "Volume",
            S::SoundOffset => "Sound Offset",
            S::MediaDeleted => "Media Deleted",
            S::Plugin => "Plugin",
        }
    }
}

/// The notice an undo (`redo` false) or a redo of the step `name` shows: the verb, then the step's
/// name; the verb alone for a step without one.
pub fn notice(redo: bool, name: Option<Step>) -> String {
    let verb = if redo { "Redone" } else { "Undone" };
    match name {
        Some(s) => format!("{verb}: {}", s.label()),
        None => verb.to_owned(),
    }
}

/// The step `name` in the log's words, for the line of an undo or a redo of it: its name, or "a
/// step".
pub(super) fn told(name: Option<Step>) -> Cow<'static, str> {
    Cow::Borrowed(name.map_or("a step", Step::label))
}

impl Step {
    /// Whether the step takes away what was drawn or holds drawings (rows, drawings, layers, scenes,
    /// effects deleted, cleared or merged): the log says what it left.
    fn takes_away(self) -> bool {
        use Step as S;
        matches!(
            self,
            S::RowDeleted
                | S::DrawingDeleted
                | S::LayerDeleted
                | S::Deleted
                | S::RowCleared
                | S::DrawingCleared
                | S::LayerCleared
                | S::PixelsCleared
                | S::SelectionCut
                | S::SceneDeleted
                | S::EffectDeleted
                | S::LibraryDeleted
                | S::LibraryCut
                | S::MediaDeleted
                | S::MergedDown
                | S::VisibleMerged
                | S::RowsMerged
                | S::Rasterized
                | S::EffectsRasterized
        )
    }
}

impl Editor {
    /// The log's line of an undo (`redo` false) or a redo: what it took back (or did again; none:
    /// there was nothing), and who asked, when that is known. The trail has how many steps are left
    /// too.
    pub(super) fn tell_undo(&self, redo: bool, who: Option<&'static str>, what: Option<&str>) {
        let (kind, verb) = if redo { ("redo", "redone") } else { ("undo", "undone") };
        let mut line = match what {
            Some(what) => format!("{what} {verb}"),
            None => format!("nothing to {kind}"),
        };
        if let Some(who) = who {
            line.push_str(&format!(" by {who}"));
        }
        let steps = format!("{line} ({} steps left to undo)", self.history.len());
        crate::applog::note_and_trail(log::Level::Info, kind, crate::applog::actions::UNDOS, &line, &steps);
    }

    /// Step `name` just done, the editor `before` it: one that takes something away has a line in
    /// the log of what the project held before it and holds now, in the words of a save's line.
    pub(super) fn tell_taken_away(&self, name: Step, before: &Snapshot) {
        if !name.takes_away() {
            return;
        }
        let line = format!(
            "{} with the {}: {} before, {} now",
            name.label(),
            crate::applog::input::tool_name(self.tool),
            Counts::of(&before.project).line(),
            Counts::of(&self.project).line()
        );
        crate::applog::note_with(log::Level::Info, "deleted", crate::applog::actions::UNDOS, &line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every step, for the tests (kept in the enum's order).
    const ALL: &[Step] = &[
        Step::Stroke,
        Step::EraserStroke,
        Step::SmudgeStroke,
        Step::VectorStroke,
        Step::VectorEraserStroke,
        Step::Fill,
        Step::Liquify,
        Step::LiquifyReset,
        Step::Selection,
        Step::SoftEdge,
        Step::PixelsCleared,
        Step::SelectionCopied,
        Step::SelectionCut,
        Step::Transform,
        Step::Flip,
        Step::TransformReset,
        Step::Perspective,
        Step::Warp,
        Step::Crop,
        Step::Mesh,
        Step::Bone,
        Step::BoneBinding,
        Step::BoneHierarchy,
        Step::PathEdit,
        Step::PointDeleted,
        Step::Shape,
        Step::TextEdit,
        Step::TextStyle,
        Step::TextColour,
        Step::NewTextLayer,
        Step::NewDrawing,
        Step::DrawingDuplicated,
        Step::DrawingSplit,
        Step::DrawingExtended,
        Step::DrawingDeleted,
        Step::DrawingCleared,
        Step::DrawingsReversed,
        Step::DrawingsMoved,
        Step::Timing,
        Step::DrawingsPasted,
        Step::DrawingsLooped,
        Step::ExtendedToEnd,
        Step::ThumbnailFrame,
        Step::NewLayer,
        Step::LayerDeleted,
        Step::LayerDuplicated,
        Step::LayerCleared,
        Step::LayerRenamed,
        Step::Visibility,
        Step::Lock,
        Step::Opacity,
        Step::BlendMode,
        Step::TransparencyLock,
        Step::Mask,
        Step::MaskCreated,
        Step::Guide,
        Step::MergedDown,
        Step::VisibleMerged,
        Step::Rasterized,
        Step::LayersSeparated,
        Step::NewGroup,
        Step::OrderChanged,
        Step::LayersPasted,
        Step::NewVectorLayer,
        Step::NewVectorGroup,
        Step::VectorGroupsConverted,
        Step::PathStyle,
        Step::PathColour,
        Step::FillReference,
        Step::Duplicated,
        Step::Deleted,
        Step::NewRow,
        Step::RowDeleted,
        Step::RowDuplicated,
        Step::RowCleared,
        Step::RowRenamed,
        Step::OnionSkin,
        Step::RowsPasted,
        Step::RowsMerged,
        Step::Mute,
        Step::LoopMode,
        Step::NewTransformLayer,
        Step::Hierarchy,
        Step::Keyframes,
        Step::Easing,
        Step::KeysConverted,
        Step::NewEffect,
        Step::EffectSetting,
        Step::EffectOrder,
        Step::EffectDeleted,
        Step::EffectRenamed,
        Step::EffectsPasted,
        Step::EffectsRasterized,
        Step::NewCamera,
        Step::Camera,
        Step::Paper,
        Step::NewScene,
        Step::SceneRenamed,
        Step::SceneDuplicated,
        Step::SceneDeleted,
        Step::SceneMoved,
        Step::FrameRate,
        Step::Markers,
        Step::SymbolCreated,
        Step::Symbol,
        Step::SymbolInserted,
        Step::NewClip,
        Step::ClipRenamed,
        Step::LibraryDuplicated,
        Step::LibraryDeleted,
        Step::LibraryCut,
        Step::LibraryPasted,
        Step::NewFolder,
        Step::LibraryMoved,
        Step::Import,
        Step::PsdImport,
        Step::SvgImport,
        Step::SoundAdded,
        Step::SoundSplit,
        Step::Volume,
        Step::SoundOffset,
        Step::MediaDeleted,
        Step::Plugin,
    ];

    #[test]
    fn every_step_has_a_short_name_of_its_own() {
        let mut seen = std::collections::HashSet::new();
        for s in ALL {
            let l = s.label();
            assert!(!l.is_empty() && l.len() <= 24, "{s:?}: {l:?}");
            assert!(l.chars().next().is_some_and(char::is_uppercase), "{s:?}: {l:?}");
            assert!(seen.insert(l), "{s:?} shares its name {l:?}");
        }
        assert_eq!(seen.len(), ALL.len());
    }

    #[test]
    fn the_notice_names_the_step_or_shows_the_bare_word() {
        assert_eq!(notice(false, Some(Step::Stroke)), "Undone: Stroke");
        assert_eq!(notice(true, Some(Step::NewLayer)), "Redone: New Layer");
        assert_eq!(notice(false, None), "Undone");
        assert_eq!(notice(true, None), "Redone");
    }
}
