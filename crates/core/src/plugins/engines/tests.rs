//! Brush engines behind the `brush_engine` door, end to end: a module written out here as an engine
//! would be built, and the universal Krita brushes plugin the app comes with.

use std::sync::Arc;
use std::time::Duration;

use craft_plugin_host::brushes::field;
use craft_plugin_host::records::Record;
use serde_json::json;
use tooncraft_engine::geom::Vec2;

use super::*;
use crate::Session;
use crate::editor::Tool;
use crate::plugins::tests::{manifest, package_of, store, wait_for};
use crate::plugins::{PluginPlace, api, host};

fn escaped(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("\\{b:02x}")).collect()
}

/// What an engine's import answers: one brush called `name`, its data `data`.
fn made_record(name: &str, data: &[u8]) -> Vec<u8> {
    let mut brush = Record::default();
    brush.field(field::MADE_NAME, name.as_bytes()).field(field::MADE_DATA, data);
    let mut made = Record::default();
    made.field(field::MADE, &brush.bytes());
    made.bytes()
}

/// A look of one square tip `side` pixels across, its dabs laid over each other.
fn square_look(side: u32) -> Vec<u8> {
    let mut tip = Record::default();
    tip.field(field::TIP_WIDTH, &side.to_le_bytes())
        .field(field::TIP_HEIGHT, &side.to_le_bytes())
        .field(field::TIP_PIXELS, &vec![255; (side * side) as usize]);
    let mut look = Record::default();
    look.field(field::TIP, &tip.bytes()).field(field::BUILD, &[0]);
    look.bytes()
}

/// Lays a dab 8 across, whole, at each sample it is handed.
const DABS: &str = r#"
    (local.set $n (i32.div_u (local.get $len) (i32.const 32)))
    (block $done (loop $each
        (br_if $done (i32.ge_u (local.get $i) (local.get $n)))
        (local.set $from (i32.add (i32.const 8192) (i32.mul (local.get $i) (i32.const 32))))
        (local.set $to (i32.add (i32.const 65536) (i32.mul (local.get $i) (i32.const 96))))
        (memory.fill (local.get $to) (i32.const 0) (i32.const 96))
        (f32.store (local.get $to) (f32.load (local.get $from)))
        (f32.store offset=4 (local.get $to) (f32.load offset=4 (local.get $from)))
        (f32.store offset=8 (local.get $to) (f32.const 8))
        (f32.store offset=16 (local.get $to) (f32.const 1))
        (f32.store offset=20 (local.get $to) (f32.const 1))
        (f32.store offset=24 (local.get $to) (f32.const 1))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $each)))
    (global.set $out (i32.const 65536))
    (local.get $n)"#;

/// Never ends.
const LOOPS: &str = "(loop $l (br $l)) (i32.const 0)";

/// A version 2 brush engine under the neutral names: it opens the door as it starts; its import
/// makes one brush, Pen, of the data `pen data`; its load answers a look of one square tip; a
/// stroke's samples do `add` (`$len` bytes of them at 8192, the dabs at 65536; `$seen` how many of the
/// screen's points a pixel spans, as the stroke's start told it last, 0 if it never did).
fn engine_module(add: &str) -> Vec<u8> {
    engine_module_as("craft", add)
}

/// The same under `family`'s names (`craft`, `procraft`, `tooncraft`).
fn engine_module_as(family: &str, add: &str) -> Vec<u8> {
    let made = made_record("Pen", b"pen data");
    let look = square_look(4);
    let (method, args) = ("doors.open", r#"{"door":"brush_engine"}"#);
    wat::parse_str(format!(
        r#"(module
            (import "{family}@1" "call" (func $call (param i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 16)
            (global $out (mut i32) (i32.const 0))
            (global $seen (mut f32) (f32.const 0))
            (data (i32.const 1024) "{made}")
            (data (i32.const 2048) "{look}")
            (data (i32.const 4000) "{method}")
            (data (i32.const 4100) "{args}")
            (func (export "{family}_alloc") (param i32) (result i32) (i32.const 300000))
            (func (export "{family}_start") (result i32)
                (drop (call $call (i32.const 4000) (i32.const {method_len}) (i32.const 4100) (i32.const {args_len})))
                (i32.const 0))
            (func (export "{family}_message") (param i32 i32) (result i32) (i32.const 0))
            (func (export "{family}_brush_in") (param i32) (result i32) (i32.const 8192))
            (func (export "{family}_brush_out") (result i32) (global.get $out))
            (func (export "{family}_brush_import") (param i32 i32) (result i32)
                (global.set $out (i32.const 1024)) (i32.const {made_len}))
            (func (export "{family}_brush_load") (param i32 i32) (result i32)
                (global.set $out (i32.const 2048)) (i32.const {look_len}))
            (func (export "{family}_brush_begin") (param $len i32) (result i32) (local $last i32)
                (local.set $last (i32.add (i32.const 8182) (local.get $len)))
                (if (i32.eq (i32.load16_u (local.get $last)) (i32.const 13))
                    (then (global.set $seen (f32.load offset=6 (local.get $last)))))
                (i32.const 7))
            (func (export "{family}_brush_add") (param $stroke i32) (param $len i32) (result i32)
                (local $n i32) (local $i i32) (local $from i32) (local $to i32)
                {add})
            (func (export "{family}_brush_end") (param i32) (result i32) (i32.const 0)))"#,
        made = escaped(&made),
        look = escaped(&look),
        method_len = method.len(),
        args = args.replace('"', "\\\""),
        args_len = args.len(),
        made_len = made.len(),
        look_len = look.len(),
    ))
    .unwrap()
}

/// Plugins in a folder of their own (Restricted mode off), the engine `add` imported as `jane.pens`
/// with its card (a studio action, an engine for `.pens` files) and on, a session working with them,
/// and its door open.
fn pens_on(name: &str, add: &str) -> (Arc<Plugins>, Arc<Session>, std::path::PathBuf) {
    let dir = store(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("restricted"), "off").unwrap();
    let plugins = Plugins::kept_in(Some(dir.clone()), &[]);
    let mut m = manifest("jane.pens", "1.0.0");
    m["actions"] = json!([{ "key": "studio", "label": "Pen studio" }]);
    m["brush_engines"] = json!([{ "key": "pens", "label": "Pens", "accepts": ["pens"], "studio": "studio" }]);
    assert_eq!(plugins.install(package_of(&m, &engine_module(add), &[])), None);
    let session = Session::with_canvas(200, 120, 24);
    session.use_plugins(Arc::clone(&plugins));
    assert_eq!(plugins.set_on("jane.pens".into(), true), None);
    assert!(wait_for(Duration::from_secs(20), || !plugins.engines.engines().is_empty()), "its door opened");
    (plugins, session, dir)
}

/// The brush named `name` the library holds that an engine made picked for the brush tool: its
/// binding.
fn pick_engine_brush(session: &Session, name: &str) -> Binding {
    let mut st = session.shared.state.lock();
    let e = &mut st.editor;
    let (c, i, binding) = e
        .library()
        .collections
        .iter()
        .enumerate()
        .find_map(|(c, col)| {
            col.brushes
                .iter()
                .enumerate()
                .find_map(|(i, b)| (b.name == name).then(|| Binding::of(b).map(|bd| (c, i, bd))).flatten())
        })
        .expect("a brush an engine made");
    e.pick_tool(Tool::Brush);
    e.show_collection(c);
    e.pick_brush(i);
    binding
}

/// A stroke across the canvas at `y` (canvas pixels, from 20 to 180 a pixel at a time, the pen
/// pressed fully) on a new layer: its pixels (premultiplied RGBA, 200 × 120).
fn draw(session: &Session, y: f32) -> Vec<u8> {
    draw_to(session, y, 180)
}

/// [`draw`] ending at `end` (canvas x).
fn draw_to(session: &Session, y: f32, end: i32) -> Vec<u8> {
    let mut st = session.shared.state.lock();
    let e = &mut st.editor;
    e.pick_tool(Tool::Brush);
    e.set_brush_strength(1.0);
    assert!(e.add_drawing_layer() || e.current_drawing().is_none());
    let to = e.view().to_screen();
    let points: Vec<Vec2> = (20..=end).map(|x| to.apply(Vec2::new(x as f32, y))).collect();
    let (first, rest) = points.split_first().unwrap();
    assert!(e.stroke_begin(*first, 1.0));
    for p in rest {
        e.stroke_to(*p, 1.0);
    }
    e.stroke_end();
    let layer = e.current_drawing().and_then(|d| d.layers.get(e.selected_drawing_layer())).unwrap();
    layer.pixels.read_rect(layer.pixels.bounds())
}

fn alpha(rgba: &[u8], x: usize, y: usize) -> u8 {
    rgba[(y * 200 + x) * 4 + 3]
}

#[test]
fn a_brush_engine_behind_its_door_makes_brushes_and_lays_their_stamps() {
    let (plugins, session, dir) = pens_on("engine-door", DABS);
    let card = plugins.plugins().into_iter().find(|p| p.id == "jane.pens").unwrap();
    assert!(card.adds.iter().any(|a| a == "a brush engine for .pens files"), "{:?}", card.adds);
    assert!(card.actions.iter().any(|a| a.key == "jane.pens.studio" && a.place == PluginPlace::Card));
    // a file the app can't read itself comes in through the engine: a brush of its own
    assert!(session.import_brushes(b"PENS".to_vec(), "set.pens".into()).is_ok());
    let binding = pick_engine_brush(&session, "Pen");
    assert_eq!(binding.key, "jane.pens.pens");
    assert_eq!(plugins.engines.data_of(&binding.data).as_deref(), Some(&b"pen data"[..]));
    // its look made as it came in
    assert!(plugins.engines.look_settled(&binding));
    assert_eq!(session.brush_studio_action().as_deref(), Some("jane.pens.studio"));
    // the brush editor opens its studio in its place
    assert!(session.open_brush_editor());
    assert!(session.brush_editor().is_none());
    // its preview in the library drawn by the engine
    let (c, i) = {
        let st = session.shared.state.lock();
        st.editor.library().find(&st.editor.brush().id).unwrap()
    };
    let preview = |s: &Session| s.brush_preview(c as u32, i as u32, 250, 80).unwrap().pixels;
    let preview_on = preview(&session);
    assert!(preview_on.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
    // drawn by the engine: its square stamps, 8 across, at each sample along the stroke
    let on = draw(&session, 60.0);
    for x in [24, 60, 100, 140, 170] {
        assert!(alpha(&on, x, 60) > 250, "a stamp at {x}");
        assert!(alpha(&on, x, 63) > 250 && alpha(&on, x, 57) > 250, "4 each side of {x}");
        assert_eq!(alpha(&on, x, 66), 0, "nothing 6 below {x}");
    }
    // one undo step, as any stroke
    assert!(session.undo());
    // with its plugin off it draws as the app read it: a round brush of its own size
    let host = plugins.host("jane.pens").unwrap();
    assert_eq!(plugins.set_on("jane.pens".into(), false), None);
    assert!(wait_for(Duration::from_secs(10), || host.has_ended()));
    assert!(plugins.engines.engines().is_empty());
    assert_eq!(session.brush_studio_action(), None);
    let off = draw(&session, 60.0);
    assert!(off.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
    assert_ne!(off, on);
    assert_ne!(preview(&session), preview_on, "its preview as the app read it");
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_brush_engine_that_runs_over_is_switched_off_and_its_stroke_ends_where_it_got_to() {
    let (plugins, session, dir) = pens_on("engine-runs-over", LOOPS);
    assert!(session.import_brushes(b"PENS".to_vec(), "set.pens".into()).is_ok());
    pick_engine_brush(&session, "Pen");
    let started = std::time::Instant::now();
    let _ = draw(&session, 60.0);
    // cut at its quarter second, once: off
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
    assert!(wait_for(Duration::from_secs(10), || plugins.host("jane.pens").is_none()));
    let card = plugins.plugins().into_iter().find(|p| p.id == "jane.pens").unwrap();
    assert!(!card.on);
    assert_eq!(card.problem.as_deref(), Some(host::Stop::TooSlow.text()));
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_brush_engine_answers_under_whichever_names_its_module_uses() {
    let dir = store("engine-names");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("restricted"), "off").unwrap();
    let plugins = Plugins::kept_in(Some(dir.clone()), &[]);
    let session = Session::with_canvas(200, 120, 24);
    session.use_plugins(Arc::clone(&plugins));
    for family in craft_plugin_host::format::FAMILIES {
        let id = format!("jane.{family}-pens");
        let mut m = manifest(&id, "1.0.0");
        // another app's names run here as the file names this app
        m["apps"] = json!({ "tooncraft": "0.0.1" });
        let ending = format!("{}pens", &family[..1]);
        m["brush_engines"] = json!([{ "key": "pens", "label": "Pens", "accepts": [ending] }]);
        assert_eq!(plugins.install(package_of(&m, &engine_module_as(family, DABS), &[])), None, "{family}");
        assert_eq!(plugins.set_on(id.clone(), true), None, "{family}");
        assert!(
            wait_for(Duration::from_secs(20), || plugins.engines.engines().iter().any(|(i, _)| *i == id)),
            "{family}: its door opened"
        );
        assert!(session.import_brushes(b"PENS".to_vec(), format!("set.{ending}")).is_ok(), "{family}");
        let made = session
            .shared
            .state
            .lock()
            .editor
            .library()
            .collections
            .iter()
            .flat_map(|c| &c.brushes)
            .any(|b| Binding::of(b).is_some_and(|bd| bd.key == format!("{id}.pens")));
        assert!(made, "{family}: its engine made a brush");
    }
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn settings_a_plugin_gives_after_its_doors_opened_reach_the_copy_behind_them() {
    let (plugins, _session, dir) = pens_on("late-settings", DABS);
    let controls =
        |p: &Plugins| locked(&p.engines.opened).iter().find(|o| o.id == "jane.pens").unwrap().controls.clone();
    // its door opened as it started, before it gave any settings
    assert!(controls(&plugins).is_empty());
    let mut state = host::HostState::bare(plugins.host("jane.pens").unwrap());
    let rows = json!({ "rows": [
        { "type": "slider", "key": "size", "label": "Size", "least": 1, "most": 50, "value": 8 },
        { "type": "switch", "key": "wet", "label": "Wet", "value": true }
    ] });
    assert!(api::call(&mut state, "ui.settings", rows).is_ok());
    // told the copy, and kept for the copies made from now
    assert_eq!(controls(&plugins), [8.0, 1.0]);
    assert!(plugins.set_slider("jane.pens.size".into(), 20.0).is_some());
    assert_eq!(controls(&plugins), [20.0, 1.0]);
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn doors_this_app_has_open_and_others_are_told_why_not() {
    let (plugins, _session, dir) = pens_on("engine-doors", DABS);
    let mut state = host::HostState::bare(plugins.host("jane.pens").unwrap());
    assert_eq!(api::call(&mut state, "doors.list", serde_json::Value::Null).unwrap(), json!(["brush_engine"]));
    let refused = |door: &str| {
        api::call(&mut host::HostState::bare(plugins.host("jane.pens").unwrap()), "doors.open", json!({ "door": door }))
            .unwrap_err()
            .code
    };
    assert_eq!(refused("view_look"), "unsupported");
    assert_eq!(refused("nothing"), "not_found");
    // closed: its engines go
    assert!(api::call(&mut state, "doors.close", json!({ "door": "brush_engine" })).is_ok());
    assert!(plugins.engines.engines().is_empty());
    assert_eq!(api::call(&mut state, "doors.list", serde_json::Value::Null).unwrap(), json!([]));
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_engines_data_is_kept_beside_the_library_and_let_go_of_with_its_brush() {
    let (plugins, session, dir) = pens_on("engine-data", DABS);
    let library = dir.join("library");
    session.set_brush_folder(library.to_string_lossy().into_owned());
    assert!(session.import_brushes(b"PENS".to_vec(), "set.pens".into()).is_ok());
    let binding = pick_engine_brush(&session, "Pen");
    let kept = library.join("engine-data").join(&binding.data);
    assert_eq!(std::fs::read(&kept).unwrap(), b"pen data");
    // the brush's own file names it, small
    let files: Vec<String> = std::fs::read_dir(&library)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.ends_with(".tsbrush"))
        .collect();
    let own = files
        .iter()
        .map(|n| std::fs::read_to_string(library.join(n)).unwrap())
        .find(|text| text.contains(&binding.data))
        .expect("the brush's file names its engine and data");
    assert!(own.contains("jane.pens.pens"));
    // read again by a new run: the same data
    let fresh = EngineDoors::new(None, std::sync::Weak::new());
    fresh.set_library(Some(library.clone()));
    assert_eq!(fresh.data_of(&binding.data).as_deref(), Some(&b"pen data"[..]));
    // its brush deleted, its data goes too
    {
        let mut st = session.shared.state.lock();
        let (c, i) = st.editor.library().find(&st.editor.brush().id.clone()).unwrap();
        assert!(st.editor.delete_library_brush(c, i));
        crate::brush_api::keep_library(&mut st);
    }
    assert!(!kept.exists());
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_look_is_fitted_onto_the_apps_painting() {
    let mut tip = Record::default();
    tip.field(field::TIP_WIDTH, &2_u32.to_le_bytes())
        .field(field::TIP_HEIGHT, &1_u32.to_le_bytes())
        .field(field::TIP_PIXELS, &[255, 0, 0, 255, 0, 0, 255, 128]);
    let mut texture = Record::default();
    texture
        .field(field::TIP_WIDTH, &2_u32.to_le_bytes())
        .field(field::TIP_HEIGHT, &2_u32.to_le_bytes())
        .field(field::TIP_PIXELS, &[0, 255, 255, 0])
        .floats(field::TEXTURE_SCALE, &[3.0])
        .field(field::TEXTURE_MODE, &38_u32.to_le_bytes());
    let mut second_tip = Record::default();
    second_tip
        .field(field::TIP_WIDTH, &1_u32.to_le_bytes())
        .field(field::TIP_HEIGHT, &1_u32.to_le_bytes())
        .field(field::TIP_PIXELS, &[255]);
    let mut second = Record::default();
    second.field(field::TIP, &second_tip.clone().bytes()).field(field::SECOND_COMBINE, &1_u32.to_le_bytes());
    let mut look = Record::default();
    look.field(field::TIP_KIND, &[1])
        .field(field::TIP, &tip.bytes())
        .field(field::BUILD, &[1])
        .field(field::BLEND, &1_u32.to_le_bytes())
        .field(field::TEXTURE, &texture.bytes())
        .field(field::SECOND, &second.bytes());
    let look = door::read_look(&look.bytes()).unwrap();
    let sha = "ab".repeat(32);
    let fitted = fit(look, &sha).unwrap();
    let brush = drawn_brush(&BrushSettings::new_brush(), &fitted);
    assert_eq!(brush.shape, format!("tooncraft.engine.{}.tip0", &sha[..16]));
    assert_eq!(brush.blend_mode, BlendMode::Multiply);
    assert_eq!(brush.grain_blend_mode, BlendMode::Add);
    assert_eq!(brush.grain_scale, 3.0);
    assert_eq!(brush.dual_blend_mode, BlendMode::Multiply);
    assert!(brush.dual.is_some() && fitted.second_tips.len() == 1);
    // a picture tip's colour, weighed by how opaque each pixel is: red, then blue at half
    let colour = fitted.tip_colours[0].unwrap();
    assert!((colour.r - 2.0 / 3.0).abs() < 0.01 && (colour.b - 1.0 / 3.0).abs() < 0.01, "{colour:?}");
    // a dab: towards its opacity by its flow, its own colour, the texture at its strength, flipped
    let mut words = [0_u32; 24];
    for (i, v) in [(0, 10.0_f32), (1, 20.0), (2, 6.0), (3, 0.5), (4, 0.5), (5, 0.8), (6, 0.25), (12, 0.6)] {
        words[i] = v.to_bits();
    }
    words[7] = 3;
    words[8] = flag::OWN_COLOUR | flag::FLIP_DOWN;
    words[9] = 1.0_f32.to_bits();
    let dab = dab_of(&door::Dab { words }, &fitted, false).unwrap();
    assert_eq!((dab.x, dab.y, dab.radius, dab.aspect, dab.angle), (10.0, 20.0, 3.0, 0.5, 0.5));
    assert_eq!((dab.flow, dab.opacity, dab.tip, dab.flip), (0.25, 0.8, 3, [false, true]));
    assert_eq!(dab.colour, Some(Rgba::new(1.0, 0.0, 0.0, 1.0)));
    assert_eq!((dab.grain_depth, dab.grain_movement), (0.6, 1.0));
    // one that only asks what is under it lays nothing
    words[8] = flag::TELLS_UNDER;
    assert!(dab_of(&door::Dab { words }, &fitted, false).is_none());
    // the newer look fields: a build, a texture fixed to the canvas and turned, an opacity range
    let mut fixed = Record::default();
    fixed
        .field(field::TIP_WIDTH, &2_u32.to_le_bytes())
        .field(field::TIP_HEIGHT, &1_u32.to_le_bytes())
        .field(field::TIP_PIXELS, &[10, 200])
        .floats(field::TEXTURE_FIXED, &[0.4])
        .floats(field::TEXTURE_TURN, &[std::f32::consts::FRAC_PI_2])
        .field(field::TEXTURE_MODE, &door::blend::MULTIPLY.to_le_bytes());
    let mut newer = Record::default();
    newer
        .field(field::TIP, &second_tip.bytes())
        .field(field::BUILD, &[3])
        .field(field::TEXTURE, &fixed.bytes())
        .floats(field::OPACITY_RANGE, &[0.2, 0.9]);
    let fitted = fit(door::read_look(&newer.bytes()).unwrap(), &"cd".repeat(32)).unwrap();
    let brush = drawn_brush(&BrushSettings::new_brush(), &fitted);
    assert_eq!((brush.min_opacity, brush.max_opacity), (0.2, 0.9));
    assert_eq!((brush.grain_mode, brush.grain_depth), (GrainMode::PerStroke, 0.4));
    assert_eq!(build_of(fitted.look.build), BuildUp::Gradual);
    // turned a quarter: two across became two down, the first at the top
    let (_, grain_scale, _) = fitted.grain.unwrap();
    assert_eq!(grain_scale, 1.0);
    assert_eq!(quarter_turned(2, 1, &[10, 200], std::f32::consts::FRAC_PI_2), (1, 2, vec![10, 200]));
    assert_eq!(quarter_turned(2, 1, &[10, 200], std::f32::consts::PI), (2, 1, vec![200, 10]));
    assert_eq!(quarter_turned(2, 1, &[10, 200], 0.3), (2, 1, vec![10, 200]), "not a quarter: as it is");
    // a fixed texture bites the whole stroke: no dab carries its strength
    words[8] = 0;
    assert_eq!(dab_of(&door::Dab { words }, &fitted, false).unwrap().grain_depth, 0.0);
    // the texture's soft rules are its rules
    assert_eq!(texture_blend_of(door::texture::OVERLAY + door::texture::SOFT), BlendMode::Overlay);
    // the blends a look names, as the app's
    assert_eq!(blend_of(0), Some(BlendMode::Normal));
    assert_eq!(blend_of(25), Some(BlendMode::Luminosity));
    assert_eq!(blend_of(30), None);
    assert_eq!(texture_blend_of(42), BlendMode::Height);
}

/// A dab's threshold words (16, the threshold; 17, the share under it kept) make its tip hard, as
/// a brush with anti-aliasing off draws: at a half, every pixel its tip covers by more than half
/// paints fully and the rest not at all; a threshold of 0, below or not a number leaves it smooth.
#[test]
fn a_dabs_threshold_words_make_its_tip_hard() {
    let fitted = fit(door::read_look(&square_look(4)).unwrap(), &"ef".repeat(32)).unwrap();
    let dab = |threshold: f32, kept: f32| {
        let mut words = [0_u32; 24];
        for (i, v) in [(0, 10.0_f32), (1, 20.0), (2, 6.0), (4, 1.0), (5, 1.0), (6, 1.0), (16, threshold), (17, kept)] {
            words[i] = v.to_bits();
        }
        dab_of(&door::Dab { words }, &fitted, false).unwrap()
    };
    let hard = dab(0.5, 0.0);
    assert_eq!(hard.threshold, [0.5, 0.0]);
    assert_eq!([0.2, 0.5, 0.51, 0.9].map(|c| hard.made_hard(c)), [Some(0.0), Some(0.0), Some(1.0), Some(1.0)]);
    // a share kept: under a half by no more than that share of it stays as it is
    let eased = dab(0.5, 0.5);
    assert_eq!(eased.threshold, [0.5, 0.5]);
    assert_eq!([0.2, 0.4, 0.6].map(|c| eased.made_hard(c)), [Some(0.0), Some(0.4), Some(1.0)]);
    // past the ends: held to them
    assert_eq!(dab(1.7, 2.0).threshold, [1.0, 1.0]);
    assert_eq!(dab(0.5, -1.0).threshold, [0.5, 0.0]);
    // none: smooth as before
    for none in [0.0, -0.5, f32::NAN, f32::INFINITY] {
        let d = dab(none, 0.0);
        assert_eq!((d.threshold, d.made_hard(0.3)), ([0.0; 2], None), "{none}");
    }
}

// ---- the universal Krita brushes plugin the app comes with

const KRITA: &str = "io.github.artcraftandroid.krita-brushes";

/// A Krita preset called `name` whose tip is `brush` (a `Brush` element), with `more` params: a PNG
/// with only its settings in it, as Krita keeps one.
fn preset(name: &str, brush: &str, more: &str) -> Vec<u8> {
    let xml = format!(
        r#"<Preset name="{name}" paintopid="paintbrush"><param name="brush_definition" type="string"><![CDATA[{brush}]]></param><param name="PaintOpAction" type="string"><![CDATA[1]]></param><param name="CompositeOp" type="string"><![CDATA[normal]]></param><param name="PressureSize" type="string"><![CDATA[false]]></param><param name="OpacityUseCurve" type="string"><![CDATA[false]]></param><param name="FlowUseCurve" type="string"><![CDATA[false]]></param>{more}</Preset>"#
    );
    let chunk = |kind: &[u8], data: &[u8]| {
        let mut c = (data.len() as u32).to_be_bytes().to_vec();
        c.extend_from_slice(kind);
        c.extend_from_slice(data);
        c.extend_from_slice(&[0; 4]);
        c
    };
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    for v in [1_u32, 1] {
        header.extend_from_slice(&v.to_be_bytes());
    }
    header.extend_from_slice(&[8, 0, 0, 0, 0]);
    png.extend(chunk(b"IHDR", &header));
    let mut text = b"preset\0".to_vec();
    text.extend_from_slice(xml.as_bytes());
    png.extend(chunk(b"tEXt", &text));
    png.extend(chunk(b"IEND", &[]));
    png
}

/// A hard square tip 20 across, spaced two of its sizes apart.
const SQUARE: &str = r#"<Brush type="auto_brush" spacing="2" useAutoSpacing="0" angle="0" density="1" randomness="0"><MaskGenerator type="rect" id="default" diameter="20" ratio="1" hfade="1" vfade="1" spikes="2" antialiasEdges="0"/></Brush>"#;
/// A soft round tip 10 across, spaced at a tenth of its size.
const ROUND: &str = r#"<Brush type="auto_brush" spacing="0.1" useAutoSpacing="0" angle="0" density="1" randomness="0"><MaskGenerator type="circle" id="default" diameter="10" ratio="1" hfade="0.5" vfade="0.5" spikes="2" antialiasEdges="1"/></Brush>"#;

/// The Krita brushes plugin the app comes with, added to a folder of its own (off, as it comes) and
/// turned on, a session working with it, and its door open.
fn krita_on(name: &str) -> (Arc<Plugins>, Arc<Session>, std::path::PathBuf) {
    let dir = store(name);
    let krita: Vec<(&str, &[u8])> =
        crate::plugins::bundled::BUNDLED.iter().filter(|(n, _)| *n == "krita-brushes").copied().collect();
    let plugins = Plugins::kept_in(Some(dir.clone()), &krita);
    // the app's own: it runs under Restricted mode
    assert!(plugins.restricted());
    let session = Session::with_canvas(200, 120, 24);
    session.use_plugins(Arc::clone(&plugins));
    assert_eq!(plugins.set_on(KRITA.into(), true), None);
    assert!(wait_for(Duration::from_secs(60), || !plugins.engines.engines().is_empty()), "its door opened");
    (plugins, session, dir)
}

/// What the Krita plugin's engine answers, called on a copy of its code as the app calls it: the
/// brush it makes of the preset `file` (named `name`), then the dabs of a stroke from 20 to 180
/// across at 60 a pixel a millisecond, every word of them.
fn krita_dabs(name: &str, file: &[u8]) -> Vec<u32> {
    let package = super::super::package::read_package(
        crate::plugins::bundled::BUNDLED.iter().find(|(n, _)| *n == "krita-brushes").unwrap().1,
    )
    .unwrap();
    let code = &package.files.iter().find(|(p, _)| p == "plugin.wasm").unwrap().1;
    let mut copy = DoorCopy::start(code, Owner::new(KRITA), MAKING_LIMITS, &[]).unwrap();
    let calls = BrushCalls::of(&mut copy).unwrap();
    let made = calls
        .import(&mut copy, 0, &door::file_record(name, file), (door::IMPORT_FUEL, door::MOST_IMPORT_TIME))
        .unwrap();
    let made = door::read_made(&made);
    assert_eq!(made.len(), 1);
    let look = calls.load(&mut copy, 0, &door::load_record(1, &made[0].data, false)).unwrap().unwrap();
    assert!(door::read_look(&look).is_some());
    let begin = door::Begin {
        brush: 1,
        colour: [0.0; 3],
        secondary: [1.0; 3],
        diameter: 20.0,
        start_diameter: 20.0,
        opacity: 1.0,
        tool: 0,
        pointer: 1,
        seed: 1,
        canvas: [200.0, 120.0],
        ..door::Begin::default()
    };
    let stroke = calls.begin(&mut copy, &begin.record()).unwrap().unwrap();
    let samples: Vec<door::Sample> = (20..=180)
        .map(|x| door::Sample {
            x: x as f32,
            y: 60.0,
            pressure: 1.0,
            time_ms: f64::from(x - 20),
            ..door::Sample::default()
        })
        .collect();
    let mut words = Vec::new();
    for some in samples.chunks(door::SAMPLES_A_CALL) {
        for d in calls.add(&mut copy, stroke, &door::samples_record(some)).unwrap() {
            words.extend_from_slice(&d.words);
        }
    }
    for d in calls.end(&mut copy, stroke).unwrap() {
        words.extend_from_slice(&d.words);
    }
    words
}

/// The SHA-256 of the dabs [`krita_dabs`] answers for the square preset and the round one: the same
/// on either engine, on every device.
const KRITA_DABS: &str = "1b5e29b292796fdc129ab0e04ba885b561128674fa2e9ec7c8095855d1f919c3";
const KRITA_ROUND_DABS: &str = "0820e820663256be7824ff964e23d5eca99bfe7e2ac87f67142d1685cb8fea9d";

#[test]
fn krita_presets_and_bundles_come_in_and_draw_their_squares_where_krita_lays_them() {
    // the engine's dabs, as on any engine and device
    for (name, file, golden) in [
        ("Squares.kpp", preset("Squares", SQUARE, ""), KRITA_DABS),
        ("Rounds.kpp", preset("Rounds", ROUND, ""), KRITA_ROUND_DABS),
    ] {
        let words = krita_dabs(name, &file);
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let digest = super::super::package::sha256(&bytes);
        println!(
            "the Krita engine laid {} dabs of {name} on the {:?}: {digest}",
            words.len() / 24,
            craft_plugin_host::runtime::preferred()
        );
        assert_eq!(digest, golden, "the Krita engine's dabs of {name}");
    }
    let (plugins, session, dir) = krita_on("krita");
    let library = dir.join("library");
    session.set_brush_folder(library.to_string_lossy().into_owned());
    let card = plugins.plugins().into_iter().find(|p| p.id == KRITA).unwrap();
    assert!(card.adds.iter().any(|a| a == "a brush engine for .kpp, .bundle, .myb files"), "{:?}", card.adds);
    // a preset: the app reads it too, and the engine's brush joins it
    assert!(session.import_brushes(preset("Squares", SQUARE, ""), "Squares.kpp".into()).is_ok());
    let binding = pick_engine_brush(&session, "Squares");
    assert!(plugins.engines.look_settled(&binding));
    session.shared.state.lock().editor.set_colour(Rgba::BLACK);
    // the strokes with squares end a pixel past the last square's middle: a dab exactly at a
    // stroke's end lands or not by the engine's float walk along the path (160 px walked in
    // steps can come a hair short at 180), so the end mustn't decide it (the next dab would be
    // at 200, 260 for the bigger tip)
    let on = draw_to(&session, 60.0, 181);
    // squares 20 across where Krita lays them, 40 apart from the first sample on: exactly these
    // pixels painted along the stroke's middle and across the first square, nothing between
    let painted = |row: Option<usize>, column: Option<usize>, pixels: &[u8]| -> Vec<usize> {
        match (row, column) {
            (Some(y), _) => (0..200).filter(|&x| alpha(pixels, x, y) > 0).collect(),
            (_, Some(x)) => (0..120).filter(|&y| alpha(pixels, x, y) > 0).collect(),
            _ => Vec::new(),
        }
    };
    let squares: Vec<usize> = [20, 60, 100, 140, 180].iter().flat_map(|&c| c - 10..c + 10).collect();
    assert_eq!(painted(Some(60), None, &on), squares, "the squares along the stroke");
    assert_eq!(painted(None, Some(20), &on), (50..70).collect::<Vec<_>>(), "the first square, 20 tall");
    assert!(alpha(&on, 20, 60) > 240 && alpha(&on, 60, 60) > 240, "each whole in its middle");
    // a bundle of two presets: each the app reads, the engine's joined
    let mut zip = tooncraft_engine::projfile::ZipWriter::new(0);
    zip.file("mimetype", b"application/x-krita-resourcebundle");
    zip.file("paintoppresets/Squares 2.kpp", &preset("Squares 2", SQUARE, ""));
    zip.file("paintoppresets/Rounds.kpp", &preset("Rounds", ROUND, ""));
    assert!(session.import_brushes(zip.finish(), "Set.bundle".into()).is_ok());
    let rounds = pick_engine_brush(&session, "Rounds");
    assert_ne!(rounds.data, binding.data);
    let round = draw(&session, 30.0);
    // a soft round 10 across, its stamps close together: a line along its middle, nothing far off
    assert!(alpha(&round, 100, 30) > 100, "{}", alpha(&round, 100, 30));
    assert_eq!(alpha(&round, 100, 40), 0);
    pick_engine_brush(&session, "Squares 2");
    // the studio, the plugin's own: the tip made 40 across on its first page
    pick_engine_brush(&session, "Squares");
    let studio = session.brush_studio_action().expect("its plugin's studio");
    assert!(plugins.run_action(studio));
    assert!(wait_for(Duration::from_secs(20), || plugins.panel().is_some()), "the studio's panel");
    let panel = plugins.panel().unwrap();
    assert_eq!(panel.title, "Squares");
    let row = panel
        .rows()
        .iter()
        .position(|r| matches!(r, crate::plugins::PanelRow::Slider { label, .. } if label == "Diameter"))
        .expect("its Diameter");
    assert!(plugins.panel_touched(row as u32, 40.0));
    let changed = || Binding::of(session.shared.state.lock().editor.brush()).is_some_and(|b| b.data != binding.data);
    assert!(wait_for(Duration::from_secs(20), changed), "the brush changed");
    let now = Binding::of(session.shared.state.lock().editor.brush()).unwrap();
    assert!(plugins.engines.look_settled(&now));
    // kept beside the library, the brush's file naming it
    assert!(library.join("engine-data").join(&now.data).is_file());
    let bigger = draw_to(&session, 60.0, 181);
    let wider: Vec<usize> =
        [20_usize, 100, 180].iter().flat_map(|&c| c.saturating_sub(20)..(c + 20).min(200)).collect();
    assert_eq!(painted(Some(60), None, &bigger), wider, "squares 40 across, 80 apart");
    // off: as the app read it
    let host = plugins.host(KRITA).unwrap();
    assert_eq!(plugins.set_on(KRITA.into(), false), None);
    assert!(wait_for(Duration::from_secs(10), || host.has_ended()));
    assert_eq!(session.brush_studio_action(), None);
    let off = draw(&session, 60.0);
    assert!(off.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
    assert_ne!(off, bigger);
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- the universal brush engine plugin the app comes with: .brush and .brushset files

const BRUSH_ENGINE: &str = "io.github.artcraftandroid.brush-engine";

/// Three brush sets of our own (ProCraft's legacy brushes) to bring in through it.
const SETS: [(&str, &[u8]); 3] = [
    ("Abstract.brushset", include_bytes!("brushsets/Abstract.brushset")),
    ("Calligraphy.brushset", include_bytes!("brushsets/Calligraphy.brushset")),
    ("Pixel.brushset", include_bytes!("brushsets/Pixel.brushset")),
];

/// The diameters ProCraft's own test of the plugin hands it for the brushes of [`SETS`], in their
/// order (its brush model at the size slider's 0.45).
const PROCRAFT_DIAMETERS: [f32; 24] = [
    14.754749, 28.834597, 13.346765, 13.346765, 42.914444, 23.202656, 9.45792, 7.714825, 11.184027, 12.910132,
    6.005708, 16.362345, 6.462199, 16.362345, 11.184027, 9.45792, 4.998575, 5.180453, 28.834597, 17.57072, 28.834597,
    2.3644834, 6.350929, 1.2380954,
];

/// The SHA-256 of the dabs [`brush_engine_dabs`] answers: as ProCraft's side reaches it from the same
/// module and the same records (`scratchpad/tc4/be-golden`, against ProCraft's engine and the shared
/// host), on either engine.
const BRUSH_ENGINE_DABS: &str = "fee098d767bfc655d87e207172cc846a51be65535ad2c5a435fa1d24dc587068";

/// What the brush engine plugin answers for every brush of [`SETS`], called on a copy of its code as
/// the app calls it and handed what ProCraft's own test hands it (its wavy stroke, colours, seed and
/// diameters): the brushes' names in order, how many dabs, and the SHA-256 of their words.
fn brush_engine_dabs() -> (Vec<String>, usize, String) {
    // the app's picture decoder for the plugin's shapes and grains, as a list of plugins gives it
    crate::plugins::host::give_decoder();
    let bytes = crate::plugins::bundled::BUNDLED.iter().find(|(n, _)| *n == "brush-engine").unwrap().1;
    let package = super::super::package::read_package(bytes).unwrap();
    let code = &package.files.iter().find(|(p, _)| p == "plugin.wasm").unwrap().1;
    let limits = Limits { memory: 1 << 30, table: 10_000, start_fuel: 1_000_000_000, control_fuel: 100_000 };
    let mut copy = DoorCopy::start(code, Owner::new("brush-engine"), limits, &[]).unwrap();
    let calls = BrushCalls::of(&mut copy).unwrap();
    let (mut names, mut words) = (Vec::new(), Vec::new());
    let mut count = 0;
    for (name, file) in SETS {
        let made = door::read_made(
            &calls
                .import(&mut copy, 0, &door::file_record(name, file), (door::IMPORT_FUEL, door::MOST_IMPORT_TIME))
                .unwrap(),
        );
        for m in made {
            let id = ((names.len() + 1) as u64) << 8;
            let look = calls.load(&mut copy, 0, &door::load_record(id, &m.data, false)).unwrap().unwrap();
            assert!(door::read_look(&look).is_some(), "{name} {}: a look", m.name);
            let diameter = PROCRAFT_DIAMETERS.get(names.len()).copied().unwrap_or(20.0);
            names.push(m.name);
            let begin = door::Begin {
                brush: id,
                colour: [0.2, 0.4, 0.8],
                secondary: [0.9, 0.8, 0.1],
                diameter,
                start_diameter: diameter,
                opacity: 1.0,
                tool: 0,
                pointer: 1,
                seed: 0x1234_5679,
                turn: 0.0,
                canvas: [2048.0, 2048.0],
                under: None,
            };
            let stroke = calls.begin(&mut copy, &begin.record()).unwrap().unwrap();
            let n = 90;
            let samples: Vec<door::Sample> = (0..n)
                .map(|i| {
                    let t = i as f32 / (n - 1) as f32;
                    door::Sample {
                        x: 40.0 + 420.0 * t,
                        y: 200.0 + 60.0 * (t * 9.0).sin(),
                        pressure: 0.15 + 0.85 * (t * std::f32::consts::PI).sin(),
                        tilt: 0.3 + 0.5 * t,
                        azimuth: 1.0 + t,
                        roll: 0.0,
                        time_ms: 4.0 * f64::from(i),
                    }
                })
                .collect();
            let mut dabs = Vec::new();
            for batch in samples.chunks(door::SAMPLES_A_CALL) {
                dabs.extend(calls.add(&mut copy, stroke, &door::samples_record(batch)).unwrap());
            }
            dabs.extend(calls.end(&mut copy, stroke).unwrap());
            count += dabs.len();
            words.extend(dabs.iter().flat_map(|d| d.words));
        }
    }
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    (names, count, super::super::package::sha256(&bytes))
}

#[test]
fn brush_sets_come_in_through_the_brush_engine_plugin_and_draw_as_procraft_draws_them() {
    // the engine's dabs, as ProCraft's side has them, on either engine
    let (names, count, digest) = brush_engine_dabs();
    println!(
        "the brush engine laid {count} dabs for {} brushes on the {:?}: {digest}",
        names.len(),
        craft_plugin_host::runtime::preferred()
    );
    assert_eq!(names.len(), PROCRAFT_DIAMETERS.len(), "{names:?}");
    assert_eq!(count, 10_760, "the dabs ProCraft's side has");
    assert_eq!(digest, BRUSH_ENGINE_DABS, "the brush engine's dabs");
    // through the app: the plugin the app comes with, turned on
    let dir = store("brush-engine");
    let only: Vec<(&str, &[u8])> =
        crate::plugins::bundled::BUNDLED.iter().filter(|(n, _)| *n == "brush-engine").copied().collect();
    let plugins = Plugins::kept_in(Some(dir.clone()), &only);
    let session = Session::with_canvas(200, 120, 24);
    session.use_plugins(Arc::clone(&plugins));
    assert_eq!(plugins.set_on(BRUSH_ENGINE.into(), true), None);
    assert!(wait_for(Duration::from_secs(60), || !plugins.engines.engines().is_empty()), "its door opened");
    let card = plugins.plugins().into_iter().find(|p| p.id == BRUSH_ENGINE).unwrap();
    assert!(
        card.adds.iter().any(|a| a == "a brush engine for .brush, .brushset, .brushlibrary files"),
        "{:?}",
        card.adds
    );
    // the files it reads offered where brush files are picked
    for ending in ["brush", "brushset", "brushlibrary"] {
        assert!(plugins.brush_endings().iter().any(|e| e == ending), "{ending}: {:?}", plugins.brush_endings());
    }
    // each set: the app reads it too, the engine's brushes join its own by name
    for (name, file) in SETS {
        assert!(session.import_brushes(file.to_vec(), name.into()).is_ok(), "{name}");
    }
    let joined = {
        let st = session.shared.state.lock();
        let lib = st.editor.library();
        names
            .iter()
            .filter(|n| {
                lib.collections.iter().flat_map(|c| &c.brushes).any(|b| b.name == **n && Binding::of(b).is_some())
            })
            .count()
    };
    assert_eq!(joined, names.len(), "every brush the engine made is in the library, drawn by it");
    // a few of them drawn by the engine, as the app read them with it off
    let mut drawn = Vec::new();
    for name in ["Hearts", "Chisel Nib", "Pixel"] {
        let binding = pick_engine_brush(&session, name);
        assert!(wait_for(Duration::from_secs(20), || plugins.engines.look_settled(&binding)), "{name}'s look");
        session.shared.state.lock().editor.set_colour(Rgba::BLACK);
        let on = draw(&session, 60.0);
        assert!(on.as_chunks::<4>().0.iter().any(|p| p[3] > 0), "{name} drew");
        drawn.push((name, on));
    }
    let host = plugins.host(BRUSH_ENGINE).unwrap();
    assert_eq!(plugins.set_on(BRUSH_ENGINE.into(), false), None);
    assert!(wait_for(Duration::from_secs(10), || host.has_ended()));
    for (name, on) in drawn {
        pick_engine_brush(&session, name);
        let off = draw(&session, 60.0);
        assert_ne!(off, on, "{name}: drawn by the engine, not as the app read it");
    }
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

const IBIS: &str = "io.github.artcraftandroid.ibis-brushes";

/// The plugin for brushes shared as QR code pictures as the app comes with it, on, with a session
/// working with it that took in the brushes of the picture `png` (called `file`) into a library in
/// the store `name`.
fn ibis_on(name: &str, png: &[u8], file: &str) -> (Arc<Plugins>, Arc<Session>, std::path::PathBuf) {
    let dir = store(name);
    let ibis: Vec<(&str, &[u8])> =
        crate::plugins::bundled::BUNDLED.iter().filter(|(n, _)| *n == "ibis-brushes").copied().collect();
    let plugins = Plugins::kept_in(Some(dir.clone()), &ibis);
    let session = Session::with_canvas(200, 120, 24);
    session.use_plugins(Arc::clone(&plugins));
    assert_eq!(plugins.set_on(IBIS.into(), true), None);
    assert!(wait_for(Duration::from_secs(60), || !plugins.engines.engines().is_empty()), "its door opened");
    session.set_brush_folder(dir.join("library").to_string_lossy().into_owned());
    assert!(session.import_brushes(png.to_vec(), file.into()).is_ok());
    (plugins, session, dir)
}

/// A stroke of the brush picked, in black at 30 px, across the canvas at y 60 (from x 20 to 180, 2
/// ms a pixel, as a pen drawing at 500 pixels a second, pressed fully) on a new layer: its pixels
/// (premultiplied RGBA, 200 × 120).
fn ibis_stroke(session: &Session) -> Vec<u8> {
    let mut st = session.shared.state.lock();
    let e = &mut st.editor;
    e.set_colour(Rgba::BLACK);
    e.pick_tool(Tool::Brush);
    e.set_brush_strength(1.0);
    // the app reads no size of its own in the code, so the brush comes in at a new brush's (129 px,
    // wider than the canvas is tall, its body over every pixel down the middle): it draws at its
    // own 30 px
    e.set_brush_size_px(30.0);
    assert_eq!(e.brush_size_px(), 30.0);
    assert!(e.add_drawing_layer() || e.current_drawing().is_none());
    let to = e.view().to_screen();
    for (k, x) in (20..=180).enumerate() {
        e.set_pen_time(k as f64 * 0.002);
        let p = to.apply(Vec2::new(x as f32, 60.0));
        if k == 0 {
            assert!(e.stroke_begin(p, 1.0));
        } else {
            e.stroke_to(p, 1.0);
        }
    }
    e.stroke_end();
    let layer = e.current_drawing().and_then(|d| d.layers.get(e.selected_drawing_layer())).unwrap();
    layer.pixels.read_rect(layer.pixels.bounds())
}

/// The plugin for brushes shared as QR code pictures, as the app comes with it: a picture of a
/// Double brush's code (one of our own, `ibis-double.png`) comes in as a brush its engine draws,
/// its body in the brush's own colour (white) over an outline in the current one (black).
#[test]
fn a_qr_code_brush_comes_in_and_draws_through_the_bundled_plugin() {
    let (plugins, session, dir) = ibis_on("ibis", include_bytes!("ibis-double.png"), "double.png");
    // a picture with no code in it says so, not that it holds no brushes: in each kind of picture
    // the plugin reads codes in
    for (format, file) in [
        (image::ImageFormat::Png, "white.png"),
        (image::ImageFormat::Bmp, "white.bmp"),
        (image::ImageFormat::Gif, "white.gif"),
    ] {
        let mut white = Vec::new();
        image::RgbaImage::from_pixel(64, 64, image::Rgba([255, 255, 255, 255]))
            .write_to(&mut std::io::Cursor::new(&mut white), format)
            .unwrap();
        assert_eq!(session.import_brushes(white, file.into()), Err(crate::BrushImportError::NoCodes), "{file}");
    }
    let binding = pick_engine_brush(&session, "Untitled Brush");
    assert!(plugins.engines.look_settled(&binding));
    let pixels = ibis_stroke(&session);
    let px = |y: usize| &pixels[(y * 200 + 100) * 4..(y * 200 + 100) * 4 + 4];
    let inked: Vec<usize> = (0..120).filter(|&y| px(y)[3] > 200).collect();
    assert!(inked.len() > 4, "the stroke laid ink: {inked:?}");
    let column: Vec<&[u8]> = inked.iter().map(|&y| px(y)).collect();
    // its edges inside the canvas, where the outline shows
    assert!(inked[0] > 0 && inked[inked.len() - 1] < 119, "the stroke's edges: {inked:?}");
    assert!(px(inked[0])[0] < 60, "its edge the current colour: {column:?}");
    assert!(px(inked[inked.len() - 1])[0] < 60, "its other edge too: {column:?}");
    assert!(px(60)[0] > 200 && px(60)[3] > 200, "its body the brush's own white: {:?}", px(60));
    drop(plugins);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A QR code brush with anti-aliasing off (one of our own, `ibis-aliased.png`: the Double brush of
/// `ibis-double.png` with only that switch turned off) draws hard pixel edges through the bundled
/// plugin, as its engine marks each dab hard: every pixel the middle of its stroke lays is whole or
/// clear, where the brush with anti-aliasing on has a soft rim along both edges.
#[test]
fn a_qr_code_brush_without_anti_aliasing_draws_hard_pixel_edges() {
    let drawn = |name: &str, png: &[u8], file: &str| {
        let (plugins, session, dir) = ibis_on(name, png, file);
        let binding = pick_engine_brush(&session, "Untitled Brush");
        assert!(plugins.engines.look_settled(&binding));
        let pixels = ibis_stroke(&session);
        plugins.stop_all();
        drop(plugins);
        let _ = std::fs::remove_dir_all(&dir);
        // the stroke's middle, clear of its ends' ramps: x 60 to 140, every row
        let alphas: Vec<u8> = (0..120)
            .flat_map(|y| (60..=140).map(move |x| (x, y)))
            .map(|(x, y)| pixels[(y * 200 + x) * 4 + 3])
            .collect();
        let soft = alphas.iter().filter(|&&a| a != 0 && a != 255).count();
        let inked = alphas.iter().filter(|&&a| a != 0).count();
        let mut seen: Vec<u8> = alphas.iter().copied().filter(|&a| a != 0 && a != 255).collect();
        seen.sort_unstable();
        seen.dedup();
        (soft, inked, seen)
    };
    let (smooth_soft, smooth_inked, _) = drawn("ibis-smooth", include_bytes!("ibis-double.png"), "double.png");
    let (hard_soft, hard_inked, seen) = drawn("ibis-aliased", include_bytes!("ibis-aliased.png"), "aliased.png");
    println!(
        "x 60..140: {smooth_soft} soft of {smooth_inked} inked with anti-aliasing, {hard_soft} of {hard_inked} without (soft alphas {seen:?})"
    );
    assert!(smooth_soft >= 80, "anti-aliased: a soft rim along each edge: {smooth_soft}");
    assert!(hard_inked >= 81 * 20, "the stroke laid ink: {hard_inked}");
    assert_eq!(hard_soft, 0, "without anti-aliasing every pixel is whole or clear: {seen:?}");
}

/// Strokes of the brush picked, each through its points at full pressure, 8 ms apart, in black at
/// `size` px on a new layer: how opaque each pixel of the canvas (`w` × `h`) comes out.
fn ibis_strokes(session: &Session, size: f32, strokes: &[Vec<(f32, f32)>], w: usize, h: usize) -> Vec<u8> {
    let mut st = session.shared.state.lock();
    let e = &mut st.editor;
    e.set_colour(Rgba::BLACK);
    e.pick_tool(Tool::Brush);
    e.set_brush_strength(1.0);
    e.set_brush_size_px(size);
    assert_eq!(e.brush_size_px(), size);
    assert!(e.add_drawing_layer() || e.current_drawing().is_none());
    let to = e.view().to_screen();
    let mut time = 0.0;
    for points in strokes {
        for (k, &(x, y)) in points.iter().enumerate() {
            e.set_pen_time(time);
            time += 0.008;
            let p = to.apply(Vec2::new(x, y));
            if k == 0 {
                assert!(e.stroke_begin(p, 1.0));
            } else {
                e.stroke_to(p, 1.0);
            }
        }
        e.stroke_end();
        time += 1.0;
    }
    let layer = e.current_drawing().and_then(|d| d.layers.get(e.selected_drawing_layer())).unwrap();
    let pixels = layer.pixels.read_rect(layer.pixels.bounds());
    assert_eq!(pixels.len(), w * h * 4);
    pixels.as_chunks::<4>().0.iter().map(|p| p[3]).collect()
}

/// A QR code pen whose pattern is one white pixel (one of our own, `ibis-square.png`: no
/// anti-aliasing, its ends 40 % thick) draws with an upright square through the bundled plugin: a tap
/// is a whole square, inked to its corners; a line straight across is as thick as the tap is wide and
/// cut square at its end; a row of one on a 45 degree slant is about twice that. The app the brushes
/// come from draws such a pen so. (A hard dab here lays a pixel less each side than it is across, a
/// round one as a square: 21 px for this 23 px pen.)
#[test]
fn a_qr_code_pen_of_one_white_pixel_draws_with_an_upright_square() {
    let (plugins, session, dir) = ibis_on("ibis-square", include_bytes!("ibis-square.png"), "square.png");
    let binding = pick_engine_brush(&session, "Corners");
    assert!(plugins.engines.look_settled(&binding));
    let across: Vec<(f32, f32)> = (0..=50).map(|k| (20.0 + 2.0 * k as f32, 20.5)).collect();
    let slant: Vec<(f32, f32)> = (0..=30).map(|k| (30.0 + 2.0 * k as f32, 50.0 + 2.0 * k as f32)).collect();
    let alpha = ibis_strokes(&session, 23.0, &[across, slant, vec![(165.5, 80.5)]], 200, 120);
    let on = |x: usize, y: usize| alpha[y * 200 + x] > 127;
    // the tap, clear of both lines
    let tap: Vec<(usize, usize)> =
        (50..120).flat_map(|y| (140..200).map(move |x| (x, y))).filter(|&(x, y)| on(x, y)).collect();
    let ends = |of: fn(&(usize, usize)) -> usize| {
        (tap.iter().map(of).min().unwrap_or(0), tap.iter().map(of).max().unwrap_or(0))
    };
    let ((x0, x1), (y0, y1)) = (ends(|p| p.0), ends(|p| p.1));
    let line = (0..40).filter(|&y| on(70, y)).count();
    let row = (0..140).filter(|&x| on(x, 80)).count();
    let last = (0..140).rev().find(|&x| (0..40).any(|y| on(x, y))).unwrap_or(0);
    let end = (0..40).filter(|&y| on(last, y)).count();
    let soft = alpha.iter().filter(|&&a| a != 0 && a != 255).count();
    println!(
        "tap {} x {}, {} inked; across {line}, a row of the slant {row}, the end's last column {end}; {soft} soft",
        x1 + 1 - x0,
        y1 + 1 - y0,
        tap.len()
    );
    plugins.stop_all();
    drop(plugins);
    let _ = std::fs::remove_dir_all(&dir);
    let side = x1 + 1 - x0;
    assert!((21..=23).contains(&side), "about the pen's size: {side}");
    assert_eq!((y1 + 1 - y0, tap.len()), (side, side * side), "the tap a whole square");
    assert_eq!(line, side, "as thick as the tap straight across");
    assert!((2 * side - 1..=2 * side + 1).contains(&row), "twice the tap along a row of the slant: {row}");
    assert!(end >= 9, "its end cut square: {end}");
    assert_eq!(soft, 0, "without anti-aliasing every pixel whole or clear");
}

/// A brush whose code an app version before 14.1 wrote (one of our own, `ibis-older.png`: a fresh
/// pen's code as 13.1 writes it, with no place for its ends' durations), in the plugin's own studio:
/// its End duration dragged to 1.43 changes the brush and stays 1.43, there again when the studio
/// opens again, not back at 1.00.
#[test]
fn an_older_qr_code_brush_keeps_the_end_duration_its_studio_slider_is_dragged_to() {
    let (plugins, session, dir) = ibis_on("ibis-older", include_bytes!("ibis-older.png"), "older.png");
    let binding = pick_engine_brush(&session, "Older pen");
    let end_duration = || {
        plugins.panel().and_then(|p| {
            p.rows().iter().enumerate().find_map(|(i, r)| match r {
                crate::plugins::PanelRow::Slider { label, value, .. } if label == "End duration" => Some((i, *value)),
                _ => None,
            })
        })
    };
    // its studio opened on its first page, then its Ends page chosen
    let ends = || {
        let studio = session.brush_studio_action().expect("its plugin's studio");
        assert!(plugins.run_action(studio));
        assert!(wait_for(Duration::from_secs(20), || plugins.panel().is_some()), "the studio's panel");
        assert!(plugins.panel_touched(0, 1.0), "its page chosen");
        assert!(wait_for(Duration::from_secs(20), || end_duration().is_some()), "its Ends page");
        end_duration().unwrap()
    };
    let (row, was) = ends();
    assert_eq!(was, 1.0);
    // the slider let go of at 1.43: the plugin keeps it in the brush and shows its page again
    assert!(plugins.panel_touched(row as u32, 1.43));
    let changed = || Binding::of(session.shared.state.lock().editor.brush()).is_some_and(|b| b.data != binding.data);
    assert!(wait_for(Duration::from_secs(20), changed), "the brush changed");
    plugins.close_panel();
    let (_, now) = ends();
    assert!((now - 1.43).abs() < 1e-3, "End duration {now} when the studio opened again");
    plugins.close_panel();
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A stroke's start tells its engine how many of the screen's points a pixel of the layer spans, so
/// one whose strokes go by speed counts the hand's, whatever the zoom.
#[test]
fn a_strokes_start_tells_its_engine_how_large_the_canvas_shows() {
    // dabs as many pixels across as twenty times what it was told
    let add = DABS.replace("(f32.const 8)", "(f32.mul (global.get $seen) (f32.const 20))");
    assert_ne!(add, DABS);
    let (plugins, session, dir) = pens_on("seen-at", &add);
    assert!(session.import_brushes(b"any pens".to_vec(), "my.pens".into()).is_ok());
    let binding = pick_engine_brush(&session, "Pen");
    assert!(plugins.engines.look_settled(&binding));
    let thick = |zoom: f32, density: f32| {
        {
            let mut st = session.shared.state.lock();
            let e = &mut st.editor;
            let (width, height) = (200.0 * zoom, 120.0 * zoom);
            e.set_viewport(crate::editor::Viewport { width, height, density, insets: [0.0; 4] });
            e.fit();
        }
        let expected = session.shared.state.lock().editor.view().zoom() / density * 20.0;
        let pixels = draw(&session, 60.0);
        ((0..120).filter(|&y| alpha(&pixels, 100, y) > 127).count() as f32, expected)
    };
    for (zoom, density) in [(1.0, 1.0), (4.0, 2.0), (3.0, 1.0)] {
        let (across, expected) = thick(zoom, density);
        println!("{across} px across, {expected} told");
        assert!((across - expected).abs() <= 1.5, "{across} for {expected} at {zoom} times, density {density}");
    }
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The ink of a tap of the brush picked, 40 px across in the middle of the canvas: how many pixels it
/// covers, and its width and height.
fn tap_of(session: &Session) -> (usize, usize, usize) {
    let on = ibis_strokes(session, 40.0, &[vec![(100.5, 60.5)]], 200, 120);
    let inked: Vec<(usize, usize)> =
        (0..120).flat_map(|y| (0..200).map(move |x| (x, y))).filter(|&(x, y)| on[y * 200 + x] > 127).collect();
    let span = |of: fn(&(usize, usize)) -> usize| {
        inked.iter().map(of).max().map_or(0, |most| most + 1 - inked.iter().map(of).min().unwrap_or(0))
    };
    (inked.len(), span(|p| p.0), span(|p| p.1))
}

const MISSING: &[u8] = include_bytes!("ibis-missing.png");
const CARRIED: &[u8] = include_bytes!("ibis-carried.png");

/// A QR code brush whose tip is one of the pictures its plugin comes with draws with that picture (a
/// lying bar), not a round tip: the plugin's copies behind its doors read their package's assets. One
/// whose tip is a picture its maker drew, which its code only names, draws a round tip.
#[test]
fn a_qr_code_brush_draws_with_the_picture_its_plugin_carries() {
    let drawn = |store: &str, png: &[u8], name: &str| {
        let (plugins, session, dir) = ibis_on(store, png, "brush.png");
        let binding = pick_engine_brush(&session, name);
        assert!(plugins.engines.look_settled(&binding));
        let tap = tap_of(&session);
        plugins.stop_all();
        let _ = std::fs::remove_dir_all(&dir);
        println!("{name}: a tap of {tap:?}");
        tap
    };
    let (round, w, h) = drawn("ibis-missing", MISSING, "XD Line");
    // (a disc fills 79 % of the square round it)
    let fills = round as f32 / (w * h).max(1) as f32;
    assert!(w.abs_diff(h) <= 1 && (0.7..0.88).contains(&fills), "a round tip stands in: {w} x {h}, {fills}");
    let (bar, w, h) = drawn("ibis-carried", CARRIED, "XD Rect");
    assert!(bar > 0 && w >= 2 * h, "the picture's lying bar, not a round tip: {w} x {h}");
}

/// A QR code pen draws a line as thick as it is asked to be, from a thin one up. (The plugin's 1.0.15
/// makes each dab 1.4 px less wide for an app that lays a dab's tip 0.7 px past it each way; stamps
/// here end where the dab does, so its lines came out about 1.5 px too thin: a 6 px one 4.3.)
#[test]
fn a_qr_code_pen_draws_a_line_as_thick_as_asked() {
    let (plugins, session, dir) = ibis_on("ibis-thick", include_bytes!("ibis-older.png"), "older.png");
    let binding = pick_engine_brush(&session, "Older pen");
    assert!(plugins.engines.look_settled(&binding));
    let mut wrong = Vec::new();
    for asked in [3.0_f32, 6.0, 12.0, 23.0, 40.0] {
        let line: Vec<(f32, f32)> = (0..=80).map(|k| (20.0 + 2.0 * k as f32, 60.5)).collect();
        let alpha = ibis_strokes(&session, asked, &[line], 200, 120);
        // the ink across it, of its middle 40 columns
        let ink: f32 = (0..120).flat_map(|y| (80..120).map(move |x| y * 200 + x)).map(|i| f32::from(alpha[i])).sum();
        let thick = ink / 255.0 / 40.0;
        println!("asked {asked} px: {thick:.2} px of ink across");
        if (thick - asked).abs() > 0.7 {
            wrong.push(format!("{thick:.2} px for {asked}"));
        }
    }
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// The import of a QR code brush whose tip its plugin hasn't the picture of says so, where to attach
/// the picture and how to come to the studio, in plain words; of one it has, nothing.
#[test]
fn a_qr_code_brushs_import_says_which_picture_it_lacks() {
    let (plugins, session, dir) = ibis_on("ibis-says", MISSING, "brush.png");
    let said = session.import_brushes(MISSING.to_vec(), "brush.png".into()).unwrap().expect("what it says");
    println!("{said}");
    assert!(said.starts_with("XD Line: the tip's picture isn't in the QR code"), "{said}");
    assert!(said.contains("Pictures and sharing") && said.contains("Edit Brush"), "{said}");
    assert!(!said.contains('@') && !said.contains('{'), "in plain words: {said}");
    assert_eq!(session.import_brushes(CARRIED.to_vec(), "brush.png".into()), Ok(None));
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

/// What an import says of a brush is told on the projects screen too, as its note.
#[test]
fn what_a_brush_lacks_is_told_by_the_projects_screens_import_too() {
    let (plugins, session, dir) = ibis_on("ibis-told", MISSING, "brush.png");
    let library = crate::ProjectLibrary::new(dir.join("projects").to_string_lossy().into_owned());
    match library.import_told(&session, "brush.png", MISSING.to_vec(), 1, None) {
        Ok(crate::library::ProjectImport::Brushes { note: Some(note) }) => {
            assert!(note.starts_with("XD Line: "), "{note}");
        }
        other => panic!("{other:?}"),
    }
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A platform whose file picker shows (each ask kept, with the types it takes).
#[derive(Default)]
struct Picks(std::sync::Mutex<Vec<(String, u64, Vec<String>)>>);

impl crate::plugins::PluginPlatform for Picks {
    fn wake(&self) {}

    fn fetch(&self, _: crate::plugins::PluginRequest) -> crate::plugins::PluginResponse {
        crate::plugins::PluginResponse { status: 0, headers: Vec::new(), body: Vec::new(), error: None }
    }

    fn pick_file(&self, plugin: String, request: u64, accept: Vec<String>) -> bool {
        self.0.lock().unwrap().push((plugin, request, accept));
        true
    }

    fn pick_folder(&self, _: String) -> bool {
        false
    }

    fn pick_plugin_folder(&self, _: String, _: u64) -> bool {
        false
    }
}

/// The rows of the plugin panel showing: each one's label or words (none showing: empty).
fn panel_words(plugins: &Plugins) -> Vec<String> {
    use crate::plugins::PanelRow;
    plugins.panel().map_or_else(Vec::new, |p| {
        p.rows()
            .iter()
            .map(|r| match r {
                PanelRow::Text { text } => text.clone(),
                PanelRow::Slider { label, .. }
                | PanelRow::Switch { label, .. }
                | PanelRow::Choice { label, .. }
                | PanelRow::Button { label }
                | PanelRow::Colours { label, .. } => label.clone(),
            })
            .collect()
    })
}

/// Waits for a row of the panel whose words `is` takes: its place.
fn panel_row(plugins: &Plugins, what: &str, is: impl Fn(&str) -> bool) -> usize {
    let row = || panel_words(plugins).iter().position(|w| is(w));
    assert!(wait_for(Duration::from_secs(20), || row().is_some()), "{what}: {:?}", panel_words(plugins));
    row().unwrap()
}

/// Brush `name` picked as the interface picks it: its collection shown, then a tap on it.
fn tap_brush(session: &Session, name: &str) {
    let of = |v: &crate::brush_api::BrushLibraryView| v.brushes.iter().position(|b| b.name == name);
    let n = session.brush_library().collections.len() as u32;
    let at = (0..n)
        .find_map(|c| {
            session.show_brush_collection(c);
            of(&session.brush_library())
        })
        .unwrap_or_else(|| panic!("{name} in the library"));
    session.pick_brush(at as u32);
}

/// The way to the picture a QR code brush lacks: Edit Brush opens its plugin's studio, whose Pictures
/// and sharing page asks for a picture through the app's file picker; the brush then draws with the
/// one picked, and still does once the app is started again. A picker closed with nothing picked
/// leaves the brush as it was.
#[test]
fn a_picture_attached_to_a_qr_code_brush_in_its_studio_is_drawn_with_and_kept() {
    let (plugins, session, dir) = ibis_on("ibis-attach", MISSING, "brush.png");
    let picks = Arc::new(Picks::default());
    plugins.use_platform(Arc::clone(&picks) as Arc<dyn crate::plugins::PluginPlatform>);
    tap_brush(&session, "XD Line");
    let binding = || Binding::of(session.shared.state.lock().editor.brush()).expect("the plugin's brush");
    let first = binding();
    assert!(plugins.engines.look_settled(&first));
    let round = tap_of(&session);
    assert!(session.open_brush_editor(), "Edit Brush");
    assert!(session.brush_editor().is_none(), "the studio, not the app's own editor");
    let page = panel_row(&plugins, "its Page row", |w| w == "Page");
    let pages = match &plugins.panel().unwrap().rows()[page] {
        crate::plugins::PanelRow::Choice { options, .. } => options.clone(),
        other => panic!("{other:?}"),
    };
    let pictures = pages.iter().position(|p| p == "Pictures and sharing").expect("the page the import names");
    assert!(plugins.panel_touched(page as u32, pictures as f32));
    let asked = |times: usize| {
        let attach = panel_row(&plugins, "its Pattern row", |w| w.starts_with("Pattern: attach"));
        assert!(plugins.panel_touched(attach as u32, 1.0));
        assert!(wait_for(Duration::from_secs(20), || picks.0.lock().unwrap().len() == times), "the picker shows");
        picks.0.lock().unwrap()[times - 1].clone()
    };
    // closed with nothing picked
    let (plugin, request, accept) = asked(1);
    println!("asked for {accept:?}");
    plugins.file_picked(plugin, request, String::new(), None);
    // a picture of an upright bar, 8 wide of 32
    let (plugin, request, _) = asked(2);
    assert_eq!(binding().data, first.data, "nothing picked changes nothing");
    let bar: Vec<u8> =
        (0..32 * 32).flat_map(|i| [0, 0, 0, if (12..20).contains(&(i % 32)) { 255 } else { 0 }]).collect();
    let png = tooncraft_engine::projfile::png::encode(32, 32, &bar).unwrap();
    plugins.file_picked(plugin, request, "bar.png".into(), Some(png));
    assert!(wait_for(Duration::from_secs(20), || binding().data != first.data), "the brush changed");
    let second = binding();
    assert!(plugins.engines.look_settled(&second));
    // the studio says so, and shows the picture in blocks, a few lines of them
    panel_row(&plugins, "the picture attached", |w| w == "Pattern: not the code's picture");
    panel_row(&plugins, "the picture shown", |w| w.contains('\u{2588}') && w.lines().count() > 3);
    let (inked, w, h) = tap_of(&session);
    println!("a tap: {round:?} before, {:?} with the picture", (inked, w, h));
    assert!(round.1.abs_diff(round.2) <= 1, "round before: {round:?}");
    assert!(h >= 3 * w && w >= 4, "an upright bar: {w} x {h}");
    plugins.stop_all();
    drop((plugins, session));

    // the app started again
    let ibis: Vec<(&str, &[u8])> =
        crate::plugins::bundled::BUNDLED.iter().filter(|(n, _)| *n == "ibis-brushes").copied().collect();
    let plugins = Plugins::kept_in(Some(dir.clone()), &ibis);
    let session = Session::with_canvas(200, 120, 24);
    session.use_plugins(Arc::clone(&plugins));
    session.set_brush_folder(dir.join("library").to_string_lossy().into_owned());
    plugins.set_on(IBIS.into(), true);
    assert!(wait_for(Duration::from_secs(60), || !plugins.engines.engines().is_empty()), "its door opened");
    tap_brush(&session, "XD Line");
    let kept = Binding::of(session.shared.state.lock().editor.brush()).expect("the plugin's brush still");
    assert_eq!(kept.data, second.data);
    // (read back as the brush is first drawn with)
    assert!(wait_for(Duration::from_secs(20), || plugins.engines.look(&kept).is_some()), "its look");
    assert_eq!(tap_of(&session), (inked, w, h), "the same bar");
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The studio goes with the brush in hand: opened from the plugin's card with a brush that isn't its
/// own it says to pick one; one picked, it shows that brush's settings, then the next one's; a tool
/// taken up for a moment leaves it; a brush of the app's own picked closes it.
#[test]
fn an_engines_studio_follows_the_brush_in_hand_and_closes_with_a_brush_not_its_own() {
    let (plugins, session, dir) = ibis_on("ibis-follow", MISSING, "brush.png");
    assert!(session.import_brushes(include_bytes!("ibis-older.png").to_vec(), "older.png".into()).is_ok());
    session.tap_tool(Tool::Brush);
    assert!(session.brush_studio_action().is_none(), "a brush of the app's own in hand");
    let own = session.shared.state.lock().editor.brush().name.clone();
    let studio = plugins.engines.engines().iter().flat_map(|(_, e)| e.clone()).find_map(|e| e.studio);
    assert!(plugins.run_action(studio.expect("its engine's studio")));
    panel_row(&plugins, "it says to pick a brush", |w| w.starts_with("Pick a brush"));
    let shown = |name: &str| {
        panel_row(&plugins, name, |w| w == "Page");
    };
    tap_brush(&session, "XD Line");
    shown("the brush picked");
    // the next of its own: the panel shows again, of that one
    let ends = |session: &Session| Binding::of(session.shared.state.lock().editor.brush()).unwrap().data;
    let was = ends(&session);
    let panel = plugins.panel();
    tap_brush(&session, "Older pen");
    assert_ne!(ends(&session), was);
    assert!(wait_for(Duration::from_secs(20), || plugins.panel() != panel), "the other brush's settings");
    shown("the next brush");
    session.tap_tool(Tool::Eraser);
    std::thread::sleep(Duration::from_millis(100));
    assert!(plugins.panel().is_some(), "an eraser taken up leaves it");
    session.tap_tool(Tool::Brush);
    tap_brush(&session, &own);
    assert!(wait_for(Duration::from_secs(5), || plugins.panel().is_none()), "closed: {:?}", panel_words(&plugins));
    // and once closed it stays so
    tap_brush(&session, "XD Line");
    std::thread::sleep(Duration::from_millis(300));
    assert!(plugins.panel().is_none(), "it doesn't open by itself");
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}
