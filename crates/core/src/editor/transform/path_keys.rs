//! The motion path's keys. Each position key of the target shows on its motion path (the key's
//! position is in the target's parent's space, its handles relative to it). A tap picks a key (the
//! others dim); a second tap on the picked one opens its menu (how its handles go together, or
//! Delete); a tap on one of its handles' knobs opens a menu that takes that handle away. Any key
//! can be dragged: its position follows the finger at its own frame, its handles riding along,
//! snapped to the other keys, the other layers and the canvas while snapping is on. A knob
//! dragged moves its handle, the other one following as the two went together when the drag
//! began (mirrored, kept on one line, or not at all; not at all while a second finger is down).
//! Nothing is keyed but the key itself, and the last key can't be taken while the frame is past it.
//! Keys that lie over one another (a layer keyed twice before it was moved, or that comes back to
//! where it was) are told apart by the frame: a press there is the current frame's.

use crate::editor::Step;
use tooncraft_engine::geom::{Affine, Vec2};
use tooncraft_engine::keyframes::{self, KeyValue, Keyframes};

use super::{
    Drag, Editor, Grab, HIT_PADDING, PATH_KEY_MENU_WIDTH, PATH_KNOB_MENU_WIDTH, PATH_POINT_BOX, SNAP_DISTANCE, Target,
    Targets, TransformAction, TransformMenu, TransformMenuItem, guide_x, guide_y,
};

/// How a key's two handles go together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Joint {
    /// Each its own way (or one of them none).
    Apart,
    /// On one line through the key, each its own length.
    Line,
    /// Each the other's mirror.
    Mirror,
}

/// Handles closer than this to one line (radians) go together; with lengths within this share
/// of the longer they mirror each other.
const LINE_ANGLE: f32 = 0.05;
const MIRROR_LENGTHS: f32 = 0.01;
/// Handles made for a key without any reach this share of the way between its neighbours.
const AUTO_REACH: f32 = 0.25;
/// Asymmetric leaves the outward handle this much longer than the inward one; Disconnected
/// turns it this far (radians).
const ASYMMETRIC_STRETCH: f32 = 1.03;
const DISCONNECTED_TURN: f32 = 10.0 * std::f32::consts::PI / 180.0;

/// How handles `inward` and `outward` go together.
pub(crate) fn joint(inward: Vec2, outward: Vec2) -> Joint {
    let (li, lo) = (inward.length(), outward.length());
    if li == 0.0 || lo == 0.0 {
        return Joint::Apart;
    }
    let cos = (inward.dot(outward * -1.0) / (li * lo)).clamp(-1.0, 1.0);
    if cos.acos() >= LINE_ANGLE {
        Joint::Apart
    } else if (li - lo).abs() < MIRROR_LENGTHS * li.max(lo) {
        Joint::Mirror
    } else {
        Joint::Line
    }
}

/// The handles a knob dragged to `to` (the key at `at`, its handles `inward` and `outward`) leaves:
/// the dragged one reaching the finger, the other following by `joint`.
pub(crate) fn pulled(to: Vec2, at: Vec2, inward: Vec2, outward: Vec2, out: bool, joint: Joint) -> (Vec2, Vec2) {
    let reach = to - at;
    let other = if out { inward } else { outward };
    let follows = if reach == Vec2::ZERO {
        other
    } else {
        match joint {
            Joint::Mirror => reach * -1.0,
            Joint::Line => reach.normalized_or(Vec2::ZERO) * -other.length(),
            Joint::Apart => other,
        }
    };
    if out { (follows, reach) } else { (reach, follows) }
}

/// Handles for key `k` of `keys` (positions) that has none: along the line from the key before
/// it to the one after (from or to itself at the ends), a quarter of that each way.
fn auto_handles(keys: &[Vec2], k: usize) -> (Vec2, Vec2) {
    let at = keys.get(k).copied().unwrap_or(Vec2::ZERO);
    let prev = k.checked_sub(1).and_then(|j| keys.get(j)).copied();
    let next = keys.get(k + 1).copied();
    let mut d = match (prev, next) {
        (Some(a), Some(b)) => b - a,
        (None, Some(b)) => b - at,
        (Some(a), None) => at - a,
        (None, None) => Vec2::ZERO,
    };
    // the neighbours on one spot: across the way in
    if d == Vec2::ZERO
        && let Some(a) = prev
    {
        let w = at - a;
        d = Vec2::new(-w.y, w.x);
    }
    (d * -AUTO_REACH, d * AUTO_REACH)
}

/// Symmetric: handles made where there are none, one mirroring the other where only it is, else
/// the outward one mirroring the inward one.
pub(crate) fn symmetric(inward: Vec2, outward: Vec2, auto: impl FnOnce() -> (Vec2, Vec2)) -> (Vec2, Vec2) {
    match (inward == Vec2::ZERO, outward == Vec2::ZERO) {
        (true, true) => auto(),
        (true, false) => (outward * -1.0, outward),
        _ => (inward, inward * -1.0),
    }
}

pub(crate) fn turned(v: Vec2, angle: f32) -> Vec2 {
    let (s, c) = angle.sin_cos();
    Vec2::new(v.x * c - v.y * s, v.y * c + v.x * s)
}

/// A menu the motion path opened: on key `key`, or on one of its knobs (the outward one when
/// true).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PathMenu {
    pub key: usize,
    pub knob: Option<bool>,
}

/// One position key: its frame, position and handles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PathKey {
    pub frame: i64,
    pub at: Vec2,
    pub inward: Vec2,
    pub outward: Vec2,
}

/// The motion path's keys as the screen shows them.
pub(super) struct PathPoints {
    pub keys: Vec<PathKey>,
    /// Each key's place on the screen (pixels).
    pub screen: Vec<Vec2>,
    /// How many of the keys take touches: all but the last while the frame is past it.
    pub touchable: usize,
    /// The key on the current frame.
    pub current: Option<usize>,
    /// Where the target itself is at the frame, on the screen.
    pub here: Vec2,
    /// The map from the target's parent to the screen.
    pub parent: Affine,
}

impl PathPoints {
    /// The picked key's knobs on the screen, with which handle each is (the outward one when
    /// true): one for each handle it has, while it takes touches.
    pub(super) fn knobs(&self, picked: Option<usize>) -> Vec<(bool, Vec2)> {
        let Some(k) = picked.filter(|k| *k < self.touchable) else { return Vec::new() };
        let Some(key) = self.keys.get(k) else { return Vec::new() };
        [(false, key.inward), (true, key.outward)]
            .into_iter()
            .filter(|(_, d)| *d != Vec2::ZERO)
            .map(|(out, d)| (out, self.parent.apply(key.at + d)))
            .collect()
    }

    /// The key a press nearest key `k` takes, keys no further than `apart` from it lying over it:
    /// the current frame's where that is one of them. With no key on the frame, and the target
    /// itself where two keys or more lie, none: the press moves the target, on its own frame.
    fn taken(&self, k: usize, apart: f32) -> Option<usize> {
        let at = *self.screen.get(k)?;
        let over = |p: Vec2| p.distance(at) <= apart;
        match self.current.and_then(|c| Some((c, *self.screen.get(c)?))) {
            Some((c, p)) => Some(if over(p) { c } else { k }),
            None if over(self.here) && self.screen.iter().filter(|p| over(**p)).count() > 1 => None,
            None => Some(k),
        }
    }
}

impl Editor {
    /// Target `t`'s position keys as the motion path shows them (none unless it shows: the option
    /// on, and two keys or more, every one a position).
    pub(super) fn path_points(&self, t: Target) -> Option<PathPoints> {
        if !self.xf.motion_path {
            return None;
        }
        let (_, plain, keys, local) = self.target_parts(t)?;
        let now = plain.tweened(keys, local).position;
        let c = keys.channel(keyframes::POSITION).filter(|c| c.keys.len() >= 2)?;
        let keys: Vec<PathKey> = c
            .keys
            .iter()
            .filter_map(|k| match k.value {
                KeyValue::Point { at, inward, outward } => Some(PathKey { frame: k.frame, at, inward, outward }),
                _ => None,
            })
            .collect();
        if keys.len() != c.keys.len() {
            return None;
        }
        let (parent, _) = self.target_maps(t)?;
        let screen = keys.iter().map(|k| parent.apply(k.at)).collect();
        let last = keys.last()?.frame;
        let touchable = if local > last { keys.len() - 1 } else { keys.len() };
        let current = keys.iter().position(|k| k.frame == local);
        Some(PathPoints { keys, screen, touchable, current, here: parent.apply(now), parent })
    }

    /// What a press at screen point `at` takes on target `t`'s motion path: the key or knob nearest
    /// it among those whose touch square holds it (of keys lying over one another the current
    /// frame's, see [`PathPoints::taken`]).
    pub(super) fn path_grab(&self, t: Target, at: Vec2) -> Option<Grab> {
        let pp = self.path_points(t)?;
        let reach = (PATH_POINT_BOX / 2.0 + HIT_PADDING) * self.reach_density();
        let mut best: Option<(f32, Grab)> = None;
        let mut consider = |p: Vec2, g: Grab| {
            if (at.x - p.x).abs() <= reach && (at.y - p.y).abs() <= reach {
                let d = at.distance(p);
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, g));
                }
            }
        };
        for (k, p) in pp.screen.iter().enumerate().take(pp.touchable) {
            consider(*p, Grab::PathKey(k));
        }
        if let Some(k) = self.xf.path_key
            && let Some(key) = pp.keys.get(k)
        {
            let joint = joint(key.inward, key.outward);
            for (out, p) in pp.knobs(Some(k)) {
                consider(p, Grab::PathKnob { key: k, out, joint });
            }
        }
        match best?.1 {
            Grab::PathKey(k) => pp.taken(k, PATH_POINT_BOX / 2.0 * self.reach_density()).map(Grab::PathKey),
            knob => Some(knob),
        }
    }

    /// A press on the motion path goes on to screen point `at`: the key, or its handle, follows.
    pub(super) fn path_drag_to(&mut self, drag: &Drag, at: Vec2) {
        let Some(t) = drag.target else { return };
        let Some(pp) = self.path_points(t) else { return };
        let mut q = at;
        if self.xf.snapping {
            let density = self.viewport.density.max(1e-3);
            let reach = SNAP_DISTANCE * density;
            let mut targets = self.snap_targets(Some(t), &[]);
            for p in &drag.path_targets {
                targets.xs.push((p.x, p.y, p.y));
                targets.ys.push((p.y, p.x, p.x));
            }
            if let Some((d, target, _)) = Targets::nearest(&targets.xs, &[q.x], reach) {
                q.x += d;
                self.xf.guides.push(guide_x(q.x, target, (q.y, q.y)));
            }
            if let Some((d, target, _)) = Targets::nearest(&targets.ys, &[q.y], reach) {
                q.y += d;
                self.xf.guides.push(guide_y(q.y, target, (q.x, q.x)));
            }
        }
        let Some(to) = pp.parent.inverse().map(|inv| inv.apply(q)) else { return };
        match drag.grab {
            Grab::PathKey(k) => {
                self.set_path_key(t, k, |_, i, o| (to, i, o));
            }
            Grab::PathKnob { key, out, joint } => {
                let joint = if self.xf.knob_alone { Joint::Apart } else { joint };
                self.set_path_key(t, key, |a, i, o| {
                    let (i, o) = pulled(to, a, i, o, out, joint);
                    (a, i, o)
                });
            }
            _ => {}
        }
    }

    /// A tap on the motion path: a key picked (a second tap on the picked key opens its menu), or
    /// a knob's menu opened.
    pub(super) fn path_tap(&mut self, grab: Grab) {
        match grab {
            Grab::PathKey(k) => {
                if self.xf.path_key.replace(k) == Some(k) {
                    self.xf.path_menu = Some(PathMenu { key: k, knob: None });
                }
            }
            Grab::PathKnob { key, out, .. } => self.xf.path_menu = Some(PathMenu { key, knob: Some(out) }),
            _ => {}
        }
    }

    /// Whether a knob of the motion path is being dragged, or the path tool's press is (a second
    /// finger changes what either does instead of moving the canvas).
    pub(crate) fn dragging_knob(&self) -> bool {
        self.xf.drag.as_ref().is_some_and(|d| d.moved && matches!(d.grab, Grab::PathKnob { .. }))
            || self.path_dragging()
    }

    /// A second finger is down (or up again) while a knob is dragged: the other handle stays put
    /// meanwhile (for the path tool, a shape keeps square too).
    pub(crate) fn set_knob_alone(&mut self, alone: bool) {
        self.xf.knob_alone = alone;
        self.pt.alone = alone;
    }

    /// The menu the motion path opened: on the picked key (how its handles go, Delete) or on a
    /// knob (Delete), pointing at it.
    pub(super) fn path_menu(&self, t: Target) -> Option<TransformMenu> {
        let m = self.xf.path_menu?;
        let pp = self.path_points(t)?;
        let density = self.viewport.density.max(1e-3);
        let item = |action, label: &str| TransformMenuItem { action, label: label.to_owned() };
        let (at, width, groups) = match m.knob {
            Some(out) => {
                let (_, at) = pp.knobs(Some(m.key)).into_iter().find(|(o, _)| *o == out)?;
                (at, PATH_KNOB_MENU_WIDTH, vec![vec![item(TransformAction::KnobDelete, "Delete")]])
            }
            None => {
                let at = *pp.screen.get(m.key).filter(|_| m.key < pp.touchable)?;
                let kinds = vec![
                    item(TransformAction::PathCorner, "Corner"),
                    item(TransformAction::PathSymmetric, "Symmetric"),
                    item(TransformAction::PathAsymmetric, "Asymmetric"),
                    item(TransformAction::PathDisconnected, "Disconnected"),
                ];
                (at, PATH_KEY_MENU_WIDTH, vec![kinds, vec![item(TransformAction::PathDelete, "Delete")]])
            }
        };
        Some(TransformMenu { x: at.x / density, y: at.y / density, width, groups })
    }

    /// Does what menu `m` of the motion path of target `t` was picked for: one undo step.
    pub(super) fn path_action(&mut self, t: Target, m: PathMenu, action: TransformAction) -> bool {
        let Some(pp) = self.path_points(t) else { return false };
        let k = m.key;
        let Some(&key) = pp.keys.get(k) else { return false };
        let (i, o) = (key.inward, key.outward);
        let places: Vec<Vec2> = pp.keys.iter().map(|k| k.at).collect();
        let auto = || auto_handles(&places, k);
        let handles = match action {
            TransformAction::PathCorner => (Vec2::ZERO, Vec2::ZERO),
            TransformAction::PathSymmetric => symmetric(i, o, auto),
            TransformAction::PathAsymmetric => {
                let (si, _) = symmetric(i, o, auto);
                (si, si * -ASYMMETRIC_STRETCH)
            }
            TransformAction::PathDisconnected => {
                if joint(i, o) == Joint::Apart && i != Vec2::ZERO && o != Vec2::ZERO {
                    return false;
                }
                let (si, so) = symmetric(i, o, auto);
                (si, turned(so, DISCONNECTED_TURN))
            }
            TransformAction::KnobDelete => match m.knob {
                Some(true) => (i, Vec2::ZERO),
                Some(false) => (Vec2::ZERO, o),
                None => return false,
            },
            TransformAction::PathDelete => return self.step(Step::PathEdit, |e| e.delete_path_key(t, k, key.frame)),
            _ => return false,
        };
        self.step(Step::PathEdit, |e| e.set_path_key(t, k, |a, _, _| (a, handles.0, handles.1)))
    }

    /// Takes away position key `k` of target `t` (at `frame`), and its turn and scale keys there.
    fn delete_path_key(&mut self, t: Target, k: usize, frame: i64) -> bool {
        self.with_target_keys(t, |keys| {
            let mut gone = false;
            for c in &mut keys.channels {
                if c.id == keyframes::POSITION {
                    if k < c.keys.len() && c.keys.get(k).is_some_and(|key| key.frame == frame) {
                        c.keys.remove(k);
                        gone = true;
                    }
                } else if [keyframes::ROTATION, keyframes::SCALE_X, keyframes::SCALE_Y].contains(&c.id.as_str()) {
                    c.keys.retain(|key| key.frame != frame);
                }
            }
            gone
        })
    }

    /// Changes position key `k` of target `t` by `f` (its position and handles in, the new ones
    /// out), at its own frame, its easing kept. Whether it changed.
    fn set_path_key(&mut self, t: Target, k: usize, f: impl FnOnce(Vec2, Vec2, Vec2) -> (Vec2, Vec2, Vec2)) -> bool {
        let changed = self.with_target_keys(t, |keys| {
            let Some(c) = keys.channels.iter_mut().find(|c| c.id == keyframes::POSITION) else { return false };
            let Some(key) = c.keys.get_mut(k) else { return false };
            let KeyValue::Point { at, inward, outward } = key.value else { return false };
            let (at, inward, outward) = f(at, inward, outward);
            if !(at.is_finite() && inward.is_finite() && outward.is_finite()) {
                return false;
            }
            let value = KeyValue::Point { at, inward, outward };
            if key.value == value {
                return false;
            }
            key.value = value;
            true
        });
        if changed && self.target_carries_others(t) {
            self.settle_groups();
        }
        changed
    }

    /// Runs `f` on target `t`'s keys; whether it changed them.
    fn with_target_keys(&mut self, t: Target, f: impl FnOnce(&mut Keyframes) -> bool) -> bool {
        let Some((id, ..)) = self.target_parts(t) else { return false };
        match t {
            Target::Layer(_) => self
                .current_drawing_mut()
                .and_then(|d| d.layers.iter_mut().find(|l| l.id == id))
                .is_some_and(|l| f(&mut l.keyframes)),
            Target::Row(_) => self
                .clip_mut()
                .and_then(|c| c.layers.iter_mut().find(|r| r.id == id))
                .is_some_and(|r| f(&mut r.keyframes)),
        }
    }
}

#[cfg(test)]
mod tests {
    use tooncraft_engine::easing::{EaseKind, EaseMode, Easing};
    use tooncraft_engine::geom::{Affine, Vec2};
    use tooncraft_engine::keyframes::{self, Channel, Key, KeyValue};
    use tooncraft_engine::project::Project;
    use tooncraft_engine::view::View;

    use super::super::{GizmoPoint, TransformAction};
    use crate::editor::{Editor, Tool, Viewport};
    use crate::touch::{Phase, PointerEvent, PointerKind, Touches};

    fn point(at: (f32, f32), inward: (f32, f32), outward: (f32, f32)) -> KeyValue {
        KeyValue::Point {
            at: Vec2::new(at.0, at.1),
            inward: Vec2::new(inward.0, inward.1),
            outward: Vec2::new(outward.0, outward.1),
        }
    }

    /// An editor on a 200 × 100 canvas shown 1:1 at the screen's top left, a square painted at
    /// (40..60, 40..60) on a drawing ten frames long, its position keyed on frames 0, 4 and 8 at
    /// (50, 50), (100, 50) and (100, 80); the transform tool picked, snapping off.
    fn keyed() -> Editor {
        keyed_on(&[(0, 50.0, 50.0), (4, 100.0, 50.0), (8, 100.0, 80.0)])
    }

    /// The same with its position keyed at the frames and places of `at`.
    fn keyed_on(at: &[(i64, f32, f32)]) -> Editor {
        let mut e = Editor::new(Project::new("t", 200, 100, 24));
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        e.view = View::from_affine(Affine::IDENTITY);
        let black: Vec<u8> = [0, 0, 0, 255].repeat(20 * 20);
        let l = e.current_drawing_mut().and_then(|d| d.layers.get_mut(0)).unwrap();
        l.pixels.paste(40, 40, 20, 20, &black);
        l.settle_pivot();
        let mut c = Channel::new(keyframes::POSITION, keyframes::POINT);
        for &(frame, x, y) in at {
            c.keys.push(Key { frame, value: point((x, y), (0.0, 0.0), (0.0, 0.0)), easing: Easing::default() });
        }
        l.keyframes.channels.push(c);
        for _ in 0..9 {
            e.extend_drawing();
        }
        e.tap_tool(Tool::Pointer);
        e.set_transform_snapping(false);
        e
    }

    fn keys(e: &Editor, channel: &str) -> Vec<Key> {
        let l = &e.current_drawing().unwrap().layers[0];
        l.keyframes.channel(channel).map(|c| c.keys.clone()).unwrap_or_default()
    }

    fn value(e: &Editor, k: usize) -> KeyValue {
        keys(e, keyframes::POSITION)[k].value.clone()
    }

    fn handles(e: &Editor, k: usize) -> (Vec2, Vec2) {
        match value(e, k) {
            KeyValue::Point { inward, outward, .. } => (inward, outward),
            v => panic!("{v:?}"),
        }
    }

    fn tap(e: &mut Editor, at: (f32, f32)) {
        assert!(e.stroke_begin(Vec2::new(at.0, at.1), 1.0));
        e.stroke_end();
    }

    fn drag(e: &mut Editor, from: (f32, f32), to: (f32, f32)) {
        let (from, to) = (Vec2::new(from.0, from.1), Vec2::new(to.0, to.1));
        assert!(e.stroke_begin(from, 1.0));
        e.stroke_to(from.lerp(to, 0.5), 1.0);
        e.stroke_to(to, 1.0);
        e.stroke_end();
    }

    fn labels(e: &mut Editor) -> Vec<Vec<String>> {
        let m = e.transform_menu().unwrap();
        m.groups.iter().map(|g| g.iter().map(|i| i.label.clone()).collect()).collect()
    }

    #[test]
    fn the_keys_show_on_the_path_a_tap_picks_one_and_a_second_tap_opens_its_menu() {
        let mut e = keyed();
        let g = e.transform_gizmo().unwrap();
        let at = |x, y| GizmoPoint { x, y };
        assert_eq!(g.path_keys, [at(50.0, 50.0), at(100.0, 50.0), at(100.0, 80.0)]);
        assert_eq!((g.path.len(), g.path_key_picked), (9, None));
        assert!(g.path_knobs.is_empty());
        // a tap within the touch square round the middle key picks it: no menu yet
        tap(&mut e, (110.0, 58.0));
        assert_eq!(e.transform_gizmo().unwrap().path_key_picked, Some(1));
        assert!(e.transform_menu().is_none());
        // tapped again: its menu, pointing at it
        tap(&mut e, (100.0, 50.0));
        let m = e.transform_menu().unwrap();
        assert_eq!((m.x, m.y, m.width), (100.0, 50.0, 220.0));
        assert_eq!(labels(&mut e), [vec!["Corner", "Symmetric", "Asymmetric", "Disconnected"], vec!["Delete"]]);
        // a press elsewhere closes it; tapping another key picks that one
        tap(&mut e, (100.0, 80.0));
        assert!(e.transform_menu().is_none());
        assert_eq!(e.transform_gizmo().unwrap().path_key_picked, Some(2));
        // nothing was changed by the taps
        assert_eq!(value(&e, 1), point((100.0, 50.0), (0.0, 0.0), (0.0, 0.0)));
        assert_eq!(e.frame(), 1);
    }

    #[test]
    fn dragging_a_key_moves_it_at_its_own_frame_in_one_undo_step() {
        let mut e = keyed();
        let before = e.current_drawing().unwrap().layers[0].transform;
        drag(&mut e, (101.0, 52.0), (120.0, 30.0));
        // the key jumps to the finger; no other key is made or moved, the layer stays on frame 1
        assert_eq!(value(&e, 1), point((120.0, 30.0), (0.0, 0.0), (0.0, 0.0)));
        assert_eq!(keys(&e, keyframes::POSITION).iter().map(|k| k.frame).collect::<Vec<_>>(), [0, 4, 8]);
        assert_eq!(value(&e, 0), point((50.0, 50.0), (0.0, 0.0), (0.0, 0.0)));
        assert!(keys(&e, keyframes::ROTATION).is_empty());
        assert_eq!(e.current_drawing().unwrap().layers[0].transform, before);
        assert_eq!(e.transform_gizmo().unwrap().path_keys[1], GizmoPoint { x: 120.0, y: 30.0 });
        // dragging doesn't pick
        assert_eq!(e.transform_gizmo().unwrap().path_key_picked, None);
        assert!(e.undo());
        assert_eq!(value(&e, 1), point((100.0, 50.0), (0.0, 0.0), (0.0, 0.0)));
        // the key under the layer's own middle is taken before the box
        drag(&mut e, (50.0, 50.0), (60.0, 40.0));
        assert_eq!(value(&e, 0), point((60.0, 40.0), (0.0, 0.0), (0.0, 0.0)));
        assert_eq!(keys(&e, keyframes::POSITION).len(), 3);
    }

    #[test]
    fn the_last_key_takes_no_touch_while_the_frame_is_past_it() {
        let mut e = keyed();
        e.go_to_frame(10);
        // the press moves the layer instead, keying it on its frame
        drag(&mut e, (100.0, 80.0), (100.0, 90.0));
        assert_eq!(value(&e, 2), point((100.0, 80.0), (0.0, 0.0), (0.0, 0.0)));
        assert_eq!(keys(&e, keyframes::POSITION).len(), 4);
        assert!(e.undo());
        // on the last key's own frame it takes the touch
        e.go_to_frame(9);
        drag(&mut e, (100.0, 80.0), (100.0, 90.0));
        assert_eq!(value(&e, 2), point((100.0, 90.0), (0.0, 0.0), (0.0, 0.0)));
        assert_eq!(keys(&e, keyframes::POSITION).len(), 3);
    }

    /// The position keys: frame, across and down.
    fn placed(e: &Editor) -> Vec<(i64, f32, f32)> {
        let of = |k: &Key| match k.value {
            KeyValue::Point { at, .. } => (k.frame, at.x, at.y),
            _ => (k.frame, f32::NAN, f32::NAN),
        };
        keys(e, keyframes::POSITION).iter().map(of).collect()
    }

    /// Where the layer's middle stands on each of the drawing's ten frames, across.
    fn across(e: &mut Editor) -> Vec<f32> {
        (1..=10)
            .map(|f| {
                e.go_to_frame(f);
                let g = e.transform_gizmo().unwrap();
                (g.corners[0].x + g.corners[2].x) / 2.0
            })
            .collect()
    }

    /// The layer dragged from (50, 50) to the left on frame 1 and to the right on frame 5, its keys
    /// made with `easing` as the curve new keys take, then moved on frame 10 and that undone.
    fn moved_twice(easing: Easing) -> Editor {
        let mut e = keyed_on(&[]);
        e.set_keyframe_mode(true);
        e.set_default_easing(easing);
        drag(&mut e, (50.0, 50.0), (30.0, 50.0));
        e.go_to_frame(5);
        drag(&mut e, (30.0, 50.0), (110.0, 50.0));
        let keyed = placed(&e);
        assert_eq!(keyed, [(0, 30.0, 50.0), (4, 110.0, 50.0)]);
        e.go_to_frame(10);
        drag(&mut e, (110.0, 50.0), (150.0, 70.0));
        assert_eq!(placed(&e).len(), 3);
        // the key and the place it gave the layer go together: it stands where the key before says
        assert!(e.undo());
        assert_eq!(placed(&e), keyed);
        e
    }

    #[test]
    fn a_layer_moved_on_two_frames_glides_between_them_unless_its_curves_step_holds_it() {
        let quartic = |step| Easing { mode: EaseMode::Out, step, ..Easing::new(EaseKind::Quartic) };
        for easing in [Easing::default(), quartic(1)] {
            let x = across(&mut moved_twice(easing.clone()));
            assert!(x[..5].windows(2).all(|w| w[1] > w[0] + 0.1), "{easing:?}: {x:?}");
            assert_eq!((x[0], &x[4..]), (30.0, &[110.0; 6][..]), "{easing:?}");
        }
        // a step of more frames than lie between the keys: still until the next key, then there at once
        for step in [4, 100] {
            assert_eq!(across(&mut moved_twice(quartic(step))), [vec![30.0; 4], vec![110.0; 6]].concat(), "{step}");
        }
        // half of it: one place in between
        let x = across(&mut moved_twice(quartic(2)));
        assert!(x[0] == x[1] && x[1] < x[2] && x[2] == x[3] && x[3] < x[4], "{x:?}");
    }

    #[test]
    fn of_keys_over_one_another_a_press_takes_the_current_frames() {
        // away and back: the first and the last key in one place, the middle one apart
        let mut e = keyed_on(&[(0, 50.0, 50.0), (4, 120.0, 50.0), (8, 50.0, 50.0)]);
        e.go_to_frame(9);
        drag(&mut e, (50.0, 50.0), (60.0, 80.0));
        assert_eq!(placed(&e), [(0, 50.0, 50.0), (4, 120.0, 50.0), (8, 60.0, 80.0)]);
        assert!(e.undo());
        // on the first frame the first key; the middle one, apart, by itself from any frame
        e.go_to_frame(1);
        drag(&mut e, (50.0, 50.0), (60.0, 20.0));
        drag(&mut e, (120.0, 50.0), (120.0, 70.0));
        assert_eq!(placed(&e), [(0, 60.0, 20.0), (4, 120.0, 70.0), (8, 50.0, 50.0)]);
        assert!(e.undo() && e.undo());
        // the layer elsewhere, on a frame with a key of its own: the nearest, the first of the two
        e.go_to_frame(5);
        drag(&mut e, (50.0, 50.0), (60.0, 20.0));
        assert_eq!(placed(&e), [(0, 60.0, 20.0), (4, 120.0, 50.0), (8, 50.0, 50.0)]);
        // a finger can't tell keys a few pixels apart either; further apart the nearest is meant
        for (last, moved) in [(55.0, 1), (62.0, 0)] {
            let mut e = keyed_on(&[(0, 50.0, 50.0), (8, last, 50.0)]);
            e.go_to_frame(9);
            drag(&mut e, (49.0, 50.0), (60.0, 80.0));
            let mut want = [(0, 50.0, 50.0), (8, last, 50.0)];
            (want[moved].1, want[moved].2) = (60.0, 80.0);
            assert_eq!(placed(&e), want, "the last key at {last}");
        }
    }

    #[test]
    fn a_layer_on_keys_over_one_another_is_keyed_on_a_frame_between_or_past_them() {
        for frame in [5, 10] {
            for held in [(50.0, 50.0), (51.0, 51.0)] {
                let mut e = keyed_on(&[(0, 50.0, 50.0), (7, 50.0, 50.0)]);
                e.go_to_frame(frame);
                drag(&mut e, held, (held.0 + 50.0, held.1));
                let mut want = vec![(0, 50.0, 50.0), (7, 50.0, 50.0), (i64::from(frame) - 1, 100.0, 50.0)];
                want.sort_by_key(|k| k.0);
                assert_eq!(placed(&e), want, "on frame {frame} held at {held:?}");
                assert!(e.undo());
                assert_eq!(placed(&e), [(0, 50.0, 50.0), (7, 50.0, 50.0)]);
            }
        }
    }

    #[test]
    fn a_key_deleted_from_the_menu_of_keys_over_one_another_is_the_current_frames() {
        let mut e = keyed_on(&[(0, 50.0, 50.0), (8, 50.0, 50.0)]);
        e.go_to_frame(9);
        tap(&mut e, (50.0, 50.0));
        assert_eq!(e.transform_gizmo().unwrap().path_key_picked, Some(1));
        tap(&mut e, (50.0, 50.0));
        assert!(e.transform_action(TransformAction::PathDelete));
        assert_eq!(placed(&e), [(0, 50.0, 50.0)]);
    }

    #[test]
    fn a_dragged_key_snaps_to_the_other_keys_with_snapping_on() {
        let mut e = keyed();
        e.set_transform_snapping(true);
        drag(&mut e, (100.0, 50.0), (53.0, 70.0));
        assert_eq!(value(&e, 1), point((50.0, 70.0), (0.0, 0.0), (0.0, 0.0)));
    }

    #[test]
    fn the_menu_sets_how_the_handles_go_and_knobs_pull_them() {
        let mut e = keyed();
        tap(&mut e, (100.0, 50.0));
        tap(&mut e, (100.0, 50.0));
        // Symmetric on a key without handles: a quarter of the way between its neighbours each way
        assert!(e.transform_action(TransformAction::PathSymmetric));
        assert_eq!(value(&e, 1), point((100.0, 50.0), (-12.5, -7.5), (12.5, 7.5)));
        let g = e.transform_gizmo().unwrap();
        assert_eq!(g.path_knobs, [GizmoPoint { x: 87.5, y: 42.5 }, GizmoPoint { x: 112.5, y: 57.5 }]);
        // the outward knob dragged: the inward one mirrors it
        drag(&mut e, (112.5, 57.5), (130.0, 50.0));
        assert_eq!(value(&e, 1), point((100.0, 50.0), (-30.0, 0.0), (30.0, 0.0)));
        // Asymmetric: the outward one a little longer, on the same line
        tap(&mut e, (100.0, 50.0));
        assert!(e.transform_action(TransformAction::PathAsymmetric));
        let (inward, outward) = handles(&e, 1);
        assert_eq!(inward, Vec2::new(-30.0, 0.0));
        assert!((outward.x - 30.9).abs() < 1e-4 && outward.y == 0.0);
        // now on one line, each its own length: the inward one keeps its length as it turns
        drag(&mut e, (130.9, 50.0), (100.0, 90.0));
        let (inward, outward) = handles(&e, 1);
        assert_eq!(outward, Vec2::new(0.0, 40.0));
        assert!(inward.distance(Vec2::new(0.0, -30.0)) < 1e-4);
        // Disconnected: mirrored, then the outward one turned a little
        tap(&mut e, (100.0, 50.0));
        assert!(e.transform_action(TransformAction::PathDisconnected));
        let (inward, outward) = handles(&e, 1);
        assert!(inward.distance(Vec2::new(0.0, -30.0)) < 1e-4);
        assert!((outward.length() - 30.0).abs() < 1e-3);
        assert!((outward.y.atan2(outward.x) - 100f32.to_radians()).abs() < 1e-4);
        // apart: a knob moves alone, and Disconnected again changes nothing
        drag(&mut e, (100.0, 20.0), (80.0, 20.0));
        assert_eq!(handles(&e, 1).0, Vec2::new(-20.0, -30.0));
        tap(&mut e, (100.0, 50.0));
        assert!(!e.transform_action(TransformAction::PathDisconnected));
        // a tap on a knob: its menu, which takes that handle away
        tap(&mut e, (80.0, 20.0));
        let m = e.transform_menu().unwrap();
        assert_eq!((m.x, m.y, m.width), (80.0, 20.0, 180.0));
        assert_eq!(labels(&mut e), [vec!["Delete"]]);
        assert!(e.transform_action(TransformAction::KnobDelete));
        let (inward, outward) = handles(&e, 1);
        assert_eq!(inward, Vec2::ZERO);
        assert_ne!(outward, Vec2::ZERO);
        assert_eq!(e.transform_gizmo().unwrap().path_knobs.len(), 1);
        // Corner: none; each menu pick one undo step
        tap(&mut e, (100.0, 50.0));
        assert!(e.transform_action(TransformAction::PathCorner));
        assert_eq!(value(&e, 1), point((100.0, 50.0), (0.0, 0.0), (0.0, 0.0)));
        assert!(e.undo());
        assert_eq!(value(&e, 1), point((100.0, 50.0), (0.0, 0.0), (outward.x, outward.y)));
    }

    #[test]
    fn deleting_a_key_takes_its_turn_and_scale_keys_on_its_frame() {
        let mut e = keyed();
        {
            let l = &mut e.current_drawing_mut().unwrap().layers[0];
            let mut c = Channel::new(keyframes::ROTATION, keyframes::FLOAT);
            for frame in [0, 4] {
                c.keys.push(Key { frame, value: KeyValue::Float(0.5), easing: Easing::default() });
            }
            l.keyframes.channels.push(c);
        }
        tap(&mut e, (100.0, 50.0));
        tap(&mut e, (100.0, 50.0));
        assert!(e.transform_action(TransformAction::PathDelete));
        assert_eq!(keys(&e, keyframes::POSITION).iter().map(|k| k.frame).collect::<Vec<_>>(), [0, 8]);
        assert_eq!(keys(&e, keyframes::ROTATION).iter().map(|k| k.frame).collect::<Vec<_>>(), [0]);
        assert!(e.undo());
        assert_eq!(keys(&e, keyframes::POSITION).len(), 3);
        assert_eq!(keys(&e, keyframes::ROTATION).len(), 2);
    }

    #[test]
    fn two_keys_a_frame_apart_show_no_dots() {
        let mut e = keyed();
        {
            let l = &mut e.current_drawing_mut().unwrap().layers[0];
            let c = l.keyframes.channels.iter_mut().find(|c| c.id == keyframes::POSITION).unwrap();
            c.keys.truncate(2);
            c.keys[1].frame = 1;
        }
        let g = e.transform_gizmo().unwrap();
        assert_eq!((g.path.len(), g.path_keys.len()), (0, 2));
    }

    #[test]
    fn a_second_finger_while_a_knob_is_dragged_keeps_the_other_handle_put() {
        let mut e = keyed();
        {
            let l = &mut e.current_drawing_mut().unwrap().layers[0];
            let c = l.keyframes.channels.iter_mut().find(|c| c.id == keyframes::POSITION).unwrap();
            c.keys[1].value = point((100.0, 50.0), (-20.0, 0.0), (20.0, 0.0));
        }
        let mut touches = Touches::default();
        let mut time = 0.0;
        let mut send = |e: &mut Editor, id: u64, phase: Phase, x: f32, y: f32| {
            time += 0.1;
            let kind = PointerKind::Touch;
            let ev =
                PointerEvent { id, phase, kind, x, y, pressure: 1.0, radius: 0.0, tilt: 0.0, orientation: 0.0, time };
            touches.handle(e, ev);
        };
        tap(&mut e, (100.0, 50.0));
        let view = e.view;
        send(&mut e, 1, Phase::Down, 120.0, 50.0);
        send(&mut e, 1, Phase::Move, 125.0, 60.0);
        send(&mut e, 1, Phase::Move, 130.0, 50.0);
        // mirrored while alone
        assert_eq!(value(&e, 1), point((100.0, 50.0), (-30.0, 0.0), (30.0, 0.0)));
        // a second finger: no gesture, and the inward handle stays where it is
        send(&mut e, 2, Phase::Down, 200.0, 150.0);
        send(&mut e, 2, Phase::Move, 210.0, 160.0);
        send(&mut e, 1, Phase::Move, 140.0, 50.0);
        assert_eq!(value(&e, 1), point((100.0, 50.0), (-30.0, 0.0), (40.0, 0.0)));
        send(&mut e, 2, Phase::Up, 210.0, 160.0);
        send(&mut e, 1, Phase::Up, 140.0, 50.0);
        assert_eq!(e.view, view);
        // one undo step for the drag
        assert!(e.undo());
        assert_eq!(value(&e, 1), point((100.0, 50.0), (-20.0, 0.0), (20.0, 0.0)));
    }
}
