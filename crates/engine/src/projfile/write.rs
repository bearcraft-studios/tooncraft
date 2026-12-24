//! Writing our model as a project file, in the database form: `data` and one database per scene,
//! each row's JSON with the current versions' keys, the pictures cropped to their painted part,
//! and a thumbnail of each scene's first frame.
//!
//! A project read from a file gets back everything else that file held (see `kept`): each record
//! of ours as it was read with only what changed since written over it, its pictures as they were
//! while unpainted, and every other record, row, table and file as it was, while the object of
//! ours it belongs to is still there.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use serde_json::{Map, Value, json};

use super::changes::Prepared;
use super::ids::{FileIds, Kind, is_plain, random_uuid};
use super::json::{date, first_number, i64_at, int, num, object, str_at};
use super::kept::{self, EditView, Extra, Kept, MetaD, Owner, ProjectKept, RawTable, Record, SceneTable, Snap};
use super::read::{
    AUDIO_VERSION, CAMERA_VERSION, SYMBOL_VERSION, TRANSFORM_LAYER_VERSION, VECTOR_VERSION, VIDEO_VERSION,
};
use super::sqlite::{Schema, Value as Cell};
use super::sqlitewrite::{self, NewTable};
use super::thumbnails::Thumbnails;
use super::{EditState, Error, png};
use crate::audio::{AudioUse, Sound, SoundType};
use crate::blending::{self, Blend};
use crate::colour::Rgba;
use crate::effects::Effect;
use crate::folders::FolderItem;
use crate::geom::{Affine, IRect, Vec2};
use crate::groups::{self, Nested};
use crate::keyframes::Keyframes;
use crate::mask::{GUIDE, Masking};
use crate::onion::{OnionMode, OnionOrder, OnionSkin};
use crate::playback::{Loop, LoopMode};
use crate::project::{AnimationLayer, Clip, Drawing, DrawingLayer, Id, Project};
use crate::symbol::SymbolUse;
use crate::text::{TEXT_VERSION, TextArt};
use crate::texture::{self, Texture};
use crate::transform::Transform;
use crate::vector::VectorArt;
use crate::vector::path_layer::{PATH_VERSION, PathArt};

/// A thumbnail's long side.
pub const THUMBNAIL: u32 = 600;
/// The frame a scene's thumbnail shows.
const THUMBNAIL_FRAME: u32 = 1;
/// The clip record's version in the database form.
const CLIP_RECORD_VERSION: i64 = 5;

/// Objects in a list, bottom first, each with the groups it is in.
type Placed = Vec<(String, Vec<String>)>;

/// A group record's version, and its new records' timing: a loop mode and start and end frames.
const GROUP_VERSION: i64 = 2;

/// A group's own values, from a drawing layer or a row.
struct GroupOf<'g> {
    id: Id,
    name: &'g str,
    visible: bool,
    locked: bool,
    opacity: f32,
    fill_reference: bool,
    keyframes: &'g Keyframes,
    transform: &'g Transform,
    effects: &'g [Effect],
    masking: Masking,
    blend: Blend,
    collapsed: bool,
    start: Option<u32>,
    end: Option<u32>,
    looping: Option<LoopMode>,
}

impl<'g> GroupOf<'g> {
    fn layer(l: &'g DrawingLayer) -> GroupOf<'g> {
        GroupOf {
            id: l.id,
            name: &l.name,
            visible: l.visible,
            locked: l.locked,
            opacity: l.opacity,
            fill_reference: l.fill_reference,
            keyframes: &l.keyframes,
            transform: &l.transform,
            effects: &l.effects,
            masking: l.masking,
            blend: l.blend,
            collapsed: l.is_collapsed(),
            start: l.group.and_then(|g| g.start),
            end: l.group.and_then(|g| g.end),
            looping: l.group.and_then(|g| g.looping),
        }
    }

    fn row(r: &'g AnimationLayer) -> GroupOf<'g> {
        GroupOf {
            id: r.id,
            name: &r.name,
            visible: r.visible,
            locked: r.locked,
            opacity: r.opacity,
            fill_reference: r.fill_reference,
            keyframes: &r.keyframes,
            transform: &r.transform,
            effects: &r.effects,
            masking: r.masking,
            blend: r.blend,
            collapsed: r.is_collapsed(),
            start: r.group.and_then(|g| g.start),
            end: r.group.and_then(|g| g.end),
            looping: r.group.and_then(|g| g.looping),
        }
    }
}

/// How a group's loop is kept (`lm`).
/// Selected path points as the file keeps them: `[{"s": run, "p": point}…]`.
fn points(list: &[(usize, usize)]) -> Value {
    Value::Array(list.iter().map(|(s, p)| json!({"s": s, "p": p})).collect())
}

fn loop_mode_raw(mode: LoopMode) -> u8 {
    match mode {
        LoopMode::Normal => 0,
        LoopMode::Boomerang => 1,
    }
}

/// Whether a record's transform is in the short form (`tf` without the older keyed parts).
fn short_transform(record: &Value) -> bool {
    record.get("tf").is_none_or(|t| t.get("pX").is_none())
}

fn blob(v: &Value) -> Cell {
    Cell::Blob(serde_json::to_vec(v).unwrap_or_default())
}

fn text(s: &str) -> Cell {
    Cell::Text(s.to_owned())
}

fn layer_row(uuid: &str, kind: i64, json: &Value) -> Vec<Cell> {
    vec![text(uuid), Cell::Int(kind), blob(json)]
}

/// A keyframed property holding `value` throughout: one key on the first frame.
fn constant(value: Value) -> Value {
    json!({"v": 1, "k": [{"v": 1, "f": 0, "vl": value, "e": {"md": 2, "tp": 0}}]})
}

fn rgb(c: Rgba) -> Value {
    let c = c.clamped();
    object([("r", num(c.r)), ("g", num(c.g)), ("b", num(c.b))])
}

/// A new paper record's own keys: its colour, and whether it fills everything and shows inside
/// symbols (each written only when on), and its colour's keys when it has any.
fn paper_record(clip: &Clip) -> Value {
    let mut m = Map::new();
    m.insert("v".into(), json!(2));
    m.insert("co".into(), rgb(clip.background));
    if !clip.paper.keyframes.channels.is_empty() {
        m.insert("K".into(), clip.paper.keyframes.json());
    }
    if clip.background_infinite {
        m.insert("if".into(), json!(true));
    }
    if clip.background_in_symbols {
        m.insert("iS".into(), json!(true));
    }
    Value::Object(m)
}

fn resolution(w: u32, h: u32) -> Value {
    json!({"w": w, "h": h})
}

/// The project's export settings in `p` over the file's (`was`), its other keys kept; the size is
/// its clip's own unless one was set, the clip the one it was set in (else the file's, else the
/// open scene).
fn export_settings(was: Option<&Value>, e: &super::ProjectExport, p: &Project, scene: &Value) -> Value {
    let mut m = was.and_then(Value::as_object).cloned().unwrap_or_default();
    let (w, h) = e.size.unwrap_or_else(|| super::ProjectExport::default_size(p, e.clip));
    m.entry("v").or_insert(json!(1));
    m.insert("re".into(), resolution(w, h));
    match e.clip.filter(|c| p.any_clip(*c).is_some()) {
        Some(c) => {
            m.insert("cI".into(), json!(p.file.uuid(Kind::Object, c)));
        }
        None => {
            m.entry("cI").or_insert(scene.clone());
        }
    }
    m.insert("iA".into(), json!(e.audio));
    m.insert("iT".into(), json!(e.transparency));
    m.insert("vC".into(), json!(e.codec));
    Value::Object(m)
}

/// The keys every layer has (the fill reference's only where it is one, the masking record only
/// where a switch is on).
fn base(
    uuid: &str,
    drawing: Option<&str>,
    name: &str,
    (visible, locked, fill_reference): (bool, bool, bool),
    masking: Masking,
    now: &str,
) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("V".into(), json!(3));
    m.insert("Id".into(), json!(uuid));
    m.insert("DI".into(), drawing.map_or(Value::Null, |d| json!(d)));
    m.insert("Na".into(), json!(name));
    m.insert("Vi".into(), json!(visible));
    m.insert("Lo".into(), json!(locked));
    if fill_reference {
        m.insert("Fr".into(), json!(true));
    }
    if masking.any() {
        m.insert("MD".into(), masking.json());
    }
    if masking.guide {
        m.insert(GUIDE.into(), json!(true));
    }
    m.insert("LD".into(), json!(now));
    m
}

fn with(mut m: Map<String, Value>, more: Value) -> Value {
    if let Value::Object(more) = more {
        m.extend(more);
    }
    Value::Object(m)
}

/// A layer's masking switches written over its record's masking record, its other keys kept; none
/// kept once every switch is off (as files keep them). Its guide key the same: kept only for a guide.
fn set_masking(patch: &mut Patch, was: Masking, now: Masking) {
    if was.guide != now.guide {
        if now.guide {
            patch.set(GUIDE, json!(true));
        } else {
            patch.remove(GUIDE);
        }
    }
    if (Masking { guide: now.guide, ..was }) == now {
        return;
    }
    if !now.any() {
        patch.remove("MD");
        return;
    }
    let mut m = patch.m.get("MD").and_then(Value::as_object).cloned().unwrap_or_default();
    m.entry("v").or_insert(json!(1));
    m.insert("cl".into(), json!(now.clipped));
    m.insert("hM".into(), json!(now.hidden));
    m.insert("iv".into(), json!(now.inverted));
    patch.set("MD", Value::Object(m));
}

/// A layer's blend mode written over its record's where it changed: none kept when it is the
/// kind's `default` (as files keep them).
fn set_blend(patch: &mut Patch, was: Blend, now: Blend, default: Blend) {
    if was == now {
        return;
    }
    if now == default {
        patch.remove("bM");
    } else {
        patch.set("bM", json!(now.raw()));
    }
}

/// A new layer's transform: its own, or, for one never placed, one leaving it where it is about
/// the middle of its content (`centre`).
fn placed(t: Transform, centre: (f32, f32)) -> Transform {
    if t.pivot.is_none() && t.is_identity() { Transform::still_at(Vec2::new(centre.0, centre.1)) } else { t }
}

/// A layer's transform and keyframes written over its record's where they changed: the short
/// transform on a record of the current form; on an older one its keyed form (one key a part),
/// written again with the keys whenever either changed, so its own inline keys never disagree
/// with `K`.
fn set_transform(patch: &mut Patch, was: (&Transform, &Keyframes), now: (&Transform, &Keyframes), current: bool) {
    let moved = was.0 != now.0;
    if current {
        if moved {
            patch.set("tf", now.0.json());
        }
        set_keyframes(patch, was.1, now.1);
    } else if moved || was.1 != now.1 {
        patch.set("tf", now.0.legacy_json());
        if now.1.channels.is_empty() {
            patch.remove("K");
        } else {
            patch.set("K", now.1.json());
        }
    }
}

/// A layer's keyframes written over its record's where they changed (none: no `K`).
fn set_keyframes(patch: &mut Patch, was: &Keyframes, now: &Keyframes) {
    if was == now {
        return;
    }
    if now.channels.is_empty() {
        patch.remove("K");
    } else {
        patch.set("K", now.json());
    }
}

/// A symbol layer's loop as the file keeps it.
fn loop_json(u: &SymbolUse) -> Value {
    let mode = match u.mode {
        LoopMode::Normal => 0,
        LoopMode::Boomerang => 1,
    };
    json!({"v": 1, "s": u.loop_bounds.0, "e": u.loop_bounds.1, "en": u.looping, "md": mode})
}

/// Whether a symbol layer's loop is as new ones have it (the file leaves it out then).
fn default_loop(u: &SymbolUse) -> bool {
    u.looping && u.mode == LoopMode::Normal && u.loop_bounds == (None, None)
}

/// A symbol layer's own keys (the current form), each only where the file writes it: off its
/// default.
fn symbol_fields(m: &mut Map<String, Value>, l: &DrawingLayer, u: &SymbolUse, clip: &str) {
    m.insert("v".into(), json!(SYMBOL_VERSION));
    m.insert("cl".into(), json!({"v": 1, "id": clip}));
    m.insert("tf".into(), l.transform.json());
    if l.opacity != 1.0 {
        m.insert("op".into(), num(l.opacity));
    }
    if l.blend != Blend::PassThrough {
        m.insert("bM".into(), json!(l.blend.raw()));
    }
    if u.time != 1 {
        m.insert("t".into(), json!(u.time));
    }
    if !u.own_rate {
        m.insert("oFR".into(), json!(false));
    }
    if u.muted {
        m.insert("mu".into(), json!(true));
    }
    if !default_loop(u) {
        m.insert("lo".into(), loop_json(u));
    }
    if !l.keyframes.channels.is_empty() {
        m.insert("K".into(), l.keyframes.json());
    }
}

/// A path layer's own keys (the current form), each only where the file writes it, its opacity
/// `opacity`.
fn path_fields(m: &mut Map<String, Value>, l: &DrawingLayer, art: &PathArt, opacity: f32) {
    m.insert("v".into(), json!(PATH_VERSION));
    if opacity != 1.0 {
        m.insert("op".into(), num(opacity));
    }
    if l.blend != blending::NORMAL {
        m.insert("bM".into(), json!(l.blend.raw()));
    }
    m.insert("tf".into(), l.transform.json());
    for (key, v) in art.fields() {
        if let Some(v) = v {
            m.insert(key.into(), v);
        }
    }
    if !l.keyframes.channels.is_empty() {
        m.insert("K".into(), l.keyframes.json());
    }
}

/// A text layer's own keys (the current form), each only where the file writes it, its opacity
/// `opacity`.
fn text_fields(m: &mut Map<String, Value>, l: &DrawingLayer, art: &TextArt, opacity: f32) {
    m.insert("v".into(), json!(TEXT_VERSION));
    if opacity != 1.0 {
        m.insert("op".into(), num(opacity));
    }
    if l.blend != blending::NORMAL {
        m.insert("bM".into(), json!(l.blend.raw()));
    }
    m.insert("tf".into(), l.transform.json());
    for (key, v) in art.fields() {
        if let Some(v) = v {
            m.insert(key.into(), v);
        }
    }
    if !l.keyframes.channels.is_empty() {
        m.insert("K".into(), l.keyframes.json());
    }
}

/// Swaps the red and blue of each pixel (our RGBA and the file's BGRA, both premultiplied).
fn swap_red_blue(px: &mut [u8]) {
    for p in px.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
}

/// A record of ours as read, with what changed since written over it.
struct Patch {
    m: Map<String, Value>,
    changed: bool,
}

impl Patch {
    fn of(json: &Value) -> Patch {
        Patch { m: json.as_object().cloned().unwrap_or_default(), changed: false }
    }

    fn has(&self, key: &str) -> bool {
        self.m.contains_key(key)
    }

    /// `key` set to `v`: a change, unless it was that already.
    fn set(&mut self, key: &str, v: Value) {
        if self.m.get(key) != Some(&v) {
            self.m.insert(key.to_owned(), v);
            self.changed = true;
        }
    }

    /// `key` taken out: a change, if it was there.
    fn remove(&mut self, key: &str) {
        if self.m.remove(key).is_some() {
            self.changed = true;
        }
    }

    /// `key` set to `v` as the form written needs it, which is no change of the record's.
    fn settle(&mut self, key: &str, v: Value) {
        self.m.insert(key.to_owned(), v);
    }

    /// A keyframed property's value at its first key (the one read) set to `v`, its other keys
    /// as they are; a plain value set as one; where there is neither, `v` held throughout
    /// (`keyed`) or plain.
    fn keyed(&mut self, key: &str, v: Value, keyed: bool) {
        let mut property = self.m.get(key).cloned().unwrap_or(Value::Null);
        let first = property.get_mut("k").and_then(Value::as_array_mut).and_then(|keys| {
            let at = keys.iter().enumerate().min_by_key(|(_, k)| i64_at(k, "f").unwrap_or(0)).map(|(i, _)| i)?;
            keys.get_mut(at)?.as_object_mut()?.insert("vl".to_owned(), v.clone());
            Some(())
        });
        let new = match first {
            Some(()) => property,
            None if keyed && !property.is_number() => constant(v),
            None => v,
        };
        self.set(key, new);
    }

    /// The record: when it changed, dated now in those of `dates` it has.
    fn done(mut self, dates: &[&str], now: &str) -> (Value, bool) {
        if self.changed {
            for d in dates {
                if self.m.contains_key(*d) {
                    self.m.insert((*d).to_owned(), json!(now));
                }
            }
        }
        (Value::Object(self.m), self.changed)
    }
}

/// The objects a project has now (what reading made up and is left out not among them).
#[derive(Default)]
struct Alive {
    scenes: HashSet<Id>,
    rows: HashSet<Id>,
    drawings: HashSet<Id>,
    layers: HashSet<Id>,
    sounds: HashSet<Id>,
    videos: HashSet<Id>,
}

impl Alive {
    fn has(&self, owner: Owner) -> bool {
        match owner {
            Owner::Project => true,
            Owner::Scene(id) => self.scenes.contains(&id),
            Owner::Row(id) => self.rows.contains(&id),
            Owner::Drawing(id) => self.drawings.contains(&id),
        }
    }

    fn object(&self, id: Id) -> bool {
        self.scenes.contains(&id)
            || self.rows.contains(&id)
            || self.drawings.contains(&id)
            || self.layers.contains(&id)
            || self.sounds.contains(&id)
            || self.videos.contains(&id)
    }
}

/// What writing a row gives: its UUID and record, its drawings' layers and drawings.
struct RowOut {
    uuid: String,
    json: Value,
    layers: Vec<Vec<Cell>>,
    drawings: Vec<Vec<Cell>>,
    changed: bool,
}

/// What writing a drawing gives: its UUID and record, and its layers.
struct DrawingOut {
    uuid: String,
    json: Value,
    layers: Vec<Vec<Cell>>,
    changed: bool,
}

/// How a table we don't read is written back: with its own statement when a plain key (or a
/// row-id column) is all it needs; else with its columns alone (the rows the same).
struct RawShape<'t> {
    name: &'t str,
    sql: String,
    key: Vec<usize>,
    rowid: Option<usize>,
    rows: Vec<Vec<Cell>>,
}

fn raw_shape(t: &RawTable) -> Option<RawShape<'_>> {
    let s = Schema::of(&t.sql);
    let width = s.names.len();
    if width == 0 {
        return None;
    }
    let rows = t.rows.iter().map(|r| r.iter().take(width).cloned().collect()).collect();
    if !s.special && !s.without_rowid {
        let key = if s.rowid.is_some() { Vec::new() } else { s.key };
        return Some(RawShape { name: &t.name, sql: t.sql.clone(), key, rowid: s.rowid, rows });
    }
    let quote = |n: &str| format!("\"{}\"", n.replace('"', "\"\""));
    let columns: Vec<String> =
        s.names.iter().zip(&s.types).map(|(n, ty)| format!("{} {ty}", quote(n)).trim_end().to_owned()).collect();
    let sql = format!("CREATE TABLE {} ({})", quote(&t.name), columns.join(", "));
    Some(RawShape { name: &t.name, sql, key: Vec::new(), rowid: None, rows })
}

impl RawShape<'_> {
    fn table(&self) -> NewTable<'_> {
        NewTable {
            sql: Some(&self.sql),
            rowid: self.rowid,
            ..NewTable::new(self.name, &[], &self.key, self.rows.clone())
        }
    }
}

/// The deletion lists of a project with nothing to delete.
fn no_others() -> Value {
    json!({"v": 1, "dRI": [], "txD": [], "tSD": [], "anD": [], "viD": [], "auD": []})
}

/// A scene's transform hierarchy as files keep it: the roots, then each parent and its children
/// (a parent and its list, one after another), by UUID; rows no longer in the scene left out.
fn hierarchy_json(clip: &Clip, ids: &FileIds) -> Value {
    let mut h = clip.hierarchy.clone();
    h.sanitize(|id| clip.layers.iter().any(|r| r.id == id));
    let uuid = |id: &Id| json!(ids.uuid(Kind::Object, *id));
    let roots: Vec<Value> = h.roots.iter().map(uuid).collect();
    let children: Vec<Value> = h
        .children
        .iter()
        .filter(|(_, c)| !c.is_empty())
        .flat_map(|(p, c)| [uuid(p), Value::Array(c.iter().map(uuid).collect())])
        .collect();
    json!({"v": 1, "r": roots, "c": children})
}

/// The transform hierarchy without what is gone.
fn prune_hierarchy(th: &Value, gone: &HashSet<String>) -> Value {
    let mut th = th.clone();
    if let Some(m) = th.as_object_mut() {
        if let Some(Value::Array(roots)) = m.get("r") {
            let roots = kept::without(roots, gone);
            m.insert("r".into(), Value::Array(roots));
        }
        if let Some(Value::Array(children)) = m.get("c") {
            let children = kept::pairs_without(children, gone, true);
            m.insert("c".into(), Value::Array(children));
        }
    }
    th
}

fn onion(o: &OnionSkin) -> Value {
    let mut v = json!({
        "v": 3,
        "b": o.before,
        "a": o.after,
        "bC": rgb(o.before_colour),
        "aC": rgb(o.after_colour),
        "m": if o.mode == OnionMode::Frames { 1 } else { 0 },
        "o": if o.order == OnionOrder::InFront { 1 } else { 0 },
        "t": if o.tinted { 0 } else { 1 },
        "bO": o.before_opacity.iter().map(|x| num(*x)).collect::<Vec<_>>(),
        "aO": o.after_opacity.iter().map(|x| num(*x)).collect::<Vec<_>>(),
    });
    // written only when on
    if o.looped
        && let Value::Object(m) = &mut v
    {
        m.insert("l".into(), json!(true));
    }
    // out of pegs: on only when on; the transforms (six numbers, null on its pegs) only when one
    // is given
    if let Value::Object(m) = &mut v {
        if o.pegs {
            m.insert("pE".into(), json!(true));
        }
        let side = |pegs: &[Option<crate::geom::Affine>; 5]| -> Value {
            Value::Array(
                pegs.iter()
                    .map(|p| {
                        p.map_or(Value::Null, |t| json!([num(t.a), num(t.b), num(t.c), num(t.d), num(t.e), num(t.f)]))
                    })
                    .collect(),
            )
        };
        if o.before_pegs.iter().any(Option::is_some) {
            m.insert("bP".into(), side(&o.before_pegs));
        }
        if o.after_pegs.iter().any(Option::is_some) {
            m.insert("aP".into(), side(&o.after_pegs));
        }
    }
    v
}

fn looping(l: &Loop) -> Value {
    json!({
        "v": 1,
        "s": l.start.unwrap_or(1).max(1),
        "e": l.end,
        "en": l.enabled,
        "md": if l.mode == LoopMode::Boomerang { 1 } else { 0 },
    })
}

/// The onion skin over the file's own (its keys we don't use kept, its version at least ours).
fn onion_over(base: Option<&Value>, o: &OnionSkin) -> Value {
    let mut m = base.and_then(Value::as_object).cloned().unwrap_or_default();
    let version = m.get("v").and_then(int).unwrap_or(0).max(3);
    if let Value::Object(ours) = onion(o) {
        m.extend(ours);
    }
    if !o.looped {
        m.remove("l");
    }
    if !o.pegs {
        m.remove("pE");
    }
    if o.before_pegs.iter().all(Option::is_none) {
        m.remove("bP");
    }
    if o.after_pegs.iter().all(Option::is_none) {
        m.remove("aP");
    }
    m.insert("v".into(), json!(version));
    Value::Object(m)
}

fn looping_over(base: Option<&Value>, l: &Loop) -> Value {
    let mut m = base.and_then(Value::as_object).cloned().unwrap_or_default();
    let version = m.get("v").and_then(int).unwrap_or(0).max(1);
    if let Value::Object(ours) = looping(l) {
        m.extend(ours);
    }
    m.insert("v".into(), json!(version));
    Value::Object(m)
}

/// Applies `f` to the editor state's own part for scene `scene` (newer files keep one per scene:
/// a scene without one gets one shaped as another's), else to the state itself (older files keep
/// these once).
fn per_scene(m: &mut Map<String, Value>, scene: Option<&str>, f: impl FnOnce(&mut Map<String, Value>)) {
    let newer = m.get("v").and_then(int).is_some_and(|v| v >= 5);
    let mut at = scene.and_then(|s| {
        let list = m.get("pCS")?.as_array()?;
        list.as_chunks::<2>().0.iter().position(|[k, v]| k.as_str() == Some(s) && v.is_object())
    });
    if at.is_none()
        && newer
        && let Some(s) = scene
    {
        let model = m
            .get("pCS")
            .and_then(Value::as_array)
            .and_then(|l| l.as_chunks::<2>().0.iter().find_map(|[_, v]| v.as_object().cloned()));
        if let (Some(model), Some(list)) = (model, m.get_mut("pCS").and_then(Value::as_array_mut))
            && list.len().is_multiple_of(2)
        {
            at = Some(list.len() / 2);
            list.push(json!(s));
            list.push(Value::Object(model));
        }
    }
    if let Some(i) = at
        && let Some(own) = m
            .get_mut("pCS")
            .and_then(Value::as_array_mut)
            .and_then(|l| l.get_mut(2 * i + 1))
            .and_then(Value::as_object_mut)
    {
        f(own);
        return;
    }
    f(m);
}

/// A clip of the older form as a database: its record (without the lists that are tables here)
/// in the database form's version, and its layers' and drawings' JSON as they were.
fn legacy_database(uuid: &str, clip: &Value) -> Vec<u8> {
    let mut record = clip.as_object().cloned().unwrap_or_default();
    let list = |v: Option<Value>| match v {
        Some(Value::Array(items)) => items,
        _ => Vec::new(),
    };
    let layers: Vec<Vec<Cell>> = list(record.remove("ly"))
        .iter()
        .filter_map(|w| {
            let layer = w.get("l")?;
            Some(layer_row(str_at(layer, "Id")?, w.get("t")?.as_i64()?, layer))
        })
        .collect();
    let drawings: Vec<Vec<Cell>> =
        list(record.remove("dr")).iter().filter_map(|d| Some(vec![text(str_at(d, "id")?), blob(d)])).collect();
    if record.get("v").and_then(int).is_none_or(|v| v < CLIP_RECORD_VERSION) {
        record.insert("v".into(), json!(CLIP_RECORD_VERSION));
    }
    record.entry("ma").or_insert_with(|| json!([]));
    record.entry("tF").or_insert_with(|| json!(THUMBNAIL_FRAME));
    let id = record.get("id").and_then(Value::as_str).unwrap_or(uuid).to_owned();
    let record = Value::Object(record);
    sqlitewrite::write(&[
        NewTable::new("meta_i", &kept::META_I, &[0], vec![vec![text("v"), Cell::Int(1)]]),
        NewTable::new("animationClip", &kept::CLIP_ROW, &[0], vec![vec![text(&id), blob(&record)]]),
        NewTable::new("layers", &kept::LAYERS, &[0], layers),
        NewTable::new("drawings", &kept::DRAWINGS, &[0], drawings),
    ])
}

/// The bytes of a file of the project's folder, and whether they were made by this save.
type FileBytes = (Arc<Vec<u8>>, bool);

struct Writer<'a> {
    p: &'a Project,
    ids: &'a FileIds,
    kept: &'a Kept,
    now: String,
    created: String,
    /// What reading made up and is left out: unchanged, nothing painted.
    skip: HashSet<Id>,
    /// Their UUIDs: never named as the selection.
    skip_uuids: HashSet<String>,
    alive: Alive,
    /// Our objects in the file read, by UUID.
    ours: HashSet<String>,
    /// The UUIDs of what that file had and this one won't: objects deleted since, and the parts
    /// that went with them.
    gone: HashSet<String>,
    /// Drawing layers whose pixels are as read.
    same_pixels: HashSet<Id>,
    /// Pictures written as they were read: no new picture takes their names.
    protected: HashSet<String>,
    /// The rows of `res_shared_textures` for our layers, and the picture files.
    shared: Vec<Vec<Cell>>,
    textures: BTreeMap<String, Arc<Vec<u8>>>,
    /// Files kept from the file read that nothing names any more are left out (Clean Up).
    clean: bool,
    /// The UUIDs the project database lists: scenes, clips, videos, sounds, pictures.
    listed: HashSet<String>,
    /// The kept files left out, by their paths.
    dropped: Vec<String>,
    /// Pictures packed already, by their stamps, and thumbnails drawn already (see [`Packs`]).
    packs: Option<&'a Packs>,
    /// The thumbnails drawn here or taken from `packs`, for the next save.
    thumbnails: Thumbnails,
    /// Asked before each clip whether a thumbnail may still be drawn (see [`super::prepare`]).
    draw: Option<&'a dyn Fn(f32) -> bool>,
}

/// A layer's picture packed for the file: where its painted part sits, its size, and the picture
/// file's bytes (shared with the project's picture they back: see [`Packs::back`]).
#[derive(Debug, PartialEq)]
pub struct PackedPicture {
    at: (i32, i32),
    size: (u32, u32),
    bytes: std::sync::Arc<Vec<u8>>,
}

/// The pictures one save packed, by their pictures' stamps (two pictures with one stamp hold the
/// same pixels): the next save of the project packs again only the pictures painted since, and
/// those it packs it packs side by side on several threads (see [`super::write_reusing`]).
#[derive(Debug, Default)]
pub struct Packs {
    by_stamp: HashMap<u64, std::sync::Arc<PackedPicture>>,
    /// How many of them this save packed itself (the rest it took from the save before).
    fresh: usize,
    /// The clips' thumbnails it wrote (drawn, or taken from the save before), with what each was
    /// drawn from: the next save writes one again while its clip shows the same.
    pub(super) thumbnails: Thumbnails,
}

impl Packs {
    /// How many pictures it holds.
    pub fn len(&self) -> usize {
        self.by_stamp.len()
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.by_stamp.is_empty()
    }

    /// How many of them the save that made it packed (the others came from the save before).
    pub fn fresh(&self) -> usize {
        self.fresh
    }

    /// The clips' thumbnails it holds for the next save.
    pub fn thumbnails(&self) -> &Thumbnails {
        &self.thumbnails
    }

    /// Thumbnails `given` for the next save too (the file of a project taken in came with them:
    /// see [`Thumbnails::merged`]), in place of any it holds for the same clips.
    pub fn give_thumbnails(&mut self, given: Thumbnails) {
        self.thumbnails.extend(given);
    }

    /// After [`Packs::back`] gave `project` (the very project the save that made these packs
    /// wrote) its pictures backed: its thumbnails' clips taken from it where they hold those
    /// pictures as they were drawn, so that a thumbnail holds the pictures the project holds (their
    /// memory let go of with theirs) and the next save finds them the same without unpacking any.
    pub fn back_thumbnails(&mut self, project: &Project) {
        let by_stamp = &self.by_stamp;
        let backed = |r: &crate::raster::Raster| r.packed_part().is_none() && by_stamp.contains_key(&r.stamp());
        self.thumbnails.rebase(project, &backed);
    }

    /// The bytes its packed pictures take that no picture of the project shares (those back a
    /// picture, and are counted with the packed pictures: see [`crate::unpack::packed_bytes`]).
    pub fn bytes(&self) -> usize {
        self.by_stamp.values().filter(|p| std::sync::Arc::strong_count(&p.bytes) == 1).map(|p| p.bytes.len()).sum()
    }

    /// `project`'s pictures of their own that this save packed (drawn on since the file was read)
    /// made the same pictures backed by their packed bytes (see [`Raster::backed`]): let go of when
    /// memory is short, and unpacked again when next wanted, as the file's own pictures are.
    /// `made`: those backed already, by their stamps, so that every copy of a picture (the undo
    /// history's, the saved state's) shares one. How many of `project`'s changed.
    ///
    /// [`Raster::backed`]: crate::raster::Raster::backed
    pub fn back(&self, project: &mut Project, made: &mut HashMap<u64, crate::raster::Raster>) -> usize {
        let wants = |r: &crate::raster::Raster| r.packed_part().is_none() && self.by_stamp.contains_key(&r.stamp());
        let mut changed = 0;
        project.change_pictures(wants, |r| {
            let Some(p) = self.by_stamp.get(&r.stamp()) else { return };
            let source =
                || crate::raster::PackedSource { bytes: std::sync::Arc::clone(&p.bytes), at: p.at, area: p.size };
            *r = made.entry(r.stamp()).or_insert_with(|| r.backed(source())).clone();
            changed += 1;
        });
        changed
    }

    /// The pictures of `p` a save writes anew, packed: those packed in `before` taken from it, the
    /// others packed now, side by side (a picture as the file read had it is written from the
    /// file's own bytes, and one too large to save is left to the save to refuse).
    pub(super) fn for_project(p: &Project, before: &Packs) -> Packs {
        let kept = p.file.kept();
        let mut out = Packs { thumbnails: before.thumbnails.clone(), ..Packs::default() };
        let mut todo: Vec<(u64, &crate::raster::Raster)> = Vec::new();
        let mut wanted = HashSet::new();
        for clip in p.scenes.iter().chain(p.symbols.iter().map(|s| &*s.clip)) {
            for l in clip.layers.iter().flat_map(|r| &r.drawings).flat_map(|d| &d.layers) {
                let stamp = l.pixels.stamp();
                if !l.is_pixel() || stamp == 0 || !wanted.insert(stamp) {
                    continue;
                }
                // (packed by the save before: not as read then, nor now; never unpacked to be compared)
                if let Some(packed) = before.by_stamp.get(&stamp) {
                    out.by_stamp.insert(stamp, std::sync::Arc::clone(packed));
                    continue;
                }
                let as_read = matches!(
                    kept.records.get(&(Kind::Object, l.id)),
                    Some(Record { snap: Snap::Pixel { pixels, .. }, .. }) if *pixels == l.pixels
                );
                if as_read {
                    continue;
                }
                // still the container another file held (a project taken in), holding just the area
                // shown: written as it is, never unpacked (a save after a big project was taken in
                // unpacked every picture of it, past what a phone has free)
                if let Some(c) = l.pixels.file_container()
                    && let (Ok(w), Ok(h)) = (u16::try_from(c.area.0), u16::try_from(c.area.1))
                    && texture::dimensions(&c.bytes) == Some((w, h))
                {
                    let taken = PackedPicture { at: c.at, size: c.area, bytes: std::sync::Arc::clone(&c.bytes) };
                    out.by_stamp.insert(stamp, std::sync::Arc::new(taken));
                    continue;
                }
                todo.push((stamp, &l.pixels));
            }
        }
        out.fresh = todo.len();
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 8).min(todo.len().max(1));
        let per = todo.len().div_ceil(threads).max(1);
        let made: Vec<(u64, PackedPicture)> = std::thread::scope(|scope| {
            let jobs: Vec<_> = todo
                .chunks(per)
                .map(|part| {
                    scope.spawn(move || part.iter().filter_map(|&(s, px)| Some((s, pack(px)?))).collect::<Vec<_>>())
                })
                .collect();
            jobs.into_iter().flat_map(|j| j.join().unwrap_or_default()).collect()
        });
        out.by_stamp.extend(made.into_iter().map(|(s, p)| (s, std::sync::Arc::new(p))));
        out
    }
}

/// `pixels`' painted part packed for the file: none when nothing is painted, or it is too large
/// for the file's picture.
fn pack(pixels: &crate::raster::Raster) -> Option<PackedPicture> {
    let (r, mut px) = pixels.cropped()?;
    let (w, h) = (r.width(), r.height());
    let (tw, th) = (u16::try_from(w).ok()?, u16::try_from(h).ok()?);
    swap_red_blue(&mut px);
    let bytes = texture::encode(&Texture { width: tw, height: th, pixels: px })?;
    Some(PackedPicture { at: (r.x0, r.y0), size: (w, h), bytes: std::sync::Arc::new(bytes) })
}

/// The folders of resources named by their UUIDs (a file's name up to its first dot).
const RESOURCE_FOLDERS: [&str; 5] = ["Textures/", "Videos/", "Audio/", "Animations/", "Thumbnails/"];

/// The UUID a resource file at `path` is named by: a file right in one of [`RESOURCE_FOLDERS`].
fn resource_uuid(path: &str) -> Option<&str> {
    let name = RESOURCE_FOLDERS.iter().find_map(|f| path.strip_prefix(f))?;
    if name.contains('/') {
        return None;
    }
    name.split('.').next().filter(|u| !u.is_empty())
}

impl<'a> Writer<'a> {
    fn new(p: &'a Project, unix_seconds: i64) -> Writer<'a> {
        let ids = &p.file;
        let kept = ids.kept();
        let now = date(unix_seconds);
        let created = ids.created.clone().unwrap_or_else(|| now.clone());
        let mut w = Writer {
            p,
            ids,
            kept,
            now,
            created,
            skip: HashSet::new(),
            skip_uuids: HashSet::new(),
            alive: Alive::default(),
            ours: HashSet::new(),
            gone: HashSet::new(),
            same_pixels: HashSet::new(),
            protected: HashSet::new(),
            shared: Vec::new(),
            textures: BTreeMap::new(),
            clean: false,
            listed: HashSet::new(),
            dropped: Vec::new(),
            packs: None,
            thumbnails: Thumbnails::default(),
            draw: None,
        };
        w.skip = w.left_out();
        w.skip_uuids = w.skip.iter().map(|id| ids.uuid(Kind::Object, *id)).collect();
        w.alive.sounds.extend(p.sounds.iter().map(|s| s.id));
        w.alive.videos.extend(p.videos.iter().map(|v| v.id));
        for clip in p.scenes.iter().chain(p.symbols.iter().map(|s| &*s.clip)) {
            w.alive.scenes.insert(clip.id);
            w.alive.layers.extend(clip.paper.effects.iter().map(|e| e.id));
            for row in clip.layers.iter().filter(|r| !w.skip.contains(&r.id)) {
                w.alive.rows.insert(row.id);
                w.alive.layers.extend(row.effects.iter().map(|e| e.id));
                for d in row.drawings.iter().filter(|d| !w.skip.contains(&d.id)) {
                    w.alive.drawings.insert(d.id);
                    for l in d.layers.iter().filter(|l| !w.skip.contains(&l.id)) {
                        w.alive.layers.insert(l.id);
                        w.alive.layers.extend(l.effects.iter().map(|e| e.id));
                        if let Some(Record { snap: Snap::Pixel { pixels, shared, .. }, .. }) =
                            kept.records.get(&(Kind::Object, l.id))
                            && *pixels == l.pixels
                        {
                            w.same_pixels.insert(l.id);
                            if let Some(t) = shared.as_ref().and_then(|c| c.get(2)).and_then(Cell::as_text) {
                                w.protected.insert(t.to_owned());
                            }
                        }
                    }
                }
            }
        }
        for ((kind, id), r) in &kept.records {
            let uuid = ids.uuid(*kind, *id);
            let here = match kind {
                Kind::Background => w.alive.scenes.contains(id),
                _ => w.alive.object(*id),
            };
            if matches!(
                r.snap,
                Snap::Row { .. }
                    | Snap::Drawing { .. }
                    | Snap::Pixel { .. }
                    | Snap::Effect { .. }
                    | Snap::Group { .. }
                    | Snap::Symbol { .. }
                    | Snap::Path { .. }
                    | Snap::Text { .. }
                    | Snap::Audio { .. }
                    | Snap::Camera { .. }
                    | Snap::TransformLayer { .. }
                    | Snap::VideoRow { .. }
            ) {
                w.ours.insert(uuid.clone());
            }
            if !here {
                w.gone.insert(uuid);
            }
        }
        for (owner, extra) in &kept.extras {
            let here = w.alive.has(*owner);
            match extra {
                Extra::Layer { uuid, .. } | Extra::Drawing { uuid, .. } if !here => {
                    w.gone.insert(uuid.clone());
                }
                Extra::Shared(cells) if here => {
                    if let Some(t) = cells.get(2).and_then(Cell::as_text) {
                        w.protected.insert(t.to_owned());
                    }
                }
                _ => {}
            }
        }
        w
    }

    /// What reading made up and is still as made, nothing painted on it: a row (with its
    /// drawings and layers) for a scene the file gave none, a layer for a drawing it gave none.
    fn left_out(&self) -> HashSet<Id> {
        let made = &self.kept.made;
        let mut out = HashSet::new();
        if made.is_empty() {
            return out;
        }
        let same_layer = |l: &DrawingLayer, d: Id| {
            l.pixels.is_clear()
                && l.effects.is_empty()
                && matches!(made.get(&l.id), Some(Snap::Pixel { drawing, name, visible, locked, opacity, fill_reference, alpha_lock, transform, masking, blend, .. })
                    if *drawing == d && *name == l.name && *visible == l.visible && *locked == l.locked
                        && *opacity == l.opacity && *fill_reference == l.fill_reference
                        && *alpha_lock == l.alpha_lock && *transform == l.transform
                        && *masking == l.masking && *blend == l.blend)
        };
        let same_drawing = |d: &Drawing, row: Id| {
            d.layers.iter().all(|l| same_layer(l, d.id))
                && matches!(made.get(&d.id), Some(Snap::Drawing { row: r, start, length, layers })
                    if *r == row && *start == d.start && *length == d.length
                        && layers.iter().eq(d.layers.iter().map(|l| &l.id)))
        };
        for clip in self.p.scenes.iter().chain(self.p.symbols.iter().map(|s| &*s.clip)) {
            for row in &clip.layers {
                let same_row = row.drawings.iter().all(|d| same_drawing(d, row.id))
                    && row.effects.is_empty()
                    && matches!(made.get(&row.id), Some(Snap::Row { scene, name, visible, locked, onion, opacity, fill_reference, alpha_lock, drawings, masking, blend, .. })
                        if *scene == clip.id && *name == row.name && *visible == row.visible
                            && *locked == row.locked && *onion == row.onion_skin && *opacity == row.opacity
                            && *fill_reference == row.fill_reference && *alpha_lock == row.alpha_lock
                            && *masking == row.masking
                            && *blend == row.blend
                            && drawings.iter().eq(row.drawings.iter().map(|d| &d.id)));
                if same_row {
                    out.insert(row.id);
                    out.extend(
                        row.drawings.iter().flat_map(|d| std::iter::once(d.id).chain(d.layers.iter().map(|l| l.id))),
                    );
                    continue;
                }
                for d in row.drawings.iter().filter(|d| self.kept.records.contains_key(&(Kind::Object, d.id))) {
                    out.extend(d.layers.iter().filter(|l| same_layer(l, d.id)).map(|l| l.id));
                }
            }
        }
        out
    }

    /// The groups object `id` was in when read.
    fn path(&self, id: Id) -> Vec<String> {
        self.kept.records.get(&(Kind::Object, id)).map(|r| r.path.clone()).unwrap_or_default()
    }

    /// The groups each entry of `list` is in now, outermost first, by their UUIDs.
    fn paths_in<T: Nested>(&self, list: &[T], id_of: impl Fn(&T) -> Id) -> Vec<Vec<String>> {
        (0..list.len())
            .map(|i| {
                groups::ancestors(list, i)
                    .into_iter()
                    .filter_map(|g| list.get(g))
                    .map(|g| self.ids.uuid(Kind::Object, id_of(g)))
                    .collect()
            })
            .collect()
    }

    /// Object `id`'s record `json` naming the group it is in now (the last of `path`) where that
    /// changed since it was read (or, for a new record, where it is in one); whether it changed.
    fn place_in_group(&self, json: &mut Value, id: Id, path: &[String]) -> bool {
        let now = path.last();
        let was = self.kept.records.get(&(Kind::Object, id)).map(|r| r.path.last());
        if was.is_some_and(|w| w == now) {
            return false;
        }
        let Some(m) = json.as_object_mut() else { return false };
        match now {
            Some(g) => m.insert("PI".into(), json!(g)),
            None => m.remove("PI"),
        };
        was.is_some()
    }

    /// A group's record (`drawing` its drawing's UUID; none for a group of rows), in the groups
    /// `path` now, its members from the list's objects as they were (`then`) and are (`now`): as
    /// read with what changed written over it, or new; and whether it changed.
    fn group_record(
        &self,
        g: &GroupOf<'_>,
        drawing: Option<&str>,
        path: &[String],
        (then, now): (&Placed, &Placed),
    ) -> (String, Value, bool) {
        let uuid = self.ids.uuid(Kind::Object, g.id);
        let inside = [path, std::slice::from_ref(&uuid)].concat();
        let after = kept::positioned(now, &inside);
        let Some(Record {
            json: packed,
            path: was_path,
            snap:
                Snap::Group {
                    name,
                    visible,
                    locked,
                    opacity,
                    fill_reference,
                    keyframes,
                    transform,
                    effects,
                    masking,
                    blend,
                    collapsed,
                    start,
                    end,
                    looping,
                    ..
                },
            ..
        }) = self.kept.records.get(&(Kind::Object, g.id))
        else {
            // a group made since
            let mut json = with(
                base(&uuid, drawing, g.name, (g.visible, g.locked, g.fill_reference), g.masking, &self.now),
                json!({"v": GROUP_VERSION, "ch": after, "tf": g.transform.json()}),
            );
            // as the app writes it: the opacity only when not full, folded only when it is
            if let Some(m) = json.as_object_mut() {
                if g.opacity < 1.0 {
                    m.insert("op".into(), num(g.opacity));
                }
                if g.collapsed {
                    m.insert("co".into(), json!(true));
                }
                for (key, frame) in [("sF", g.start), ("eF", g.end)] {
                    if let Some(f) = frame {
                        m.insert(key.into(), json!(f));
                    }
                }
                if let Some(mode) = g.looping {
                    m.insert("lm".into(), json!(loop_mode_raw(mode)));
                }
                if g.blend != Blend::PassThrough {
                    m.insert("bM".into(), json!(g.blend.raw()));
                }
                if !g.keyframes.channels.is_empty() {
                    m.insert("K".into(), g.keyframes.json());
                }
            }
            self.list_effects(&mut json, g.effects);
            self.place_in_group(&mut json, g.id, path);
            return (uuid, json, true);
        };
        let original = &packed.value();
        let mut patch = Patch::of(original);
        if *name != g.name {
            patch.set("Na", json!(g.name));
        }
        if *visible != g.visible {
            patch.set("Vi", json!(g.visible));
        }
        if *locked != g.locked {
            patch.set("Lo", json!(g.locked));
        }
        if *fill_reference != g.fill_reference {
            patch.set("Fr", json!(g.fill_reference));
        }
        if *collapsed != g.collapsed {
            if g.collapsed {
                patch.set("co", json!(true));
            } else {
                patch.remove("co");
            }
        }
        for (key, was, now) in [("sF", *start, g.start), ("eF", *end, g.end)] {
            if was != now {
                match now {
                    Some(f) => patch.set(key, json!(f)),
                    None => patch.remove(key),
                }
            }
        }
        if *looping != g.looping {
            match g.looping {
                Some(mode) => patch.set("lm", json!(loop_mode_raw(mode))),
                None => patch.remove("lm"),
            }
        }
        set_masking(&mut patch, *masking, g.masking);
        set_blend(&mut patch, *blend, g.blend, Blend::PassThrough);
        if *opacity != g.opacity {
            // a plain opacity is left out at full; an older record's keyed one keeps its keys
            if g.opacity >= 1.0 && !original.get("op").is_some_and(|o| o.get("k").is_some()) {
                patch.remove("op");
            } else {
                patch.keyed("op", num(g.opacity), false);
            }
        }
        let short = short_transform(original);
        set_transform(&mut patch, (transform, keyframes), (g.transform, g.keyframes), short);
        self.patch_effects(&mut patch, original, effects, g.effects);
        // its members: ours as they are now, the others where they were
        let before = kept::positioned(then, &[was_path.as_slice(), std::slice::from_ref(&uuid)].concat());
        let list = original.get("ch").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        if let Some(list) = kept::merge(list, &before, &after, &|u| self.ours.contains(u)) {
            patch.set("ch", Value::Array(list));
        }
        let (mut json, mut changed) = patch.done(&["LD"], &self.now);
        changed |= self.place_in_group(&mut json, g.id, path);
        (uuid, json, changed)
    }

    /// A video row's record: its record as read with what changed written over it, or a new one as
    /// the app writes it (the base keys, `v` and the video's handle).
    fn video_record(&self, row: &AnimationLayer, video: Id) -> (String, Value, bool) {
        let uuid = self.ids.uuid(Kind::Object, row.id);
        let handle = json!({"v": 1, "id": self.ids.uuid(Kind::Object, video)});
        let Some(Record { json: packed, snap: Snap::VideoRow { name, visible, locked, masking, effects }, .. }) =
            self.kept.records.get(&(Kind::Object, row.id))
        else {
            let mut json = with(
                base(&uuid, None, &row.name, (row.visible, row.locked, false), row.masking, &self.now),
                json!({"v": VIDEO_VERSION, "cl": handle}),
            );
            self.list_effects(&mut json, &row.effects);
            return (uuid, json, true);
        };
        let original = &packed.value();
        let mut patch = Patch::of(original);
        if *name != row.name {
            patch.set("Na", json!(row.name));
        }
        if *visible != row.visible {
            patch.set("Vi", json!(row.visible));
        }
        if *locked != row.locked {
            patch.set("Lo", json!(row.locked));
        }
        if original.get("cl") != Some(&handle) {
            patch.set("cl", handle);
        }
        set_masking(&mut patch, *masking, row.masking);
        self.patch_effects(&mut patch, original, effects, &row.effects);
        let (json, changed) = patch.done(&["LD"], &self.now);
        (uuid, json, changed)
    }

    /// A transform layer's record: its record as read with what changed written over it, or a new
    /// one as the app writes it (`v` 2, its transform and box).
    fn transform_layer_record(
        &self,
        row: &AnimationLayer,
        t: &crate::hierarchy::TransformLayer,
    ) -> (String, Value, bool) {
        let uuid = self.ids.uuid(Kind::Object, row.id);
        let [x, y, w, h] = t.bounds;
        let bo = json!({"o": [num(x), num(y)], "s": [num(w), num(h)]});
        let Some(Record {
            json: packed,
            snap: Snap::TransformLayer { name, visible, locked, keyframes, transform, effects, layer: was, .. },
            ..
        }) = self.kept.records.get(&(Kind::Object, row.id))
        else {
            let mut json = with(
                base(&uuid, None, &row.name, (row.visible, row.locked, false), row.masking, &self.now),
                json!({"v": TRANSFORM_LAYER_VERSION, "tf": row.transform.json(), "bo": bo}),
            );
            if let Some(m) = json.as_object_mut()
                && !row.keyframes.channels.is_empty()
            {
                m.insert("K".into(), row.keyframes.json());
            }
            self.list_effects(&mut json, &row.effects);
            return (uuid, json, true);
        };
        let original = &packed.value();
        let mut patch = Patch::of(original);
        if *name != row.name {
            patch.set("Na", json!(row.name));
        }
        if *visible != row.visible {
            patch.set("Vi", json!(row.visible));
        }
        if *locked != row.locked {
            patch.set("Lo", json!(row.locked));
        }
        if was != t {
            patch.set("bo", bo);
        }
        let short = short_transform(original);
        set_transform(&mut patch, (transform, keyframes), (&row.transform, &row.keyframes), short);
        self.patch_effects(&mut patch, original, effects, &row.effects);
        let (json, changed) = patch.done(&["LD"], &self.now);
        (uuid, json, changed)
    }

    /// The scene's camera's record: its record as read with what changed written over it, or a new
    /// one as the app writes it (the darkening only when not the usual, the switch only when on,
    /// the parallax origin only when set).
    fn camera_record(&self, row: &AnimationLayer, camera: &crate::camera::Camera) -> (String, Value, bool) {
        let uuid = self.ids.uuid(Kind::Object, row.id);
        let size = json!({"w": camera.width, "h": camera.height});
        let origin = json!([num(camera.parallax_origin.x), num(camera.parallax_origin.y)]);
        let Some(Record {
            json: packed,
            snap: Snap::Camera { name, visible, locked, keyframes, transform, effects, camera: was, .. },
            ..
        }) = self.kept.records.get(&(Kind::Object, row.id))
        else {
            let mut json = with(
                base(&uuid, None, &row.name, (row.visible, row.locked, false), Masking::default(), &self.now),
                json!({"v": CAMERA_VERSION, "tf": row.transform.json(), "re": size}),
            );
            if let Some(m) = json.as_object_mut() {
                if camera.darkening != crate::camera::DEFAULT_DARKENING {
                    m.insert("oD".into(), num(camera.darkening));
                }
                if camera.always_darken {
                    m.insert("aD".into(), json!(true));
                }
                if camera.parallax_origin != Vec2::ZERO {
                    m.insert("pO".into(), origin);
                }
                if !row.keyframes.channels.is_empty() {
                    m.insert("K".into(), row.keyframes.json());
                }
            }
            self.list_effects(&mut json, &row.effects);
            return (uuid, json, true);
        };
        let original = &packed.value();
        let mut patch = Patch::of(original);
        if *name != row.name {
            patch.set("Na", json!(row.name));
        }
        if *visible != row.visible {
            patch.set("Vi", json!(row.visible));
        }
        if *locked != row.locked {
            patch.set("Lo", json!(row.locked));
        }
        if (was.width, was.height) != (camera.width, camera.height) {
            patch.set("re", size);
        }
        if was.darkening != camera.darkening {
            if camera.darkening == crate::camera::DEFAULT_DARKENING {
                patch.remove("oD");
            } else {
                patch.set("oD", num(camera.darkening));
            }
        }
        if was.always_darken != camera.always_darken {
            if camera.always_darken {
                patch.set("aD", json!(true));
            } else {
                patch.remove("aD");
            }
        }
        if was.parallax_origin != camera.parallax_origin {
            if camera.parallax_origin == Vec2::ZERO {
                patch.remove("pO");
            } else {
                patch.set("pO", origin);
            }
        }
        let short = short_transform(original);
        set_transform(&mut patch, (transform, keyframes), (&row.transform, &row.keyframes), short);
        self.patch_effects(&mut patch, original, effects, &row.effects);
        let (json, changed) = patch.done(&["LD"], &self.now);
        (uuid, json, changed)
    }

    /// The list `original` at `prefix` (a group's children, or a top list) with our objects
    /// placed as they are now (`now`) and were (`then`); none when that didn't change.
    fn order(&self, original: Option<&Value>, prefix: &[String], then: &Placed, now: &Placed) -> Option<Vec<Value>> {
        let before = kept::positioned(then, prefix);
        let after = kept::positioned(now, prefix);
        let list = original.and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        kept::merge(list, &before, &after, &|u| self.ours.contains(u))
    }

    /// A selection by UUID: none for what isn't written.
    fn selection(&self, uuid: &Option<String>) -> Value {
        match uuid {
            Some(u) if !self.skip_uuids.contains(u) => json!(u),
            _ => Value::Null,
        }
    }

    /// A set of selections by UUID, those of anything gone left out.
    fn selections(&self, uuids: &[String]) -> Value {
        Value::Array(uuids.iter().filter(|u| !self.skip_uuids.contains(*u)).map(|u| json!(u)).collect())
    }

    /// Keyframe mode's tracks by row (`hC`, `eC`) as the app keeps them: pairs of a row's UUID and
    /// its tracks (`{"l": owner, "c": channel}`), those of anything gone left out.
    fn tracks(&self, rows: &[(String, Vec<(String, String)>)]) -> Value {
        let mut out = Vec::new();
        for (row, tracks) in rows {
            if self.skip_uuids.contains(row) {
                continue;
            }
            let list: Vec<Value> = tracks
                .iter()
                .filter(|(owner, _)| !self.skip_uuids.contains(owner))
                .map(|(owner, channel)| json!({"l": owner, "c": channel}))
                .collect();
            if !list.is_empty() {
                out.push(json!(row));
                out.push(Value::Array(list));
            }
        }
        Value::Array(out)
    }

    /// Keyframe mode's selected rows (`sCG`): each `{"l": owner, "c": channel}`, those of anything
    /// gone left out.
    fn key_rows(&self, rows: &[(String, String)]) -> Value {
        let kept = rows.iter().filter(|(owner, _)| !self.skip_uuids.contains(owner));
        Value::Array(kept.map(|(owner, channel)| json!({"l": owner, "c": channel})).collect())
    }

    /// The selected keys (`sKI`): pairs of a row (`{"l": owner, "c": channel}`) and its keys'
    /// places, those of anything gone left out.
    fn key_picks(&self, picks: &[((String, String), Vec<usize>)]) -> Value {
        let mut out = Vec::new();
        for ((owner, channel), places) in picks.iter().filter(|((owner, _), _)| !self.skip_uuids.contains(owner)) {
            out.push(json!({"l": owner, "c": channel}));
            out.push(json!(places));
        }
        Value::Array(out)
    }

    fn keep_texture(&mut self, texture: &str) {
        let kept = self.kept;
        if let Some(bytes) = kept.project.as_ref().and_then(|pk| pk.textures.get(texture)) {
            self.textures.entry(texture.to_owned()).or_insert_with(|| Arc::clone(bytes));
        }
    }

    /// A layer's `Ef` (the original list from its record) with its effects as they are now
    /// (`now`) and were when read (`then`); none when that didn't change.
    fn effect_list(&self, original: Option<&Value>, then: &[Id], now: &[Effect]) -> Option<Vec<Value>> {
        let ids = self.ids;
        let before: Vec<String> = then.iter().map(|id| ids.uuid(Kind::Object, *id)).collect();
        let after: Vec<String> = now.iter().map(|e| ids.uuid(Kind::Object, e.id)).collect();
        let list = original.and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        kept::merge(list, &before, &after, &|u| self.ours.contains(u))
    }

    /// A read layer's `Ef` written over its record where its effects changed (left out when
    /// none are left, as the app writes it).
    fn patch_effects(&self, patch: &mut Patch, original: &Value, then: &[Id], now: &[Effect]) {
        if let Some(list) = self.effect_list(original.get("Ef"), then, now) {
            if list.is_empty() {
                patch.remove("Ef");
            } else {
                patch.set("Ef", Value::Array(list));
            }
        }
    }

    /// A new layer's record with its effects listed, if it has any.
    fn list_effects(&self, json: &mut Value, now: &[Effect]) {
        if !now.is_empty()
            && let Some(m) = json.as_object_mut()
        {
            let list = now.iter().map(|e| json!(self.ids.uuid(Kind::Object, e.id))).collect();
            m.insert("Ef".into(), Value::Array(list));
        }
    }

    /// The records of `effects`, carried by layer `host` (`host_uuid`): each as read with what
    /// changed written over it, or new; and whether any changed.
    fn effect_rows(&self, host: Id, host_uuid: &str, effects: &[Effect]) -> (Vec<Vec<Cell>>, bool) {
        let mut rows = Vec::new();
        let mut changed = false;
        for e in effects {
            let uuid = self.ids.uuid(Kind::Object, e.id);
            match self.kept.records.get(&(Kind::Object, e.id)) {
                Some(Record { json: packed, kind, snap: Snap::Effect { host: was_host, effect: was }, .. }) => {
                    let original = &packed.value();
                    let mut patch = Patch::of(original);
                    if *was_host != host {
                        patch.set("LI", json!(host_uuid));
                    }
                    if was.name != e.name {
                        patch.set("Na", json!(e.name));
                    }
                    if was.visible != e.visible {
                        if e.visible {
                            patch.remove("Vi");
                        } else {
                            patch.set("Vi", json!(false));
                        }
                    }
                    set_keyframes(&mut patch, &was.keyframes, &e.keyframes);
                    if was.kind != e.kind {
                        // only the settings that changed, each as the app writes it
                        let before = was.kind.keys();
                        for (key, v) in e.kind.keys() {
                            let old = before.iter().find(|(k, _)| *k == key).and_then(|(_, v)| v.clone());
                            if old != v {
                                match v {
                                    Some(v) => patch.set(key, v),
                                    None => patch.remove(key),
                                }
                            }
                        }
                    }
                    let (json, ch) = patch.done(&["LD"], &self.now);
                    changed |= ch;
                    rows.push(layer_row(&uuid, *kind, &json));
                }
                _ => {
                    changed = true;
                    rows.push(layer_row(&uuid, e.kind.file_kind(), &e.json(&uuid, host_uuid, &self.now)));
                }
            }
        }
        (rows, changed)
    }

    /// Packs `px` (`w` × `h` premultiplied RGBA, its top-left at `x`, `y`) as layer `l`'s picture,
    /// its row naming `owner`.
    /// Layer `l`'s painted picture into the file, for `owner`: packed already when an earlier save
    /// packed it (see [`Packs`]), else packed now. Where its painted part sits, or none when
    /// nothing is painted.
    fn put_picture(&mut self, l: &DrawingLayer, owner: &str) -> Result<Option<crate::geom::IRect>, Error> {
        let packs = self.packs;
        let (at, size, container) = match packs.and_then(|p| p.by_stamp.get(&l.pixels.stamp())) {
            Some(p) => (p.at, p.size, Arc::clone(&p.bytes)),
            None => {
                let Some((r, mut px)) = l.pixels.cropped() else { return Ok(None) };
                let (w, h) = (r.width(), r.height());
                let (Ok(tw), Ok(th)) = (u16::try_from(w), u16::try_from(h)) else {
                    return Err(Error::Io(format!("layer \"{}\" is too large to save", l.name)));
                };
                swap_red_blue(&mut px);
                let container = texture::encode(&Texture { width: tw, height: th, pixels: px })
                    .ok_or_else(|| Error::Io(format!("layer \"{}\" couldn't be packed", l.name)))?;
                ((r.x0, r.y0), (w, h), Arc::new(container))
            }
        };
        let ((x, y), (w, h)) = (at, size);
        // the picture's name: the one read, unless a picture written as read still has it
        let mut tex = self.ids.uuid(Kind::Texture, l.id);
        if self.protected.contains(&tex) {
            tex = self.ids.worked_out(Kind::Texture, l.id);
        }
        let n = |v: u32| Cell::Int(i64::from(v));
        self.shared.push(vec![
            text(owner),
            Cell::Int(1),
            text(&tex),
            n(w),
            n(h),
            Cell::Int(i64::from(x)),
            Cell::Int(i64::from(y)),
            n(w),
            n(h),
        ]);
        self.textures.insert(tex, container);
        Ok(Some(crate::geom::IRect::new(x, y, x + w as i32, y + h as i32)))
    }

    fn pixel_layer(&mut self, l: &DrawingLayer, d: &Drawing, d_uuid: &str) -> Result<(String, Value, bool), Error> {
        let (ids, kept, p) = (self.ids, self.kept, self.p);
        let uuid = ids.uuid(Kind::Object, l.id);
        let Some(Record {
            json: packed,
            inherit,
            snap:
                Snap::Pixel {
                    drawing,
                    name,
                    visible,
                    locked,
                    opacity,
                    fill_reference,
                    alpha_lock,
                    shared,
                    keyframes,
                    effects,
                    transform,
                    masking,
                    blend,
                    ..
                },
            ..
        }) = kept.records.get(&(Kind::Object, l.id))
        else {
            // a layer made since
            let centre = match self.put_picture(l, &uuid)? {
                Some(r) => ((r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0),
                None => (p.width as f32 / 2.0, p.height as f32 / 2.0),
            };
            let transform = placed(l.transform, centre);
            let mut json = with(
                base(&uuid, Some(d_uuid), &l.name, (l.visible, l.locked, l.fill_reference), l.masking, &self.now),
                json!({
                    "v": 4,
                    "op": num(l.opacity),
                    "tf": transform.json(),
                    "aL": l.alpha_lock,
                    "lMD": self.now,
                }),
            );
            if l.blend != blending::NORMAL
                && let Some(m) = json.as_object_mut()
            {
                m.insert("bM".into(), json!(l.blend.raw()));
            }
            if !l.keyframes.channels.is_empty()
                && let Some(m) = json.as_object_mut()
            {
                m.insert("K".into(), l.keyframes.json());
            }
            self.list_effects(&mut json, &l.effects);
            return Ok((uuid, json, true));
        };
        let original = &packed.value();
        let mut patch = Patch::of(original);
        // from version 4 the opacity is a plain number and the transform the short one
        let v4 = i64_at(original, "v").unwrap_or(0) >= 4;
        set_transform(&mut patch, (transform, keyframes), (&l.transform, &l.keyframes), v4);
        self.patch_effects(&mut patch, original, effects, &l.effects);
        if *name != l.name {
            patch.set("Na", json!(l.name));
        }
        if *visible != l.visible {
            patch.set("Vi", json!(l.visible));
        }
        if *locked != l.locked {
            patch.set("Lo", json!(l.locked));
        }
        if *fill_reference != l.fill_reference {
            patch.set("Fr", json!(l.fill_reference));
        }
        if *alpha_lock != l.alpha_lock {
            patch.set("aL", json!(l.alpha_lock));
        }
        set_masking(&mut patch, *masking, l.masking);
        set_blend(&mut patch, *blend, l.blend, blending::NORMAL);
        if *opacity != l.opacity {
            patch.keyed("op", num(inherit.own_opacity(l.opacity)), !v4);
        }
        if *drawing != d.id {
            patch.set("DI", json!(d_uuid));
        }
        if self.same_pixels.contains(&l.id) {
            if let Some(cells) = shared {
                self.shared.push(cells.clone());
                if let Some(t) = cells.get(2).and_then(Cell::as_text) {
                    self.keep_texture(t);
                }
            }
        } else {
            // a new picture, in the layer's own coordinates (its transform places it)
            patch.changed = true;
            if patch.has("lMD") {
                patch.set("lMD", json!(self.now));
            }
            self.put_picture(l, &uuid)?;
        }
        let (json, changed) = patch.done(&["LD"], &self.now);
        Ok((uuid, json, changed))
    }

    /// A vector layer's record: as read with what changed written over it, or new.
    fn vector_layer(&mut self, l: &DrawingLayer, art: &VectorArt, d: &Drawing, d_uuid: &str) -> (String, Value, bool) {
        let (ids, kept) = (self.ids, self.kept);
        let uuid = ids.uuid(Kind::Object, l.id);
        // the shapes are kept in the layer's own coordinates; its transform places them
        let centre = {
            let r = art.bounds();
            if r.is_empty() { (0.0, 0.0) } else { ((r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0) }
        };
        let Some(Record {
            json: packed,
            inherit,
            snap:
                Snap::Pixel {
                    drawing,
                    name,
                    visible,
                    locked,
                    opacity,
                    fill_reference,
                    vector: Some(was),
                    keyframes,
                    effects,
                    transform,
                    masking,
                    blend,
                    ..
                },
            ..
        }) = kept.records.get(&(Kind::Object, l.id))
        else {
            let mut json = with(
                base(&uuid, Some(d_uuid), &l.name, (l.visible, l.locked, l.fill_reference), l.masking, &self.now),
                json!({"v": VECTOR_VERSION, "tf": placed(l.transform, centre).json(), "s": art.json()}),
            );
            if let Some(m) = json.as_object_mut() {
                if l.opacity != 1.0 {
                    m.insert("op".into(), num(l.opacity));
                }
                if l.blend != blending::NORMAL {
                    m.insert("bM".into(), json!(l.blend.raw()));
                }
                if !l.keyframes.channels.is_empty() {
                    m.insert("K".into(), l.keyframes.json());
                }
            }
            self.list_effects(&mut json, &l.effects);
            return (uuid, json, true);
        };
        let original = &packed.value();
        let mut patch = Patch::of(original);
        let current = i64_at(original, "v").unwrap_or(0) >= VECTOR_VERSION;
        set_transform(&mut patch, (transform, keyframes), (&l.transform, &l.keyframes), current);
        self.patch_effects(&mut patch, original, effects, &l.effects);
        if *name != l.name {
            patch.set("Na", json!(l.name));
        }
        if *visible != l.visible {
            patch.set("Vi", json!(l.visible));
        }
        if *locked != l.locked {
            patch.set("Lo", json!(l.locked));
        }
        if *fill_reference != l.fill_reference {
            patch.set("Fr", json!(l.fill_reference));
        }
        set_masking(&mut patch, *masking, l.masking);
        set_blend(&mut patch, *blend, l.blend, blending::NORMAL);
        if *drawing != d.id {
            patch.set("DI", json!(d_uuid));
        }
        if *opacity != l.opacity {
            patch.keyed("op", num(inherit.own_opacity(l.opacity)), !current);
        }
        if **was != *art {
            if !current {
                // the older form changes to the current one: plain opacity, short transform
                let op = first_number(original.get("op").unwrap_or(&Value::Null)).unwrap_or(1.0) as f32;
                patch.remove("st");
                patch.remove("gF");
                patch.set("v", json!(VECTOR_VERSION));
                patch.set("op", num(if *opacity != l.opacity { inherit.own_opacity(l.opacity) } else { op }));
                patch.set("tf", l.transform.json());
                // the older transform's own keys live on in the keys
                if !l.keyframes.channels.is_empty() {
                    patch.set("K", l.keyframes.json());
                }
            }
            patch.set("s", art.json());
        }
        let (json, changed) = patch.done(&["LD"], &self.now);
        (uuid, json, changed)
    }

    /// A symbol layer's record: as read with what changed written over it (an older one written
    /// anew in the current form once anything changed), or new.
    fn symbol_layer(&self, l: &DrawingLayer, u: &SymbolUse, d: &Drawing, d_uuid: &str) -> (String, Value, bool) {
        let (ids, kept) = (self.ids, self.kept);
        let uuid = ids.uuid(Kind::Object, l.id);
        let clip = ids.uuid(Kind::Object, u.clip);
        let Some(Record {
            json: packed,
            inherit,
            snap:
                Snap::Symbol {
                    drawing,
                    name,
                    visible,
                    locked,
                    opacity,
                    fill_reference,
                    keyframes,
                    transform,
                    effects,
                    masking,
                    blend,
                    symbol,
                },
            ..
        }) = kept.records.get(&(Kind::Object, l.id))
        else {
            let mut json = Value::Object(base(
                &uuid,
                Some(d_uuid),
                &l.name,
                (l.visible, l.locked, l.fill_reference),
                l.masking,
                &self.now,
            ));
            if let Some(m) = json.as_object_mut() {
                symbol_fields(m, l, u, &clip);
            }
            self.list_effects(&mut json, &l.effects);
            return (uuid, json, true);
        };
        let original = &packed.value();
        let mut patch = Patch::of(original);
        self.patch_effects(&mut patch, original, effects, &l.effects);
        if *name != l.name {
            patch.set("Na", json!(l.name));
        }
        if *visible != l.visible {
            patch.set("Vi", json!(l.visible));
        }
        if *locked != l.locked {
            patch.set("Lo", json!(l.locked));
        }
        if *fill_reference != l.fill_reference {
            patch.set("Fr", json!(l.fill_reference));
        }
        set_masking(&mut patch, *masking, l.masking);
        if *drawing != d.id {
            patch.set("DI", json!(d_uuid));
        }
        let same =
            (transform, keyframes, *opacity, *blend, symbol) == (&l.transform, &l.keyframes, l.opacity, l.blend, u);
        if i64_at(original, "v").unwrap_or(0) >= SYMBOL_VERSION {
            set_transform(&mut patch, (transform, keyframes), (&l.transform, &l.keyframes), true);
            set_blend(&mut patch, *blend, l.blend, Blend::PassThrough);
            if *opacity != l.opacity {
                patch.set("op", num(inherit.own_opacity(l.opacity)));
            }
            if symbol.clip != u.clip {
                patch.set("cl", json!({"v": 1, "id": clip}));
            }
            if symbol.time != u.time {
                patch.set("t", json!(u.time));
            }
            if symbol.own_rate != u.own_rate {
                patch.set("oFR", json!(u.own_rate));
            }
            if symbol.muted != u.muted {
                patch.set("mu", json!(u.muted));
            }
            if (symbol.looping, symbol.mode, symbol.loop_bounds) != (u.looping, u.mode, u.loop_bounds) {
                patch.set("lo", loop_json(u));
            }
        } else if !same {
            // the older form, its values in channels, changes to the current one
            for key in ["op", "bM", "tf", "t", "oFR", "mu", "lo", "cl", "K"] {
                patch.remove(key);
            }
            let shown = DrawingLayer { opacity: inherit.own_opacity(l.opacity), ..l.clone() };
            symbol_fields(&mut patch.m, &shown, u, &clip);
            patch.changed = true;
        }
        let (json, changed) = patch.done(&["LD"], &self.now);
        (uuid, json, changed)
    }

    /// A piece of sound's record: as read with what changed written over it (an older one, its
    /// volume a channel, written in the current form once its volume changes), or new.
    fn audio_layer(&self, l: &DrawingLayer, a: &AudioUse, d: &Drawing, d_uuid: &str) -> (String, Value, bool) {
        let (ids, kept) = (self.ids, self.kept);
        let uuid = ids.uuid(Kind::Object, l.id);
        let handle = |a: &AudioUse| {
            let kind = self.p.sounds.iter().find(|s| s.id == a.sound).map_or(SoundType::Wav, |s| s.kind);
            json!({"v": 1, "id": ids.uuid(Kind::Object, a.sound), "fT": kind.extension()})
        };
        // a video's own sound names the video (`vC`), not a sound file
        let video = |a: &AudioUse| self.p.sounds.iter().find(|s| s.id == a.sound).and_then(|s| s.video);
        let video_handle = |v: Id| json!({"v": 1, "id": ids.uuid(Kind::Object, v)});
        let Some(Record {
            json: packed,
            snap: Snap::Audio { drawing, name, visible, locked, keyframes, audio: was },
            ..
        }) = kept.records.get(&(Kind::Object, l.id))
        else {
            let mut json = Value::Object(base(
                &uuid,
                Some(d_uuid),
                &l.name,
                (l.visible, l.locked, false),
                Masking::default(),
                &self.now,
            ));
            if let Some(m) = json.as_object_mut() {
                // the volume and offset only where not 0
                m.insert("v".into(), json!(AUDIO_VERSION));
                match video(a) {
                    Some(v) => m.insert("vC".into(), video_handle(v)),
                    None => m.insert("aC".into(), handle(a)),
                };
                if a.volume != 0.0 {
                    m.insert("vo".into(), num(a.volume));
                }
                if a.offset != 0 {
                    m.insert("sO".into(), json!(a.offset));
                }
                if !l.keyframes.channels.is_empty() {
                    m.insert("K".into(), l.keyframes.json());
                }
            }
            return (uuid, json, true);
        };
        let original = &packed.value();
        let mut patch = Patch::of(original);
        if *name != l.name {
            patch.set("Na", json!(l.name));
        }
        if *visible != l.visible {
            patch.set("Vi", json!(l.visible));
        }
        if *locked != l.locked {
            patch.set("Lo", json!(l.locked));
        }
        if *drawing != d.id {
            patch.set("DI", json!(d_uuid));
        }
        if was.sound != a.sound {
            match video(a) {
                Some(v) => {
                    patch.set("vC", video_handle(v));
                    patch.remove("aC");
                }
                None => {
                    patch.set("aC", handle(a));
                    patch.remove("vC");
                }
            }
        }
        if was.offset != a.offset {
            if a.offset == 0 { patch.remove("sO") } else { patch.set("sO", json!(a.offset)) }
        }
        let older = i64_at(original, "v").unwrap_or(AUDIO_VERSION) < AUDIO_VERSION;
        let volume_changed = was.volume != a.volume || *keyframes != l.keyframes;
        if older && volume_changed {
            // to the current form: the volume a number, its keys the layer's
            patch.set("v", json!(AUDIO_VERSION));
            patch.remove("vo");
            patch.remove("K");
            if a.volume != 0.0 {
                patch.set("vo", num(a.volume));
            }
            if !l.keyframes.channels.is_empty() {
                patch.set("K", l.keyframes.json());
            }
        } else if !older {
            if was.volume != a.volume {
                if a.volume == 0.0 { patch.remove("vo") } else { patch.set("vo", num(a.volume)) }
            }
            set_keyframes(&mut patch, keyframes, &l.keyframes);
        }
        let (json, changed) = patch.done(&["LD"], &self.now);
        (uuid, json, changed)
    }

    /// A sound's facts as the file keeps them (`Audio/<id>`): written anew when new or renamed (else
    /// the file read stays).
    fn sound_meta(&self, sound: &Sound) -> Option<Vec<u8>> {
        let uuid = self.ids.uuid(Kind::Object, sound.id);
        let json = match self.kept.records.get(&(Kind::Object, sound.id)) {
            Some(Record { json: packed, snap: Snap::Sound { name }, .. }) => {
                if *name == sound.name {
                    return None;
                }
                let original = &packed.value();
                let mut patch = Patch::of(original);
                patch.set("na", json!(sound.name));
                patch.done(&["lMD"], &self.now).0
            }
            _ => json!({
                "v": 1,
                "lMD": self.now,
                "id": uuid,
                "na": sound.name,
                "fT": sound.kind.extension(),
                "cC": sound.channels,
                "sR": sound.rate,
                "du": sound.duration,
            }),
        };
        serde_json::to_vec(&json).ok()
    }

    /// A video's facts as the file keeps them (`Videos/<id>`, every key always): written anew when
    /// new, renamed, or given the length its record didn't keep (else the file read stays).
    fn video_meta(&self, video: &crate::video::Video) -> Option<Vec<u8>> {
        let uuid = self.ids.uuid(Kind::Object, video.id);
        let json = match self.kept.records.get(&(Kind::Object, video.id)) {
            Some(Record { json: packed, snap: Snap::Video { name, duration }, .. }) => {
                let lengthened = duration.to_bits() != video.duration.to_bits();
                if *name == video.name && !lengthened {
                    return None;
                }
                let original = &packed.value();
                let mut patch = Patch::of(original);
                patch.set("na", json!(video.name));
                if lengthened {
                    patch.set("du", json!(video.duration));
                }
                patch.done(&["lMD"], &self.now).0
            }
            _ => json!({
                "v": VIDEO_VERSION,
                "lMD": self.now,
                "id": uuid,
                "na": video.name,
                "re": {"w": video.width, "h": video.height},
                "fr": f64::from(video.fps),
                "du": video.duration,
            }),
        };
        serde_json::to_vec(&json).ok()
    }

    /// A path layer's record: as read with what changed written over it (an older one written anew
    /// in the current form once anything changed), or new.
    fn path_layer(&self, l: &DrawingLayer, art: &PathArt, d: &Drawing, d_uuid: &str) -> (String, Value, bool) {
        let (ids, kept) = (self.ids, self.kept);
        let uuid = ids.uuid(Kind::Object, l.id);
        let Some(Record {
            json: packed,
            inherit,
            snap:
                Snap::Path {
                    drawing,
                    name,
                    visible,
                    locked,
                    opacity,
                    fill_reference,
                    keyframes,
                    transform,
                    effects,
                    masking,
                    blend,
                    path,
                },
            ..
        }) = kept.records.get(&(Kind::Object, l.id))
        else {
            let mut json = Value::Object(base(
                &uuid,
                Some(d_uuid),
                &l.name,
                (l.visible, l.locked, l.fill_reference),
                l.masking,
                &self.now,
            ));
            if let Some(m) = json.as_object_mut() {
                path_fields(m, l, art, l.opacity);
            }
            self.list_effects(&mut json, &l.effects);
            return (uuid, json, true);
        };
        let original = &packed.value();
        let mut patch = Patch::of(original);
        self.patch_effects(&mut patch, original, effects, &l.effects);
        if *name != l.name {
            patch.set("Na", json!(l.name));
        }
        if *visible != l.visible {
            patch.set("Vi", json!(l.visible));
        }
        if *locked != l.locked {
            patch.set("Lo", json!(l.locked));
        }
        if *fill_reference != l.fill_reference {
            patch.set("Fr", json!(l.fill_reference));
        }
        set_masking(&mut patch, *masking, l.masking);
        if *drawing != d.id {
            patch.set("DI", json!(d_uuid));
        }
        if i64_at(original, "v") != Some(1) {
            set_transform(&mut patch, (transform, keyframes), (&l.transform, &l.keyframes), true);
            set_blend(&mut patch, *blend, l.blend, blending::NORMAL);
            if *opacity != l.opacity {
                let own = inherit.own_opacity(l.opacity);
                if own == 1.0 {
                    patch.remove("op");
                } else {
                    patch.set("op", num(own));
                }
            }
            if path != art {
                for (key, v) in art.fields() {
                    match v {
                        Some(v) => patch.set(key, v),
                        None => patch.remove(key),
                    }
                }
            }
        } else if (transform, keyframes, *opacity, *blend, path)
            != (&l.transform, &l.keyframes, l.opacity, l.blend, art)
        {
            // the older form, its values keyed inline, changes to the current one
            for key in ["op", "bM", "tf", "p", "sC", "sW", "fC", "sT", "eT", "jS", "cS", "sA", "K"] {
                patch.remove(key);
            }
            path_fields(&mut patch.m, l, art, inherit.own_opacity(l.opacity));
            patch.changed = true;
        }
        let (json, changed) = patch.done(&["LD"], &self.now);
        (uuid, json, changed)
    }

    /// A text layer's record: as read with what changed written over it (an older one written anew
    /// in the current form once anything changed), or new.
    fn text_layer(&self, l: &DrawingLayer, art: &TextArt, d: &Drawing, d_uuid: &str) -> (String, Value, bool) {
        let (ids, kept) = (self.ids, self.kept);
        let uuid = ids.uuid(Kind::Object, l.id);
        let Some(Record {
            json: packed,
            inherit,
            snap:
                Snap::Text {
                    drawing,
                    name,
                    visible,
                    locked,
                    opacity,
                    fill_reference,
                    keyframes,
                    transform,
                    effects,
                    masking,
                    blend,
                    text,
                },
            ..
        }) = kept.records.get(&(Kind::Object, l.id))
        else {
            let mut json = Value::Object(base(
                &uuid,
                Some(d_uuid),
                &l.name,
                (l.visible, l.locked, l.fill_reference),
                l.masking,
                &self.now,
            ));
            if let Some(m) = json.as_object_mut() {
                text_fields(m, l, art, l.opacity);
            }
            self.list_effects(&mut json, &l.effects);
            return (uuid, json, true);
        };
        let original = &packed.value();
        let mut patch = Patch::of(original);
        self.patch_effects(&mut patch, original, effects, &l.effects);
        if *name != l.name {
            patch.set("Na", json!(l.name));
        }
        if *visible != l.visible {
            patch.set("Vi", json!(l.visible));
        }
        if *locked != l.locked {
            patch.set("Lo", json!(l.locked));
        }
        if *fill_reference != l.fill_reference {
            patch.set("Fr", json!(l.fill_reference));
        }
        set_masking(&mut patch, *masking, l.masking);
        if *drawing != d.id {
            patch.set("DI", json!(d_uuid));
        }
        if i64_at(original, "v").unwrap_or(TEXT_VERSION) >= TEXT_VERSION {
            set_transform(&mut patch, (transform, keyframes), (&l.transform, &l.keyframes), true);
            set_blend(&mut patch, *blend, l.blend, blending::NORMAL);
            if *opacity != l.opacity {
                let own = inherit.own_opacity(l.opacity);
                if own == 1.0 {
                    patch.remove("op");
                } else {
                    patch.set("op", num(own));
                }
            }
            if text != art {
                for (key, v) in art.fields() {
                    match v {
                        Some(v) => patch.set(key, v),
                        None => patch.remove(key),
                    }
                }
            }
        } else if (transform, keyframes, *opacity, *blend, text)
            != (&l.transform, &l.keyframes, l.opacity, l.blend, art)
        {
            // an older form, its values keyed inline, changes to the current one
            let older = ["op", "bM", "tf", "t", "co", "sC", "sW", "al", "fN", "ty", "wg", "st", "fS", "li", "le"];
            for key in older.into_iter().chain(["eT", "lBM", "lBW", "K"]) {
                patch.remove(key);
            }
            text_fields(&mut patch.m, l, art, inherit.own_opacity(l.opacity));
            patch.changed = true;
        }
        let (json, changed) = patch.done(&["LD"], &self.now);
        (uuid, json, changed)
    }

    fn drawing(
        &mut self,
        row: &AnimationLayer,
        row_uuid: &str,
        d: &Drawing,
        orders: &mut HashMap<Id, (Placed, Placed)>,
    ) -> Result<DrawingOut, Error> {
        let (ids, kept) = (self.ids, self.kept);
        let uuid = ids.uuid(Kind::Object, d.id);
        let mut rows = Vec::new();
        let mut changed = false;
        // its layers and groups, bottom first, each with the groups it is in now and was in
        let paths = self.paths_in(&d.layers, |l| l.id);
        let written: Vec<(&DrawingLayer, &Vec<String>)> =
            d.layers.iter().zip(&paths).rev().filter(|(l, _)| !self.skip.contains(&l.id)).collect();
        let placed_now: Placed = written.iter().map(|(l, p)| (ids.uuid(Kind::Object, l.id), (*p).clone())).collect();
        let record = kept.records.get(&(Kind::Object, d.id));
        let placed_then: Placed = match record.map(|r| &r.snap) {
            Some(Snap::Drawing { layers, .. }) => {
                layers.iter().rev().map(|id| (ids.uuid(Kind::Object, *id), self.path(*id))).collect()
            }
            _ => Vec::new(),
        };
        for (l, path) in written {
            let (l_uuid, mut json, ch, kind) = match &l.vector {
                _ if l.is_group() => {
                    let (u, j, c) =
                        self.group_record(&GroupOf::layer(l), Some(&uuid), path, (&placed_then, &placed_now));
                    (u, j, c, 5)
                }
                _ if l.symbol.is_some() => {
                    let symbol = l.symbol.clone().unwrap_or_else(|| SymbolUse::new(0));
                    let (u, j, c) = self.symbol_layer(l, &symbol, d, &uuid);
                    (u, j, c, 4)
                }
                _ if l.audio.is_some() => {
                    let audio = l.audio.clone().unwrap_or_else(|| AudioUse::new(0));
                    let (u, j, c) = self.audio_layer(l, &audio, d, &uuid);
                    (u, j, c, 9)
                }
                None if l.path.is_some() => {
                    let art = l.path.clone().unwrap_or_default();
                    let (u, j, c) = self.path_layer(l, &art, d, &uuid);
                    (u, j, c, 3)
                }
                None if l.text.is_some() => {
                    let art = l.text.clone().unwrap_or_default();
                    let (u, j, c) = self.text_layer(l, &art, d, &uuid);
                    (u, j, c, 2)
                }
                Some(art) => {
                    let (u, j, c) = self.vector_layer(l, art, d, &uuid);
                    (u, j, c, 1)
                }
                None => {
                    // a layer of no kind yet: a placeholder until something is put on it
                    let (u, j, c) = self.pixel_layer(l, d, &uuid)?;
                    (u, j, c, if l.is_untyped() { 7 } else { 0 })
                }
            };
            changed |= ch;
            if kind != 5 {
                changed |= self.place_in_group(&mut json, l.id, path);
            }
            rows.push(layer_row(&l_uuid, kind, &json));
            let (fx, fx_changed) = self.effect_rows(l.id, &l_uuid, &l.effects);
            changed |= fx_changed;
            rows.extend(fx);
        }
        let json = match record {
            Some(Record { json: packed, snap: Snap::Drawing { row: was, start, length, .. }, .. }) => {
                let original = &packed.value();
                let mut patch = Patch::of(original);
                if (*start, *length) != (d.start, d.length) {
                    patch.set("s", json!(d.start));
                    patch.set("e", json!(d.end()));
                }
                if *was != row.id {
                    patch.set("l", json!(row_uuid));
                }
                if let Some(list) = self.order(original.get("ly"), &[], &placed_then, &placed_now) {
                    patch.set("ly", Value::Array(list));
                }
                let (json, ch) = patch.done(&["lMD"], &self.now);
                changed |= ch;
                json
            }
            _ => {
                changed = true;
                let ly: Vec<Value> = kept::positioned(&placed_now, &[]).into_iter().map(Value::String).collect();
                json!({"v": 3, "id": uuid, "l": row_uuid, "s": d.start, "e": d.end(), "ly": ly, "lMD": self.now})
            }
        };
        orders.insert(d.id, (placed_then, placed_now));
        Ok(DrawingOut { uuid, json, layers: rows, changed })
    }

    fn row(&mut self, row: &AnimationLayer, orders: &mut HashMap<Id, (Placed, Placed)>) -> Result<RowOut, Error> {
        let (ids, kept) = (self.ids, self.kept);
        let uuid = ids.uuid(Kind::Object, row.id);
        let mut out =
            RowOut { uuid: uuid.clone(), json: Value::Null, layers: Vec::new(), drawings: Vec::new(), changed: false };
        let mut placed_now: Placed = Vec::new();
        for d in &row.drawings {
            if self.skip.contains(&d.id) {
                continue;
            }
            let drawn = self.drawing(row, &uuid, d, orders)?;
            out.changed |= drawn.changed;
            out.layers.extend(drawn.layers);
            out.drawings.push(vec![text(&drawn.uuid), blob(&drawn.json)]);
            placed_now.push((drawn.uuid, Vec::new()));
        }
        out.json = match kept.records.get(&(Kind::Object, row.id)) {
            Some(Record {
                json: packed,
                inherit,
                snap:
                    Snap::Row {
                        name,
                        visible,
                        locked,
                        onion,
                        opacity,
                        fill_reference,
                        alpha_lock,
                        drawings,
                        effects,
                        masking,
                        blend,
                        muted,
                        ..
                    },
                ..
            }) => {
                let original = &packed.value();
                let mut patch = Patch::of(original);
                if *name != row.name {
                    patch.set("Na", json!(row.name));
                }
                if *muted != row.muted {
                    patch.set("mu", json!(row.muted));
                }
                if *visible != row.visible {
                    patch.set("Vi", json!(row.visible));
                }
                if *locked != row.locked {
                    patch.set("Lo", json!(row.locked));
                }
                if *fill_reference != row.fill_reference {
                    patch.set("Fr", json!(row.fill_reference));
                }
                if *onion != row.onion_skin {
                    patch.set("oS", json!(row.onion_skin));
                }
                if *alpha_lock != row.alpha_lock {
                    patch.set("aL", json!(row.alpha_lock));
                }
                set_masking(&mut patch, *masking, row.masking);
                set_blend(&mut patch, *blend, row.blend, Blend::PassThrough);
                if *opacity != row.opacity {
                    patch.keyed("op", num(inherit.own_opacity(row.opacity)), false);
                }
                self.patch_effects(&mut patch, original, effects, &row.effects);
                let placed_then: Placed = drawings.iter().map(|id| (ids.uuid(Kind::Object, *id), Vec::new())).collect();
                if let Some(list) = self.order(original.get("dr"), &[], &placed_then, &placed_now) {
                    patch.set("dr", Value::Array(list));
                }
                let (json, ch) = patch.done(&["LD"], &self.now);
                out.changed |= ch;
                json
            }
            _ => {
                out.changed = true;
                let dr: Vec<&String> = placed_now.iter().map(|(u, _)| u).collect();
                let mut json = with(
                    base(&uuid, None, &row.name, (row.visible, row.locked, row.fill_reference), row.masking, &self.now),
                    json!({
                        "v": 3,
                        "iA": row.sound,
                        "mu": row.muted,
                        "op": num(row.opacity),
                        "oS": row.onion_skin,
                        "aL": row.alpha_lock,
                        "dr": dr,
                    }),
                );
                if row.blend != Blend::PassThrough
                    && let Some(m) = json.as_object_mut()
                {
                    m.insert("bM".into(), json!(row.blend.raw()));
                }
                self.list_effects(&mut json, &row.effects);
                json
            }
        };
        let (fx, fx_changed) = self.effect_rows(row.id, &uuid, &row.effects);
        out.changed |= fx_changed;
        out.layers.extend(fx);
        Ok(out)
    }

    fn background(&self, r: &Record, clip: &Clip) -> (Value, bool) {
        let json = r.json.value();
        let mut patch = Patch::of(&json);
        if let Snap::Background { colour, visible, infinite, in_symbols, name, locked, effects, keyframes } = &r.snap {
            let paper = &clip.paper;
            // from version 2 the colour is a plain one; the first record keeps it inline, where
            // more than one key take over `K`'s when read: once its keys change, the inline colour
            // holds the plain one alone
            let v2 = i64_at(&json, "v").unwrap_or(0) >= 2;
            if !v2 && *keyframes != paper.keyframes {
                patch.set("co", constant(rgb(clip.background)));
            } else if *colour != clip.background {
                patch.keyed("co", rgb(clip.background), !v2);
            }
            if *visible != clip.background_visible {
                patch.set("Vi", json!(clip.background_visible));
            }
            if *name != paper.name {
                patch.set("Na", json!(paper.name));
            }
            // kept only while on
            if *locked != paper.locked {
                if paper.locked {
                    patch.set("Lo", json!(true));
                } else {
                    patch.remove("Lo");
                }
            }
            set_keyframes(&mut patch, keyframes, &paper.keyframes);
            self.patch_effects(&mut patch, &json, effects, &paper.effects);
            // kept only while on
            for (key, then, now) in
                [("if", *infinite, clip.background_infinite), ("iS", *in_symbols, clip.background_in_symbols)]
            {
                if then != now {
                    if now {
                        patch.set(key, json!(true));
                    } else {
                        patch.remove(key);
                    }
                }
            }
        }
        patch.done(&["LD"], &self.now)
    }

    /// A scene's database, and whether anything in it changed since it was read.
    /// A clip's database: a scene's on the project's canvas, a symbol's on its own
    /// (`size`).
    fn scene(&mut self, clip: &Clip, size: (u32, u32)) -> Result<(Vec<u8>, bool), Error> {
        let (ids, kept) = (self.ids, self.kept);
        let uuid = ids.uuid(Kind::Object, clip.id);
        let record = kept.records.get(&(Kind::Object, clip.id)).filter(|r| matches!(r.snap, Snap::Clip { .. }));
        let mut changed = record.is_none();
        let mut layer_rows = Vec::new();
        let mut drawing_rows = Vec::new();
        // the paper: the bottom of the order
        let paper = ids.uuid(Kind::Background, clip.id);
        let mut new_paper = false;
        match kept.records.get(&(Kind::Background, clip.id)) {
            Some(r) => {
                let (json, ch) = self.background(r, clip);
                changed |= ch;
                layer_rows.push(layer_row(&paper, r.kind, &json));
            }
            None => {
                let same = matches!(record.map(|r| &r.snap), Some(Snap::Clip { background, background_visible, .. })
                    if *background == clip.background && *background_visible == clip.background_visible)
                    && !clip.background_infinite
                    && !clip.background_in_symbols
                    && clip.paper == crate::project::Paper::default();
                if !same {
                    new_paper = true;
                    changed = true;
                    let mut json = with(
                        base(
                            &paper,
                            None,
                            &clip.paper.name,
                            (clip.background_visible, clip.paper.locked, false),
                            Masking::default(),
                            &self.now,
                        ),
                        paper_record(clip),
                    );
                    self.list_effects(&mut json, &clip.paper.effects);
                    layer_rows.push(layer_row(&paper, 11, &json));
                }
            }
        }
        // the paper's effects, each a record of its own
        let (fx, fx_changed) = self.effect_rows(clip.id, &paper, &clip.paper.effects);
        changed |= fx_changed;
        layer_rows.extend(fx);
        let camera = clip.camera_row().and_then(|i| clip.layers.get(i)).map(|r| r.id);
        // the rows and groups, bottom first (ours are top first), each with the groups it is in
        // now and was in
        let paths = self.paths_in(&clip.layers, |r| r.id);
        let written: Vec<(&AnimationLayer, &Vec<String>)> =
            clip.layers.iter().zip(&paths).rev().filter(|(r, _)| !self.skip.contains(&r.id)).collect();
        let placed_now: Placed = written.iter().map(|(r, p)| (ids.uuid(Kind::Object, r.id), (*p).clone())).collect();
        let placed_then: Placed = match record.map(|r| &r.snap) {
            Some(Snap::Clip { rows, .. }) => {
                rows.iter().rev().map(|id| (ids.uuid(Kind::Object, *id), self.path(*id))).collect()
            }
            _ => Vec::new(),
        };
        let mut orders: HashMap<Id, (Placed, Placed)> = HashMap::new();
        for (row, path) in written {
            if let Some(video) = row.video {
                let (uuid, mut json, ch) = self.video_record(row, video);
                changed |= ch;
                changed |= self.place_in_group(&mut json, row.id, path);
                layer_rows.push(layer_row(&uuid, 12, &json));
                let (fx, fx_changed) = self.effect_rows(row.id, &uuid, &row.effects);
                changed |= fx_changed;
                layer_rows.extend(fx);
                continue;
            }
            if let Some(camera) = &row.camera {
                let (uuid, json, ch) = self.camera_record(row, camera);
                changed |= ch;
                layer_rows.push(layer_row(&uuid, 6, &json));
                let (fx, fx_changed) = self.effect_rows(row.id, &uuid, &row.effects);
                changed |= fx_changed;
                layer_rows.extend(fx);
                continue;
            }
            if let Some(t) = &row.transform_layer {
                let (uuid, mut json, ch) = self.transform_layer_record(row, t);
                changed |= ch;
                changed |= self.place_in_group(&mut json, row.id, path);
                layer_rows.push(layer_row(&uuid, 8, &json));
                let (fx, fx_changed) = self.effect_rows(row.id, &uuid, &row.effects);
                changed |= fx_changed;
                layer_rows.extend(fx);
                continue;
            }
            if row.is_group() {
                let g = GroupOf::row(row);
                let (uuid, json, ch) = self.group_record(&g, None, path, (&placed_then, &placed_now));
                changed |= ch;
                layer_rows.push(layer_row(&uuid, 5, &json));
                let (fx, fx_changed) = self.effect_rows(row.id, &uuid, &row.effects);
                changed |= fx_changed;
                layer_rows.extend(fx);
                continue;
            }
            let mut out = self.row(row, &mut orders)?;
            changed |= out.changed;
            changed |= self.place_in_group(&mut out.json, row.id, path);
            layer_rows.push(layer_row(&out.uuid, 10, &out.json));
            layer_rows.extend(out.layers);
            drawing_rows.extend(out.drawings);
        }
        // the parts we don't show that belong here; a group's children with ours where they are now
        let rows_here: HashSet<Id> =
            clip.layers.iter().map(|r| r.id).filter(|id| self.alive.rows.contains(id)).collect();
        let drawings_here: HashSet<Id> = clip
            .layers
            .iter()
            .flat_map(|r| &r.drawings)
            .map(|d| d.id)
            .filter(|id| self.alive.drawings.contains(id))
            .collect();
        let mut clip_rows = Vec::new();
        for (owner, extra) in &kept.extras {
            let here = match owner {
                Owner::Scene(id) => *id == clip.id,
                Owner::Row(id) => rows_here.contains(id),
                Owner::Drawing(id) => drawings_here.contains(id),
                Owner::Project => false,
            };
            if !here {
                continue;
            }
            match extra {
                Extra::Layer { uuid, kind, json, path } => {
                    let lists = match owner {
                        Owner::Scene(_) => Some((&placed_then, &placed_now)),
                        Owner::Drawing(d) => orders.get(d).map(|(then, now)| (then, now)),
                        _ => None,
                    };
                    let prefix = [path.as_slice(), std::slice::from_ref(uuid)].concat();
                    // (a group's children merged: its value unpacked; else its text as kept)
                    let mut group = (*kind == 5).then(|| json.value());
                    let children = lists
                        .zip(group.as_ref())
                        .and_then(|((then, now), g)| self.order(g.get("ch"), &prefix, then, now));
                    match (children, group.as_mut()) {
                        (Some(children), Some(g)) => {
                            changed = true;
                            if let Some(m) = g.as_object_mut() {
                                m.insert("ch".into(), Value::Array(children));
                            }
                            layer_rows.push(layer_row(uuid, *kind, g));
                        }
                        _ => layer_rows.push(vec![text(uuid), Cell::Int(*kind), Cell::Blob(json.text())]),
                    }
                }
                Extra::Drawing { uuid, json } => drawing_rows.push(vec![text(uuid), Cell::Blob(json.text())]),
                Extra::Row { table, cells } => match table {
                    SceneTable::AnimationClip => clip_rows.push(cells.clone()),
                    SceneTable::Layers => layer_rows.push(cells.clone()),
                    SceneTable::Drawings => drawing_rows.push(cells.clone()),
                },
                Extra::Shared(_) => {}
            }
        }
        // the scene's own record
        let record_json = match record {
            Some(r) => {
                let json = r.json.value();
                let mut patch = Patch::of(&json);
                if let Snap::Clip { name, fps, size: was_size, thumbnail_frame, .. } = &r.snap {
                    // the database form's record
                    if i64_at(&json, "v").is_none_or(|v| v < CLIP_RECORD_VERSION) {
                        patch.settle("v", json!(CLIP_RECORD_VERSION));
                    }
                    if !patch.has("ma") {
                        patch.settle("ma", json!([]));
                    }
                    if !patch.has("tF") {
                        patch.settle("tF", json!(THUMBNAIL_FRAME));
                    }
                    if *name != clip.name {
                        patch.set("na", json!(clip.name));
                    }
                    if *fps != clip.fps {
                        patch.set("fr", json!(clip.fps));
                    }
                    if *thumbnail_frame != clip.thumbnail_frame {
                        patch.set("tF", json!(clip.thumbnail_frame.max(1)));
                    }
                    if *was_size != size {
                        patch.set("re", resolution(size.0, size.1));
                    }
                }
                let mut order = self.order(json.get("lO"), &[], &placed_then, &placed_now);
                if new_paper {
                    let mut list =
                        order.unwrap_or_else(|| json.get("lO").and_then(Value::as_array).cloned().unwrap_or_default());
                    list.insert(0, json!(paper));
                    order = Some(list);
                }
                if let Some(list) = order {
                    patch.set("lO", Value::Array(list));
                }
                // the markers, once they changed
                if let Snap::Clip { markers, .. } = &r.snap
                    && *markers != clip.markers
                {
                    patch.set("ma", Value::Array(clip.markers.iter().map(|m| m.json()).collect()));
                }
                // the hierarchy as read (less what is gone), or ours once it changed
                match &r.snap {
                    Snap::Clip { hierarchy, .. } if *hierarchy != clip.hierarchy => {
                        patch.set("tH", hierarchy_json(clip, ids));
                    }
                    _ => {
                        if let Some(th) = json.get("tH") {
                            patch.set("tH", prune_hierarchy(th, &self.gone));
                        }
                    }
                }
                // the camera: named when it changed from the one read (a camera we didn't read is
                // left named)
                if let Snap::Clip { camera: was, .. } = &r.snap
                    && *was != camera
                {
                    patch.set("cL", camera.map_or(Value::Null, |id| json!(ids.uuid(Kind::Object, id))));
                }
                patch.changed |= changed;
                let (json, ch) = patch.done(&["lMD"], &self.now);
                changed = ch;
                json
            }
            None => {
                let order: Vec<Value> = std::iter::once(json!(paper))
                    .chain(kept::positioned(&placed_now, &[]).into_iter().map(Value::String))
                    .collect();
                json!({
                    "v": CLIP_RECORD_VERSION,
                    "lMD": self.now,
                    "id": uuid,
                    "na": clip.name,
                    "cD": self.created,
                    "re": resolution(size.0, size.1),
                    // a video's clip runs at the video's own rate, whole or not; a clip read
                    // at a rate that isn't whole keeps it
                    "fr": self.p.video_of_clip(clip.id).and_then(|v| self.p.video(v)).map_or_else(|| clip_rate(clip), |v| json!(f64::from(v.fps))),
                    "tH": hierarchy_json(clip, ids),
                    "cL": camera.map_or(Value::Null, |id| json!(ids.uuid(Kind::Object, id))),
                    "lO": order,
                    "tF": clip.thumbnail_frame.max(1),
                    "ma": clip.markers.iter().map(|m| m.json()).collect::<Vec<_>>(),
                })
            }
        };
        let scene_kept = kept.scenes.get(&clip.id);
        let mut meta_i = scene_kept.map(|s| s.meta_i.clone()).unwrap_or_default();
        if !meta_i.iter().any(|r| r.first().and_then(Cell::as_text) == Some("v")) {
            meta_i.insert(0, vec![text("v"), Cell::Int(1)]);
        }
        let mut clip_table = vec![vec![text(&uuid), blob(&record_json)]];
        clip_table.extend(clip_rows);
        let raw: Vec<RawShape> =
            scene_kept.map(|s| s.tables.iter().filter_map(raw_shape).collect()).unwrap_or_default();
        let mut tables = vec![
            NewTable::new("meta_i", &kept::META_I, &[0], meta_i),
            NewTable::new("animationClip", &kept::CLIP_ROW, &[0], clip_table),
            NewTable::new("layers", &kept::LAYERS, &[0], layer_rows),
            NewTable::new("drawings", &kept::DRAWINGS, &[0], drawing_rows),
        ];
        tables.extend(raw.iter().map(RawShape::table));
        Ok((sqlitewrite::write(&tables), changed))
    }

    /// The editor's state as the app writes a new project's: each scene's own (its onion skin
    /// switch, loop, timeline mode and frame width) in a part of its own.
    fn fresh_edit(&self, view: &EditView) -> Value {
        let p = self.p;
        let scene = view.scene.as_ref().map_or(Value::Null, |s| json!(s));
        // the clip open: an animation clip's in the scene's place
        let open = view.clip.as_ref().map_or_else(|| scene.clone(), |c| json!(c));
        let mut per = Vec::new();
        for (uuid, v) in &view.scene_views {
            per.push(json!(uuid));
            per.push(json!({
                "v": 2,
                "dWf": u8::from(v.keyframing),
                "dDD": v.drawing_length.max(1),
                "nDS": u8::from(!v.first_frame_start),
                "oSE": v.onion_enabled,
                "lo": looping(&v.looping),
                "tM": u8::from(v.keyframe_mode),
                "sFW": num(v.frame_width),
                "cTH": v.timeline_height.map_or(Value::Null, num),
            }));
        }
        let mut m = json!({
            "v": 6,
            "cF": view.frame,
            "sC": open,
            "sAL": self.selection(&view.row),
            "sCL": self.selection(&view.layer),
            "sD": self.selection(&view.drawing),
            "oS": onion(&view.onion),
            "pCS": per,
            "exS": export_settings(None, &view.export, p, &scene),
            "ssAL": self.selections(&view.secondary_rows),
            "ssCL": self.selections(&view.secondary_layers),
            "ssAD": self.selections(&view.secondary_drawings),
        });
        // what the app leaves out while it is as a new project has it
        if let Some(m) = m.as_object_mut() {
            if !view.hidden_tracks.is_empty() {
                m.insert("hC".into(), self.tracks(&view.hidden_tracks));
            }
            if !view.open_tracks.is_empty() {
                m.insert("eC".into(), self.tracks(&view.open_tracks));
            }
            if !view.selected_points.is_empty() {
                m.insert("sPC".into(), points(&view.selected_points));
            }
            if view.effect.is_some() {
                m.insert("sE".into(), self.selection(&view.effect));
            }
            if !view.key_rows.is_empty() {
                m.insert("sCG".into(), self.key_rows(&view.key_rows));
            }
            if !view.key_picks.is_empty() {
                m.insert("sKI".into(), self.key_picks(&view.key_picks));
            }
            if !view.magnetic {
                m.insert("mT".into(), json!(false));
            }
            if !view.effects_enabled {
                m.insert("eE".into(), json!(false));
            }
        }
        m
    }

    /// The editor's state over the file's: what changed written in its place (per scene in newer
    /// files), what is gone taken out of its selections and lists.
    fn edit_state(&self, pk: &ProjectKept, view: &EditView, scenes: &[String]) -> Value {
        let (Some(original), Some(then)) = (pk.edit.as_ref(), pk.edit_view.as_ref()) else {
            return self.fresh_edit(view);
        };
        let mut m = original.as_object().cloned().unwrap_or_default();
        if view.frame != then.frame {
            m.insert("cF".into(), json!(view.frame));
        }
        if view.scene != then.scene || view.clip != then.clip {
            // the clip open: an animation clip's in the scene's place
            let open = view.clip.as_ref().or(view.scene.as_ref());
            m.insert("sC".into(), open.map_or(Value::Null, |s| json!(s)));
        }
        if view.row != then.row {
            m.insert("sAL".into(), self.selection(&view.row));
        }
        if view.layer != then.layer {
            m.insert("sCL".into(), self.selection(&view.layer));
        }
        if view.drawing != then.drawing {
            m.insert("sD".into(), self.selection(&view.drawing));
        }
        if view.secondary_rows != then.secondary_rows {
            m.insert("ssAL".into(), self.selections(&view.secondary_rows));
        }
        if view.secondary_layers != then.secondary_layers {
            m.insert("ssCL".into(), self.selections(&view.secondary_layers));
        }
        if view.secondary_drawings != then.secondary_drawings {
            m.insert("ssAD".into(), self.selections(&view.secondary_drawings));
        }
        if view.magnetic != then.magnetic {
            m.insert("mT".into(), json!(view.magnetic));
        }
        if view.effects_enabled != then.effects_enabled {
            m.insert("eE".into(), json!(view.effects_enabled));
        }
        // an unset size is written as the clip's own: rewritten when that changed under it (a
        // cropped canvas, a camera's new picture), or it reads back as a size set to the old one
        let scene = view.scene.as_ref().map_or(Value::Null, |s| json!(s));
        let over = export_settings(m.get("exS"), &view.export, self.p, &scene);
        let size = |x: &Value| x.get("re").map(|r| (i64_at(r, "w"), i64_at(r, "h")));
        let resized = m.get("exS").is_some_and(|was| size(was) != size(&over));
        if view.export != then.export || resized {
            m.insert("exS".into(), over);
        }
        if view.onion != then.onion {
            let over = onion_over(m.get("oS"), &view.onion);
            m.insert("oS".into(), over);
        }
        if view.hidden_tracks != then.hidden_tracks {
            m.insert("hC".into(), self.tracks(&view.hidden_tracks));
        }
        if view.open_tracks != then.open_tracks {
            m.insert("eC".into(), self.tracks(&view.open_tracks));
        }
        if view.selected_points != then.selected_points {
            m.insert("sPC".into(), points(&view.selected_points));
        }
        if view.effect != then.effect {
            m.insert("sE".into(), self.selection(&view.effect));
        }
        if view.key_rows != then.key_rows {
            m.insert("sCG".into(), self.key_rows(&view.key_rows));
        }
        if view.key_picks != then.key_picks {
            m.insert("sKI".into(), self.key_picks(&view.key_picks));
        }
        // each scene's own, where it changed (an older file keeps one for every scene: the open
        // scene's)
        let newer = m.get("v").and_then(int).is_some_and(|v| v >= 5);
        for (uuid, now) in &view.scene_views {
            if !newer && Some(uuid) != view.scene.as_ref() {
                continue;
            }
            let was = then.scene_views.iter().find(|(u, _)| u == uuid).map(|(_, v)| *v);
            if was == Some(*now) {
                continue;
            }
            per_scene(&mut m, Some(uuid), |own| {
                if was.map(|w| w.onion_enabled) != Some(now.onion_enabled) {
                    own.insert("oSE".into(), json!(now.onion_enabled));
                }
                if was.map(|w| w.looping) != Some(now.looping) {
                    let over = looping_over(own.get("lo"), &now.looping);
                    own.insert("lo".into(), over);
                }
                if was.map(|w| w.keyframe_mode) != Some(now.keyframe_mode) {
                    own.insert("tM".into(), json!(u8::from(now.keyframe_mode)));
                }
                if was.map(|w| w.frame_width) != Some(now.frame_width) {
                    own.insert("sFW".into(), num(now.frame_width));
                }
                if was.map(|w| w.timeline_height) != Some(now.timeline_height) {
                    own.insert("cTH".into(), now.timeline_height.map_or(Value::Null, num));
                }
                if was.map(|w| w.keyframing) != Some(now.keyframing) {
                    own.insert("dWf".into(), json!(u8::from(now.keyframing)));
                }
                if was.map(|w| w.drawing_length) != Some(now.drawing_length) {
                    own.insert("dDD".into(), json!(now.drawing_length.max(1)));
                }
                if was.map(|w| w.first_frame_start) != Some(now.first_frame_start) {
                    own.insert("nDS".into(), json!(u8::from(!now.first_frame_start)));
                }
            });
        }
        let gone = &self.gone;
        if !gone.is_empty() {
            for key in ["ssAL", "ssCL", "ssAD", "ssEF", "sCG", "sKI", "sPC", "cAG", "cCG", "sP", "sKF"] {
                if let Some(Value::Array(list)) = m.get(key) {
                    let rest = kept::without(list, gone);
                    m.insert(key.into(), Value::Array(rest));
                }
            }
            for key in ["hP", "eP", "hC", "eC", "pCS"] {
                if let Some(Value::Array(list)) = m.get(key) {
                    let rest = kept::pairs_without(list, gone, false);
                    m.insert(key.into(), Value::Array(rest));
                }
            }
            for key in ["sC", "sAL", "sCL", "sD", "sE"] {
                if m.get(key).and_then(Value::as_str).is_some_and(|s| gone.contains(s)) {
                    m.insert(key.into(), Value::Null);
                }
            }
            if let Some(Value::Object(export)) = m.get_mut("exS")
                && export.get("cI").and_then(Value::as_str).is_some_and(|c| gone.contains(c))
            {
                export.insert("cI".into(), scenes.first().map_or(Value::Null, |s| json!(s)));
            }
        }
        Value::Object(m)
    }

    /// The project record over the file's.
    fn project_record(&self, pk: &ProjectKept, scenes: &[String], clips: &HashSet<String>, minutes: u32) -> Value {
        let p = self.p;
        let mut patch = Patch::of(&pk.record);
        if !patch.has("v") {
            patch.settle("v", json!(1));
        }
        patch.settle("id", json!(self.ids.project));
        if pk.name != p.name || !patch.has("na") {
            patch.set("na", json!(p.name));
        }
        if pk.size != (p.width, p.height) || !patch.has("re") {
            patch.set("re", resolution(p.width, p.height));
        }
        if !patch.has("fr") {
            patch.settle("fr", project_fps(p));
        }
        if !patch.has("cD") {
            patch.settle("cD", json!(self.created));
        }
        patch.settle("oD", json!(self.now));
        if minutes > 0 || patch.has("mO") {
            patch.set("mO", json!(minutes));
        }
        // the clip showing as the project's thumbnail: as it was while there is that clip
        if !patch.m.get("tC").and_then(Value::as_str).is_some_and(|c| clips.contains(c)) {
            patch.settle("tC", scenes.first().map_or(Value::Null, |s| json!(s)));
        }
        Value::Object(patch.m)
    }

    /// The rows of the Library's folders: the UUID, the name, when changed (to the millisecond),
    /// what each holds (a JSON list of UUIDs) and when it was made (`{"cD":…}`, to the second).
    fn folder_rows(&self) -> Vec<Vec<Cell>> {
        let p = self.p;
        let uuid_of = |item: &FolderItem| match item {
            FolderItem::Clip(id) | FolderItem::Folder(id) => {
                p.holds_item(item).then(|| self.ids.uuid(Kind::Object, *id))
            }
            FolderItem::Kept(u) => (!self.gone.contains(u)).then(|| u.clone()),
        };
        p.folders
            .iter()
            .map(|f| {
                let children: Vec<String> = f.children.iter().filter_map(uuid_of).collect();
                vec![
                    text(&self.ids.uuid(Kind::Object, f.id)),
                    text(&f.name),
                    text(&super::json::database_date(f.modified)),
                    blob(&json!(children)),
                    blob(&json!({"cD": date(f.created)})),
                ]
            })
            .collect()
    }

    fn folders_table(&self) -> NewTable<'static> {
        NewTable { sql: Some(kept::FOLDERS_SQL), ..NewTable::new("folders", &kept::FOLDERS, &[0], self.folder_rows()) }
    }

    fn fresh_data(
        &self,
        view: &EditView,
        scenes: &[String],
        symbols: &[String],
        shared: Vec<Vec<Cell>>,
        minutes: u32,
    ) -> Vec<u8> {
        let p = self.p;
        let fps = project_fps(p);
        let mut record = json!({
            "v": 1,
            "id": self.ids.project,
            "na": p.name,
            "re": resolution(p.width, p.height),
            "fr": fps,
            "cD": self.created,
            "oD": self.now,
            "tC": scenes.first(),
        });
        if minutes > 0
            && let Some(m) = record.as_object_mut()
        {
            m.insert("mO".into(), json!(minutes));
        }
        sqlitewrite::write(&[
            NewTable::new(
                "meta_i",
                &kept::META_I,
                &[0],
                vec![vec![text("v"), Cell::Int(1)], vec![text("sv"), Cell::Int(2)]],
            ),
            NewTable::new(
                "meta_d",
                &kept::META_D,
                &[0],
                [
                    vec![text("me"), blob(&record)],
                    vec![text("eS"), blob(&self.fresh_edit(view))],
                    vec![text("oR"), blob(&no_others())],
                ]
                .into_iter()
                .chain(p.guides.as_ref().map(|g| vec![text("gS"), blob(&g.json())]))
                .chain(super::read::plugin_data_json(p).map(|d| vec![text("pD"), blob(&d)]))
                .collect(),
            ),
            NewTable::new(
                "scenes",
                &kept::SCENES,
                &[0],
                scenes.iter().enumerate().map(|(i, s)| vec![text(s), Cell::Int(i as i64)]).collect(),
            ),
            NewTable::new(
                "res_anim_clips",
                &kept::CLIPS,
                &[0],
                scenes.iter().chain(symbols).map(|s| vec![text(s)]).collect(),
            ),
            NewTable::new("res_video_clips", &kept::CLIPS, &[0], self.video_rows(&[])),
            NewTable::new("res_audio_clips", &kept::AUDIO, &[0], self.sound_rows(&[])),
            NewTable::new("res_shared_textures", &kept::SHARED, &[0, 1], shared),
            NewTable::new("res_shared_owners", &kept::OWNERS, &[0, 1], Vec::new()),
            self.folders_table(),
        ])
    }

    /// The rows of `res_video_clips`: those `listed` but for the videos deleted, then a row for
    /// each new video.
    fn video_rows(&self, listed: &[Vec<Cell>]) -> Vec<Vec<Cell>> {
        let mut rows: Vec<Vec<Cell>> = listed
            .iter()
            .filter(|r| !r.first().and_then(Cell::as_text).is_some_and(|id| self.gone.contains(id)))
            .cloned()
            .collect();
        for video in &self.p.videos {
            let uuid = self.ids.uuid(Kind::Object, video.id);
            if !rows.iter().any(|r| r.first().and_then(Cell::as_text) == Some(uuid.as_str())) {
                rows.push(vec![text(&uuid)]);
            }
        }
        rows
    }

    /// The rows of `res_audio_clips`: those `listed` but for the sounds deleted, then a row for
    /// each new sound (its kind's name in the second column).
    fn sound_rows(&self, listed: &[Vec<Cell>]) -> Vec<Vec<Cell>> {
        let mut rows: Vec<Vec<Cell>> = listed
            .iter()
            .filter(|r| !r.first().and_then(Cell::as_text).is_some_and(|id| self.gone.contains(id)))
            .cloned()
            .collect();
        for sound in self.p.sounds.iter().filter(|s| s.video.is_none()) {
            let uuid = self.ids.uuid(Kind::Object, sound.id);
            if !rows.iter().any(|r| r.first().and_then(Cell::as_text) == Some(uuid.as_str())) {
                rows.push(vec![text(&uuid), text(sound.kind.extension())]);
            }
        }
        rows
    }

    /// The project database.
    fn data(&mut self, state: &EditState, scenes: &[String], symbols: &[String]) -> Vec<u8> {
        let (p, kept) = (self.p, self.kept);
        let view = kept::edit_view(p, state, scenes);
        // the pictures: ours, then those of the parts kept that are still here
        let mut shared = std::mem::take(&mut self.shared);
        for (owner, extra) in &kept.extras {
            if let Extra::Shared(cells) = extra
                && self.alive.has(*owner)
            {
                shared.push(cells.clone());
                if let Some(t) = cells.get(2).and_then(Cell::as_text) {
                    self.keep_texture(t);
                }
            }
        }
        let Some(pk) = kept.project.as_ref() else {
            return self.fresh_data(&view, scenes, symbols, shared, state.minutes_open);
        };
        // every clip: our scenes, and those listed we don't read (symbols' own, scenes not read)
        let mut clips: Vec<Vec<Cell>> = pk
            .anim_clips
            .iter()
            .filter(|r| !r.first().and_then(Cell::as_text).is_some_and(|id| self.gone.contains(id)))
            .cloned()
            .collect();
        for s in scenes.iter().chain(symbols) {
            if !clips.iter().any(|r| r.first().and_then(Cell::as_text) == Some(s.as_str())) {
                clips.push(vec![text(s)]);
            }
        }
        let clip_ids: HashSet<String> =
            clips.iter().filter_map(|r| r.first().and_then(Cell::as_text)).map(str::to_owned).collect();
        let record = self.project_record(pk, scenes, &clip_ids, state.minutes_open);
        let edit = self.edit_state(pk, &view, scenes);
        let mut meta_d = Vec::new();
        let (mut has_record, mut has_edit, mut has_others, mut has_guides) = (false, false, false, false);
        let mut has_plugin_data = false;
        for entry in &pk.meta_d {
            match entry {
                MetaD::Record => {
                    has_record = true;
                    meta_d.push(vec![text("me"), blob(&record)]);
                }
                MetaD::Edit => {
                    has_edit = true;
                    meta_d.push(vec![text("eS"), blob(&edit)]);
                }
                MetaD::Guides(cells, read) => {
                    if let Some(g) = &p.guides {
                        has_guides = true;
                        let unchanged = read.as_deref() == Some(g);
                        meta_d.push(if unchanged { cells.clone() } else { vec![text("gS"), blob(&g.json())] });
                    }
                }
                MetaD::PluginData => {
                    if let Some(d) = super::read::plugin_data_json(p).filter(|_| !has_plugin_data) {
                        has_plugin_data = true;
                        meta_d.push(vec![text("pD"), blob(&d)]);
                    }
                }
                MetaD::Raw(cells) => {
                    has_others |= cells.first().and_then(Cell::as_text) == Some("oR");
                    meta_d.push(cells.clone());
                }
            }
        }
        if !has_record {
            meta_d.insert(0, vec![text("me"), blob(&record)]);
        }
        if !has_edit {
            meta_d.push(vec![text("eS"), blob(&edit)]);
        }
        if !has_others {
            meta_d.push(vec![text("oR"), blob(&no_others())]);
        }
        if let Some(g) = p.guides.as_ref().filter(|_| !has_guides) {
            meta_d.push(vec![text("gS"), blob(&g.json())]);
        }
        if let Some(d) = super::read::plugin_data_json(p).filter(|_| !has_plugin_data) {
            meta_d.push(vec![text("pD"), blob(&d)]);
        }
        let mut meta_i = pk.meta_i.clone();
        for (key, value) in [("v", 1), ("sv", 2)] {
            if !meta_i.iter().any(|r| r.first().and_then(Cell::as_text) == Some(key)) {
                meta_i.push(vec![text(key), Cell::Int(value)]);
            }
        }
        // the scenes: ours as they are now, those we couldn't read where they were
        let listed: Vec<Value> = pk.scenes.iter().map(|s| json!(s)).collect();
        let read: HashSet<&str> = pk.scenes_read.iter().map(String::as_str).collect();
        let order = kept::merge(&listed, &pk.scenes_read, scenes, &|u| read.contains(u)).unwrap_or(listed);
        let scene_rows: Vec<Vec<Cell>> = order
            .iter()
            .filter_map(Value::as_str)
            .enumerate()
            .map(|(i, s)| vec![text(s), Cell::Int(i as i64)])
            .collect();
        // the owner lists of pictures, for owners still holding them
        let cell = |r: &[Cell], at: usize| r.get(at).cloned();
        let held: HashSet<String> = shared
            .iter()
            .map(|r| format!("{:?}{:?}{:?}", cell(r, 0), cell(r, 1).and_then(|c| c.as_int()), cell(r, 2)))
            .collect();
        let owners: Vec<Vec<Cell>> = pk
            .owners
            .iter()
            .filter(|r| {
                held.contains(&format!("{:?}{:?}{:?}", cell(r, 0), cell(r, 1).and_then(|c| c.as_int()), cell(r, 2)))
            })
            .cloned()
            .collect();
        let raw: Vec<RawShape> = pk.tables.iter().filter_map(raw_shape).collect();
        let (videos, sounds) = (self.video_rows(&pk.video_clips), self.sound_rows(&pk.audio_clips));
        // what the database names, for Clean Up: its rows' UUIDs and the pictures they hold
        for (rows, at) in [(&scene_rows, 0), (&clips, 0), (&videos, 0), (&sounds, 0), (&shared, 2)] {
            self.listed.extend(rows.iter().filter_map(|r| r.get(at).and_then(Cell::as_text)).map(str::to_owned));
        }
        let mut tables = vec![
            NewTable::new("meta_i", &kept::META_I, &[0], meta_i),
            NewTable::new("meta_d", &kept::META_D, &[0], meta_d),
            NewTable::new("scenes", &kept::SCENES, &[0], scene_rows),
            NewTable::new("res_anim_clips", &kept::CLIPS, &[0], clips),
            NewTable::new("res_video_clips", &kept::CLIPS, &[0], videos),
            NewTable::new("res_audio_clips", &kept::AUDIO, &[0], sounds),
            NewTable::new("res_shared_textures", &kept::SHARED, &[0, 1], shared),
            NewTable::new("res_shared_owners", &kept::OWNERS, &[0, 1], owners),
            self.folders_table(),
        ];
        tables.extend(raw.iter().map(RawShape::table));
        sqlitewrite::write(&tables)
    }

    /// The UUID of the scene whose picture stands for the project on the projects screen (as
    /// [`super::read::summary`] finds it).
    fn cover(&self, scenes: &[String]) -> Option<String> {
        let kept = self.kept.project.as_ref().and_then(|pk| str_at(&pk.record, "tC"));
        kept.and_then(|c| scenes.iter().find(|s| *s == c)).or_else(|| scenes.first()).cloned()
    }

    /// Puts the project file together; the kept files it left out (Clean Up), by their paths.
    fn run(mut self, state: &EditState, unix_seconds: i64) -> Result<(Prepared, Vec<String>, Thumbnails), Error> {
        let (p, ids, kept) = (self.p, self.ids, self.kept);
        let scenes: Vec<String> = p.scenes.iter().map(|c| ids.uuid(Kind::Object, c.id)).collect();
        let (tw, th) = thumbnail_size(p.width, p.height);
        let pk = kept.project.as_ref();
        // every file but `data` by its path in the project folder (folders without contents), and
        // whether it was made here (else its bytes are the project's own, or the saves' before)
        let mut files: BTreeMap<String, Option<FileBytes>> = BTreeMap::new();
        let made = |bytes: Vec<u8>| Some((Arc::new(bytes), true));
        let mut owed = 0;
        let symbols: Vec<String> = p.symbols.iter().map(|s| ids.uuid(Kind::Object, s.clip.id)).collect();
        let clips = p
            .scenes
            .iter()
            .map(|c| (c, None, (p.width, p.height)))
            .chain(p.symbols.iter().map(|s| (&*s.clip, Some(&s.clip), (s.width, s.height))));
        let before = self.packs.map(|packs| &packs.thumbnails);
        let cover = self.cover(&scenes);
        let of = (scenes.len() + symbols.len()).max(1) as f32;
        for (i, ((clip, shared, size), uuid)) in clips.zip(scenes.iter().chain(&symbols)).enumerate() {
            let may_draw = self.draw.is_none_or(|draw| draw(i as f32 / of));
            let (db, changed) = self.scene(clip, size)?;
            files.insert(format!("Animations/{uuid}.tsanim"), made(db));
            // a clip saved unchanged keeps its thumbnail; one changed since the file was read
            // keeps the one the save before wrote while it shows the same (drawn on the
            // processor, a thumbnail takes a phone a second: a pack of clips taken in held each
            // save for minutes)
            let png = match pk.and_then(|pk| pk.thumbnails.get(uuid)).filter(|_| !changed) {
                Some(png) => Arc::clone(png),
                None => match before.and_then(|b| b.current(uuid, p, clip, shared, size)) {
                    Some(t) => {
                        self.thumbnails.keep(uuid, Arc::clone(t));
                        Arc::clone(t.png())
                    }
                    // (left out, never the old one kept: read back, that would pass for the clip's)
                    None if !may_draw && cover.as_ref() != Some(uuid) => {
                        owed += 1;
                        continue;
                    }
                    None => {
                        let (tw, th) = if shared.is_some() { thumbnail_size(size.0, size.1) } else { (tw, th) };
                        let frame = clip.thumbnail_frame.max(1);
                        let shown = p.with_symbols_at(clip, frame, size);
                        let png = png::encode(tw, th, &render_frame_on(&shown, &p.file, size, frame, tw, th))
                            .unwrap_or_default();
                        Arc::clone(self.thumbnails.drew(uuid, p, clip, shared, size, png).png())
                    }
                },
            };
            files.insert(format!("Thumbnails/{uuid}.png"), Some((png, false)));
        }
        let data = self.data(state, &scenes, &symbols);
        for (uuid, bytes) in std::mem::take(&mut self.textures) {
            files.insert(format!("Textures/{uuid}"), Some((bytes, false)));
        }
        for sound in p.sounds.iter().filter(|s| s.video.is_none()) {
            let uuid = ids.uuid(Kind::Object, sound.id);
            files.insert(format!("Audio/{uuid}.{}", sound.kind.extension()), Some((Arc::clone(&sound.bytes), false)));
            if let Some(meta) = self.sound_meta(sound) {
                files.insert(format!("Audio/{uuid}"), made(meta));
            }
        }
        for video in &p.videos {
            let uuid = ids.uuid(Kind::Object, video.id);
            files.insert(format!("Videos/{uuid}.mov"), Some((Arc::clone(&video.bytes), false)));
            if let Some(meta) = self.video_meta(video) {
                files.insert(format!("Videos/{uuid}"), made(meta));
            }
        }
        if let Some(pk) = pk {
            for (uuid, clip) in &pk.legacy_clips {
                files.entry(format!("Animations/{uuid}.tsanim")).or_insert_with(|| made(legacy_database(uuid, clip)));
            }
            for (path, bytes) in &pk.files {
                // a deleted sound's or video's facts go with it
                let resource = path.strip_prefix("Audio/").or_else(|| path.strip_prefix("Videos/"));
                if resource.is_some_and(|id| self.gone.contains(id)) {
                    continue;
                }
                // Clean Up: pictures, movies, sounds and clips the database doesn't name, and
                // their thumbnails
                if self.clean
                    && !files.contains_key(path)
                    && resource_uuid(path)
                        .is_some_and(|uuid| !self.listed.contains(uuid) && !self.textures.contains_key(uuid))
                {
                    self.dropped.push(path.clone());
                    continue;
                }
                files.entry(path.clone()).or_insert_with(|| Some((Arc::clone(bytes), false)));
            }
            for dir in &pk.folders {
                files.entry(format!("{dir}/")).or_insert(None);
            }
        }
        for dir in ["Animations/", "Textures/", "Thumbnails/", "Audio/", "Videos/"] {
            files.entry(dir.to_owned()).or_insert(None);
        }
        // each file's folders; nothing both a file and a folder, nothing where `data` goes
        let paths: Vec<String> = files.keys().filter(|k| !k.ends_with('/')).cloned().collect();
        for path in &paths {
            for (i, _) in path.match_indices('/') {
                if let Some(dir) = path.get(..=i) {
                    files.entry(dir.to_owned()).or_insert(None);
                }
            }
        }
        files.retain(|k, _| k != "data" && !k.starts_with("data/"));
        let folders: HashSet<String> = files.keys().filter_map(|k| k.strip_suffix('/')).map(str::to_owned).collect();
        files.retain(|k, v| v.is_none() || !folders.contains(k.as_str()));
        // the folder is named after the project
        let folder = if is_plain(&ids.project) { ids.project.clone() } else { random_uuid() };
        let mut out = Prepared::new(folder, unix_seconds);
        out.owed = owed;
        out.file("data".to_owned(), Arc::new(data), true);
        for (path, content) in files {
            match content {
                None => out.folder(path.trim_end_matches('/').to_owned()),
                Some((bytes, made)) => out.file(path, bytes, made),
            }
        }
        Ok((out, self.dropped, self.thumbnails))
    }
}

/// The project's frame rate: its first scene's, else (a part of a project, with no scene) its
/// first clip's.
fn project_fps(p: &Project) -> Value {
    p.scenes
        .first()
        .or_else(|| p.symbols.first().map(|s| &*s.clip))
        .map_or(json!(crate::project::DEFAULT_FPS), clip_rate)
}

/// A clip's `fr`: its rate, whole as a whole number, else as it is.
fn clip_rate(c: &crate::project::Clip) -> Value {
    if c.exact_fps.is_some() && c.rate() != f64::from(c.fps) { json!(c.rate()) } else { json!(c.fps) }
}

/// A scene's thumbnail size: its canvas fitted into [`THUMBNAIL`] square.
pub fn thumbnail_size(width: u32, height: u32) -> (u32, u32) {
    let (w, h) = (u64::from(width.max(1)), u64::from(height.max(1)));
    let t = u64::from(THUMBNAIL);
    if w >= h { (THUMBNAIL, (t * h / w).max(1) as u32) } else { ((t * w / h).max(1) as u32, THUMBNAIL) }
}

/// Frame `frame` of `clip` as straight RGBA, `out_w` × `out_h` pixels: the paper (when it shows)
/// under each showing row's drawing (masks laid as they show), each output pixel the average of
/// samples of the canvas under it.
pub fn render_frame(p: &Project, clip: &Clip, frame: u32, out_w: u32, out_h: u32) -> Vec<u8> {
    let shown = p.with_symbols_at(clip, frame, (p.width, p.height));
    render_frame_on(&shown, &p.file, (p.width, p.height), frame, out_w, out_h)
}

/// As [`render_frame`], for a clip on a canvas of `canvas` pixels. A scene with a camera shows
/// what the camera frames, scaled to fill the picture (cut at its sides where their shapes differ).
pub(super) fn render_frame_on(
    clip: &Clip,
    ids: &FileIds,
    canvas: (u32, u32),
    frame: u32,
    out_w: u32,
    out_h: u32,
) -> Vec<u8> {
    let (ow, oh) = (out_w.max(1) as f32, out_h.max(1) as f32);
    // the map from the picture's pixels to the canvas
    let to_canvas = match clip.camera_at(frame) {
        Some((c, m)) => {
            let (cw, chh) = (c.width.max(1) as f32, c.height.max(1) as f32);
            let fill = (ow / cw).max(oh / chh);
            let (dx, dy) = ((ow - cw * fill) / 2.0, (oh - chh * fill) / 2.0);
            let inv = 1.0 / fill;
            let m = Affine { a: inv, b: 0.0, c: 0.0, d: inv, e: -dx * inv, f: -dy * inv }.then(m);
            (m, m.scale_factor())
        }
        None => {
            let (sx, sy) = (canvas.0.max(1) as f32 / ow, canvas.1.max(1) as f32 / oh);
            (Affine { a: sx, b: 0.0, c: 0.0, d: sy, e: 0.0, f: 0.0 }, sx.max(sy))
        }
    };
    let (to_canvas, step) = to_canvas;
    let n = step.ceil().clamp(1.0, 4.0) as u32;
    // bottom first: each showing drawing's showing layers (or what their effects make), at their
    // strength, masks laid out
    let mut fx = crate::effects::EffectCache::default();
    fx.update(clip, frame, crate::effects::render::cap(crate::effects::render::DEFAULT_QUALITY), ids);
    let laid = crate::layered::frame_stack(clip, frame, Some(&fx), true);
    // each picture's tiles taken once, here: every point is looked up through every layer, and a
    // packed picture read point by point among more than a few others finds its tiles again at
    // each read (a scene of many pictures held up each save on a slow phone)
    let ready: Vec<(&crate::raster::Raster, crate::raster::Raster, Option<crate::nested::Nested>)> = laid
        .iter()
        .flat_map(crate::layered::Layered::leaves)
        .map(|&(pixels, _, _, _, nested)| {
            let (copy, nested) = crate::nested::for_lookups(pixels, nested);
            (pixels, copy, nested)
        })
        .collect();
    let mut next = ready.iter();
    // each picture with where it has anything, in its own pixels: it isn't looked up past that
    let stack: Vec<crate::layered::Layered<(crate::layered::Placed<'_>, IRect)>> = laid
        .iter()
        .map(|l| {
            l.map(&mut |&(pixels, strength, back, mode, nested)| {
                let placed = match next.next() {
                    Some((was, copy, ready)) if std::ptr::eq(*was, pixels) => {
                        (copy, strength, back, mode, ready.as_ref())
                    }
                    _ => (pixels, strength, back, mode, nested),
                };
                let laid_out = placed.4.filter(|n| placed.0.is_undrawn() && n.effects.is_empty());
                (placed, laid_out.map_or_else(|| placed.0.known_bounds(), |n| n.area))
            })
        })
        .collect();
    // the box on the canvas past which none of them shows anything (none told: anywhere, as a shown
    // base whose run is kept where it doesn't cover lays its black there)
    fn everywhere<T>(list: &[crate::layered::Layered<T>]) -> bool {
        use crate::layered::Layered as L;
        list.iter().any(|l| match l {
            L::One(_) => false,
            L::Masked { show_base: true, inverted: true, .. } => true,
            L::Masked { base, members, .. } => everywhere(base) || everywhere(members),
            L::Group { items, .. } => everywhere(items),
        })
    }
    let shown = stack
        .iter()
        .flat_map(crate::layered::Layered::leaves)
        .try_fold(IRect::EMPTY, |all, ((_, _, back, _, _), own)| {
            let there = back.map_or(Some(Affine::IDENTITY), |m| m.inverse())?;
            let b = crate::transform::mapped_bounds(there, *own);
            Some(if b.is_empty() { all } else { all.union(IRect::new(b.x0 - 1, b.y0 - 1, b.x1 + 1, b.y1 + 1)) })
        })
        .filter(|_| !everywhere(&stack))
        .map(|b| [b.x0, b.y0, b.x1, b.y1].map(|v| v as f32));
    let colour_at =
        |under: [f32; 4], at: Vec2, stack: &[crate::layered::Layered<(crate::layered::Placed<'_>, IRect)>]| {
            crate::layered::colour_over(under, stack, &|&((pixels, strength, back, mode, nested), own)| {
                let q = back.map_or(at, |m| m.apply(at));
                let inside = q.x >= own.x0 as f32 && q.y >= own.y0 as f32 && q.x < own.x1 as f32 && q.y < own.y1 as f32;
                if !inside {
                    return ([0.0; 4], mode);
                }
                (crate::nested::colour_under(pixels, nested, back, at.x, at.y).map(|v| v * strength), mode)
            })
        };
    let paper = clip.background_visible.then(|| clip.paper_colour_at(frame).clamped());
    let (w, h) = (out_w as usize, out_h as usize);
    let pixel_of =
        |x: usize, y: usize, stack: &[crate::layered::Layered<(crate::layered::Placed<'_>, IRect)>]| -> [u8; 4] {
            let (x, y) = (x as f32, y as f32);
            let mut sum = [0.0f32; 4];
            for j in 0..n {
                for k in 0..n {
                    let at =
                        to_canvas.apply(Vec2::new(x + (k as f32 + 0.5) / n as f32, y + (j as f32 + 0.5) / n as f32));
                    let under = paper.map_or([0.0; 4], |p| [p.r, p.g, p.b, 1.0]);
                    let c = colour_at(under, at, stack);
                    for (a, c) in sum.iter_mut().zip(c) {
                        *a += c;
                    }
                }
            }
            let count = (n * n) as f32;
            let a = sum[3] / count;
            // straight alpha, as PNG keeps it
            let mut px = [0u8; 4];
            for (p, v) in px.iter_mut().zip(sum) {
                let v = v / count;
                let straight = if a > 0.0 { v / a } else { 0.0 };
                *p = (straight * 255.0).round().clamp(0.0, 255.0) as u8;
            }
            px[3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
            px
        };
    // what a pixel past everything shows: the paper, or nothing
    let bare = pixel_of(0, 0, &[]);
    let pixel = |x: usize, y: usize| -> [u8; 4] {
        if let Some([x0, y0, x1, y1]) = shown {
            let corner = |dx: usize, dy: usize| to_canvas.apply(Vec2::new((x + dx) as f32, (y + dy) as f32));
            let c = [corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1)];
            let past = |f: &dyn Fn(&Vec2) -> bool| c.iter().all(f);
            if past(&|p| p.x < x0) || past(&|p| p.y < y0) || past(&|p| p.x > x1) || past(&|p| p.y > y1) {
                return bare;
            }
        }
        pixel_of(x, y, &stack)
    };
    // the rows side by side: this thread and up to seven more each take the next row not taken
    let next_row = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        let mut rows = Vec::new();
        loop {
            let y = next_row.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if y >= h {
                return rows;
            }
            rows.push((y, (0..w).flat_map(|x| pixel(x, y)).collect::<Vec<u8>>()));
        }
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 8).min(h.max(1));
    let rows: Vec<(usize, Vec<u8>)> = std::thread::scope(|scope| {
        // (a thread the system refuses leaves its rows to the others)
        let helpers: Vec<_> =
            (1..threads).filter_map(|_| std::thread::Builder::new().spawn_scoped(scope, work).ok()).collect();
        let mut rows = work();
        for helper in helpers {
            rows.extend(helper.join().unwrap_or_default());
        }
        rows
    });
    let mut out = vec![0u8; w * h * 4];
    for (y, row) in rows {
        if let Some(to) = out.get_mut(y * w * 4..(y + 1) * w * 4) {
            to.copy_from_slice(&row);
        }
    }
    out
}

/// Writes the project file.
pub(super) fn project(p: &Project, state: &EditState, unix_seconds: i64) -> Result<Vec<u8>, Error> {
    Writer::new(p, unix_seconds).run(state, unix_seconds).map(|(file, _, _)| file.to_vec())
}

/// As [`project`], with the pictures packed by `packs` (made by [`Packs::for_project`]) and the
/// thumbnails it holds that still show their clips as they are; also every thumbnail written that
/// wasn't the file's own (drawn here or taken from `packs`), for the next save. `draw`: see
/// [`super::prepare`].
pub(super) fn project_with(
    p: &Project,
    state: &EditState,
    unix_seconds: i64,
    packs: &Packs,
    draw: &dyn Fn(f32) -> bool,
) -> Result<(Prepared, Thumbnails), Error> {
    let mut w = Writer::new(p, unix_seconds);
    w.packs = Some(packs);
    w.draw = Some(draw);
    w.run(state, unix_seconds).map(|(file, _, thumbnails)| (file, thumbnails))
}

/// As [`project`], leaving out the files kept from the file read that nothing in the project names
/// any more; also the paths of those left out.
pub(super) fn project_cleaned(
    p: &Project,
    state: &EditState,
    unix_seconds: i64,
) -> Result<(Vec<u8>, Vec<String>), Error> {
    let mut w = Writer::new(p, unix_seconds);
    w.clean = true;
    w.run(state, unix_seconds).map(|(file, dropped, _)| (file.to_vec(), dropped))
}
