//! Bones: the rig's record, read and written as the file keeps it.

use serde_json::{Value, json};

use super::*;
use crate::effects::{BONES, Effect, EffectKind};
use crate::keyframes::Keyframes;

/// A two-bone arm and a loose target bone, as the file writes them (keys in the file's order of
/// our writer: sorted).
const ARM: &str = r#"{"b":[{"n":"B1","p":[400,300],"r":0,"s":200},{"cs":{"ikT":2,"maR":1.0471976,"miR":-1.0471976},"n":"B2","p":[1,0],"pa":0,"r":0.25,"s":150},{"bl":["C0FFEE00-0000-4000-8000-000000000001"],"n":"B3","p":[700,380],"r":0,"s":40,"st":0}],"io":2}"#;

/// The record's own keys as written, as one object.
fn written(rig: &Bones) -> Value {
    let mut m = serde_json::Map::new();
    for (k, v) in rig.keys() {
        if let Some(v) = v {
            m.insert(k.to_owned(), v);
        }
    }
    Value::Object(m)
}

#[test]
fn a_rig_reads_every_key_and_writes_back_byte_for_byte() {
    let v: Value = serde_json::from_str(ARM).unwrap();
    let rig = Bones::read(&v);
    assert_eq!(rig.vector_skinning, VectorSkinning::Smooth);
    assert_eq!(rig.bones.len(), 3);
    let [b1, b2, b3] = [&rig.bones[0], &rig.bones[1], &rig.bones[2]];
    assert_eq!(
        (b1.name.as_str(), b1.parent, b1.position, b1.rotation, b1.length),
        ("B1", NONE, Vec2::new(400.0, 300.0), 0.0, 200.0)
    );
    assert_eq!((b2.parent, b2.position, b2.rotation, b2.length), (0, Vec2::new(1.0, 0.0), 0.25, 150.0));
    assert_eq!(b2.constraints.limits, Some((-DEFAULT_LIMIT, DEFAULT_LIMIT)));
    assert_eq!(b2.constraints.ik_target, 2);
    assert!(!b2.constraints.independent_rotation && !b2.constraints.ignored_by_ik);
    assert_eq!(b2.constraints.max_ik_stretching, 1.0);
    assert_eq!((b3.strength, b3.bound_layers.clone()), (0.0, vec!["C0FFEE00-0000-4000-8000-000000000001".to_owned()]));
    assert!(b1.constraints.is_default() && b1.bound_layers.is_empty() && b1.strength == 1.0);
    // written again: the same text, and again from that
    let out = serde_json::to_string(&written(&rig)).unwrap();
    assert_eq!(out, ARM);
    assert_eq!(Bones::read(&serde_json::from_str(&out).unwrap()), rig);
    // who parents whom, and who targets whom
    assert_eq!((b1.parent_index(0), b2.parent_index(1), b3.parent_index(2)), (None, Some(0), None));
    assert_eq!((b2.ik_target_index(1, 3), b1.ik_target_index(0, 3)), (Some(2), None));
}

#[test]
fn missing_keys_read_as_the_file_leaves_them_out() {
    let b = Bone::read(&json!({}));
    assert_eq!(b.name, "");
    assert_eq!(b.parent, NONE);
    assert_eq!(b.position, Vec2::ZERO);
    assert_eq!((b.rotation, b.length, b.strength), (0.0, 1.0, 1.0));
    assert!(b.constraints.is_default() && b.bound_layers.is_empty() && b.extra.is_empty());
    // and written: only the position, rotation and length
    assert_eq!(b.json(), json!({"p": [0, 0], "r": 0, "s": 1}));
    // nulls and wrong kinds read as missing
    let odd = Bone::read(&json!({"n": 5, "pa": null, "p": [3], "r": "x", "s": null, "bl": [7, "L"]}));
    assert_eq!(
        (odd.name.as_str(), odd.parent, odd.position, odd.rotation, odd.length),
        ("", NONE, Vec2::new(3.0, 0.0), 0.0, 1.0)
    );
    assert_eq!(odd.bound_layers, vec!["L".to_owned()]);
    // a rig with no list has no bones; entries that aren't objects are passed over
    assert!(Bones::read(&json!({})).bones.is_empty());
    assert_eq!(Bones::read(&json!({"b": [1, {}, "x"]})).bones.len(), 1);
}

#[test]
fn the_vector_mode_reads_as_the_legacy_one_when_missing_and_is_written_unless_it_is() {
    let legacy = Bones::read(&json!({"b": []}));
    assert_eq!(legacy.vector_skinning, VectorSkinning::SmoothLegacy);
    assert_eq!(written(&legacy), json!({"b": []}));
    for (raw, mode) in [(0, VectorSkinning::SmoothLegacy), (1, VectorSkinning::Localized), (2, VectorSkinning::Smooth)]
    {
        let rig = Bones::read(&json!({"b": [], "io": raw}));
        assert_eq!(rig.vector_skinning, mode);
        let io = written(&rig).get("io").cloned();
        assert_eq!(io, (raw != 0).then(|| json!(raw)));
    }
    // a number the app doesn't have reads as missing
    assert_eq!(Bones::read(&json!({"io": 9})).vector_skinning, VectorSkinning::SmoothLegacy);
    // a new rig: no bones, the smooth mode, both written
    let EffectKind::Bones(new) = EffectKind::new(BONES) else { panic!() };
    assert_eq!(new, Bones { bones: Vec::new(), vector_skinning: VectorSkinning::Smooth });
    assert_eq!(written(&new), json!({"b": [], "io": 2}));
}

#[test]
fn constraints_are_written_only_where_they_differ_from_a_new_bones() {
    let mut b = Bone::new("B1", NONE, Vec2::new(10.0, 20.0));
    assert!(b.json().get("cs").is_none());
    b.constraints.independent_rotation = true;
    assert_eq!(b.json()["cs"], json!({"iR": true}));
    b.constraints = Constraints { ignored_by_ik: true, max_ik_stretching: 2.5, ..Constraints::default() };
    assert_eq!(b.json()["cs"], json!({"igIK": true, "ikSt": 2.5}));
    b.constraints = Constraints { limits: Some((-0.5, 0.75)), ik_target: 0, ..Constraints::default() };
    assert_eq!(b.json()["cs"], json!({"miR": -0.5, "maR": 0.75, "ikT": 0}));
    // limits are on only with both ends
    assert_eq!(Constraints::read(&json!({"miR": -1})).limits, None);
    assert_eq!(Constraints::read(&json!({"miR": -1, "maR": null})).limits, None);
    assert_eq!(Constraints::read(&json!({"miR": 1, "maR": -1})).limits, Some((1.0, -1.0)));
    // the rest of a new bone, as the tool lays one
    assert_eq!((b.rotation, b.length, b.strength, b.parent), (0.0, 0.0, 1.0, NONE));
    assert_eq!(b.json()["s"], json!(0));
}

#[test]
fn a_rotation_or_length_that_isnt_a_number_is_written_as_the_files_default() {
    let mut b = Bone::new("", 3, Vec2::new(f32::NAN, 1.5));
    b.rotation = f32::NAN;
    b.length = f32::INFINITY;
    b.strength = 0.5;
    assert_eq!(b.json(), json!({"pa": 3, "p": [0, 1.5], "r": 0, "s": 1, "st": 0.5}));
    b.rotation = f32::NEG_INFINITY;
    b.length = f32::NAN;
    assert_eq!((b.json()["r"].clone(), b.json()["s"].clone()), (json!(0), json!(1)));
}

#[test]
fn keys_we_dont_know_are_kept_in_bones_and_their_constraints() {
    let v = json!({"b": [{"n": "B1", "p": [1, 2], "r": 0, "s": 5, "zz": [1, 2], "cs": {"ikT": 0, "q": true}}]});
    let rig = Bones::read(&v);
    assert_eq!(rig.bones[0].extra.get("zz"), Some(&json!([1, 2])));
    assert_eq!(rig.bones[0].constraints.extra.get("q"), Some(&json!(true)));
    assert_eq!(written(&rig)["b"], v["b"]);
    // a constraint kept for its unknown key alone is still written
    let only = Bones::read(&json!({"b": [{"cs": {"q": 1}}]}));
    assert_eq!(written(&only)["b"][0]["cs"], json!({"q": 1}));
}

#[test]
fn new_bones_are_named_after_the_count_past_names_taken() {
    let mut rig = Bones::default();
    assert_eq!(rig.next_name(), "B1");
    rig.bones.push(Bone::new("B1", NONE, Vec2::ZERO));
    assert_eq!(rig.next_name(), "B2");
    rig.bones.push(Bone::new("B3", 0, Vec2::new(1.0, 0.0)));
    assert_eq!(rig.next_name(), "B4");
    rig.bones[1].name = "B4".into();
    assert_eq!(rig.next_name(), "B3");
    assert_eq!(rig.longest(), 0.0);
    rig.bones[0].length = 120.0;
    rig.bones[1].length = 80.0;
    assert_eq!(rig.longest(), 120.0);
}

#[test]
fn a_rig_effect_reads_and_writes_with_its_bones_channels() {
    assert_eq!(channel(ROTATION, 1), "brot,1");
    assert_eq!(CHANNELS.map(|c| channel(c, 12)), ["bx,12", "by,12", "brot,12", "bs,12", "bpos,12"]);
    let v: Value = serde_json::from_str(ARM).unwrap();
    let mut record = v.clone();
    record["Na"] = json!("Bones");
    record["K"] = json!(["brot,1", {"f": [0, 12], "e": [{"tp": 0}, {"tp": 0}], "t": 0, "v": [0, 1.2]}]);
    let e = Effect::read(9, BONES, &record);
    assert_eq!(e.kind, EffectKind::Bones(Bones::read(&v)));
    assert_eq!(e.name, "Bones");
    assert!(!e.kind.draws() && e.kind.is_identity());
    let k: &Keyframes = &e.keyframes;
    assert!((k.float_at(&channel(ROTATION, 1), 6).unwrap() - 0.6).abs() < 1e-6);
    assert_eq!(k.float_at(&channel(ROTATION, 0), 6), None);
    // a new record: its keys, with the rig's
    let j = e.json("FX", "HOST", "2026-11-20T00:00:00Z");
    assert_eq!((j["b"].clone(), j["io"].clone(), j["LI"].clone()), (v["b"].clone(), json!(2), json!("HOST")));
    assert_eq!(Effect::read(9, BONES, &j), e);
    let fresh = Effect::new(1, BONES).json("FX", "HOST", "2026-11-20T00:00:00Z");
    assert_eq!((fresh["b"].clone(), fresh["io"].clone(), fresh["Na"].clone()), (json!([]), json!(2), json!("Bones")));
}

// ---- the pose ----

use super::pose::{Local, Placed, Pose, limited, wrap};
use crate::easing::Easing;
use crate::keyframes::{FLOAT, KeyValue};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_3, PI};

fn near(a: Vec2, b: Vec2) -> bool {
    a.distance(b) < 1e-3
}

/// A three-bone chain: B1 from (100, 100) along x, 100 long; B2 on its tail turned down, 50
/// long; B3 on B2's tail turned back, 20 long.
fn chain() -> Bones {
    let mut b1 = Bone::new("B1", NONE, Vec2::new(100.0, 100.0));
    b1.length = 100.0;
    let mut b2 = Bone::new("B2", 0, Vec2::new(1.0, 0.0));
    (b2.rotation, b2.length) = (FRAC_PI_2, 50.0);
    let mut b3 = Bone::new("B3", 1, Vec2::new(1.0, 0.0));
    (b3.rotation, b3.length) = (-FRAC_PI_2, 20.0);
    Bones { bones: vec![b1, b2, b3], vector_skinning: VectorSkinning::Smooth }
}

fn key(k: &mut Keyframes, name: &str, bone: usize, frame: i64, v: f32) {
    k.channel_mut(&channel(name, bone), FLOAT).unwrap().set(frame, KeyValue::Float(v), &Easing::default());
}

#[test]
fn a_chain_rests_each_bone_on_its_parents_frame() {
    let pose = Pose::rest(&chain());
    let heads: Vec<Vec2> = pose.rest.iter().map(|p| p.head).collect();
    let tails: Vec<Vec2> = pose.rest.iter().map(Placed::tail).collect();
    for (got, want) in heads.iter().zip([(100.0, 100.0), (200.0, 100.0), (200.0, 150.0)]) {
        assert!(near(*got, Vec2::new(want.0, want.1)), "{got:?}");
    }
    for (got, want) in tails.iter().zip([(200.0, 100.0), (200.0, 150.0), (220.0, 150.0)]) {
        assert!(near(*got, Vec2::new(want.0, want.1)), "{got:?}");
    }
    assert!((pose.rest[2].rotation - 0.0).abs() < 1e-6);
    // at rest it is posed where it rests: each bone's pull moves nothing
    assert_eq!(pose.posed, pose.rest);
    for m in pose.skinning.iter().map(|m| m.unwrap()) {
        let p = m.apply(Vec2::new(123.0, -45.0));
        assert!(near(p, Vec2::new(123.0, -45.0)), "{m:?}");
    }
    assert_eq!(pose.longest, 100.0);
    // a child off its parent's axis: x in parent lengths, y in pixels
    let mut rig = chain();
    rig.bones[1].position = Vec2::new(0.5, 10.0);
    rig.bones[0].rotation = FRAC_PI_2;
    let p = Pose::rest(&rig);
    assert!(near(p.rest[1].head, Vec2::new(90.0, 150.0)), "{:?}", p.rest[1].head);
}

#[test]
fn keys_pose_the_bones_and_children_follow_their_parents() {
    let rig = chain();
    let mut k = Keyframes::default();
    key(&mut k, ROTATION, 0, 0, FRAC_PI_2);
    let pose = Pose::at(&rig, &k, 0);
    let want = [((100.0, 100.0), (100.0, 200.0)), ((100.0, 200.0), (50.0, 200.0)), ((50.0, 200.0), (50.0, 220.0))];
    for (p, (h, t)) in pose.posed.iter().zip(want) {
        assert!(near(p.head, Vec2::new(h.0, h.1)) && near(p.tail(), Vec2::new(t.0, t.1)), "{p:?}");
    }
    // the rest pose stays where it was laid
    assert_eq!(pose.rest, Pose::rest(&rig).rest);
    // each bone's pull takes its rest frame onto its posed one
    for j in 0..3 {
        let m = pose.skinning[j].unwrap();
        assert!(near(m.apply(pose.rest[j].head), pose.posed[j].head));
        assert!(near(m.apply(pose.rest[j].tail()), pose.posed[j].tail()));
    }
    // a parent made longer carries the child on its tail; the child keeps its own length
    let mut k = Keyframes::default();
    key(&mut k, LENGTH, 0, 0, 200.0);
    let pose = Pose::at(&rig, &k, 3);
    assert!(near(pose.posed[1].head, Vec2::new(300.0, 100.0)));
    assert_eq!(pose.posed[1].length, 50.0);
    // the longest length is the rest one's
    assert_eq!(pose.longest, 100.0);
    // keys between keys: eased between them, at the host's own frame
    let mut k = Keyframes::default();
    key(&mut k, X, 0, 0, 100.0);
    key(&mut k, X, 0, 10, 200.0);
    key(&mut k, Y, 0, 0, 40.0);
    assert!(near(Pose::at(&rig, &k, 5).posed[0].head, Vec2::new(150.0, 40.0)));
    assert!(near(Pose::at(&rig, &k, 20).posed[0].head, Vec2::new(200.0, 40.0)));
    assert_eq!(Local::at(&rig.bones[1], 1, &k, 5), Local::rest(&rig.bones[1]));
}

#[test]
fn an_independent_rotation_keeps_its_own_turn_while_riding_on_its_parent() {
    let mut rig = chain();
    rig.bones[1].constraints.independent_rotation = true;
    let mut k = Keyframes::default();
    key(&mut k, ROTATION, 0, 0, FRAC_PI_2);
    let pose = Pose::at(&rig, &k, 0);
    assert!(near(pose.posed[1].head, Vec2::new(100.0, 200.0)));
    assert!((pose.posed[1].rotation - FRAC_PI_2).abs() < 1e-6);
    // its child still turns with it
    assert!((pose.posed[2].rotation - 0.0).abs() < 1e-6);
}

#[test]
fn rotation_limits_hold_the_keyed_turn_to_the_nearer_end() {
    let lim = (-FRAC_PI_3, FRAC_PI_3);
    assert_eq!(limited(0.5, 0.0, lim), 0.5);
    assert_eq!(limited(2.0, 0.0, lim), FRAC_PI_3);
    assert_eq!(limited(-2.0, 0.0, lim), -FRAC_PI_3);
    // nearer by the way round: past π the lower end is nearer
    assert_eq!(limited(3.0, 0.0, lim), FRAC_PI_3);
    assert_eq!(limited(-3.0, 0.0, lim), -FRAC_PI_3);
    // limits round a rest turn near π: a turn on the arc a whole turn round stays as it is
    assert_eq!(limited(-3.0, 3.0, (-0.5, 0.5)), -3.0);
    assert_eq!(limited(-2.0, 3.0, (-0.5, 0.5)), 3.5);
    assert_eq!(limited(2.0, 3.0, (-0.5, 0.5)), 2.5);
    // the ends the wrong way round: the upper is the lower then
    assert_eq!(limited(1.0, 0.0, (0.25, -0.5)), 0.25);
    assert_eq!(limited(-1.0, 0.0, (0.25, -0.5)), 0.25);
    assert!((wrap(4.0) - (4.0 - 2.0 * PI)).abs() < 1e-5 && (wrap(-0.5) - -0.5).abs() < 1e-6);
    // in a pose, only the keyed turn is held in, from the rest turn
    let mut rig = chain();
    rig.bones[1].constraints.limits = Some(lim);
    let mut k = Keyframes::default();
    key(&mut k, ROTATION, 1, 0, FRAC_PI_2 + 1.5);
    let pose = Pose::at(&rig, &k, 0);
    assert!((pose.posed[1].rotation - (FRAC_PI_2 + FRAC_PI_3)).abs() < 1e-6);
    // the rest pose is never held in
    rig.bones[1].constraints.limits = Some((0.2, 0.4));
    assert!((Pose::rest(&rig).posed[1].rotation - FRAC_PI_2).abs() < 1e-6);
    assert!((Pose::at(&rig, &Keyframes::default(), 0).posed[1].rotation - (FRAC_PI_2 + 0.2)).abs() < 1e-6);
}

#[test]
fn a_parent_listed_after_its_child_or_naming_no_bone_leaves_it_on_its_own() {
    let mut rig = chain();
    rig.bones[0].parent = 2;
    rig.bones[1].parent = 1;
    rig.bones[2].parent = 7;
    let pose = Pose::rest(&rig);
    assert!(near(pose.rest[0].head, Vec2::new(100.0, 100.0)));
    assert!(near(pose.rest[1].head, Vec2::new(1.0, 0.0)));
    assert!(near(pose.rest[2].head, Vec2::new(1.0, 0.0)));
    assert!((pose.rest[2].rotation - -FRAC_PI_2).abs() < 1e-6);
    // a bone resting with no length pulls nothing
    rig.bones[1].length = 0.0;
    assert!(Pose::rest(&rig).skinning[1].is_none());
}

// ---- bending ----

use super::skin::{MOST_WEIGHT, pixel_warp, pulling, segment_distance, skin, weight};
use crate::geom::IRect;

/// A bone laid from its head to its tail.
type Stick = ((f32, f32), (f32, f32));

/// A rig of bones laid as `list` says, none parented.
fn sticks(list: &[Stick]) -> Bones {
    let bones = list
        .iter()
        .enumerate()
        .map(|(i, &((hx, hy), (tx, ty)))| {
            let mut b = Bone::new(&format!("B{}", i + 1), NONE, Vec2::new(hx, hy));
            (b.rotation, b.length) = ((ty - hy).atan2(tx - hx), (tx - hx).hypot(ty - hy));
            b
        })
        .collect();
    Bones { bones, vector_skinning: VectorSkinning::Smooth }
}

#[test]
fn a_bones_pull_falls_with_the_fourth_power_of_the_distance_and_is_capped() {
    // on the bone: the cap
    assert_eq!(weight(1.0, 100.0, 100.0, 0.0), MOST_WEIGHT);
    // one longest length away: 0.1
    assert!((weight(1.0, 100.0, 100.0, 100.0) - 0.1).abs() < 1e-7);
    // twice as strong, half as long, half a length away: 4 × 0.5 × 0.1 / 0.5⁴
    assert!((weight(2.0, 50.0, 100.0, 50.0) - 3.2).abs() < 1e-5);
    // two lengths away: sixteen times less
    assert!((weight(1.0, 100.0, 100.0, 200.0) - 0.1 / 16.0).abs() < 1e-8);
    // no strength, or no length: no pull; never below nothing
    assert_eq!(weight(0.0, 100.0, 100.0, 10.0), 0.0);
    assert_eq!(weight(1.0, 0.0, 100.0, 10.0), 0.0);
    assert_eq!(weight(1.0, -50.0, 100.0, 10.0), 0.0);
    // every bone without length: distances in pixels, each bone a full share
    assert!((weight(1.0, 0.0, 0.0, 2.0) - 0.1 / 16.0).abs() < 1e-8);
    // distances to a bone: along it, past its ends, from a bone of no length
    let (a, b) = (Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0));
    assert_eq!(segment_distance(Vec2::new(4.0, 3.0), a, b), 3.0);
    assert_eq!(segment_distance(Vec2::new(13.0, 4.0), a, b), 5.0);
    assert_eq!(segment_distance(Vec2::new(-3.0, -4.0), a, b), 5.0);
    assert_eq!(segment_distance(Vec2::new(3.0, 4.0), a, a), 5.0);
}

#[test]
fn at_rest_nothing_moves_and_a_point_on_a_bone_follows_it() {
    let rig = sticks(&[((0.0, 0.0), (100.0, 0.0)), ((0.0, 300.0), (100.0, 300.0))]);
    let all = |_: usize| true;
    let rest = Pose::rest(&rig);
    for p in [Vec2::new(50.0, 0.0), Vec2::new(-40.0, 120.0), Vec2::new(500.0, 900.0)] {
        assert!(near(skin(&rig, &rest, &all, p).unwrap(), p));
    }
    // the second bone turned a quarter about its head: a point on it goes round with it,
    // the first bone's pull hardly counting
    let mut k = Keyframes::default();
    key(&mut k, ROTATION, 1, 0, FRAC_PI_2);
    let pose = Pose::at(&rig, &k, 0);
    let p = skin(&rig, &pose, &all, Vec2::new(50.0, 300.0)).unwrap();
    assert!(p.distance(Vec2::new(0.0, 350.0)) < 0.01, "{p:?}");
    let q = skin(&rig, &pose, &all, Vec2::new(50.0, 0.0)).unwrap();
    assert!(q.distance(Vec2::new(50.0, 0.0)) < 0.01, "{q:?}");
    // halfway between them, each pulls as much: the mean of the two
    let mid = skin(&rig, &pose, &all, Vec2::new(50.0, 150.0)).unwrap();
    assert!(near(mid, Vec2::new(100.0, 250.0)), "{mid:?}");
    // the weights as the formula gives them, mixed: a point 50 from the first bone, 250 from
    // the second (shares 1 each, longest 100)
    let at = Vec2::new(50.0, 50.0);
    let (w1, w2) = (weight(1.0, 100.0, 100.0, 50.0), weight(1.0, 100.0, 100.0, 250.0));
    let want = (at * w1 + pose.skinning[1].unwrap().apply(at) * w2) * (1.0 / (w1 + w2));
    assert!(near(skin(&rig, &pose, &all, at).unwrap(), want));
    // no bone allowed, or none strong: nothing to say
    assert_eq!(skin(&rig, &pose, &|_| false, at), None);
    let mut weak = rig.clone();
    weak.bones.iter_mut().for_each(|b| b.strength = 0.0);
    assert_eq!(skin(&weak, &Pose::at(&weak, &k, 0), &all, at), None);
    // only the first allowed: the point stays
    assert!(near(skin(&rig, &pose, &|j| j == 0, Vec2::new(50.0, 300.0)).unwrap(), Vec2::new(50.0, 300.0)));
}

#[test]
fn bound_bones_bend_only_their_layers_and_the_others_bend_the_rest() {
    let mut rig = sticks(&[((0.0, 0.0), (10.0, 0.0)), ((0.0, 5.0), (10.0, 5.0)), ((0.0, 9.0), (10.0, 9.0))]);
    assert_eq!(pulling(&rig, &|_| false), vec![true, true, true]);
    rig.bones[1].bound_layers = vec!["L".into()];
    // the layer bound to B2: B2 alone; another: the bones bound to nothing
    assert_eq!(pulling(&rig, &|j| rig.bones[j].bound_layers.iter().any(|l| l == "L")), vec![false, true, false]);
    assert_eq!(pulling(&rig, &|_| false), vec![true, false, true]);
}

#[test]
fn a_pixel_layers_warp_is_its_painted_parts_thirds_each_bent() {
    let rig = sticks(&[((10.0, 20.0), (70.0, 20.0))]);
    let all = |_: usize| true;
    let area = IRect::new(10, 10, 70, 40);
    // at rest: no warp
    assert_eq!(pixel_warp(&rig, &Pose::rest(&rig), &all, area), None);
    // the bone moved 30 right and 6 down: every point by as much, in fractions of the part
    let mut k = Keyframes::default();
    key(&mut k, X, 0, 0, 40.0);
    key(&mut k, Y, 0, 0, 26.0);
    let w = pixel_warp(&rig, &Pose::at(&rig, &k, 0), &all, area).unwrap();
    for o in w.offsets {
        assert!(near(o, Vec2::new(0.5, 0.2)), "{o:?}");
    }
    // turned a quarter about its head: each point turned about it
    let mut k = Keyframes::default();
    key(&mut k, ROTATION, 0, 0, FRAC_PI_2);
    let w = pixel_warp(&rig, &Pose::at(&rig, &k, 0), &all, area).unwrap();
    let corner = |k: usize| {
        let p = w.point(k);
        Vec2::new(10.0 + p.x * 60.0, 10.0 + p.y * 30.0)
    };
    // the top right corner (70, 10) about (10, 20): to (20, 80)
    assert!(near(corner(3), Vec2::new(20.0, 80.0)), "{:?}", corner(3));
    assert!(near(corner(12), Vec2::new(-10.0, 20.0)), "{:?}", corner(12));
    // nothing painted: nothing to bend
    assert_eq!(pixel_warp(&rig, &Pose::at(&rig, &k, 0), &all, IRect::EMPTY), None);
}

// ---- pixel layers bent ----

use crate::effects::EffectCache;
use crate::project::{Id, Project};

/// A 200 × 200 project whose pixel layer holds a white bar (x 20 to 140, y 95 to 105) under the
/// rig `rig` keyed by `keys`.
fn rigged(rig: Bones, keys: Keyframes) -> (Project, Id) {
    let mut p = Project::new("t", 200, 200, 24);
    let mut fx = Effect::new(p.new_id(), BONES);
    fx.kind = EffectKind::Bones(rig);
    fx.keyframes = keys;
    let l = &mut p.scenes[0].layers[0].drawings[0].layers[0];
    l.pixels.paste(20, 95, 120, 10, &[255; 120 * 10 * 4]);
    l.effects.push(fx);
    let id = l.id;
    (p, id)
}

fn shown(p: &Project, id: Id) -> Option<crate::raster::Raster> {
    let mut cache = EffectCache::default();
    cache.update(&p.scenes[0], 1, 2048, &p.file);
    cache.get(id).cloned()
}

/// One bone along the bar, from its left end, 120 long; a second on its tail when `elbow`.
fn bar_rig(elbow: bool) -> Bones {
    if elbow {
        let mut rig = sticks(&[((20.0, 100.0), (80.0, 100.0))]);
        let mut b2 = Bone::new("B2", 0, Vec2::new(1.0, 0.0));
        b2.length = 60.0;
        rig.bones.push(b2);
        rig
    } else {
        sticks(&[((20.0, 100.0), (140.0, 100.0))])
    }
}

#[test]
fn a_rig_at_rest_leaves_the_layer_as_it_is() {
    let (p, id) = rigged(bar_rig(false), Keyframes::default());
    assert!(shown(&p, id).is_none());
}

#[test]
fn a_bone_moved_carries_the_layer_with_it() {
    let mut k = Keyframes::default();
    key(&mut k, X, 0, 0, 40.0);
    let (p, id) = rigged(bar_rig(false), k);
    let r = shown(&p, id).unwrap();
    for x in [45, 100, 155] {
        assert_eq!(r.pixel(x, 100)[3], 255, "{x}");
    }
    assert_eq!(r.pixel(30, 100)[3], 0);
    assert_eq!(r.pixel(100, 90)[3], 0);
    // the layer itself is left as painted
    assert_eq!(p.scenes[0].layers[0].drawings[0].layers[0].pixels.pixel(30, 100)[3], 255);
    // an export draws it bent too
    let mut p = p;
    p.scenes[0].background_visible = false;
    let bytes = crate::export::render::frame(&p.scenes[0], &p.file, 1, (200, 200), 200, 200, Default::default(), 2048);
    let at = |x: usize, y: usize| bytes[(y * 200 + x) * 4 + 3];
    assert_eq!((at(155, 100), at(30, 100)), (255, 0));
}

#[test]
fn a_bone_turned_turns_the_layer_about_its_head() {
    let mut k = Keyframes::default();
    key(&mut k, ROTATION, 0, 0, FRAC_PI_2);
    let (p, id) = rigged(bar_rig(false), k);
    let r = shown(&p, id).unwrap();
    // the bar now runs down from (20, 100), 10 wide
    for y in [110, 150, 190] {
        assert_eq!(r.pixel(20, y)[3], 255, "{y}");
    }
    assert_eq!(r.pixel(80, 100)[3], 0);
    assert_eq!(r.pixel(30, 150)[3], 0);
}

/// A bone carrying a pixel layer past its canvas keeps what lies there, as a vector layer's bent
/// shapes are: the layer moved up shows it. (It was cut at the canvas in the layer's own space,
/// and a layer moved up showed the cut as far above the canvas's edge as it moved.)
#[test]
fn a_bone_carrying_the_layer_past_the_canvas_keeps_what_lies_there() {
    let mut k = Keyframes::default();
    key(&mut k, ROTATION, 0, 0, FRAC_PI_2);
    let (mut p, id) = rigged(bar_rig(false), k);
    // the bar runs down from (20, 100) to (20, 220): its last 20 past the canvas's 200
    let r = shown(&p, id).unwrap();
    assert!(r.has_beyond());
    let past = r.read_rect_any(IRect::new(18, 202, 23, 215));
    assert!(past.chunks(4).all(|px| px[3] == 255), "kept past the canvas");
    assert!(r.read_rect_any(IRect::new(40, 202, 60, 215)).iter().all(|v| *v == 0));
    // the layer moved up 30: its end shows down to 190 on the canvas
    p.scenes[0].background_visible = false;
    p.scenes[0].layers[0].drawings[0].layers[0].transform =
        crate::transform::Transform { position: Vec2::new(0.0, -30.0), ..Default::default() };
    let bytes = crate::export::render::frame(&p.scenes[0], &p.file, 1, (200, 200), 200, 200, Default::default(), 2048);
    let at = |x: usize, y: usize| bytes[(y * 200 + x) * 4 + 3];
    for y in [100, 165, 175, 185] {
        assert_eq!(at(20, y), 255, "{y}");
    }
    assert_eq!(at(20, 195), 0);
}

/// A layer moved, scaled and turned with its own rig keeps its bend: its picture isn't bent
/// again. (Its map into the rig's space, the identity but for each placing's rounding, was a new
/// one at every move of a drag, and the picture was bent again at each.)
#[test]
fn a_layer_placed_anew_with_its_own_rig_is_not_bent_again() {
    let mut k = Keyframes::default();
    key(&mut k, ROTATION, 0, 0, 0.4);
    let (mut p, id) = rigged(bar_rig(false), k);
    let mut cache = EffectCache::default();
    cache.update(&p.scenes[0], 1, 2048, &p.file);
    let first = cache.get(id).cloned().unwrap();
    let made = cache.made();
    for i in 1..=12 {
        let f = i as f32;
        p.scenes[0].layers[0].drawings[0].layers[0].transform = crate::transform::Transform {
            position: Vec2::new(100.0 + 3.3 * f, 100.0 - 1.7 * f),
            rotation: 0.113 * f,
            scale: Vec2::new(1.0 + 0.037 * f, 1.0 + 0.051 * f),
            pivot: Some(Vec2::new(100.0, 100.0)),
            ..Default::default()
        };
        cache.update(&p.scenes[0], 1, 2048, &p.file);
    }
    assert_eq!(cache.made() - made, 0, "bent again");
    assert_eq!(cache.get(id), Some(&first));
}

#[test]
fn a_child_turned_bends_the_layer_at_the_joint_through_one_smooth_patch() {
    let mut k = Keyframes::default();
    key(&mut k, ROTATION, 1, 0, FRAC_PI_2);
    let (p, id) = rigged(bar_rig(true), k);
    let r = shown(&p, id).unwrap();
    // the part on the first bone stays; the end goes down with the second
    assert_eq!(r.pixel(30, 100)[3], 255);
    assert_eq!(r.pixel(79, 150)[3], 255);
    assert_eq!(r.pixel(135, 100)[3], 0);
    // the patch's corners land where their bones take them: the bar's end below the joint
    assert!((155..=165).any(|y| r.pixel(80, y)[3] > 0));
    assert_eq!(r.pixel(80, 175)[3], 0);
}

#[test]
fn a_hidden_rig_or_one_on_a_group_bends_nothing() {
    let mut k = Keyframes::default();
    key(&mut k, X, 0, 0, 40.0);
    let (mut p, id) = rigged(bar_rig(false), k.clone());
    p.scenes[0].layers[0].drawings[0].layers[0].effects[0].visible = false;
    assert!(shown(&p, id).is_none());
    // a rig of no bones neither
    let (p, id) = rigged(Bones::default(), k.clone());
    assert!(shown(&p, id).is_none());
    // a group isn't bent itself (what it holds is); a vector layer is, point by point, a text or
    // symbol layer rigidly
    let (mut p, _) = rigged(bar_rig(false), k);
    let g = p.new_layer_group("G");
    assert_eq!(super::follows(&g), None);
    assert_eq!(super::follows(&p.new_vector_layer("V")), Some(super::Follows::Points));
    assert_eq!(super::follows(&p.scenes[0].layers[0].drawings[0].layers[0]), Some(super::Follows::Warp));
}

#[test]
fn the_layers_effects_are_drawn_first_and_bent_with_it() {
    let mut k = Keyframes::default();
    key(&mut k, X, 0, 0, 40.0);
    let (mut p, id) = rigged(bar_rig(false), k);
    let mut stroke = Effect::new(p.new_id(), crate::effects::STROKE);
    stroke.kind = EffectKind::Stroke {
        width: 2.0,
        align: crate::effects::StrokeAlign::Outside,
        colour: crate::colour::Rgba::new(1.0, 0.0, 0.0, 1.0),
        anti_alias: false,
    };
    p.scenes[0].layers[0].drawings[0].layers[0].effects.insert(0, stroke);
    let r = shown(&p, id).unwrap();
    // the outline left of the bar (x 18, 19) moved with it
    let red = r.pixel(38, 100);
    assert!(red[0] > 200 && red[1] < 50 && red[3] > 200, "{red:?}");
    assert_eq!(r.pixel(18, 100)[3], 0);
}

// ---- IK ----

use super::ik::{self, chain as ik_chain, feedback_loops, ik_children};

const CANVAS: (u32, u32) = (1920, 1080);

/// An arm: B1 from the origin along x, B2 on its tail, both 100 long, B2 reaching for B3 (a
/// loose bone of no strength) whose head is at `target`.
fn arm(target: (f32, f32)) -> Bones {
    let mut b1 = Bone::new("B1", NONE, Vec2::ZERO);
    b1.length = 100.0;
    let mut b2 = Bone::new("B2", 0, Vec2::new(1.0, 0.0));
    b2.length = 100.0;
    b2.constraints.ik_target = 2;
    let mut b3 = Bone::new("B3", NONE, Vec2::new(target.0, target.1));
    (b3.length, b3.strength) = (10.0, 0.0);
    Bones { bones: vec![b1, b2, b3], vector_skinning: VectorSkinning::Smooth }
}

fn solved(rig: &Bones) -> Pose {
    Pose::at_within(rig, &Keyframes::default(), 0, ik::tolerance(CANVAS))
}

#[test]
fn a_two_bone_arm_reaches_a_target_in_reach_keeping_its_lengths() {
    for target in [(120.0, 80.0), (60.0, -30.0), (-50.0, 120.0)] {
        let rig = arm(target);
        let pose = solved(&rig);
        let (b1, b2) = (pose.posed[0], pose.posed[1]);
        let goal = Vec2::new(target.0, target.1);
        assert!(b2.tail().distance(goal) < ik::TOLERANCE, "{target:?}: {:?}", b2.tail());
        // the top stays put, each bone keeps its length, the forearm on the arm's tail
        assert!(near(b1.head, Vec2::ZERO));
        assert_eq!((b1.length, b2.length), (100.0, 100.0));
        assert!(near(b2.head, b1.tail()));
        // the target bone isn't moved, and the rest pose isn't either
        assert!(near(pose.posed[2].head, goal));
        assert_eq!(pose.rest, Pose::rest(&rig).rest);
    }
    // all but straight, a quarter turn from where it lay: forty reaches come within a pixel but
    // not within the tolerance (reaching back and out closes in slowly near full stretch)
    let pose = solved(&arm((0.0, 199.0)));
    let miss = pose.posed[1].tail().distance(Vec2::new(0.0, 199.0));
    assert!(miss > ik::TOLERANCE && miss < 0.5, "{miss}");
    // a small clip asks for nearer
    assert_eq!((ik::tolerance((31, 900)), ik::tolerance((32, 32))), (ik::SMALL_TOLERANCE, ik::TOLERANCE));
}

#[test]
fn a_target_out_of_reach_lays_the_chain_straight_toward_it() {
    let rig = arm((300.0, 300.0));
    let pose = solved(&rig);
    for p in &pose.posed[..2] {
        assert!((p.rotation - std::f32::consts::FRAC_PI_4).abs() < 1e-3, "{p:?}");
        assert_eq!(p.length, 100.0);
    }
    assert!(pose.posed[1].tail().distance(Vec2::new(141.42, 141.42)) < 0.05);
}

#[test]
fn stretching_shares_what_is_missing_by_how_much_each_bone_may_stretch() {
    // the arm up to three times as long, the forearm not at all: 100 missing, all the arm's
    let mut rig = arm((300.0, 0.0));
    rig.bones[0].constraints.max_ik_stretching = 3.0;
    let pose = solved(&rig);
    assert!((pose.posed[0].length - 200.0).abs() < 1e-3, "{:?}", pose.posed[0]);
    assert_eq!(pose.posed[1].length, 100.0);
    assert!(pose.posed[1].tail().distance(Vec2::new(300.0, 0.0)) < ik::TOLERANCE);
    // both twice as long, 100 missing: each half again as long
    let mut rig = arm((300.0, 0.0));
    rig.bones[0].constraints.max_ik_stretching = 2.0;
    rig.bones[1].constraints.max_ik_stretching = 2.0;
    let pose = solved(&rig);
    assert!((pose.posed[0].length - 150.0).abs() < 1e-3 && (pose.posed[1].length - 150.0).abs() < 1e-3);
    // one bone: turned straight at the target and stretched to it, never past its limit
    let mut one = arm((0.0, 150.0));
    one.bones.remove(1);
    one.bones[0].constraints = Constraints { ik_target: 1, max_ik_stretching: 2.0, ..Constraints::default() };
    let pose = solved(&one);
    assert!((pose.posed[0].rotation - FRAC_PI_2).abs() < 1e-6 && (pose.posed[0].length - 150.0).abs() < 1e-3);
    one.bones[1].position = Vec2::new(0.0, 500.0);
    let pose = solved(&one);
    assert!((pose.posed[0].rotation - FRAC_PI_2).abs() < 1e-6 && (pose.posed[0].length - 200.0).abs() < 1e-3);
}

#[test]
fn a_limited_chain_never_turns_past_its_limits() {
    let mut rig = arm((40.0, 60.0));
    rig.bones[0].constraints.limits = Some((-0.3, 0.3));
    rig.bones[1].constraints.limits = Some((-0.5, 0.5));
    for target in [(40.0, 60.0), (-80.0, 20.0), (150.0, -90.0), (10.0, 10.0)] {
        rig.bones[2].position = Vec2::new(target.0, target.1);
        let pose = solved(&rig);
        let (b1, b2) = (pose.posed[0], pose.posed[1]);
        assert!(b1.rotation.abs() <= 0.3 + 1e-4, "{target:?}: {b1:?}");
        let elbow = super::pose::wrap(b2.rotation - b1.rotation);
        assert!(elbow.abs() <= 0.5 + 1e-4, "{target:?}: {elbow}");
        assert!(near(b2.head, b1.tail()));
        // the same each time
        assert_eq!(solved(&rig), pose);
    }
    // within the limits' reach: reached
    // 196 out at 0.1 rad: an elbow of 0.4 and a top turned −0.1 reach it
    let goal = Vec2::new(196.0 * 0.1f32.cos(), 196.0 * 0.1f32.sin());
    rig.bones[2].position = goal;
    assert!(solved(&rig).posed[1].tail().distance(goal) < 0.5, "{:?}", solved(&rig).posed[1].tail());
}

#[test]
fn chains_stop_at_a_fork_or_a_bone_ik_leaves_alone_and_children_follow() {
    // B1 → B2 → B3 reaching for B5; B4 a second child of B1; B6 on B3's tail
    let mut rig = arm((0.0, 0.0));
    rig.bones.truncate(2);
    rig.bones[1].constraints.ik_target = NONE;
    let mut b3 = Bone::new("B3", 1, Vec2::new(1.0, 0.0));
    b3.length = 50.0;
    b3.constraints.ik_target = 4;
    let mut b4 = Bone::new("B4", 0, Vec2::new(0.5, 0.0));
    b4.length = 20.0;
    let mut b5 = Bone::new("B5", NONE, Vec2::new(120.0, 60.0));
    (b5.length, b5.strength) = (5.0, 0.0);
    let mut b6 = Bone::new("B6", 2, Vec2::new(1.0, 0.0));
    b6.length = 30.0;
    rig.bones.extend([b3, b4, b5, b6]);
    assert_eq!(ik_children(&rig), vec![2, 1, 1, 0, 0, 0]);
    assert_eq!(ik_chain(&rig, 2), vec![1, 2]);
    // B4 left alone by IK: the chain goes up to B1
    rig.bones[3].constraints.ignored_by_ik = true;
    assert_eq!(ik_chain(&rig, 2), vec![0, 1, 2]);
    // B2 left alone: the chain is B3 alone
    rig.bones[1].constraints.ignored_by_ik = true;
    assert_eq!(ik_chain(&rig, 2), vec![2]);
    rig.bones[1].constraints.ignored_by_ik = false;
    rig.bones[3].constraints.ignored_by_ik = false;
    let pose = solved(&rig);
    assert!(pose.posed[2].tail().distance(Vec2::new(120.0, 60.0)) < ik::TOLERANCE);
    // B1 not in the chain stays; B6 rides on B3's tail; B4 on B1
    assert_eq!(pose.posed[0], pose.rest[0]);
    assert!(near(pose.posed[5].head, pose.posed[2].tail()));
    assert_eq!(pose.posed[3], pose.rest[3]);
    // no feedback loop; a target on its own chain is one
    assert!(feedback_loops(&rig).is_empty());
    rig.bones[2].constraints.ik_target = 5;
    assert_eq!(feedback_loops(&rig), vec![2]);
}

// ---- deleting bones ----

#[test]
fn deleting_a_bone_frees_its_children_where_they_rest_and_moves_the_others_down() {
    assert_eq!(channel_bone("brot,12"), Some((ROTATION, 12)));
    assert_eq!((channel_bone("rot"), channel_bone("x,1"), channel_bone("bx,-1")), (None, None, None));
    // the chain, with B4 (loose) reaching for B3 and B1 reaching for B4
    let mut rig = chain();
    let mut b4 = Bone::new("B4", NONE, Vec2::new(5.0, 5.0));
    b4.length = 10.0;
    b4.constraints.ik_target = 2;
    rig.bones.push(b4);
    rig.bones[0].constraints.ik_target = 3;
    let mut k = Keyframes::default();
    key(&mut k, ROTATION, 0, 0, 0.5);
    key(&mut k, ROTATION, 1, 0, 0.25);
    key(&mut k, X, 2, 0, 3.0);
    key(&mut k, Y, 3, 0, 7.0);
    let before = Pose::rest(&rig).rest;
    let keyed = pose::keyed(&rig, &k, 0)[2];
    rig.delete(&mut k, 1);
    let names: Vec<&str> = rig.bones.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["B1", "B3", "B4"]);
    // B3 lost its parent: a bone of its own, resting where it rested
    let b3 = &rig.bones[1];
    assert_eq!(b3.parent, NONE);
    assert!(near(b3.position, before[2].head));
    assert!((b3.rotation - before[2].rotation).abs() < 1e-6 && b3.length == 20.0);
    assert_eq!(Pose::rest(&rig).rest[1], before[2]);
    // targets after it move down one
    assert_eq!((rig.bones[0].constraints.ik_target, rig.bones[2].constraints.ik_target), (2, 1));
    // the deleted bone's keys go, those after it move down one
    let ids: Vec<&str> = k.channels.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["brot,0", "bx,1", "by,2"]);
    // B3's own key made over with it: where it put the bone, not three pixels in from the corner
    assert!((k.float_at("bx,1", 0).unwrap() - keyed.head.x).abs() < 1e-3, "{k:?} {keyed:?}");
    // a bone some other reaches for: the target cleared
    rig.delete(&mut k, 1);
    assert_eq!((rig.bones[0].constraints.ik_target, rig.bones[1].constraints.ik_target), (1, NONE));
    // past the end: nothing
    rig.delete(&mut k, 9);
    assert_eq!(rig.bones.len(), 2);
}

/// A bone deleted under others that were posed by their heads and turned: each stays where its keys
/// put it at their frames. (Their keys, kept in the deleted bone's lengths, were read as pixels: the
/// bones, and the art with them, jumped to the layer's corner and out of sight.)
#[test]
fn a_bone_deleted_leaves_the_bones_keyed_under_it_where_they_were() {
    let mut rig = chain();
    let mut k = Keyframes::default();
    for (f, turn, (x, y)) in [(0, 0.5, (1.0, 0.0)), (6, 1.1, (0.8, 14.0))] {
        key(&mut k, ROTATION, 0, f, turn / 2.0);
        key(&mut k, ROTATION, 1, f, turn);
        key(&mut k, X, 2, f, x);
        key(&mut k, Y, 2, f, y);
        key(&mut k, ROTATION, 2, f, -turn);
    }
    let was = [pose::keyed(&rig, &k, 0)[2], pose::keyed(&rig, &k, 6)[2]];
    rig.delete(&mut k, 1);
    for (f, want) in [(0, was[0]), (6, was[1])] {
        let got = pose::keyed(&rig, &k, f)[1];
        assert!(near(got.head, want.head) && near(got.tail(), want.tail()), "frame {f}: {got:?} {want:?}");
    }
}

#[test]
fn a_layer_bends_as_its_ik_chain_reaches_for_a_target() {
    // the elbow rig, its forearm reaching for a loose bone of no strength below the joint
    let mut rig = bar_rig(true);
    rig.bones[1].constraints.ik_target = 2;
    let mut target = Bone::new("B3", NONE, Vec2::new(80.0, 160.0));
    (target.length, target.strength) = (5.0, 0.0);
    rig.bones.push(target);
    let pose = Pose::at(&rig, &Keyframes::default(), 0);
    assert!(pose.posed[1].tail().distance(Vec2::new(80.0, 160.0)) < ik::TOLERANCE);
    let (p, id) = rigged(rig, Keyframes::default());
    let r = shown(&p, id).unwrap();
    // the bar's end has left where it was painted and come down to the target
    assert_eq!(r.pixel(135, 100)[3], 0);
    assert!((150..=160).any(|y| r.pixel(80, y)[3] > 0));
}

#[test]
fn the_hierarchy_lists_each_bone_followed_by_the_bones_under_it() {
    // B1 root; B2 a root; B3 under B1; B4 under B3; B5 naming a parent after it (a root)
    let mut rig = chain();
    rig.bones[1].parent = NONE;
    rig.bones[2].parent = 0;
    let mut b4 = Bone::new("B4", 2, Vec2::new(1.0, 0.0));
    b4.length = 5.0;
    let mut b5 = Bone::new("B5", 9, Vec2::new(0.0, 0.0));
    b5.length = 5.0;
    rig.bones.extend([b4, b5]);
    let t: Vec<(usize, usize)> = hierarchy::tree(&rig).iter().map(|n| (n.bone, n.depth)).collect();
    assert_eq!(t, [(0, 0), (2, 1), (3, 2), (1, 0), (4, 0)]);
}

/// Names and parents' names of `rig`, in order.
fn family(rig: &Bones) -> Vec<(String, Option<String>)> {
    rig.bones
        .iter()
        .enumerate()
        .map(|(i, b)| (b.name.clone(), b.parent_index(i).map(|p| rig.bones[p].name.clone())))
        .collect()
}

fn named(list: &[(&str, Option<&str>)]) -> Vec<(String, Option<String>)> {
    list.iter().map(|(n, p)| ((*n).to_owned(), p.map(str::to_owned))).collect()
}

#[test]
fn a_bone_moved_in_the_hierarchy_takes_the_bones_under_it_and_stays_where_it_rests() {
    use hierarchy::Place;
    // the chain and a loose B4 reaching for B3; B3 reaching for B4
    let mut rig = chain();
    let mut b4 = Bone::new("B4", NONE, Vec2::new(300.0, 300.0));
    (b4.rotation, b4.length) = (0.5, 40.0);
    b4.constraints.ik_target = 2;
    rig.bones.push(b4);
    rig.bones[2].constraints.ik_target = 3;
    let mut k = Keyframes::default();
    key(&mut k, LENGTH, 1, 0, 60.0);
    key(&mut k, LENGTH, 3, 0, 45.0);
    let before = Pose::rest(&rig).rest;
    // B2 (with B3) into B4: B4 first, then B2 under it and B3 under B2
    let map = rig.move_bone(&mut k, 1, Place::Into(3)).unwrap();
    assert_eq!(map, [0, 2, 3, 1]);
    assert_eq!(family(&rig), named(&[("B1", None), ("B4", None), ("B2", Some("B4")), ("B3", Some("B2"))]));
    // each rests where it rested
    let after = Pose::rest(&rig).rest;
    for (old, new) in map.iter().enumerate() {
        let (a, b) = (before[old], after[*new]);
        assert!(near(a.head, b.head) && near(a.tail(), b.tail()), "{a:?} {b:?}");
    }
    // targets and keys follow the bones
    assert_eq!(rig.bones[3].constraints.ik_target, 1);
    assert_eq!(rig.bones[1].constraints.ik_target, 3);
    assert_eq!(k.float_at("bs,2", 0), Some(60.0));
    assert_eq!(k.float_at("bs,1", 0), Some(45.0));
    assert!(k.channel("bs,3").is_none());
    // dropped onto itself or a bone under it: nothing
    let copy = rig.clone();
    assert!(rig.move_bone(&mut k, 2, Place::Into(3)).is_none());
    assert!(rig.move_bone(&mut k, 2, Place::Above(2)).is_none());
    assert_eq!(rig, copy);
    // B3 out to the top level, last: a root resting where it was
    let map = rig.move_bone(&mut k, 3, Place::End).unwrap();
    assert_eq!(map, [0, 1, 2, 3]);
    assert_eq!(rig.bones[3].parent, NONE);
    assert!(near(rig.bones[3].position, before[2].head));
    // above B1: first of all
    rig.move_bone(&mut k, 3, Place::Above(0)).unwrap();
    assert_eq!(rig.bones[0].name, "B3");
    assert_eq!(Pose::rest(&rig).rest[0].head, Pose::rest(&copy).rest[3].head);
}

#[test]
fn siblings_reordered_keep_their_values_and_their_keys_follow() {
    use hierarchy::Place;
    // B1 with two children, B2 and B3
    let mut rig = chain();
    rig.bones[2].parent = 0;
    let mut k = Keyframes::default();
    key(&mut k, ROTATION, 1, 4, 1.0);
    key(&mut k, ROTATION, 2, 4, 2.0);
    let before = rig.bones.clone();
    // B3 above B2: B3 then B2, both under B1 as they were
    let map = rig.move_bone(&mut k, 2, Place::Above(1)).unwrap();
    assert_eq!(map, [0, 2, 1]);
    assert_eq!((rig.bones[1].name.as_str(), rig.bones[2].name.as_str()), ("B3", "B2"));
    assert_eq!((rig.bones[1].position, rig.bones[1].rotation), (before[2].position, before[2].rotation));
    assert_eq!((rig.bones[2].parent, rig.bones[1].parent), (0, 0));
    assert_eq!((k.float_at("brot,1", 4), k.float_at("brot,2", 4)), (Some(2.0), Some(1.0)));
}

#[test]
fn a_reparented_bones_keys_keep_where_they_put_it_at_their_frames() {
    use hierarchy::Place;
    // B1 turned by its keys; B2 on its tail keyed to turn; a loose B4 elsewhere, turned
    let mut rig = chain();
    rig.bones.truncate(2);
    let mut b4 = Bone::new("B4", NONE, Vec2::new(0.0, 300.0));
    (b4.rotation, b4.length) = (0.3, 80.0);
    rig.bones.push(b4);
    let mut k = Keyframes::default();
    key(&mut k, ROTATION, 0, 0, 0.0);
    key(&mut k, ROTATION, 0, 10, 0.8);
    key(&mut k, ROTATION, 1, 0, 0.5);
    key(&mut k, ROTATION, 1, 10, 1.5);
    key(&mut k, X, 1, 0, 1.0);
    key(&mut k, X, 1, 10, 0.5);
    key(&mut k, Y, 1, 0, 0.0);
    key(&mut k, Y, 1, 10, 12.0);
    let was = |rig: &Bones, k: &Keyframes, bone: usize, f: i64| pose::keyed(rig, k, f)[bone];
    let (at0, at10) = (was(&rig, &k, 1, 0), was(&rig, &k, 1, 10));
    // B2 under B4
    let map = rig.move_bone(&mut k, 1, Place::Into(2)).unwrap();
    let b2 = map[1];
    assert_eq!(rig.bones[b2].parent, map[2] as i64);
    for (f, want) in [(0, at0), (10, at10)] {
        let got = was(&rig, &k, b2, f);
        assert!(near(got.head, want.head) && near(got.tail(), want.tail()), "frame {f}: {got:?} {want:?}");
    }
}

use crate::vector::path::{PathPoint, Subpath};
use crate::vector::{Paint, VectorArt, VectorShape};

/// An open run (-10, 0), (0, 0), (10, 0) whose middle point has handles 4 long along it, and its
/// ends none.
fn run() -> Subpath {
    let mut mid = PathPoint::corner(0.0, 0.0);
    (mid.inward, mid.outward) = (Some(Vec2::new(-4.0, 0.0)), Some(Vec2::new(4.0, 0.0)));
    Subpath { points: vec![PathPoint::corner(-10.0, 0.0), mid, PathPoint::corner(10.0, 0.0)], closed: false }
}

fn handles(s: &Subpath) -> (Vec2, Vec2) {
    let p = &s.points[1];
    (p.inward.unwrap() - p.at, p.outward.unwrap() - p.at)
}

#[test]
fn localized_handles_bend_their_tips_as_points_of_their_own() {
    // a bend pushing points down by the square of how far right they are
    let bend = |p: Vec2| Some(Vec2::new(p.x, p.y + p.x * p.x * 0.1));
    let s = vector::bent_subpath(&run(), VectorSkinning::Localized, &bend);
    assert!(near(s.points[2].at, Vec2::new(10.0, 10.0)));
    let mid = &s.points[1];
    assert!(near(mid.inward.unwrap(), Vec2::new(-4.0, 1.6)) && near(mid.outward.unwrap(), Vec2::new(4.0, 1.6)));
    // a point with no handles keeps none
    assert_eq!((s.points[0].inward, s.points[0].outward), (None, None));
}

#[test]
fn smooth_legacy_handles_turn_with_the_chords_keeping_their_length() {
    // the whole run turned a quarter about its middle point: both chords turn a quarter
    let quarter = |p: Vec2| Some(Vec2::new(-p.y, p.x));
    let s = vector::bent_subpath(&run(), VectorSkinning::SmoothLegacy, &quarter);
    let (i, o) = handles(&s);
    assert!(near(i, Vec2::new(0.0, -4.0)) && near(o, Vec2::new(0.0, 4.0)), "{i:?} {o:?}");
    // stretched two times across: the chords don't turn, the handles stay as they were
    let wide = |p: Vec2| Some(Vec2::new(p.x * 2.0, p.y));
    let s = vector::bent_subpath(&run(), VectorSkinning::SmoothLegacy, &wide);
    assert_eq!(handles(&s), (Vec2::new(-4.0, 0.0), Vec2::new(4.0, 0.0)));
    // only the next chord turning (the end point lifted): the handles turn by half its turn
    let lift = |p: Vec2| Some(if p.x > 5.0 { Vec2::new(0.0, 10.0) } else { p });
    let s = vector::bent_subpath(&run(), VectorSkinning::SmoothLegacy, &lift);
    let (_, o) = handles(&s);
    let half = std::f32::consts::FRAC_PI_4;
    assert!(near(o, Vec2::new(4.0 * half.cos(), 4.0 * half.sin())), "{o:?}");
}

#[test]
fn smooth_handles_also_stretch_with_their_chords_and_shrink_in_a_corner_bent_shut() {
    let wide = |p: Vec2| Some(Vec2::new(p.x * 2.0, p.y));
    let s = vector::bent_subpath(&run(), VectorSkinning::Smooth, &wide);
    assert_eq!(handles(&s), (Vec2::new(-8.0, 0.0), Vec2::new(8.0, 0.0)));
    // the turn is the mean across the corner: the end swung right round to just above the start
    // turns the handles by nearly half a turn, not by nothing
    let swing = |p: Vec2| Some(if p.x > 5.0 { Vec2::new(-10.0, 0.5) } else { p });
    let s = vector::bent_subpath(&run(), VectorSkinning::Smooth, &swing);
    let (i, o) = handles(&s);
    // both turned nearly a quarter; the corner is now under 5°, so both shortened to its share of
    // 5° (the outward one stretched a little with its chord first)
    let corner = (0.5f32).atan2(-10.0) - PI;
    let k = (corner.abs() / vector::FOLD).clamp(vector::FOLD_FLOOR, 1.0);
    assert!(k < 1.0 && (i.length() - 4.0 * k).abs() < 1e-3, "{i:?} {k}");
    assert!(o.y > 0.0 && o.length() < 4.0, "{o:?}");
    // Smooth (Legacy) on the same bend: lengths kept
    let s = vector::bent_subpath(&run(), VectorSkinning::SmoothLegacy, &swing);
    let (i, _) = handles(&s);
    assert!((i.length() - 4.0).abs() < 1e-3);
}

#[test]
fn a_closed_path_wraps_round_for_its_first_and_last_points_neighbours() {
    let mut square =
        Subpath::polygon(&[Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0), Vec2::new(0.0, 10.0)]);
    square.points[0].inward = Some(Vec2::new(0.0, 3.0));
    square.points[0].outward = Some(Vec2::new(3.0, 0.0));
    let quarter = |p: Vec2| Some(Vec2::new(-p.y, p.x));
    let s = vector::bent_subpath(&square, VectorSkinning::SmoothLegacy, &quarter);
    let p = &s.points[0];
    assert!(near(p.inward.unwrap(), Vec2::new(-3.0, 0.0)) && near(p.outward.unwrap(), Vec2::new(0.0, 3.0)));
}

/// A vector layer holding a stroke along the bar (20, 100) to (140, 100), 10 wide, and `rig`
/// keyed by `keys`.
fn vector_rigged(rig: Bones, keys: Keyframes, path: bool) -> (Project, Id) {
    let mut p = Project::new("t", 200, 200, 24);
    let mut fx = Effect::new(p.new_id(), BONES);
    fx.kind = EffectKind::Bones(rig);
    fx.keyframes = keys;
    let shape = VectorShape {
        subpaths: vec![Subpath {
            points: vec![
                PathPoint::corner(20.0, 100.0),
                PathPoint::corner(80.0, 100.0),
                PathPoint::corner(140.0, 100.0),
            ],
            closed: false,
        }],
        stroke: Paint::Colour(crate::colour::Rgba::new(0.0, 0.0, 0.0, 1.0)),
        stroke_width: 10.0,
        ..VectorShape::default()
    };
    let mut l = if path {
        p.new_path_layer("P", crate::vector::path_layer::PathArt { shape, ..Default::default() })
    } else {
        let mut l = p.new_vector_layer("V");
        l.vector = Some(VectorArt { shapes: vec![shape].into() });
        l.pixels = crate::raster::Raster::new(200, 200);
        l.redraw();
        l
    };
    l.effects.push(fx);
    let id = l.id;
    p.scenes[0].layers[0].drawings[0].layers = vec![l];
    (p, id)
}

#[test]
fn a_shape_bent_past_its_layers_picture_still_shows_there() {
    for path in [false, true] {
        // the bone turned a quarter up about its head: the line runs from (20, 100) up to
        // (20, -20), past the picture's top edge, and shows there as the shape unbent would
        let mut k = Keyframes::default();
        key(&mut k, ROTATION, 0, 0, -FRAC_PI_2);
        let (p, id) = vector_rigged(bar_rig(false), k, path);
        let r = shown(&p, id).unwrap();
        for y in [90, 50, 5, -5, -15] {
            assert!(r.pixel_at(20, y)[3] > 0, "path {path}, y {y}");
        }
        assert_eq!(r.pixel_at(100, 100)[3], 0, "path {path}");
        assert_eq!(r.pixel_at(20, -30)[3], 0, "path {path}");
    }
}

#[test]
fn a_vector_layers_shapes_bend_with_its_bones_point_by_point() {
    for path in [false, true] {
        // at rest: as drawn
        let (p, id) = vector_rigged(bar_rig(true), Keyframes::default(), path);
        assert!(shown(&p, id).is_none());
        // the forearm turned down: the line's end goes down with it, the joint stays
        let mut k = Keyframes::default();
        key(&mut k, ROTATION, 1, 0, FRAC_PI_2);
        let (p, id) = vector_rigged(bar_rig(true), k, path);
        let r = shown(&p, id).unwrap();
        assert!(r.pixel(40, 100)[3] > 0, "path {path}");
        assert_eq!(r.pixel(135, 100)[3], 0, "path {path}");
        assert!((150..=165).any(|y| r.pixel(80, y)[3] > 0), "path {path}");
        // the layer's own shapes are left as they were
        let l = &p.scenes[0].layers[0].drawings[0].layers[0];
        assert!(l.pixels.pixel(135, 100)[3] > 0);
    }
}
