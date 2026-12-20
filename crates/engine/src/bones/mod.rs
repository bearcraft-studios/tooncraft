//! Bones: a rig of sticks laid over a layer that bend what it shows. The rig is an effect on the
//! layer carrying it (the host), one at most, kept in the project file as an effect record of its
//! own: its bones in order, and how vector points' handles follow them.
//!
//! Each bone has a rest pose (where it was laid, which the rest of the layer is drawn against) and
//! is keyed on the effect's channels (`bx,i`, `by,i`, `brot,i`, `bs,i` for bone `i`). A bone's
//! position is in its parent's frame: the frame's x axis runs along the parent and is measured in
//! parent lengths (a child on its parent's tail sits at `[1, 0]`), its y axis is square to it in
//! pixels. A bone with no parent is placed in the host layer's own space. Parents come before their
//! children in the list.

use std::collections::HashMap;

use serde_json::{Map, Value, json};

use crate::effects::{Effect, EffectKind};
use crate::geom::Vec2;
use crate::keyframes::Keyframes;
use crate::project::DrawingLayer;
use crate::projfile::json::{bool_at, f64_at, get, i64_at, num, number, str_at};

pub mod bind;
pub mod hierarchy;
pub mod ik;
pub mod pose;
pub mod skin;
pub mod vector;

/// How the handles of vector points follow the bones they are bent by, as the file numbers it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VectorSkinning {
    /// Both handles turned by the turn of the chords to the neighbouring points, lengths kept
    /// (what a record without the key had).
    SmoothLegacy = 0,
    /// Each handle's tip bent as a point of its own.
    Localized = 1,
    /// Turned as the chords turn and stretched as they stretch (what a new rig starts with).
    #[default]
    Smooth = 2,
}

impl VectorSkinning {
    fn from_file(v: i64) -> VectorSkinning {
        match v {
            1 => VectorSkinning::Localized,
            2 => VectorSkinning::Smooth,
            _ => VectorSkinning::SmoothLegacy,
        }
    }
}

/// No parent, no IK target: the file's −1.
pub const NONE: i64 = -1;
/// The limits Rotation Limits starts with when turned on: 60° either way of the rest rotation.
pub const DEFAULT_LIMIT: f32 = std::f32::consts::FRAC_PI_3;
/// The most a bone's strength takes on its card, and the range of Max IK Stretching (1 = as long
/// as it is, up to five times).
pub const MAX_STRENGTH: f32 = 5.0;
pub const MAX_STRETCHING: f32 = 5.0;

/// The channels a bone is keyed on: `name,i` for bone `i`. Position x is in the same units as
/// the rest position's x (parent lengths for a child, pixels for a bone with no parent), y in
/// pixels, the rotation in radians (from the parent's), the length in pixels.
pub const X: &str = "bx";
pub const Y: &str = "by";
pub const ROTATION: &str = "brot";
pub const LENGTH: &str = "bs";
/// The timeline's row holding a bone's x and y (never keyed itself).
pub const POSITION: &str = "bpos";
/// Every channel name a bone's index is part of.
pub const CHANNELS: [&str; 5] = [X, Y, ROTATION, LENGTH, POSITION];

/// Channel `name` of bone `i`, as the file names it.
pub fn channel(name: &str, i: usize) -> String {
    format!("{name},{i}")
}

/// What holds a bone back: how far it may turn, whether it turns with its parent, and how IK
/// moves it.
#[derive(Clone, Debug, PartialEq)]
pub struct Constraints {
    /// The least and most turn from its rest rotation (radians), when Rotation Limits is on.
    pub limits: Option<(f32, f32)>,
    /// It keeps its own rotation as its parent turns (its head still rides on the parent).
    pub independent_rotation: bool,
    /// The bone whose head this one's tail reaches for (an index into the rig), or [`NONE`].
    pub ik_target: i64,
    /// IK leaves it (and so the chains above it) alone.
    pub ignored_by_ik: bool,
    /// How much longer IK may make it when the target is out of reach (1 = not at all).
    pub max_ik_stretching: f32,
    /// Keys we don't know, written back as they were read.
    pub extra: Map<String, Value>,
}

impl Default for Constraints {
    fn default() -> Constraints {
        Constraints {
            limits: None,
            independent_rotation: false,
            ik_target: NONE,
            ignored_by_ik: false,
            max_ik_stretching: 1.0,
            extra: Map::new(),
        }
    }
}

/// The keys of a bone's constraints.
const CONSTRAINT_KEYS: [&str; 6] = ["miR", "maR", "iR", "ikT", "igIK", "ikSt"];

impl Constraints {
    /// Whether every part is as a new bone has it (the file then leaves them out).
    pub fn is_default(&self) -> bool {
        *self == Constraints::default()
    }

    fn read(v: &Value) -> Constraints {
        let d = Constraints::default();
        let limits = match (f64_at(v, "miR"), f64_at(v, "maR")) {
            (Some(lo), Some(hi)) => Some((lo as f32, hi as f32)),
            _ => None,
        };
        Constraints {
            limits,
            independent_rotation: bool_at(v, "iR").unwrap_or(d.independent_rotation),
            ik_target: i64_at(v, "ikT").unwrap_or(d.ik_target),
            ignored_by_ik: bool_at(v, "igIK").unwrap_or(d.ignored_by_ik),
            max_ik_stretching: f64_at(v, "ikSt").map_or(d.max_ik_stretching, |x| x as f32),
            extra: unknown(v, &CONSTRAINT_KEYS),
        }
    }

    fn json(&self) -> Value {
        let mut m = self.extra.clone();
        if let Some((lo, hi)) = self.limits {
            m.insert("miR".into(), num(lo));
            m.insert("maR".into(), num(hi));
        }
        if self.independent_rotation {
            m.insert("iR".into(), json!(true));
        }
        if self.ik_target != NONE {
            m.insert("ikT".into(), json!(self.ik_target));
        }
        if self.ignored_by_ik {
            m.insert("igIK".into(), json!(true));
        }
        if self.max_ik_stretching != 1.0 {
            m.insert("ikSt".into(), num(self.max_ik_stretching));
        }
        Value::Object(m)
    }
}

/// One bone: its name, parent, rest pose, strength, constraints and the layers it is bound to.
#[derive(Clone, Debug, PartialEq)]
pub struct Bone {
    pub name: String,
    /// The parent's index in the rig, or [`NONE`]. One that isn't a lower index than the bone's
    /// own (or names no bone) leaves the bone posed as one without a parent.
    pub parent: i64,
    /// Where its head rests: in the parent's frame (x in parent lengths, y in pixels), or in the
    /// host layer's space for a bone with no parent.
    pub position: Vec2,
    /// Its rest rotation, radians, from the parent's (unless its rotation is independent).
    pub rotation: f32,
    /// Its rest length, pixels: the tail lies this far along its rotation from the head.
    pub length: f32,
    /// How strongly it pulls what is near it (0 bends nothing).
    pub strength: f32,
    pub constraints: Constraints,
    /// The layers (their UUIDs, as the file names them) it alone bends; none: every layer the
    /// rig reaches that no bone is bound to.
    pub bound_layers: Vec<String>,
    /// Keys we don't know, written back as they were read.
    pub extra: Map<String, Value>,
}

/// The keys of a bone.
const BONE_KEYS: [&str; 8] = ["n", "pa", "p", "r", "s", "st", "cs", "bl"];

impl Bone {
    /// A bone as the bone tool first lays one: named `name`, under `parent`, its head at
    /// `position` (in the parent's frame), no length or turn yet.
    pub fn new(name: &str, parent: i64, position: Vec2) -> Bone {
        Bone {
            name: name.to_owned(),
            parent,
            position,
            rotation: 0.0,
            length: 0.0,
            strength: 1.0,
            constraints: Constraints::default(),
            bound_layers: Vec::new(),
            extra: Map::new(),
        }
    }

    /// A bone from the file's object; a missing key takes the value the file leaves it out for.
    pub fn read(v: &Value) -> Bone {
        let p = get(v, "p").and_then(Value::as_array);
        let at = |i: usize| p.and_then(|p| p.get(i)).and_then(number).map_or(0.0, |x| x as f32);
        Bone {
            name: str_at(v, "n").unwrap_or_default().to_owned(),
            parent: i64_at(v, "pa").unwrap_or(NONE),
            position: Vec2::new(at(0), at(1)),
            rotation: f64_at(v, "r").map_or(0.0, |x| x as f32),
            length: f64_at(v, "s").map_or(1.0, |x| x as f32),
            strength: f64_at(v, "st").map_or(1.0, |x| x as f32),
            constraints: get(v, "cs").map(Constraints::read).unwrap_or_default(),
            bound_layers: get(v, "bl")
                .and_then(Value::as_array)
                .map(|l| l.iter().filter_map(Value::as_str).map(str::to_owned).collect())
                .unwrap_or_default(),
            extra: unknown(v, &BONE_KEYS),
        }
    }

    /// The file's object: the position, rotation and length always (a rotation that isn't a
    /// number as 0, such a length as 1), the rest only where they differ from what a missing key
    /// reads as.
    pub fn json(&self) -> Value {
        let mut m = self.extra.clone();
        if !self.name.is_empty() {
            m.insert("n".into(), json!(self.name));
        }
        if self.parent != NONE {
            m.insert("pa".into(), json!(self.parent));
        }
        m.insert("p".into(), json!([num(self.position.x), num(self.position.y)]));
        m.insert("r".into(), num(self.rotation));
        m.insert("s".into(), if self.length.is_finite() { num(self.length) } else { json!(1) });
        if self.strength != 1.0 {
            m.insert("st".into(), num(self.strength));
        }
        if !self.constraints.is_default() {
            m.insert("cs".into(), self.constraints.json());
        }
        if !self.bound_layers.is_empty() {
            m.insert("bl".into(), json!(self.bound_layers));
        }
        Value::Object(m)
    }

    /// Its parent's index, when it has one that comes before it (`i`: its own index).
    pub fn parent_index(&self, i: usize) -> Option<usize> {
        usize::try_from(self.parent).ok().filter(|&p| p < i)
    }

    /// Its IK target's index, when it names another bone of a rig of `count` bones (`i`: its own
    /// index).
    pub fn ik_target_index(&self, i: usize, count: usize) -> Option<usize> {
        usize::try_from(self.constraints.ik_target).ok().filter(|&t| t < count && t != i)
    }
}

/// What `v` holds besides `known`, to write back as it was.
fn unknown(v: &Value, known: &[&str]) -> Map<String, Value> {
    v.as_object()
        .map(|m| m.iter().filter(|(k, _)| !known.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default()
}

/// A rig: its bones (in order, parents before children) and how vector handles follow them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bones {
    pub bones: Vec<Bone>,
    pub vector_skinning: VectorSkinning,
}

impl Bones {
    /// The rig's settings from its effect record; a missing list is empty, a missing vector mode
    /// the one older files had.
    pub fn read(v: &Value) -> Bones {
        let list = get(v, "b").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        Bones {
            bones: list.iter().filter(|b| b.is_object()).map(Bone::read).collect(),
            vector_skinning: i64_at(v, "io").map_or(VectorSkinning::SmoothLegacy, VectorSkinning::from_file),
        }
    }

    /// Its keys as the file writes them: the list always, the vector mode unless it is the one
    /// a missing key reads as.
    pub fn keys(&self) -> Vec<(&'static str, Option<Value>)> {
        let mode = self.vector_skinning;
        vec![
            ("b", Some(Value::Array(self.bones.iter().map(Bone::json).collect()))),
            ("io", (mode != VectorSkinning::SmoothLegacy).then(|| json!(mode as i64))),
        ]
    }

    /// The longest rest length (the scale bending's distances are measured in), 0 for none.
    pub fn longest(&self) -> f32 {
        self.bones.iter().map(|b| b.length).filter(|l| l.is_finite()).fold(0.0, f32::max)
    }

    /// The name the next bone laid gets: "B" and a number, from one more than the rig holds,
    /// counting up past names taken.
    pub fn next_name(&self) -> String {
        let mut n = self.bones.len() + 1;
        loop {
            let name = format!("B{n}");
            if !self.bones.iter().any(|b| b.name == name) {
                return name;
            }
            n += 1;
        }
    }
}

/// Bones bound to layers name them by their file names: in the rigs among `effects`, each name
/// `renamed` gives another for becomes that one (a copy's rig bound to what was copied with it,
/// bound to those copies instead).
pub fn rename_bindings(effects: &mut [Effect], renamed: &HashMap<String, String>) {
    if renamed.is_empty() {
        return;
    }
    for e in effects {
        let EffectKind::Bones(rig) = &mut e.kind else { continue };
        for u in rig.bones.iter_mut().flat_map(|b| b.bound_layers.iter_mut()) {
            if let Some(new) = renamed.get(u.as_str()) {
                u.clone_from(new);
            }
        }
    }
}

/// The rig among effects `list` (a layer's): the first shown one holding bones, with its keys.
pub fn rig_of(list: &[Effect]) -> Option<(&Bones, &Keyframes)> {
    list.iter().filter(|e| e.visible).find_map(|e| match &e.kind {
        EffectKind::Bones(rig) if !rig.bones.is_empty() => Some((rig, &e.keyframes)),
        _ => None,
    })
}

/// How a layer of this kind follows its bones: pixel layers through their warp, vector and path
/// layers point by point, text and symbol layers rigidly; none for groups (what they hold is bent).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Follows {
    Warp,
    Points,
    Rigidly,
}

/// How layer `l` follows the bones reaching it.
pub fn follows(l: &DrawingLayer) -> Option<Follows> {
    if l.is_group() {
        None
    } else if l.is_vector() || l.is_path() {
        Some(Follows::Points)
    } else if l.is_text() || l.is_symbol() {
        Some(Follows::Rigidly)
    } else if l.is_pixel() {
        Some(Follows::Warp)
    } else {
        None
    }
}

/// Bone `i`'s index from channel id `id` (`name,i` for one of a bone's channel names), and the
/// name.
pub fn channel_bone(id: &str) -> Option<(&str, usize)> {
    let (name, i) = id.rsplit_once(',')?;
    CHANNELS.contains(&name).then_some(())?;
    Some((name, i.parse().ok()?))
}

impl Bones {
    /// Deletes bone `i` and its keys (from `keys`, the rig's): its children become bones of their
    /// own where they rest, their keys made over so each keeps where it put the bone at its frame
    /// (kept in their parent's lengths and turn, they would throw the bone, and the art it pulls, to
    /// the layer's corner), IK targets on it are cleared, and the bones after it (their parents,
    /// targets and keys) move down one.
    pub fn delete(&mut self, keys: &mut Keyframes, i: usize) {
        if i >= self.bones.len() {
            return;
        }
        let under: Vec<usize> =
            self.bones.iter().enumerate().filter(|(j, b)| b.parent_index(*j) == Some(i)).map(|(j, _)| j).collect();
        for j in under {
            self.reparent(keys, j, None);
        }
        let rest = pose::Pose::rest(self).rest;
        let gone = i as i64;
        for (j, b) in self.bones.iter_mut().enumerate() {
            if b.parent == gone {
                if let Some(at) = rest.get(j) {
                    (b.position, b.rotation, b.length) = (at.head, at.rotation, at.length);
                }
                b.parent = NONE;
            } else if b.parent > gone {
                b.parent -= 1;
            }
            let t = &mut b.constraints.ik_target;
            if *t == gone {
                *t = NONE;
            } else if *t > gone {
                *t -= 1;
            }
        }
        self.bones.remove(i);
        keys.channels.retain(|c| channel_bone(&c.id).is_none_or(|(_, j)| j != i));
        for c in &mut keys.channels {
            if let Some(id) = channel_bone(&c.id).filter(|(_, j)| *j > i).map(|(name, j)| channel(name, j - 1)) {
                c.id = id;
            }
        }
    }
}

#[cfg(test)]
mod tests;
