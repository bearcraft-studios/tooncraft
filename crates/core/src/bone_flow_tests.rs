//! Bones animated the way a person does it, through the session's own calls and a finger on the
//! canvas, on a phone's and a tablet's screen: bones laid on a layer, posed at later frames, keyed;
//! the finger slow to start, held still, the scene played and the timeline scrubbed between two
//! poses; a Mesh effect added beside the rig; undo by every way there is. After each, the art is
//! looked for on the canvas (from the pictures a frame is drawn from) and in an export: whatever is
//! done with bones, a drawing never goes from sight, nor is its own picture touched.

use std::sync::Arc;

use tooncraft_engine::colour::Rgba;
use tooncraft_engine::effects::{BONES, MESH, WARP};
use tooncraft_engine::export::render::{Resampling, frame as export_frame};
use tooncraft_engine::geom::{Affine, Vec2};
use tooncraft_engine::project::Project;
use tooncraft_engine::projfile::EditState;
use tooncraft_engine::raster::Raster;
use tooncraft_engine::vector::path::{PathPoint, Subpath};
use tooncraft_engine::vector::{Paint, VectorArt, VectorShape};

use crate::editor::{BoneMode, KeyRowInfo, MeshMode, TransformAction};
use crate::touch::{Phase, PointerEvent, PointerKind};
use crate::{Session, Tool, gather_away};

/// The reporter's canvas.
const CANVAS: (u32, u32) = (1220, 1080);
/// The rig's drawing covers these frames.
const FRAMES: u32 = 12;

/// A screen: its pixels and how many make a unit.
#[derive(Clone, Copy, Debug)]
struct Screen {
    width: f32,
    height: f32,
    density: f32,
}

const PHONE: Screen = Screen { width: 1080.0, height: 2400.0, density: 2.625 };
const TABLET: Screen = Screen { width: 1920.0, height: 1128.0, density: 1.5 };

/// What the layer holds: paint, or shapes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Art {
    Pixels,
    Shapes,
}

/// A bar from the canvas's middle to the right (x 600 to 1140, 120 tall about y 540) on a layer of
/// `art`: turned about its left end it stays on the canvas.
fn project(art: Art) -> Project {
    let mut p = Project::new("bones", CANVAS.0, CANVAS.1, 24);
    let layer = match art {
        Art::Pixels => {
            let mut l = p.new_drawing_layer("Art");
            l.pixels.paste(600, 480, 540, 120, &[40, 90, 200, 255].repeat(540 * 120));
            l
        }
        Art::Shapes => {
            let points = (0..=6).map(|i| PathPoint::corner(600.0 + 90.0 * i as f32, 540.0)).collect();
            let shape = VectorShape {
                subpaths: vec![Subpath { points, closed: false }],
                stroke: Paint::Colour(Rgba::new(0.1, 0.3, 0.8, 1.0)),
                stroke_width: 120.0,
                ..VectorShape::default()
            };
            let mut l = p.new_vector_layer("Art");
            l.vector = Some(VectorArt { shapes: vec![shape].into() });
            l.pixels = Raster::new(CANVAS.0, CANVAS.1);
            l.redraw();
            l
        }
    };
    let d = &mut p.scenes[0].layers[0].drawings[0];
    d.layers = vec![layer];
    d.length = FRAMES;
    p
}

/// A person with the app open: the session and the time on their clock.
struct Person {
    s: Arc<Session>,
    now: f64,
}

impl Person {
    fn new(art: Art, screen: Screen) -> Person {
        Person::with(project(art), screen)
    }

    fn with(p: Project, screen: Screen) -> Person {
        let s = Session::new();
        s.with(|st| st.editor.open(p, &EditState::default()));
        s.set_viewport(screen.width, screen.height, screen.density, 0.0, 0.0, 0.0, 0.0);
        s.fit();
        Person { s, now: 0.0 }
    }

    /// Where canvas point (`x`, `y`) is on the screen.
    fn on_screen(&self, (x, y): (f32, f32)) -> Vec2 {
        let [a, b, c, d, e, f] = self.s.view_map()[..] else { panic!("a map") };
        Vec2::new(a * x + c * y + e, b * x + d * y + f)
    }

    /// An event of finger `id` at screen point `at`, `after` seconds on.
    fn finger(&mut self, id: u64, phase: Phase, at: Vec2, after: f64) {
        self.now += after;
        let _ = self.s.pointer(PointerEvent {
            id,
            phase,
            kind: PointerKind::Touch,
            x: at.x,
            y: at.y,
            pressure: 1.0,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time: self.now,
        });
    }

    /// A finger's drag through `points` (canvas points), at once.
    fn drag(&mut self, points: &[(f32, f32)]) {
        let at: Vec<Vec2> = points.iter().map(|p| self.on_screen(*p)).collect();
        self.finger(1, Phase::Down, at[0], 1.0);
        for pair in at.windows(2) {
            for k in 1..=8 {
                self.finger(1, Phase::Move, pair[0].lerp(pair[1], k as f32 / 8.0), 0.016);
            }
        }
        self.finger(1, Phase::Up, at[at.len() - 1], 0.016);
    }

    fn tap(&mut self, p: (f32, f32)) {
        let at = self.on_screen(p);
        self.finger(1, Phase::Down, at, 1.0);
        self.finger(1, Phase::Up, at, 0.05);
    }

    /// A tap of `n` fingers together.
    fn fingers_tap(&mut self, n: u64) {
        let at = |i: u64| Vec2::new(200.0 + 120.0 * i as f32, 300.0);
        self.now += 1.0;
        for i in 1..=n {
            self.finger(i, Phase::Down, at(i), 0.01);
        }
        for i in 1..=n {
            self.finger(i, Phase::Up, at(i), 0.01);
        }
    }

    fn tool(&self) -> Tool {
        self.s.tool_state().tool
    }

    /// Bones added to the layer: B1 along the bar's left half, B2 from its tail along the right; the
    /// bone tool then moving bones.
    fn rigged(&mut self) {
        assert!(self.s.add_effect(false, BONES));
        self.drag(&[(610.0, 540.0), (740.0, 540.0), (870.0, 540.0)]);
        self.drag(&[(870.0, 540.0), (1000.0, 540.0), (1130.0, 540.0)]);
        assert_eq!(self.s.bone_gizmo().map(|g| g.bones.len()), Some(2));
        self.s.pick_bone_mode(BoneMode::Transform);
    }

    /// The keys shown on the property row named `label` (none: no such row).
    fn keys(&self, label: &str) -> Option<Vec<u32>> {
        self.s.key_rows().into_iter().find(|r: &KeyRowInfo| r.label == label).map(|r| r.keys)
    }

    /// How much of the canvas shows art, in sixths of a pixel each way: what the next frame is drawn
    /// from, each picture where it lies.
    fn art_shown(&self) -> usize {
        let (g, _) = gather_away(&self.s.shared, 0.0, |_| true).expect("a frame");
        let (g, _) = gather_away(&self.s.shared, 0.0, |_| true).unwrap_or((g, true));
        let layers: Vec<(Raster, Affine)> = g
            .layers
            .iter()
            .flat_map(|l| l.leaves())
            .filter_map(|l| {
                let [a, b, c, d, e, f] = l.transform;
                Some((l.pixels.clone(), Affine { a, b, c, d, e, f }.inverse()?))
            })
            .collect();
        covered(|x, y| {
            layers.iter().any(|(r, back)| {
                let p = back.apply(Vec2::new(x as f32 + 0.5, y as f32 + 0.5));
                r.pixel_at(p.x.floor() as i32, p.y.floor() as i32)[3] > 0
            })
        })
    }

    /// The same of the frame as an export draws it.
    fn art_exported(&self) -> usize {
        let rgba = self.s.with(|st| {
            let e = &st.editor;
            let clip = e.clip().expect("a clip");
            export_frame(clip, &e.project.file, e.frame(), CANVAS, CANVAS.0, CANVAS.1, Resampling::Standard, 2048)
        });
        // (the paper under it is white: the art isn't)
        covered(|x, y| rgba.get(((y * CANVAS.0 + x) * 4) as usize).is_some_and(|r| *r < 200))
    }

    /// The layers' own pictures, as they are kept.
    fn pictures(&self) -> Vec<Raster> {
        self.s.with(|st| st.editor.project.drawing_layers().map(|l| l.pixels.clone()).collect())
    }
}

/// How many points of a grid six pixels apart over the canvas `at` holds for.
fn covered(at: impl Fn(u32, u32) -> bool) -> usize {
    let rows = (0..CANVAS.1).step_by(6);
    rows.flat_map(|y| (0..CANVAS.0).step_by(6).map(move |x| (x, y))).filter(|&(x, y)| at(x, y)).count()
}

/// A bone posed by a finger at a later frame is keyed there (and on the first frame, at rest), in
/// keyframe mode and out of it, and the keys show on the timeline's rows; the art bends and stays in
/// sight, on a phone and on a tablet, paint and shapes alike.
#[test]
fn a_bone_posed_by_a_finger_is_keyed_and_bends_the_art_on_a_phone_and_a_tablet() {
    for (screen, art, mode) in [
        (PHONE, Art::Pixels, true),
        (TABLET, Art::Pixels, false),
        (PHONE, Art::Shapes, false),
        (TABLET, Art::Shapes, true),
    ] {
        let what = format!("{screen:?} {art:?} keyframe mode {mode}");
        let mut p = Person::new(art, screen);
        let (at_rest, own) = (p.art_shown(), p.pictures());
        assert!(at_rest > 1500, "{what}: {at_rest}");
        p.rigged();
        p.s.set_keyframe_mode(mode);
        p.s.go_to_frame(8);
        assert_eq!(p.art_shown(), at_rest, "{what}: at rest the art is as it was");
        // B2 turned down by its far end
        p.drag(&[(1080.0, 540.0), (1060.0, 640.0), (1000.0, 710.0)]);
        p.s.set_keyframe_mode(true);
        assert_eq!(p.keys("Bone Rotation B2"), Some(vec![1, 8]), "{what}");
        let posed = p.art_shown();
        assert!(posed * 10 > at_rest * 6 && posed * 10 < at_rest * 15, "{what}: {at_rest} at rest, {posed} posed");
        let exported = p.art_exported();
        assert!(exported * 10 > at_rest * 6, "{what}: {at_rest} at rest, {exported} exported");
        // between the keys, and on the first, it is in sight as well
        for f in [1, 4, 12] {
            p.s.go_to_frame(f);
            let n = p.art_shown();
            assert!(n * 10 > at_rest * 6, "{what}, frame {f}: {n} of {at_rest}");
        }
        assert!(p.pictures() == own, "{what}: the layer's own picture untouched");
    }
}

/// A finger that starts slowly on a bone (nearly still for longer than the pipette's hold) poses it:
/// the pipette doesn't take the press over, and the key is there. (It took it over, the rig was let
/// go with it, and the drag after it did nothing.)
#[test]
fn a_finger_slow_to_start_on_a_bone_still_poses_and_keys_it() {
    for screen in [PHONE, TABLET] {
        let mut p = Person::new(Art::Pixels, screen);
        p.rigged();
        p.s.set_keyframe_mode(true);
        p.s.go_to_frame(6);
        let from = p.on_screen((1080.0, 540.0));
        p.finger(1, Phase::Down, from, 1.0);
        for k in 1..=10 {
            p.finger(1, Phase::Move, from + Vec2::new(0.0, 0.4 * screen.density * k as f32), 0.06);
        }
        let to = p.on_screen((1040.0, 680.0));
        for k in 1..=8 {
            p.finger(1, Phase::Move, from.lerp(to, k as f32 / 8.0), 0.016);
        }
        p.finger(1, Phase::Up, to, 0.016);
        assert_eq!(p.tool(), Tool::Bone, "{screen:?}");
        assert_eq!(p.keys("Bone Rotation B2"), Some(vec![1, 6]), "{screen:?}");
    }
}

/// A finger held still away from the bones takes the pipette up for as long as it is down; the bone
/// tool is back in hand as it lifts, with its rig, its bone and its rows. (The rig was let go: the
/// transform tool was in hand, the bones and their keys gone from the canvas and the timeline.)
#[test]
fn the_pipette_taken_up_by_a_hold_gives_the_bone_tool_back_with_its_rig() {
    for screen in [PHONE, TABLET] {
        let mut p = Person::new(Art::Pixels, screen);
        p.rigged();
        p.s.set_keyframe_mode(true);
        p.s.go_to_frame(6);
        p.drag(&[(1080.0, 540.0), (1040.0, 680.0)]);
        let rows: Vec<String> = p.s.key_rows().into_iter().map(|r| r.label).collect();
        let away = p.on_screen((200.0, 200.0));
        p.finger(1, Phase::Down, away, 1.0);
        p.finger(1, Phase::Move, away, 0.45);
        assert_eq!(p.tool(), Tool::Pipette, "{screen:?}: held");
        p.finger(1, Phase::Up, away, 0.2);
        assert_eq!(p.tool(), Tool::Bone, "{screen:?}: lifted");
        assert!(p.s.bone_bar().is_some_and(|b| b.transform), "{screen:?}");
        assert_eq!(p.s.bone_gizmo().map(|g| g.bones.iter().filter(|b| b.selected).count()), Some(1), "{screen:?}");
        assert_eq!(p.s.key_rows().into_iter().map(|r| r.label).collect::<Vec<_>>(), rows, "{screen:?}");
        assert_eq!(p.keys("Bone Rotation B2"), Some(vec![1, 6]), "{screen:?}");
    }
}

/// The scene played, or the timeline scrubbed, past the rig's drawing and back: the bone tool is in
/// hand again with its rows, and a finger poses a bone and keys it. (The transform tool was left in
/// its place without a word: the bones' rows were gone and the finger moved the layer.)
#[test]
fn the_bone_tool_is_in_hand_again_back_on_its_rigs_drawing() {
    // the rig's drawing on frames 1 to 12, another after it to 24
    let scene = || {
        let mut p = project(Art::Pixels);
        let mut d = p.new_drawing(FRAMES + 1, FRAMES);
        d.layers[0].pixels.paste(500, 500, 300, 300, &[200, 40, 40, 255].repeat(300 * 300));
        p.scenes[0].layers[0].drawings.push(d);
        p
    };
    for played in [true, false] {
        let mut p = Person::with(scene(), TABLET);
        p.rigged();
        p.s.set_keyframe_mode(true);
        if played {
            // played from frame 1 and paused on frame 19, then back
            p.s.with(|st| {
                st.editor.play_pause(0.0);
                for k in 1..=18 {
                    st.editor.tick(f64::from(k) / 24.0 + 0.001);
                }
                assert_eq!(st.editor.tool(), Tool::Bone, "playing puts no tool down");
                assert!(st.editor.bone_bar().is_some(), "nor changes the bar");
                st.editor.play_pause(0.8);
                assert_eq!(st.editor.frame(), 19);
            });
        } else {
            p.s.go_to_frame(19);
        }
        // no rig here: the usual tools
        assert_eq!(p.tool(), Tool::Pointer, "played {played}");
        assert!(p.s.bone_bar().is_none());
        p.s.go_to_frame(6);
        assert_eq!(p.tool(), Tool::Bone, "played {played}");
        assert!(p.s.bone_bar().is_some_and(|b| b.transform));
        p.drag(&[(1080.0, 540.0), (1040.0, 680.0)]);
        assert_eq!(p.keys("Bone Rotation B2"), Some(vec![1, 6]), "played {played}");
        // a tool picked meanwhile stays
        p.s.go_to_frame(19);
        p.s.tap_tool(Tool::Brush);
        p.s.go_to_frame(6);
        assert_eq!(p.tool(), Tool::Brush, "played {played}");
        assert!(p.s.bone_bar().is_none(), "played {played}: the brush with the usual bar");
        // and so does the transform tool once it moved something
        let rig = p.s.effects(false)[0].id;
        p.s.select_effect(Some(rig));
        p.s.pick_bone_mode(BoneMode::Transform);
        p.s.go_to_frame(19);
        p.drag(&[(650.0, 650.0), (700.0, 700.0)]);
        assert!(p.s.with(|st| st.editor.can_undo()));
        p.s.go_to_frame(6);
        assert_eq!(p.tool(), Tool::Pointer, "played {played}: something moved meanwhile");
    }
}

/// Edit Bones from the transform tool's menu with the FX switch off turns it on, as picking the rig
/// does: the bone moved poses the art and is keyed. (It moved the bone's rest: no key, nothing bent.)
#[test]
fn edit_bones_with_effects_hidden_shows_them_so_a_bone_moved_is_keyed() {
    let mut p = Person::new(Art::Pixels, TABLET);
    p.rigged();
    p.s.bone_back();
    p.s.set_effects_enabled(false);
    p.s.set_keyframe_mode(true);
    p.s.go_to_frame(6);
    assert!(p.s.with(|st| st.editor.edit_bones()));
    p.s.pick_bone_mode(BoneMode::Transform);
    p.drag(&[(1080.0, 540.0), (1040.0, 680.0)]);
    assert_eq!(p.keys("Bone Rotation B2"), Some(vec![1, 6]));
}

/// A Mesh effect added beside the rig, with no point or too few for a triangle yet: the art stays in
/// sight under every tool, played and exported, and the bones bend it still. (The layer showed
/// nothing from the moment a tool that shows effects was in hand, and an export left it out.)
#[test]
fn a_mesh_just_added_beside_bones_never_hides_the_art() {
    for art in [Art::Pixels, Art::Shapes] {
        for points in [0, 1, 2] {
            let what = format!("{art:?}, a mesh of {points} points");
            let mut p = Person::new(art, TABLET);
            let (at_rest, own) = (p.art_shown(), p.pictures());
            let exported = p.art_exported();
            p.rigged();
            assert!(p.s.add_effect(false, MESH));
            for k in 0..points {
                p.tap((700.0 + 150.0 * k as f32, 520.0));
            }
            assert_eq!(p.s.mesh_gizmo().map(|g| g.points.len()), Some(points), "{what}");
            for mode in [MeshMode::Add, MeshMode::Cut, MeshMode::Transform] {
                p.s.pick_mesh_mode(mode);
                assert_eq!(p.art_shown(), at_rest, "{what}, the mesh tool in {mode:?}");
            }
            assert_eq!(p.art_exported(), exported, "{what}, exported");
            let rig = p.s.effects(false)[0].id;
            p.s.select_effect(Some(rig));
            p.s.pick_bone_mode(BoneMode::Transform);
            assert_eq!(p.art_shown(), at_rest, "{what}, the bone tool");
            p.s.go_to_frame(8);
            p.drag(&[(1080.0, 540.0), (1060.0, 640.0), (1000.0, 710.0)]);
            let posed = p.art_shown();
            assert!(posed != at_rest && posed * 10 > at_rest * 6, "{what}: {posed} posed of {at_rest}");
            assert!(p.art_exported() * 10 > exported * 6, "{what}, posed and exported");
            p.s.tap_tool(Tool::Pointer);
            assert!(p.art_shown() * 10 > at_rest * 6, "{what}, the transform tool");
            p.s.play_pause();
            assert!(p.art_shown() * 10 > at_rest * 6, "{what}, played");
            p.s.play_pause();
            assert!(p.pictures() == own, "{what}: the layer's own picture untouched");
        }
    }
}

/// A bone deleted from its menu while one under it was moved by its head: the art stays where that
/// bone has it. (The bone under it, its keys read another way, took the art to the canvas's corner.)
#[test]
fn a_bone_deleted_from_its_menu_never_takes_the_art_away() {
    for art in [Art::Pixels, Art::Shapes] {
        let mut p = Person::new(art, TABLET);
        let at_rest = p.art_shown();
        p.rigged();
        p.s.go_to_frame(8);
        // B2 moved down a little by the spot at its head, then B1 tapped, tapped again, deleted
        p.drag(&[(885.0, 540.0), (885.0, 570.0), (885.0, 600.0)]);
        let posed = p.art_shown();
        assert!(posed * 10 > at_rest * 6, "{art:?}: {posed} posed of {at_rest}");
        p.tap((700.0, 540.0));
        p.tap((700.0, 540.0));
        assert!(p.s.transform_action(TransformAction::BoneDelete), "{art:?}");
        assert_eq!(p.s.bone_gizmo().map(|g| g.bones.len()), Some(1), "{art:?}");
        for f in [8, 4, 1] {
            p.s.go_to_frame(f);
            let n = p.art_shown();
            assert!(n * 10 > at_rest * 6, "{art:?}, frame {f}: {n} in sight of {at_rest}");
        }
    }
}

/// A row holding the rig deleted, and everything undone and done again, by two and three fingers, by
/// the buttons and by keys: the art and its rig come back whole each time.
#[test]
fn a_rigged_row_deleted_comes_back_whole_however_it_is_undone() {
    for art in [Art::Pixels, Art::Shapes] {
        let mut p = Person::new(art, TABLET);
        p.s.with(|st| {
            assert!(st.editor.add_layer());
            st.editor.select_layer(1);
        });
        p.rigged();
        p.s.go_to_frame(8);
        p.drag(&[(1080.0, 540.0), (1060.0, 640.0), (1000.0, 710.0)]);
        let (posed, own) = (p.art_shown(), p.pictures());
        for way in ["fingers", "button", "key"] {
            assert!(p.s.with(|st| st.editor.delete_layer(1)), "{art:?} {way}");
            assert_eq!(p.art_shown(), 0, "{art:?} {way}: deleted");
            match way {
                "fingers" => p.fingers_tap(2),
                "button" => assert!(p.s.undo()),
                _ => assert!(p.s.key("z".into(), true, false, false).is_some()),
            }
            assert!(p.pictures() == own, "{art:?} {way}: undone");
            assert_eq!(p.tool(), Tool::Bone, "{art:?} {way}: the bone tool back with its rig");
            assert_eq!(p.art_shown(), posed, "{art:?} {way}: undone");
        }
        // the pose, the mode of the bones and the bones themselves undone one by one: in sight at
        // each, and again as they are done again
        let mut steps = 0;
        while p.s.with(|st| st.editor.undo_steps()) > 1 {
            p.fingers_tap(2);
            steps += 1;
            let n = p.art_shown();
            assert!(n * 10 > posed * 6, "{art:?}, {steps} undone: {n} of {posed}");
        }
        assert!(steps >= 3, "{steps}");
        for k in 1..=steps {
            p.fingers_tap(3);
            let n = p.art_shown();
            assert!(n * 10 > posed * 6, "{art:?}, {k} done again: {n} of {posed}");
        }
        assert!(p.pictures() == own, "{art:?}");
    }
}

/// Numbers one after another, the same each run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n.max(1)
    }
}

/// Whatever is done with a rig in whatever order (bones laid, posed a little, deleted, the rig
/// deleted, a mesh or a warp added beside it and taken away, frames, tools, effects hidden and
/// shown, undo and redo), the art stays in sight after each step and its own picture untouched.
#[test]
fn the_art_stays_in_sight_whatever_is_done_with_its_bones() {
    let mut lost = Vec::new();
    for art in [Art::Pixels, Art::Shapes] {
        // (more seeds and steps for a long look: TC_BONE_SEEDS, TC_BONE_STEPS)
        let asked = |name: &str, usual: u64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(usual);
        for seed in 0..asked("TC_BONE_SEEDS", 12) {
            let mut dice = Dice(seed * 7919 + 17);
            let mut p = Person::new(art, if seed % 2 == 0 { PHONE } else { TABLET });
            let (at_rest, own) = (p.art_shown(), p.pictures());
            p.rigged();
            let mut done = Vec::new();
            for step in 0..asked("TC_BONE_STEPS", 40) {
                let kinds = |p: &Person| p.s.effects(false).iter().map(|e| (e.id, e.kind)).collect::<Vec<_>>();
                let of = |p: &Person, kind: i64| kinds(p).into_iter().find(|e| e.1 == kind).map(|e| e.0);
                let did = match dice.below(16) {
                    0..=3 => {
                        // a bone turned or moved a little at the frame
                        if let Some(id) = of(&p, BONES) {
                            p.s.select_effect(Some(id));
                            p.s.pick_bone_mode(BoneMode::Transform);
                            let x = 690.0 + dice.below(400) as f32;
                            let dy = dice.below(160) as f32 - 80.0;
                            p.drag(&[(x, 540.0), (x, 540.0 + dy)]);
                        }
                        "a bone posed"
                    }
                    4 => {
                        if let Some(id) = of(&p, BONES) {
                            p.s.select_effect(Some(id));
                            p.s.pick_bone_mode(BoneMode::Add);
                            p.drag(&[(740.0, 560.0), (740.0 + 40.0 * dice.below(5) as f32, 610.0)]);
                        }
                        "a bone laid"
                    }
                    5 => {
                        // its menu's Delete: the bone tapped, tapped again, deleted
                        if let Some(id) = of(&p, BONES) {
                            p.s.select_effect(Some(id));
                            p.s.pick_bone_mode(BoneMode::Transform);
                            let at = (640.0 + dice.below(400) as f32, 540.0);
                            p.tap(at);
                            p.tap(at);
                            p.s.transform_action(TransformAction::BoneDelete);
                        }
                        "a bone deleted"
                    }
                    6 => {
                        match of(&p, BONES) {
                            Some(id) if dice.below(3) == 0 => p.s.delete_effect(false, id),
                            Some(_) => false,
                            None => p.s.add_effect(false, BONES),
                        };
                        "the rig deleted or added"
                    }
                    7 => {
                        match of(&p, MESH) {
                            Some(id) => p.s.delete_effect(false, id),
                            None => p.s.add_effect(false, MESH),
                        };
                        "a mesh added or deleted"
                    }
                    8 => {
                        match of(&p, WARP) {
                            Some(id) => p.s.delete_effect(false, id),
                            None => p.s.add_effect(false, WARP),
                        };
                        "a warp added or deleted"
                    }
                    9 => {
                        p.s.set_effects_enabled(dice.below(2) == 0);
                        "effects hidden or shown"
                    }
                    10 => {
                        let tools = [Tool::Brush, Tool::Pointer, Tool::Eraser, Tool::Selection];
                        p.s.tap_tool(tools[dice.below(4) as usize]);
                        "a tool picked"
                    }
                    11 => {
                        p.s.go_to_frame(1 + dice.below(u64::from(FRAMES)) as u32);
                        "another frame"
                    }
                    12 | 13 => {
                        // (never past the first: the art is in the project as opened)
                        p.fingers_tap(2);
                        "undone"
                    }
                    14 => {
                        p.fingers_tap(3);
                        "done again"
                    }
                    _ => {
                        p.s.play_pause();
                        let _ = p.art_shown();
                        p.s.play_pause();
                        "played"
                    }
                };
                done.push(did);
                let n = p.art_shown();
                if n * 10 < at_rest * 4 {
                    lost.push(format!("{art:?} seed {seed} step {step}: {n} of {at_rest} in sight after {done:?}"));
                    break;
                }
                assert!(p.pictures() == own, "{art:?} seed {seed} step {step}: the picture changed after {done:?}");
            }
        }
    }
    assert!(lost.is_empty(), "{}", lost.join("\n"));
}

/// The log says each undo and redo, what it took back and who asked; what was deleted and what the
/// project holds after it; and the bone tool giving way and coming back: so a report of art or keys
/// gone tells what went. The same again and again is kept once on the list of the last things done.
#[test]
fn the_log_tells_undos_redos_what_was_deleted_and_the_bone_tool_giving_way() {
    use crate::applog::{actions, notes};
    let mut p = Person::new(Art::Pixels, TABLET);
    p.s.with(|st| {
        assert!(st.editor.add_layer());
        st.editor.select_layer(1);
    });
    let (last, lines) = notes::capture::captured(|| {
        actions::capture::captured(|| {
            p.rigged();
            p.s.select_layer(0);
            p.s.select_layer(1);
            p.s.with(|st| assert!(st.editor.delete_layer(1)));
            p.fingers_tap(2);
            p.fingers_tap(2);
            p.fingers_tap(2);
            p.s.undo();
            p.s.redo();
            p.s.key("z".into(), true, false, false);
            actions::action_lines()
        })
    });
    let has = |line: &str| assert!(lines.iter().any(|l| l == line), "{line:?} not in {lines:#?}");
    has("tool: the bone tool gave way to the transform tool: what it works on isn't shown here");
    has("tool: the bone tool back in hand: what it works on shows again");
    has("deleted: Row Deleted with the bone tool: 1 scenes, 0 symbols, 2 layers, 2 drawings, 1 painted before, \
         1 scenes, 0 symbols, 1 layers, 1 drawings, 0 painted now");
    has("undo: Row Deleted undone by a two-finger tap");
    has("undo: Bone undone by a two-finger tap");
    has("undo: New Effect undone by its button");
    has("redo: New Effect redone by its button");
    has("undo: New Effect undone by a key");
    // the two bones undone by fingers are one entry of the last things done
    let said: Vec<&str> = last.iter().map(|l| l.split_once(' ').map_or("", |(_, t)| t)).collect();
    assert!(said.contains(&"undo: Bone undone by a two-finger tap (2 times in a row)"), "{said:#?}");
}
