//! Smart Bones: a bone's turn drives poses of the drawing.
//!
//! - **Poses** (the editor's menu, Smart Bones): pick a bone of the selected layer's rig (or its
//!   row's), turn it, then change what it should drive, and add a pose at that angle. A pose keeps
//!   what was changed as moves from where things rest:
//!   - the points of the Mesh effects of the rig's layer, its row and the layers of its drawing
//!     (painted and vector layers bend through a mesh);
//!   - the points of path layers there, with their handles (moved directly, by their own keys);
//!   - for the layers and rows the bone drives (picked on the panel): their position, rotation,
//!     scale and opacity, and for a symbol layer the frame of its clip it shows (mouth shapes, say),
//!     which switches as the bone reaches the pose rather than blending.
//!
//!   Poses are listed by name and angle; each can be renamed (from a list of names), given a curve
//!   to ease in by, updated from the drawing, deleted, or shown by turning the bone to it.
//! - **Dials**: a bone made a dial bends nothing itself (its strength 0) and only drives its poses,
//!   a control to turn; turned back into a bone, its strength comes back.
//! - **Driving**: whenever the rig's keys, a pose or what the poses rest on (a mesh's or path's
//!   points, a driven layer's own values, where a drawing starts) change, the driven keys are
//!   written again across the frames the rig is keyed over, from the poses either side of the
//!   bone's angle at each frame, as part of the same undo step.
//! - **Several smart bones, and the order things happen in**, at each frame:
//!   1. each bone's turn is read as the rig shows it, after its keys, limits and IK;
//!   2. each smart bone's poses are blended by its own turn, into how far it moves each thing;
//!   3. the moves of all the smart bones on the same things are added, in the order the bones were
//!      made smart (adding, the order changes nothing; of frames shown, the last bone's wins);
//!   4. the sum is written into the keys: a mesh's and a path's points where they rest before the
//!      bones bend the layer, so the bones' skinning then carries the posed points.
//!
//!   A pose is taken as the drawing shows less what the other smart bones move there, so it holds
//!   what this bone alone adds.
//!
//! Everything it keeps is kept in the project itself, so a project brings its smart bones with it.

mod pose;

use std::collections::{BTreeMap, BTreeSet};

use pose::{
    Driven, Ease, Keys, LayerMoves, MeshId, MeshMoves, PathMoves, Pose, Posed, SmartBone, combine, moves, placed,
};
use serde::{Deserialize, Serialize};
use tooncraft_plugin::serde_json::{self, Value, json};
use tooncraft_plugin::{Id, Plugin, Result, call, commands, document, events, layers, ui};

/// The panel's id.
const PANEL: &str = "smart-bones";
/// The project's smart bones, under this key of what the plugin keeps in it.
const BONES_KEY: &str = "bones";
/// What was last written into the meshes' keys, under this key.
const BAKED_KEY: &str = "baked";
/// The least turn (radians, about half a degree) a pose is kept at; two poses nearer than it are one.
const LEAST_TURN: f32 = 0.009;
/// The least move (pixels) a pose keeps for a point or a position.
const LEAST_MOVE: f32 = 0.01;
/// The least change a pose keeps in a rotation (radians), a scale or an opacity.
const LEAST_CHANGE: f32 = 1e-4;
/// The channels of a driven layer a pose holds moves of, beside the frame it shows.
const MOVED: [&str; 6] = ["x", "y", "rot", "sX", "sY", "op"];
/// A symbol layer's Time channel: the frame of its clip it shows.
const TIME: &str = "ti";
/// The most frames written in one go.
const MOST_FRAMES: i64 = 20_000;

/// The names a pose can have.
const NAMES: [&str; 16] = [
    "Up",
    "Down",
    "Left",
    "Right",
    "Forward",
    "Back",
    "Bent",
    "Straight",
    "Open",
    "Closed",
    "Raised",
    "Lowered",
    "Twisted",
    "Stretched",
    "Squashed",
    "Pose",
];

/// What was last written: the fingerprint of what it was written from, each mesh's points keyed,
/// each layer's own channels keyed, and the frames (as their keys count them) they were keyed over.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Baked {
    print: String,
    meshes: Vec<BakedMesh>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    layers: Vec<BakedKeys>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct BakedKeys {
    #[serde(with = "pose::marked")]
    layer: u64,
    channels: Vec<String>,
    from: i64,
    to: i64,
}

/// A layer's or row's own keys as `layers.keys` gives them.
#[derive(Clone, Debug, Default, Deserialize)]
struct LayerKeys {
    #[serde(default)]
    keys: Value,
    #[serde(default)]
    start: i64,
    #[serde(default)]
    length: Option<i64>,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    plain: BTreeMap<String, f64>,
    #[serde(default)]
    values: BTreeMap<String, f64>,
}

impl LayerKeys {
    fn plain(&self, channel: &str) -> f32 {
        let one = matches!(channel, "sX" | "sY" | "op");
        self.plain.get(channel).map_or(if one { 1.0 } else { 0.0 }, |v| *v as f32)
    }

    /// The frames (from 1) its keys reach: its drawing's, or every one for a row.
    fn covers(&self, (lo, hi): (i64, i64)) -> Option<(i64, i64)> {
        let (lo, hi) = match self.length {
            Some(n) => (lo.max(self.start), hi.min(self.start + n - 1)),
            None => (lo, hi),
        };
        (lo <= hi).then_some((lo, hi))
    }
}

/// Layer or row `layer`'s own keys, with their `values` at `frame` (from 1) if given.
fn layer_keys(layer: Id, frame: Option<u32>) -> Option<LayerKeys> {
    let mut args = json!({ "layer": layer });
    if let (Some(f), Some(m)) = (frame, args.as_object_mut()) {
        m.insert("frame".into(), json!(f));
    }
    serde_json::from_value(call("layers.keys", &args).ok()?).ok()
}

/// Each subpath's points, `[x, y, ix, iy, ox, oy]` each (the handles from the point).
type Points = Vec<Vec<[f32; 6]>>;

/// A path or vector layer's points: where its keys put them at `frame` (from 1), or where they
/// rest.
fn path_points(layer: Id, frame: Option<u32>) -> Option<Points> {
    let mut args = json!({ "layer": layer });
    if let (Some(f), Some(m)) = (frame, args.as_object_mut()) {
        m.insert("frame".into(), json!(f));
    }
    let reply = call("vector.points", &args).ok()?;
    let subpaths = reply.get("subpaths")?.as_array()?;
    let point = |p: &Value| -> Option<[f32; 6]> {
        let n = p.as_array()?;
        let mut out = [0.0; 6];
        for (o, v) in out.iter_mut().zip(n) {
            *o = v.as_f64()? as f32;
        }
        Some(out)
    };
    subpaths.iter().map(|s| s.get("points")?.as_array()?.iter().map(point).collect()).collect()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct BakedMesh {
    #[serde(with = "pose::marked")]
    layer: u64,
    #[serde(with = "pose::marked")]
    effect: u64,
    points: Vec<u32>,
    from: i64,
    to: i64,
}

/// A rig's bones as `bones.list` gives them, posed at a frame.
#[derive(Clone, Debug, Deserialize)]
struct Rig {
    effect: u64,
    #[serde(default)]
    bones: Vec<RigBone>,
    /// The bone selected on the rig in the editor, if one is.
    #[serde(default)]
    selected: Option<usize>,
}

#[derive(Clone, Debug, Deserialize)]
struct RigBone {
    name: String,
    #[serde(default)]
    rotation: f32,
    #[serde(default)]
    turn: f32,
}

/// The rig the panel works on: on layer or row `layer`, the drawings on row `row`.
#[derive(Clone, Debug)]
struct Found {
    layer: Id,
    row: Id,
    rig: Rig,
}

#[derive(Default)]
struct SmartBones {
    /// The panel shows.
    open: bool,
    /// The bone picked on the panel, by its rig's layer, effect and number, and the row it is on.
    picked: Option<(Id, u64, usize, Id)>,
    /// The bone selected on the rig in the editor as the panel last looked (none as it opens), by
    /// its rig's layer, effect and number.
    seen: Option<(Id, u64, usize)>,
    /// The pose picked on the panel, by its place in the bone's poses.
    pose: usize,
    /// The driven layer picked on the panel, by its place in the bone's.
    driven: usize,
}

/// What the plugin keeps in the project under `key`.
fn kept<T: for<'de> Deserialize<'de>>(key: &str) -> Option<T> {
    let reply = call("document.data", &json!({ "key": key })).ok()?;
    serde_json::from_value(reply.get("value")?.clone()).ok()
}

fn keep<T: Serialize>(key: &str, value: &T) {
    if let Ok(value) = serde_json::to_value(value) {
        let _ = call("document.set_data", &json!({ "key": key, "value": value }));
    }
}

fn smart_bones() -> Vec<SmartBone> {
    kept(BONES_KEY).unwrap_or_default()
}

/// The effects of layer or row `layer`, with their values at `frame` (from 1) if given.
fn effects(layer: Id, frame: Option<u32>) -> Vec<Value> {
    let mut args = json!({ "layer": layer });
    if let (Some(f), Some(m)) = (frame, args.as_object_mut()) {
        m.insert("frame".into(), json!(f));
    }
    match call("effects.list", &args) {
        Ok(Value::Array(list)) => list,
        _ => Vec::new(),
    }
}

/// The rig on layer or row `layer`, posed at `frame` (the current one if none).
fn rig_at(layer: Id, frame: Option<i64>) -> Option<Rig> {
    let mut args = json!({ "layer": layer });
    if let (Some(f), Some(m)) = (frame, args.as_object_mut()) {
        m.insert("frame".into(), json!(f));
    }
    serde_json::from_value(call("bones.list", &args).ok()?).ok()
}

/// How far `bone` is turned from rest at `frame` (the current one if none).
fn turn_of(bone: &SmartBone, frame: Option<i64>) -> Option<f32> {
    let rig = rig_at(bone.layer, frame)?;
    rig.bones.get(bone.bone).filter(|_| rig.effect == bone.effect).map(|b| b.turn)
}

/// A number setting's pair at `i` of list `v` (`[x, y]` each).
fn pair(v: &Value, i: usize) -> Option<[f32; 2]> {
    let p = v.get(i)?;
    Some([p.get(0)?.as_f64()? as f32, p.get(1)?.as_f64()? as f32])
}

fn effect_id(e: &Value) -> u64 {
    e.get("id").and_then(Value::as_u64).unwrap_or(0)
}

/// The frame span (from 1) a Bones effect's keys cover: none for no keys.
fn keyed_span(effect: &Value) -> Option<(i64, i64)> {
    let start = effect.get("start").and_then(Value::as_i64).unwrap_or(1);
    let keys = effect.get("keys")?.as_array()?;
    let frames = keys.as_chunks::<2>().0.iter().filter_map(|[_, c]| c.get("f")?.as_array().cloned()).flatten();
    let (lo, hi) = frames.filter_map(|f| f.as_i64()).fold((i64::MAX, i64::MIN), |(lo, hi), f| (lo.min(f), hi.max(f)));
    (lo <= hi).then_some((lo + start, hi + start))
}

/// The layers and rows whose own keys the poses of `bones` move: path layers and driven ones.
fn keyed_layers(bones: &[&SmartBone]) -> BTreeSet<u64> {
    let mut out = BTreeSet::new();
    for b in bones {
        out.extend(b.drives.iter().map(|d| d.layer));
        for p in &b.poses {
            out.extend(p.paths.iter().map(|m| m.layer));
            out.extend(p.layers.iter().map(|m| m.layer));
        }
    }
    out.remove(&0);
    out
}

/// What layer `layer`'s keys are written with for `bones`: its path points moved, its channels
/// moved, and whether the frame it shows is set.
fn written(bones: &[&SmartBone], layer: u64) -> (BTreeSet<(u32, u32)>, BTreeSet<String>, bool) {
    let (mut points, mut channels, mut time) = (BTreeSet::new(), BTreeSet::new(), false);
    for p in bones.iter().flat_map(|b| &b.poses) {
        for m in p.paths.iter().filter(|m| m.layer == layer) {
            points.extend(m.points.iter().map(|(s, p, _)| (*s, *p)));
        }
        for m in p.layers.iter().filter(|m| m.layer == layer) {
            channels.extend(m.by.keys().cloned());
            time |= m.time.is_some();
        }
    }
    (points, channels, time)
}

/// The smart bones' poses written into the keys they drive across the frames their rigs are keyed
/// over, if anything they're written from changed since they last were: as part of the person's
/// undo step when `join` (it follows from their change).
fn bake(join: bool) {
    let Some(bones) = kept::<Vec<SmartBone>>(BONES_KEY) else { return };
    let baked: Baked = kept(BAKED_KEY).unwrap_or_default();
    // the rigs, as they are now
    let mut rigs: BTreeMap<(u64, u64), Value> = BTreeMap::new();
    for b in &bones {
        if rigs.contains_key(&(b.layer, b.effect)) {
            continue;
        }
        let found = effects(b.layer, None).into_iter().find(|e| effect_id(e) == b.effect);
        rigs.insert((b.layer, b.effect), found.unwrap_or(Value::Null));
    }
    let driving: Vec<&SmartBone> = bones
        .iter()
        .filter(|b| b.on && !b.poses.is_empty() && rigs.get(&(b.layer, b.effect)).is_some_and(|e| !e.is_null()))
        .collect();
    // each mesh driven now or written into last time, as it is now
    let mut driven: BTreeMap<MeshId, BTreeSet<u32>> = BTreeMap::new();
    for b in &driving {
        for m in b.poses.iter().flat_map(|p| &p.meshes) {
            driven.entry((m.layer, m.effect)).or_default().extend(m.points.iter().map(|p| p.0));
        }
    }
    let mut meshes: BTreeMap<MeshId, Option<Value>> = BTreeMap::new();
    for (layer, effect) in driven.keys().copied().chain(baked.meshes.iter().map(|m| (m.layer, m.effect))) {
        meshes
            .entry((layer, effect))
            .or_insert_with(|| effects(layer, None).into_iter().find(|e| effect_id(e) == effect));
    }
    // each layer whose own keys are driven now or were written into last time, as it is now
    let mut layers: BTreeMap<u64, Option<(LayerKeys, Option<Points>)>> = BTreeMap::new();
    for layer in keyed_layers(&driving).into_iter().chain(baked.layers.iter().map(|l| l.layer)) {
        layers.entry(layer).or_insert_with(|| {
            let keys = layer_keys(layer, None);
            let points = keys.as_ref().filter(|k| k.kind == "path").and_then(|_| path_points(layer, None));
            keys.map(|k| (k, points))
        });
    }
    // what it is written from: the bones, their rigs, and where what they move rests
    let mut written_from = serde_json::to_string(&bones).unwrap_or_default();
    for ((layer, effect), e) in &rigs {
        let part = json!([layer, effect, e.get("keys"), e.get("settings"), e.get("start")]);
        written_from.push_str(&part.to_string());
    }
    for ((layer, effect), e) in &meshes {
        let e = e.as_ref();
        let part = json!([layer, effect, e.and_then(|e| e.get("settings")?.get("cp")), e.and_then(|e| e.get("start"))]);
        written_from.push_str(&part.to_string());
    }
    for (layer, l) in &layers {
        let part = match l {
            Some((k, points)) => json!([layer, k.start, k.length, k.plain, points]),
            None => json!([layer]),
        };
        written_from.push_str(&part.to_string());
    }
    let print = pose::fingerprint(written_from.as_bytes());
    if print == baked.print {
        return;
    }
    if join {
        let _ = call("document.join_step", &Value::Null);
    }
    // the frames written: those any driving bone's rig is keyed over
    let mut span: Option<(i64, i64)> = None;
    for b in &driving {
        if let Some((lo, hi)) = rigs.get(&(b.layer, b.effect)).and_then(keyed_span) {
            span = Some(span.map_or((lo, hi), |(a, z)| (a.min(lo), z.max(hi))));
        }
    }
    let span = span.map(|(lo, hi)| (lo, hi.min(lo.saturating_add(MOST_FRAMES))));
    // every bone's moves at each of those frames, added up
    let mut at_frames: BTreeMap<i64, Posed> = BTreeMap::new();
    if let Some((lo, hi)) = span {
        for frame in lo..=hi {
            let mut posed: BTreeMap<u64, Option<Rig>> = BTreeMap::new();
            let mut all = Posed::default();
            for b in &driving {
                let rig = posed.entry(b.layer).or_insert_with(|| rig_at(b.layer, Some(frame)));
                let turn =
                    rig.as_ref().filter(|r| r.effect == b.effect).and_then(|r| r.bones.get(b.bone)).map(|r| r.turn);
                combine(&mut all, moves(b, turn.unwrap_or(0.0)));
            }
            at_frames.insert(frame, all);
        }
    }
    let mut now = Baked { print, meshes: Vec::new(), layers: Vec::new() };
    for ((layer, effect), e) in &meshes {
        let (layer, effect) = (*layer, *effect);
        let Some(e) = e else { continue };
        let start = e.get("start").and_then(Value::as_i64).unwrap_or(1);
        let rest = e.get("settings").and_then(|s| s.get("cp")).cloned().unwrap_or(Value::Null);
        let mut keys = Keys::read(e.get("keys").unwrap_or(&Value::Null));
        let before = keys.clone();
        // what it wrote last time, taken out
        for old in baked.meshes.iter().filter(|m| (m.layer, m.effect) == (layer, effect)) {
            for &p in &old.points {
                let (x, y) = pose::point_channels(p);
                keys.clear(&x, old.from, old.to);
                keys.clear(&y, old.from, old.to);
            }
        }
        let points: Vec<u32> = driven
            .get(&(layer, effect))
            .map(|s| s.iter().copied().filter(|p| pair(&rest, *p as usize).is_some()).collect())
            .unwrap_or_default();
        if let (Some((lo, hi)), false) = (span, points.is_empty()) {
            for (frame, all) in &at_frames {
                let mesh = all.meshes.get(&(layer, effect));
                for &p in &points {
                    let Some(r) = pair(&rest, p as usize) else { continue };
                    let moved = mesh.and_then(|m| m.get(&p)).copied().unwrap_or([0.0; 2]);
                    let [x, y] = placed(r, moved);
                    let (cx, cy) = pose::point_channels(p);
                    keys.set(&cx, frame - start, x);
                    keys.set(&cy, frame - start, y);
                }
            }
            now.meshes.push(BakedMesh { layer, effect, points, from: lo - start, to: hi - start });
        }
        if keys != before {
            let _ = call("effects.set", &json!({ "layer": layer, "effect": effect, "keys": keys.json() }));
        }
    }
    for (layer, l) in &layers {
        let Some((lk, points)) = l else { continue };
        let mut keys = Keys::read(&lk.keys);
        let before = keys.clone();
        for old in baked.layers.iter().filter(|b| b.layer == *layer) {
            for c in &old.channels {
                keys.clear(c, old.from, old.to);
            }
        }
        let (moved_points, channels, time) = written(&driving, *layer);
        let rest = points.as_deref().unwrap_or(&[]);
        let moved_points: Vec<(u32, u32, [f32; 6])> = moved_points
            .into_iter()
            .filter_map(|(s, p)| Some((s, p, *rest.get(s as usize)?.get(p as usize)?)))
            .collect();
        // a position kept as one point unless the layer keeps it as x and y
        let split = !keys.has("pos") && Keys::read(&lk.keys).named().any(|n| n == "x" || n == "y");
        let moves_position = channels.contains("x") || channels.contains("y");
        let mut names: Vec<String> = moved_points.iter().map(|(s, p, _)| pose::path_channel(*s, *p)).collect();
        if moves_position {
            if split {
                names.extend(["x".to_owned(), "y".to_owned()]);
            } else {
                names.push("pos".to_owned());
            }
        }
        names.extend(channels.iter().filter(|c| !matches!(c.as_str(), "x" | "y")).cloned());
        if time && lk.kind == "symbol" {
            names.push(TIME.to_owned());
        }
        if let (Some(span), false) = (span, names.is_empty())
            && let Some((lo, hi)) = lk.covers(span)
        {
            for (frame, all) in at_frames.range(lo..=hi) {
                let local = frame - lk.start;
                let path = all.paths.get(layer);
                for (s, p, r) in &moved_points {
                    let by = path.and_then(|m| m.get(&(*s, *p))).copied().unwrap_or([0.0; 6]);
                    let mut at = *r;
                    for (a, d) in at.iter_mut().zip(by) {
                        *a += d;
                    }
                    keys.set_value(&pose::path_channel(*s, *p), pose::POINT, local, pose::point_key(at));
                }
                let by = |c: &str| all.layers.get(layer).and_then(|m| m.get(c)).copied().unwrap_or(0.0);
                let value = |c: &str| lk.plain(c) + by(c);
                if moves_position {
                    if split {
                        keys.set("x", local, value("x"));
                        keys.set("y", local, value("y"));
                    } else {
                        keys.set_value("pos", pose::POINT, local, json!({ "p": [value("x"), value("y")] }));
                    }
                }
                for c in channels.iter().filter(|c| !matches!(c.as_str(), "x" | "y")) {
                    let v = value(c);
                    keys.set(c, local, if c == "op" { v.clamp(0.0, 1.0) } else { v });
                }
                if time && lk.kind == "symbol" {
                    let shown = all.times.get(layer).copied().unwrap_or(lk.plain(TIME).round() as i64);
                    keys.set_value(TIME, pose::WHOLE, local, json!(shown));
                }
            }
            now.layers.push(BakedKeys { layer: *layer, channels: names, from: lo - lk.start, to: hi - lk.start });
        }
        if keys != before {
            let _ = call("layers.set_keys", &json!({ "layer": layer, "keys": keys.json() }));
        }
    }
    keep(BAKED_KEY, &now);
}

/// What a pose takes in.
struct Shot {
    meshes: Vec<MeshMoves>,
    paths: Vec<PathMoves>,
    layers: Vec<LayerMoves>,
}

/// The drawing at `frame` (from 1) as moves from where it rests, less what the smart bones other
/// than `bone` move there: the points of the Mesh effects and path layers of the rig's own layer,
/// of row `row` and of the layers of its drawing at that frame, and the driven layers' channels
/// and shown frames.
fn snapshot(bone: &SmartBone, row: Id, bones: &[SmartBone], frame: u32) -> Shot {
    let mut others = Posed::default();
    for b in bones.iter().filter(|b| !b.is(bone.layer, bone.effect, bone.bone)) {
        combine(&mut others, moves(b, turn_of(b, Some(i64::from(frame))).unwrap_or(0.0)));
    }
    let mut layers_seen: Vec<(Id, String)> = vec![(bone.layer, String::new()), (row, String::new())];
    if let Ok(list) = layers::list(Some(row), Some(frame)) {
        layers_seen.extend(list.iter().map(|l| (l.id, l.kind.clone())));
    }
    layers_seen.extend(bone.drives.iter().map(|d| (d.layer, String::new())));
    let mut seen = BTreeSet::new();
    layers_seen.retain(|(l, _)| seen.insert(*l));
    let mut shot = Shot { meshes: Vec::new(), paths: Vec::new(), layers: Vec::new() };
    for (layer, kind) in &layers_seen {
        let layer = *layer;
        for e in effects(layer, Some(frame)) {
            if e.get("kind").and_then(Value::as_str) != Some("mesh") {
                continue;
            }
            let effect = effect_id(&e);
            let rest = e.get("settings").and_then(|s| s.get("cp")).cloned().unwrap_or(Value::Null);
            let values = e.get("values").cloned().unwrap_or(Value::Null);
            let other = others.meshes.get(&(layer, effect));
            let mut points = Vec::new();
            for (i, _) in rest.as_array().map_or(&[][..], Vec::as_slice).iter().enumerate() {
                let Some(r) = pair(&rest, i) else { continue };
                let (cx, cy) = pose::point_channels(i as u32);
                let shown =
                    |name: &str, plain: f32| values.get(name).and_then(Value::as_f64).map_or(plain, |v| v as f32);
                let by = other.and_then(|m| m.get(&(i as u32))).copied().unwrap_or([0.0; 2]);
                let (dx, dy) = (shown(&cx, r[0]) - r[0] - by[0], shown(&cy, r[1]) - r[1] - by[1]);
                if dx.abs() >= LEAST_MOVE || dy.abs() >= LEAST_MOVE {
                    points.push((i as u32, dx, dy));
                }
            }
            if !points.is_empty() {
                shot.meshes.push(MeshMoves { layer, effect, points });
            }
        }
        // a path layer's own points (a layer listed with another kind isn't one)
        if kind.is_empty() || kind == "path" {
            let (Some(rest), Some(shown)) = (path_points(layer, None), path_points(layer, Some(frame))) else {
                continue;
            };
            let other = others.paths.get(&layer);
            let mut points = Vec::new();
            for (s, (rest, shown)) in rest.iter().zip(&shown).enumerate() {
                for (p, (r, now)) in rest.iter().zip(shown).enumerate() {
                    let at = (s as u32, p as u32);
                    let by = other.and_then(|m| m.get(&at)).copied().unwrap_or([0.0; 6]);
                    let mut d = [0.0; 6];
                    for (k, d) in d.iter_mut().enumerate() {
                        *d = now[k] - r[k] - by[k];
                    }
                    if d.iter().any(|d| d.abs() >= LEAST_MOVE) {
                        points.push((at.0, at.1, d));
                    }
                }
            }
            if !points.is_empty() && kind != "vector" {
                shot.paths.push(PathMoves { layer, points });
            }
        }
    }
    // the layers and rows it drives: their channels, and the frame a symbol layer shows
    for d in &bone.drives {
        let Some(k) = layer_keys(d.layer, Some(frame)) else { continue };
        let other = others.layers.get(&d.layer);
        let mut by = BTreeMap::new();
        for c in MOVED {
            let Some(now) = k.values.get(c) else { continue };
            let moved = *now as f32 - k.plain(c) - other.and_then(|m| m.get(c)).copied().unwrap_or(0.0);
            let least = if matches!(c, "x" | "y") { LEAST_MOVE } else { LEAST_CHANGE };
            if moved.abs() >= least {
                by.insert(c.to_owned(), moved);
            }
        }
        let time = k.values.get(TIME).map(|t| t.round() as i64).filter(|t| *t != k.plain(TIME).round() as i64);
        if !by.is_empty() || time.is_some() {
            shot.layers.push(LayerMoves { layer: d.layer, by, time });
        }
    }
    shot
}

fn degrees(turn: f32) -> String {
    format!("{:+.0}°", turn.to_degrees())
}

/// The strength of bone `bone` of rig `effect` on `layer` set to `strength` (its record's `st`; 1
/// is left out, as the file leaves it): the strength it had.
fn set_strength(layer: Id, effect: u64, bone: usize, strength: f32) -> Option<f32> {
    let e = effects(layer, None).into_iter().find(|e| effect_id(e) == effect)?;
    let mut list = e.get("settings")?.get("b")?.as_array()?.clone();
    let record = list.get_mut(bone)?.as_object_mut()?;
    let had = record.get("st").and_then(Value::as_f64).map_or(1.0, |v| v as f32);
    if (strength - 1.0).abs() < f32::EPSILON {
        record.remove("st");
    } else {
        record.insert("st".into(), json!(strength));
    }
    call("effects.set", &json!({ "layer": layer, "effect": effect, "settings": { "b": list } })).ok()?;
    Some(had)
}

impl SmartBones {
    /// The rig of the selected layer, else of its row, else the one picked last (while a layer
    /// to drive is selected).
    fn find(&self) -> Option<Found> {
        let current = layers::current().ok().flatten()?;
        for layer in [current.id, current.row] {
            if let Some(rig) = rig_at(layer, None).filter(|r| !r.bones.is_empty()) {
                return Some(Found { layer, row: current.row, rig });
            }
        }
        let (layer, _, _, row) = self.picked?;
        let rig = rig_at(layer, None).filter(|r| !r.bones.is_empty())?;
        Some(Found { layer, row, rig })
    }

    /// The bone picked on rig `found`: the one selected on the rig in the editor as the panel opens
    /// or once that changes, else the one picked here, else its first.
    fn bone_on(&mut self, found: &Found) -> usize {
        let selected = found.rig.selected.filter(|&i| i < found.rig.bones.len());
        let now = selected.map(|i| (found.layer, found.rig.effect, i));
        if now != self.seen {
            self.seen = now;
            if let Some(i) = selected {
                if self.picked.map(|(layer, effect, at, _)| (layer, effect, at)) != now {
                    self.picked = Some((found.layer, found.rig.effect, i, found.row));
                    self.pose = 0;
                    self.driven = 0;
                }
                return i;
            }
        }
        match self.picked {
            Some((layer, effect, i, _))
                if layer == found.layer && effect == found.rig.effect && i < found.rig.bones.len() =>
            {
                i
            }
            _ => {
                self.picked = Some((found.layer, found.rig.effect, 0, found.row));
                self.pose = 0;
                self.driven = 0;
                0
            }
        }
    }

    fn show(&mut self) {
        let mut panel = ui::Panel::new(PANEL, "Smart Bones");
        match self.find() {
            None => {
                panel = panel.text(
                    "Select a layer with bones, or a layer on a row with bones, and its bones can drive poses as they turn.",
                );
            }
            Some(found) => {
                let i = self.bone_on(&found);
                let bones = smart_bones();
                let names: Vec<String> = found
                    .rig
                    .bones
                    .iter()
                    .enumerate()
                    .map(|(n, b)| {
                        let dial = bones.iter().any(|s| s.is(found.layer, found.rig.effect, n) && s.dial);
                        if dial { format!("{} (Dial)", b.name) } else { b.name.clone() }
                    })
                    .collect();
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                panel = panel.choice("bone", "Bone", &names, i as u32);
                let turn = found.rig.bones.get(i).map_or(0.0, |b| b.turn);
                let smart = bones.iter().find(|b| b.is(found.layer, found.rig.effect, i));
                if let Some(b) = smart.filter(|b| !b.poses.is_empty()) {
                    panel = panel.switch("on", "Poses Show", b.on);
                }
                panel = panel.switch("dial", "Dial (Bends Nothing)", smart.is_some_and(|b| b.dial));
                panel = panel.text(&format!("Turned {} from rest", degrees(turn)));
                panel = panel.button("add", &format!("Add Pose at {}", degrees(turn)));
                if let Some(b) = smart.filter(|b| !b.poses.is_empty()) {
                    self.pose = self.pose.min(b.poses.len() - 1);
                    let listed: Vec<String> =
                        b.poses.iter().map(|p| format!("{} ({})", p.name, degrees(p.turn))).collect();
                    let listed: Vec<&str> = listed.iter().map(String::as_str).collect();
                    panel = panel.choice("pose", "Pose", &listed, self.pose as u32);
                    if let Some(p) = b.poses.get(self.pose) {
                        let name = NAMES.iter().position(|n| *n == p.name).unwrap_or(NAMES.len() - 1);
                        panel = panel.choice("name", "Name", &NAMES, name as u32);
                        let eases: Vec<&str> = Ease::ALL.iter().map(|e| e.label()).collect();
                        let ease = Ease::ALL.iter().position(|e| *e == p.ease).unwrap_or(0);
                        panel = panel.choice("ease", "Ease In", &eases, ease as u32);
                        panel = panel.button("goto", "Turn the Bone to It");
                        panel = panel.button("update", "Update from the Drawing");
                        panel = panel.button("delete", "Delete Pose");
                    }
                }
                // the layers and rows it drives
                let drives = smart.map_or(&[][..], |b| b.drives.as_slice());
                if let Ok(Some(current)) = layers::current() {
                    let driven = |id: Id| drives.iter().any(|d| d.layer == id);
                    if current.id != found.layer && !driven(current.id) {
                        panel = panel.button("drive", "Drive the Selected Layer");
                    }
                    if current.row != found.layer && !driven(current.row) {
                        panel = panel.button("drive_row", "Drive the Selected Row");
                    }
                }
                if !drives.is_empty() {
                    self.driven = self.driven.min(drives.len() - 1);
                    let listed: Vec<&str> = drives.iter().map(|d| d.name.as_str()).collect();
                    panel = panel.choice("driven", "Drives", &listed, self.driven as u32);
                    panel = panel.button("undrive", "Stop Driving It");
                }
            }
        }
        if panel.show().is_ok() && !self.open {
            self.open = true;
            let _ = events::subscribe(&[events::FRAME_CHANGE]);
        }
    }

    /// The picked bone's record changed by `f` (made if it has none) and kept, its poses in order,
    /// and the keys written again.
    fn change(&mut self, f: impl FnOnce(&mut SmartBone, &Found, u32)) {
        let Some(found) = self.find() else { return };
        let i = self.bone_on(&found);
        let frame = document::info().map_or(1, |d| d.frame.max(1));
        let mut bones = smart_bones();
        let at = match bones.iter().position(|b| b.is(found.layer, found.rig.effect, i)) {
            Some(at) => at,
            None => {
                let name = found.rig.bones.get(i).map(|b| b.name.clone()).unwrap_or_default();
                bones.push(SmartBone::new(found.layer, found.rig.effect, i, name));
                bones.len() - 1
            }
        };
        let Some(bone) = bones.get_mut(at) else { return };
        f(bone, &found, frame);
        bone.sort();
        bones.retain(SmartBone::kept);
        keep(BONES_KEY, &bones);
        bake(false);
    }

    fn add_pose(&mut self) {
        let Some(found) = self.find() else { return };
        let i = self.bone_on(&found);
        let turn = found.rig.bones.get(i).map_or(0.0, |b| b.turn);
        if turn.abs() < LEAST_TURN {
            let _ = ui::notice("Turn the bone away from rest, then add a pose");
            return;
        }
        let bones = smart_bones();
        let mut placed_at = 0;
        self.change(|bone, found, frame| {
            let shot = snapshot(bone, found.row, &bones, frame);
            match bone.poses.iter_mut().find(|p| (p.turn - turn).abs() < LEAST_TURN) {
                Some(p) => (p.meshes, p.paths, p.layers) = (shot.meshes, shot.paths, shot.layers),
                None => {
                    let name = NAMES.iter().find(|n| !bone.poses.iter().any(|p| p.name == **n)).unwrap_or(&"Pose");
                    bone.poses.push(Pose {
                        name: (*name).to_owned(),
                        turn,
                        ease: Ease::Linear,
                        meshes: shot.meshes,
                        paths: shot.paths,
                        layers: shot.layers,
                    });
                }
            }
            bone.sort();
            placed_at = bone.poses.iter().position(|p| (p.turn - turn).abs() < LEAST_TURN).unwrap_or(0);
        });
        self.pose = placed_at;
    }

    /// The picked pose changed by `f`.
    fn change_pose(&mut self, f: impl FnOnce(&mut Vec<Pose>, usize, &SmartBone, &Found, u32)) {
        let at = self.pose;
        self.change(|bone, found, frame| {
            if at < bone.poses.len() {
                let mut poses = std::mem::take(&mut bone.poses);
                f(&mut poses, at, bone, found, frame);
                bone.poses = poses;
            }
        });
    }

    /// The picked bone turned to the picked pose's angle at the current frame (keyed there).
    fn go_to_pose(&mut self) {
        let Some(found) = self.find() else { return };
        let i = self.bone_on(&found);
        let bones = smart_bones();
        let Some(b) = bones.iter().find(|b| b.is(found.layer, found.rig.effect, i)) else { return };
        let Some(p) = b.poses.get(self.pose) else { return };
        let Some(now) = found.rig.bones.get(i) else { return };
        let frame = document::info().map_or(1, |d| d.frame.max(1));
        let start = effects(found.layer, None)
            .iter()
            .find(|e| effect_id(e) == found.rig.effect)
            .and_then(|e| e.get("start")?.as_i64())
            .unwrap_or(1);
        let value = now.rotation + (p.turn - now.turn);
        let args = json!({ "layer": found.layer, "effect": found.rig.effect, "channel": format!("brot,{i}"),
            "frame": i64::from(frame) - start, "value": value });
        if call("effects.key", &args).is_ok() {
            bake(false);
        }
    }

    /// The picked bone made a dial (`on`: its strength set to 0, the one it had kept) or a bone
    /// again (its strength given back).
    fn set_dial(&mut self, on: bool) {
        self.change(|bone, found, _| {
            if bone.dial == on {
                return;
            }
            let strength = if on { 0.0 } else { bone.strength.unwrap_or(1.0) };
            if let Some(had) = set_strength(found.layer, found.rig.effect, bone.bone, strength) {
                bone.dial = on;
                bone.strength = on.then_some(had);
            }
        });
    }

    /// The selected layer (or with `row`, its row) driven by the picked bone.
    fn drive(&mut self, row: bool) {
        let Ok(Some(current)) = layers::current() else { return };
        let (id, name) = if row {
            let name = tooncraft_plugin::rows::list()
                .ok()
                .and_then(|rows| rows.into_iter().find(|r| r.id == current.row).map(|r| r.name))
                .unwrap_or_default();
            (current.row, name)
        } else {
            (current.id, current.name.clone())
        };
        let mut placed_at = 0;
        self.change(|bone, found, _| {
            if id == found.layer {
                return;
            }
            if !bone.drives.iter().any(|d| d.layer == id) {
                bone.drives.push(Driven { layer: id, name });
            }
            placed_at = bone.drives.iter().position(|d| d.layer == id).unwrap_or(0);
        });
        self.driven = placed_at;
    }
}

impl Plugin for SmartBones {
    fn start(&mut self) -> Result<()> {
        commands::register("smart_bones", "Smart Bones")?;
        ui::menu_item("smart_bones", "Smart Bones", "smart_bones", ui::Place::Menu)?;
        events::subscribe(&[events::LAYER_CHANGE, events::DOCUMENT_OPEN])?;
        Ok(())
    }

    fn command(&mut self, name: &str, _args: Value) {
        if name == "smart_bones" {
            // it opens on the bone selected on the rig, if one is
            self.seen = None;
            self.show();
        }
    }

    fn event(&mut self, event: &str, _fields: Value) {
        if event == events::LAYER_CHANGE {
            bake(true);
        }
        if event == events::DOCUMENT_OPEN {
            self.picked = None;
            self.seen = None;
            self.pose = 0;
            self.driven = 0;
        }
        if self.open {
            self.show();
        }
    }

    fn panel(&mut self, _panel: &str, key: Option<&str>, value: f64) {
        let Some(key) = key else { return };
        let index = value.max(0.0) as usize;
        match key {
            "bone" => {
                if let Some(found) = self.find()
                    && index < found.rig.bones.len()
                {
                    self.picked = Some((found.layer, found.rig.effect, index, found.row));
                    self.pose = 0;
                    self.driven = 0;
                }
            }
            "on" => self.change(|bone, _, _| bone.on = value != 0.0),
            "dial" => self.set_dial(value != 0.0),
            "drive" => self.drive(false),
            "drive_row" => self.drive(true),
            "driven" => self.driven = index,
            "undrive" => {
                let at = self.driven;
                self.change(|bone, _, _| {
                    if at < bone.drives.len() {
                        let gone = bone.drives.remove(at);
                        // its poses let it go too
                        for p in &mut bone.poses {
                            p.layers.retain(|l| l.layer != gone.layer);
                        }
                    }
                });
                self.driven = at.saturating_sub(1);
            }
            "add" => self.add_pose(),
            "pose" => self.pose = index,
            "name" => {
                if let Some(name) = NAMES.get(index) {
                    self.change_pose(|poses, at, _, _, _| {
                        if let Some(p) = poses.get_mut(at) {
                            p.name = (*name).to_owned();
                        }
                    });
                }
            }
            "ease" => {
                if let Some(ease) = Ease::ALL.get(index).copied() {
                    self.change_pose(|poses, at, _, _, _| {
                        if let Some(p) = poses.get_mut(at) {
                            p.ease = ease;
                        }
                    });
                }
            }
            "goto" => self.go_to_pose(),
            "update" => {
                let bones = smart_bones();
                self.change_pose(|poses, at, bone, found, frame| {
                    let turn = turn_of(bone, Some(i64::from(frame))).unwrap_or(0.0);
                    if turn.abs() < LEAST_TURN {
                        return;
                    }
                    let shot = snapshot(bone, found.row, &bones, frame);
                    // another pose already at this angle gives way to it
                    let mine = poses.get(at).cloned();
                    poses.retain(|p| (p.turn - turn).abs() >= LEAST_TURN || Some(p) == mine.as_ref());
                    if let Some(p) = poses.iter_mut().find(|p| Some(&**p) == mine.as_ref()) {
                        p.turn = turn;
                        (p.meshes, p.paths, p.layers) = (shot.meshes, shot.paths, shot.layers);
                    }
                });
            }
            "delete" => {
                let at = self.pose;
                self.change(|bone, _, _| {
                    if at < bone.poses.len() {
                        bone.poses.remove(at);
                    }
                });
                self.pose = at.saturating_sub(1);
            }
            _ => return,
        }
        self.show();
    }

    fn panel_closed(&mut self, _panel: &str) {
        self.open = false;
        let _ = events::unsubscribe(&[events::FRAME_CHANGE]);
    }
}

tooncraft_plugin::export!(SmartBones);
