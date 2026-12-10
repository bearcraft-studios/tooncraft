//! Dragging a layer bent by bones with the transform tool, each move gathered as a frame as the
//! canvas's thread gathers one (no GPU needed): what each frame spends bending the layer's picture.
//!
//! - Its own rig's bend moves with it: the same picture at every move, never bent again. Its
//!   group's rig with the group dragged whole: not bent again while the finger moves, once at most
//!   as it lifts (the layer's place in the rig's space shifts a little as the group is dragged).
//! - A layer moved within its group's rig's reach is bent differently at each place: while the
//!   drag lasts it is carried bent as it was (bending it takes longer than a frame here), and bent
//!   once more where it lies as the finger lifts.
//!
//! Before, on the PC that measured it, every frame of such a drag bent the picture again: 55 to
//! 150 ms a frame, about a second on a phone.

use std::time::{Duration, Instant};

use tooncraft_engine::bones::{self, Bone, Bones};
use tooncraft_engine::easing::Easing;
use tooncraft_engine::effects::{self, Effect, EffectKind, timing};
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::keyframes::{self, KeyValue};
use tooncraft_engine::project::{Id, Project};
use tooncraft_engine::projfile::EditState;
use tooncraft_engine::raster::Raster;

use crate::editor::Tool;
use crate::touch::{Phase, PointerEvent, PointerKind};
use crate::{Gathered, Session, gather_away};

/// The canvas's side, and the screen's.
const SIDE: u32 = 1024;
const SCREEN: f32 = 1000.0;
/// The drag's moves, each gathered as a frame.
const MOVES: usize = 12;
/// A frame of a 60 Hz screen.
const FRAME: Duration = Duration::from_millis(16);

/// What the transform tool has in hand.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Held {
    /// A pixel layer bent by its own rig.
    OwnRig,
    /// A group whose rig bends the pixel layer in it, the group in hand.
    RigGroup,
    /// The pixel layer in that group, in hand: it moves within the rig's reach.
    InRig,
}

/// What the finger takes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    Move,
    Scale,
    Rotate,
}

/// A picture of the canvas's size painted over its middle 768 × 768 pixels.
fn painted() -> Raster {
    let mut r = Raster::new(SIDE, SIDE);
    let side = 768u32;
    let px: Vec<u8> = (0..side * side)
        .flat_map(|i| {
            let (x, y) = (i % side, i / side);
            [(x / 3) as u8, (y / 3) as u8, ((x + y) % 251) as u8, 255]
        })
        .collect();
    r.paste(128, 128, side, side, &px);
    r
}

/// A rig of one bone across the canvas's middle, turned by a key.
fn rig(p: &mut Project) -> Effect {
    let mut fx = Effect::new(p.new_id(), effects::BONES);
    let mut bone = Bone::new("B1", bones::NONE, Vec2::new(250.0, 512.0));
    bone.length = 520.0;
    fx.kind = EffectKind::Bones(Bones { bones: vec![bone], ..Bones::default() });
    let channel = fx.keyframes.channel_mut(&bones::channel(bones::ROTATION, 0), keyframes::FLOAT);
    channel.expect("a rotation channel").set(0, KeyValue::Float(-0.3), &Easing::default());
    fx
}

/// The project: which of its drawing's layers is in hand, and the bent layer's id.
fn project(held: Held) -> (Project, u32, Id) {
    let mut p = Project::new("bend", SIDE, SIDE, 24);
    let fx = rig(&mut p);
    let (layers, chosen) = match held {
        Held::OwnRig => {
            let mut l = p.new_drawing_layer("Bent");
            l.pixels = painted();
            l.effects.push(fx);
            (vec![l], 0)
        }
        Held::RigGroup | Held::InRig => {
            let mut g = p.new_layer_group("Group");
            g.transform.pivot = Some(Vec2::new(512.0, 512.0));
            g.effects.push(fx);
            let mut a = p.new_drawing_layer("Bent");
            a.pixels = painted();
            a.depth = 1;
            (vec![g, a], if held == Held::RigGroup { 0 } else { 1 })
        }
    };
    let id = layers.last().map(|l| l.id).expect("a layer");
    p.scenes[0].layers[0].drawings[0].layers = layers;
    (p, chosen, id)
}

fn event(phase: Phase, at: (f32, f32), time: f64) -> PointerEvent {
    PointerEvent {
        id: 1,
        phase,
        kind: PointerKind::Mouse,
        x: at.0,
        y: at.1,
        pressure: 1.0,
        radius: 0.0,
        tilt: 0.0,
        orientation: 0.0,
        time,
    }
}

/// A frame gathered: how long gathering took, how many bends it made and what they took.
#[derive(Debug, Default, Clone, Copy)]
struct Bent {
    took: Duration,
    bends: usize,
    bending: Duration,
}

fn frame(s: &Session) -> (Bent, Gathered) {
    let t = Instant::now();
    let (g, _) = gather_away(&s.shared, 0.0, |_| true).expect("gathered");
    let took = t.elapsed();
    let bends: Vec<Duration> = g.effects.iter().filter(|e| e.kind == timing::BENT_BY_BONES).map(|e| e.took).collect();
    (Bent { took, bends: bends.len(), bending: bends.iter().sum() }, g)
}

/// The picture frame `g` shows for layer `id`.
fn shown(g: &Gathered, id: Id) -> Raster {
    g.layers.iter().flat_map(|l| l.leaves()).find(|l| l.id == id).map(|l| l.pixels.clone()).expect("the layer shown")
}

/// What a drag did: the first bend (before it), each move's frame, the frames as the finger
/// lifts, and whether the picture shown then is the one a fresh bend makes where the layer lies.
#[derive(Debug)]
struct Dragged {
    first: Bent,
    moves: Vec<Bent>,
    lifted: usize,
    as_fresh: bool,
}

fn dragged(held: Held, grab: Grab) -> Dragged {
    let (p, chosen, id) = project(held);
    let s = Session::new();
    s.with(|st| st.editor.open(p, &EditState::default()));
    s.set_viewport(SCREEN, SCREEN, 1.0, 0.0, 0.0, 0.0, 0.0);
    s.fit();
    s.select_layer(0);
    s.select_drawing_layer(chosen);
    s.tap_tool(Tool::Pointer);
    let (first, _) = frame(&s);
    let gizmo = s.transform_gizmo().expect("a box round what is in hand");
    let p = |g: crate::GizmoPoint| (g.x, g.y);
    let (from, step) = match grab {
        Grab::Move => {
            let (a, c) = (p(gizmo.corners[0]), p(gizmo.corners[2]));
            ((a.0 + 0.3 * (c.0 - a.0), a.1 + 0.3 * (c.1 - a.1)), (6.0, 3.0))
        }
        Grab::Scale => (p(gizmo.handles[2]), (5.0, 5.0)),
        Grab::Rotate => (p(gizmo.rotation), (9.0, 0.0)),
    };
    let at = |i: usize| (from.0 + step.0 * i as f32, from.1 + step.1 * i as f32);
    // (no frame for the press alone: it changes nothing, and the first comes after a move)
    let _ = s.pointer(event(Phase::Down, from, 0.0));
    let mut moves = Vec::new();
    for i in 1..=MOVES {
        let _ = s.pointer(event(Phase::Move, at(i), i as f64 / 60.0));
        let _ = s.transform_gizmo();
        moves.push(frame(&s).0);
    }
    let _ = s.pointer(event(Phase::Up, at(MOVES), 1.0));
    let (lift, _) = frame(&s);
    let (after, g) = frame(&s);
    let kept = shown(&g, id);
    s.with(|st| st.editor.clear_effects());
    let (_, fresh) = frame(&s);
    Dragged { first, moves, lifted: lift.bends + after.bends, as_fresh: kept == shown(&fresh, id) }
}

/// Dragged: no frame of a layer moving with its rig bends it again (a group's member once at most,
/// as the finger lifts); a layer moved within a rig's reach takes no frame's time bending it again
/// while the finger moves (more than once), and is bent where it lies as the finger lifts.
#[test]
fn a_bent_layer_dragged_is_bent_again_only_where_its_bend_changes_and_never_a_frame_long() {
    let mut trouble = Vec::new();
    for held in [Held::OwnRig, Held::RigGroup, Held::InRig] {
        for grab in [Grab::Move, Grab::Scale, Grab::Rotate] {
            let d = dragged(held, grab);
            let bends: usize = d.moves.iter().map(|m| m.bends).sum();
            let bending: Duration = d.moves.iter().map(|m| m.bending).sum();
            let slowest = d.moves.iter().map(|m| m.took).max().unwrap_or_default();
            let long = d.moves.iter().filter(|m| m.bending >= FRAME).count();
            println!(
                "{held:?} {grab:?}: bent first in {:.1} ms; over the drag's {} frames {bends} bends, {:.1} ms \
                 bending, the slowest frame {:.1} ms, {long} frames bending a frame long or more; {} bends as \
                 the finger lifts; shown then as bent afresh: {}",
                d.first.bending.as_secs_f64() * 1e3,
                d.moves.len(),
                bending.as_secs_f64() * 1e3,
                slowest.as_secs_f64() * 1e3,
                d.lifted,
                d.as_fresh,
            );
            assert_eq!(d.first.bends, 1, "{held:?} {grab:?}: bent once to begin with");
            if !d.as_fresh {
                trouble.push(format!("{held:?} {grab:?}: shown as the finger lifts, not as bent where it lies"));
            }
            match held {
                Held::OwnRig if bends + d.lifted > 0 => {
                    trouble.push(format!("{held:?} {grab:?}: bent again {} times", bends + d.lifted));
                }
                Held::RigGroup if bends > 0 || d.lifted > 1 => {
                    trouble.push(format!("{held:?} {grab:?}: bent {bends} times moving, {} lifting", d.lifted));
                }
                // (bent slowly: carried as it showed from the first move on)
                Held::InRig if d.first.bending >= FRAME && bends > 0 => {
                    trouble.push(format!("{held:?} {grab:?}: bent {bends} times while the finger moved"));
                }
                Held::InRig if long > 1 => {
                    trouble.push(format!("{held:?} {grab:?}: {long} frames spent a frame or more bending"));
                }
                Held::InRig if d.first.bending >= FRAME && d.lifted != 1 => {
                    trouble.push(format!("{held:?} {grab:?}: bent {} times as the finger lifted", d.lifted));
                }
                _ => {}
            }
        }
    }
    assert!(trouble.is_empty(), "{trouble:#?}");
}
