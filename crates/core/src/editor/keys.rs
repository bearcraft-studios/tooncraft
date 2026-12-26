//! The editor's keyframes: the property rows keyframe mode shows (each effect of the row and then
//! of the layer, in their order, under a header with the effect's kind: its keyable settings, a
//! rig's selected bone's while the bone tool is in hand; then the layer's own, under a header with
//! its kind while it or its row has effects; with Settings' Only Show Properties of the Selected
//! Effect, the layer's selected effect's alone), groups (Scale, a shadow's Offset, Control Points
//! and each point) opened into their rows and closed again from the row's menu, selecting rows and
//! keys (see [`select`]), Add Keyframe, Delete Keyframe and Delete Keyframes, the easing of the keys
//! selected, and the opacity slider keying where keys are kept. The camera's, a transform layer's,
//! a group of rows' and the paper's rows show their own (Position, Rotation, Scale, a group's
//! Opacity; Color) under their effects', their keys counting the scene's frames from 0.
//!
//! The rows show in blocks, each under its timeline row (see [`blocks`]): the selected row's (and
//! those selected beside it), or with Settings' Show Keyframes for: All Layers every row's.
//!
//! Rows are selected by what they are, across blocks, and apart from keys: a tap on a row's label
//! selects it alone (on a selected row it opens the row's menu instead), as a tap on one of its
//! keys does; the keys keep their selection through a label's tap. A tap on a header selects it and
//! every row under it (again: the header's menu); a header is selected as a row is, so a swipe puts
//! it alone among the selected or takes it out. A tap or swipe in another row's block selects that
//! row first; the rows selected stay selected while another row is. Keys are selected in the
//! selected row's block only.
//! Add Keyframe keys every selected row at the current frame; Delete Keyframe takes each selected
//! row's selected keys (a row without any: its key at the current frame); the easing popover shows
//! the first selected key's curve and sets every selected key's (a selected row without any: its key
//! at or before the current frame); with no key to show, the curves button brings an alert. A change
//! in how many keys the layer has lets the selected keys go; another effect selected lets the
//! selected rows go; undo and redo bring back the rows and keys selected with the step.
//!
//! Rows can be hidden (the row's "×", or Hide in its menu; a header's Hide hides every row under
//! it), by the timeline row they show under, until Show All Properties. A layer's Position opens
//! into Position X and Position Y (Expand X and Y, an undo step), and closes again while both keep
//! keys on the same frames with the same easings (Collapse X and Y).

use crate::editor::Step;
use std::collections::{BTreeSet, HashMap, HashSet};

use tooncraft_engine::easing::Easing;
use tooncraft_engine::effects::{EffectKind, TimelineEntry, default_name};
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::keyframes::{self, Channel, KeyValue, Keyframes};
use tooncraft_engine::project::{DrawingLayer, Id, PAPER_COLOUR};
use tooncraft_engine::projfile::KeptTrack;
use tooncraft_engine::text;
use tooncraft_engine::transform::Transform;
use tooncraft_engine::vector::path_layer;

use super::Editor;
use super::bone_tool::{PropertyRows, RigHost, bone_value};

mod blocks;
mod select;
mod swipe;

#[cfg(test)]
mod all_tests;
#[cfg(test)]
mod many_tests;
#[cfg(test)]
mod rows_tests;

pub(crate) use blocks::{HomeOf, KeyHome};
pub(crate) use select::{CopiedKeys, KeyDrag};
pub use select::{KeyMenuAction, key_menu_action_label};
pub(crate) use swipe::LabelPress;
pub use swipe::{KeyLabelRelease, KeyLabelSlide};

/// A property row: its label, the channels it stands for, the effect whose keys they are (none: the
/// home's own), the header shown above it (on a section's first row), the group it stands for when
/// it opens, the open group it came from, whose keys they are (the effect's, else the shown layer's,
/// the row's or the paper's clip's id), the header its section shows (none: no header), its block's
/// home and the id of the timeline row it shows under.
struct KeySpec {
    label: String,
    channels: Vec<String>,
    rig: Option<RigHost>,
    header: Option<String>,
    group: Option<KeyGroup>,
    parent: Option<KeyGroup>,
    owner: Option<Id>,
    section: Option<String>,
    home: KeyHome,
    row_id: Id,
}

/// Where a block's rows go: its home and the id of the timeline row it shows under.
#[derive(Clone, Copy)]
struct BlockAt {
    home: KeyHome,
    row_id: Id,
}

impl KeySpec {
    /// A row of `owner`'s keys in a section headed `section`, standing for `channels`, in block `at`.
    fn plain(
        label: String,
        channels: Vec<String>,
        rig: Option<RigHost>,
        owner: Option<Id>,
        section: &Option<String>,
        at: BlockAt,
    ) -> Self {
        KeySpec {
            label,
            channels,
            rig,
            header: None,
            group: None,
            parent: None,
            owner,
            section: section.clone(),
            home: at.home,
            row_id: at.row_id,
        }
    }

    /// The row as the selection keeps it.
    fn pick(&self) -> RowPick {
        (self.row_id, self.track())
    }

    /// Its section's header as the selection keeps it.
    fn header_pick(&self) -> RowPick {
        (self.row_id, KeyTrack::header(self.owner))
    }

    /// Whose keys it shows: its home and the effect.
    fn keys_box(&self) -> KeysBox {
        (self.home, self.rig)
    }

    /// What the row is, for hiding and for following it as rows come and go: whose keys and its
    /// id there (a group's, else its channel's; a row of several channels by their stem).
    fn track(&self) -> KeyTrack {
        let id = match (&self.group, self.channels.as_slice()) {
            (Some(g), _) => g.id.clone(),
            (None, [one]) => one.clone(),
            (None, [first, ..]) => match first.split_once(',') {
                // a bone's position: its group
                Some(("bx", bone)) => format!("bpos,{bone}"),
                Some((stem, _)) => stem.to_owned(),
                None => first.clone(),
            },
            (None, []) => self.label.clone(),
        };
        KeyTrack { owner: self.owner, id }
    }
}

/// A row of keyframe mode as the project keeps it: whose keys (an effect's, else the shown layer's
/// or the camera's id) and its id there (a channel, a group, or [`HEADER_TRACK`] for a section's
/// header).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeyTrack {
    pub owner: Option<Id>,
    pub id: String,
}

/// Rows of keyframe mode as a project file keeps them, by the timeline row they show under.
pub(super) type KeptRows = Vec<(Id, Vec<KeptTrack>)>;

/// The id a section's header goes by.
pub const HEADER_TRACK: &str = "property_group";

impl KeyTrack {
    fn header(owner: Option<Id>) -> KeyTrack {
        KeyTrack { owner, id: HEADER_TRACK.to_owned() }
    }
}

/// A property row (or a section's header, by [`HEADER_TRACK`]) as the selection keeps it: the id
/// of the timeline row it shows under and what it is there.
pub(super) type RowPick = (Id, KeyTrack);

/// Whose keys a row shows: its block's home and the effect (none: the home's own).
pub(super) type KeysBox = (KeyHome, Option<RigHost>);

/// A group of property rows that can be opened: the timeline row it shows under, the effect or
/// layer it belongs to, and its id there (`s`, `os`, `c`, `c,1,2` …).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct KeyGroup {
    row: Id,
    owner: Id,
    id: String,
}

/// What a property row's menu offers (the second tap on a picked row or header).
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum KeyRowAction {
    /// The row (or the header and every row under it) hidden.
    Hide,
    /// Every row hidden under the timeline row shown again.
    ShowAllProperties,
    /// Position made Position X and Position Y.
    ExpandXY,
    /// Position X and Position Y made one Position again.
    CollapseXY,
    /// The open group the row came from closed back into one row.
    CollapseGroup,
    /// The row's group opened into its rows.
    ExpandGroup,
    /// Every key of every selected row put on the clipboard.
    Copy,
    /// The copied keys pasted into the selected rows on their own frames.
    Paste,
    /// Every key of every selected row deleted.
    DeleteKeyframes,
    /// An older file's keys of a path layer's whole paths made keys of each point (asked first).
    MigrateLegacyKeyframes,
}

#[uniffi::export]
pub fn key_row_action_label(action: KeyRowAction) -> String {
    match action {
        KeyRowAction::Hide => "Hide",
        KeyRowAction::ShowAllProperties => "Show All Properties",
        KeyRowAction::ExpandXY => "Expand X and Y",
        KeyRowAction::CollapseXY => "Collapse X and Y",
        KeyRowAction::CollapseGroup => "Collapse Property Group",
        KeyRowAction::ExpandGroup => "Expand Property Group",
        KeyRowAction::Copy => "Copy",
        KeyRowAction::Paste => "Paste",
        KeyRowAction::DeleteKeyframes => "Delete Keyframes",
        KeyRowAction::MigrateLegacyKeyframes => "Migrate Legacy Keyframes",
    }
    .to_owned()
}

/// The title of the alert the curves button brings when no key is selected to show.
pub const NO_KEY_TO_EASE: &str = "Select a keyframe to change its curve.";

/// The header over a layer's own rows, the umbrella row (shown while it or its row has effects, or
/// always with Umbrella Row Visibility at Always Visible).
fn kind_name(l: &DrawingLayer) -> &'static str {
    if l.is_text() {
        "Text Layer"
    } else if l.is_path() {
        "Path Layer"
    } else if l.is_vector() {
        "Vector Layer"
    } else if l.is_symbol() {
        "Symbol Layer"
    } else if l.is_group() {
        "Group Layer"
    } else {
        "Pixel Layer"
    }
}

/// Scale's row, opening into Scale X and Scale Y.
fn scale_group() -> TimelineEntry {
    TimelineEntry::group(
        "s",
        "Scale",
        vec![TimelineEntry::leaf(keyframes::SCALE_X, "Scale X"), TimelineEntry::leaf(keyframes::SCALE_Y, "Scale Y")],
    )
}

/// The property rows a pixel or vector layer shows, top to bottom: their names and the channels
/// each stands for (Scale both of its own).
pub const KEY_ROWS: [(&str, &[&str]); 4] = [
    ("Position", &[keyframes::POSITION]),
    ("Rotation", &[keyframes::ROTATION]),
    ("Scale", &[keyframes::SCALE_X, keyframes::SCALE_Y]),
    ("Opacity", &[keyframes::OPACITY]),
];

/// Whether `keys` keep their position as Position X and Position Y (Expand X and Y): a channel of
/// either, even without keys, while Position itself has none.
pub(super) fn position_split(keys: &Keyframes) -> bool {
    keys.channel(keyframes::POSITION).is_none()
        && keys.channels.iter().any(|c| c.id == keyframes::POSITION_X || c.id == keyframes::POSITION_Y)
}

/// The transform's rows (`take` of Position, Rotation, Scale and Opacity), Position as Position X
/// and Position Y when `split`.
fn transform_rows(take: usize, split: bool) -> Vec<(String, Vec<String>)> {
    let mut rows = Vec::new();
    for (label, ids) in KEY_ROWS.iter().take(take) {
        if split && **ids == [keyframes::POSITION] {
            rows.push(("Position X".to_owned(), vec![keyframes::POSITION_X.to_owned()]));
            rows.push(("Position Y".to_owned(), vec![keyframes::POSITION_Y.to_owned()]));
        } else {
            rows.push(((*label).to_owned(), ids.iter().map(|c| (*c).to_owned()).collect()));
        }
    }
    rows
}

/// The property rows `layer` shows, top to bottom: their names and the channels each stands for.
/// A path layer adds Control Points and Corner Radius (one row each for all its points; an older
/// file's whole-path keys as Control Points alone), Fill Color, Stroke Color, Stroke Width, Start
/// Trim and End Trim after Opacity; a text layer Font Size, Line Spacing, Letter Spacing, Color,
/// Stroke Color, Stroke Width and Trim; a symbol layer Time (the frame of its clip it shows).
fn key_row_specs(layer: Option<&DrawingLayer>) -> Vec<(String, Vec<String>)> {
    let own = |label: &str, ids: &[&str]| (label.to_owned(), ids.iter().map(|c| (*c).to_owned()).collect::<Vec<_>>());
    let mut rows = transform_rows(KEY_ROWS.len(), layer.is_some_and(|l| position_split(&l.keyframes)));
    let Some(layer) = layer else { return rows };
    if layer.symbol.is_some() {
        rows.push(own("Time", &[tooncraft_engine::symbol::TIME]));
    }
    if let Some(art) = &layer.path {
        if layer.keyframes.channel(path_layer::LEGACY_PATH).is_some() {
            rows.push(own("Control Points", &[path_layer::LEGACY_PATH]));
        } else {
            let points = art.points();
            rows.push((
                "Control Points".to_owned(),
                points.iter().map(|&(s, p)| path_layer::point_channel(s, p)).collect(),
            ));
            rows.push((
                "Corner Radius".to_owned(),
                points.iter().map(|&(s, p)| path_layer::corner_channel(s, p)).collect(),
            ));
        }
        for (label, id) in [
            ("Fill Color", path_layer::FILL),
            ("Stroke Color", path_layer::STROKE),
            ("Stroke Width", path_layer::STROKE_WIDTH),
            ("Start Trim", path_layer::START_TRIM),
            ("End Trim", path_layer::END_TRIM),
        ] {
            rows.push(own(label, &[id]));
        }
    }
    if layer.text.is_some() {
        for (label, id) in [
            ("Font Size", text::FONT_SIZE),
            ("Line Spacing", text::LINE_SPACING),
            ("Letter Spacing", text::LETTER_SPACING),
            ("Color", text::COLOUR),
            ("Stroke Color", text::STROKE_COLOUR),
            ("Stroke Width", text::STROKE_WIDTH),
            ("Trim", text::END_TRIM),
        ] {
            rows.push(own(label, &[id]));
        }
    }
    rows
}

/// One property row of keyframe mode.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct KeyRowInfo {
    pub label: String,
    /// The frames (of the scene, from 1) its keys are on.
    pub keys: Vec<u32>,
    pub selected: bool,
    /// The frames of its selected keys (where they are being dragged to while a drag moves them).
    pub picked: Vec<u32>,
    /// The header on the line above it (the first row of an effect's rows: the effect's name; of
    /// the layer's own while effects' rows are shown: its kind).
    pub header: Option<String>,
    /// Its header is selected.
    pub header_selected: bool,
    /// The timeline row its block shows under: its place among the scene's rows (the paper's: one
    /// past the last).
    pub block: u32,
    /// The line it is on in its block, under its timeline row, headers counted (a row is a line
    /// tall).
    pub line: u32,
    /// Its "×" shows (it hides the row): on every row while its block has two lines or more.
    pub closable: bool,
    /// The frames its band covers while it is selected (and its header's band): its drawing's, or
    /// the scene's for a row that shows itself.
    pub span_start: u32,
    pub span_length: u32,
}

/// The property rows and keys selected in keyframe mode, by what they are (so they stay selected
/// wherever they show, and while they don't).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct KeyPick {
    /// The row tapped last (its label's menu acts on it), one of `rows`; a header's (`header`) one
    /// of `headers`.
    pub row: Option<RowPick>,
    /// `row` is a header, tapped last (its menu acts on the header and every row under it).
    pub header: bool,
    /// Every selected row.
    pub rows: BTreeSet<RowPick>,
    /// Every selected header.
    pub headers: BTreeSet<RowPick>,
    /// The selected keys: each its row and its frame as that row's keys count (from the drawing's
    /// first, 0).
    pub keys: BTreeSet<(RowPick, i64)>,
    /// The timeline row and the current drawing (their ids) the keys were selected on: on another,
    /// none are. Another timeline row selected lets them go.
    pub of: Option<(Option<Id>, Option<Id>)>,
    /// The key menu, due after a tap (see [`select`]).
    pub menu: Option<select::KeyMenuOn>,
}

/// The value a property holds where it has no keys: the plain value (`t` the transform, with
/// `opacity`).
fn plain(t: &Transform, opacity: f32, channel: &str) -> Option<KeyValue> {
    match channel {
        keyframes::POSITION => Some(KeyValue::Point { at: t.position, inward: Vec2::ZERO, outward: Vec2::ZERO }),
        keyframes::POSITION_X => Some(KeyValue::Float(t.position.x)),
        keyframes::POSITION_Y => Some(KeyValue::Float(t.position.y)),
        keyframes::ROTATION => Some(KeyValue::Float(t.rotation)),
        keyframes::SCALE_X => Some(KeyValue::Float(t.scale.x)),
        keyframes::SCALE_Y => Some(KeyValue::Float(t.scale.y)),
        keyframes::OPACITY => Some(KeyValue::Float(opacity)),
        _ => None,
    }
}

/// The value of `channel` at `local`: its keys' there, else the plain value. A position keeps
/// its motion path's handles where a key sits.
pub(super) fn value_at(layer: &DrawingLayer, channel: &str, local: i64) -> Option<KeyValue> {
    values_at(layer, &layer.keyframes, &[channel], local).pop().flatten()
}

/// The values of `channels` at `local` with keys `keys` in place of the layer's own, in their
/// order, each as [`value_at`] has it (a path's worked out once for them all).
fn values_at(layer: &DrawingLayer, keys: &Keyframes, channels: &[&str], local: i64) -> Vec<Option<KeyValue>> {
    let of_path = layer.path.as_ref().map(|art| art.values_at(keys, channels, local));
    let mut of_path = of_path.unwrap_or_default().into_iter();
    let value = |channel: &str| {
        // a symbol's Time: its key there, else the frame its keys or its own time give (whole)
        if channel == tooncraft_engine::symbol::TIME
            && let Some(u) = &layer.symbol
        {
            let c = keys.channel(channel);
            if let Some(k) = c.and_then(|c| c.keys.iter().find(|k| k.frame == local)) {
                return Some(k.value.clone());
            }
            let shown = c.and_then(|c| c.float_at(local)).map_or(i64::from(u.time), |v| v.trunc() as i64);
            return Some(KeyValue::Int(shown));
        }
        let of_text = layer.text.as_ref().and_then(|art| art.value_at(keys, channel, local));
        of_text.or_else(|| value_of(&layer.transform, layer.opacity, keys, channel, local))
    };
    channels.iter().map(|c| of_path.next().flatten().or_else(|| value(c))).collect()
}

/// The values of an effect's `channels` at `local` with keys `keys` (a bone's where a channel has
/// no keys its rest value, a point's its plain place), in their order.
fn effect_values(kind: &EffectKind, keys: &Keyframes, channels: &[&str], local: i64) -> Vec<Option<KeyValue>> {
    if let EffectKind::Bones(bones) = kind {
        return channels.iter().map(|c| bone_value(bones, keys, c, local)).collect();
    }
    let shown = kind.keyed(keys, local);
    channels.iter().map(|c| shown.channel_value(c)).collect()
}

/// The value of `channel` at `local` in `keys` over the plain transform `t` and `opacity`.
pub(super) fn value_of(t: &Transform, opacity: f32, keys: &Keyframes, channel: &str, local: i64) -> Option<KeyValue> {
    let plain = || plain(t, opacity, channel);
    let Some(c) = keys.channel(channel) else { return plain() };
    if c.kind == keyframes::POINT {
        if let Some(k) = c.keys.iter().find(|k| k.frame == local) {
            return Some(k.value.clone());
        }
        return c
            .point_at(local)
            .map(|at| KeyValue::Point { at, inward: Vec2::ZERO, outward: Vec2::ZERO })
            .or_else(plain);
    }
    c.float_at(local).map(KeyValue::Float).or_else(plain)
}

/// The kind of value `channel` keeps.
fn kind_of(channel: &str) -> u8 {
    match channel {
        keyframes::POSITION => keyframes::POINT,
        tooncraft_engine::symbol::TIME => keyframes::INT,
        path_layer::FILL | path_layer::STROKE => keyframes::FILL,
        path_layer::LEGACY_PATH => keyframes::LEGACY_PATH,
        c if c.starts_with("cp,") => keyframes::POINT,
        _ => keyframes::FLOAT,
    }
}

/// The values of channels at a frame in a row's keys, in their order (the plain value where one has
/// none). All that are wanted are asked for at once: a path has a channel for each of its points,
/// thousands of them, and the whole path worked out again for each held the app up for good.
type ValuesAt<'a> = dyn Fn(&Keyframes, &[&str], i64) -> Vec<Option<KeyValue>> + 'a;

/// Which of `rows` (each its channels) have each channel, by its id: many channels are told apart
/// at once.
fn rows_with<'a>(rows: impl IntoIterator<Item = &'a [String]>) -> HashMap<&'a str, Vec<usize>> {
    let mut out: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, channels) in rows.into_iter().enumerate() {
        for c in channels {
            out.entry(c).or_default().push(i);
        }
    }
    out
}

/// The channels of `rows`, each once, in the order first named.
fn channels_in<'a>(rows: impl IntoIterator<Item = &'a KeySpec>) -> Vec<&'a str> {
    let mut seen = HashSet::new();
    rows.into_iter().flat_map(|s| &s.channels).map(String::as_str).filter(|c| seen.insert(*c)).collect()
}

/// Those of `channels` without a key at `local` in `keys`.
fn unkeyed<'a>(keys: &Keyframes, channels: &[&'a str], local: i64) -> Vec<&'a str> {
    let found = keys.channels_of(channels);
    let keyed: HashSet<&str> = found.into_iter().filter(|c| c.key_at(local).is_some()).map(|c| c.id.as_str()).collect();
    channels.iter().copied().filter(|c| !keyed.contains(c)).collect()
}

/// The kind of value a channel keeping `value` keeps: a colour (`{"r", "g", "b"}` with `"a"` for one
/// with alpha: a text layer's, an effect's) as one, a whole number (a pixelate's size) as one,
/// whatever its channel's id; else as `channel` says.
fn value_kind(value: &KeyValue, channel: &str) -> u8 {
    match value {
        KeyValue::Other(v) if v.get("r").is_some() && v.get("a").is_none() => keyframes::RGB,
        KeyValue::Other(v) if v.get("r").is_some() => keyframes::RGBA,
        KeyValue::Int(_) => keyframes::INT,
        _ => kind_of(channel),
    }
}

/// Keys `channel` at `local` with `value` (the first key also on frame 0 when `first` asks and
/// the channel had none).
pub(super) fn key(
    k: &mut Keyframes,
    channel: &str,
    local: i64,
    value: KeyValue,
    easing: &Easing,
    first: Option<KeyValue>,
) {
    if let Some(c) = k.channel_mut(channel, value_kind(&value, channel)) {
        put_key(c, local, value, easing, first);
    }
}

/// Keys many channels at `local`, each `(channel, value, first)` as [`key`] does, all at once.
/// Whether there were any.
pub(super) fn key_all<'a>(
    k: &mut Keyframes,
    local: i64,
    values: impl IntoIterator<Item = (&'a str, KeyValue, Option<KeyValue>)>,
    easing: &Easing,
) -> bool {
    let mut any = false;
    let wanted = values.into_iter().map(|(c, value, first)| (c, value_kind(&value, c), (value, first)));
    k.channels_mut(wanted, |c, (value, first)| {
        put_key(c, local, value, easing, first);
        any = true;
    });
    any
}

/// Puts `value` on channel `c` at `local` (see [`key`]).
fn put_key(c: &mut Channel, local: i64, value: KeyValue, easing: &Easing, first: Option<KeyValue>) {
    if c.keys.is_empty()
        && local != 0
        && let Some(base) = first
    {
        c.set(0, base, easing);
    }
    c.set(local, value, easing);
}

impl Editor {
    /// Settings › General › Keyframes: whether changes add keys, whether a first key also goes
    /// on the drawing's first frame.
    pub fn set_keyframe_settings(&mut self, auto: bool, first_frame: bool) {
        self.auto_keys = auto;
        self.first_frame_key = first_frame;
    }

    /// Settings › General › Only Show Properties of the Selected Effect.
    pub fn set_only_selected_effect(&mut self, on: bool) {
        if self.only_selected_effect != on {
            self.only_selected_effect = on;
            self.changed();
        }
    }

    /// The property rows of every block shown, top to bottom (see [`Editor::key_homes`]).
    fn key_specs(&self) -> Vec<KeySpec> {
        let bones = self.bone_key_specs();
        let mut out = Vec::new();
        for home in self.key_homes() {
            out.extend(self.block_specs(home, bones.as_ref()));
        }
        out
    }

    /// The property rows of the block at `home`: each effect of the row and then of the layer, in
    /// their order, under a header with the effect's kind (a rig's: its selected bone's while the
    /// bone tool is in hand, `bones`; one without rows shows nothing), then the home's own, headed
    /// with its kind while it or its row has effects (always, with Settings' Umbrella Row
    /// Visibility at Always Visible). With Only Show Properties with Keyframes, only the rows with
    /// keys. With Only Show Properties of the Selected
    /// Effect on and the home's own list holding the selected effect, that effect's rows alone,
    /// unheaded. Open groups show their rows in their place. Rows hidden under the timeline row are
    /// left out (a hidden group with its rows, a hidden header with its section), and a section left
    /// without rows loses its header.
    fn block_specs(&self, home: KeyHome, bones: Option<&(RigHost, PropertyRows)>) -> Vec<KeySpec> {
        let mut out = Vec::new();
        let Some(row_id) = self.home_row_id(home) else { return out };
        let at = BlockAt { home, row_id };
        let hidden = self.key_hidden_under(row_id);
        let hides = |owner: Option<Id>, section: &Option<String>| {
            section.is_some() && hidden.contains(&KeyTrack::header(owner))
        };
        let alone = self
            .effect_pick
            .filter(|_| self.only_selected_effect)
            .filter(|id| self.home_shown_effects(home).is_some_and(|l| l.iter().any(|e| e.id == *id)));
        let mut effects = false;
        for row in [true, false] {
            for e in self.home_effects(home, row).into_iter().flatten() {
                effects = true;
                if alone.is_some_and(|id| id != e.id) {
                    continue;
                }
                let host = RigHost { row, effect: e.id };
                let section = alone.is_none().then(|| default_name(e.kind.file_kind()).to_owned());
                if hides(Some(e.id), &section) {
                    continue;
                }
                match bones.filter(|(h, _)| *h == host) {
                    Some((_, rows)) => {
                        for (label, channels) in rows.iter().cloned() {
                            out.push(KeySpec::plain(label, channels, Some(host), Some(e.id), &section, at));
                        }
                    }
                    None => {
                        let entries = e.kind.timeline();
                        self.push_entries(&mut out, &entries, Some(host), (e.id, at), (None, &section), &hidden);
                    }
                }
            }
        }
        if alone.is_none() {
            let (own, kind, owner) = match home.of {
                HomeOf::Row => {
                    let r = self.home_row(home);
                    let split = r.is_some_and(|r| position_split(&r.keyframes));
                    match r {
                        Some(r) if r.is_group() => (transform_rows(KEY_ROWS.len(), split), "Group Layer", Some(row_id)),
                        Some(r) if r.is_transform_layer() => {
                            (transform_rows(3, split), "Transform Layer", Some(row_id))
                        }
                        _ => (transform_rows(3, split), "Camera Layer", Some(row_id)),
                    }
                }
                HomeOf::Paper => {
                    (vec![("Color".to_owned(), vec![PAPER_COLOUR.to_owned()])], "Background Layer", Some(row_id))
                }
                HomeOf::Layer { .. } => {
                    let l = self.home_layer(home).map(|(l, _)| l);
                    (key_row_specs(l), l.map_or("Pixel Layer", kind_name), l.map(|l| l.id))
                }
            };
            // the umbrella row: the header over the layer's own rows, while there are effects
            // (Automatic) or always (Always Visible)
            let section = (effects || self.umbrella_always).then(|| kind.to_owned());
            if !hides(owner, &section) {
                for (label, channels) in own {
                    match owner.filter(|_| label == "Scale" && channels.len() == 2) {
                        Some(id) => {
                            self.push_entries(&mut out, &[scale_group()], None, (id, at), (None, &section), &hidden)
                        }
                        None => out.push(KeySpec::plain(label, channels, None, owner, &section, at)),
                    }
                }
            }
        }
        out.retain(|s| !hidden.contains(&s.track()));
        // Only Show Properties with Keyframes: the rows with no key left out
        if self.only_keyed_rows {
            out.retain(|s| self.spec_keyed(s));
        }
        // each section's header over its first row left
        let mut last = None;
        for s in &mut out {
            s.header = if last != Some(s.owner) { s.section.clone() } else { None };
            last = Some(s.owner);
        }
        out
    }

    /// Whether row `s` has a key on any of its channels.
    fn spec_keyed(&self, s: &KeySpec) -> bool {
        let Some((keys, _)) = self.keys_of(s.keys_box()) else { return false };
        !keys.channels_of(&s.channels).is_empty()
    }

    /// The rows hidden under the timeline row with id `row`.
    fn key_hidden_under(&self, row: Id) -> BTreeSet<KeyTrack> {
        self.key_hidden.get(&row).cloned().unwrap_or_default()
    }

    /// Adds the rows of `entries` (an effect's, `rig`, or the home's own) to `out`: a group that is
    /// open (under the block's timeline row, belonging to `owner`) as its own rows, else one row;
    /// each row from an open group knowing it as its `parent`; in the section headed `section`, in
    /// block `at`. A group `hidden` holds is left out with what it holds.
    fn push_entries(
        &self,
        out: &mut Vec<KeySpec>,
        entries: &[TimelineEntry],
        rig: Option<RigHost>,
        (owner, at): (Id, BlockAt),
        (parent, section): (Option<KeyGroup>, &Option<String>),
        hidden: &BTreeSet<KeyTrack>,
    ) {
        for e in entries {
            if e.opens() && hidden.contains(&KeyTrack { owner: Some(owner), id: e.id.clone() }) {
                continue;
            }
            let group = e.opens().then(|| KeyGroup { row: at.row_id, owner, id: e.id.clone() });
            if let Some(g) = group.as_ref().filter(|g| self.key_groups_open.contains(*g)) {
                self.push_entries(out, &e.children, rig, (owner, at), (Some(g.clone()), section), hidden);
                continue;
            }
            out.push(KeySpec {
                label: e.label.clone(),
                channels: e.channels(),
                rig,
                header: None,
                group,
                parent: parent.clone(),
                owner: Some(owner),
                section: section.clone(),
                home: at.home,
                row_id: at.row_id,
            });
        }
    }

    /// The effect `host` names on `home`.
    fn effect_of(&self, home: KeyHome, host: RigHost) -> Option<&tooncraft_engine::effects::Effect> {
        self.home_effects(home, host.row)?.iter().find(|e| e.id == host.effect)
    }

    /// The keys of a container (an effect's on the home, else the home's own) and the scene frame
    /// their 0 is.
    fn keys_of(&self, (home, rig): KeysBox) -> Option<(&Keyframes, u32)> {
        let Some(host) = rig else { return self.home_keys(home) };
        Some((&self.effect_of(home, host)?.keyframes, self.home_start(home, rig)?))
    }

    /// Runs `f` on a container's keys (with the values of channels at a frame there): an effect's
    /// (see [`effect_values`]), else the home's own (a row's or the paper's, or a drawing layer's).
    /// No undo step; whether it changed them.
    fn change_keys_of(
        &mut self,
        (home, rig): KeysBox,
        f: &mut dyn FnMut(&mut Keyframes, &ValuesAt<'_>) -> bool,
    ) -> bool {
        if let Some(host) = rig {
            let Some(x) =
                self.home_effects_mut(home, host.row).and_then(|l| l.iter_mut().find(|x| x.id == host.effect))
            else {
                return false;
            };
            let kind = &x.kind;
            return f(&mut x.keyframes, &|k: &Keyframes, c: &[&str], local: i64| effect_values(kind, k, c, local));
        }
        match home.of {
            HomeOf::Row => {
                let Some(r) = self.clip_mut().and_then(|c| c.layers.get_mut(home.row)) else { return false };
                let t = r.transform;
                // a group of rows keys its opacity too
                let opacity = if r.is_group() { r.opacity } else { 1.0 };
                f(&mut r.keyframes, &|k: &Keyframes, channels: &[&str], local: i64| {
                    channels.iter().map(|c| value_of(&t, opacity, k, c, local)).collect()
                })
            }
            HomeOf::Paper => {
                let Some(clip) = self.clip_mut() else { return false };
                let plain = clip.background;
                f(&mut clip.paper.keyframes, &|k: &Keyframes, channels: &[&str], local: i64| {
                    channels.iter().map(|c| super::paper::paper_value(k, c, local, plain)).collect()
                })
            }
            HomeOf::Layer { .. } => {
                let Some(l) = self.home_layer_mut(home) else { return false };
                let mut keys = std::mem::take(&mut l.keyframes);
                let changed = {
                    let l: &DrawingLayer = l;
                    f(&mut keys, &|k: &Keyframes, channels: &[&str], local: i64| values_at(l, k, channels, local))
                };
                l.keyframes = keys;
                redraw_path(l, changed);
                changed
            }
        }
    }

    /// As [`Editor::change_keys_of`] on each of `boxes`' keys in turn (`f` told whose), all one
    /// undo step.
    fn edit_rows_keys(
        &mut self,
        boxes: &[KeysBox],
        mut f: impl FnMut(KeysBox, &mut Keyframes, &ValuesAt<'_>) -> bool,
    ) -> bool {
        self.step(Step::Keyframes, |e| {
            let mut changed = false;
            for &b in boxes {
                changed |= e.change_keys_of(b, &mut |k, v| f(b, k, v));
            }
            changed
        })
    }

    /// The current frame counted from the current drawing's first.
    pub(super) fn local_frame(&self) -> Option<i64> {
        self.current_drawing().map(|d| i64::from(self.frame) - i64::from(d.start))
    }

    /// Keyframe mode's property rows, every block's, top to bottom (a block's rows under its
    /// timeline row). While a drag moves keys they show where they would land.
    pub fn key_rows(&self) -> Vec<KeyRowInfo> {
        let specs = self.key_specs();
        let picked = self.picked_keys_in(&specs);
        let rows = self.picked_rows_in(&specs);
        let headers = self.picked_headers_in(&specs);
        let drag = self.key_drag_now();
        let mut out: Vec<KeyRowInfo> = Vec::with_capacity(specs.len());
        let (mut line, mut block) = (0, None);
        for (i, spec) in specs.iter().enumerate() {
            if block != Some(spec.home.row) {
                (line, block) = (0, Some(spec.home.row));
            }
            line += u32::from(spec.header.is_some());
            let at = line;
            line += 1;
            let shown = self.keys_of(spec.keys_box());
            let start = shown.map_or(1, |(_, s)| s);
            let clip_frame = |f: i64| u32::try_from(f + i64::from(start)).ok().filter(|f| *f >= 1);
            let mut locals: Vec<i64> = shown.map_or_else(Vec::new, |(k, _)| k.frames_of(&spec.channels));
            // the keys a drag moves, where they would land (in place of keys there)
            let (moved, shift) = drag.as_ref().map_or((Vec::new(), 0), |(keys, shift)| {
                (keys.iter().filter(|(r, _)| *r == i).map(|(_, l)| *l).collect::<Vec<i64>>(), *shift)
            });
            if shift != 0 && !moved.is_empty() {
                locals.retain(|l| !moved.contains(l) && !moved.iter().any(|m| m + shift == *l));
                locals.extend(moved.iter().map(|m| m + shift));
            }
            let mut keys: Vec<u32> = locals.into_iter().filter_map(clip_frame).collect();
            keys.sort_unstable();
            keys.dedup();
            let mut picked: Vec<u32> = picked
                .range((i, i64::MIN)..=(i, i64::MAX))
                .map(|(_, l)| if moved.contains(l) { l + shift } else { *l })
                .filter_map(clip_frame)
                .collect();
            picked.sort_unstable();
            picked.dedup();
            let (span_start, span_length) = self.home_span(spec.home);
            out.push(KeyRowInfo {
                label: spec.label.clone(),
                keys,
                selected: rows.contains(&i),
                picked,
                header: spec.header.clone(),
                header_selected: spec.header.is_some() && headers.contains(&i),
                block: spec.home.row as u32,
                line: at,
                closable: false,
                span_start,
                span_length,
            });
        }
        // the "×" on every row of a block of two lines or more (none while only the rows with keys
        // show: those can't be hidden)
        let lines = self.key_block_lines();
        for r in &mut out {
            r.closable = !self.only_keyed_rows && lines.iter().any(|(b, n)| *b as u32 == r.block && *n >= 2);
        }
        out
    }

    /// The selected timeline row's id (the paper's: its clip's).
    fn timeline_row_id(&self) -> Option<Id> {
        self.row_id_at(self.layer)
    }

    /// The selected keys among `specs` (by place), as long as they were selected on the selected
    /// row and the current drawing: in its block only.
    fn picked_keys_in(&self, specs: &[KeySpec]) -> BTreeSet<(usize, i64)> {
        if self.key_pick.of != Some((self.timeline_row_id(), self.current_drawing_id())) {
            return BTreeSet::new();
        }
        let mut out = BTreeSet::new();
        for (i, s) in specs.iter().enumerate().filter(|(_, s)| s.home.row == self.layer) {
            let pick = s.pick();
            let its = self.key_pick.keys.range((pick.clone(), i64::MIN)..=(pick, i64::MAX));
            out.extend(its.map(|(_, l)| (i, *l)));
        }
        out
    }

    /// The selected rows among `specs`, by place.
    fn picked_rows_in(&self, specs: &[KeySpec]) -> BTreeSet<usize> {
        specs.iter().enumerate().filter(|(_, s)| self.key_pick.rows.contains(&s.pick())).map(|(i, _)| i).collect()
    }

    /// The rows among `specs` whose header is selected, by place.
    fn picked_headers_in(&self, specs: &[KeySpec]) -> BTreeSet<usize> {
        specs
            .iter()
            .enumerate()
            .filter(|(_, s)| s.header.is_some() && self.key_pick.headers.contains(&s.header_pick()))
            .map(|(i, _)| i)
            .collect()
    }

    /// The row (or the row under the header) tapped last among `specs`, while it shows.
    fn tapped_in(&self, specs: &[KeySpec]) -> Option<usize> {
        let want = self.key_pick.row.as_ref()?;
        specs.iter().position(|s| {
            if self.key_pick.header { s.header.is_some() && s.header_pick() == *want } else { s.pick() == *want }
        })
    }

    /// The selected keys shown (by row place and frame as the row counts it), as long as they
    /// were selected on the selected row and the current drawing.
    pub(super) fn picked_keys(&self) -> BTreeSet<(usize, i64)> {
        self.picked_keys_in(&self.key_specs())
    }

    /// The selected property rows that show, by place.
    pub(super) fn picked_rows(&self) -> BTreeSet<usize> {
        self.picked_rows_in(&self.key_specs())
    }

    /// The property row (or the row under the header) tapped last, by place, while it shows.
    pub(crate) fn tapped_key_row(&self) -> Option<usize> {
        self.tapped_in(&self.key_specs())
    }

    /// Selects property rows `rows` (by place) and no header, `row` the one tapped last.
    pub(super) fn set_picked_rows(&mut self, row: Option<usize>, rows: BTreeSet<usize>) {
        let specs = self.key_specs();
        self.key_pick.row = row.and_then(|r| specs.get(r)).map(KeySpec::pick);
        self.key_pick.header = false;
        self.key_pick.rows = rows.iter().filter_map(|r| specs.get(*r)).map(KeySpec::pick).collect();
        self.key_pick.headers.clear();
    }

    /// Selects `keys` (rows by place; on the selected row and the current drawing).
    pub(super) fn set_picked_keys(&mut self, keys: BTreeSet<(usize, i64)>) {
        let specs = self.key_specs();
        self.key_pick.of = Some((self.timeline_row_id(), self.current_drawing_id()));
        self.key_pick.keys = keys.iter().filter_map(|(r, l)| specs.get(*r).map(|s| (s.pick(), *l))).collect();
    }

    /// The selected rows that show, with what they stand for.
    fn picked_specs(&self) -> Vec<(usize, KeySpec)> {
        let specs = self.key_specs();
        let rows = self.picked_rows_in(&specs);
        specs.into_iter().enumerate().filter(|(i, _)| rows.contains(i)).collect()
    }

    /// Whose keys the selected property rows show, each once.
    pub(super) fn picked_homes(&self) -> Vec<KeyHome> {
        let mut homes: Vec<KeyHome> = Vec::new();
        for (_, spec) in self.picked_specs() {
            if !homes.contains(&spec.home) {
                homes.push(spec.home);
            }
        }
        homes
    }

    /// How many keys the rows shown keep, every effect's counted.
    pub(super) fn keys_total(&self) -> usize {
        boxes_of(&self.key_specs())
            .into_iter()
            .filter_map(|b| self.keys_of(b))
            .map(|(k, _)| k.channels.iter().map(|c| c.keys.len()).sum::<usize>())
            .sum()
    }

    /// How many lines each block takes under its timeline row (its place), headers counted, top
    /// to bottom.
    pub(crate) fn key_block_lines(&self) -> Vec<(usize, u32)> {
        let mut out: Vec<(usize, u32)> = Vec::new();
        for s in self.key_specs() {
            let add = 1 + u32::from(s.header.is_some());
            match out.last_mut() {
                Some((row, n)) if *row == s.home.row => *n += add,
                _ => out.push((s.home.row, add)),
            }
        }
        out
    }

    /// How many lines keyframe mode's rows take under their timeline rows, every block's, their
    /// headers counted.
    pub fn key_lines(&self) -> u32 {
        self.key_block_lines().iter().map(|(_, n)| n).sum()
    }

    /// Keyframe mode's selected property rows and headers let go (a tap on the frames grid's cells
    /// does), the keys staying.
    pub(crate) fn let_key_rows_go(&mut self) {
        let p = &mut self.key_pick;
        if p.rows.is_empty() && p.headers.is_empty() && p.row.is_none() {
            return;
        }
        p.rows.clear();
        p.headers.clear();
        (p.row, p.header, p.menu) = (None, false, None);
        self.changed();
    }

    /// Selects `pick` as a tap on its row does: kept with the others when it is selected already,
    /// else alone (the headers let go). Whether the selected rows changed.
    fn take_row_tap(&mut self, pick: RowPick) -> bool {
        let p = &mut self.key_pick;
        p.header = false;
        if p.rows.contains(&pick) {
            p.row = Some(pick);
            return false;
        }
        p.row = Some(pick.clone());
        p.rows = BTreeSet::from([pick]);
        p.headers.clear();
        true
    }

    /// A tap on property row `row`'s label: a row not selected becomes the only one selected (the
    /// keys kept); on a selected row its menu is due (true). A row of another timeline row's block
    /// selects that timeline row first.
    pub fn tap_key_row(&mut self, row: usize) -> bool {
        let Some((pick, home)) = self.key_specs().get(row).map(|s| (s.pick(), s.home)) else { return false };
        let due = self.key_pick.rows.contains(&pick);
        self.select_home_row(home);
        self.take_row_tap(pick);
        self.changed();
        due && self.tapped_key_row().is_some()
    }

    /// A tap on the header over property row `row`: it and every row under it become the selected
    /// ones (the keys kept); on a selected header its menu is due (true), the selection kept. In
    /// another timeline row's block, that timeline row is selected first.
    pub fn tap_key_header(&mut self, row: usize) -> bool {
        let specs = self.key_specs();
        let Some(spec) = specs.get(row).filter(|s| s.header.is_some()) else { return false };
        let (pick, owner, home, row_id) = (spec.header_pick(), spec.owner, spec.home, spec.row_id);
        let due = self.key_pick.headers.contains(&pick);
        if !due {
            self.key_pick.rows =
                specs.iter().filter(|s| s.row_id == row_id && s.owner == owner).map(KeySpec::pick).collect();
            self.key_pick.headers = BTreeSet::from([pick.clone()]);
        }
        self.select_home_row(home);
        self.key_pick.row = Some(pick);
        self.key_pick.header = true;
        self.changed();
        due && self.tapped_key_row().is_some()
    }

    /// What the row's menu offers (the row or header tapped last), in its groups: Hide, Show All
    /// Properties while rows are hidden under its timeline row, then on a row Expand X and Y on a
    /// Position, Collapse X and Y on Position X or Y while they can be one again, else Collapse
    /// Property Group on a row from an open group and Expand Property Group on a group's row; Copy,
    /// and Paste while copied keys fit a selected row; Delete Keyframes.
    pub fn key_row_menu(&self) -> Vec<Vec<KeyRowAction>> {
        let specs = self.key_specs();
        let Some(spec) = self.tapped_in(&specs).and_then(|r| specs.get(r)) else {
            return Vec::new();
        };
        let mut first = vec![KeyRowAction::Hide];
        if !self.key_hidden_under(spec.row_id).is_empty() {
            first.push(KeyRowAction::ShowAllProperties);
        }
        if !self.key_pick.header {
            let own = spec.rig.is_none();
            match spec.channels.as_slice() {
                [c] if own && c == keyframes::POSITION => first.push(KeyRowAction::ExpandXY),
                [c] if own && (c == keyframes::POSITION_X || c == keyframes::POSITION_Y) => {
                    if self.can_collapse_xy(spec.home) {
                        first.push(KeyRowAction::CollapseXY);
                    }
                }
                _ => {
                    if spec.parent.is_some() {
                        first.push(KeyRowAction::CollapseGroup);
                    }
                    if spec.group.is_some() {
                        first.push(KeyRowAction::ExpandGroup);
                    }
                }
            }
            // a path layer's keys of whole paths (an older file's)
            let legacy = spec.channels.len() == 1 && spec.channels.iter().all(|c| c == path_layer::LEGACY_PATH);
            if own && legacy && self.home_layer(spec.home).is_some_and(|(l, _)| l.is_path()) {
                first.push(KeyRowAction::MigrateLegacyKeyframes);
            }
        }
        let mut clip = vec![KeyRowAction::Copy];
        if self.can_paste_keys() {
            clip.push(KeyRowAction::Paste);
        }
        vec![first, clip, vec![KeyRowAction::DeleteKeyframes]]
    }

    /// Runs the row's menu action. Hide and Show All Properties change what shows, not the
    /// project; opening or closing a group selects the row in its place alone (not an undo step);
    /// Expand and Collapse X and Y are an undo step each, selecting the row in its place; Copy takes
    /// every key of every selected row; Paste and Delete Keyframes (every key of every selected row)
    /// are one undo step each.
    pub fn key_row_action(&mut self, action: KeyRowAction) -> bool {
        let specs = self.key_specs();
        let Some(row) = self.tapped_in(&specs) else { return false };
        let Some(spec) = specs.into_iter().nth(row) else { return false };
        match action {
            KeyRowAction::Hide => {
                let track = if self.key_pick.header { KeyTrack::header(spec.owner) } else { spec.track() };
                self.hide_key_track(spec.row_id, track)
            }
            KeyRowAction::ShowAllProperties => self.show_all_key_rows_of(spec.home.row),
            KeyRowAction::ExpandXY => self.expand_xy(spec.home),
            KeyRowAction::CollapseXY => self.collapse_xy(spec.home),
            KeyRowAction::ExpandGroup => {
                let Some(g) = spec.group else { return false };
                self.key_groups_open.insert(g);
                self.pick_key_row(Some(row));
                self.changed();
                true
            }
            KeyRowAction::CollapseGroup => {
                let Some(g) = spec.parent else { return false };
                self.key_groups_open.remove(&g);
                let at = self.key_specs().iter().position(|s| s.group.as_ref() == Some(&g));
                self.pick_key_row(at);
                self.changed();
                true
            }
            KeyRowAction::Copy => {
                let rows: Vec<usize> = self.picked_rows().into_iter().collect();
                self.copy_keys(&rows, None);
                true
            }
            KeyRowAction::Paste => self.paste_keys(None),
            KeyRowAction::DeleteKeyframes => {
                let specs = self.picked_specs();
                let done = self.edit_rows_keys(&boxes_of_picked(&specs), |b, keys, _| {
                    let gone: HashSet<&str> = HashSet::from_iter(channels_in(picked_in(&specs, b)));
                    let mut changed = false;
                    for c in keys.channels.iter_mut().filter(|c| gone.contains(c.id.as_str())) {
                        changed |= !c.keys.is_empty();
                        c.keys.clear();
                    }
                    prune(keys);
                    changed
                });
                if done {
                    self.key_pick.keys.clear();
                    self.keys_settled();
                }
                done
            }
            KeyRowAction::MigrateLegacyKeyframes => {
                self.migrate_asking = Some(spec.home);
                self.changed();
                true
            }
        }
    }

    /// Whether Migrate Legacy Keyframes is asking first.
    pub fn migrate_prompt(&self) -> bool {
        self.migrate_asking.is_some()
    }

    /// Migrate Legacy Keyframes answered: going ahead, the path layer's keys of whole paths (the
    /// one whose row's menu asked) become keys of each of its points (see
    /// [`path_layer::migrate_legacy`]), one undo step. Whether they did.
    pub fn answer_migrate_prompt(&mut self, go: bool) -> bool {
        let Some(home) = self.migrate_asking.take() else { return false };
        self.changed();
        if !go {
            return false;
        }
        self.step(Step::KeysConverted, |e| {
            let Some(l) = e.home_layer_mut(home) else { return false };
            let Some(art) = l.path.clone() else { return false };
            if !path_layer::migrate_legacy(&mut l.keyframes, &art) {
                return false;
            }
            l.redraw();
            true
        })
    }

    /// The rows and keys selected now are those the undo step just taken brings back when redone
    /// (for a change of the selection that follows the step).
    pub(super) fn keys_settled(&mut self) {
        let now = self.keys_now();
        if let Some(step) = self.history.last_undo_mut() {
            step.keys_other = Some(now);
        }
    }

    /// The "×" of property row `row`: the row hidden. Whether it was shown.
    pub fn hide_key_row(&mut self, row: usize) -> bool {
        let Some((row_id, track)) = self.key_specs().get(row).map(|s| (s.row_id, s.track())) else { return false };
        self.hide_key_track(row_id, track)
    }

    /// Hides `track` under the timeline row with id `row` (it leaves the selection; the others
    /// stay).
    fn hide_key_track(&mut self, row: Id, track: KeyTrack) -> bool {
        if !self.key_hidden.entry(row).or_default().insert(track.clone()) {
            return false;
        }
        let pick = (row, track);
        let p = &mut self.key_pick;
        p.rows.remove(&pick);
        p.headers.remove(&pick);
        p.keys.retain(|(k, _)| *k != pick);
        if p.row.as_ref() == Some(&pick) {
            (p.row, p.header) = (None, false);
        }
        p.menu = None;
        self.changed();
        true
    }

    /// Show All Properties: every row hidden under the selected timeline row shown again.
    pub fn show_all_key_rows(&mut self) -> bool {
        self.show_all_key_rows_of(self.layer)
    }

    /// The row menu's Show All Properties: every property row hidden under timeline row `index`
    /// shown again.
    pub(crate) fn show_all_key_rows_of(&mut self, index: usize) -> bool {
        let Some(row) = self.row_id_at(index) else { return false };
        if self.key_hidden.remove(&row).is_none_or(|h| h.is_empty()) {
            return false;
        }
        self.key_pick.menu = None;
        self.changed();
        true
    }

    /// Whether property rows are hidden under timeline row `index` (its menu offers Show All
    /// Properties).
    pub(crate) fn key_rows_hidden_under(&self, index: usize) -> bool {
        let row = self.row_id_at(index);
        row.and_then(|id| self.key_hidden.get(&id)).is_some_and(|h| !h.is_empty())
    }

    /// Keyframe mode's hidden rows and open groups as the project file keeps them, by row.
    pub(super) fn kept_tracks(&self) -> (KeptRows, KeptRows) {
        let mut hidden: KeptRows = self
            .key_hidden
            .iter()
            .map(|(row, set)| {
                let kept = set.iter().filter_map(|t| Some(KeptTrack { owner: t.owner?, channel: t.id.clone() }));
                (*row, kept.collect::<Vec<_>>())
            })
            .filter(|(_, t)| !t.is_empty())
            .collect();
        hidden.sort();
        let mut open: std::collections::BTreeMap<Id, Vec<KeptTrack>> = std::collections::BTreeMap::new();
        for g in &self.key_groups_open {
            open.entry(g.row).or_default().push(KeptTrack { owner: g.owner, channel: g.id.clone() });
        }
        let open = open
            .into_iter()
            .map(|(row, mut t)| {
                t.sort();
                (row, t)
            })
            .collect();
        (hidden, open)
    }

    /// The local frames of a property row's keys (a row of several channels: every channel's),
    /// in order, each once: a key's place among them is how a file names it.
    fn spec_locals(&self, s: &KeySpec) -> Vec<i64> {
        let Some((keys, _)) = self.keys_of(s.keys_box()) else { return Vec::new() };
        let mut locals = keys.frames_of(&s.channels);
        locals.sort_unstable();
        locals.dedup();
        locals
    }

    /// Keyframe mode's selected rows and selected keys as a project file keeps them: each row's
    /// owner and id (a header's by [`HEADER_TRACK`]), and each row's selected keys by their
    /// places among its keys.
    pub(super) fn kept_key_picks(&self) -> (Vec<KeptTrack>, Vec<(KeptTrack, Vec<usize>)>) {
        let kept = |t: &KeyTrack| t.owner.map(|owner| KeptTrack { owner, channel: t.id.clone() });
        let mut rows: Vec<KeptTrack> =
            self.key_pick.rows.iter().chain(&self.key_pick.headers).filter_map(|(_, t)| kept(t)).collect();
        rows.sort();
        rows.dedup();
        let specs = self.key_specs();
        let mut by_row: std::collections::BTreeMap<KeptTrack, BTreeSet<usize>> = std::collections::BTreeMap::new();
        for (i, local) in self.picked_keys_in(&specs) {
            let Some(s) = specs.get(i) else { continue };
            let (Some(track), Some(place)) = (kept(&s.track()), self.spec_locals(s).iter().position(|l| *l == local))
            else {
                continue;
            };
            by_row.entry(track).or_default().insert(place);
        }
        (rows, by_row.into_iter().map(|(t, places)| (t, places.into_iter().collect())).collect())
    }

    /// Takes keyframe mode's selected rows and keys from a project file's (those naming no row
    /// shown now left out): the keys on the selected row's current drawing.
    pub(super) fn take_kept_key_picks(&mut self, rows: &[KeptTrack], picks: &[(KeptTrack, Vec<usize>)]) {
        let specs = self.key_specs();
        let find = |k: &KeptTrack| specs.iter().find(|s| s.owner == Some(k.owner) && s.track().id == k.channel);
        let mut pick = KeyPick::default();
        for k in rows {
            if k.channel == HEADER_TRACK {
                if let Some(s) = specs.iter().find(|s| s.owner == Some(k.owner) && s.header.is_some()) {
                    pick.headers.insert(s.header_pick());
                }
            } else if let Some(s) = find(k) {
                pick.rows.insert(s.pick());
                pick.row = Some(s.pick());
            }
        }
        for (k, places) in picks {
            let Some(s) = find(k) else { continue };
            let locals = self.spec_locals(s);
            pick.keys.extend(places.iter().filter_map(|i| locals.get(*i)).map(|l| (s.pick(), *l)));
        }
        if !pick.keys.is_empty() {
            pick.of = Some((self.timeline_row_id(), self.current_drawing_id()));
        }
        self.key_pick = pick;
    }

    /// Takes keyframe mode's hidden rows and open groups from a project file's.
    pub(super) fn take_kept_tracks(&mut self, hidden: &KeptRows, open: &KeptRows) {
        self.key_hidden = hidden
            .iter()
            .map(|(row, t)| {
                (*row, t.iter().map(|k| KeyTrack { owner: Some(k.owner), id: k.channel.clone() }).collect())
            })
            .collect();
        self.key_groups_open = open
            .iter()
            .flat_map(|(row, t)| t.iter().map(|k| KeyGroup { row: *row, owner: k.owner, id: k.channel.clone() }))
            .collect();
    }

    /// Whether `home`'s own keys keep Position X and Position Y that can be one Position again:
    /// both there, keeping numbers, their keys on the same frames with the same easings.
    fn can_collapse_xy(&self, home: KeyHome) -> bool {
        let Some((keys, _)) = self.home_keys(home) else { return false };
        let find = |id: &str| keys.channels.iter().find(|c| c.id == id);
        let (Some(x), Some(y)) = (find(keyframes::POSITION_X), find(keyframes::POSITION_Y)) else { return false };
        x.kind == keyframes::FLOAT
            && y.kind == keyframes::FLOAT
            && x.keys.len() == y.keys.len()
            && x.keys.iter().zip(&y.keys).all(|(a, b)| a.frame == b.frame && a.easing == b.easing)
    }

    /// Expand X and Y on `home`'s own keys: the Position's keys made Position X's and Position Y's
    /// (the same frames and easings, the motion path's handles left out), both kept even without
    /// keys. One undo step; Position X selected alone.
    fn expand_xy(&mut self, home: KeyHome) -> bool {
        let done = self.edit_rows_keys(&[(home, None)], |_, keys, _| {
            if position_split(keys) {
                return false;
            }
            let pos = keys.channels.iter().position(|c| c.id == keyframes::POSITION);
            let taken = pos.map(|i| keys.channels.remove(i));
            let mut x = keyframes::Channel::new(keyframes::POSITION_X, keyframes::FLOAT);
            let mut y = keyframes::Channel::new(keyframes::POSITION_Y, keyframes::FLOAT);
            for k in taken.iter().flat_map(|c| &c.keys) {
                if let KeyValue::Point { at, .. } = k.value {
                    let easing = k.easing.clone();
                    x.keys.push(keyframes::Key {
                        frame: k.frame,
                        value: KeyValue::Float(at.x),
                        easing: easing.clone(),
                    });
                    y.keys.push(keyframes::Key { frame: k.frame, value: KeyValue::Float(at.y), easing });
                }
            }
            keys.channels.retain(|c| c.id != keyframes::POSITION_X && c.id != keyframes::POSITION_Y);
            let at = pos.unwrap_or(keys.channels.len()).min(keys.channels.len());
            keys.channels.insert(at, y);
            keys.channels.insert(at, x);
            true
        });
        if done {
            let x = self.own_row_of(home, keyframes::POSITION_X);
            self.pick_key_row(x);
            self.keys_settled();
        }
        done
    }

    /// Collapse X and Y on `home`'s own keys: Position X's and Position Y's keys made the
    /// Position's again (each key a point without handles). One undo step; Position selected alone.
    fn collapse_xy(&mut self, home: KeyHome) -> bool {
        if !self.can_collapse_xy(home) {
            return false;
        }
        let done = self.edit_rows_keys(&[(home, None)], |_, keys, _| {
            let find = |id: &str| keys.channels.iter().find(|c| c.id == id).cloned();
            let (Some(x), Some(y)) = (find(keyframes::POSITION_X), find(keyframes::POSITION_Y)) else { return false };
            let at = keys
                .channels
                .iter()
                .position(|c| c.id == keyframes::POSITION_X || c.id == keyframes::POSITION_Y)
                .unwrap_or(0);
            let mut pos = keyframes::Channel::new(keyframes::POSITION, keyframes::POINT);
            for (a, b) in x.keys.iter().zip(&y.keys) {
                let (KeyValue::Float(px), KeyValue::Float(py)) = (&a.value, &b.value) else { continue };
                let value = KeyValue::Point { at: Vec2::new(*px, *py), inward: Vec2::ZERO, outward: Vec2::ZERO };
                pos.keys.push(keyframes::Key { frame: a.frame, value, easing: a.easing.clone() });
            }
            keys.channels.retain(|c| c.id != keyframes::POSITION_X && c.id != keyframes::POSITION_Y);
            if !pos.keys.is_empty() {
                keys.channels.insert(at.min(keys.channels.len()), pos);
            }
            true
        });
        if done {
            let p = self.own_row_of(home, keyframes::POSITION);
            self.pick_key_row(p);
            self.keys_settled();
        }
        done
    }

    /// The place of `home`'s own row of channel `channel` alone, if it shows.
    fn own_row_of(&self, home: KeyHome, channel: &str) -> Option<usize> {
        self.key_specs().iter().position(|s| s.home == home && s.rig.is_none() && s.channels == [channel])
    }

    /// Selects property row `row` alone (no key), or none.
    pub fn pick_key_row(&mut self, row: Option<usize>) {
        let pick = row.and_then(|r| self.key_specs().into_iter().nth(r)).map(|s| s.pick());
        let rows: BTreeSet<RowPick> = pick.iter().cloned().collect();
        let p = &self.key_pick;
        let differs = p.row != pick || p.header || p.rows != rows || !p.headers.is_empty();
        if differs || !p.keys.is_empty() {
            let p = &mut self.key_pick;
            (p.row, p.header, p.rows) = (pick, false, rows);
            p.headers.clear();
            p.keys.clear();
            self.changed();
        }
    }

    /// Selects the key of row `row` on scene frame `frame` alone, with its row (and goes to that
    /// frame; in another timeline row's block, that row selected first).
    pub fn pick_key(&mut self, row: usize, frame: u32) -> bool {
        let Some(local) = self.key_on(row, frame) else { return false };
        let Some((pick, home)) = self.key_specs().get(row).map(|s| (s.pick(), s.home)) else { return false };
        self.select_home_row(home);
        self.go_to_frame(frame);
        self.keep_home_layer(home);
        let Some(row) = self.key_specs().iter().position(|s| s.pick() == pick) else {
            self.changed();
            return false;
        };
        self.set_picked_rows(Some(row), BTreeSet::from([row]));
        self.set_picked_keys(BTreeSet::from([(row, local)]));
        self.changed();
        true
    }

    /// Whether a property row or a header is selected and shows (the curves, Add Keyframe and
    /// Delete Keyframe show). A header alone has no keys of its own: those act on nothing, the
    /// curves bring their alert.
    pub fn key_picked(&self) -> bool {
        let specs = self.key_specs();
        !self.picked_rows_in(&specs).is_empty() || !self.picked_headers_in(&specs).is_empty()
    }

    /// The curves button: true when the easing popover opens (a selected key's curve to show, or a
    /// selected row's key on the current frame); with no row or header selected nothing happens;
    /// else the alert saying no keyframe is selected comes up.
    pub fn open_curves(&mut self) -> bool {
        if !self.key_picked() {
            return false;
        }
        if self.picked_easing().is_some() {
            return true;
        }
        self.curves_alert = true;
        self.changed();
        false
    }

    /// The alert the curves button brought, while it is up: its title.
    pub fn curves_alert(&self) -> Option<&'static str> {
        self.curves_alert.then_some(NO_KEY_TO_EASE)
    }

    /// The alert's OK.
    pub fn dismiss_curves_alert(&mut self) {
        if std::mem::take(&mut self.curves_alert) {
            self.changed();
        }
    }

    /// Add Keyframe: a key on the current frame in every selected row's channels (in every block),
    /// holding the value there; none in a row whose drawing the current frame is out of. One undo
    /// step; the selected keys are let go (the layer has more).
    pub fn add_keyframe(&mut self) -> bool {
        let specs = self.picked_specs();
        let boxes = boxes_of_picked(&specs);
        let locals: Vec<(KeysBox, Option<i64>)> =
            boxes.iter().map(|b| (*b, self.home_local_within(b.0, b.1))).collect();
        let (easing, first) = (self.default_easing.clone(), self.first_frame_key);
        let done = self.edit_rows_keys(&boxes, |b, keys, values_at| {
            let Some(local) = locals.iter().find(|(x, _)| *x == b).and_then(|(_, l)| *l) else { return false };
            // (a key already there holds that value)
            let wanted = unkeyed(keys, &channels_in(picked_in(&specs, b)), local);
            let values = values_at(keys, &wanted, local);
            let bases = if first { values_at(keys, &wanted, 0) } else { vec![None; wanted.len()] };
            let new = wanted.into_iter().zip(values).zip(bases).filter_map(|((c, v), base)| Some((c, v?, base)));
            key_all(keys, local, new, &easing)
        });
        if done {
            self.key_pick.keys.clear();
            self.keys_settled();
        }
        done
    }

    /// Delete Keyframe: from each selected row its selected keys (a row without any: its key at the
    /// current frame), from each of its channels. One undo step; the selected keys are let go.
    pub fn delete_keyframe(&mut self) -> bool {
        let specs = self.picked_specs();
        let boxes = boxes_of_picked(&specs);
        let picked = self.picked_keys();
        let locals: Vec<(KeysBox, Option<i64>)> = boxes.iter().map(|b| (*b, self.home_local(b.0, b.1))).collect();
        let done = self.edit_rows_keys(&boxes, |b, keys, _| {
            let local = locals.iter().find(|(x, _)| *x == b).and_then(|(_, l)| *l);
            // each row's channels and the frames its keys go from
            let rows: Vec<(&[String], Vec<i64>)> = specs
                .iter()
                .filter(|(_, s)| s.keys_box() == b)
                .map(|(i, s)| {
                    let mine: Vec<i64> = picked.range((*i, i64::MIN)..=(*i, i64::MAX)).map(|(_, l)| *l).collect();
                    (s.channels.as_slice(), if mine.is_empty() { local.into_iter().collect() } else { mine })
                })
                .collect();
            let with = rows_with(rows.iter().map(|r| r.0));
            let mut changed = false;
            for ch in &mut keys.channels {
                let its = with.get(ch.id.as_str()).into_iter().flatten().filter_map(|i| rows.get(*i));
                for f in its.flat_map(|(_, frames)| frames) {
                    changed |= ch.remove(*f);
                }
            }
            prune(keys);
            changed
        });
        if done {
            self.key_pick.keys.clear();
            self.keys_settled();
        }
        done
    }

    /// Moves the selected keys together by as many frames as takes the first of them to scene frame
    /// `to` (each kept within its drawing). One undo step.
    pub fn move_picked_key(&mut self, to: u32) -> bool {
        let picked: Vec<(usize, i64)> = self.picked_keys().into_iter().collect();
        let Some(&(row, local)) = picked.first() else { return false };
        let Some(start) = self.key_specs().get(row).and_then(|s| self.keys_of(s.keys_box())).map(|(_, s)| i64::from(s))
        else {
            return false;
        };
        let shift = self.key_shift(&picked, i64::from(to) - start - local);
        self.move_keys(&picked, shift)
    }

    /// The curve new keys take (the easing popover's Set as Default; linear at first).
    pub fn default_easing(&self) -> &Easing {
        &self.default_easing
    }

    pub fn set_default_easing(&mut self, easing: Easing) {
        self.default_easing = easing;
    }

    /// The easing popover's Paste: `easing` on the selected keys, an undo step of its own.
    pub fn paste_easing(&mut self, easing: Easing) -> bool {
        self.merging = None;
        self.set_picked_easing(easing)
    }

    /// The easing the popover shows: the first selected key's, row by row (a selected row without
    /// selected keys: its key at the current frame).
    pub fn picked_easing(&self) -> Option<Easing> {
        let picked = self.picked_keys();
        for (i, spec) in self.picked_specs() {
            let Some((keys, _)) = self.keys_of(spec.keys_box()) else { continue };
            let mine: Vec<i64> = picked.iter().filter(|(r, _)| *r == i).map(|(_, l)| *l).collect();
            let frames: Vec<i64> =
                if mine.is_empty() { self.home_local(spec.home, spec.rig).into_iter().collect() } else { mine };
            let found = keys
                .channels_of(&spec.channels)
                .into_iter()
                .find_map(|c| c.keys.iter().find(|k| frames.contains(&k.frame)));
            if let Some(k) = found {
                return Some(k.easing.clone());
            }
        }
        None
    }

    /// Gives every selected key of every selected row `easing` (a selected row without selected
    /// keys: its key at or before the current frame, in each channel). Changes in a row make one
    /// undo step (a slider dragged).
    pub fn set_picked_easing(&mut self, easing: Easing) -> bool {
        let picked = self.picked_keys();
        type Plan = (KeysBox, Vec<String>, Vec<i64>, Option<i64>);
        let plan: Vec<Plan> = self
            .picked_specs()
            .into_iter()
            .map(|(i, s)| {
                let mine = picked.iter().filter(|(r, _)| *r == i).map(|(_, l)| *l).collect();
                (s.keys_box(), s.channels, mine, self.home_local(s.home, s.rig))
            })
            .collect();
        let boxes = boxes_in(plan.iter().map(|p| p.0));
        let Some(id) = self.clip().and_then(|c| c.layers.get(self.layer)).map(|r| r.id) else { return false };
        // other rows or keys eased make a step of their own
        let part = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for (_, channels, frames, local) in &plan {
                (channels, frames, local.filter(|_| frames.is_empty())).hash(&mut h);
            }
            self.key_pick.rows.hash(&mut h);
            h.finish()
        };
        self.step_merging(Step::Easing, super::MergeKey { what: "easing", id, part }, |e| {
            let mut changed = false;
            for &b in &boxes {
                changed |= e.change_keys_of(b, &mut |keys, _| {
                    let rows: Vec<&Plan> = plan.iter().filter(|p| p.0 == b).collect();
                    let with = rows_with(rows.iter().map(|p| p.1.as_slice()));
                    let mut eased = false;
                    for ch in &mut keys.channels {
                        let its = with.get(ch.id.as_str()).into_iter().flatten().filter_map(|i| rows.get(*i));
                        for (_, _, frames, local) in its {
                            let targets: Vec<i64> = if frames.is_empty() {
                                local
                                    .and_then(|l| ch.keys.iter().rev().find(|k| k.frame <= l))
                                    .map(|k| k.frame)
                                    .into_iter()
                                    .collect()
                            } else {
                                frames.clone()
                            };
                            for k in ch.keys.iter_mut().filter(|k| targets.contains(&k.frame)) {
                                if k.easing != easing {
                                    k.easing = easing.clone();
                                    eased = true;
                                }
                            }
                        }
                    }
                    eased
                });
            }
            changed
        })
    }

    /// How the opacity slider changes a layer now: keying (at the current frame counted from the
    /// drawing's first) where the layer has opacity keys or keyframe mode adds them, with the
    /// easing new keys take and whether a first key also goes on frame 0.
    pub(super) fn opacity_keying(&self) -> OpacityKeying {
        OpacityKeying {
            local: self.local_frame().unwrap_or(0),
            add: self.auto_keys && self.keyframe_mode,
            first: self.first_frame_key,
            easing: self.default_easing.clone(),
        }
    }

    /// The same for the selected row, whose keys count from the scene's first frame: only a group
    /// of rows takes opacity keys, a row of drawings has one opacity for all its frames.
    pub(super) fn row_opacity_keying(&self) -> OpacityKeying {
        let keying = self.opacity_keying();
        let group = self.clip().and_then(|c| c.layers.get(self.layer)).is_some_and(|r| r.is_group());
        OpacityKeying { local: self.effect_frame(true), add: keying.add && group, ..keying }
    }
}

/// The containers `boxes` names, each once, in the order first named.
fn boxes_in(boxes: impl Iterator<Item = KeysBox>) -> Vec<KeysBox> {
    let mut out = Vec::new();
    for b in boxes {
        if !out.contains(&b) {
            out.push(b);
        }
    }
    out
}

/// The keys' containers of `specs`, each once.
fn boxes_of(specs: &[KeySpec]) -> Vec<KeysBox> {
    boxes_in(specs.iter().map(KeySpec::keys_box))
}

/// The keys' containers of selected rows, each once.
fn boxes_of_picked(specs: &[(usize, KeySpec)]) -> Vec<KeysBox> {
    boxes_in(specs.iter().map(|(_, s)| s.keys_box()))
}

/// The rows among `specs` whose keys are container `b`'s.
fn picked_in(specs: &[(usize, KeySpec)], b: KeysBox) -> impl Iterator<Item = &KeySpec> {
    specs.iter().map(|(_, s)| s).filter(move |s| s.keys_box() == b)
}

/// Drops the channels left without keys, but Position X's and Position Y's (they keep the position
/// split while empty).
pub(super) fn prune(keys: &mut Keyframes) {
    keys.channels.retain(|c| !c.keys.is_empty() || c.id == keyframes::POSITION_X || c.id == keyframes::POSITION_Y);
}

/// A path layer whose keys changed draws its picture again (for the frame it shows).
fn redraw_path(l: &mut DrawingLayer, changed: bool) {
    if changed && (l.is_path() || l.is_text()) {
        l.redraw();
    }
}

/// See [`Editor::opacity_keying`].
pub(super) struct OpacityKeying {
    local: i64,
    add: bool,
    first: bool,
    easing: Easing,
}

impl OpacityKeying {
    /// Whether keyframe mode adds keys.
    pub(super) fn adds(&self) -> bool {
        self.add
    }

    /// Whether a channel's first key also goes on the drawing's first frame.
    pub(super) fn first_key(&self) -> bool {
        self.first
    }

    /// Keys `channel` at the current frame with `value` (and `first` on frame 0 for a new one).
    pub(super) fn key_at(&self, k: &mut Keyframes, channel: &str, value: KeyValue, first: Option<KeyValue>) {
        key(k, channel, self.local, value, &self.easing, first);
    }

    /// The same for many channels at once, each with its value and its own first.
    pub(super) fn key_all_at<'a>(
        &self,
        k: &mut Keyframes,
        values: impl IntoIterator<Item = (&'a str, KeyValue, Option<KeyValue>)>,
    ) {
        key_all(k, self.local, values, &self.easing);
    }

    /// Sets the opacity of a layer or row with keys `k` and plain opacity `plain` to `opacity`: a
    /// key, or the plain value. Whether anything changed.
    pub fn apply(&self, k: &mut Keyframes, plain: &mut f32, opacity: f32) -> bool {
        if k.channel(keyframes::OPACITY).is_some() || self.add {
            let before = k.clone();
            let base = self.first.then_some(KeyValue::Float(*plain));
            key(k, keyframes::OPACITY, self.local, KeyValue::Float(opacity), &self.easing, base);
            return *k != before;
        }
        std::mem::replace(plain, opacity) != opacity
    }
}

#[cfg(test)]
mod tests {
    use tooncraft_engine::easing::{EaseKind, Easing};
    use tooncraft_engine::geom::Vec2;
    use tooncraft_engine::keyframes::OPACITY;
    use tooncraft_engine::layered::Layered;
    use tooncraft_engine::project::Project;

    use crate::editor::multi::DropOn;
    use crate::editor::reorder::LayerList;
    use crate::editor::{Editor, FillSettings, Viewport};

    fn frames(c: &tooncraft_engine::keyframes::Channel) -> Vec<i64> {
        c.keys.iter().map(|k| k.frame).collect()
    }

    fn editor() -> Editor {
        let mut e = Editor::new(Project::new("t", 200, 100, 24));
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        // a drawing over frames 1 to 10, painted
        let v = e.view().to_screen();
        assert!(e.stroke_begin(v.apply(Vec2::new(50.0, 50.0)), 1.0));
        e.stroke_to(v.apply(Vec2::new(150.0, 50.0)), 1.0);
        e.stroke_end();
        for _ in 0..9 {
            e.extend_drawing();
        }
        e
    }

    fn opacity_keys(e: &Editor) -> Vec<i64> {
        e.current_drawing().and_then(|d| d.layers[0].keyframes.channel(OPACITY)).map(frames).unwrap_or_default()
    }

    #[test]
    fn property_rows_list_the_layers_keys_on_scene_frames() {
        let mut e = editor();
        let rows = e.key_rows();
        assert_eq!(
            rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(),
            ["Position", "Rotation", "Scale", "Opacity"]
        );
        assert!(rows.iter().all(|r| r.keys.is_empty()));
        // Add Keyframe on Opacity at frame 5: a key there and one on the drawing's first frame
        e.pick_key_row(Some(3));
        e.go_to_frame(5);
        assert!(e.add_keyframe());
        assert_eq!(opacity_keys(&e), vec![0, 4]);
        assert_eq!(e.key_rows()[3].keys, vec![1, 5]);
        // the layer has more keys: none stays selected, the row does
        assert!(e.key_rows()[3].picked.is_empty() && e.key_rows()[3].selected);
        // again on the same frame: nothing new
        assert!(!e.add_keyframe());
        // Scale keys both of its channels; Position keys where the layer is
        e.pick_key_row(Some(2));
        assert!(e.add_keyframe());
        assert_eq!(e.key_rows()[2].keys, vec![1, 5]);
        e.pick_key_row(Some(0));
        assert!(e.add_keyframe());
        assert_eq!(e.key_rows()[0].keys, vec![1, 5]);
        let l = &e.current_drawing().unwrap().layers[0];
        let pos = l.keyframes.channel(tooncraft_engine::keyframes::POSITION).unwrap();
        assert_eq!(pos.point_at(4), Some(l.transform.position));
    }

    #[test]
    fn the_opacity_slider_keys_where_keys_are_kept_and_the_keys_tween() {
        let mut e = editor();
        e.set_keyframe_mode(true);
        e.go_to_frame(6);
        assert!(e.set_drawing_layer_opacity(0.2));
        assert_eq!(opacity_keys(&e), vec![0, 5]);
        // the plain value stays as it was; the frames between tween
        let layer = &e.current_drawing().unwrap().layers[0];
        assert_eq!(layer.opacity, 1.0);
        assert!((layer.opacity_at(0) - 1.0).abs() < 1e-6);
        assert!((layer.opacity_at(5) - 0.2).abs() < 1e-6);
        assert!((layer.opacity_at(2) - 0.68).abs() < 1e-5);
        // out of keyframe mode, a keyed property still keys
        e.set_keyframe_mode(false);
        e.go_to_frame(10);
        assert!(e.set_drawing_layer_opacity(0.5));
        assert_eq!(opacity_keys(&e), vec![0, 5, 9]);
        // and the frame drawn shows the keyed opacity
        let frame = e.render_frame();
        assert!((frame.leaves()[0].opacity - 0.5).abs() < 1e-6);
    }

    #[test]
    fn the_opacity_slider_shows_the_keyed_opacity_of_the_frame() {
        let mut e = editor();
        assert_eq!(e.drawing_layer_opacity(), Some(1.0));
        // keyed in keyframe mode: the slider goes where it was let go, the plain value staying
        e.set_keyframe_mode(true);
        e.go_to_frame(6);
        assert!(e.set_drawing_layer_opacity(0.2));
        assert_eq!(e.current_drawing().unwrap().layers[0].opacity, 1.0);
        let shown = |e: &Editor| e.drawing_layer_opacity().unwrap();
        assert!((shown(&e) - 0.2).abs() < 1e-6);
        // the frames between show the tween; out of keyframe mode too
        e.go_to_frame(3);
        assert!((shown(&e) - 0.68).abs() < 1e-5);
        e.set_keyframe_mode(false);
        assert!((shown(&e) - 0.68).abs() < 1e-5);
        assert!(e.set_drawing_layer_opacity(0.4));
        assert!((shown(&e) - 0.4).abs() < 1e-6);
    }

    /// The opacities the canvas lays groups at on the current frame, the outermost first.
    fn laid(e: &mut Editor) -> Vec<f32> {
        fn walk<T>(items: &[Layered<T>], out: &mut Vec<f32>) {
            for item in items {
                if let Layered::Group { items, opacity, .. } = item {
                    out.push(*opacity);
                    walk(items, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&e.render_frame().layers, &mut out);
        out
    }

    fn close(a: &[f32], b: &[f32]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5)
    }

    #[test]
    fn a_drawings_group_keys_its_opacity_by_the_frame_and_its_rows_opacity_is_one_for_all_frames() {
        let mut e = editor();
        let inside = e.current_drawing().unwrap().layers[0].id;
        assert!(e.add_layer_group());
        let group = e.current_drawing().unwrap().layers[0].id;
        assert_eq!(e.move_entries(LayerList::DrawingLayers, &[inside], DropOn::Into(group)), Ok(true));
        e.select_drawing_layer(0);
        assert_eq!(e.property_tabs(), ["Group Layer", "Animation Layer"]);
        e.set_keyframe_mode(true);
        // the Group Layer tab's slider: a key on this frame and one on the first
        e.go_to_frame(6);
        assert!(e.set_drawing_layer_opacity(0.2));
        assert_eq!(opacity_keys(&e), vec![0, 5]);
        assert!(close(&laid(&mut e), &[0.2]));
        e.go_to_frame(3);
        assert!(close(&laid(&mut e), &[0.68]));
        e.go_to_frame(1);
        assert!(close(&laid(&mut e), &[]));
        // the Animation Layer tab's: no key, the row fainter on every frame, over the group's keys
        e.go_to_frame(6);
        assert!(e.set_layer_opacity(0.5));
        assert!(e.clip().unwrap().layers[0].keyframes.channel(OPACITY).is_none());
        assert_eq!(opacity_keys(&e), vec![0, 5]);
        assert!(close(&laid(&mut e), &[0.5, 0.2]));
        e.go_to_frame(1);
        assert_eq!(e.layer_opacity(), 0.5);
        assert!(close(&laid(&mut e), &[0.5]));
    }

    #[test]
    fn a_group_of_rows_opacity_slider_keys_and_shows_the_frames_opacity() {
        let mut e = editor();
        assert!(e.add_row_group());
        let (group, inside) = (e.clip().unwrap().layers[0].id, e.clip().unwrap().layers[1].id);
        assert_eq!(e.move_entries(LayerList::Rows, &[inside], DropOn::Into(group)), Ok(true));
        e.select_layer(0);
        let keys = |e: &Editor| e.clip().unwrap().layers[0].keyframes.channel(OPACITY).map(frames).unwrap_or_default();
        // out of keyframe mode, without keys: the plain value
        assert!(e.set_layer_opacity(0.8));
        assert!(keys(&e).is_empty() && e.layer_opacity() == 0.8);
        // in it: a key on this frame and one on the first, the plain value staying
        e.set_keyframe_mode(true);
        e.go_to_frame(6);
        assert!(e.set_layer_opacity(0.2));
        assert_eq!(keys(&e), vec![0, 5]);
        assert_eq!(e.clip().unwrap().layers[0].opacity, 0.8);
        // the slider and the canvas show the frame's opacity
        for (frame, opacity) in [(6, 0.2), (3, 0.56), (1, 0.8)] {
            e.go_to_frame(frame);
            assert!((e.layer_opacity() - opacity).abs() < 1e-5, "{frame}: {}", e.layer_opacity());
            assert!(close(&laid(&mut e), &[opacity]), "{frame}");
        }
        // out of keyframe mode a keyed opacity still keys; undo takes the key back
        e.set_keyframe_mode(false);
        e.go_to_frame(10);
        assert!(e.set_layer_opacity(0.6));
        assert_eq!(keys(&e), vec![0, 5, 9]);
        assert!(close(&laid(&mut e), &[0.6]));
        assert!(e.undo());
        assert_eq!(keys(&e), vec![0, 5]);
    }

    #[test]
    fn each_frames_opacity_key_is_an_undo_step_of_its_own() {
        let mut e = editor();
        e.set_keyframe_mode(true);
        // one drag on a frame: one step
        e.go_to_frame(6);
        assert!(e.set_drawing_layer_opacity(0.5));
        assert!(e.set_drawing_layer_opacity(0.2));
        // another on another frame: another
        e.go_to_frame(10);
        assert!(e.set_drawing_layer_opacity(0.7));
        assert!(e.set_drawing_layer_opacity(0.6));
        assert_eq!(opacity_keys(&e), vec![0, 5, 9]);
        assert!(e.undo());
        assert_eq!(opacity_keys(&e), vec![0, 5]);
        // the frame reached by the jump buttons too
        e.fast_forward();
        assert_eq!(e.frame(), 10);
        assert!(e.set_drawing_layer_opacity(0.7));
        e.fast_reverse();
        assert!(e.set_drawing_layer_opacity(0.3));
        assert!(e.undo());
        assert_eq!(opacity_keys(&e), vec![0, 5, 9]);
        assert!(e.undo());
        assert_eq!(opacity_keys(&e), vec![0, 5]);
        assert!(e.undo());
        assert!(opacity_keys(&e).is_empty());
    }

    #[test]
    fn onion_skin_shows_a_neighbour_at_its_keyed_opacity() {
        let mut e = editor();
        let id = e.current_drawing().unwrap().layers[0].id;
        e.set_keyframe_mode(true);
        e.go_to_frame(10);
        assert!(e.set_drawing_layer_opacity(0.2));
        e.go_to_frame(11);
        assert!(e.add_drawing());
        e.go_to_frame(11);
        e.set_onion_skin(true);
        let seen: Vec<f32> = e.render_frame().leaves().iter().filter(|l| l.id == id).map(|l| l.opacity).collect();
        assert!(close(&seen, &[0.2]), "{seen:?}");
    }

    #[test]
    fn a_fill_reading_every_layer_sees_them_at_their_keyed_opacity() {
        let mut e = editor();
        e.set_keyframe_mode(true);
        e.go_to_frame(6);
        assert!(e.set_drawing_layer_opacity(0.2));
        let id = e.current_drawing().unwrap().layers[0].id;
        e.set_fill_settings(FillSettings { all_layers: true, ..FillSettings::default() });
        let seen: Vec<f32> = e.fill_source(id).0.iter().map(|(_, opacity)| *opacity).collect();
        assert!(close(&seen, &[0.2]), "{seen:?}");
    }

    /// The rows as (label, header, line).
    fn seen(e: &Editor) -> Vec<(String, Option<String>, u32)> {
        e.key_rows().into_iter().map(|r| (r.label, r.header, r.line)).collect()
    }

    fn row(label: &str, header: Option<&str>, line: u32) -> (String, Option<String>, u32) {
        (label.to_owned(), header.map(str::to_owned), line)
    }

    fn effect_id(e: &Editor, row: bool, k: usize) -> tooncraft_engine::project::Id {
        let list =
            if row { &e.project.scenes[0].layers[0].effects } else { &e.current_drawing().unwrap().layers[0].effects };
        list[k].id
    }

    #[test]
    fn each_effect_shows_its_keyable_settings_under_its_kind_the_rows_effects_first() {
        use tooncraft_engine::effects;
        let mut e = editor();
        e.set_keyframe_mode(true);
        assert!(e.add_effect(false, effects::GAUSSIAN_BLUR));
        assert!(e.add_effect(false, effects::DROP_SHADOW));
        assert!(e.add_effect(true, effects::SHARPNESS));
        // renamed: the header still names the kind
        e.project.scenes[0].layers[0].drawings[0].layers[0].effects[0].name = "Soft".into();
        assert_eq!(
            seen(&e),
            vec![
                row("Sharpness", Some("Sharpness"), 1),
                row("Blur Radius", Some("Gaussian Blur"), 3),
                row("Blur Radius", Some("Drop Shadow"), 5),
                row("Color", None, 6),
                row("Opacity", None, 7),
                row("Offset", None, 8),
                row("Position", Some("Pixel Layer"), 10),
                row("Rotation", None, 11),
                row("Scale", None, 12),
                row("Opacity", None, 13),
            ]
        );
        assert_eq!(e.key_lines(), 14);
        // Add Keyframe on the shadow's colour and offset, the blur's radius: the settings there
        e.go_to_frame(5);
        for r in [3, 5, 1] {
            e.pick_key_row(Some(r));
            assert!(e.add_keyframe());
        }
        let l = &e.current_drawing().unwrap().layers[0];
        let shadow = &l.effects[1].keyframes;
        assert_eq!(shadow.channel("co").map(|c| c.kind), Some(tooncraft_engine::keyframes::RGB));
        assert_eq!(shadow.float_at("os.x", 4), Some(20.0));
        assert_eq!(shadow.float_at("os.y", 4), Some(20.0));
        assert_eq!(l.effects[0].keyframes.float_at("ra", 4), Some(20.0));
        assert_eq!(e.key_rows()[5].keys, vec![1, 5]);
        // a parallax keys nothing: no header of its own, but the layer's own rows headed
        let mut e = editor();
        e.set_keyframe_mode(true);
        assert!(e.add_effect(false, effects::PARALLAX));
        assert_eq!(seen(&e)[0], row("Position", Some("Pixel Layer"), 1));
        // a pixelate's size keyed whole
        assert!(e.add_effect(false, effects::PIXELATE));
        e.pick_key_row(Some(0));
        assert!(e.add_keyframe());
        let px = &e.current_drawing().unwrap().layers[0].effects[1].keyframes;
        assert_eq!(px.channel("cs").map(|c| c.kind), Some(tooncraft_engine::keyframes::INT));
    }

    #[test]
    fn only_the_selected_effects_rows_show_when_the_setting_asks() {
        use tooncraft_engine::effects;
        let mut e = editor();
        e.set_keyframe_mode(true);
        assert!(e.add_effect(false, effects::GAUSSIAN_BLUR));
        assert!(e.add_effect(false, effects::HALFTONE));
        assert!(e.add_effect(true, effects::SHARPNESS));
        e.select_effect(Some(effect_id(&e, false, 1)));
        assert_eq!(e.key_rows().len(), 9);
        e.set_only_selected_effect(true);
        // the halftone's alone, without a header
        assert_eq!(seen(&e), vec![row("Size", None, 0), row("Rotation", None, 1), row("Bleed", None, 2)]);
        // the row's own effect picked, or none: everything again
        e.select_effect(Some(effect_id(&e, true, 0)));
        assert_eq!(e.key_rows().len(), 9);
        e.select_effect(None);
        assert_eq!(e.key_rows().len(), 9);
    }

    #[test]
    fn groups_open_into_their_rows_from_the_rows_menu_and_close_again() {
        use crate::editor::KeyRowAction as A;
        use tooncraft_engine::effects;
        let mut e = editor();
        e.set_keyframe_mode(true);
        assert!(e.add_effect(false, effects::DROP_SHADOW));
        assert!(e.add_effect(false, effects::WARP));
        let labels = |e: &Editor| e.key_rows().into_iter().map(|r| r.label).collect::<Vec<_>>();
        // Hide and the row's own items, then Copy and Delete Keyframes
        let menu = |own: Vec<A>| {
            let mut first = vec![A::Hide];
            first.extend(own);
            vec![first, vec![A::Copy], vec![A::DeleteKeyframes]]
        };
        // a tap picks the shadow's Offset; a second tap opens its menu
        assert!(!e.tap_key_row(3));
        assert!(e.tap_key_row(3));
        assert_eq!(e.key_row_menu(), menu(vec![A::ExpandGroup]));
        assert!(e.key_row_action(A::ExpandGroup));
        assert_eq!(labels(&e)[3..6], ["Offset X", "Offset Y", "Control Points"]);
        // a row from the open group closes it
        e.pick_key_row(Some(4));
        assert_eq!(e.key_row_menu(), menu(vec![A::CollapseGroup]));
        assert!(e.key_row_action(A::CollapseGroup));
        assert_eq!(labels(&e)[3], "Offset");
        assert!(e.key_rows()[3].selected);
        // the warp's Control Points: sixteen points, the second across on the third line opening
        // into its X and Y
        e.pick_key_row(Some(4));
        assert!(e.key_row_action(A::ExpandGroup));
        assert_eq!(e.key_rows().len(), 4 + 16 + 4);
        assert_eq!(labels(&e)[4 + 9], "Control 2, 3");
        e.pick_key_row(Some(4 + 9));
        assert_eq!(e.key_row_menu(), menu(vec![A::CollapseGroup, A::ExpandGroup]));
        assert!(e.key_row_action(A::ExpandGroup));
        assert_eq!(labels(&e)[13..15], ["Control 2, 3 X", "Control 2, 3 Y"]);
        assert_eq!(e.key_rows().len(), 4 + 17 + 4);
        // a key on its Y: Delete Keyframes takes it (one undo step)
        e.go_to_frame(3);
        e.pick_key_row(Some(14));
        assert!(e.add_keyframe());
        let warp = |e: &Editor| e.current_drawing().unwrap().layers[0].effects[1].keyframes.clone();
        assert_eq!(warp(&e).channels.len(), 1);
        assert!(warp(&e).channel("cy,1,2").is_some());
        assert_eq!(e.key_row_menu(), menu(vec![A::CollapseGroup]));
        assert!(e.key_row_action(A::DeleteKeyframes));
        assert!(warp(&e).channels.is_empty());
        assert!(e.undo());
        assert_eq!(warp(&e).channels.len(), 1);
        // the point closed again; Scale opens into Scale X and Y
        e.pick_key_row(Some(13));
        assert!(e.key_row_action(A::CollapseGroup));
        assert_eq!(e.key_rows().len(), 4 + 16 + 4);
        let scale = e.key_rows().iter().position(|r| r.label == "Scale").unwrap();
        e.pick_key_row(Some(scale));
        assert!(e.key_row_action(A::ExpandGroup));
        assert_eq!(labels(&e)[scale..scale + 3], ["Scale X", "Scale Y", "Opacity"]);
    }

    #[test]
    fn keys_are_picked_moved_eased_and_deleted() {
        let mut e = editor();
        e.pick_key_row(Some(3));
        e.go_to_frame(4);
        e.add_keyframe();
        assert!(e.pick_key(3, 1));
        assert_eq!(e.frame(), 1);
        assert!(e.key_picked());
        let bounce = Easing::new(EaseKind::Bounce);
        assert!(e.set_picked_easing(bounce.clone()));
        assert_eq!(e.picked_easing(), Some(bounce));
        // a second change of the easing joins the first undo step
        assert!(e.set_picked_easing(Easing::new(EaseKind::Sine)));
        assert!(e.undo());
        assert_eq!(e.picked_easing(), Some(Easing::new(EaseKind::Linear)));
        assert!(e.pick_key(3, 4));
        assert!(e.move_picked_key(7));
        assert_eq!(opacity_keys(&e), vec![0, 6]);
        assert!(e.delete_keyframe());
        assert_eq!(opacity_keys(&e), vec![0]);
        assert!(e.picked_keys().is_empty() && e.key_picked());
        assert!(!e.pick_key(3, 9));
    }
}
