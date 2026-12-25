//! Reading a project folder into our model, from either form: SQLite databases holding JSON, or
//! the older plain JSON files. What our model doesn't hold is kept (see `kept`), each part tied to
//! the object of ours it belongs to, for saving to put back.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use serde_json::{Map, Value, json};

use super::ids::{FileIds, Kind, is_clip_name, is_plain};
use super::json::{array_at, bool_at, f64_at, first_key, get, i64_at, int, number, str_at};
use super::kept::{
    self, Extra, Inherit, Kept, MetaD, Owner, ProjectKept, RawTable, Record, SceneKept, SceneTable, Snap, opacity,
};
use super::sqlite::{self, Table, Value as Cell};
use super::{EditState, Error, FRAME_WIDTH, Opened, SceneView, Source, is_safe_path};
use crate::audio::VOLUME;
use crate::audio::{AudioUse, Sound, SoundType};
use crate::blending::{self, Blend};
use crate::colour::Rgba;
use crate::easing::{EaseKind, Easing};
use crate::effects::{self, Effect, EffectKind};
use crate::folders::{Folder, FolderItem};
use crate::geom::Vec2;
use crate::groups::Group;
use crate::guides::Guides;
use crate::keyframes::{Channel, Keyframes, OPACITY};
use crate::mask::{GUIDE, Masking};
use crate::onion::{MAX_COUNT, OnionMode, OnionOrder, OnionSkin};
use crate::playback::{Loop, LoopMode};
use crate::project::{
    AnimationLayer, Clip, Drawing, DrawingLayer, Id, MAX_FPS, MAX_SIDE, MIN_FPS, MIN_SIDE, PAPER_COLOUR, PAPER_NAME,
    Paper, Project,
};
use crate::raster::Raster;
use crate::symbol::{Symbol, SymbolUse, TIME};
use crate::text::{TEXT_VERSION, TextArt};
use crate::texture;
use crate::transform::Transform;
use crate::vector::path::{PathPoint, Subpath};
use crate::vector::path_layer::{PATH_VERSION, PathArt};
use crate::vector::{Paint, VectorArt, VectorShape};

/// The newest versions we read: the project database's, the project record's, the older JSON
/// project's, a scene's, a drawing's, a layer's common part's and the editor state's.
const DATABASE_VERSION: i64 = 1;
const RECORD_VERSION: i64 = 1;
const JSON_PROJECT_VERSION: i64 = 3;
const SCENE_DATABASE_VERSION: i64 = 1;
pub(super) const CLIP_VERSION: i64 = 5;
const DRAWING_VERSION: i64 = 3;
const LAYER_VERSION: i64 = 3;
pub(super) const CAMERA_VERSION: i64 = 2;
/// The transform layer record's version (1 the older one, its transform in channels).
pub(super) const TRANSFORM_LAYER_VERSION: i64 = 2;
pub(super) const VECTOR_VERSION: i64 = 3;
pub(super) const SYMBOL_VERSION: i64 = 2;
pub(super) const AUDIO_VERSION: i64 = 2;
/// The newest video row and video record read (and the form written).
pub(super) const VIDEO_VERSION: i64 = 1;
const EDIT_VERSION: i64 = 6;

/// The most JSON read from one file or row.
const MOST_JSON: usize = 64 << 20;
/// The last frame a drawing may reach.
pub const MOST_FRAMES: i64 = 100_000;
/// The most drawing layers read (each keeps a canvas-sized table of tiles).
const MOST_LAYERS: usize = 100_000;
/// The most selected path points read.
const MOST_POINTS: usize = 100_000;
/// The largest picture read, in pixels: the most a picture's reach may take (a layer's picture
/// grown past its canvas by strokes on it moved, turned or scaled away from the page).
const MOST_PIXELS: usize = crate::raster::MOST_REACH_PIXELS as usize;
/// How deep groups may nest.
const MOST_NESTING: usize = 16;
/// How deep a kept part's own parts are followed; deeper ones stay with the scene.
const MOST_KEPT_DEPTH: usize = 64;

/// The keys of the older form's resources record that become tables or the deletion lists.
const RESOURCE_KEYS: [&str; 12] = ["v", "tx", "an", "vi", "au", "sT", "tO", "dRI", "txD", "anD", "viD", "auD"];

/// What `data` says of the project.
struct Head {
    id: String,
    name: String,
    size: (u32, u32),
    fps: u32,
    created: Option<String>,
    /// When it was last opened, and the scene whose picture stands for it.
    opened: Option<String>,
    thumbnail: Option<String>,
    /// Minutes open since the last backup (`mO`).
    minutes_open: u32,
    /// The scenes' UUIDs, in order, as listed.
    scenes: Vec<String>,
    /// Every clip's UUID (the scenes and the symbols' own).
    clips: Vec<String>,
    /// The rows of `res_shared_textures`, in our columns' order.
    shared: Vec<Vec<Cell>>,
    /// The rows of `folders`, in our columns' order.
    folders: Vec<Vec<Cell>>,
    edit: Option<Value>,
    /// The drawing guides' record (`gS`).
    guides: Option<Value>,
    /// What plugins keep in the project (`pD`).
    plugin_data: Option<Value>,
    /// The rest of the project's own parts.
    kept: ProjectKept,
}

/// A layer's picture: its texture's UUID and the area it covers on the canvas.
#[derive(Clone, Debug)]
struct Shared {
    texture: String,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
}

fn parse(bytes: &[u8]) -> Option<Value> {
    if bytes.len() > MOST_JSON {
        return None;
    }
    serde_json::from_slice(bytes).ok()
}

fn text(s: &str) -> Cell {
    Cell::Text(s.to_owned())
}

/// The rows of `table` in the order of `columns` (found by name, in any case); a column it lacks
/// reads as null.
fn normalised(table: &Table, columns: &[(&str, &str)]) -> Vec<Vec<Cell>> {
    let at: Vec<Option<usize>> =
        columns.iter().map(|(n, _)| table.columns.iter().position(|c| c.eq_ignore_ascii_case(n))).collect();
    table
        .rows
        .iter()
        .map(|row| at.iter().map(|i| i.and_then(|i| row.get(i)).cloned().unwrap_or(Cell::Null)).collect())
        .collect()
}

fn text_of(row: &[Cell], at: usize) -> Option<&str> {
    row.get(at).and_then(Cell::as_text)
}

fn int_of(row: &[Cell], at: usize) -> Option<i64> {
    row.get(at).and_then(Cell::as_int)
}

/// The JSON object in cell `at` of `row`.
fn json_of(row: &[Cell], at: usize) -> Option<Value> {
    row.get(at).and_then(Cell::as_bytes).and_then(parse).filter(Value::is_object)
}

/// The rows of table `table` of `db`, in the order of `columns`.
fn table_rows(db: &sqlite::Database, table: &str, columns: &[(&str, &str)]) -> Vec<Vec<Cell>> {
    db.table(table).map(|t| normalised(&t, columns)).unwrap_or_default()
}

/// The tables of `db` we don't read (all but `known`), to write back as they are.
fn other_tables(db: &sqlite::Database, known: &[&str]) -> Vec<RawTable> {
    db.tables()
        .into_iter()
        .filter(|(n, _)| !known.iter().any(|k| k.eq_ignore_ascii_case(n)))
        .filter_map(|(name, sql)| {
            let rows = db.table(&name)?.rows;
            Some(RawTable { name, sql, rows })
        })
        .collect()
}

fn side(v: Option<i64>) -> u32 {
    v.unwrap_or(1920).clamp(i64::from(MIN_SIDE), i64::from(MAX_SIDE)) as u32
}

fn fps_of(f: f64) -> u32 {
    (f.round() as i64).clamp(i64::from(MIN_FPS), i64::from(MAX_FPS)) as u32
}

/// The fields the project record and the older JSON project share.
fn head_fields(record: &Value) -> Head {
    let re = get(record, "re");
    Head {
        id: str_at(record, "id").filter(|s| !s.is_empty()).map_or_else(super::ids::random_uuid, str::to_owned),
        name: str_at(record, "na").unwrap_or("Unnamed").to_owned(),
        size: (side(re.and_then(|r| i64_at(r, "w"))), side(re.and_then(|r| i64_at(r, "h")).or(Some(1080)))),
        fps: f64_at(record, "fr").map_or(crate::project::DEFAULT_FPS, fps_of),
        created: str_at(record, "cD").map(str::to_owned),
        opened: str_at(record, "oD").map(str::to_owned),
        thumbnail: get(record, "tC").and_then(handle_id).map(str::to_owned),
        minutes_open: i64_at(record, "mO").map_or(0, |m| m.clamp(0, i64::from(u32::MAX)) as u32),
        scenes: Vec::new(),
        clips: Vec::new(),
        shared: Vec::new(),
        folders: Vec::new(),
        edit: None,
        guides: None,
        plugin_data: None,
        kept: ProjectKept::default(),
    }
}

fn head_from_database(bytes: &[u8]) -> Result<Head, Error> {
    let db = sqlite::open(bytes).ok_or_else(|| Error::Damaged("the project database can't be read".into()))?;
    let meta_i = table_rows(&db, "meta_i", &kept::META_I);
    let version = meta_i
        .iter()
        .find(|r| text_of(r, 0) == Some("v"))
        .and_then(|r| int_of(r, 1))
        .ok_or_else(|| Error::Damaged("the project database has no version".into()))?;
    if version > DATABASE_VERSION {
        return Err(Error::Unsupported(format!("project database version {version}")));
    }
    let (mut record, mut edit, mut guides, mut plugin_data, mut meta_d) = (None, None, None, None, Vec::new());
    for row in table_rows(&db, "meta_d", &kept::META_D) {
        let key = text_of(&row, 0).map(str::to_owned);
        match key.as_deref() {
            Some("me") if record.is_none() => match json_of(&row, 1) {
                Some(v) => {
                    record = Some(v);
                    meta_d.push(MetaD::Record);
                }
                None => meta_d.push(MetaD::Raw(row)),
            },
            // a damaged editor state gives way to ours
            Some("eS") if edit.is_none() => {
                if let Some(v) = json_of(&row, 1) {
                    edit = Some(v);
                    meta_d.push(MetaD::Edit);
                }
            }
            Some("gS") if guides.is_none() => match json_of(&row, 1) {
                Some(v) => {
                    guides = Some(v);
                    meta_d.push(MetaD::Guides(row, None));
                }
                None => meta_d.push(MetaD::Raw(row)),
            },
            Some("pD") if plugin_data.is_none() => match json_of(&row, 1) {
                Some(v) => {
                    plugin_data = Some(v);
                    meta_d.push(MetaD::PluginData);
                }
                None => meta_d.push(MetaD::Raw(row)),
            },
            _ => meta_d.push(MetaD::Raw(row)),
        }
    }
    let record = record.ok_or_else(|| Error::Damaged("the project has no record".into()))?;
    let record_version = i64_at(&record, "v").unwrap_or(1);
    if record_version > RECORD_VERSION {
        return Err(Error::Unsupported(format!("project record version {record_version}")));
    }
    let mut head = head_fields(&record);
    let mut scenes: Vec<(i64, String)> = table_rows(&db, "scenes", &kept::SCENES)
        .iter()
        .filter_map(|r| Some((int_of(r, 1).unwrap_or(0), text_of(r, 0)?.to_owned())))
        .collect();
    scenes.sort_by_key(|s| s.0);
    head.scenes = scenes.into_iter().map(|s| s.1).collect();
    let anim_clips = table_rows(&db, "res_anim_clips", &kept::CLIPS);
    head.clips = anim_clips.iter().filter_map(|r| text_of(r, 0).map(str::to_owned)).collect();
    head.shared = table_rows(&db, "res_shared_textures", &kept::SHARED);
    head.folders = table_rows(&db, "folders", &kept::FOLDERS);
    head.edit = edit;
    head.guides = guides;
    head.plugin_data = plugin_data;
    head.kept = ProjectKept {
        meta_i,
        meta_d,
        record,
        anim_clips,
        video_clips: table_rows(&db, "res_video_clips", &kept::CLIPS),
        audio_clips: table_rows(&db, "res_audio_clips", &kept::AUDIO),
        owners: table_rows(&db, "res_shared_owners", &kept::OWNERS),
        tables: other_tables(&db, &kept::PROJECT_TABLES),
        ..ProjectKept::default()
    };
    Ok(head)
}

fn shared_of(
    texture: &str,
    area: (Option<i64>, Option<i64>, Option<i64>, Option<i64>),
    size: (Option<i64>, Option<i64>),
) -> Shared {
    let coord = |v: Option<i64>| v.unwrap_or(0).clamp(-(1 << 24), 1 << 24) as i32;
    let len = |v: Option<i64>| v.unwrap_or(0).clamp(0, 1 << 16) as u32;
    Shared {
        texture: texture.to_owned(),
        x: coord(area.0),
        y: coord(area.1),
        w: len(area.2.or(size.0)),
        h: len(area.3.or(size.1)),
    }
}

/// A handle's UUID: `{"v":1,"id":…}`, or a plain string.
fn handle_id(h: &Value) -> Option<&str> {
    h.as_str().or_else(|| str_at(h, "id"))
}

fn head_from_json(bytes: &[u8]) -> Result<Head, Error> {
    let d = parse(bytes)
        .filter(Value::is_object)
        .ok_or_else(|| Error::NotAProject("the project data is neither a database nor JSON".into()))?;
    let version = i64_at(&d, "v").unwrap_or(1);
    if version > JSON_PROJECT_VERSION {
        return Err(Error::Unsupported(format!("project version {version}")));
    }
    let mut head = head_fields(&d);
    head.scenes = array_at(&d, "sc").iter().filter_map(handle_id).map(str::to_owned).collect();
    let resources = get(&d, "rs").cloned().unwrap_or(Value::Null);
    let ids = |key: &str| -> Vec<String> {
        array_at(&resources, key).iter().filter_map(handle_id).map(str::to_owned).collect()
    };
    head.clips = ids("an");
    // owners and their pictures, one after the other: the rows of the database form
    let mut used = HashSet::new();
    for [owner, value] in array_at(&resources, "sT").as_chunks::<2>().0 {
        let tx = get(value, "tx");
        let (Some(layer), Some(texture)) = (str_at(owner, "l"), tx.and_then(|t| str_at(t, "id"))) else { continue };
        let area = get(value, "cA");
        let (o, s) = (area.and_then(|a| get(a, "o")), area.and_then(|a| get(a, "s")));
        let sz = tx.and_then(|t| get(t, "sz"));
        let at = |v: Option<&Value>, k: &str| v.and_then(|v| i64_at(v, k));
        let n = |v: Option<i64>| Cell::Int(v.unwrap_or(0));
        head.shared.push(vec![
            text(layer),
            Cell::Int(i64_at(owner, "t").unwrap_or(1)),
            text(texture),
            n(at(sz, "x").or(at(s, "x"))),
            n(at(sz, "y").or(at(s, "y"))),
            n(at(o, "x")),
            n(at(o, "y")),
            n(at(s, "x").or(at(sz, "x"))),
            n(at(s, "y").or(at(sz, "y"))),
        ]);
        used.insert(texture.to_owned());
    }
    // pictures shared by several layers: each picture, then the list of its owners
    let mut owners = Vec::new();
    for [texture, list] in array_at(&resources, "tO").as_chunks::<2>().0 {
        let Some(texture) = handle_id(texture) else { continue };
        for (i, owner) in list.as_array().map_or(&[][..], Vec::as_slice).iter().enumerate() {
            let Some(layer) = str_at(owner, "l") else { continue };
            owners.push(vec![
                text(layer),
                Cell::Int(i64_at(owner, "t").unwrap_or(1)),
                text(texture),
                Cell::Int(i as i64),
            ]);
        }
    }
    let audio_clips = array_at(&resources, "au")
        .iter()
        .filter_map(|h| {
            let kind = match get(h, "fT") {
                Some(Value::String(s)) => Cell::Text(s.clone()),
                Some(v) => int(v).map_or_else(|| Cell::Text(String::new()), Cell::Int),
                None => Cell::Text(String::new()),
            };
            Some(vec![text(handle_id(h)?), kind])
        })
        .collect();
    let rows = |key: &str| -> Vec<Vec<Cell>> { ids(key).iter().map(|id| vec![text(id)]).collect() };
    // the deletion lists; what else the resources record holds, and the pictures it lists that
    // no layer uses, go with them (their record passes over what it doesn't know)
    let list = |key: &str| get(&resources, key).filter(|v| v.is_array()).cloned().unwrap_or_else(|| json!([]));
    let mut others = Map::new();
    others.insert("v".into(), json!(1));
    for key in ["dRI", "txD"] {
        others.insert(key.into(), list(key));
    }
    others.insert("tSD".into(), json!([]));
    for key in ["anD", "viD", "auD"] {
        others.insert(key.into(), list(key));
    }
    if let Some(m) = resources.as_object() {
        for (k, v) in m.iter().filter(|(k, _)| !RESOURCE_KEYS.contains(&k.as_str())) {
            others.insert(k.clone(), v.clone());
        }
    }
    let unused: Vec<Value> = array_at(&resources, "tx")
        .iter()
        .filter(|t| !handle_id(t).is_some_and(|id| used.contains(id)))
        .cloned()
        .collect();
    if !unused.is_empty() {
        others.insert("tx".into(), Value::Array(unused));
    }
    // the project record: the same keys but the lists, which are tables here, and the
    // thumbnail's clip by its UUID
    let mut record = d.as_object().cloned().unwrap_or_default();
    for key in ["sc", "rs", "eS"] {
        record.remove(key);
    }
    record.insert("v".into(), json!(RECORD_VERSION));
    if let Some(clip) = record.get("tC").and_then(handle_id).map(str::to_owned) {
        record.insert("tC".into(), Value::String(clip));
    }
    head.edit = get(&d, "eS").filter(|e| e.is_object()).cloned();
    let mut meta_d = vec![MetaD::Record];
    if head.edit.is_some() {
        meta_d.push(MetaD::Edit);
    }
    meta_d.push(MetaD::Raw(vec![text("oR"), Cell::Blob(serde_json::to_vec(&others).unwrap_or_default())]));
    head.kept = ProjectKept {
        meta_d,
        record: Value::Object(record),
        anim_clips: rows("an"),
        video_clips: rows("vi"),
        audio_clips,
        owners,
        ..ProjectKept::default()
    };
    Ok(head)
}

/// A clip's paper record as read: its colour, whether it shows, fills everything and shows in
/// symbols, and its row's own (none read: a white page that doesn't show).
struct PaperRead {
    colour: Rgba,
    visible: bool,
    infinite: bool,
    in_symbols: bool,
    paper: Paper,
}

impl Default for PaperRead {
    fn default() -> PaperRead {
        PaperRead { colour: Rgba::WHITE, visible: false, infinite: false, in_symbols: false, paper: Paper::default() }
    }
}

/// A scene's records: the clip itself, its layers (kind and JSON) and drawings, by UUID, in the
/// order read.
#[derive(Default)]
struct RawClip {
    clip: Value,
    layers: Vec<(String, i64, Value)>,
    layer_at: HashMap<String, usize>,
    drawings: Vec<(String, Value)>,
    drawing_at: HashMap<String, usize>,
    /// Rows of its tables we couldn't read.
    rows: Vec<(SceneTable, Vec<Cell>)>,
    /// Records of the older form that can't be kept (no UUID, or one taken).
    lost: usize,
    /// Its database beyond those (nothing, for the older form).
    kept: SceneKept,
}

impl RawClip {
    fn layer(&self, uuid: &str) -> Option<(i64, &Value)> {
        self.layer_at.get(uuid).and_then(|&i| self.layers.get(i)).map(|(_, k, v)| (*k, v))
    }

    fn drawing(&self, uuid: &str) -> Option<&Value> {
        self.drawing_at.get(uuid).and_then(|&i| self.drawings.get(i)).map(|(_, v)| v)
    }

    /// Adds a layer; false if its UUID is taken.
    fn add_layer(&mut self, id: String, kind: i64, json: Value) -> bool {
        if self.layer_at.contains_key(&id) {
            return false;
        }
        self.layer_at.insert(id.clone(), self.layers.len());
        self.layers.push((id, kind, json));
        true
    }

    fn add_drawing(&mut self, id: String, json: Value) -> bool {
        if self.drawing_at.contains_key(&id) {
            return false;
        }
        self.drawing_at.insert(id.clone(), self.drawings.len());
        self.drawings.push((id, json));
        true
    }
}

/// Why a scene was left out.
enum ClipError {
    Newer,
    Damaged,
}

fn raw_clip(bytes: &[u8]) -> Result<RawClip, ClipError> {
    let mut raw = RawClip::default();
    if sqlite::is_database(bytes) {
        let db = sqlite::open(bytes).ok_or(ClipError::Damaged)?;
        raw.kept.meta_i = table_rows(&db, "meta_i", &kept::META_I);
        let version = raw.kept.meta_i.iter().find(|r| text_of(r, 0) == Some("v")).and_then(|r| int_of(r, 1));
        if version.is_some_and(|v| v > SCENE_DATABASE_VERSION) {
            return Err(ClipError::Newer);
        }
        let mut clip = None;
        for row in table_rows(&db, "animationClip", &kept::CLIP_ROW) {
            match json_of(&row, 1) {
                Some(v) if clip.is_none() => clip = Some(v),
                _ => raw.rows.push((SceneTable::AnimationClip, row)),
            }
        }
        raw.clip = clip.ok_or(ClipError::Damaged)?;
        for row in table_rows(&db, "layers", &kept::LAYERS) {
            let read = match (int_of(&row, 1), json_of(&row, 2)) {
                (Some(kind), Some(json)) => {
                    let id = text_of(&row, 0).or_else(|| str_at(&json, "Id")).map(str::to_owned);
                    id.map(|id| (id, kind, json))
                }
                _ => None,
            };
            let added = read.is_some_and(|(id, kind, json)| raw.add_layer(id, kind, json));
            if !added {
                raw.rows.push((SceneTable::Layers, row));
            }
        }
        for row in table_rows(&db, "drawings", &kept::DRAWINGS) {
            let read = json_of(&row, 1).and_then(|json| {
                let id = text_of(&row, 0).or_else(|| str_at(&json, "id")).map(str::to_owned)?;
                Some((id, json))
            });
            let added = read.is_some_and(|(id, json)| raw.add_drawing(id, json));
            if !added {
                raw.rows.push((SceneTable::Drawings, row));
            }
        }
        raw.kept.tables = other_tables(&db, &kept::SCENE_TABLES);
    } else {
        let mut clip = parse(bytes).filter(Value::is_object).ok_or(ClipError::Damaged)?;
        // the layers and drawings sit in the clip here; in the database form they are tables
        let (ly, dr) = match clip.as_object_mut() {
            Some(m) => (m.remove("ly"), m.remove("dr")),
            None => (None, None),
        };
        for wrapper in ly.as_ref().and_then(Value::as_array).map_or(&[][..], Vec::as_slice) {
            let layer = get(wrapper, "l").filter(|l| l.is_object());
            let added = match (i64_at(wrapper, "t"), layer, layer.and_then(|l| str_at(l, "Id"))) {
                (Some(kind), Some(l), Some(id)) => raw.add_layer(id.to_owned(), kind, l.clone()),
                _ => false,
            };
            raw.lost += usize::from(!added);
        }
        for d in dr.as_ref().and_then(Value::as_array).map_or(&[][..], Vec::as_slice) {
            let added = d.is_object() && str_at(d, "id").is_some_and(|id| raw.add_drawing(id.to_owned(), d.clone()));
            raw.lost += usize::from(!added);
        }
        raw.clip = clip;
    }
    if i64_at(&raw.clip, "v").is_some_and(|v| v > CLIP_VERSION) {
        return Err(ClipError::Newer);
    }
    Ok(raw)
}

/// A clip of the older form, if it can go into the database form whole: every layer and drawing
/// with a UUID of its own.
fn legacy_clip(bytes: &[u8]) -> Option<Value> {
    if sqlite::is_database(bytes) {
        return None;
    }
    let clip = parse(bytes).filter(Value::is_object)?;
    if i64_at(&clip, "v").is_some_and(|v| v > CLIP_VERSION) {
        return None;
    }
    if ["ly", "dr"].iter().any(|k| clip.get(*k).is_some_and(|x| !x.is_array() && !x.is_null())) {
        return None;
    }
    let mut seen = HashSet::new();
    for w in array_at(&clip, "ly") {
        let plain = w.as_object().is_some_and(|m| m.keys().all(|k| ["v", "t", "l"].contains(&k.as_str())));
        let id = get(w, "l").filter(|l| l.is_object()).and_then(|l| str_at(l, "Id"));
        let kind = get(w, "t").and_then(Value::as_i64);
        if !plain || kind.is_none() || !id.is_some_and(|id| seen.insert(id.to_owned())) {
            return None;
        }
    }
    seen.clear();
    for d in array_at(&clip, "dr") {
        if !d.is_object() || !str_at(d, "id").is_some_and(|id| seen.insert(id.to_owned())) {
            return None;
        }
    }
    Some(clip)
}

/// What a layer's raw kind is, in our words.
fn kind_name(kind: i64) -> String {
    match kind {
        0 => "pixel layer".into(),
        1 => "vector layer".into(),
        2 => "text layer".into(),
        3 => "path layer".into(),
        4 => "symbol layer".into(),
        5 => "group".into(),
        6 => "camera".into(),
        7 => "placeholder layer".into(),
        8 => "transform layer".into(),
        9 => "sound clip".into(),
        10 => "row".into(),
        11 => "background".into(),
        12 => "video layer".into(),
        100..=106 | 120..=129 => "effect".into(),
        k => format!("layer of unknown kind {k}"),
    }
}

/// One scene being read: its records, which of them are taken, and to whom each belongs.
struct Cx<'r> {
    raw: &'r RawClip,
    clip: Id,
    layers: HashSet<String>,
    drawings: HashSet<String>,
    /// Our rows and drawings in it (each its own owner), and the owner of each part kept, by UUID.
    owners: HashMap<String, Owner>,
}

struct Reader {
    project: Project,
    /// Each layer's picture (owner kind 1), by the layer's UUID: where it goes, and its row.
    shared: HashMap<String, (Shared, usize)>,
    /// Every picture row, in our columns' order.
    shared_rows: Vec<Vec<Cell>>,
    /// The picture rows layers of ours hold.
    claimed: HashSet<usize>,
    /// Every picture file a row names, by its UUID.
    textures: BTreeMap<String, std::sync::Arc<Vec<u8>>>,
    uuids: HashMap<(Kind, Id), String>,
    /// UUIDs given out already: one the file repeats names only the first thing it names.
    used: HashSet<String>,
    skipped: BTreeMap<String, usize>,
    layers_read: usize,
    kept: Kept,
    /// The owner of each part kept, by UUID, across the scenes (for their pictures' rows).
    owner_of: HashMap<String, Owner>,
    /// The canvas of the clip being read (the project's, or a symbol's own).
    canvas: (u32, u32),
    /// Each clip's id, given before any is read (symbol layers name clips read later), by UUID,
    /// and which of them are symbols (listed, not scenes).
    clip_ids: HashMap<String, Id>,
    symbol_uuids: HashSet<String>,
    /// The clips the file holds but doesn't list (another tool's file), by UUID, until a symbol
    /// layer names one; then it is a symbol, given its id, and waits in `unlisted_named` to be read
    /// after the listed ones.
    unlisted: HashSet<String>,
    unlisted_named: Vec<String>,
    /// Each sound read, by its UUID.
    sound_ids: HashMap<String, Id>,
    /// Each video read, by its UUID, and the sound its clip plays of it (once one does).
    video_ids: HashMap<String, Id>,
    video_sounds: HashMap<Id, Id>,
    /// The videos whose files kept no length or one far too short, given their movie's own (see
    /// `video::timing_of`), and the frames their clips' own sound rows were made for.
    lengthened: Vec<(Id, u32)>,
}

impl Reader {
    fn skip(&mut self, what: impl Into<String>) {
        *self.skipped.entry(what.into()).or_default() += 1;
    }

    /// The id of the clip `uuid` a symbol layer names that the project doesn't list but the file
    /// holds (see `unlisted`): a symbol from now on, read after the listed ones. None for any other.
    fn unlisted_symbol(&mut self, uuid: &str) -> Option<Id> {
        if !self.unlisted.remove(uuid) {
            return None;
        }
        let id = self.project.new_id();
        if !self.name(Kind::Object, id, Some(uuid)) {
            return None;
        }
        self.clip_ids.insert(uuid.to_owned(), id);
        self.symbol_uuids.insert(uuid.to_owned());
        self.unlisted_named.push(uuid.to_owned());
        Some(id)
    }

    /// Gives object `id` the UUID `uuid`; false if there is none or the file named another thing
    /// with it first.
    fn name(&mut self, kind: Kind, id: Id, uuid: Option<&str>) -> bool {
        match uuid.filter(|u| !u.is_empty()) {
            Some(u) if self.used.insert(format!("{kind:?}{u}")) => {
                self.uuids.insert((kind, id), u.to_owned());
                true
            }
            _ => false,
        }
    }

    fn record(&mut self, id: (Kind, Id), json: &Value, kind: i64, path: &[String], inherit: Inherit, snap: Snap) {
        self.kept.records.insert(id, Record { json: json.into(), kind, path: path.to_vec(), inherit, snap });
    }

    fn clip(&mut self, uuid: &str, raw: &RawClip, fps: u32, number: usize) -> Clip {
        let (id, named) = match self.clip_ids.get(uuid) {
            Some(&id) => (id, self.uuids.get(&(Kind::Object, id)).is_some_and(|u| u == uuid)),
            None => {
                let id = self.project.new_id();
                (id, self.name(Kind::Object, id, Some(uuid)))
            }
        };
        let mut cx = Cx { raw, clip: id, layers: HashSet::new(), drawings: HashSet::new(), owners: HashMap::new() };
        let mut rows = Vec::new();
        let mut background = None;
        for layer in array_at(&raw.clip, "lO").iter().filter_map(Value::as_str) {
            self.animation_layer(&mut cx, layer, Inherit::NONE, &[], &mut rows, &mut background);
        }
        // our rows are top first
        rows.reverse();
        let from_file: Vec<Id> = rows.iter().map(|r| r.id).collect();
        if rows.is_empty() {
            let row = self.project.new_animation_layer("Layer 1");
            self.made_row(&row, id);
            rows.push(row);
        }
        let PaperRead { colour: background, visible: background_visible, infinite, in_symbols, paper } =
            background.unwrap_or_default();
        let name = str_at(&raw.clip, "na").map_or_else(|| format!("Scene {number}"), str::to_owned);
        let fr = f64_at(&raw.clip, "fr");
        let fps = fr.map_or(fps, fps_of);
        // a rate that isn't whole (a video's 29.97) is kept for the clip's time
        let exact_fps = fr.and_then(crate::project::exact_rate);
        // the thumbnail's frame is kept from the third version of the record on (from 1)
        let thumbnail_frame = if i64_at(&raw.clip, "v").is_some_and(|v| v >= 3) {
            i64_at(&raw.clip, "tF").map_or(1, |f| u32::try_from(f.clamp(1, i64::from(u32::MAX))).unwrap_or(1))
        } else {
            1
        };
        self.orphans(&mut cx);
        for (table, cells) in &raw.rows {
            self.kept.extras.push((Owner::Scene(id), Extra::Row { table: *table, cells: cells.clone() }));
        }
        for _ in 0..raw.lost {
            self.skip("unreadable record (not kept)");
        }
        self.kept.scenes.insert(id, raw.kept.clone());
        self.owner_of.extend(cx.owners);
        let row_ids: HashMap<String, Id> =
            rows.iter().filter_map(|r| Some((self.uuids.get(&(Kind::Object, r.id))?.clone(), r.id))).collect();
        let hierarchy = Self::hierarchy(get(&raw.clip, "tH"), &row_ids);
        // the markers, kept from the fourth record on
        let markers = if i64_at(&raw.clip, "v").is_some_and(|v| v >= 4) {
            crate::markers::read_all(get(&raw.clip, "ma"))
        } else {
            Vec::new()
        };
        if named {
            let size = self.canvas;
            let snap = Snap::Clip {
                name: name.clone(),
                fps,
                size,
                rows: from_file,
                background,
                background_visible,
                thumbnail_frame,
                camera: rows.iter().find(|r| r.is_camera()).map(|r| r.id),
                hierarchy: hierarchy.clone(),
                markers: markers.clone(),
            };
            self.record((Kind::Object, id), &raw.clip, 0, &[], Inherit::NONE, snap);
        }
        let mut clip = Clip {
            id,
            name,
            fps,
            layers: rows,
            background,
            background_visible,
            background_infinite: infinite,
            background_in_symbols: in_symbols,
            paper,
            thumbnail_frame,
            hierarchy,
            markers,
            exact_fps,
        };
        clip.settle_groups();
        clip
    }

    /// Notes a row reading made up (with its drawings and layers), as made.
    fn made_row(&mut self, row: &AnimationLayer, scene: Id) {
        for d in &row.drawings {
            for l in &d.layers {
                self.made_layer(l, d.id);
            }
            let layers = d.layers.iter().map(|l| l.id).collect();
            self.kept.made.insert(d.id, Snap::Drawing { row: row.id, start: d.start, length: d.length, layers });
        }
        let snap = Snap::Row {
            scene,
            name: row.name.clone(),
            visible: row.visible,
            locked: row.locked,
            onion: row.onion_skin,
            opacity: row.opacity,
            fill_reference: row.fill_reference,
            alpha_lock: row.alpha_lock,
            drawings: row.drawings.iter().map(|d| d.id).collect(),
            effects: Vec::new(),
            masking: row.masking,
            blend: row.blend,
            muted: row.muted,
        };
        self.kept.made.insert(row.id, snap);
    }

    fn made_layer(&mut self, l: &DrawingLayer, drawing: Id) {
        let snap = Snap::Pixel {
            drawing,
            name: l.name.clone(),
            visible: l.visible,
            locked: l.locked,
            opacity: l.opacity,
            fill_reference: l.fill_reference,
            alpha_lock: l.alpha_lock,
            pixels: l.pixels.clone(),
            shared: None,
            vector: l.vector.clone().map(std::sync::Arc::new),
            keyframes: l.keyframes.clone(),
            effects: Vec::new(),
            transform: l.transform,
            masking: l.masking,
            blend: l.blend,
        };
        self.kept.made.insert(l.id, snap);
    }

    /// Reads the clip's layer `uuid` (and, for a group, those in it) onto `rows`, bottom first;
    /// keeps what isn't a row.
    fn animation_layer(
        &mut self,
        cx: &mut Cx,
        uuid: &str,
        inherit: Inherit,
        path: &[String],
        rows: &mut Vec<AnimationLayer>,
        background: &mut Option<PaperRead>,
    ) {
        let raw = cx.raw;
        if path.len() > MOST_NESTING || !cx.layers.insert(uuid.to_owned()) {
            self.skip("layer listed twice or nested too deep");
            return;
        }
        let Some((kind, layer)) = raw.layer(uuid) else {
            self.skip("missing layer");
            return;
        };
        let owner = Owner::Scene(cx.clip);
        if i64_at(layer, "V").is_some_and(|v| v > LAYER_VERSION) {
            self.skip(format!("{} from a newer version", kind_name(kind)));
            self.keep_layer(cx, uuid, owner, path, 0);
            return;
        }
        match kind {
            11 if background.is_none() => {
                let colour = get(layer, "co").and_then(first_key).map_or(Rgba::WHITE, rgb);
                let visible = bool_at(layer, "Vi").unwrap_or(true);
                // whether it fills everything, and shows inside symbols: off unless said
                let infinite = bool_at(layer, "if").unwrap_or(false);
                let in_symbols = bool_at(layer, "iS").unwrap_or(false);
                let mut keyframes = Keyframes::read(get(layer, "K"));
                // the first record kept its colour inline: more than one key go into the keys
                if i64_at(layer, "v") == Some(1)
                    && let Some(c) = Keyframes::from_inline_colour(PAPER_COLOUR, get(layer, "co"))
                {
                    keyframes.channels.retain(|k| k.id != PAPER_COLOUR);
                    keyframes.channels.push(c);
                }
                let mut paper = Paper {
                    name: str_at(layer, "Na").map_or_else(|| PAPER_NAME.to_owned(), str::to_owned),
                    locked: bool_at(layer, "Lo").unwrap_or(false),
                    effects: Vec::new(),
                    keyframes,
                };
                if self.name(Kind::Background, cx.clip, Some(uuid)) {
                    let host = cx.clip;
                    paper.effects = self.effects(cx, layer, owner, host);
                    let snap = Snap::Background {
                        colour,
                        visible,
                        infinite,
                        in_symbols,
                        name: paper.name.clone(),
                        locked: paper.locked,
                        effects: paper.effects.iter().map(|e| e.id).collect(),
                        keyframes: paper.keyframes.clone(),
                    };
                    self.record((Kind::Background, cx.clip), layer, kind, path, inherit, snap);
                } else {
                    self.keep_layer(cx, uuid, owner, path, 0);
                }
                *background = Some(PaperRead { colour, visible, infinite, in_symbols, paper });
            }
            11 => {
                self.skip("second background");
                self.keep_layer(cx, uuid, owner, path, 0);
            }
            10 if bool_at(layer, "iA") == Some(true) && !self.sound_row_readable(cx, layer) => {
                self.skip("sound row of sounds not read");
                self.keep_layer(cx, uuid, owner, path, 0);
            }
            10 => {
                let row = self.row(cx, uuid, layer, inherit, path);
                rows.push(row);
            }
            // a video row showing a video read
            12 if i64_at(layer, "v").is_none_or(|v| v <= VIDEO_VERSION)
                && get(layer, "cl").and_then(handle_id).is_some_and(|v| self.video_ids.contains_key(v)) =>
            {
                let video = get(layer, "cl").and_then(handle_id).and_then(|v| self.video_ids.get(v)).copied();
                if let Some(video) = video {
                    let row = self.video_row(cx, uuid, layer, video, path);
                    rows.push(row);
                }
            }
            // the scene's camera: the one its record names, at the top level
            6 if path.is_empty() && str_at(&raw.clip, "cL") == Some(uuid) => {
                if i64_at(layer, "v").is_some_and(|v| v > CAMERA_VERSION) {
                    self.skip("camera from a newer version");
                    self.keep_layer(cx, uuid, owner, path, 0);
                } else {
                    let row = self.camera(cx, uuid, layer);
                    rows.push(row);
                }
            }
            8 if i64_at(layer, "v").is_none_or(|v| v <= TRANSFORM_LAYER_VERSION) => {
                let row = self.transform_layer(cx, uuid, layer, inherit, path);
                rows.push(row);
            }
            5 => {
                let inner = [path, &[uuid.to_owned()]].concat();
                for child in array_at(layer, "ch").iter().filter_map(Value::as_str) {
                    self.animation_layer(cx, child, inherit, &inner, rows, background);
                }
                // after what is in it: over it once the rows are turned top first
                let g = self.group(cx, uuid, layer, path, cx.clip, None);
                rows.push(AnimationLayer {
                    id: g.id,
                    name: g.name,
                    visible: g.visible,
                    locked: g.locked,
                    onion_skin: false,
                    opacity: g.opacity,
                    fill_reference: g.fill_reference,
                    alpha_lock: false,
                    drawings: Vec::new(),
                    effects: g.effects,
                    groups: Vec::new(),
                    masking: g.masking,
                    blend: g.blend,
                    group: Some(Group { collapsed: g.collapsed, start: g.start, end: g.end, looping: g.looping }),
                    depth: path.len(),
                    transform: g.transform,
                    keyframes: g.keyframes,
                    camera: None,
                    sound: false,
                    muted: false,
                    video: None,
                    parallax: crate::parallax::ParallaxLink::default(),
                    transform_layer: None,
                    followed: None,
                });
            }
            k => {
                self.skip(kind_name(k));
                self.keep_layer(cx, uuid, owner, path, 0);
            }
        }
    }

    /// Whether every drawing on sound row `layer` holds one piece of sound, of a sound read, and
    /// nothing else (or the row is read as it is, kept whole).
    fn sound_row_readable(&self, cx: &Cx, layer: &Value) -> bool {
        array_at(layer, "dr").iter().all(|d| {
            let Some(d) = d.as_str().and_then(|d| cx.raw.drawing(d)) else { return false };
            let ly = array_at(d, "ly");
            ly.len() == 1
                && ly.first().and_then(Value::as_str).and_then(|l| cx.raw.layer(l)).is_some_and(|(kind, l)| {
                    kind == 9
                        && i64_at(l, "V").is_none_or(|v| v <= LAYER_VERSION)
                        && i64_at(l, "v").is_none_or(|v| v <= AUDIO_VERSION)
                        && (get(l, "aC").and_then(handle_id).is_some_and(|a| self.sound_ids.contains_key(a))
                            || get(l, "vC").and_then(handle_id).is_some_and(|v| self.video_ids.contains_key(v)))
                })
        })
    }

    /// A sound row's piece of sound from its record `layer`: no picture.
    fn audio_layer(&mut self, uuid: &str, layer: &Value, inherit: Inherit, drawing: Id, sound: Id) -> DrawingLayer {
        let id = self.project.new_id();
        let named = self.name(Kind::Object, id, Some(uuid));
        let vo = get(layer, "vo");
        let mut keyframes = Keyframes::read(get(layer, "K"));
        // the older form keeps the volume as a channel: its keys become the layer's
        if i64_at(layer, "v").unwrap_or(AUDIO_VERSION) < AUDIO_VERSION
            && keyframes.channel(VOLUME).is_none()
            && let Some(c) = Keyframes::from_inline(VOLUME, vo)
        {
            keyframes.channels.push(c);
        }
        let volume = vo.and_then(super::json::first_number).map_or(0.0, |v| v as f32);
        let audio = AudioUse {
            sound,
            offset: i64_at(layer, "sO").unwrap_or(0).clamp(0, MOST_FRAMES) as u32,
            volume: if volume.is_finite() { volume.clamp(crate::audio::QUIETEST, crate::audio::LOUDEST) } else { 0.0 },
        };
        let l = DrawingLayer {
            id,
            name: str_at(layer, "Na").unwrap_or("Layer").to_owned(),
            visible: inherit.visible && bool_at(layer, "Vi").unwrap_or(true),
            locked: inherit.locked || bool_at(layer, "Lo").unwrap_or(false),
            opacity: 1.0,
            fill_reference: false,
            alpha_lock: false,
            pixels: Raster::new(self.canvas.0, self.canvas.1),
            vector: None,
            keyframes,
            effects: Vec::new(),
            transform: Transform::default(),
            groups: Vec::new(),
            masking: Masking::default(),
            blend: blending::NORMAL,
            group: None,
            depth: 0,
            symbol: None,
            path: None,
            text: None,
            audio: Some(audio.clone()),
            untyped: false,
        };
        if named {
            let snap = Snap::Audio {
                drawing,
                name: l.name.clone(),
                visible: l.visible,
                locked: l.locked,
                keyframes: l.keyframes.clone(),
                audio,
            };
            self.record((Kind::Object, id), layer, 9, &[], inherit, snap);
        }
        l
    }

    /// The scene's camera from its record `layer`: a row with no drawings.
    fn camera(&mut self, cx: &mut Cx, uuid: &str, layer: &Value) -> AnimationLayer {
        let id = self.project.new_id();
        let named = self.name(Kind::Object, id, Some(uuid));
        let owner = Owner::Row(id);
        if named {
            cx.owners.insert(uuid.to_owned(), owner);
        }
        let (transform, keyframes) = placed(layer, i64::MAX);
        let effects = self.effects(cx, layer, owner, id);
        let re = get(layer, "re");
        let side =
            |key| re.and_then(|r| i64_at(r, key)).map_or(1, |v| v.clamp(1, i64::from(crate::camera::MAX_SIDE)) as u32);
        let darkening = f64_at(layer, "oD")
            .map(|v| v as f32)
            .filter(|v| v.is_finite())
            .map_or(crate::camera::DEFAULT_DARKENING, |v| v.clamp(0.0, 1.0));
        let origin = array_at(layer, "pO");
        let at = |i: usize| origin.get(i).and_then(number).map(|v| v as f32).filter(|v| v.is_finite()).unwrap_or(0.0);
        let camera = crate::camera::Camera {
            width: side("w"),
            height: side("h"),
            darkening,
            always_darken: bool_at(layer, "aD").unwrap_or(false),
            parallax_origin: Vec2::new(at(0), at(1)),
        };
        let row = AnimationLayer {
            id,
            name: str_at(layer, "Na").unwrap_or(crate::camera::NAME).to_owned(),
            visible: bool_at(layer, "Vi").unwrap_or(true),
            locked: bool_at(layer, "Lo").unwrap_or(false),
            onion_skin: false,
            opacity: 1.0,
            fill_reference: false,
            alpha_lock: false,
            drawings: Vec::new(),
            effects,
            groups: Vec::new(),
            masking: Masking::default(),
            blend: Blend::PassThrough,
            group: None,
            depth: 0,
            transform,
            keyframes,
            camera: Some(camera),
            sound: false,
            muted: false,
            video: None,
            parallax: crate::parallax::ParallaxLink::default(),
            transform_layer: None,
            followed: None,
        };
        if named {
            let snap = Snap::Camera {
                scene: cx.clip,
                name: row.name.clone(),
                visible: row.visible,
                locked: row.locked,
                keyframes: row.keyframes.clone(),
                transform: row.transform,
                effects: row.effects.iter().map(|e| e.id).collect(),
                camera,
            };
            self.record((Kind::Object, id), layer, 6, &[], Inherit::NONE, snap);
        }
        row
    }

    /// A transform layer from its record `layer`: a row with no drawings, its box from `bo`.
    fn transform_layer(
        &mut self,
        cx: &mut Cx,
        uuid: &str,
        layer: &Value,
        inherit: Inherit,
        path: &[String],
    ) -> AnimationLayer {
        let id = self.project.new_id();
        let named = self.name(Kind::Object, id, Some(uuid));
        let owner = Owner::Row(id);
        if named {
            cx.owners.insert(uuid.to_owned(), owner);
        }
        let (transform, keyframes) = placed(layer, i64::MAX);
        let effects = self.effects(cx, layer, owner, id);
        let bo = get(layer, "bo");
        let pair = |key: &str| {
            let a = bo.map(|b| array_at(b, key)).unwrap_or_default();
            let at = |i: usize| a.get(i).and_then(number).map(|v| v as f32).filter(|v| v.is_finite());
            (at(0), at(1))
        };
        let fallback = crate::hierarchy::TransformLayer::new(self.canvas).bounds;
        let bounds = match (pair("o"), pair("s")) {
            ((Some(x), Some(y)), (Some(w), Some(h))) => [x, y, w.max(0.0), h.max(0.0)],
            _ => fallback,
        };
        let layer_data = crate::hierarchy::TransformLayer { bounds };
        let row = AnimationLayer {
            id,
            name: str_at(layer, "Na").unwrap_or(crate::hierarchy::NAME).to_owned(),
            visible: inherit.visible && bool_at(layer, "Vi").unwrap_or(true),
            locked: inherit.locked || bool_at(layer, "Lo").unwrap_or(false),
            onion_skin: false,
            opacity: 1.0,
            fill_reference: false,
            alpha_lock: false,
            drawings: Vec::new(),
            effects,
            groups: Vec::new(),
            masking: Masking::of(get(layer, "MD"), get(layer, GUIDE)),
            blend: Blend::PassThrough,
            group: None,
            depth: path.len(),
            transform,
            keyframes,
            camera: None,
            sound: false,
            muted: false,
            video: None,
            parallax: crate::parallax::ParallaxLink::default(),
            transform_layer: Some(layer_data),
            followed: None,
        };
        if named {
            let snap = Snap::TransformLayer {
                scene: cx.clip,
                name: row.name.clone(),
                visible: row.visible,
                locked: row.locked,
                keyframes: row.keyframes.clone(),
                transform: row.transform,
                effects: row.effects.iter().map(|e| e.id).collect(),
                layer: layer_data,
            };
            self.record((Kind::Object, id), layer, 8, path, inherit, snap);
        }
        row
    }

    /// The scene's transform hierarchy from its record (`tH`), over the rows read (`uuids` names
    /// each one's id): what names nothing read is dropped as the reference drops it.
    fn hierarchy(th: Option<&Value>, ids: &HashMap<String, Id>) -> crate::hierarchy::Hierarchy {
        let mut h = crate::hierarchy::Hierarchy::default();
        let Some(th) = th else { return h };
        let id_of = |v: &Value| v.as_str().and_then(|u| ids.get(u)).copied();
        // a parent not read takes its whole list along; its children aren't made roots
        h.roots = array_at(th, "r").iter().filter_map(id_of).collect();
        let c = array_at(th, "c");
        for pair in c.chunks(2) {
            let (Some(p), Some(list)) = (pair.first(), pair.get(1)) else { continue };
            let Some(p) = id_of(p) else { continue };
            let kids: Vec<Id> = list.as_array().map(|l| l.iter().filter_map(id_of).collect()).unwrap_or_default();
            if !h.children.iter().any(|(q, _)| *q == p) {
                h.children.push((p, kids));
            }
        }
        h.roots.dedup();
        h
    }

    /// Keeps layer `uuid`'s record as it is, for `owner`.
    fn keep_one(&mut self, cx: &mut Cx, uuid: &str, kind: i64, json: &Value, owner: Owner, path: &[String]) {
        cx.owners.insert(uuid.to_owned(), owner);
        let layer = Extra::Layer { uuid: uuid.to_owned(), kind, json: json.into(), path: path.to_vec() };
        self.kept.extras.push((owner, layer));
    }

    /// Keeps layer `uuid` (taken already) and what hangs from it: a row's drawings and their
    /// layers, a group's children.
    fn keep_layer(&mut self, cx: &mut Cx, uuid: &str, owner: Owner, path: &[String], depth: usize) {
        let raw = cx.raw;
        let Some((kind, json)) = raw.layer(uuid) else { return };
        self.keep_one(cx, uuid, kind, json, owner, path);
        if depth > MOST_KEPT_DEPTH {
            return;
        }
        for d in array_at(json, "dr").iter().filter_map(Value::as_str) {
            if cx.drawings.insert(d.to_owned()) {
                self.keep_drawing(cx, d, owner, depth + 1);
            }
        }
        let inner = [path, &[uuid.to_owned()]].concat();
        for c in array_at(json, "ch").iter().filter_map(Value::as_str) {
            if cx.layers.insert(c.to_owned()) {
                self.keep_layer(cx, c, owner, &inner, depth + 1);
            }
        }
    }

    /// Keeps drawing `uuid` (taken already) and its layers.
    fn keep_drawing(&mut self, cx: &mut Cx, uuid: &str, owner: Owner, depth: usize) {
        let raw = cx.raw;
        let Some(json) = raw.drawing(uuid) else { return };
        cx.owners.insert(uuid.to_owned(), owner);
        self.kept.extras.push((owner, Extra::Drawing { uuid: uuid.to_owned(), json: json.into() }));
        if depth > MOST_KEPT_DEPTH {
            return;
        }
        for l in array_at(json, "ly").iter().filter_map(Value::as_str) {
            if cx.layers.insert(l.to_owned()) {
                self.keep_layer(cx, l, owner, &[], depth + 1);
            }
        }
    }

    fn row(&mut self, cx: &mut Cx, uuid: &str, layer: &Value, inherit: Inherit, path: &[String]) -> AnimationLayer {
        let raw = cx.raw;
        let id = self.project.new_id();
        let named = self.name(Kind::Object, id, Some(uuid));
        let owner = Owner::Row(id);
        if named {
            cx.owners.insert(uuid.to_owned(), owner);
        }
        let listed: Vec<&str> = array_at(layer, "dr").iter().filter_map(Value::as_str).collect();
        let mut candidates: Vec<(&str, &Value)> = Vec::new();
        if listed.is_empty() {
            // older drawings name their row instead
            for (d_uuid, d) in &raw.drawings {
                if str_at(d, "l") == Some(uuid) && !cx.drawings.contains(d_uuid) {
                    candidates.push((d_uuid, d));
                }
            }
        } else {
            for d_uuid in listed {
                match raw.drawing(d_uuid) {
                    Some(d) => candidates.push((d_uuid, d)),
                    None => self.skip("missing drawing"),
                }
            }
        }
        let mut accepted: Vec<(&str, &Value, i64)> = Vec::new();
        for (d_uuid, d) in candidates {
            if !cx.drawings.insert(d_uuid.to_owned()) {
                self.skip("drawing listed twice");
                continue;
            }
            if i64_at(d, "v").is_some_and(|v| v > DRAWING_VERSION) {
                self.skip("drawing from a newer version");
                self.keep_drawing(cx, d_uuid, owner, 0);
                continue;
            }
            accepted.push((d_uuid, d, i64_at(d, "s").unwrap_or(1).clamp(1, MOST_FRAMES)));
        }
        // in order, never overlapping
        accepted.sort_by_key(|a| a.2);
        let mut drawings: Vec<Drawing> = Vec::with_capacity(accepted.len());
        for (d_uuid, d, start) in accepted {
            if drawings.last().is_some_and(|prev| i64::from(prev.start) == start) {
                self.skip("drawing on the same frame as another");
                self.keep_drawing(cx, d_uuid, owner, 0);
                continue;
            }
            let drawing = self.drawing(cx, d_uuid, d, id);
            drawings.push(drawing);
        }
        // a drawing starting inside the one before cuts it short
        for i in 1..drawings.len() {
            let start = drawings.get(i).map(|d| d.start);
            if let (Some(start), Some(prev)) = (start, drawings.get_mut(i - 1))
                && start <= prev.end()
            {
                prev.length = start.saturating_sub(prev.start).max(1);
                if let Some(Record { snap: Snap::Drawing { length, .. }, .. }) =
                    self.kept.records.get_mut(&(Kind::Object, prev.id))
                {
                    *length = prev.length;
                }
            }
        }
        let effects = self.effects(cx, layer, owner, id);
        let row = AnimationLayer {
            id,
            name: str_at(layer, "Na").unwrap_or("Layer").to_owned(),
            visible: inherit.visible && bool_at(layer, "Vi").unwrap_or(true),
            locked: inherit.locked || bool_at(layer, "Lo").unwrap_or(false),
            onion_skin: bool_at(layer, "oS").unwrap_or(false),
            opacity: (inherit.opacity * opacity(get(layer, "op"))).clamp(0.0, 1.0),
            fill_reference: bool_at(layer, "Fr").unwrap_or(false),
            alpha_lock: bool_at(layer, "aL").unwrap_or(false),
            drawings,
            effects,
            groups: Vec::new(),
            masking: Masking::of(get(layer, "MD"), get(layer, GUIDE)),
            blend: blend_of(layer, Blend::PassThrough),
            group: None,
            depth: path.len(),
            transform: Transform::default(),
            keyframes: Keyframes::default(),
            camera: None,
            sound: bool_at(layer, "iA").unwrap_or(false),
            muted: bool_at(layer, "mu").unwrap_or(false),
            video: None,
            parallax: crate::parallax::ParallaxLink::default(),
            transform_layer: None,
            followed: None,
        };
        if named {
            let snap = Snap::Row {
                scene: cx.clip,
                name: row.name.clone(),
                visible: row.visible,
                locked: row.locked,
                onion: row.onion_skin,
                opacity: row.opacity,
                fill_reference: row.fill_reference,
                alpha_lock: row.alpha_lock,
                drawings: row.drawings.iter().map(|d| d.id).collect(),
                effects: row.effects.iter().map(|e| e.id).collect(),
                masking: row.masking,
                blend: row.blend,
                muted: row.muted,
            };
            self.record((Kind::Object, id), layer, 10, path, inherit, snap);
        }
        row
    }

    fn drawing(&mut self, cx: &mut Cx, uuid: &str, d: &Value, row: Id) -> Drawing {
        let start = i64_at(d, "s").unwrap_or(1).clamp(1, MOST_FRAMES);
        let end = i64_at(d, "e").unwrap_or(start).clamp(start, MOST_FRAMES);
        let id = self.project.new_id();
        let named = self.name(Kind::Object, id, Some(uuid));
        if named {
            cx.owners.insert(uuid.to_owned(), Owner::Drawing(id));
        }
        let mut layers = Vec::new();
        for l in array_at(d, "ly").iter().filter_map(Value::as_str) {
            self.content_layer(cx, l, Inherit::NONE, &[], &mut layers, id);
        }
        // our layers are top first
        layers.reverse();
        let from_file: Vec<Id> = layers.iter().map(|l| l.id).collect();
        if layers.is_empty() {
            let l = self.project.new_drawing_layer("Layer 1");
            self.made_layer(&l, id);
            layers.push(l);
        }
        let drawing = Drawing { id, start: start as u32, length: (end - start + 1) as u32, layers };
        if named {
            let snap = Snap::Drawing { row, start: drawing.start, length: drawing.length, layers: from_file };
            self.record((Kind::Object, id), d, 0, &[], Inherit::NONE, snap);
        }
        drawing
    }

    /// Reads a drawing's layer `uuid` (and, for a group, those in it) onto `out`, bottom first;
    /// keeps what isn't a pixel layer.
    fn content_layer(
        &mut self,
        cx: &mut Cx,
        uuid: &str,
        inherit: Inherit,
        path: &[String],
        out: &mut Vec<DrawingLayer>,
        drawing: Id,
    ) {
        let raw = cx.raw;
        if path.len() > MOST_NESTING || !cx.layers.insert(uuid.to_owned()) {
            self.skip("layer listed twice or nested too deep");
            return;
        }
        let Some((kind, layer)) = raw.layer(uuid) else {
            self.skip("missing layer");
            return;
        };
        let owner = Owner::Drawing(drawing);
        if i64_at(layer, "V").is_some_and(|v| v > LAYER_VERSION) {
            self.skip(format!("{} from a newer version", kind_name(kind)));
            self.keep_layer(cx, uuid, owner, path, 0);
            return;
        }
        match kind {
            0 if self.layers_read >= MOST_LAYERS => {
                self.skip("pixel layer past the most read");
                self.keep_layer(cx, uuid, owner, path, 0);
            }
            0 => {
                self.layers_read += 1;
                let mut l = self.pixel_layer(uuid, layer, inherit, path, drawing);
                self.layer_effects(cx, layer, owner, &mut l);
                out.push(l);
            }
            // a layer of no kind yet (a placeholder: the base layer's fields alone): what is first
            // put on it gives it its kind
            7 if self.layers_read >= MOST_LAYERS => {
                self.skip("layer past the most read");
                self.keep_layer(cx, uuid, owner, path, 0);
            }
            7 => {
                self.layers_read += 1;
                let mut l = self.pixel_layer(uuid, layer, inherit, path, drawing);
                l.untyped = true;
                self.layer_effects(cx, layer, owner, &mut l);
                out.push(l);
            }
            1 if self.layers_read >= MOST_LAYERS || i64_at(layer, "v").is_some_and(|v| v > VECTOR_VERSION) => {
                self.skip("vector layer past the most read or from a newer version");
                self.keep_layer(cx, uuid, owner, path, 0);
            }
            1 => {
                self.layers_read += 1;
                let mut l = self.vector_layer(uuid, layer, inherit, path, drawing);
                self.layer_effects(cx, layer, owner, &mut l);
                out.push(l);
            }
            2 if self.layers_read >= MOST_LAYERS || i64_at(layer, "v").is_some_and(|v| v > TEXT_VERSION) => {
                self.skip("text layer past the most read or from a newer version");
                self.keep_layer(cx, uuid, owner, path, 0);
            }
            2 => {
                self.layers_read += 1;
                let mut l = self.text_layer(uuid, layer, inherit, path, drawing);
                self.layer_effects(cx, layer, owner, &mut l);
                out.push(l);
            }
            3 if self.layers_read >= MOST_LAYERS || i64_at(layer, "v").is_some_and(|v| v > PATH_VERSION) => {
                self.skip("path layer past the most read or from a newer version");
                self.keep_layer(cx, uuid, owner, path, 0);
            }
            3 => {
                self.layers_read += 1;
                let mut l = self.path_layer(uuid, layer, inherit, path, drawing);
                self.layer_effects(cx, layer, owner, &mut l);
                out.push(l);
            }
            4 if self.layers_read >= MOST_LAYERS || i64_at(layer, "v").is_some_and(|v| v > SYMBOL_VERSION) => {
                self.skip("symbol layer past the most read or from a newer version");
                self.keep_layer(cx, uuid, owner, path, 0);
            }
            4 => {
                let named = get(layer, "cl").and_then(handle_id);
                let listed =
                    named.filter(|c| self.symbol_uuids.contains(*c)).and_then(|c| self.clip_ids.get(c)).copied();
                let clip = match (listed, named) {
                    (Some(id), _) => Some(id),
                    (None, Some(c)) => self.unlisted_symbol(c),
                    (None, None) => None,
                };
                match clip {
                    Some(clip) => {
                        self.layers_read += 1;
                        let mut l = self.symbol_layer(uuid, layer, inherit, path, drawing, clip);
                        self.layer_effects(cx, layer, owner, &mut l);
                        out.push(l);
                    }
                    None => {
                        self.skip("symbol layer of a clip not read");
                        self.keep_layer(cx, uuid, owner, path, 0);
                    }
                }
            }
            9 => {
                let sound = self.layer_sound(layer);
                match sound.filter(|_| path.is_empty() && i64_at(layer, "v").is_none_or(|v| v <= AUDIO_VERSION)) {
                    Some(sound) => {
                        let l = self.audio_layer(uuid, layer, inherit, drawing, sound);
                        out.push(l);
                    }
                    None => {
                        self.skip("piece of sound not read");
                        self.keep_layer(cx, uuid, owner, path, 0);
                    }
                }
            }
            5 => {
                let inner = [path, &[uuid.to_owned()]].concat();
                for child in array_at(layer, "ch").iter().filter_map(Value::as_str) {
                    self.content_layer(cx, child, inherit, &inner, out, drawing);
                }
                // after what is in it: over it once the list is turned top first
                let g = self.group(cx, uuid, layer, path, drawing, Some(drawing));
                out.push(DrawingLayer {
                    id: g.id,
                    name: g.name,
                    visible: g.visible,
                    locked: g.locked,
                    opacity: g.opacity,
                    fill_reference: g.fill_reference,
                    alpha_lock: false,
                    pixels: Raster::new(self.canvas.0, self.canvas.1),
                    vector: None,
                    keyframes: g.keyframes,
                    effects: g.effects,
                    transform: g.transform,
                    groups: Vec::new(),
                    masking: g.masking,
                    blend: g.blend,
                    group: Some(Group { collapsed: g.collapsed, ..Group::default() }),
                    depth: path.len(),
                    symbol: None,
                    path: None,
                    text: None,
                    audio: None,
                    untyped: false,
                });
            }
            k => {
                self.skip(kind_name(k));
                self.keep_layer(cx, uuid, owner, path, 0);
            }
        }
    }

    fn pixel_layer(
        &mut self,
        uuid: &str,
        layer: &Value,
        inherit: Inherit,
        path: &[String],
        drawing: Id,
    ) -> DrawingLayer {
        let id = self.project.new_id();
        let named = self.name(Kind::Object, id, Some(uuid));
        let mut pixels = Raster::new(self.canvas.0, self.canvas.1);
        let mut row = None;
        let (transform, keyframes) = placed(layer, 4);
        if let Some((shared, at)) = self.shared.get(uuid).cloned() {
            self.paint(&mut pixels, &shared);
            if is_plain(&shared.texture) {
                self.name(Kind::Texture, id, Some(&shared.texture));
            }
            if named && self.claimed.insert(at) {
                row = self.shared_rows.get(at).cloned();
            }
        }
        let l = DrawingLayer {
            id,
            name: str_at(layer, "Na").unwrap_or("Layer").to_owned(),
            visible: inherit.visible && bool_at(layer, "Vi").unwrap_or(true),
            locked: inherit.locked || bool_at(layer, "Lo").unwrap_or(false),
            opacity: (inherit.opacity * opacity(get(layer, "op"))).clamp(0.0, 1.0),
            fill_reference: bool_at(layer, "Fr").unwrap_or(false),
            alpha_lock: bool_at(layer, "aL").unwrap_or(false),
            pixels,
            vector: None,
            keyframes,
            effects: Vec::new(),
            transform,
            groups: Vec::new(),
            masking: Masking::of(get(layer, "MD"), get(layer, GUIDE)),
            blend: blend_of(layer, blending::NORMAL),
            group: None,
            depth: path.len(),
            symbol: None,
            path: None,
            text: None,
            audio: None,
            untyped: false,
        };
        if named {
            let snap = Snap::Pixel {
                drawing,
                name: l.name.clone(),
                visible: l.visible,
                locked: l.locked,
                opacity: l.opacity,
                fill_reference: l.fill_reference,
                alpha_lock: l.alpha_lock,
                pixels: l.pixels.clone(),
                shared: row,
                vector: None,
                keyframes: l.keyframes.clone(),
                effects: Vec::new(),
                transform: l.transform,
                masking: l.masking,
                blend: l.blend,
            };
            self.record((Kind::Object, id), layer, 0, path, inherit, snap);
        }
        l
    }

    /// A vector layer: its shapes placed on the canvas by its transform (the older form's strokes
    /// become filled shapes).
    fn vector_layer(
        &mut self,
        uuid: &str,
        layer: &Value,
        inherit: Inherit,
        path: &[String],
        drawing: Id,
    ) -> DrawingLayer {
        let id = self.project.new_id();
        let named = self.name(Kind::Object, id, Some(uuid));
        let art = if i64_at(layer, "v").unwrap_or(VECTOR_VERSION) >= VECTOR_VERSION {
            VectorArt::read(array_at(layer, "s"))
        } else {
            VectorArt { shapes: array_at(layer, "st").iter().filter_map(legacy_stroke).collect() }
        };
        let (transform, keyframes) = placed(layer, VECTOR_VERSION);
        let mut l = DrawingLayer {
            id,
            name: str_at(layer, "Na").unwrap_or("Layer").to_owned(),
            visible: inherit.visible && bool_at(layer, "Vi").unwrap_or(true),
            locked: inherit.locked || bool_at(layer, "Lo").unwrap_or(false),
            opacity: (inherit.opacity * opacity(get(layer, "op"))).clamp(0.0, 1.0),
            fill_reference: bool_at(layer, "Fr").unwrap_or(false),
            alpha_lock: false,
            pixels: Raster::new(self.canvas.0, self.canvas.1),
            vector: Some(art),
            keyframes,
            effects: Vec::new(),
            transform,
            groups: Vec::new(),
            masking: Masking::of(get(layer, "MD"), get(layer, GUIDE)),
            blend: blend_of(layer, blending::NORMAL),
            group: None,
            depth: path.len(),
            symbol: None,
            path: None,
            text: None,
            audio: None,
            untyped: false,
        };
        // drawn the first time it is shown (a large project's art all drawn as it opened took
        // gigabytes), and again whenever it was let go of to keep within the memory's budget
        let shared = l.vector.clone().map(std::sync::Arc::new);
        if let Some(art) = shared.clone() {
            let past = art.reaches_past(self.canvas.0, self.canvas.1);
            let reach = if past { art.reach(self.canvas.0, self.canvas.1) } else { None };
            let draw = std::sync::Arc::new(move |w, h| art.render_reaching(w, h));
            l.pixels = Raster::drawn(self.canvas.0, self.canvas.1, past, reach, draw);
        }
        if named {
            let snap = Snap::Pixel {
                drawing,
                name: l.name.clone(),
                visible: l.visible,
                locked: l.locked,
                opacity: l.opacity,
                fill_reference: l.fill_reference,
                alpha_lock: false,
                pixels: Raster::new(1, 1),
                shared: None,
                vector: shared,
                keyframes: l.keyframes.clone(),
                effects: Vec::new(),
                transform: l.transform,
                masking: l.masking,
                blend: l.blend,
            };
            self.record((Kind::Object, id), layer, 1, path, inherit, snap);
        }
        l
    }

    /// A path layer: its path and style (an older record's first keys, its other keys made
    /// channels), drawn at its drawing's first frame.
    fn path_layer(
        &mut self,
        uuid: &str,
        layer: &Value,
        inherit: Inherit,
        path: &[String],
        drawing: Id,
    ) -> DrawingLayer {
        let id = self.project.new_id();
        let named = self.name(Kind::Object, id, Some(uuid));
        let (transform, mut keyframes) = placed(layer, PATH_VERSION);
        let art = if i64_at(layer, "v") == Some(1) {
            let (art, channels) = PathArt::read_legacy(layer);
            for c in channels {
                if keyframes.channels.iter().all(|k| k.id != c.id) {
                    keyframes.channels.push(c);
                }
            }
            art
        } else {
            PathArt::read(layer)
        };
        let mut l = DrawingLayer {
            id,
            name: str_at(layer, "Na").unwrap_or("Shape").to_owned(),
            visible: inherit.visible && bool_at(layer, "Vi").unwrap_or(true),
            locked: inherit.locked || bool_at(layer, "Lo").unwrap_or(false),
            opacity: (inherit.opacity * opacity(get(layer, "op"))).clamp(0.0, 1.0),
            fill_reference: bool_at(layer, "Fr").unwrap_or(false),
            alpha_lock: false,
            pixels: Raster::new(self.canvas.0, self.canvas.1),
            vector: None,
            keyframes,
            effects: Vec::new(),
            transform,
            groups: Vec::new(),
            masking: Masking::of(get(layer, "MD"), get(layer, GUIDE)),
            blend: blend_of(layer, blending::NORMAL),
            group: None,
            depth: path.len(),
            symbol: None,
            path: Some(art),
            text: None,
            audio: None,
            untyped: false,
        };
        // its shape at its first frame worked out now (what selecting it reads), its pixels drawn
        // the first time it is shown (as a vector layer's)
        if let Some(p) = l.path.as_mut() {
            p.drawn = crate::vector::VectorArt { shapes: vec![p.shape_at(&l.keyframes, p.drawn_at)].into() };
            let shown = std::sync::Arc::new(p.drawn.clone());
            let past = shown.reaches_past(self.canvas.0, self.canvas.1);
            let reach = if past { shown.reach(self.canvas.0, self.canvas.1) } else { None };
            let draw = std::sync::Arc::new(move |w, h| shown.render_reaching(w, h));
            l.pixels = Raster::drawn(self.canvas.0, self.canvas.1, past, reach, draw);
        }
        if named {
            let snap = Snap::Path {
                drawing,
                name: l.name.clone(),
                visible: l.visible,
                locked: l.locked,
                opacity: l.opacity,
                fill_reference: l.fill_reference,
                keyframes: l.keyframes.clone(),
                transform: l.transform,
                effects: Vec::new(),
                masking: l.masking,
                blend: l.blend,
                path: l.path.clone().unwrap_or_default(),
            };
            self.record((Kind::Object, id), layer, 3, path, inherit, snap);
        }
        l
    }

    /// A text layer: its text and style (an older record's first keys, its other keys made
    /// channels), laid out and drawn at its drawing's first frame.
    fn text_layer(
        &mut self,
        uuid: &str,
        layer: &Value,
        inherit: Inherit,
        path: &[String],
        drawing: Id,
    ) -> DrawingLayer {
        let id = self.project.new_id();
        let named = self.name(Kind::Object, id, Some(uuid));
        let (transform, mut keyframes) = placed(layer, TEXT_VERSION);
        let art = if i64_at(layer, "v").unwrap_or(TEXT_VERSION) < TEXT_VERSION {
            let (art, channels) = TextArt::read_legacy(layer);
            for c in channels {
                if keyframes.channels.iter().all(|k| k.id != c.id) {
                    keyframes.channels.push(c);
                }
            }
            art
        } else {
            TextArt::read(layer)
        };
        let mut l = DrawingLayer {
            id,
            name: str_at(layer, "Na").unwrap_or("Layer").to_owned(),
            visible: inherit.visible && bool_at(layer, "Vi").unwrap_or(true),
            locked: inherit.locked || bool_at(layer, "Lo").unwrap_or(false),
            opacity: (inherit.opacity * opacity(get(layer, "op"))).clamp(0.0, 1.0),
            fill_reference: bool_at(layer, "Fr").unwrap_or(false),
            alpha_lock: false,
            pixels: Raster::new(self.canvas.0, self.canvas.1),
            vector: None,
            keyframes,
            effects: Vec::new(),
            transform,
            groups: Vec::new(),
            masking: Masking::of(get(layer, "MD"), get(layer, GUIDE)),
            blend: blend_of(layer, blending::NORMAL),
            group: None,
            depth: path.len(),
            symbol: None,
            path: None,
            text: Some(art),
            audio: None,
            untyped: false,
        };
        l.redraw();
        if named {
            let snap = Snap::Text {
                drawing,
                name: l.name.clone(),
                visible: l.visible,
                locked: l.locked,
                opacity: l.opacity,
                fill_reference: l.fill_reference,
                keyframes: l.keyframes.clone(),
                transform: l.transform,
                effects: Vec::new(),
                masking: l.masking,
                blend: l.blend,
                text: l.text.clone().unwrap_or_default(),
            };
            self.record((Kind::Object, id), layer, 2, path, inherit, snap);
        }
        l
    }

    /// A symbol layer showing clip `clip` (its picture is drawn once the clips are read).
    fn symbol_layer(
        &mut self,
        uuid: &str,
        layer: &Value,
        inherit: Inherit,
        path: &[String],
        drawing: Id,
        clip: Id,
    ) -> DrawingLayer {
        let id = self.project.new_id();
        let named = self.name(Kind::Object, id, Some(uuid));
        let (transform, mut keyframes) = placed(layer, SYMBOL_VERSION);
        // the older form keeps its Time as a channel: one key on the drawing's first frame that
        // doesn't hold is only the plain value (its clip plays on from there); any other one key
        // stays a key (one that holds keeps its clip on that frame: a pose picked for it)
        let time = if i64_at(layer, "v").unwrap_or(SYMBOL_VERSION) < SYMBOL_VERSION {
            let t = get(layer, "t");
            let keyed = Keyframes::from_inline(TIME, t).or_else(|| lone_time_key(t));
            if let Some(mut c) = keyed.filter(|_| keyframes.channel(TIME).is_none()) {
                c.kind = crate::keyframes::INT;
                for k in &mut c.keys {
                    if let crate::keyframes::KeyValue::Float(v) = k.value {
                        k.value = crate::keyframes::KeyValue::Int(v.trunc() as i64);
                    }
                }
                keyframes.channels.retain(|k| k.id != TIME);
                keyframes.channels.push(c);
            }
            t.and_then(super::json::first_number).unwrap_or(1.0)
        } else {
            f64_at(layer, "t").unwrap_or(1.0)
        };
        let lo = get(layer, "lo");
        let symbol = SymbolUse {
            clip,
            time: time.clamp(1.0, MOST_FRAMES as f64) as u32,
            own_rate: bool_at(layer, "oFR").unwrap_or(true),
            muted: bool_at(layer, "mu").unwrap_or(false),
            looping: lo.and_then(|l| bool_at(l, "en")).unwrap_or(true),
            mode: if lo.and_then(|l| i64_at(l, "md")) == Some(1) { LoopMode::Boomerang } else { LoopMode::Normal },
            loop_bounds: (lo.and_then(|l| i64_at(l, "s")), lo.and_then(|l| i64_at(l, "e"))),
            framed: None,
            holds: None,
            fills: None,
            nested: None,
        };
        let l = DrawingLayer {
            id,
            name: str_at(layer, "Na").unwrap_or("Layer").to_owned(),
            visible: inherit.visible && bool_at(layer, "Vi").unwrap_or(true),
            locked: inherit.locked || bool_at(layer, "Lo").unwrap_or(false),
            opacity: (inherit.opacity * opacity(get(layer, "op"))).clamp(0.0, 1.0),
            fill_reference: bool_at(layer, "Fr").unwrap_or(false),
            alpha_lock: false,
            pixels: Raster::new(self.canvas.0, self.canvas.1),
            vector: None,
            keyframes,
            effects: Vec::new(),
            transform,
            groups: Vec::new(),
            masking: Masking::of(get(layer, "MD"), get(layer, GUIDE)),
            blend: blend_of(layer, Blend::PassThrough),
            group: None,
            depth: path.len(),
            symbol: Some(symbol),
            path: None,
            text: None,
            audio: None,
            untyped: false,
        };
        if named {
            let snap = Snap::Symbol {
                drawing,
                name: l.name.clone(),
                visible: l.visible,
                locked: l.locked,
                opacity: l.opacity,
                fill_reference: l.fill_reference,
                keyframes: l.keyframes.clone(),
                transform: l.transform,
                effects: Vec::new(),
                masking: l.masking,
                blend: l.blend,
                symbol: l.symbol.clone().unwrap_or_else(|| SymbolUse::new(clip)),
            };
            self.record((Kind::Object, id), layer, 4, path, inherit, snap);
        }
        l
    }

    /// Paints a layer's picture where it belongs in the layer's own coordinates (its transform
    /// places it on the canvas). Into a layer of nothing yet, it is left packed as the file has it,
    /// to be unpacked the first time it is wanted (see [`Raster::packed`]).
    fn paint(&mut self, pixels: &mut Raster, shared: &Shared) {
        if !is_plain(&shared.texture) {
            self.skip("picture with an unusable name");
            return;
        }
        if pixels.stamp() == 0
            && let Some(bytes) = self.textures.get(&shared.texture)
            && let Some((w, h)) = texture::dimensions(bytes)
            && usize::from(w) * usize::from(h) <= MOST_PIXELS
        {
            let (aw, ah) = (shared.w.min(u32::from(w)), shared.h.min(u32::from(h)));
            if aw > 0 && ah > 0 {
                // (the bytes shared with what the file kept: never held twice)
                let source = crate::raster::PackedSource {
                    bytes: std::sync::Arc::clone(bytes),
                    at: (shared.x, shared.y),
                    area: (aw, ah),
                };
                *pixels = Raster::packed(pixels.width(), pixels.height(), source);
            }
            return;
        }
        let decoded = match self.textures.get(&shared.texture) {
            None => Err("missing picture"),
            Some(bytes) => {
                // its size first: a damaged or crafted file could claim a huge one (an old
                // container that holds none is the size its record gives)
                let record = (shared.w, shared.h);
                let (w, h) = texture::header(bytes).map_or((0, 0), |head| head.size.unwrap_or(record));
                if u64::from(w) * u64::from(h) > MOST_PIXELS as u64 {
                    Err("picture too large")
                } else {
                    texture::decode_sized(bytes, Some(record)).map_err(|_| "damaged picture")
                }
            }
        };
        let t = match decoded {
            Ok(t) => t,
            Err(why) => {
                self.skip(why);
                return;
            }
        };
        // the file keeps blue, green, red, alpha
        let mut px = t.pixels;
        for p in px.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        // an area smaller than the picture: its top-left part
        let (w, h) = (u32::from(t.width), u32::from(t.height));
        let (aw, ah) = (shared.w.min(w), shared.h.min(h));
        if aw == 0 || ah == 0 {
            return;
        }
        if (aw, ah) != (w, h) {
            px = px
                .chunks_exact(w as usize * 4)
                .take(ah as usize)
                .flat_map(|row| row.get(..aw as usize * 4).unwrap_or_default().iter().copied())
                .collect();
        }
        // (what reaches past the canvas kept: see `Raster::reach_over`)
        let side = |v: i64| v.clamp(-(1 << 28), 1 << 28) as i32;
        let (x, y) = (i64::from(shared.x), i64::from(shared.y));
        pixels.reach_over(crate::geom::IRect::new(side(x), side(y), side(x + i64::from(aw)), side(y + i64::from(ah))));
        pixels.paste_any(shared.x, shared.y, aw, ah, &px);
    }

    /// The effects a layer's `Ef` lists, read in order, each recorded with `host` as the layer
    /// carrying it. Those of a newer version are kept for `owner` as they are; ids naming no
    /// effect stay in the list as they were.
    fn effects(&mut self, cx: &mut Cx, layer: &Value, owner: Owner, host: Id) -> Vec<Effect> {
        let raw = cx.raw;
        let mut out = Vec::new();
        for uuid in array_at(layer, "Ef").iter().filter_map(Value::as_str) {
            let Some((kind, json)) = raw.layer(uuid).filter(|(k, _)| effects::is_effect(*k)) else { continue };
            if !cx.layers.insert(uuid.to_owned()) {
                continue;
            }
            if i64_at(json, "V").is_some_and(|v| v > LAYER_VERSION) {
                self.skip("effect from a newer version");
                self.keep_one(cx, uuid, kind, json, owner, &[]);
                continue;
            }
            let id = self.project.new_id();
            let effect = Effect::read(id, kind, json);
            if matches!(effect.kind, EffectKind::Other { .. }) {
                self.skip(format!("{} effect (kept, not drawn)", effects::default_name(kind).to_lowercase()));
            }
            if self.name(Kind::Object, id, Some(uuid)) {
                cx.owners.insert(uuid.to_owned(), owner);
                let snap = Snap::Effect { host, effect: effect.clone() };
                self.record((Kind::Object, id), json, kind, &[], Inherit::NONE, snap);
            }
            out.push(effect);
        }
        out
    }

    /// A group's own values from its record `layer` (its members are read on their own), recorded
    /// as ours: in drawing `drawing`, else in the scene (`parent` the one or the other).
    fn group(
        &mut self,
        cx: &mut Cx,
        uuid: &str,
        layer: &Value,
        path: &[String],
        parent: Id,
        drawing: Option<Id>,
    ) -> GroupRead {
        let id = self.project.new_id();
        let named = self.name(Kind::Object, id, Some(uuid));
        let owner = match drawing {
            Some(d) => Owner::Drawing(d),
            None => Owner::Row(id),
        };
        if named {
            cx.owners.insert(uuid.to_owned(), owner);
        }
        let (transform, keyframes) = placed(layer, i64::MAX);
        let effects = self.effects(cx, layer, owner, id);
        let g = GroupRead {
            id,
            name: str_at(layer, "Na").unwrap_or("Group").to_owned(),
            visible: bool_at(layer, "Vi").unwrap_or(true),
            locked: bool_at(layer, "Lo").unwrap_or(false),
            opacity: opacity(get(layer, "op")),
            fill_reference: bool_at(layer, "Fr").unwrap_or(false),
            keyframes,
            transform,
            effects,
            masking: Masking::of(get(layer, "MD"), get(layer, GUIDE)),
            blend: blend_of(layer, Blend::PassThrough),
            collapsed: bool_at(layer, "co").unwrap_or(false),
            start: frame_at(layer, "sF"),
            end: frame_at(layer, "eF"),
            looping: loop_mode_at(layer),
        };
        if named {
            let snap = Snap::Group {
                parent,
                name: g.name.clone(),
                visible: g.visible,
                locked: g.locked,
                opacity: g.opacity,
                fill_reference: g.fill_reference,
                keyframes: g.keyframes.clone(),
                transform: g.transform,
                effects: g.effects.iter().map(|e| e.id).collect(),
                masking: g.masking,
                blend: g.blend,
                collapsed: g.collapsed,
                start: g.start,
                end: g.end,
                looping: g.looping,
            };
            self.record((Kind::Object, id), layer, 5, path, Inherit::NONE, snap);
        }
        g
    }

    /// Reads drawing layer `l`'s effects from its record `layer`.
    fn layer_effects(&mut self, cx: &mut Cx, layer: &Value, owner: Owner, l: &mut DrawingLayer) {
        l.effects = self.effects(cx, layer, owner, l.id);
        if let Some(Record {
            snap:
                Snap::Pixel { effects, .. }
                | Snap::Symbol { effects, .. }
                | Snap::Path { effects, .. }
                | Snap::Text { effects, .. },
            ..
        }) = self.kept.records.get_mut(&(Kind::Object, l.id))
        {
            *effects = l.effects.iter().map(|e| e.id).collect();
        }
    }

    /// Keeps the scene's records nothing listed: each with the row (or drawing) it names, else
    /// with the scene.
    fn orphans(&mut self, cx: &mut Cx) {
        let raw = cx.raw;
        let scene = Owner::Scene(cx.clip);
        for (uuid, json) in &raw.drawings {
            if cx.drawings.insert(uuid.clone()) {
                let owner = str_at(json, "l").and_then(|l| cx.owners.get(l)).copied().unwrap_or(scene);
                cx.owners.insert(uuid.clone(), owner);
                self.kept.extras.push((owner, Extra::Drawing { uuid: uuid.clone(), json: json.into() }));
            }
        }
        for (uuid, kind, json) in &raw.layers {
            if cx.layers.insert(uuid.clone()) {
                let owner = str_at(json, "DI").and_then(|d| cx.owners.get(d)).copied().unwrap_or(scene);
                self.keep_one(cx, uuid, *kind, json, owner, &[]);
            }
        }
    }

    /// The editor's state from the file's, with its UUIDs found among what was read.
    /// The Library's folders: each row's id, name, dates and what it holds. A child naming
    /// nothing the project has is dropped; a list that can't be read holds nothing; a missing or
    /// bad created date is the changed one.
    fn folders(&mut self, head: &Head) {
        // the folders' ids first: they hold each other
        let mut ids: HashMap<String, Id> = HashMap::new();
        let mut rows = Vec::new();
        for row in &head.folders {
            let Some(uuid) = text_of(row, 0).filter(|u| !ids.contains_key(*u)) else { continue };
            let id = self.project.new_id();
            if !self.name(Kind::Object, id, Some(uuid)) {
                self.skip("folder with a name already used");
                continue;
            }
            ids.insert(uuid.to_owned(), id);
            rows.push((id, row));
        }
        let read: HashSet<Id> =
            self.project.scenes.iter().map(|c| c.id).chain(self.project.symbols.iter().map(|s| s.clip.id)).collect();
        let kept: HashSet<&str> = [&head.kept.anim_clips, &head.kept.video_clips, &head.kept.audio_clips]
            .into_iter()
            .flatten()
            .filter_map(|r| text_of(r, 0))
            .collect();
        for (id, row) in rows {
            let modified = match row.get(2) {
                Some(Cell::Text(t)) => super::json::parse_database_date(t),
                Some(Cell::Int(i)) => i.checked_mul(1000),
                Some(Cell::Real(f)) if f.is_finite() => Some((f * 1000.0).round() as i64),
                _ => None,
            }
            .unwrap_or(0);
            let created = row
                .get(4)
                .and_then(Cell::as_bytes)
                .and_then(parse)
                .and_then(|v| str_at(&v, "cD").and_then(super::json::parse_date))
                .unwrap_or(modified.div_euclid(1000));
            let listed: Vec<String> = row
                .get(3)
                .and_then(Cell::as_bytes)
                .and_then(parse)
                .and_then(|v| v.as_array().map(|a| a.iter().filter_map(|c| c.as_str().map(str::to_owned)).collect()))
                .unwrap_or_default();
            let mut children: Vec<FolderItem> = Vec::new();
            for uuid in &listed {
                let child = if let Some(f) = ids.get(uuid) {
                    FolderItem::Folder(*f)
                } else if let Some(c) = self.clip_ids.get(uuid).filter(|c| read.contains(c)) {
                    FolderItem::Clip(*c)
                } else if kept.contains(uuid.as_str()) {
                    FolderItem::Kept(uuid.clone())
                } else {
                    continue;
                };
                if !children.contains(&child) {
                    children.push(child);
                }
            }
            let name = match row.get(1) {
                Some(Cell::Text(t)) => t.clone(),
                Some(Cell::Int(i)) => i.to_string(),
                Some(Cell::Real(f)) => f.to_string(),
                _ => String::new(),
            };
            self.project.folders.push(Folder { id, name, modified, created, children });
        }
    }

    /// Reads the sounds listed (`res_audio_clips`' rows): each one's facts (`Audio/<id>`) and file
    /// (`Audio/<id>.<kind>`); the paths of the sound files read.
    fn sounds(&mut self, src: &dyn Source, listed: &[Vec<Cell>]) -> HashSet<String> {
        let mut files = HashSet::new();
        for row in listed {
            let Some(uuid) = text_of(row, 0).filter(|u| is_plain(u)) else { continue };
            if self.sound_ids.contains_key(uuid) {
                continue;
            }
            let meta = src.file(&format!("Audio/{uuid}")).and_then(|b| parse(&b));
            let kind = meta
                .as_ref()
                .and_then(|m| str_at(m, "fT"))
                .or_else(|| text_of(row, 1))
                .and_then(SoundType::from_extension);
            let Some(kind) = kind else {
                self.skip("sound of an unknown kind");
                continue;
            };
            let data_path = format!("Audio/{uuid}.{}", kind.extension());
            let Some(bytes) = src.file(&data_path) else {
                self.skip("missing sound file");
                continue;
            };
            let id = self.project.new_id();
            if !self.name(Kind::Object, id, Some(uuid)) {
                continue;
            }
            let name = meta.as_ref().and_then(|m| str_at(m, "na")).unwrap_or("Audio");
            let mut sound = Sound::new(id, name, kind, bytes);
            // the facts as kept, until the samples say otherwise
            if sound.pcm.is_none()
                && let Some(m) = &meta
            {
                sound.channels = i64_at(m, "cC").map_or(2, |c| c.clamp(1, 2) as u16);
                sound.rate = i64_at(m, "sR").map_or(44_100, |r| r.clamp(1, 1_000_000) as u32);
                sound.duration = f64_at(m, "du").filter(|d| d.is_finite()).map_or(0.0, |d| d.max(0.0));
            }
            // its facts' file stays among the files kept (written back as it was unless renamed)
            if let Some(m) = &meta {
                let snap = Snap::Sound { name: sound.name.clone() };
                self.record((Kind::Object, id), m, 0, &[], Inherit::NONE, snap);
            }
            files.insert(data_path);
            self.sound_ids.insert(uuid.to_owned(), id);
            self.project.sounds.push(sound);
        }
        files
    }

    /// Reads the videos listed (`res_video_clips`' rows): each one's facts (`Videos/<id>`) and movie
    /// (`Videos/<id>.mov`); the paths of the movies read.
    fn videos(&mut self, src: &dyn Source, listed: &[Vec<Cell>]) -> HashSet<String> {
        let mut files = HashSet::new();
        for row in listed {
            let Some(uuid) = text_of(row, 0).filter(|u| is_plain(u)) else { continue };
            if self.video_ids.contains_key(uuid) {
                continue;
            }
            let Some(meta) = src.file(&format!("Videos/{uuid}")).and_then(|b| parse(&b)) else {
                self.skip("video without its facts");
                continue;
            };
            if i64_at(&meta, "v").is_some_and(|v| v > VIDEO_VERSION) {
                self.skip("video from a newer version");
                continue;
            }
            let data_path = format!("Videos/{uuid}.mov");
            let Some(bytes) = src.file(&data_path) else {
                self.skip("missing video file");
                continue;
            };
            let id = self.project.new_id();
            if !self.name(Kind::Object, id, Some(uuid)) {
                continue;
            }
            let re = get(&meta, "re");
            let side = |key| re.and_then(|r| i64_at(r, key)).map_or(1, |v| v.clamp(1, i64::from(u32::MAX)) as u32);
            // (a length or rate the record leaves out or keeps as 0 is the movie's own: see
            // `Video::new`)
            let fps = f64_at(&meta, "fr").map_or(0.0, |f| f as f32);
            let duration = f64_at(&meta, "du").unwrap_or(0.0);
            let name = str_at(&meta, "na").unwrap_or(crate::video::UNNAMED);
            let video = crate::video::Video::new(id, name, Arc::new(bytes), (side("w"), side("h")), fps, duration);
            // (the frames its clip's own sound row was made for with the length kept)
            let kept_frames = crate::video::Video { duration: duration.max(0.0), ..video.clone() }.frames().max(1);
            if video.frames() > kept_frames {
                self.lengthened.push((id, kept_frames));
            }
            // its facts' file stays among the files kept (written back as it was unless renamed, or
            // its length found in the movie)
            let snap = Snap::Video { name: video.name.clone(), duration };
            self.record((Kind::Object, id), &meta, 0, &[], Inherit::NONE, snap);
            files.insert(data_path);
            self.video_ids.insert(uuid.to_owned(), id);
            self.project.videos.push(video);
        }
        files
    }

    /// The sound a clip plays of video `video`'s movie: one for every row playing it.
    fn video_sound(&mut self, video: Id) -> Id {
        if let Some(&s) = self.video_sounds.get(&video) {
            return s;
        }
        let id = self.project.new_id();
        let mut sound = Sound::new(id, "", SoundType::M4a, Vec::new());
        if let Some(v) = self.project.videos.iter_mut().find(|v| v.id == video) {
            v.sound = true;
            sound.name.clone_from(&v.name);
            sound.bytes = v.bytes.clone();
            sound.duration = v.duration;
        }
        sound.video = Some(video);
        self.project.sounds.push(sound);
        self.video_sounds.insert(video, id);
        id
    }

    /// The sound an audio clip layer's record plays: a sound file read (`aC`), or a video's own
    /// sound (`vC`).
    fn layer_sound(&mut self, layer: &Value) -> Option<Id> {
        if let Some(&s) = get(layer, "aC").and_then(handle_id).and_then(|a| self.sound_ids.get(a)) {
            return Some(s);
        }
        let video = get(layer, "vC").and_then(handle_id).and_then(|v| self.video_ids.get(v)).copied()?;
        Some(self.video_sound(video))
    }

    /// A video row from its record `layer` (showing a video read): its one drawing over the video's
    /// frames, given its pictures as frames are drawn.
    fn video_row(&mut self, cx: &mut Cx, uuid: &str, layer: &Value, video: Id, path: &[String]) -> AnimationLayer {
        let mut row = self.project.new_video_row(video, self.canvas);
        let id = self.project.new_id();
        row.id = id;
        let named = self.name(Kind::Object, id, Some(uuid));
        let owner = Owner::Row(id);
        if named {
            cx.owners.insert(uuid.to_owned(), owner);
        }
        row.effects = self.effects(cx, layer, owner, id);
        row.name = str_at(layer, "Na").unwrap_or(crate::video::ROW_NAME).to_owned();
        row.visible = bool_at(layer, "Vi").unwrap_or(true);
        row.locked = bool_at(layer, "Lo").unwrap_or(false);
        row.masking = Masking::of(get(layer, "MD"), get(layer, GUIDE));
        row.depth = path.len();
        if named {
            let snap = Snap::VideoRow {
                name: row.name.clone(),
                visible: row.visible,
                locked: row.locked,
                masking: row.masking,
                effects: row.effects.iter().map(|e| e.id).collect(),
            };
            self.record((Kind::Object, id), layer, 12, path, Inherit::NONE, snap);
        }
        row
    }

    fn edit_state(&self, e: &Value, scenes: &[String]) -> EditState {
        let mut st = EditState::default();
        if i64_at(e, "v").is_some_and(|v| v > EDIT_VERSION) {
            return st;
        }
        let by_uuid: HashMap<&str, Id> = self
            .uuids
            .iter()
            .filter(|((kind, _), _)| *kind == Kind::Object)
            .map(|((_, id), u)| (u.as_str(), *id))
            .collect();
        st.frame = i64_at(e, "cF").unwrap_or(1).clamp(1, MOST_FRAMES) as u32;
        let open = str_at(e, "sC");
        st.scene = open.and_then(|s| scenes.iter().position(|x| x == s)).unwrap_or(0);
        // an animation clip of the Library open in the editor (not a scene): it opens again, and
        // the selections below are its own
        let symbol = open
            .filter(|s| !scenes.iter().any(|x| x == s))
            .and_then(|u| by_uuid.get(u))
            .and_then(|id| self.project.symbols.iter().find(|s| s.clip.id == *id))
            .map(|s| &*s.clip);
        st.clip = symbol.map(|c| c.id);
        if let Some(clip) = symbol.or_else(|| self.project.scenes.get(st.scene)) {
            let row = str_at(e, "sAL")
                .and_then(|u| by_uuid.get(u))
                .and_then(|id| clip.layers.iter().position(|r| r.id == *id));
            st.layer = row.unwrap_or(0);
            let layer = str_at(e, "sCL").and_then(|u| by_uuid.get(u));
            if let (Some(row), Some(layer)) = (clip.layers.get(st.layer), layer) {
                let drawing = row.drawings.iter().find(|d| d.covers(st.frame));
                st.drawing_layer = drawing.and_then(|d| d.layers.iter().position(|l| l.id == *layer)).unwrap_or(0);
            }
            // what was selected beside them: rows of the open scene, layers of its drawings
            let found = |key: &str| -> Vec<Id> {
                array_at(e, key).iter().filter_map(|u| by_uuid.get(u.as_str()?).copied()).collect()
            };
            let selected_row = clip.layers.get(st.layer).map(|r| r.id);
            st.secondary_rows = found("ssAL")
                .into_iter()
                .filter(|id| Some(*id) != selected_row && clip.layers.iter().any(|r| r.id == *id))
                .collect();
            let in_scene =
                |id: Id| clip.layers.iter().flat_map(|r| &r.drawings).any(|d| d.layers.iter().any(|l| l.id == id));
            st.secondary_layers = found("ssCL").into_iter().filter(|id| in_scene(*id)).collect();
            let a_drawing = |id: Id| clip.layers.iter().flat_map(|r| &r.drawings).any(|d| d.id == id);
            st.secondary_drawings = found("ssAD").into_iter().filter(|id| a_drawing(*id)).collect();
        }
        if let Some(o) = get(e, "oS") {
            st.onion = onion(o);
        }
        st.magnetic = bool_at(e, "mT").unwrap_or(true);
        st.effects_enabled = bool_at(e, "eE").unwrap_or(true);
        // newer files keep these per scene (pairs of the scene's UUID and its state), older ones once
        // for every scene; a scene a newer file has none for (one not opened yet) as a new one
        let pairs = array_at(e, "pCS");
        let own_of = |id: &str| {
            pairs.as_chunks::<2>().0.iter().find(|[scene, _]| scene.as_str() == Some(id)).map(|[_, per]| per)
        };
        let view_of = |per: &Value| SceneView {
            onion_enabled: bool_at(per, "oSE").unwrap_or(false),
            looping: get(per, "lo").map_or_else(Loop::default, looping),
            keyframe_mode: i64_at(per, "tM") == Some(1),
            frame_width: f64_at(per, "sFW").filter(|w| w.is_finite() && *w > 0.0).map_or(FRAME_WIDTH, |w| w as f32),
            timeline_height: f64_at(per, "cTH").map(|h| h as f32).filter(|h| h.is_finite()),
            keyframing: i64_at(per, "dWf") == Some(1),
            drawing_length: i64_at(per, "dDD").map_or(1, |d| d.clamp(1, i64::from(super::MOST_DRAWING_LENGTH)) as u32),
            first_frame_start: i64_at(per, "nDS") == Some(0),
        };
        st.scene_views = scenes
            .iter()
            .map(|id| match own_of(id) {
                Some(per) => view_of(per),
                None if pairs.is_empty() => view_of(e),
                None => SceneView::default(),
            })
            .collect();
        // symbol clips keep their own the same way (those opened have one)
        st.symbol_views = pairs
            .as_chunks::<2>()
            .0
            .iter()
            .filter_map(|[clip, per]| {
                let id = *by_uuid.get(clip.as_str()?)?;
                (per.is_object() && self.project.symbols.iter().any(|s| s.clip.id == id)).then(|| (id, view_of(per)))
            })
            .collect();
        // keyframe mode's hidden rows and open groups: pairs of a row's UUID and its tracks (`l`, `c`),
        // those naming what isn't here left out
        // a paper's row and its own rows go by the paper's id, its clip's here
        let with_papers: HashMap<&str, Id> = self
            .uuids
            .iter()
            .filter(|((kind, _), _)| matches!(*kind, Kind::Object | Kind::Background))
            .map(|((_, id), u)| (u.as_str(), *id))
            .collect();
        let tracks = |key: &str| -> Vec<(Id, Vec<super::KeptTrack>)> {
            array_at(e, key)
                .as_chunks::<2>()
                .0
                .iter()
                .filter_map(|[row, list]| {
                    let row = *with_papers.get(row.as_str()?)?;
                    let kept: Vec<super::KeptTrack> = list
                        .as_array()?
                        .iter()
                        .filter_map(|t| {
                            let owner = *with_papers.get(str_at(t, "l")?)?;
                            Some(super::KeptTrack { owner, channel: str_at(t, "c")?.to_owned() })
                        })
                        .collect();
                    (!kept.is_empty()).then_some((row, kept))
                })
                .collect()
        };
        st.hidden_tracks = tracks("hC");
        st.open_tracks = tracks("eC");
        // the selected effect, keyframe mode's selected rows (tracks `l`, `c`) and their selected
        // keys (pairs of a track and its keys' places), those naming what isn't here left out
        let track = |t: &Value| -> Option<super::KeptTrack> {
            let owner = *with_papers.get(str_at(t, "l")?)?;
            Some(super::KeptTrack { owner, channel: str_at(t, "c")?.to_owned() })
        };
        st.selected_effect = str_at(e, "sE").and_then(|u| by_uuid.get(u)).copied();
        let mut rows: Vec<super::KeptTrack> = array_at(e, "sCG").iter().filter_map(track).collect();
        rows.sort();
        rows.dedup();
        st.key_rows = rows;
        st.key_picks = array_at(e, "sKI")
            .as_chunks::<2>()
            .0
            .iter()
            .filter_map(|[t, list]| {
                let places: std::collections::BTreeSet<usize> = list
                    .as_array()?
                    .iter()
                    .take(MOST_POINTS)
                    .filter_map(|i| usize::try_from(i.as_i64()?).ok())
                    .collect();
                Some((track(t)?, places.into_iter().collect::<Vec<_>>())).filter(|(_, p)| !p.is_empty())
            })
            .collect();
        // the selected layer's selected path points: each `{"s": run, "p": point}`
        let index = |v: &Value, k: &str| i64_at(v, k).and_then(|n| usize::try_from(n).ok());
        let mut points: Vec<(usize, usize)> = array_at(e, "sPC")
            .iter()
            .take(MOST_POINTS)
            .filter_map(|v| Some((index(v, "s")?, index(v, "p")?)))
            .collect();
        points.sort_unstable();
        points.dedup();
        st.selected_points = points;
        let open_view = st.scene_views.get(st.scene).copied().unwrap_or_else(|| view_of(e));
        st.onion_enabled = open_view.onion_enabled;
        st.looping = open_view.looping;
        st.keyframe_mode = open_view.keyframe_mode;
        if let Some(x) = get(e, "exS") {
            let side =
                |k: &str| get(x, "re").and_then(|r| i64_at(r, k)).filter(|v| *v > 0).map(|v| v.min(1 << 16) as u32);
            // the clip the size was set in: a scene or a symbol clip here
            let clip =
                str_at(x, "cI").and_then(|u| by_uuid.get(u)).copied().filter(|c| self.project.any_clip(*c).is_some());
            let own = super::ProjectExport::default_size(&self.project, clip);
            st.export = super::ProjectExport {
                size: side("w").zip(side("h")).filter(|s| *s != own),
                clip,
                audio: bool_at(x, "iA").unwrap_or(true),
                transparency: bool_at(x, "iT").unwrap_or(false),
                codec: i64_at(x, "vC").unwrap_or(0).clamp(0, 2) as u8,
            };
        }
        st
    }
}

/// A layer record's blend mode: `default` when it keeps none (or one we don't know).
fn blend_of(layer: &Value, default: Blend) -> Blend {
    i64_at(layer, "bM").and_then(Blend::from_raw).unwrap_or(default)
}

/// A colour from `{"r","g","b"}` (0..1 each), opaque.
/// A layer's keyframes: its `K`, and in a record older than version `current`, an opacity kept
/// inline with more than one key (one key is only the plain value).
/// A drawing layer's transform and keys: an older record's keyed transform gives its parts with
/// more than one key as channels (unless its keys hold them already).
fn placed(layer: &Value, current: i64) -> (Transform, Keyframes) {
    let (transform, channels) = Transform::read(get(layer, "tf"));
    let mut keys = layer_keyframes(layer, current);
    for c in channels {
        if keys.channels.iter().all(|k| k.id != c.id) {
            keys.channels.push(c);
        }
    }
    (transform, keys)
}

/// An older symbol record's Time channel `t` of one key, where that key says more than a plain
/// value does: it holds (its clip stays on that frame all through the drawing), or it isn't on
/// the drawing's first frame (its clip stays on that frame until then).
fn lone_time_key(t: Option<&Value>) -> Option<Channel> {
    let [k] = get(t?, "k")?.as_array()?.as_slice() else { return None };
    let (frame, value) = (get(k, "f").and_then(int)?, f64_at(k, "vl")?);
    let easing = get(k, "e").map(Easing::from_json).unwrap_or_default();
    if frame == 0 && easing.kind != EaseKind::Hold {
        return None;
    }
    let mut c = Channel::new(TIME, crate::keyframes::FLOAT);
    c.set(frame, crate::keyframes::KeyValue::Float(value as f32), &easing);
    Some(c)
}

/// A group's own values, as read.
struct GroupRead {
    id: Id,
    name: String,
    visible: bool,
    locked: bool,
    opacity: f32,
    fill_reference: bool,
    keyframes: Keyframes,
    transform: Transform,
    effects: Vec<Effect>,
    masking: Masking,
    blend: Blend,
    collapsed: bool,
    start: Option<u32>,
    end: Option<u32>,
    looping: Option<LoopMode>,
}

/// A frame number (from 1) kept under `key`, if any.
fn frame_at(layer: &Value, key: &str) -> Option<u32> {
    i64_at(layer, key).map(|f| f.clamp(1, MOST_FRAMES) as u32)
}

/// How a group of rows repeats what is in it (`lm`: 0 round and round, 1 back and forth; none
/// without the key or with another value).
fn loop_mode_at(layer: &Value) -> Option<LoopMode> {
    match i64_at(layer, "lm") {
        Some(0) => Some(LoopMode::Normal),
        Some(1) => Some(LoopMode::Boomerang),
        _ => None,
    }
}

fn layer_keyframes(layer: &Value, current: i64) -> Keyframes {
    let mut k = Keyframes::read(get(layer, "K"));
    if i64_at(layer, "v").unwrap_or(current) < current
        && k.channel(OPACITY).is_none()
        && let Some(c) = Keyframes::from_inline(OPACITY, get(layer, "op"))
    {
        k.channels.retain(|c| c.id != OPACITY);
        k.channels.push(c);
    }
    k
}

/// A stroke of the older vector layers: runs of points (start, two handles, end, two handles,
/// end...) filled with one colour; a run of fewer than four points has no curve and is left out.
fn legacy_stroke(v: &Value) -> Option<VectorShape> {
    let point = |p: &Value| -> Option<Vec2> {
        let a = p.as_array()?;
        let v = Vec2::new(number(a.first()?)? as f32, number(a.get(1)?)? as f32);
        v.is_finite().then_some(v)
    };
    let mut subpaths = Vec::new();
    for run in array_at(v, "sp").iter().filter_map(Value::as_array) {
        let pts: Vec<Vec2> = run.iter().take(crate::vector::MOST_POINTS).filter_map(point).collect();
        let curves = pts.len().saturating_sub(1) / 3;
        if curves == 0 {
            continue;
        }
        let at = |i: usize| pts.get(i).copied().unwrap_or_default();
        let mut points = Vec::with_capacity(curves);
        for k in 0..curves {
            let start = at(3 * k);
            // the handle into this point is the previous curve's second (the last curve's, first)
            let inward = if k == 0 { at(3 * curves - 1) } else { at(3 * k - 1) };
            let outward = at(3 * k + 1);
            points.push(PathPoint {
                at: start,
                inward: (inward != start).then_some(inward),
                outward: (outward != start).then_some(outward),
            });
        }
        subpaths.push(Subpath { points, closed: true });
    }
    let colour = get(v, "co").map_or(Rgba::BLACK, |c| {
        let part = |k: &str, d: f64| f64_at(c, k).unwrap_or(d) as f32;
        Rgba::new(part("r", 0.0), part("g", 0.0), part("b", 0.0), part("a", 1.0)).clamped()
    });
    Some(VectorShape { subpaths, fill: Paint::Colour(colour), ..VectorShape::default() })
}

fn rgb(v: &Value) -> Rgba {
    let c = |k: &str| f64_at(v, k).unwrap_or(1.0) as f32;
    Rgba::new(c("r"), c("g"), c("b"), 1.0).clamped()
}

fn onion(v: &Value) -> OnionSkin {
    let mut o = OnionSkin::default();
    let count = |k: &str, d: u32| i64_at(v, k).map_or(d, |n| n.clamp(0, i64::from(MAX_COUNT)) as u32);
    o.before = count("b", o.before);
    o.after = count("a", o.after);
    if let Some(c) = get(v, "bC") {
        o.before_colour = rgb(c);
    }
    if let Some(c) = get(v, "aC") {
        o.after_colour = rgb(c);
    }
    o.mode = if i64_at(v, "m") == Some(1) { OnionMode::Frames } else { OnionMode::Drawings };
    o.order = if i64_at(v, "o") == Some(1) { OnionOrder::InFront } else { OnionOrder::Behind };
    o.tinted = i64_at(v, "t") != Some(1);
    o.looped = bool_at(v, "l").unwrap_or(false);
    let ramp = |k: &str, out: &mut [f32; 5]| {
        for (o, x) in out.iter_mut().zip(array_at(v, k)) {
            if let Some(x) = number(x) {
                *o = x.clamp(0.0, 1.0) as f32;
            }
        }
    };
    ramp("bO", &mut o.before_opacity);
    ramp("aO", &mut o.after_opacity);
    // out of pegs: on, and each distance's transform as its six numbers (null: on its pegs)
    o.pegs = bool_at(v, "pE").unwrap_or(false);
    let pegs = |k: &str, out: &mut [Option<crate::geom::Affine>; 5]| {
        for (o, x) in out.iter_mut().zip(array_at(v, k)) {
            let n: Vec<f32> = match x {
                Value::Array(n) => n.iter().filter_map(number).map(|n| n as f32).collect(),
                _ => Vec::new(),
            };
            *o = match n.as_slice() {
                &[a, b, c, d, e, f] if [a, b, c, d, e, f].iter().all(|x| x.is_finite()) => {
                    Some(crate::geom::Affine { a, b, c, d, e, f })
                }
                _ => None,
            };
        }
    };
    pegs("bP", &mut o.before_pegs);
    pegs("aP", &mut o.after_pegs);
    o
}

fn looping(v: &Value) -> Loop {
    let frame = |k: &str| get(v, k).and_then(int).map(|f| f.clamp(1, MOST_FRAMES) as u32);
    Loop {
        enabled: bool_at(v, "en").unwrap_or(false),
        // the file always has a start: the first frame is the same as none
        start: frame("s").filter(|s| *s > 1),
        end: frame("e"),
        mode: if i64_at(v, "md") == Some(1) { LoopMode::Boomerang } else { LoopMode::Normal },
    }
}

/// Keeps the project folder's files we don't read or write anew, as they are: clips we don't
/// read (those of the older form to write in the database form), our scenes' thumbnails (for
/// scenes saved unchanged), and everything else. The pictures rows name are kept already.
fn other_files(src: &dyn Source, scenes: &[String], sounds: &HashSet<String>, pk: &mut ProjectKept) {
    let ours: HashSet<&str> = scenes.iter().map(String::as_str).collect();
    for entry in src.list() {
        // the sound files read are the project's sounds now
        if sounds.contains(&entry) {
            continue;
        }
        if let Some(dir) = entry.strip_suffix('/') {
            if is_safe_path(dir) {
                pk.folders.insert(dir.to_owned());
            }
            continue;
        }
        if !is_safe_path(&entry) {
            continue;
        }
        // a database's journal beside it would be wrong for the one written anew
        let (base, beside) = ["-journal", "-wal", "-shm"]
            .iter()
            .find_map(|s| entry.strip_suffix(s).map(|b| (b, true)))
            .unwrap_or((entry.as_str(), false));
        if base == "data" {
            continue;
        }
        if let Some(clip) = base.strip_prefix("Animations/").and_then(|n| n.strip_suffix(".tsanim")) {
            if ours.contains(clip) {
                continue;
            }
            if !beside {
                let Some(bytes) = src.file(&entry) else { continue };
                match legacy_clip(&bytes).filter(|_| is_plain(clip)) {
                    Some(json) => pk.legacy_clips.push((clip.to_owned(), json)),
                    None => {
                        pk.files.insert(entry, std::sync::Arc::new(bytes));
                    }
                }
                continue;
            }
        }
        if !beside
            && let Some(scene) = base.strip_prefix("Thumbnails/").and_then(|n| n.strip_suffix(".png"))
            && ours.contains(scene)
        {
            if let Some(bytes) = src.file(&entry) {
                pk.thumbnails.insert(scene.to_owned(), std::sync::Arc::new(bytes));
            }
            continue;
        }
        if !beside && base.strip_prefix("Textures/").is_some_and(|t| pk.textures.contains_key(t)) {
            continue;
        }
        if let Some(bytes) = src.file(&entry) {
            pk.files.insert(entry, std::sync::Arc::new(bytes));
        }
    }
}

/// What the projects screen shows of the project in `src`, read from `data` and the picture of
/// the scene standing for it (never its scenes' pictures).
pub(super) fn summary(src: &dyn Source) -> Result<super::Summary, Error> {
    let data = src.file("data").ok_or_else(|| Error::NotAProject("no project data".into()))?;
    let head = if sqlite::is_database(&data) { head_from_database(&data)? } else { head_from_json(&data)? };
    let scene = head.thumbnail.filter(|t| head.scenes.contains(t)).or_else(|| head.scenes.first().cloned());
    let thumbnail = scene
        .filter(|s| is_plain(s))
        .and_then(|s| src.file(&format!("Thumbnails/{s}.png")))
        .and_then(|png| super::png::decode(&png));
    Ok(super::Summary {
        id: head.id,
        name: head.name,
        width: head.size.0,
        height: head.size.1,
        fps: head.fps,
        created: head.created.as_deref().and_then(super::json::parse_date),
        opened: head.opened.as_deref().and_then(super::json::parse_date),
        thumbnail,
    })
}

/// Reads the project in `src`.
pub(super) fn project(src: &dyn Source) -> Result<Opened, Error> {
    let data = src.file("data").ok_or_else(|| Error::NotAProject("no project data".into()))?;
    let head = if sqlite::is_database(&data) { head_from_database(&data)? } else { head_from_json(&data)? };
    let mut shared = HashMap::new();
    let mut textures = BTreeMap::new();
    for (at, row) in head.shared.iter().enumerate() {
        let Some(texture) = text_of(row, 2) else { continue };
        // every picture a row names, read once
        if is_plain(texture)
            && !textures.contains_key(texture)
            && let Some(bytes) = src.file(&format!("Textures/{texture}"))
        {
            // (moved, not copied: one picture can be hundreds of MB)
            textures.insert(texture.to_owned(), std::sync::Arc::new(bytes));
        }
        if int_of(row, 1).is_some_and(|k| k != 1) {
            continue;
        }
        let Some(owner) = text_of(row, 0) else { continue };
        let area = (int_of(row, 5), int_of(row, 6), int_of(row, 7), int_of(row, 8));
        let size = (int_of(row, 3), int_of(row, 4));
        shared.entry(owner.to_owned()).or_insert((shared_of(texture, area, size), at));
    }
    let mut r = Reader {
        project: Project::blank(&head.name, head.size.0, head.size.1),
        shared,
        shared_rows: head.shared.clone(),
        claimed: HashSet::new(),
        textures,
        uuids: HashMap::new(),
        used: HashSet::new(),
        skipped: BTreeMap::new(),
        layers_read: 0,
        kept: Kept::default(),
        owner_of: HashMap::new(),
        canvas: (head.size.0.clamp(MIN_SIDE, MAX_SIDE), head.size.1.clamp(MIN_SIDE, MAX_SIDE)),
        clip_ids: HashMap::new(),
        symbol_uuids: HashSet::new(),
        unlisted: HashSet::new(),
        unlisted_named: Vec::new(),
        sound_ids: HashMap::new(),
        video_ids: HashMap::new(),
        video_sounds: HashMap::new(),
        lengthened: Vec::new(),
    };
    // the sounds and videos, before the rows placing them
    let mut sound_files = r.sounds(src, &head.kept.audio_clips);
    sound_files.extend(r.videos(src, &head.kept.video_clips));
    // every clip's id first: symbol layers name clips read after them
    for uuid in head.scenes.iter().chain(&head.clips) {
        if is_clip_name(uuid) && !r.clip_ids.contains_key(uuid) {
            let id = r.project.new_id();
            if r.name(Kind::Object, id, Some(uuid)) {
                r.clip_ids.insert(uuid.clone(), id);
            }
        }
    }
    let symbol_list: Vec<String> =
        head.clips.iter().filter(|c| !head.scenes.contains(c) && r.clip_ids.contains_key(*c)).cloned().collect();
    r.symbol_uuids = symbol_list.iter().cloned().collect();
    // clips the file holds but doesn't list: read when a symbol layer names one (a file another
    // tool wrote shows its symbols, where they were left out before and it showed nearly nothing)
    r.unlisted = src
        .list()
        .iter()
        .filter_map(|n| n.strip_prefix("Animations/")?.strip_suffix(".tsanim"))
        .filter(|u| is_clip_name(u) && !r.clip_ids.contains_key(*u))
        .map(str::to_owned)
        .collect();
    let mut scenes: Vec<String> = Vec::new();
    let mut newer = false;
    for (i, uuid) in head.scenes.iter().enumerate() {
        if !is_plain(uuid) {
            r.skip("scene with an unusable name");
            continue;
        }
        if scenes.contains(uuid) {
            continue;
        }
        let Some(bytes) = src.file(&format!("Animations/{uuid}.tsanim")) else {
            r.skip("missing scene");
            continue;
        };
        match raw_clip(&bytes) {
            Ok(raw) => {
                let clip = r.clip(uuid, &raw, head.fps, i + 1);
                r.project.scenes.push(clip);
                scenes.push(uuid.clone());
            }
            Err(ClipError::Newer) => {
                newer = true;
                r.skip("scene from a newer version");
            }
            Err(ClipError::Damaged) => r.skip("damaged scene"),
        }
    }
    // a file listing no scene (a part of a project the Library exported) has none; one whose scenes
    // couldn't be read is damaged
    if r.project.scenes.is_empty() && !head.scenes.is_empty() {
        return Err(if newer {
            Error::Unsupported("its scenes are from a newer version".into())
        } else {
            Error::Damaged("no scene could be read".into())
        });
    }
    // the symbols' own clips, each on its own canvas: the listed ones, then those named by symbol
    // layers read meanwhile that the project doesn't list (more may be named as each is read)
    let mut symbol_list = symbol_list;
    symbol_list.append(&mut r.unlisted_named);
    let mut symbols_read: Vec<String> = Vec::new();
    let mut next = 0;
    while let Some(uuid) = symbol_list.get(next).cloned() {
        let (i, uuid) = (next, &uuid);
        next += 1;
        if symbols_read.contains(uuid) {
            continue;
        }
        // more than the device can give: stopped, never the app taken down (see `memory`)
        if crate::memory::over_limit() {
            return Err(Error::Memory(format!("{} of its {} symbols read", i, symbol_list.len())));
        }
        let Some(bytes) = src.file(&format!("Animations/{uuid}.tsanim")) else {
            r.skip("missing symbol");
            continue;
        };
        match raw_clip(&bytes) {
            Ok(raw) => {
                let size = get(&raw.clip, "re").map_or(head.size, |re| (side(i64_at(re, "w")), side(i64_at(re, "h"))));
                r.canvas = size;
                let mut clip = r.clip(uuid, &raw, head.fps, i + 1);
                if str_at(&raw.clip, "na").is_none() {
                    clip.name = format!("Symbol {}", i + 1);
                }
                r.canvas = head.size;
                r.project.symbols.push(Symbol { clip: clip.into(), width: size.0, height: size.1 });
                symbols_read.push(uuid.clone());
            }
            Err(ClipError::Newer) => r.skip("symbol from a newer version"),
            Err(ClipError::Damaged) => r.skip("damaged symbol"),
        }
        symbol_list.append(&mut r.unlisted_named);
    }
    r.folders(&head);
    // picture rows no layer of ours holds: with the kept layer they belong to, else the project's
    for (at, row) in head.shared.iter().enumerate() {
        if r.claimed.contains(&at) {
            continue;
        }
        let owner = text_of(row, 0).and_then(|o| r.owner_of.get(o)).copied().unwrap_or(Owner::Project);
        r.kept.extras.push((owner, Extra::Shared(row.clone())));
    }
    let mut state = head.edit.as_ref().map(|e| r.edit_state(e, &scenes)).unwrap_or_default();
    state.minutes_open = head.minutes_open;
    let mut project = r.project;
    project.guides = head.guides.as_ref().and_then(|g| Guides::read(g, (project.width, project.height)));
    project.plugin_data = read_plugin_data(head.plugin_data.as_ref(), &r.uuids);
    project.file = FileIds::read(head.id, head.created, r.uuids);
    let mut pk = head.kept;
    // the guides' row is written back as it was while they stay as read
    for entry in &mut pk.meta_d {
        if let MetaD::Guides(_, read) = entry {
            *read = project.guides.clone().map(Box::new);
        }
    }
    pk.name = project.name.clone();
    pk.size = (project.width, project.height);
    pk.edit_view = head.edit.is_some().then(|| kept::edit_view(&project, &state, &scenes));
    pk.edit = head.edit;
    pk.scenes = head.scenes;
    pk.textures = r.textures;
    let clips_read: Vec<String> = scenes.iter().chain(&symbols_read).cloned().collect();
    other_files(src, &clips_read, &sound_files, &mut pk);
    pk.scenes_read = scenes;
    let mut kept = r.kept;
    kept.project = Some(pk);
    project.file = project.file.with_kept(kept);
    // a video kept with no length (or one far too short) made its clip's own sound row as short:
    // as long as the video is now
    for (video, was) in r.lengthened {
        project.lengthen_own_sound(video, was);
    }
    project.show_every_symbol();
    Ok(Opened { project, state, skipped: r.skipped.into_iter().collect() })
}

/// What marks an id in what a plugin keeps: `{ "$id": id }` in the project, `{ "$id": "UUID" }` in
/// its file, so it names the same object (row, drawing, layer, effect) once the project is reopened
/// and its objects have new ids; null once it names none.
pub const ID_MARK: &str = "$id";

/// Each id marked in `v` (an object holding [`ID_MARK`] alone) changed by `to`.
fn marked_ids(v: &mut Value, to: &dyn Fn(&Value) -> Value) {
    match v {
        Value::Object(m) => {
            if m.len() == 1
                && let Some(id) = m.get_mut(ID_MARK)
            {
                *id = to(id);
                return;
            }
            m.values_mut().for_each(|x| marked_ids(x, to));
        }
        Value::Array(a) => a.iter_mut().for_each(|x| marked_ids(x, to)),
        _ => {}
    }
}

/// What plugins keep in a project, from its `pD` record: each plugin's object of keys (anything
/// else in it passed by), the UUIDs marked in it as the ids `uuids` gives the objects read.
pub(crate) fn read_plugin_data(v: Option<&Value>, uuids: &HashMap<(Kind, Id), String>) -> crate::project::PluginData {
    let by_uuid: HashMap<&str, Id> =
        uuids.iter().filter(|((k, _), _)| *k == Kind::Object).map(|((_, id), u)| (u.as_str(), *id)).collect();
    let to = |u: &Value| u.as_str().and_then(|u| by_uuid.get(u)).map_or(Value::Null, |id| Value::from(*id));
    v.and_then(Value::as_object)
        .map(|all| {
            all.iter()
                .filter_map(|(id, kept)| Some((id.clone(), kept.as_object()?.clone())))
                .filter(|(_, kept)| !kept.is_empty())
                .map(|(id, mut kept)| {
                    kept.values_mut().for_each(|x| marked_ids(x, &to));
                    (id, kept)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The `pD` record of what plugins keep in project `p`, none while they keep nothing: the ids
/// marked in it written as the UUIDs their objects have in the file.
pub(crate) fn plugin_data_json(p: &crate::project::Project) -> Option<Value> {
    let to = |id: &Value| id.as_u64().map_or(Value::Null, |id| Value::from(p.file.uuid(Kind::Object, id)));
    let kept: serde_json::Map<String, Value> = p
        .plugin_data
        .iter()
        .filter(|(_, kept)| !kept.is_empty())
        .map(|(id, kept)| {
            let mut kept = Value::Object(kept.clone());
            marked_ids(&mut kept, &to);
            (id.clone(), kept)
        })
        .collect();
    (!kept.is_empty()).then_some(Value::Object(kept))
}
