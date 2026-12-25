//! Keyframes: a layer's properties changing over its drawing's frames. Each property with keys is
//! a channel of values at frames (counted from 0 at the drawing's first frame), each key with the
//! curve that carries the value on to the next key.

use std::collections::HashMap;

use serde_json::{Map, Value};

use crate::colour::Rgba;
use crate::easing::{EaseKind, Easing};
use crate::geom::Vec2;
use crate::projfile::json::{f64_at, get, int, num, number};

/// The channels the file names: position (with its motion path's handles), position across and
/// down (when split), rotation (radians), scale across and down, and opacity.
pub const POSITION: &str = "pos";
pub const POSITION_X: &str = "x";
pub const POSITION_Y: &str = "y";
pub const ROTATION: &str = "rot";
pub const SCALE_X: &str = "sX";
pub const SCALE_Y: &str = "sY";
pub const OPACITY: &str = "op";

/// The kinds of value a channel holds, as the file numbers them.
pub const FLOAT: u8 = 0;
pub const INT: u8 = 1;
pub const POINT: u8 = 2;
/// A fill (`{"c": colour}` or `{"g": gradient}`), as path layers key their colours.
pub const FILL: u8 = 3;
/// An older path layer's whole path, kept as read.
pub const LEGACY_PATH: u8 = 4;
pub const RGB: u8 = 5;
pub const RGBA: u8 = 6;

/// The most keys read into one channel.
const MOST_KEYS: usize = 100_000;

/// A key's value.
#[derive(Clone, Debug, PartialEq)]
pub enum KeyValue {
    Float(f32),
    Int(i64),
    /// A position, with its motion path's handles (relative to it) toward the keys either side.
    Point {
        at: Vec2,
        inward: Vec2,
        outward: Vec2,
    },
    /// A kind we don't animate, kept as read.
    Other(Value),
}

impl KeyValue {
    fn read(kind: u8, v: &Value) -> KeyValue {
        let pair = |v: Option<&Value>| -> Option<Vec2> {
            let a = v?.as_array()?;
            let p = Vec2::new(number(a.first()?)? as f32, number(a.get(1)?)? as f32);
            p.is_finite().then_some(p)
        };
        match kind {
            FLOAT => number(v).map_or_else(|| KeyValue::Other(v.clone()), |x| KeyValue::Float(x as f32)),
            INT => int(v).map_or_else(|| KeyValue::Other(v.clone()), KeyValue::Int),
            POINT => match pair(get(v, "p")) {
                Some(at) => KeyValue::Point {
                    at,
                    inward: pair(get(v, "i")).unwrap_or_default(),
                    outward: pair(get(v, "o")).unwrap_or_default(),
                },
                None => KeyValue::Other(v.clone()),
            },
            _ => KeyValue::Other(v.clone()),
        }
    }

    fn json(&self) -> Value {
        match self {
            KeyValue::Float(x) => num(*x),
            KeyValue::Int(i) => Value::from(*i),
            KeyValue::Point { at, inward, outward } => {
                let mut m = Map::new();
                m.insert("p".into(), Value::Array(vec![num(at.x), num(at.y)]));
                for (k, d) in [("i", inward), ("o", outward)] {
                    if *d != Vec2::ZERO {
                        m.insert(k.into(), Value::Array(vec![num(d.x), num(d.y)]));
                    }
                }
                Value::Object(m)
            }
            KeyValue::Other(v) => v.clone(),
        }
    }
}

/// How near a whole number a tweened value counts as on it.
const WHOLE_SLACK: f64 = 1e-3;

/// A whole-number property's value (a symbol's Time) from its keys' tween `v`: cut down to a whole
/// number, but one the tween lands on stays (its arithmetic can leave it a hair under, which would
/// show the frame before twice and skip this one).
pub fn whole(v: f32) -> f64 {
    let v = f64::from(v);
    if (v - v.round()).abs() < WHOLE_SLACK { v.round() } else { v.trunc() }
}

/// One key: its frame (from 0 at the drawing's start), value and curve on to the next.
#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub frame: i64,
    pub value: KeyValue,
    pub easing: Easing,
}

/// One property's keys, in frame order.
#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub id: String,
    pub kind: u8,
    pub keys: Vec<Key>,
}

impl Channel {
    pub fn new(id: &str, kind: u8) -> Channel {
        Channel { id: id.to_owned(), kind, keys: Vec::new() }
    }

    /// The key at `frame`, if any.
    pub fn key_at(&self, frame: i64) -> Option<usize> {
        self.keys.iter().position(|k| k.frame == frame)
    }

    /// Whether the keys come round again past the last of them: it loops, back over a key before
    /// it (a looping key with none before it holds its own value).
    pub fn repeats(&self) -> bool {
        self.keys.len() > 1 && self.keys.last().is_some_and(|k| k.easing.kind == EaseKind::Loop && k.easing.looped >= 1)
    }

    /// The keys around `frame` and how far along between them it is (eased), with a loop's keys
    /// repeating; `(i, None)` where key `i` holds.
    fn place(&self, frame: i64) -> Option<(usize, Option<(usize, f32)>)> {
        let n = self.keys.len();
        if n == 0 {
            return None;
        }
        let last_at_or_before = |f: i64| self.keys.iter().rposition(|k| k.frame <= f).unwrap_or(0);
        let mut f = frame;
        let mut i = last_at_or_before(f);
        let key = self.keys.get(i)?;
        if key.easing.kind == EaseKind::Loop && f != key.frame && f > key.frame {
            let back = usize::try_from(key.easing.looped).unwrap_or(1).min(i);
            if back < 1 {
                return Some((i, None));
            }
            let start = self.keys.get(i - back)?.frame;
            let period = key.frame - start + 1;
            if period < 1 {
                return Some((i, None));
            }
            f = start + (f - key.frame - 1).rem_euclid(period);
            i = last_at_or_before(f);
        }
        let key = self.keys.get(i)?;
        if f < key.frame {
            return Some((i, None));
        }
        match self.keys.get(i + 1) {
            Some(next) => {
                let e = key.easing.at_frame(key.frame, next.frame, f);
                Some((i, Some((i + 1, e))))
            }
            None => Some((i, None)),
        }
    }

    /// The values of the keys around `frame` and how far along from the first to the second it is
    /// (eased): the first alone where it holds.
    pub fn span_at(&self, frame: i64) -> Option<(&KeyValue, Option<(&KeyValue, f32)>)> {
        let (i, next) = self.place(frame)?;
        let a = &self.keys.get(i)?.value;
        Some((a, next.and_then(|(j, e)| Some((&self.keys.get(j)?.value, e)))))
    }

    /// The value at `frame`, if the channel holds floats and has keys.
    pub fn float_at(&self, frame: i64) -> Option<f32> {
        let (i, next) = self.place(frame)?;
        let a = match self.keys.get(i)?.value {
            KeyValue::Float(x) => x,
            KeyValue::Int(x) => x as f32,
            _ => return None,
        };
        let Some((j, e)) = next else { return Some(a) };
        let b = match self.keys.get(j)?.value {
            KeyValue::Float(x) => x,
            KeyValue::Int(x) => x as f32,
            _ => return Some(a),
        };
        Some(a + (b - a) * e)
    }

    /// The position at `frame`, along the motion path, if the channel holds positions.
    pub fn point_at(&self, frame: i64) -> Option<Vec2> {
        let (i, next) = self.place(frame)?;
        let KeyValue::Point { at: a, outward, .. } = self.keys.get(i)?.value else { return None };
        let Some((j, e)) = next else { return Some(a) };
        let KeyValue::Point { at: b, inward, .. } = self.keys.get(j)?.value else { return Some(a) };
        if outward == Vec2::ZERO && inward == Vec2::ZERO {
            return Some(a + (b - a) * e);
        }
        Some(along_by_length(a, a + outward, b + inward, b, e))
    }

    /// The colour at `frame`, if the channel holds colours (`{"r","g","b"}`, with `"a"` for
    /// RGBA) and has keys: mixed in OKLab between keys, alpha straight.
    pub fn colour_at(&self, frame: i64) -> Option<Rgba> {
        let colour = |v: &KeyValue| match v {
            KeyValue::Other(v) if v.is_object() => {
                let part = |k: &str, d: f64| f64_at(v, k).unwrap_or(d) as f32;
                Some(Rgba::new(part("r", 0.0), part("g", 0.0), part("b", 0.0), part("a", 1.0)).clamped())
            }
            _ => None,
        };
        let (i, next) = self.place(frame)?;
        let a = colour(&self.keys.get(i)?.value)?;
        let Some((j, e)) = next else { return Some(a) };
        let Some(b) = self.keys.get(j).and_then(|k| colour(&k.value)) else { return Some(a) };
        Some(crate::colour::mix_oklab(a, b, e))
    }

    /// Sets the value at `frame`: the key there changed, or a new key with `easing`.
    pub fn set(&mut self, frame: i64, value: KeyValue, easing: &Easing) {
        match self.keys.binary_search_by_key(&frame, |k| k.frame) {
            Ok(i) => {
                if let Some(k) = self.keys.get_mut(i) {
                    k.value = value;
                }
            }
            Err(i) => self.keys.insert(i, Key { frame, value, easing: easing.clone() }),
        }
    }

    /// Takes away the key at `frame`; false if there was none.
    pub fn remove(&mut self, frame: i64) -> bool {
        let before = self.keys.len();
        self.keys.retain(|k| k.frame != frame);
        self.keys.len() != before
    }

    /// Moves the key at `from` to `to` (one already there gives way). False if there was none.
    pub fn move_key(&mut self, from: i64, to: i64) -> bool {
        let Some(i) = self.key_at(from) else { return false };
        if from == to {
            return true;
        }
        let mut key = self.keys.remove(i);
        key.frame = to;
        self.keys.retain(|k| k.frame != to);
        let at = self.keys.partition_point(|k| k.frame < to);
        self.keys.insert(at, key);
        true
    }
}

/// The point at share `e` of the length of the cubic `p0 p1 p2 p3`, carried on along its end
/// directions beyond 0 and 1.
fn along_by_length(p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2, e: f32) -> Vec2 {
    const STEPS: usize = 256;
    let at = |t: f32| crate::vector::path::cubic(p0, p1, p2, p3, t);
    let mut lengths = Vec::with_capacity(STEPS + 1);
    let mut total = 0.0f32;
    let mut prev = p0;
    lengths.push(0.0);
    for s in 1..=STEPS {
        let q = at(s as f32 / STEPS as f32);
        total += q.distance(prev);
        lengths.push(total);
        prev = q;
    }
    if total <= 0.0 {
        return p0 + (p3 - p0) * e;
    }
    if e <= 0.0 {
        let d = (if p1 != p0 { p1 } else { p2 } - p0).normalized_or(Vec2::ZERO);
        return p0 + d * (e * total);
    }
    if e >= 1.0 {
        let d = (p3 - if p2 != p3 { p2 } else { p1 }).normalized_or(Vec2::ZERO);
        return p3 + d * ((e - 1.0) * total);
    }
    let want = e * total;
    let s = lengths.partition_point(|l| *l < want).clamp(1, STEPS);
    let (l0, l1) = (lengths.get(s - 1).copied().unwrap_or(0.0), lengths.get(s).copied().unwrap_or(total));
    let k = if l1 > l0 { (want - l0) / (l1 - l0) } else { 0.0 };
    at((s as f32 - 1.0 + k) / STEPS as f32)
}

/// A layer's channels, in the order read.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Keyframes {
    pub channels: Vec<Channel>,
}

impl Keyframes {
    pub fn is_empty(&self) -> bool {
        self.channels.iter().all(|c| c.keys.is_empty())
    }

    pub fn channel(&self, id: &str) -> Option<&Channel> {
        self.channels.iter().find(|c| c.id == id && !c.keys.is_empty())
    }

    /// The channels `ids` name that have keys, in the order named. (Many are found at once: a mesh
    /// keyed at hundreds of points has two channels for each.)
    pub fn channels_of<S: AsRef<str>>(&self, ids: &[S]) -> Vec<&Channel> {
        if ids.len() < 16 {
            return ids.iter().filter_map(|id| self.channel(id.as_ref())).collect();
        }
        let mut by_id: HashMap<&str, &Channel> = HashMap::with_capacity(self.channels.len());
        for c in self.channels.iter().filter(|c| !c.keys.is_empty()) {
            by_id.entry(c.id.as_str()).or_insert(c);
        }
        ids.iter().filter_map(|id| by_id.get(id.as_ref()).copied()).collect()
    }

    /// The frames of every key of the channels `ids` name, channel by channel.
    pub fn frames_of(&self, ids: &[String]) -> Vec<i64> {
        self.channels_of(ids).into_iter().flat_map(|c| c.keys.iter().map(|k| k.frame)).collect()
    }

    /// Every key moved `by` frames.
    pub fn shift(&mut self, by: i64) {
        for k in self.channels.iter_mut().flat_map(|c| c.keys.iter_mut()) {
            k.frame = k.frame.saturating_add(by);
        }
    }

    /// The channel `id` to change, made (of `kind`) if missing.
    pub fn channel_mut(&mut self, id: &str, kind: u8) -> Option<&mut Channel> {
        if !self.channels.iter().any(|c| c.id == id) {
            self.channels.push(Channel::new(id, kind));
        }
        self.channels.iter_mut().find(|c| c.id == id)
    }

    /// Runs `f` on each channel `wanted` names, in turn, with what goes with it: the channel as
    /// [`Keyframes::channel_mut`] gives it, made (of its kind) if missing. (All are found in one go: a
    /// path or a mesh has a channel or two for each of its points, thousands of them.)
    pub fn channels_mut<'a, T>(
        &mut self,
        wanted: impl IntoIterator<Item = (&'a str, u8, T)>,
        mut f: impl FnMut(&mut Channel, T),
    ) {
        let wanted: Vec<(&str, u8, T)> = wanted.into_iter().collect();
        let mut places: HashMap<&str, Option<usize>> = wanted.iter().map(|(id, ..)| (*id, None)).collect();
        for (i, c) in self.channels.iter().enumerate() {
            if let Some(place) = places.get_mut(c.id.as_str()) {
                place.get_or_insert(i);
            }
        }
        for (id, kind, with) in wanted {
            let place = places.entry(id).or_default();
            let i = *place.get_or_insert_with(|| {
                self.channels.push(Channel::new(id, kind));
                self.channels.len() - 1
            });
            if let Some(c) = self.channels.get_mut(i) {
                f(c, with);
            }
        }
    }

    /// A float property's value at `frame`: its channel's, when it has keys.
    pub fn float_at(&self, id: &str, frame: i64) -> Option<f32> {
        self.channel(id)?.float_at(frame)
    }

    /// Reads the file's `K`: channel names and channels in turn.
    pub fn read(v: Option<&Value>) -> Keyframes {
        let Some(items) = v.and_then(Value::as_array) else { return Keyframes::default() };
        let mut channels = Vec::new();
        for [name, data] in items.as_chunks::<2>().0 {
            let Some(id) = name.as_str() else { continue };
            let kind = get(data, "t").and_then(int).and_then(|t| u8::try_from(t).ok()).unwrap_or(FLOAT);
            let list = |k: &str| get(data, k).and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
            let (frames, easings, values) = (list("f"), list("e"), list("v"));
            let mut keys: Vec<Key> = frames
                .iter()
                .take(MOST_KEYS)
                .enumerate()
                .filter_map(|(i, f)| {
                    Some(Key {
                        frame: int(f)?,
                        value: values.get(i).map_or(KeyValue::Other(Value::Null), |v| KeyValue::read(kind, v)),
                        easing: easings.get(i).map(Easing::from_json).unwrap_or_default(),
                    })
                })
                .collect();
            keys.sort_by_key(|k| k.frame);
            keys.dedup_by_key(|k| k.frame);
            channels.push(Channel { id: id.to_owned(), kind, keys });
        }
        Keyframes { channels }
    }

    /// The file's `K`.
    pub fn json(&self) -> Value {
        let mut out = Vec::with_capacity(self.channels.len() * 2);
        for c in &self.channels {
            let mut m = Map::new();
            m.insert("f".into(), Value::Array(c.keys.iter().map(|k| Value::from(k.frame)).collect()));
            m.insert("e".into(), Value::Array(c.keys.iter().map(|k| k.easing.to_json()).collect()));
            m.insert("t".into(), Value::from(c.kind));
            m.insert("v".into(), Value::Array(c.keys.iter().map(|k| k.value.json()).collect()));
            out.push(Value::String(c.id.clone()));
            out.push(Value::Object(m));
        }
        Value::Array(out)
    }

    /// An older record's channel kept inline (`{"v":1,"k":[{"f","vl","e"}…]}`) as a channel, when it
    /// has more than one key (one key is only the plain value).
    pub fn from_inline(id: &str, v: Option<&Value>) -> Option<Channel> {
        let keys = get(v?, "k")?.as_array()?;
        if keys.len() < 2 {
            return None;
        }
        let mut c = Channel::new(id, FLOAT);
        for k in keys.iter().take(MOST_KEYS) {
            let (Some(frame), Some(x)) = (get(k, "f").and_then(int), f64_at(k, "vl")) else { continue };
            let easing = get(k, "e").map(Easing::from_json).unwrap_or_default();
            c.set(frame, KeyValue::Float(x as f32), &easing);
        }
        Some(c)
    }

    /// As [`Keyframes::from_inline`] for an RGB colour kept inline (each key's `vl` a
    /// `{"r","g","b"}`), as an [`RGB`] channel.
    pub fn from_inline_colour(id: &str, v: Option<&Value>) -> Option<Channel> {
        let keys = get(v?, "k")?.as_array()?;
        if keys.len() < 2 {
            return None;
        }
        let mut c = Channel::new(id, RGB);
        for k in keys.iter().take(MOST_KEYS) {
            let (Some(frame), Some(colour)) = (get(k, "f").and_then(int), get(k, "vl").filter(|c| c.is_object()))
            else {
                continue;
            };
            let easing = get(k, "e").map(Easing::from_json).unwrap_or_default();
            c.set(frame, KeyValue::Other(colour.clone()), &easing);
        }
        Some(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::easing::EaseMode;
    use serde_json::json;

    fn linear() -> Easing {
        Easing::new(EaseKind::Linear)
    }

    #[test]
    fn many_channels_are_found_at_once_as_one_by_one() {
        let mut k = Keyframes::default();
        for i in 0..60i64 {
            let c = k.channel_mut(&format!("cx,{i}"), FLOAT).unwrap();
            // every third without keys
            if i % 3 != 0 {
                c.set(i, KeyValue::Float(i as f32), &linear());
                c.set(i + 100, KeyValue::Float(0.0), &linear());
            }
        }
        for n in [3, 70] {
            let ids: Vec<String> = (0..n).rev().map(|i| format!("cx,{i}")).collect();
            let one: Vec<&Channel> = ids.iter().filter_map(|id| k.channel(id)).collect();
            assert_eq!(k.channels_of(&ids), one, "{n}");
            let frames: Vec<i64> = one.iter().flat_map(|c| c.keys.iter().map(|k| k.frame)).collect();
            assert_eq!(k.frames_of(&ids), frames, "{n}");
            assert!(!frames.is_empty());
        }
    }

    #[test]
    fn many_channels_are_changed_at_once_as_one_by_one() {
        // some there (one without keys, one id twice), some not; one asked for twice
        let mut start = Keyframes::default();
        for i in [3, 1, 7] {
            start.channel_mut(&format!("cp,0,{i}"), FLOAT).unwrap().set(5, KeyValue::Float(i as f32), &linear());
        }
        start.channels.push(Channel::new("cp,0,4", FLOAT));
        start.channels.push(Channel::new("cp,0,3", FLOAT));
        let ids: Vec<String> = [0, 1, 2, 3, 4, 2, 9].iter().map(|i| format!("cp,0,{i}")).collect();
        let set = |c: &mut Channel, v: usize| c.set(v as i64, KeyValue::Float(v as f32), &linear());
        let mut one = start.clone();
        for (v, id) in ids.iter().enumerate() {
            set(one.channel_mut(id, POINT).unwrap(), v);
        }
        let mut all = start.clone();
        all.channels_mut(ids.iter().enumerate().map(|(v, id)| (id.as_str(), POINT, v)), set);
        assert_eq!(all, one);
        assert_eq!(all.channels.len(), 8);
        start.channels_mut([], |_, (): ()| panic!("none wanted"));
    }

    fn floats(pairs: &[(i64, f32)], easing: &Easing) -> Channel {
        let mut c = Channel::new(OPACITY, FLOAT);
        for &(f, v) in pairs {
            c.set(f, KeyValue::Float(v), easing);
        }
        c
    }

    #[test]
    fn values_hold_before_the_first_key_and_after_the_last_and_tween_between() {
        let c = floats(&[(5, 1.0), (15, 0.0)], &linear());
        assert_eq!(c.float_at(0), Some(1.0));
        assert_eq!(c.float_at(5), Some(1.0));
        assert_eq!(c.float_at(10), Some(0.5));
        assert_eq!(c.float_at(15), Some(0.0));
        assert_eq!(c.float_at(99), Some(0.0));
        // one key: that value everywhere
        assert_eq!(floats(&[(5, 0.5)], &linear()).float_at(0), Some(0.5));
        assert_eq!(Channel::new(OPACITY, FLOAT).float_at(3), None);
    }

    #[test]
    fn the_earlier_keys_curve_carries_the_value_and_may_overshoot() {
        let mut c = floats(&[(0, 0.0), (10, 1.0)], &linear());
        c.keys[0].easing = Easing { mode: EaseMode::In, ..Easing::new(EaseKind::Quadratic) };
        assert!((c.float_at(5).unwrap() - 0.25).abs() < 1e-5);
        c.keys[0].easing = Easing::new(EaseKind::Hold);
        assert_eq!(c.float_at(9), Some(0.0));
        assert_eq!(c.float_at(10), Some(1.0));
        c.keys[0].easing = Easing { mode: EaseMode::Out, ..Easing::new(EaseKind::Back) };
        assert!((1..10).any(|f| c.float_at(f).unwrap() > 1.0));
    }

    #[test]
    fn a_loop_repeats_the_keys_before_it() {
        let mut c = floats(&[(0, 0.0), (4, 1.0)], &linear());
        c.keys[1].easing = Easing::new(EaseKind::Loop);
        // period 5 (frames 0..4): frame 5 shows frame 0, frame 7 frame 2, frame 10 frame 0 again
        assert_eq!(c.float_at(5), Some(0.0));
        assert_eq!(c.float_at(7), Some(0.5));
        assert_eq!(c.float_at(9), Some(1.0));
        assert_eq!(c.float_at(10), Some(0.0));
        // a loop with nothing before it holds
        let mut alone = floats(&[(3, 0.7)], &linear());
        alone.keys[0].easing = Easing::new(EaseKind::Loop);
        assert_eq!(alone.float_at(9), Some(0.7));
    }

    #[test]
    fn positions_move_straight_or_along_their_path_by_length() {
        let mut c = Channel::new(POSITION, POINT);
        let p = |x: f32, y: f32| KeyValue::Point { at: Vec2::new(x, y), inward: Vec2::ZERO, outward: Vec2::ZERO };
        c.set(0, p(100.0, 200.0), &linear());
        c.set(10, p(300.0, 200.0), &linear());
        assert_eq!(c.point_at(5), Some(Vec2::new(200.0, 200.0)));
        // bent upward: halfway along the length is the top of a symmetric arc
        if let KeyValue::Point { outward, .. } = &mut c.keys[0].value {
            *outward = Vec2::new(60.0, -80.0);
        }
        if let KeyValue::Point { inward, .. } = &mut c.keys[1].value {
            *inward = Vec2::new(-60.0, -80.0);
        }
        let mid = c.point_at(5).unwrap();
        assert!((mid.x - 200.0).abs() < 0.5 && mid.y < 150.0, "{mid:?}");
    }

    #[test]
    fn keys_are_set_moved_and_removed_in_order() {
        let mut c = floats(&[(10, 1.0), (0, 0.0)], &linear());
        assert_eq!(c.keys.iter().map(|k| k.frame).collect::<Vec<_>>(), vec![0, 10]);
        c.set(10, KeyValue::Float(0.5), &linear());
        assert_eq!(c.keys.len(), 2);
        assert!(c.move_key(0, 10));
        assert_eq!(c.keys.len(), 1);
        assert_eq!(c.keys[0].value, KeyValue::Float(0.0));
        assert!(c.remove(10));
        assert!(!c.remove(10));
    }

    #[test]
    fn the_file_keeps_channels_as_names_and_lists_in_turn() {
        let v = json!([
            "pos", {"f": [0, 10], "e": [{"tp": 0}, {"tp": 0}], "t": 2, "v": [{"p": [100, 200]}, {"p": [300, 200], "i": [-60, -80]}]},
            "op", {"f": [5], "e": [{"tp": 2}], "t": 0, "v": [0.5]},
            "co", {"f": [0], "e": [{"tp": 0}], "t": 5, "v": [{"r": 1, "g": 0, "b": 0}]}
        ]);
        let k = Keyframes::read(Some(&v));
        assert_eq!(k.channels.len(), 3);
        assert_eq!(k.float_at(OPACITY, 0), Some(0.5));
        assert_eq!(k.channel(POSITION).unwrap().point_at(10), Some(Vec2::new(300.0, 200.0)));
        assert_eq!(k.json(), v);
        // odd lists and bad parts read as far as they go
        let odd = Keyframes::read(Some(&json!(["op", {"f": [1, "x"], "e": [], "t": 0, "v": [0.2]}, "x"])));
        assert_eq!(odd.channels.len(), 1);
        assert_eq!(odd.channels[0].keys.len(), 1);
        assert!(Keyframes::read(None).is_empty());
    }

    #[test]
    fn an_older_inline_channel_with_keys_becomes_a_channel() {
        let key = |f: i64, v: f64| json!({"v": 1, "f": f, "vl": v, "e": {"md": 2, "tp": 0}});
        let two = json!({"v": 1, "k": [key(0, 1.0), key(8, 0.2)]});
        let c = Keyframes::from_inline(OPACITY, Some(&two)).unwrap();
        assert_eq!(c.keys.len(), 2);
        assert!((c.float_at(4).unwrap() - 0.6).abs() < 1e-5);
        assert!(Keyframes::from_inline(OPACITY, Some(&json!({"v": 1, "k": [key(0, 1.0)]}))).is_none());
    }
}
