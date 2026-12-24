//! What a project read from a file keeps of the file beyond our model, so that saving puts all of
//! it back:
//!
//! - each record of ours as it was read, with the keys we don't use, and our values then (to tell
//!   what changed since: only those values are written over the record's own);
//! - the records, rows and files of kinds we don't show, each tied to the object of ours it
//!   belongs to, and written while that object is in the project;
//! - the project's own rows, tables and files.
//!
//! Lists of UUIDs that hold our objects among others (a scene's layer order, a group's children,
//! a row's drawings, a drawing's layers) are merged: the others keep their places after the
//! object of ours they followed.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde_json::Value;

use super::EditState;
use super::ids::Kind;
use super::json::first_number;
use super::sqlite::Value as Cell;
use crate::colour::Rgba;
use crate::onion::OnionSkin;
use crate::playback::Loop;
use crate::project::{Id, Project};
use crate::raster::Raster;

/// The columns of the tables we write, in their order, and their types.
pub const META_I: [(&str, &str); 2] = [("key", "TEXT"), ("value", "INTEGER")];
pub const META_D: [(&str, &str); 2] = [("key", "TEXT"), ("value", "BLOB")];
pub const SCENES: [(&str, &str); 2] = [("id", "TEXT"), ("index", "INTEGER")];
pub const CLIPS: [(&str, &str); 1] = [("id", "TEXT")];
pub const AUDIO: [(&str, &str); 2] = [("id", "TEXT"), ("fileType", "INTEGER")];
pub const SHARED: [(&str, &str); 9] = [
    ("ownerId", "TEXT"),
    ("ownerType", "INTEGER"),
    ("textureId", "TEXT"),
    ("width", "INTEGER"),
    ("height", "INTEGER"),
    ("x", "INTEGER"),
    ("y", "INTEGER"),
    ("w", "INTEGER"),
    ("h", "INTEGER"),
];
pub const OWNERS: [(&str, &str); 4] =
    [("ownerId", "TEXT"), ("ownerType", "INTEGER"), ("textureId", "TEXT"), ("index", "INTEGER")];
pub const CLIP_ROW: [(&str, &str); 2] = [("id", "TEXT"), ("data", "BLOB")];
pub const LAYERS: [(&str, &str); 3] = [("id", "TEXT"), ("type", "INTEGER"), ("data", "BLOB")];
pub const DRAWINGS: [(&str, &str); 2] = [("id", "TEXT"), ("data", "BLOB")];

/// The Library's folders, and the statement that makes their table.
pub const FOLDERS: [(&str, &str); 5] =
    [("id", "TEXT"), ("name", "TEXT"), ("lMD", "DATETIME"), ("children", "BLOB"), ("otherData", "BLOB")];
pub const FOLDERS_SQL: &str = "CREATE TABLE \"folders\" (\"id\" TEXT PRIMARY KEY NOT NULL, \"name\" TEXT NOT NULL, \
     \"lMD\" DATETIME NOT NULL, \"children\" BLOB NOT NULL, \"otherData\" BLOB)";

/// The project database's tables we read, and a scene's.
pub const PROJECT_TABLES: [&str; 9] = [
    "folders",
    "meta_i",
    "meta_d",
    "scenes",
    "res_anim_clips",
    "res_video_clips",
    "res_audio_clips",
    "res_shared_textures",
    "res_shared_owners",
];
pub const SCENE_TABLES: [&str; 4] = ["meta_i", "animationClip", "layers", "drawings"];

/// Whom a kept part belongs to: it is written while its owner is in the project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Owner {
    Project,
    Scene(Id),
    Row(Id),
    Drawing(Id),
}

/// What a group passes down to the layers in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inherit {
    pub visible: bool,
    pub locked: bool,
    pub opacity: f32,
}

impl Inherit {
    pub const NONE: Inherit = Inherit { visible: true, locked: false, opacity: 1.0 };

    /// A layer's own opacity, for it to show at `shown` within the groups.
    pub fn own_opacity(self, shown: f32) -> f32 {
        if self.opacity > 1e-6 { (shown / self.opacity).clamp(0.0, 1.0) } else { shown }
    }
}

/// An opacity, plain or keyframed (at its first key), within 0..1.
pub fn opacity(v: Option<&Value>) -> f32 {
    v.and_then(first_number).map_or(1.0, |o| o.clamp(0.0, 1.0) as f32)
}

/// Our values of an object as they were read (or made, for what reading made up).
#[derive(Clone, Debug, PartialEq)]
pub enum Snap {
    Clip {
        name: String,
        fps: u32,
        /// Its canvas (the project's, for a scene).
        size: (u32, u32),
        /// Its rows from the file, the top one first.
        rows: Vec<Id>,
        background: Rgba,
        background_visible: bool,
        thumbnail_frame: u32,
        /// Its camera's row as read, if `cL` named one we read.
        camera: Option<Id>,
        /// Its transform hierarchy as read (over the rows we read).
        hierarchy: crate::hierarchy::Hierarchy,
        /// Its frame markers as read.
        markers: Vec<crate::markers::FrameMarker>,
    },
    Background {
        colour: Rgba,
        visible: bool,
        infinite: bool,
        in_symbols: bool,
        name: String,
        locked: bool,
        /// Its effects from the file, in order.
        effects: Vec<Id>,
        /// Its colour's keys as read.
        keyframes: crate::keyframes::Keyframes,
    },
    Row {
        scene: Id,
        name: String,
        visible: bool,
        locked: bool,
        onion: bool,
        opacity: f32,
        fill_reference: bool,
        alpha_lock: bool,
        drawings: Vec<Id>,
        /// Its effects from the file, in order.
        effects: Vec<Id>,
        masking: crate::mask::Masking,
        blend: crate::blending::Blend,
        /// A sound row's mute.
        muted: bool,
    },
    Drawing {
        row: Id,
        start: u32,
        length: u32,
        /// Its layers from the file, the top one first.
        layers: Vec<Id>,
    },
    Pixel {
        drawing: Id,
        name: String,
        visible: bool,
        locked: bool,
        opacity: f32,
        fill_reference: bool,
        alpha_lock: bool,
        pixels: Raster,
        /// Its picture's row in `res_shared_textures`, as read.
        shared: Option<Vec<Cell>>,
        /// A vector layer's shapes as read (placed on the canvas).
        /// (shared with the picture that draws it when it is shown: never held twice more)
        vector: Option<std::sync::Arc<crate::vector::VectorArt>>,
        /// Its keyframes as read.
        keyframes: crate::keyframes::Keyframes,
        /// Its effects from the file, in order.
        effects: Vec<Id>,
        /// Its transform as read.
        transform: crate::transform::Transform,
        masking: crate::mask::Masking,
        blend: crate::blending::Blend,
    },
    /// A group of layers in drawing `parent`, or of rows in scene `parent`.
    Group {
        parent: Id,
        name: String,
        visible: bool,
        locked: bool,
        opacity: f32,
        fill_reference: bool,
        /// Its keyframes and transform as read.
        keyframes: crate::keyframes::Keyframes,
        transform: crate::transform::Transform,
        /// Its effects from the file, in order.
        effects: Vec<Id>,
        masking: crate::mask::Masking,
        blend: crate::blending::Blend,
        collapsed: bool,
        start: Option<u32>,
        end: Option<u32>,
        looping: Option<crate::playback::LoopMode>,
    },
    /// A symbol layer in drawing `drawing`.
    Symbol {
        drawing: Id,
        name: String,
        visible: bool,
        locked: bool,
        opacity: f32,
        fill_reference: bool,
        /// Its keyframes and transform as read.
        keyframes: crate::keyframes::Keyframes,
        transform: crate::transform::Transform,
        /// Its effects from the file, in order.
        effects: Vec<Id>,
        masking: crate::mask::Masking,
        blend: crate::blending::Blend,
        symbol: crate::symbol::SymbolUse,
    },
    /// A path layer in drawing `drawing`.
    Path {
        drawing: Id,
        name: String,
        visible: bool,
        locked: bool,
        opacity: f32,
        fill_reference: bool,
        /// Its keyframes and transform as read.
        keyframes: crate::keyframes::Keyframes,
        transform: crate::transform::Transform,
        /// Its effects from the file, in order.
        effects: Vec<Id>,
        masking: crate::mask::Masking,
        blend: crate::blending::Blend,
        path: crate::vector::path_layer::PathArt,
    },
    /// A text layer in drawing `drawing`.
    Text {
        drawing: Id,
        name: String,
        visible: bool,
        locked: bool,
        opacity: f32,
        fill_reference: bool,
        /// Its keyframes and transform as read.
        keyframes: crate::keyframes::Keyframes,
        transform: crate::transform::Transform,
        /// Its effects from the file, in order.
        effects: Vec<Id>,
        masking: crate::mask::Masking,
        blend: crate::blending::Blend,
        text: crate::text::TextArt,
    },
    /// A sound row's piece of sound in drawing `drawing`.
    Audio {
        drawing: Id,
        name: String,
        visible: bool,
        locked: bool,
        /// Its keyframes as read (the volume's, when it has more than one key).
        keyframes: crate::keyframes::Keyframes,
        audio: crate::audio::AudioUse,
    },
    /// A sound file's facts (`Audio/<id>`).
    Sound { name: String },
    /// A video's facts (`Videos/<id>`): its name, and its length as the record keeps it (0 for
    /// none).
    Video { name: String, duration: f64 },
    /// A video row.
    VideoRow {
        name: String,
        visible: bool,
        locked: bool,
        masking: crate::mask::Masking,
        /// Its effects from the file, in order.
        effects: Vec<Id>,
    },
    /// The camera of scene `scene`.
    /// A transform layer (a row).
    TransformLayer {
        scene: Id,
        name: String,
        visible: bool,
        locked: bool,
        keyframes: crate::keyframes::Keyframes,
        transform: crate::transform::Transform,
        effects: Vec<Id>,
        layer: crate::hierarchy::TransformLayer,
    },
    Camera {
        scene: Id,
        name: String,
        visible: bool,
        locked: bool,
        /// Its keyframes and transform as read.
        keyframes: crate::keyframes::Keyframes,
        transform: crate::transform::Transform,
        /// Its effects from the file, in order.
        effects: Vec<Id>,
        camera: crate::camera::Camera,
    },
    /// An effect, and the layer (row or drawing layer) carrying it.
    Effect { host: Id, effect: crate::effects::Effect },
}

/// A record's JSON held packed: its text as a save writes it, compressed (see [`crate::applz4`]).
/// A large project's records held as trees of values took most of the memory it kept; packed they
/// take a little of what their text does, and come back alike (a save writes the same bytes).
#[derive(Clone, PartialEq, Eq)]
pub struct PackedJson(std::sync::Arc<[u8]>);

/// The longest text a packed record unpacks to.
const MOST_RECORD_TEXT: usize = 1 << 30;

impl PackedJson {
    pub fn pack(v: &Value) -> PackedJson {
        let text = serde_json::to_vec(v).unwrap_or_default();
        PackedJson(crate::applz4::encode(&text).into())
    }

    /// Its text, as a save writes it.
    pub fn text(&self) -> Vec<u8> {
        crate::applz4::decode(&self.0, MOST_RECORD_TEXT).unwrap_or_default()
    }

    /// Its value, unpacked now (null for none).
    pub fn value(&self) -> Value {
        serde_json::from_slice(&self.text()).unwrap_or(Value::Null)
    }

    /// The bytes it takes packed.
    #[cfg(test)]
    pub fn packed_len(&self) -> usize {
        self.0.len()
    }
}

impl From<&Value> for PackedJson {
    fn from(v: &Value) -> PackedJson {
        PackedJson::pack(v)
    }
}

impl std::fmt::Debug for PackedJson {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PackedJson({} bytes)", self.0.len())
    }
}

/// A record of ours as read.
#[derive(Clone, Debug)]
pub struct Record {
    pub json: PackedJson,
    /// The layer's kind (its `type`), for layers.
    pub kind: i64,
    /// The groups it is in, outermost first.
    pub path: Vec<String>,
    /// What those groups pass down to it.
    pub inherit: Inherit,
    pub snap: Snap,
}

/// A scene's table we write ourselves, for its rows we couldn't read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneTable {
    AnimationClip,
    Layers,
    Drawings,
}

/// A part of a kind we don't show.
#[derive(Clone, Debug)]
pub enum Extra {
    /// A layer (a group's own record, a symbol, a text …): a row of a scene's `layers`. A group's
    /// children are merged on writing; `path` is the groups it is in.
    Layer { uuid: String, kind: i64, json: PackedJson, path: Vec<String> },
    /// A drawing: a row of a scene's `drawings`.
    Drawing { uuid: String, json: PackedJson },
    /// A row of a scene's table we couldn't read, as it was, in our columns' order.
    Row { table: SceneTable, cells: Vec<Cell> },
    /// A picture's row in the project's `res_shared_textures`, in our columns' order.
    Shared(Vec<Cell>),
}

/// A table we don't read, written back with its own statement.
#[derive(Clone, Debug)]
pub struct RawTable {
    pub name: String,
    pub sql: String,
    pub rows: Vec<Vec<Cell>>,
}

/// A scene's database beyond its records.
#[derive(Clone, Debug, Default)]
pub struct SceneKept {
    pub meta_i: Vec<Vec<Cell>>,
    pub tables: Vec<RawTable>,
}

/// A row of the project's `meta_d`, in its place.
#[derive(Clone, Debug)]
pub enum MetaD {
    /// The project record (`me`).
    Record,
    /// The editor's state (`eS`).
    Edit,
    /// The drawing guides and ruler (`gS`): the row as read and the guides it read as (written
    /// back as it was while they are unchanged).
    Guides(Vec<Cell>, Option<Box<crate::guides::Guides>>),
    /// What plugins keep in the project (`pD`), written from the project's.
    PluginData,
    /// Any other, as it was, in our columns' order.
    Raw(Vec<Cell>),
}

/// The project's own parts of its file.
#[derive(Clone, Debug, Default)]
pub struct ProjectKept {
    pub meta_i: Vec<Vec<Cell>>,
    pub meta_d: Vec<MetaD>,
    /// The project record as read (from the older form: its keys but the lists, which have tables
    /// of their own here).
    pub record: Value,
    /// Our values of it then: the name and canvas.
    pub name: String,
    pub size: (u32, u32),
    pub edit: Option<Value>,
    pub edit_view: Option<EditView>,
    /// The scenes as listed, and those of ours among them, in order.
    pub scenes: Vec<String>,
    pub scenes_read: Vec<String>,
    pub anim_clips: Vec<Vec<Cell>>,
    pub video_clips: Vec<Vec<Cell>>,
    pub audio_clips: Vec<Vec<Cell>>,
    pub owners: Vec<Vec<Cell>>,
    pub tables: Vec<RawTable>,
    /// Clips of the older form we don't read (symbols' own): written in the database form.
    pub legacy_clips: Vec<(String, Value)>,
    /// Every other file, by its path in the project folder (shared with the saves that write it back,
    /// which know it again by that: see `changes`).
    pub files: BTreeMap<String, std::sync::Arc<Vec<u8>>>,
    /// Each picture file a picture row names, by its UUID (shared with the pictures left packed).
    pub textures: BTreeMap<String, std::sync::Arc<Vec<u8>>>,
    /// Our scenes' thumbnails as read, by the scene's UUID.
    pub thumbnails: HashMap<String, std::sync::Arc<Vec<u8>>>,
    /// Folders, by their path.
    pub folders: BTreeSet<String>,
}

/// Everything a project read from a file keeps of it.
#[derive(Clone, Default)]
pub struct Kept {
    /// Our objects' records, by what they are.
    pub records: HashMap<(Kind, Id), Record>,
    /// What reading made up (a row for a scene without one, a layer for a drawing without one),
    /// as made: left out of the file while still so.
    pub made: HashMap<Id, Snap>,
    /// The parts we don't show, in the order read.
    pub extras: Vec<(Owner, Extra)>,
    pub scenes: HashMap<Id, SceneKept>,
    pub project: Option<ProjectKept>,
}

impl std::fmt::Debug for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let files = self.project.as_ref().map_or(0, |p| p.files.len() + p.textures.len());
        write!(
            f,
            "Kept {{ {} records, {} made, {} extras, {} files }}",
            self.records.len(),
            self.made.len(),
            self.extras.len(),
            files
        )
    }
}

/// The items of the list at `prefix` (a group's path, or none for the top list) that `objects`
/// (bottom first, each with the groups it is in) make: each object itself where it sits right
/// there, else the group under `prefix` that holds it; once each, in order.
pub fn positioned(objects: &[(String, Vec<String>)], prefix: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (uuid, path) in objects {
        let Some(rest) = path.strip_prefix(prefix) else { continue };
        let item = rest.first().unwrap_or(uuid);
        if seen.insert(item.clone()) {
            out.push(item.clone());
        }
    }
    out
}

/// `original` with the items placed by our objects now (`after`, in order) in place of those
/// placed then (`before`): every other item stays right after the placed item it followed (or
/// first, when none came before it), and objects of ours that were there (`ours` tells which) but
/// aren't placed now are left out. `None` when nothing moved: the list stays as it was.
pub fn merge(
    original: &[Value],
    before: &[String],
    after: &[String],
    ours: &dyn Fn(&str) -> bool,
) -> Option<Vec<Value>> {
    if before == after {
        return None;
    }
    let placed: HashSet<&str> = after.iter().map(String::as_str).collect();
    let mut first = Vec::new();
    let mut following: HashMap<&str, Vec<Value>> = HashMap::new();
    let mut anchor: Option<&str> = None;
    for item in original {
        match item.as_str() {
            Some(u) if placed.contains(u) => anchor = placed.get(u).copied(),
            Some(u) if ours(u) => {}
            _ => match anchor {
                Some(a) => following.entry(a).or_default().push(item.clone()),
                None => first.push(item.clone()),
            },
        }
    }
    let mut out = first;
    for a in after {
        out.push(Value::String(a.clone()));
        if let Some(rest) = following.remove(a.as_str()) {
            out.extend(rest);
        }
    }
    Some(out)
}

/// `list` without the strings in `gone`.
pub fn without(list: &[Value], gone: &HashSet<String>) -> Vec<Value> {
    list.iter().filter(|v| !v.as_str().is_some_and(|s| gone.contains(s))).cloned().collect()
}

/// A list of pairs (key, value, key, value …) without the pairs whose key is in `gone`; with
/// `inner`, each value that is a list loses those strings too.
pub fn pairs_without(list: &[Value], gone: &HashSet<String>, inner: bool) -> Vec<Value> {
    let (pairs, rest) = list.as_chunks::<2>();
    let mut out = Vec::with_capacity(list.len());
    for [k, v] in pairs {
        if k.as_str().is_some_and(|s| gone.contains(s)) {
            continue;
        }
        out.push(k.clone());
        out.push(match v.as_array() {
            Some(items) if inner => Value::Array(without(items, gone)),
            _ => v.clone(),
        });
    }
    out.extend(rest.iter().cloned());
    out
}

/// The editor's state as the file names it: by UUID.
#[derive(Clone, Debug, PartialEq)]
pub struct EditView {
    pub frame: u32,
    pub scene: Option<String>,
    /// The animation clip open in the editor when it isn't a scene (written as the selected clip in
    /// the scene's place).
    pub clip: Option<String>,
    pub row: Option<String>,
    pub layer: Option<String>,
    pub drawing: Option<String>,
    pub onion: OnionSkin,
    pub onion_enabled: bool,
    pub looping: Loop,
    pub magnetic: bool,
    pub keyframe_mode: bool,
    pub effects_enabled: bool,
    pub export: super::ProjectExport,
    pub secondary_rows: Vec<String>,
    pub secondary_layers: Vec<String>,
    pub secondary_drawings: Vec<String>,
    /// Each scene's own (by its UUID), in the scenes' order, then each symbol clip's kept.
    pub scene_views: Vec<(String, super::SceneView)>,
    /// Keyframe mode's hidden rows and open groups by their row's UUID: each track's owner's UUID
    /// and channel, in order.
    pub hidden_tracks: Vec<(String, Vec<(String, String)>)>,
    pub open_tracks: Vec<(String, Vec<(String, String)>)>,
    pub selected_points: Vec<(usize, usize)>,
    /// The selected effect's UUID, keyframe mode's selected rows (each its owner's UUID and
    /// channel, in order) and their selected keys' places.
    pub effect: Option<String>,
    pub key_rows: Vec<(String, String)>,
    pub key_picks: Vec<((String, String), Vec<usize>)>,
}

/// `state` in `p` (whose scenes have UUIDs `scenes`), by UUID.
pub fn edit_view(p: &Project, state: &EditState, scenes: &[String]) -> EditView {
    let ids = &p.file;
    let open = state.scene.min(p.scenes.len().saturating_sub(1));
    // the animation clip open (its own selections), else the scene
    let symbol = state.clip.and_then(|id| p.symbols.iter().find(|s| s.clip.id == id)).map(|s| &*s.clip);
    let clip = symbol.or_else(|| p.scenes.get(open));
    let row = clip.and_then(|c| c.layers.get(state.layer.min(c.layers.len().saturating_sub(1))));
    let drawing = row.and_then(|r| r.drawings.iter().find(|d| d.covers(state.frame)));
    let layer = drawing.and_then(|d| d.layers.get(state.drawing_layer.min(d.layers.len().saturating_sub(1))));
    let uuid = |id: Option<Id>| id.map(|id| ids.uuid(Kind::Object, id));
    // a clip's id there stands for its paper's row
    let clips: std::collections::HashSet<Id> =
        p.scenes.iter().chain(p.symbols.iter().map(|s| &*s.clip)).map(|c| c.id).collect();
    let row_uuid = |id: Id| ids.uuid(if clips.contains(&id) { Kind::Background } else { Kind::Object }, id);
    let tracks = |list: &[(Id, Vec<super::KeptTrack>)]| -> Vec<(String, Vec<(String, String)>)> {
        let mut out: Vec<(String, Vec<(String, String)>)> = list
            .iter()
            .filter(|(_, t)| !t.is_empty())
            .map(|(row, t)| {
                let mut t: Vec<(String, String)> = t.iter().map(|k| (row_uuid(k.owner), k.channel.clone())).collect();
                t.sort();
                t.dedup();
                (row_uuid(*row), t)
            })
            .collect();
        out.sort();
        out
    };
    EditView {
        frame: state.frame.max(1),
        scene: scenes.get(open).cloned(),
        clip: symbol.map(|c| ids.uuid(Kind::Object, c.id)),
        row: uuid(row.map(|r| r.id)),
        layer: uuid(layer.map(|l| l.id)),
        drawing: uuid(drawing.map(|d| d.id)),
        onion: state.onion,
        onion_enabled: state.onion_enabled,
        looping: state.looping,
        magnetic: state.magnetic,
        keyframe_mode: state.keyframe_mode,
        effects_enabled: state.effects_enabled,
        export: state.export,
        secondary_rows: state.secondary_rows.iter().map(|id| ids.uuid(Kind::Object, *id)).collect(),
        secondary_layers: state.secondary_layers.iter().map(|id| ids.uuid(Kind::Object, *id)).collect(),
        secondary_drawings: state.secondary_drawings.iter().map(|id| ids.uuid(Kind::Object, *id)).collect(),
        scene_views: scenes
            .iter()
            .enumerate()
            .map(|(i, u)| (u.clone(), state.scene_view(i)))
            .chain(
                state
                    .symbol_views
                    .iter()
                    .filter(|(id, _)| p.symbols.iter().any(|s| s.clip.id == *id))
                    .map(|(id, v)| (ids.uuid(Kind::Object, *id), *v)),
            )
            .collect(),
        hidden_tracks: tracks(&state.hidden_tracks),
        open_tracks: tracks(&state.open_tracks),
        selected_points: state.selected_points.clone(),
        effect: uuid(state.selected_effect),
        key_rows: {
            let mut rows: Vec<(String, String)> =
                state.key_rows.iter().map(|k| (row_uuid(k.owner), k.channel.clone())).collect();
            rows.sort();
            rows.dedup();
            rows
        },
        key_picks: {
            let mut picks: Vec<((String, String), Vec<usize>)> = state
                .key_picks
                .iter()
                .filter(|(_, places)| !places.is_empty())
                .map(|(k, places)| ((row_uuid(k.owner), k.channel.clone()), places.clone()))
                .collect();
            picks.sort();
            picks
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| (*x).to_owned()).collect()
    }

    fn objects(v: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        v.iter().map(|(u, p)| ((*u).to_owned(), s(p))).collect()
    }

    /// A record is held packed: its text as a save writes it (the same bytes), its value as read,
    /// in a part of the room (a vector layer's strokes: under a fifth).
    #[test]
    fn a_record_is_held_packed_and_comes_back_alike() {
        let strokes: Vec<Value> = (0..400)
            .map(|i| json!({"p": [[f64::from(i) * 0.5, 10.25], [f64::from(i) * 0.5 + 3.0, 11.75]], "w": 4.0, "c": [0.1, 0.2, 0.3, 1.0]}))
            .collect();
        let record = json!({"v": 3, "Na": "Ink", "sh": strokes, "o": 1.0});
        let text = serde_json::to_vec(&record).unwrap();
        let packed = PackedJson::pack(&record);
        assert_eq!(packed.text(), text);
        assert_eq!(packed.value(), record);
        println!("a record of {} bytes held in {}", text.len(), packed.packed_len());
        assert!(packed.packed_len() * 5 < text.len(), "{} of {}", packed.packed_len(), text.len());
        // copies share it
        let copy = packed.clone();
        assert_eq!(copy, packed);
        assert_eq!(PackedJson::pack(&Value::Null).value(), Value::Null);
    }

    #[test]
    fn objects_in_groups_place_their_group() {
        let o = objects(&[("r1", &[]), ("r2", &["g"]), ("r3", &["g", "h"]), ("r4", &[])]);
        assert_eq!(positioned(&o, &[]), s(&["r1", "g", "r4"]));
        assert_eq!(positioned(&o, &s(&["g"])), s(&["r2", "h"]));
        assert_eq!(positioned(&o, &s(&["g", "h"])), s(&["r3"]));
        assert!(positioned(&o, &s(&["x"])).is_empty());
    }

    #[test]
    fn other_items_keep_their_places_after_ours() {
        let original = json!(["bg", "r1", "sym", "g", "r4", "cam"]);
        let original = original.as_array().unwrap();
        let ours = |u: &str| ["r1", "r4", "r5"].contains(&u);
        let before = s(&["r1", "g", "r4"]);
        // nothing moved: the list as it was
        assert_eq!(merge(original, &before, &before, &ours), None);
        // r4 deleted: what followed it follows what came before it
        let after = merge(original, &before, &s(&["r1", "g"]), &ours).unwrap();
        assert_eq!(after, json!(["bg", "r1", "sym", "g", "cam"]).as_array().unwrap().clone());
        // a new row between r1 and the group, and r4 moved to the bottom
        let after = merge(original, &before, &s(&["r4", "r1", "r5", "g"]), &ours).unwrap();
        assert_eq!(after, json!(["bg", "r4", "cam", "r1", "sym", "r5", "g"]).as_array().unwrap().clone());
        // the group's last row deleted: the group stays where it was, as any other item
        let after = merge(original, &before, &s(&["r1", "r4"]), &ours).unwrap();
        assert_eq!(after, json!(["bg", "r1", "sym", "g", "r4", "cam"]).as_array().unwrap().clone());
    }

    #[test]
    fn lists_lose_what_is_gone() {
        let gone: HashSet<String> = s(&["a", "c"]).into_iter().collect();
        assert_eq!(without(json!(["a", "b", 3, "c"]).as_array().unwrap(), &gone), vec![json!("b"), json!(3)]);
        let pairs = json!(["a", [], "b", ["c", "d"], "c", 1, "e"]);
        assert_eq!(pairs_without(pairs.as_array().unwrap(), &gone, true), vec![json!("b"), json!(["d"]), json!("e")]);
        assert_eq!(pairs_without(pairs.as_array().unwrap(), &gone, false)[1], json!(["c", "d"]));
    }
}
