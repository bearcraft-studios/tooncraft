//! The project file read and written: round trips, the older JSON form, the layout written, and
//! damaged input refused without a panic.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

use serde_json::{Value, json};

use super::sqlite::{self, Value as Cell};
use super::zip::{ZipReader, ZipWriter};
use super::*;
use crate::blending::Blend;
use crate::colour::Rgba;
use crate::groups::Nested;
use crate::onion::{OnionMode, OnionOrder};
use crate::playback::{Loop, LoopMode};
use crate::project::{Clip, Project};
use crate::raster::Raster;
use crate::texture;

/// Gives `read` the file `good` cut short at many lengths and with bytes changed at many places;
/// fails, naming the cases, if any of them panicked.
pub(crate) fn survives(name: &str, good: &[u8], read: impl Fn(&[u8])) {
    let n = good.len();
    assert!(n > 0, "{name}: no sample");
    let mut cases: Vec<(String, Vec<u8>)> = Vec::new();
    // cut short: every length near the start and the end, and others spread between
    let mut lengths: Vec<usize> =
        (0..n.min(64)).chain(n.saturating_sub(64)..n).chain((0..256).map(|i| i * n / 256)).collect();
    lengths.sort_unstable();
    lengths.dedup();
    for len in lengths {
        cases.push((format!("cut to {len} bytes"), good[..len].to_vec()));
    }
    // a byte changed: each of the first ones (headers), then places spread over the file
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for i in 0..384usize {
        let at = if i < 64 { i % n } else { (next() % n as u64) as usize };
        let mut bad = good.to_vec();
        bad[at] ^= match i % 4 {
            0 => 0xFF,
            1 => 0x80,
            2 => 0x01,
            _ => (next() as u8) | 1,
        };
        cases.push((format!("byte {at} changed"), bad));
    }
    // several at once
    for i in 0..48 {
        let mut bad = good.to_vec();
        for _ in 0..8 {
            let at = (next() % n as u64) as usize;
            bad[at] = next() as u8;
        }
        cases.push((format!("eight bytes changed ({i})"), bad));
    }
    let failed: Vec<&str> = cases
        .iter()
        .filter(|(_, bad)| catch_unwind(AssertUnwindSafe(|| read(bad))).is_err())
        .map(|c| c.0.as_str())
        .collect();
    assert!(failed.is_empty(), "{name}: panicked when {}", failed.join("; "));
}

/// Files by their path in the project folder.
struct MapSource(HashMap<String, Vec<u8>>);

impl Source for MapSource {
    fn file(&self, path: &str) -> Option<Vec<u8>> {
        self.0.get(path).cloned()
    }

    fn list(&self) -> Vec<String> {
        let mut names: Vec<String> = self.0.keys().cloned().collect();
        names.sort();
        names
    }
}

/// A project file's files by their path in its folder, and the folder's name.
pub(super) fn unpack(bytes: &[u8]) -> (String, HashMap<String, Vec<u8>>) {
    let zip = ZipReader::new(bytes).unwrap();
    let names: Vec<String> = zip.names().map(str::to_owned).collect();
    let folder = names[0].trim_end_matches('/').to_owned();
    let files = names
        .iter()
        .filter(|n| !n.ends_with('/'))
        .map(|n| (n[folder.len() + 1..].to_owned(), zip.read(n).unwrap()))
        .collect();
    (folder, files)
}

/// Premultiplied RGBA: a soft disc of `rgb` centred in `w` × `h`.
fn disc(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let (cx, cy, r) = (w as f32 / 2.0, h as f32 / 2.0, w.min(h) as f32 / 2.0);
    (0..h)
        .flat_map(|y| {
            (0..w).flat_map(move |x| {
                let d = ((x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy) / r).min(1.0);
                let a = ((1.0 - d) * 255.0).round() as u8;
                let m = |c: u8| (u16::from(c) * u16::from(a) / 255) as u8;
                [m(rgb[0]), m(rgb[1]), m(rgb[2]), a]
            })
        })
        .collect()
}

/// A small project with two scenes, rows that are hidden, locked and faint, drawings over several
/// frames, layers of their own, and pictures with soft edges.
pub(crate) fn sample() -> (Project, EditState) {
    let mut p = Project::new("Walk Cycle", 160, 90, 12);
    {
        let scene = &mut p.scenes[0];
        scene.background = Rgba::new(0.2, 0.4, 0.6, 1.0);
    }
    // the first row: two drawings, the first with two layers
    let mut d1 = p.new_drawing(1, 3);
    d1.layers[0].pixels.paste(10, 20, 30, 24, &disc(30, 24, [250, 20, 10]));
    let mut top = p.new_drawing_layer("Ink");
    top.pixels.paste(100, 50, 40, 40, &disc(40, 40, [5, 6, 200]));
    top.opacity = 0.5;
    top.locked = true;
    d1.layers.insert(0, top);
    let mut d2 = p.new_drawing(5, 2);
    d2.layers[0].pixels.paste(150, 80, 20, 20, &disc(20, 20, [0, 200, 0]));
    d2.layers[0].visible = false;
    let row = &mut p.scenes[0].layers[0];
    row.name = "Body".into();
    row.drawings = vec![d1, d2];
    row.onion_skin = true;
    // a second row above it, hidden, locked and faint, with an empty drawing
    let mut upper = p.new_animation_layer("Shadow");
    upper.visible = false;
    upper.locked = true;
    upper.opacity = 0.25;
    p.scenes[0].layers.insert(0, upper);
    // a second scene with its paper hidden
    let mut s2 = p.new_scene("Close-up", 30);
    s2.background_visible = false;
    s2.layers[0].drawings[0].layers[0].pixels.paste(0, 0, 160, 90, &disc(160, 90, [90, 80, 70]));
    p.scenes.push(s2);
    let mut state = EditState { scene: 0, frame: 2, layer: 1, drawing_layer: 1, ..EditState::default() };
    state.onion.before = 3;
    state.onion.after = 2;
    state.onion.mode = OnionMode::Frames;
    state.onion.order = OnionOrder::InFront;
    state.onion.tinted = false;
    state.onion.looped = true;
    state.onion.before_opacity = [0.9, 0.7, 0.5, 0.3, 0.1];
    state.onion.before_colour = Rgba::new(0.5, 0.25, 1.0, 1.0);
    state.onion_enabled = true;
    state.looping = Loop { enabled: true, start: Some(2), end: Some(6), mode: LoopMode::Boomerang };
    state.magnetic = false;
    state.keyframe_mode = true;
    state.effects_enabled = false;
    // each scene's own: the open one's as above, the second scene's its own
    let open = SceneView {
        onion_enabled: true,
        looping: state.looping,
        keyframe_mode: true,
        frame_width: 80.0,
        timeline_height: None,
        ..SceneView::default()
    };
    // the second's timeline dragged to 320 high
    let second = SceneView {
        onion_enabled: false,
        looping: Loop { enabled: true, start: Some(3), end: None, mode: LoopMode::Normal },
        keyframe_mode: false,
        frame_width: 42.5,
        timeline_height: Some(320.0),
        ..SceneView::default()
    };
    state.scene_views = vec![open, second];
    (p, state)
}

/// What a project holds, without its ids: to compare a project with itself read back.
fn shape(p: &Project) -> Value {
    let scene = |c: &Clip| {
        json!({
            "name": c.name, "fps": c.fps,
            "paper": [c.background.r, c.background.g, c.background.b], "paper shows": c.background_visible,
            "rows": c.layers.iter().map(|r| json!({
                "name": r.name, "visible": r.visible, "locked": r.locked, "onion": r.onion_skin,
                "opacity": r.opacity,
                "drawings": r.drawings.iter().map(|d| json!({
                    "start": d.start, "length": d.length,
                    "layers": d.layers.iter().map(|l| json!({
                        "name": l.name, "visible": l.visible, "locked": l.locked, "opacity": l.opacity,
                        "painted": l.pixels.painted_bounds().width() > 0,
                    })).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        })
    };
    json!({"name": p.name, "size": [p.width, p.height], "scenes": p.scenes.iter().map(scene).collect::<Vec<_>>()})
}

/// Every picture of a project, in order.
fn pictures(p: &Project) -> Vec<&Raster> {
    p.scenes
        .iter()
        .flat_map(|c| &c.layers)
        .flat_map(|r| &r.drawings)
        .flat_map(|d| &d.layers)
        .map(|l| &l.pixels)
        .collect()
}

/// The UUIDs of every object of a project, in order.
fn uuids(p: &Project) -> Vec<String> {
    let f = &p.file;
    let mut out = vec![f.project.clone()];
    for c in &p.scenes {
        out.push(f.uuid(Kind::Object, c.id));
        out.push(f.uuid(Kind::Background, c.id));
        for r in &c.layers {
            out.push(f.uuid(Kind::Object, r.id));
            for d in &r.drawings {
                out.push(f.uuid(Kind::Object, d.id));
                for l in &d.layers {
                    out.push(f.uuid(Kind::Object, l.id));
                    if !l.pixels.is_clear() {
                        out.push(f.uuid(Kind::Texture, l.id));
                    }
                }
            }
        }
    }
    out
}

pub(super) const NOW: i64 = 1_763_028_000;

/// A scene database's records: the clip's, each layer's (kind and JSON) and each drawing's, by
/// UUID (rows that aren't JSON left out).
pub(super) struct SceneRecords {
    pub(super) clip: Value,
    pub(super) layers: HashMap<String, (i64, Value)>,
    pub(super) drawings: HashMap<String, Value>,
}

pub(super) fn records(bytes: &[u8]) -> SceneRecords {
    let db = sqlite::open(bytes).unwrap();
    let json = |c: &Cell| serde_json::from_slice::<Value>(c.as_bytes()?).ok();
    let clip = db.table("animationClip").unwrap().rows.iter().find_map(|r| json(&r[1])).unwrap();
    let layers = db
        .table("layers")
        .unwrap()
        .rows
        .iter()
        .filter_map(|r| Some((r[0].as_text()?.to_owned(), (r[1].as_int()?, json(&r[2])?))))
        .collect();
    let drawings = db
        .table("drawings")
        .unwrap()
        .rows
        .iter()
        .filter_map(|r| Some((r[0].as_text()?.to_owned(), json(&r[1])?)))
        .collect();
    SceneRecords { clip, layers, drawings }
}

/// Every table of a database, by name.
pub(super) fn tables(bytes: &[u8]) -> HashMap<String, Vec<Vec<Cell>>> {
    let db = sqlite::open(bytes).unwrap();
    db.tables().into_iter().map(|(name, _)| (name.clone(), db.table(&name).unwrap().rows)).collect()
}

/// The JSON of the project database's `meta_d` row `key`.
pub(super) fn meta(db: &HashMap<String, Vec<Vec<Cell>>>, key: &str) -> Value {
    let row = db["meta_d"].iter().find(|r| r[0] == Cell::Text(key.into())).unwrap_or_else(|| panic!("no {key}"));
    serde_json::from_slice(row[1].as_bytes().unwrap()).unwrap()
}

#[test]
fn a_project_round_trips_with_its_pictures_and_editor_state() {
    let (p, state) = sample();
    let bytes = write(&p, &state, NOW).unwrap();
    let back = read(&bytes).unwrap();
    assert_eq!(shape(&back.project), shape(&p));
    assert_eq!(pictures(&back.project), pictures(&p));
    // the export's size read as going with the open scene (the clip a new file names)
    let read_as = |p: &Project| EditState {
        export: super::ProjectExport { clip: Some(p.scenes[0].id), ..state.export },
        ..state.clone()
    };
    assert_eq!(back.state, read_as(&back.project));
    assert!(back.skipped.is_empty(), "{:?}", back.skipped);
    // and once more, from what was read
    let again = read(&write(&back.project, &back.state, NOW + 60).unwrap()).unwrap();
    assert_eq!(shape(&again.project), shape(&p));
    assert_eq!(pictures(&again.project), pictures(&p));
    assert_eq!(again.state, read_as(&again.project));
}

#[test]
fn a_clips_rate_that_isnt_whole_is_kept_and_written_back() {
    // a scene at a video's 29.97 (as the file's Float gives it): counted in frames of 30, its time
    // at 29.97, written back as it came; once set to a whole rate, that is written
    let (mut p, state) = sample();
    let fr = f64::from(30_000.0f32 / 1001.0);
    p.scenes[0].fps = 30;
    p.scenes[0].exact_fps = crate::project::exact_rate(fr);
    let bytes = write(&p, &state, NOW).unwrap();
    let clip_fr = |bytes: &[u8], scene: &str| -> Value {
        let (_, files) = unpack(bytes);
        let anim = sqlite::open(&files[&format!("Animations/{scene}.tsanim")]).unwrap();
        let row = anim.table("animationClip").unwrap();
        let clip: Value = serde_json::from_slice(row.rows[0][1].as_bytes().unwrap()).unwrap();
        clip["fr"].clone()
    };
    let scene = p.file.uuid(Kind::Object, p.scenes[0].id);
    assert_eq!(clip_fr(&bytes, &scene), json!(fr));
    let back = read(&bytes).unwrap();
    let c = &back.project.scenes[0];
    assert_eq!((c.fps, c.exact_fps, c.rate()), (30, Some(fr), fr));
    // the other scene, whole, stays whole
    assert_eq!((back.project.scenes[1].exact_fps, back.project.scenes[1].rate()), (None, 30.0));
    // read and written again it keeps the same
    let again = write(&back.project, &back.state, NOW + 60).unwrap();
    assert_eq!(clip_fr(&again, &scene), json!(fr));
    // a whole rate set over it: that is written
    let mut whole = back.project.clone();
    whole.scenes[0].fps = 24;
    whole.scenes[0].exact_fps = None;
    let bytes = write(&whole, &back.state, NOW + 120).unwrap();
    assert_eq!(clip_fr(&bytes, &scene), json!(24));
    assert_eq!(read(&bytes).unwrap().project.scenes[0].rate(), 24.0);
    // rates that are whole, out of range or not numbers aren't kept
    for fr in [24.0, 24.000_01, 0.5, 61.5, f64::NAN] {
        assert_eq!(crate::project::exact_rate(fr), None, "{fr}");
    }
}

#[test]
fn a_layer_of_no_kind_is_a_placeholder_in_the_file_until_something_is_put_on_it() {
    // + › Layer's layer: written as kind 7 with the base layer's fields, read back of no kind; once
    // painted, a pixel layer (kind 0) with its picture
    let (mut p, state) = sample();
    let mut blank = p.new_untyped_layer("Layer");
    blank.opacity = 0.5;
    let id = blank.id;
    p.scenes[0].layers[0].drawings[0].layers.insert(0, blank);
    let bytes = write(&p, &state, NOW).unwrap();
    let scene = p.file.uuid(Kind::Object, p.scenes[0].id);
    let kind_of = |bytes: &[u8], layer: &str| -> (i64, Value) {
        let (_, files) = unpack(bytes);
        records(&files[&format!("Animations/{scene}.tsanim")]).layers[layer].clone()
    };
    let uuid = p.file.uuid(Kind::Object, id);
    let (kind, json) = kind_of(&bytes, &uuid);
    assert_eq!(kind, 7);
    assert_eq!((json["Na"].as_str(), json["op"].as_f64()), (Some("Layer"), Some(0.5)));
    let back = read(&bytes).unwrap();
    assert!(back.skipped.is_empty(), "{:?}", back.skipped);
    let l = &back.project.scenes[0].layers[0].drawings[0].layers[0];
    assert!(l.is_untyped() && l.is_pixel(), "{l:?}");
    assert_eq!((l.name.as_str(), l.opacity), ("Layer", 0.5));
    // written again untouched: still a placeholder
    let again = write(&back.project, &back.state, NOW + 60).unwrap();
    let uuid = back.project.file.uuid(Kind::Object, l.id);
    assert_eq!(kind_of(&again, &uuid).0, 7);
    // painted: a pixel layer, its picture kept
    let mut painted = back.project.clone();
    let l = &mut painted.scenes[0].layers[0].drawings[0].layers[0];
    l.pixels.paste(10, 10, 4, 4, &disc(4, 4, [200, 30, 30]));
    assert!(!l.is_untyped());
    let bytes = write(&painted, &back.state, NOW + 120).unwrap();
    assert_eq!(kind_of(&bytes, &uuid).0, 0);
    let read_back = read(&bytes).unwrap();
    let l = &read_back.project.scenes[0].layers[0].drawings[0].layers[0];
    assert!(!l.is_untyped() && !l.pixels.is_clear());
}

#[test]
fn a_new_file_gives_the_timeline_the_apps_frame_width() {
    // the app's new projects keep a frame width of 80 (each scene's `pCS` `sFW`); it takes our
    // edit state's `sFW` for every scene, so 30 showed our projects' frames narrow there
    let (p, mut state) = sample();
    state.scene_views.clear();
    let es = meta(&tables(&unpack(&write(&p, &state, NOW).unwrap()).1["data"]), "eS");
    assert_eq!((&es["pCS"][1]["sFW"], &es["pCS"][3]["sFW"]), (&json!(80), &json!(80)));
}

#[test]
fn the_onion_skins_out_of_peg_transforms_are_kept_only_when_given() {
    let (p, mut state) = sample();
    let es = meta(&tables(&unpack(&write(&p, &state, NOW).unwrap()).1["data"]), "eS");
    assert!(["pE", "bP", "aP"].iter().all(|k| es["oS"].get(k).is_none()), "{}", es["oS"]);
    assert!(state.onion.toggle_peg(-1));
    state.onion.set_peg(2, Some(crate::geom::Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 30.0, f: -4.5 }));
    let bytes = write(&p, &state, NOW).unwrap();
    let es = meta(&tables(&unpack(&bytes).1["data"]), "eS");
    assert_eq!(es["oS"]["pE"], json!(true));
    assert_eq!(es["oS"]["bP"], json!([[1, 0, 0, 1, 0, 0], null, null, null, null]));
    assert_eq!(es["oS"]["aP"], json!([null, [1, 0, 0, 1, 30, -4.5], null, null, null]));
    let back = read(&bytes).unwrap();
    assert_eq!(back.state.onion, state.onion);
    // back on their pegs and off: the keys go again, also over what was read
    let mut off = back.state.clone();
    off.onion.pegs = false;
    off.onion.before_pegs = [None; 5];
    off.onion.after_pegs = [None; 5];
    let again = write(&back.project, &off, NOW + 60).unwrap();
    let es = meta(&tables(&unpack(&again).1["data"]), "eS");
    assert!(["pE", "bP", "aP"].iter().all(|k| es["oS"].get(k).is_none()), "{}", es["oS"]);
}

#[test]
fn each_scene_keeps_its_own_loop_onion_skin_timeline_mode_and_frame_width() {
    // a new file: the edit state as the app writes it (v 6), each scene's own in `pCS`
    let (p, state) = sample();
    let scenes: Vec<String> = p.scenes.iter().map(|c| p.file.uuid(Kind::Object, c.id)).collect();
    let bytes = write(&p, &state, NOW).unwrap();
    let es = meta(&tables(&unpack(&bytes).1["data"]), "eS");
    assert_eq!(es["v"], json!(6));
    assert_eq!((&es["pCS"][0], &es["pCS"][2]), (&json!(scenes[0]), &json!(scenes[1])));
    assert_eq!(
        es["pCS"][1],
        json!({"v": 2, "dWf": 0, "dDD": 1, "nDS": 1, "oSE": true, "lo": {"v": 1, "s": 2, "e": 6, "en": true, "md": 1},
            "tM": 1, "sFW": 80, "cTH": null})
    );
    assert_eq!(
        es["pCS"][3],
        json!({"v": 2, "dWf": 0, "dDD": 1, "nDS": 1, "oSE": false, "lo": {"v": 1, "s": 3, "e": null, "en": true, "md": 0},
            "tM": 0, "sFW": 42.5, "cTH": 320})
    );
    // what the app leaves out at a new project's values isn't written; what isn't, is
    assert!(es.get("lo").is_none() && es.get("oSE").is_none() && es.get("sFW").is_none());
    assert_eq!((&es["mT"], &es["eE"]), (&json!(false), &json!(false)));
    // read back: each scene's own, the open scene's as the editor's
    let back = read(&bytes).unwrap();
    assert_eq!(back.state.scene_views, state.scene_views);
    assert_eq!(back.state.scene_view(1).frame_width, 42.5);
    assert_eq!(
        (back.state.scene_view(0).timeline_height, back.state.scene_view(1).timeline_height),
        (None, Some(320.0))
    );
    let view = back.state.scene_view(1);
    assert!(!view.onion_enabled && !view.keyframe_mode && view.looping.start == Some(3));
    assert!(back.state.onion_enabled && back.state.keyframe_mode);
    // only the second scene's frame width changed: written into its own part, the rest as read
    let mut state2 = back.state.clone();
    state2.scene_views[1].frame_width = 12.0;
    let again = write(&back.project, &state2, NOW + 60).unwrap();
    let es2 = meta(&tables(&unpack(&again).1["data"]), "eS");
    assert_eq!(es2["pCS"][3]["sFW"], json!(12));
    assert_eq!(es2["pCS"][1], es["pCS"][1]);
    assert_eq!(read(&again).unwrap().state.scene_views[1].frame_width, 12.0);
    // the first scene's timeline dragged: its own part takes the height, the second's stays
    let mut state3 = back.state.clone();
    state3.scene_views[0].timeline_height = Some(250.5);
    let third = write(&back.project, &state3, NOW + 120).unwrap();
    let es3 = meta(&tables(&unpack(&third).1["data"]), "eS");
    assert_eq!((&es3["pCS"][1]["cTH"], &es3["pCS"][3]), (&json!(250.5), &es["pCS"][3]));
    assert_eq!(read(&third).unwrap().state.scene_view(0).timeline_height, Some(250.5));
}

#[test]
fn each_clip_keeps_its_workflow_drawing_length_and_new_drawings_start() {
    // a keyframing scene at 24 fps as the New Project form makes it: drawings five seconds long
    // from the first frame, the frames 960 / (8.5 fps) wide, the timeline frame by frame
    let keyframing = SceneView::for_workflow(24, true);
    assert_eq!(
        (keyframing.keyframing, keyframing.drawing_length, keyframing.first_frame_start, keyframing.keyframe_mode),
        (true, 120, true, false)
    );
    assert!((keyframing.frame_width - 960.0 / 204.0).abs() < 1e-4);
    assert_eq!(SceneView::for_workflow(24, false), SceneView::default());
    assert_eq!(SceneView::for_workflow(0, true).drawing_length, 5);
    let (p, mut state) = sample();
    state.scene_views[1] = SceneView { drawing_length: 4, ..keyframing };
    let bytes = write(&p, &state, NOW).unwrap();
    let es = meta(&tables(&unpack(&bytes).1["data"]), "eS");
    assert_eq!((&es["pCS"][1]["dWf"], &es["pCS"][1]["dDD"], &es["pCS"][1]["nDS"]), (&json!(0), &json!(1), &json!(1)));
    assert_eq!((&es["pCS"][3]["dWf"], &es["pCS"][3]["dDD"], &es["pCS"][3]["nDS"]), (&json!(1), &json!(4), &json!(0)));
    let back = read(&bytes).unwrap();
    assert_eq!(back.state.scene_view(1), state.scene_views[1]);
    // changed over a read record: only what changed written into the scene's own
    let mut state2 = back.state.clone();
    state2.scene_views[1].drawing_length = 7;
    state2.scene_views[1].first_frame_start = false;
    let again = write(&back.project, &state2, NOW + 60).unwrap();
    let es2 = meta(&tables(&unpack(&again).1["data"]), "eS");
    assert_eq!(
        (&es2["pCS"][3]["dDD"], &es2["pCS"][3]["nDS"], &es2["pCS"][3]["dWf"]),
        (&json!(7), &json!(1), &json!(1))
    );
    assert_eq!(read(&again).unwrap().state.scene_view(1).drawing_length, 7);
}

#[test]
fn symbol_clips_keep_their_own_loop_onion_skin_timeline_mode_and_frame_width() {
    use crate::playback::Loop;
    // a symbol clip opened and given its own: written beside the scenes' parts by its clip's UUID
    let (mut p, mut state) = sample();
    let clip = p.new_clip("Walk", (100, 50), 12);
    let other = p.new_clip("Never opened", (100, 50), 12);
    let looped = Loop { enabled: true, start: Some(2), end: Some(5), ..Loop::default() };
    let own = super::SceneView {
        onion_enabled: false,
        looping: looped,
        keyframe_mode: true,
        frame_width: 120.0,
        timeline_height: None,
        ..super::SceneView::default()
    };
    state.symbol_views = vec![(clip, own)];
    let uuid = p.file.uuid(Kind::Object, clip);
    let bytes = write(&p, &state, NOW).unwrap();
    let es = meta(&tables(&unpack(&bytes).1["data"]), "eS");
    assert_eq!(es["pCS"].as_array().unwrap().len(), 6);
    assert_eq!(es["pCS"][4], json!(uuid));
    assert_eq!(
        es["pCS"][5],
        json!({"v": 2, "dWf": 0, "dDD": 1, "nDS": 1, "oSE": false, "lo": {"v": 1, "s": 2, "e": 5, "en": true, "md": 0},
            "tM": 1, "sFW": 120, "cTH": null})
    );
    // read back: the clip's own; one never opened has none (it opens as a new scene)
    let back = read(&bytes).unwrap();
    let ids: Vec<_> = back.project.symbols.iter().map(|s| s.clip.id).collect();
    assert_eq!(back.state.symbol_views.len(), 1);
    let (id, view) = back.state.symbol_views[0];
    assert_eq!((id, view), (ids[0], own));
    assert!(!back.state.symbol_views.iter().any(|(i, _)| *i == ids[1]));
    // its frame width changed: written into its own part, the scenes' as read
    let mut state2 = back.state.clone();
    state2.symbol_views[0].1.frame_width = 33.0;
    let again = write(&back.project, &state2, NOW + 60).unwrap();
    let es2 = meta(&tables(&unpack(&again).1["data"]), "eS");
    assert_eq!(es2["pCS"][5]["sFW"], json!(33));
    assert_eq!((&es2["pCS"][1], &es2["pCS"][3]), (&es["pCS"][1], &es["pCS"][3]));
    assert_eq!(read(&again).unwrap().state.symbol_views[0].1.frame_width, 33.0);
    let _ = other;
}

/// The animation clip open in the editor is the file's selected clip, the frame its own (the app
/// opens a project in that clip again); the scene stays the export's default clip; the scene open
/// again is written back in its place.
#[test]
fn the_animation_clip_open_is_the_files_selected_clip_and_is_read_back() {
    let (mut p, state) = sample();
    let clip = p.new_clip("Walk", (100, 50), 12);
    let uuid = p.file.uuid(Kind::Object, clip);
    let open = EditState { clip: Some(clip), frame: 4, layer: 0, drawing_layer: 0, ..state.clone() };
    let bytes = write(&p, &open, NOW).unwrap();
    let es = meta(&tables(&unpack(&bytes).1["data"]), "eS");
    assert_eq!((&es["sC"], &es["cF"]), (&json!(uuid), &json!(4)));
    assert_ne!(es["exS"]["cI"], json!(uuid));
    let back = read(&bytes).unwrap();
    let walk = back.project.symbols.iter().find(|s| s.clip.name == "Walk").map(|s| s.clip.id);
    assert!(walk.is_some());
    assert_eq!((back.state.clip, back.state.scene, back.state.frame), (walk, 0, 4));
    // written again as read: still the clip
    let again = write(&back.project, &back.state, NOW + 60).unwrap();
    assert_eq!(meta(&tables(&unpack(&again).1["data"]), "eS")["sC"], json!(uuid));
    // the scene open again: the scene's in its place, read back as the scene
    let scene = EditState { clip: None, ..back.state.clone() };
    let third = write(&back.project, &scene, NOW + 120).unwrap();
    let sc = meta(&tables(&unpack(&third).1["data"]), "eS")["sC"].clone();
    assert!(sc.is_string() && sc != json!(uuid), "{sc}");
    assert_eq!(read(&third).unwrap().state.clip, None);
    // a selected clip that names nothing of the project: the first scene
    let gone = EditState { clip: Some(u64::MAX - 7), ..state };
    assert_eq!(read(&write(&p, &gone, NOW).unwrap()).unwrap().state.clip, None);
}

#[test]
fn the_export_settings_are_kept_with_the_project() {
    let (p, mut state) = sample();
    // a new file keeps the canvas's size (read back as none set) and the defaults
    let first = read(&write(&p, &state, NOW).unwrap()).unwrap();
    let open = Some(first.project.scenes[0].id);
    assert_eq!(first.state.export, super::ProjectExport { clip: open, ..Default::default() });
    // changed ones are written over the file's, its other keys kept
    state.export =
        super::ProjectExport { size: Some((640, 360)), clip: None, audio: false, transparency: true, codec: 2 };
    let back = read(&write(&first.project, &state, NOW).unwrap()).unwrap();
    // read back with the clip it was set in: the open scene
    let scene = back.project.scenes[0].id;
    assert_eq!(back.state.export, super::ProjectExport { clip: Some(scene), ..state.export });
    let bytes = write(&back.project, &state, NOW).unwrap();
    let es = meta(&tables(&unpack(&bytes).1["data"]), "eS");
    assert_eq!(
        es["exS"],
        json!({"v": 1, "re": {"w": 640, "h": 360}, "cI": es["sC"], "iA": false, "iT": true, "vC": 2})
    );
}

#[test]
fn an_unset_export_size_follows_a_resized_canvas_through_a_save() {
    let (p, state) = sample();
    let mut first = read(&write(&p, &state, NOW).unwrap()).unwrap();
    assert_eq!(first.state.export.size, None);
    // the canvas grows (Crop past its sides) and nothing else of the export changes
    first.project.width = 200;
    let bytes = write(&first.project, &first.state, NOW).unwrap();
    let es = meta(&tables(&unpack(&bytes).1["data"]), "eS");
    assert_eq!(es["exS"]["re"], json!({"w": 200, "h": 90}));
    // reopened, the export takes the new canvas, not a size set to the old one
    let back = read(&bytes).unwrap();
    assert_eq!(back.state.export.size, None);
    assert_eq!(super::ProjectExport::default_size(&back.project, back.state.export.clip), (200, 90));
    // a size that was set stays through the same change
    let mut set = back;
    set.state.export.size = Some((100, 50));
    let set = read(&write(&set.project, &set.state, NOW).unwrap()).unwrap();
    let mut grown = set;
    grown.project.width = 240;
    let again = read(&write(&grown.project, &grown.state, NOW).unwrap()).unwrap();
    assert_eq!(again.state.export.size, Some((100, 50)));
}

#[test]
fn the_export_size_goes_with_the_clip_it_was_set_in() {
    let (mut p, mut state) = sample();
    let clip = p.new_clip("Walk", (100, 50), 12);
    let uuid = p.file.uuid(Kind::Object, clip);
    // a size set inside a symbol clip: its UUID written as the clip
    state.export = super::ProjectExport { size: Some((200, 100)), clip: Some(clip), ..Default::default() };
    let bytes = write(&p, &state, NOW).unwrap();
    let es = meta(&tables(&unpack(&bytes).1["data"]), "eS");
    assert_eq!((&es["exS"]["re"], &es["exS"]["cI"]), (&json!({"w": 200, "h": 100}), &json!(uuid)));
    let back = read(&bytes).unwrap();
    let read_clip = back.project.symbols[0].clip.id;
    assert_eq!((back.state.export.size, back.state.export.clip), (Some((200, 100)), Some(read_clip)));
    // none set: the clip's own canvas written, read back as none
    state.export.size = None;
    let bytes = write(&p, &state, NOW).unwrap();
    let es = meta(&tables(&unpack(&bytes).1["data"]), "eS");
    assert_eq!(es["exS"]["re"], json!({"w": 100, "h": 50}));
    assert_eq!(read(&bytes).unwrap().state.export.size, None);
    // the clip's own: its camera's picture once it has a camera, else its canvas
    assert_eq!(super::ProjectExport::default_size(&p, Some(clip)), (100, 50));
    assert_eq!(super::ProjectExport::default_size(&p, None), (160, 90));
    let mut cam = p.new_camera_row((160, 90));
    cam.camera = Some(crate::camera::Camera::new(64, 48));
    p.scenes[0].layers.insert(0, cam);
    assert_eq!(super::ProjectExport::default_size(&p, Some(p.scenes[0].id)), (64, 48));
}

#[test]
fn drawing_guides_are_written_once_there_are_some_and_read_back() {
    use crate::guides::{GuideKind, Guides, SymmetryMode};
    let (mut p, state) = sample();
    // a project that never had guides writes none
    let bytes = write(&p, &state, NOW).unwrap();
    let db = tables(&unpack(&bytes).1["data"]);
    assert!(!db["meta_d"].iter().any(|r| r[0] == Cell::Text("gS".into())));
    let first = read(&bytes).unwrap();
    assert_eq!(first.project.guides, None);
    // turned on: written, as a new file and over one read
    let mut g = Guides::new((p.width, p.height));
    g.enabled = true;
    g.kind = GuideKind::Symmetry;
    g.selected_mut().symmetry = SymmetryMode::Quadrant;
    p.guides = Some(g.clone());
    let fresh = read(&write(&p, &state, NOW).unwrap()).unwrap();
    assert_eq!(fresh.project.guides.as_ref(), Some(&g));
    let mut over = first.project;
    over.guides = Some(g.clone());
    let bytes = write(&over, &first.state, NOW).unwrap();
    let gs = meta(&tables(&unpack(&bytes).1["data"]), "gS");
    assert_eq!((&gs["gE"], &gs["gT"], &gs["syS"]["sM"]), (&json!(true), &json!(5), &json!(1)));
    // read with its row in place, changed and written again: one row, the new values
    let mut back = read(&bytes).unwrap();
    assert_eq!(back.project.guides.as_ref(), Some(&g));
    if let Some(g) = back.project.guides.as_mut() {
        g.ruler_enabled = true;
    }
    let bytes = write(&back.project, &back.state, NOW).unwrap();
    let db = tables(&unpack(&bytes).1["data"]);
    assert_eq!(db["meta_d"].iter().filter(|r| r[0] == Cell::Text("gS".into())).count(), 1);
    assert_eq!(meta(&db, "gS")["rE"], json!(true));
}

#[test]
fn rows_and_layers_selected_beside_the_selected_ones_are_kept() {
    let (p, mut state) = sample();
    let first = read(&write(&p, &state, NOW).unwrap()).unwrap();
    assert!(first.state.secondary_rows.is_empty() && first.state.secondary_layers.is_empty());
    // the hidden row selected beside the selected one, and the drawing's other layer beside its own
    let q = &first.project;
    let rows = &q.scenes[0].layers;
    let other_layer = rows[1].drawings.iter().find(|d| d.covers(2)).unwrap().layers[0].id;
    state.secondary_rows = vec![rows[0].id];
    state.secondary_layers = vec![other_layer];
    let bytes = write(q, &state, NOW).unwrap();
    let es = meta(&tables(&unpack(&bytes).1["data"]), "eS");
    assert_eq!(es["ssAL"].as_array().map(Vec::len), Some(1));
    let back = read(&bytes).unwrap();
    let names = |st: &EditState, p: &Project| {
        let rows = &p.scenes[0].layers;
        let row: Vec<String> = st
            .secondary_rows
            .iter()
            .filter_map(|id| rows.iter().find(|r| r.id == *id))
            .map(|r| r.name.clone())
            .collect();
        let layers: Vec<String> = st
            .secondary_layers
            .iter()
            .filter_map(|id| rows.iter().flat_map(|r| &r.drawings).flat_map(|d| &d.layers).find(|l| l.id == *id))
            .map(|l| l.name.clone())
            .collect();
        (row, layers)
    };
    assert_eq!(names(&back.state, &back.project), names(&state, q));
    assert_eq!(names(&back.state, &back.project).0, vec!["Shadow".to_owned()]);
    // a fresh file (no state read before) writes them too
    let fresh = read(&write(&back.project, &back.state, NOW).unwrap()).unwrap();
    assert_eq!(names(&fresh.state, &fresh.project), names(&state, q));
}

#[test]
fn keyframe_modes_hidden_rows_and_open_groups_are_kept_by_row() {
    let (p, state) = sample();
    let first = read(&write(&p, &state, NOW).unwrap()).unwrap();
    assert!(first.state.hidden_tracks.is_empty() && first.state.open_tracks.is_empty());
    // the frame's layer's Rotation and its header hidden under its row, its Scale opened
    let tracks_of = |q: &Project| {
        let row = &q.scenes[0].layers[1];
        let layer = row.drawings.iter().find(|d| d.covers(2)).unwrap().layers[0].id;
        let t = |c: &str| KeptTrack { owner: layer, channel: c.into() };
        (vec![(row.id, vec![t("property_group"), t("rot")])], vec![(row.id, vec![t("s")])])
    };
    let (hidden, open) = tracks_of(&first.project);
    let state = EditState { hidden_tracks: hidden, open_tracks: open, ..first.state.clone() };
    let bytes = write(&first.project, &state, NOW).unwrap();
    let es = meta(&tables(&unpack(&bytes).1["data"]), "eS");
    // as the app keeps them: the row's UUID, then its tracks ({"l": owner, "c": channel})
    let hc = es["hC"].as_array().unwrap();
    assert_eq!(hc.len(), 2);
    assert!(hc[0].as_str().is_some_and(|u| u.len() == 36));
    let tracks = hc[1].as_array().unwrap();
    assert!(tracks.iter().all(|t| t["l"].as_str().is_some_and(|u| u.len() == 36) && t.as_object().unwrap().len() == 2));
    assert_eq!(tracks.iter().map(|t| t["c"].as_str().unwrap()).collect::<Vec<_>>(), ["property_group", "rot"]);
    assert_eq!(es["eC"][1][0]["c"], json!("s"));
    assert_eq!(es["eC"][0], hc[0]);
    // read back onto the same row and layer
    let back = read(&bytes).unwrap();
    assert_eq!((back.state.hidden_tracks.clone(), back.state.open_tracks.clone()), tracks_of(&back.project));
    // saved again unchanged: the same; shown again: none
    let again = write(&back.project, &back.state, NOW).unwrap();
    assert_eq!(meta(&tables(&unpack(&again).1["data"]), "eS")["hC"], es["hC"]);
    let shown = EditState { hidden_tracks: Vec::new(), ..back.state.clone() };
    let cleared = write(&back.project, &shown, NOW).unwrap();
    let es = meta(&tables(&unpack(&cleared).1["data"]), "eS");
    assert_eq!(es["hC"], json!([]));
    assert_eq!(es["eC"][1][0]["c"], json!("s"));
    // tracks of what isn't there are left out when read
    let mut q = back.project.clone();
    let nothing = q.new_id();
    let row = q.scenes[0].layers[1].id;
    let gone =
        EditState { hidden_tracks: vec![(row, vec![KeptTrack { owner: nothing, channel: "op".into() }])], ..shown };
    let st = read(&write(&q, &gone, NOW).unwrap()).unwrap().state;
    assert!(st.hidden_tracks.is_empty());
    assert_eq!(st.open_tracks.len(), 1);
}

#[test]
fn the_selected_path_points_are_kept_as_runs_and_places() {
    let (p, state) = sample();
    let first = read(&write(&p, &state, NOW).unwrap()).unwrap();
    assert!(first.state.selected_points.is_empty());
    let state = EditState { selected_points: vec![(0, 2), (1, 0)], ..first.state.clone() };
    let bytes = write(&first.project, &state, NOW).unwrap();
    let es = meta(&tables(&unpack(&bytes).1["data"]), "eS");
    assert_eq!(es["sPC"], json!([{"s": 0, "p": 2}, {"s": 1, "p": 0}]));
    let back = read(&bytes).unwrap();
    assert_eq!(back.state.selected_points, [(0, 2), (1, 0)]);
    // none selected again: an empty list; a fresh file writes them too
    let none = EditState { selected_points: Vec::new(), ..back.state.clone() };
    let es = meta(&tables(&unpack(&write(&back.project, &none, NOW).unwrap()).1["data"]), "eS");
    assert_eq!(es["sPC"], json!([]));
    let fresh = read(&write(&back.project, &back.state, NOW).unwrap()).unwrap();
    assert_eq!(fresh.state.selected_points, [(0, 2), (1, 0)]);
}

#[test]
fn drawings_selected_beside_the_current_one_are_kept() {
    let (p, mut state) = sample();
    let first = read(&write(&p, &state, NOW).unwrap()).unwrap();
    assert!(first.state.secondary_drawings.is_empty());
    let q = &first.project;
    let drawings: Vec<crate::project::Id> = q.scenes[0].layers.iter().flat_map(|r| &r.drawings).map(|d| d.id).collect();
    state.secondary_drawings = vec![drawings[drawings.len() - 1]];
    let bytes = write(q, &state, NOW).unwrap();
    let es = meta(&tables(&unpack(&bytes).1["data"]), "eS");
    assert_eq!(es["ssAD"].as_array().map(Vec::len), Some(1));
    let back = read(&bytes).unwrap();
    let starts = |st: &EditState, p: &Project| -> Vec<(String, u32)> {
        let rows = &p.scenes[0].layers;
        st.secondary_drawings
            .iter()
            .filter_map(|id| {
                rows.iter().find_map(|r| r.drawings.iter().find(|d| d.id == *id).map(|d| (r.name.clone(), d.start)))
            })
            .collect()
    };
    assert_eq!(starts(&back.state, &back.project), starts(&state, q));
    assert_eq!(starts(&back.state, &back.project).len(), 1);
    // written again over what was read
    let again = read(&write(&back.project, &back.state, NOW).unwrap()).unwrap();
    assert_eq!(starts(&again.state, &again.project), starts(&state, q));
    // emptied, the file's list empties too
    let mut none = again.state.clone();
    none.secondary_drawings.clear();
    let bytes = write(&again.project, &none, NOW).unwrap();
    let es = meta(&tables(&unpack(&bytes).1["data"]), "eS");
    assert_eq!(es["ssAD"], json!([]));
}

#[test]
fn uuids_stay_the_same_across_reading_and_writing() {
    let (p, state) = sample();
    let first = read(&write(&p, &state, NOW).unwrap()).unwrap();
    assert_eq!(uuids(&first.project), uuids(&p));
    // saving twice gives new objects the same UUIDs, and reading keeps them
    let mut edited = first.project.clone();
    let extra = edited.new_drawing(9, 1);
    edited.scenes[0].layers[1].drawings.push(extra);
    let twice = (write(&edited, &state, NOW).unwrap(), write(&edited, &state, NOW).unwrap());
    assert_eq!(twice.0, twice.1);
    let second = read(&twice.0).unwrap();
    assert_eq!(uuids(&second.project), uuids(&edited));
    assert_eq!(second.project.file.created.as_deref(), Some("2025-11-13T10:00:00Z"));
    // a project's UUID is its folder's name
    assert_eq!(unpack(&twice.0).0, p.file.project);
}

#[test]
fn the_file_holds_one_folder_of_databases_pictures_and_thumbnails() {
    let (p, state) = sample();
    let bytes = write(&p, &state, NOW).unwrap();
    let zip = ZipReader::new(&bytes).unwrap();
    let names: Vec<&str> = zip.names().collect();
    let folder = format!("{}/", p.file.project);
    assert!(names.iter().all(|n| n.starts_with(&folder)), "{names:?}");
    for sub in ["", "Animations/", "Textures/", "Thumbnails/", "Audio/", "Videos/"] {
        assert!(names.contains(&format!("{folder}{sub}").as_str()), "{sub}");
    }
    let (_, files) = unpack(&bytes);
    let scenes: Vec<String> = p.scenes.iter().map(|c| p.file.uuid(Kind::Object, c.id)).collect();
    // the project database
    let data = &files["data"];
    let db = sqlite::open(data).unwrap();
    let get = |table: &str| db.table(table).unwrap();
    let meta_i = get("meta_i");
    assert_eq!(
        meta_i.rows,
        vec![vec![Cell::Text("v".into()), Cell::Int(1)], vec![Cell::Text("sv".into()), Cell::Int(2)]]
    );
    let meta_d = get("meta_d");
    let blob = |key: &str| -> Value {
        let row = meta_d.rows.iter().find(|r| r[0] == Cell::Text(key.into())).unwrap();
        serde_json::from_slice(row[1].as_bytes().unwrap()).unwrap()
    };
    let me = blob("me");
    assert_eq!(me["v"], 1);
    assert_eq!(me["id"], json!(p.file.project));
    assert_eq!(me["na"], "Walk Cycle");
    assert_eq!(me["re"], json!({"w": 160, "h": 90}));
    assert_eq!(me["fr"], 12);
    assert_eq!(me["tC"], json!(scenes[0]));
    assert_eq!(me["cD"], "2025-11-13T10:00:00Z");
    let es = blob("eS");
    assert_eq!(es["v"], 6);
    assert_eq!(es["oS"]["v"], 3);
    assert_eq!(es["pCS"][1]["lo"], json!({"v": 1, "s": 2, "e": 6, "en": true, "md": 1}));
    assert_eq!(blob("oR")["tSD"], json!([]));
    let scene_rows = get("scenes");
    assert_eq!(scene_rows.rows.len(), 2);
    assert_eq!(scene_rows.get(&scene_rows.rows[1], "index"), Some(&Cell::Int(1)));
    assert_eq!(get("res_anim_clips").rows.len(), 2);
    assert!(get("res_video_clips").rows.is_empty() && get("res_audio_clips").rows.is_empty());
    assert!(get("res_shared_owners").rows.is_empty());
    // one picture for each painted layer, cropped, its file beside
    let shared = get("res_shared_textures");
    assert_eq!(shared.rows.len(), 4);
    for row in &shared.rows {
        let tex = shared.get(row, "textureId").and_then(Cell::as_text).unwrap();
        let t = texture::decode(&files[&format!("Textures/{tex}")]).unwrap();
        let w = shared.get(row, "w").and_then(Cell::as_int).unwrap();
        assert_eq!(i64::from(t.width), w);
        assert_eq!(shared.get(row, "width"), shared.get(row, "w"));
        assert_eq!(shared.get(row, "ownerType"), Some(&Cell::Int(1)));
    }
    // the red disc: cropped to its painted part, its pixels blue, green, red, alpha
    let owner = p.file.uuid(Kind::Object, p.scenes[0].layers[1].drawings[0].layers[1].id);
    let red = shared.rows.iter().find(|r| shared.get(r, "ownerId") == Some(&Cell::Text(owner.clone()))).unwrap();
    let painted = p.scenes[0].layers[1].drawings[0].layers[1].pixels.painted_bounds();
    assert_eq!(shared.get(red, "x"), Some(&Cell::Int(i64::from(painted.x0))));
    assert_eq!(shared.get(red, "y"), Some(&Cell::Int(i64::from(painted.y0))));
    let tex = shared.get(red, "textureId").and_then(Cell::as_text).unwrap();
    let t = texture::decode(&files[&format!("Textures/{tex}")]).unwrap();
    let centre = ((t.height as usize / 2) * t.width as usize + t.width as usize / 2) * 4;
    let px = &t.pixels[centre..centre + 4];
    assert!(px[2] > 200 && px[0] < 20 && px[3] > 200, "{px:?}");
    // a scene database, its layers bottom first
    let anim = sqlite::open(&files[&format!("Animations/{}.tsanim", scenes[0])]).unwrap();
    let clip_row = anim.table("animationClip").unwrap();
    let clip: Value = serde_json::from_slice(clip_row.rows[0][1].as_bytes().unwrap()).unwrap();
    assert_eq!(clip["v"], 5);
    assert_eq!(clip["fr"], 12);
    assert_eq!(clip["tF"], 1);
    let order: Vec<&str> = clip["lO"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    let rows = &p.scenes[0].layers;
    assert_eq!(
        order,
        [
            p.file.uuid(Kind::Background, p.scenes[0].id).as_str(),
            p.file.uuid(Kind::Object, rows[1].id).as_str(),
            p.file.uuid(Kind::Object, rows[0].id).as_str()
        ]
    );
    let layers = anim.table("layers").unwrap();
    let kinds: Vec<i64> = layers.rows.iter().map(|r| r[1].as_int().unwrap()).collect();
    assert_eq!(kinds, [11, 10, 0, 0, 0, 10, 0]);
    let drawings = anim.table("drawings").unwrap();
    let first: Value = serde_json::from_slice(drawings.rows[0][1].as_bytes().unwrap()).unwrap();
    assert_eq!((first["s"].as_i64(), first["e"].as_i64()), (Some(1), Some(3)));
    assert_eq!(first["ly"].as_array().unwrap().len(), 2);
    // thumbnails: the long side 600
    let png = &files[&format!("Thumbnails/{}.png", scenes[0])];
    assert_eq!(&png[12..16], b"IHDR");
    assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 600);
    assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), 337);
}

#[test]
fn thumbnails_fit_the_long_side_into_600() {
    use super::write::thumbnail_size;
    assert_eq!(thumbnail_size(1920, 1080), (600, 337));
    assert_eq!(thumbnail_size(350, 250), (600, 428));
    assert_eq!(thumbnail_size(850, 1200), (425, 600));
    assert_eq!(thumbnail_size(256, 256), (600, 600));
}

#[test]
fn a_zip64_archive_or_a_folder_reads_the_same() {
    let (p, state) = sample();
    let bytes = write(&p, &state, NOW).unwrap();
    let (folder, files) = unpack(&bytes);
    let mut repacked = ZipWriter::new(NOW).always_zip64();
    // other order, no folder entries, a stray side folder first
    repacked.file("__MACOSX/._data", b"junk");
    let mut paths: Vec<&String> = files.keys().collect();
    paths.sort_unstable_by(|a, b| b.cmp(a));
    for path in paths {
        repacked.file(&format!("{folder}/{path}"), &files[path]);
    }
    let back = read(&repacked.finish()).unwrap();
    assert_eq!(shape(&back.project), shape(&p));
    assert_eq!(pictures(&back.project), pictures(&p));
    // unpacked into a folder
    let dir = std::env::temp_dir().join(format!("tooncraft-projfile-{}", std::process::id()));
    let root = dir.join(&folder);
    for (path, data) in &files {
        let at = root.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, data).unwrap();
    }
    let from_folder = read_folder(&root);
    let not_one = read_folder(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    let from_folder = from_folder.unwrap();
    assert_eq!(shape(&from_folder.project), shape(&p));
    assert_eq!(pictures(&from_folder.project), pictures(&p));
    assert!(matches!(not_one, Err(Error::NotAProject(_))));
}

/// The files of a project in the older form, all JSON: a 64 × 48 scene with a background, a
/// group holding a row, a row with a drawing of a moved pixel layer under a video layer, and a
/// sound row.
fn older_project() -> HashMap<String, Vec<u8>> {
    let (p, s, bg, group, row, inner, sound) = ("PROJ-1", "SCENE-1", "BG-1", "GRP-1", "ROW-1", "ROW-2", "ROW-3");
    let (d1, d2, d3, pix, txt, pix2) = ("DRW-1", "DRW-2", "DRW-3", "PIX-1", "TXT-1", "PIX-2");
    let channel = |v: Value| json!({"v": 1, "k": [{"v": 1, "f": 0, "vl": v, "e": {"md": 2, "tp": 0}}]});
    let base = |id: &str, name: &str, drawing: Option<&str>| {
        json!({"V": 2, "Id": id, "Na": name, "Vi": true, "Lo": false, "DI": drawing,
               "MD": {"v": 1, "cl": false, "hM": false, "iv": false}, "LD": "2022-03-30T19:04:16Z"})
    };
    let merge = |mut a: Value, b: Value| {
        a.as_object_mut().unwrap().extend(b.as_object().unwrap().clone());
        a
    };
    let position = |v: f64| channel(json!({"v": 1, "vl": v, "i": 0, "o": 0}));
    // pivot (20, 15), position (25, 13): the picture shows 5 right and 2 up of its area
    let transform = json!({"v": 1, "pX": position(25.0), "pY": position(13.0), "r": channel(json!(0)),
        "sX": channel(json!(1)), "sY": channel(json!(1)), "pi": [20, 15], "aU": true});
    let data = json!({
        "v": 2, "id": p, "na": "Old Project", "re": {"w": 64, "h": 48}, "fr": 24,
        "cD": "2022-03-29T20:20:02Z", "oD": "2022-05-01T08:42:16Z",
        "sc": [{"v": 1, "id": s}],
        "tC": {"v": 1, "id": s},
        "rs": {"v": 2, "an": [{"v": 1, "id": s}, {"v": 1, "id": "SYMBOL-1"}], "vi": [], "au": [], "tO": [],
            "tx": [{"v": 1, "id": "TEX-1", "sz": {"x": 4, "y": 2}}, {"v": 1, "id": "TEX-GONE", "sz": {"x": 1, "y": 1}}],
            "sT": [{"v": 1, "t": 1, "l": pix}, {"v": 1, "tx": {"v": 1, "id": "TEX-1", "sz": {"x": 4, "y": 2}},
                    "cA": {"o": {"x": 10, "y": 20}, "s": {"x": 4, "y": 2}}},
                   {"v": 1, "t": 1, "l": pix2}, {"v": 1, "tx": {"v": 1, "id": "TEX-GONE", "sz": {"x": 1, "y": 1}},
                    "cA": {"o": {"x": 0, "y": 0}, "s": {"x": 1, "y": 1}}}],
            "dRI": [], "txD": [], "anD": [], "viD": [], "auD": []},
        "eS": {"v": 4, "cF": 3, "sC": s, "sAL": inner, "sCL": pix, "sD": d1,
            "oS": {"v": 1, "b": 2, "a": 4, "bC": {"r": 1, "g": 0, "b": 0}, "aC": {"r": 0, "g": 0, "b": 1}},
            "lo": {"v": 1, "s": 1, "e": null, "en": true, "md": 0}, "oSE": true, "tM": 0, "sFW": 30,
            "cTH": null, "mT": true, "sP": [], "cAG": [], "cCG": [], "ssAL": [], "ssCL": [], "ssAD": [],
            "hP": [row, []], "eP": []},
    });
    let clip = json!({
        "v": 3, "id": s, "na": "Opening", "re": {"w": 64, "h": 48}, "fr": 12, "tF": 1,
        "cD": "2022-03-29T20:20:02Z", "lMD": "2022-04-09T12:16:38Z", "tH": {"v": 1, "r": [], "c": []}, "cL": null,
        "lO": [sound, bg, row, group],
        "ly": [
            {"v": 1, "t": 11, "l": merge(base(bg, "Background", None),
                json!({"v": 1, "co": channel(json!({"r": 0.4901960790157318, "g": 0.5, "b": 1})), "if": false, "iS": false}))},
            {"v": 1, "t": 10, "l": merge(base(row, "Body", None),
                json!({"v": 1, "iA": false, "mu": false, "op": 1, "bM": 200, "oS": true, "dr": [d1]}))},
            {"v": 1, "t": 5, "l": merge(base(group, "Group", None),
                json!({"v": 1, "op": channel(json!(0.5)), "bM": 200, "ch": [inner]}))},
            {"v": 1, "t": 10, "l": merge(base(inner, "Inside", None),
                json!({"v": 1, "iA": false, "mu": false, "op": 0.8, "bM": 200, "oS": false, "dr": [d3, d2]}))},
            {"v": 1, "t": 10, "l": merge(base(sound, "Audio", None),
                json!({"v": 1, "iA": true, "mu": false, "op": 1, "bM": 200, "oS": false, "dr": []}))},
            {"v": 1, "t": 0, "l": merge(base(pix, "Paint", Some(d1)),
                json!({"v": 2, "op": channel(json!(0.75)), "bM": 0, "tf": transform, "lMD": "2022-04-01T16:37:30Z"}))},
            {"v": 1, "t": 12, "l": merge(base(txt, "Words", Some(d1)), json!({"v": 3, "t": "Hello"}))},
            {"v": 1, "t": 0, "l": merge(base(pix2, "Lost", Some(d2)), json!({"v": 2, "op": channel(json!(1)), "bM": 3}))},
        ],
        "dr": [
            {"v": 2, "id": d1, "l": row, "s": 1, "e": 4, "ly": [pix, txt]},
            {"v": 2, "id": d2, "l": inner, "s": 2, "e": 2, "ly": [pix2]},
            {"v": 2, "id": d3, "l": inner, "s": 5, "e": 9, "ly": []},
        ],
    });
    // a 4 × 2 picture: red, green, blue, white over the top row; half-clear grey below
    let bgra: Vec<u8> = [[0, 0, 255, 255], [0, 255, 0, 255], [255, 0, 0, 255], [255, 255, 255, 255]]
        .into_iter()
        .chain([[64, 64, 64, 128]; 4])
        .flatten()
        .collect();
    let tex = texture::encode(&texture::Texture { width: 4, height: 2, pixels: bgra }).unwrap();
    HashMap::from([
        ("data".to_owned(), serde_json::to_vec(&data).unwrap()),
        (format!("Animations/{s}.tsanim"), serde_json::to_vec(&clip).unwrap()),
        ("Textures/TEX-1".to_owned(), tex),
    ])
}

#[test]
fn an_older_json_project_reads_with_what_it_has_and_says_what_it_left_out() {
    let files = older_project();
    let o = read::project(&MapSource(files.clone())).unwrap();
    let p = &o.project;
    assert_eq!((p.name.as_str(), p.width, p.height), ("Old Project", 64, 48));
    assert_eq!(p.file.project, "PROJ-1");
    assert_eq!(p.file.created.as_deref(), Some("2022-03-29T20:20:02Z"));
    assert_eq!(p.scenes.len(), 1);
    let c = &p.scenes[0];
    assert_eq!((c.name.as_str(), c.fps), ("Opening", 12));
    assert_eq!(c.background, Rgba::new(0.49019608, 0.5, 1.0, 1.0));
    assert!(c.background_visible);
    // top first: the group, the row in it, the bottom row, then the (empty) sound row under them
    let names: Vec<(&str, usize, bool)> = c.layers.iter().map(|r| (r.name.as_str(), r.depth, r.is_group())).collect();
    assert_eq!(names, [("Group", 0, true), ("Inside", 1, false), ("Body", 0, false), ("Audio", 0, false)]);
    assert!(c.layers[3].sound && !c.layers[3].muted && c.layers[3].drawings.is_empty());
    assert!(!c.layers[2].sound);
    assert!((c.layers[0].opacity - 0.5).abs() < 1e-6 && (c.layers[1].opacity - 0.8).abs() < 1e-6);
    assert_eq!(c.layers[0].blend, crate::blending::Blend::PassThrough);
    assert!(c.layers[0].drawings.is_empty() && !c.layers[0].is_collapsed());
    assert!(c.layers[2].onion_skin && !c.layers[1].onion_skin);
    // drawings in order, whatever order the row lists them in
    let spans: Vec<(u32, u32)> = c.layers[1].drawings.iter().map(|d| (d.start, d.length)).collect();
    assert_eq!(spans, [(2, 1), (5, 5)]);
    // a drawing left with no layer it can hold gets an empty one
    assert_eq!(c.layers[1].drawings[1].layers.len(), 1);
    assert!(c.layers[1].drawings[1].is_clear());
    let body = &c.layers[2].drawings[0];
    assert_eq!((body.start, body.length, body.layers.len()), (1, 4, 1));
    let paint = &body.layers[0];
    assert_eq!((paint.name.as_str(), paint.opacity), ("Paint", 0.75));
    // the picture at its area, red first, its colours turned to ours; its transform moves it 5
    // right and 2 up
    assert_eq!(paint.pixels.pixel(10, 20), [255, 0, 0, 255]);
    assert_eq!(paint.pixels.pixel(11, 20), [0, 255, 0, 255]);
    assert_eq!(paint.pixels.pixel(12, 20), [0, 0, 255, 255]);
    assert_eq!(paint.pixels.pixel(13, 21), [64, 64, 64, 128]);
    assert_eq!(paint.pixels.painted_bounds(), crate::geom::IRect::new(10, 20, 14, 22));
    assert_eq!(paint.transform.position, tooncraft_point(25.0, 13.0));
    assert_eq!(paint.transform.pivot, Some(tooncraft_point(20.0, 15.0)));
    assert_eq!(paint.matrix_at(0, 12, false).apply(tooncraft_point(10.0, 20.0)), tooncraft_point(15.0, 18.0));
    // the editor's state
    let st = &o.state;
    assert_eq!((st.scene, st.frame, st.layer, st.drawing_layer), (0, 3, 1, 0));
    assert_eq!((st.onion.before, st.onion.after), (2, 4));
    assert_eq!(st.onion.before_colour, Rgba::new(1.0, 0.0, 0.0, 1.0));
    assert!(st.onion_enabled && st.magnetic && !st.keyframe_mode);
    assert_eq!(st.looping, Loop { enabled: true, start: None, end: None, mode: LoopMode::Normal });
    // what was left out
    let skipped: HashMap<&str, usize> = o.skipped.iter().map(|(k, n)| (k.as_str(), *n)).collect();
    assert_eq!(skipped.get("video layer"), Some(&1));
    assert_eq!(skipped.get("sound row of sounds not read"), None);
    assert_eq!(skipped.get("missing picture"), Some(&1));
    assert_eq!(skipped.get("blend mode (drawn as normal)"), None);
    assert_eq!(skipped.get("group (its rows kept)"), None);
    assert_eq!(skipped.get("missing symbol"), Some(&1));
    // written and read again, it keeps what it had and its UUIDs (but the empty layer made up
    // for the drawing without one, which isn't written: it is made up again)
    let bytes = write(p, st, NOW).unwrap();
    let again = read(&bytes).unwrap();
    assert_eq!(shape(&again.project), shape(p));
    assert_eq!(pictures(&again.project), pictures(p));
    let made = |p: &Project| p.file.uuid(Kind::Object, p.scenes[0].layers[1].drawings[1].layers[0].id);
    let strip = |p: &Project| uuids(p).into_iter().filter(|u| *u != made(p)).collect::<Vec<_>>();
    assert_eq!(strip(&again.project), strip(p));
    assert_eq!(uuids(&again.project).len(), uuids(p).len());
    assert!(uuids(p).contains(&"PIX-1".to_owned()) && uuids(p).contains(&"TEX-1".to_owned()));
    assert_eq!(again.skipped, o.skipped);
    // and what it doesn't show is in the database form now, as it was
    let (_, written) = unpack(&bytes);
    let clip: Value = serde_json::from_slice(&files["Animations/SCENE-1.tsanim"]).unwrap();
    let scene = records(&written["Animations/SCENE-1.tsanim"]);
    for wrapper in clip["ly"].as_array().unwrap() {
        let id = wrapper["l"]["Id"].as_str().unwrap();
        // the paint layer gave no picture (its picture is missing) and is as it was too
        assert_eq!(scene.layers[id], (wrapper["t"].as_i64().unwrap(), wrapper["l"].clone()), "{id}");
    }
    for d in clip["dr"].as_array().unwrap() {
        assert_eq!(scene.drawings[d["id"].as_str().unwrap()], *d);
    }
    let mut record = clip.clone();
    for key in ["ly", "dr"] {
        record.as_object_mut().unwrap().remove(key);
    }
    record["v"] = json!(5);
    record["ma"] = json!([]);
    assert_eq!(scene.clip, record);
    let data: Value = serde_json::from_slice(&files["data"]).unwrap();
    let db = tables(&written["data"]);
    assert_eq!(meta(&db, "eS"), data["eS"]);
    let me = meta(&db, "me");
    for key in ["id", "na", "re", "fr", "cD"] {
        assert_eq!(me[key], data[key], "{key}");
    }
    assert_eq!(me["tC"], "SCENE-1");
    // every picture listed is used: none goes with the deletion lists
    let others = meta(&db, "oR");
    assert!(others.get("tx").is_none() && others["tSD"] == json!([]), "{others}");
    let clips: Vec<&str> = db["res_anim_clips"].iter().map(|r| r[0].as_text().unwrap()).collect();
    assert_eq!(clips, ["SCENE-1", "SYMBOL-1"]);
    // the missing picture's row stays with its layer
    assert!(
        db["res_shared_textures"]
            .iter()
            .any(|r| r[0] == Cell::Text("PIX-2".into()) && r[2] == Cell::Text("TEX-GONE".into()))
    );
}

#[test]
fn our_layers_and_papers_take_the_plain_forms_the_app_reads() {
    let (p, state) = sample();
    let bytes = write(&p, &state, NOW).unwrap();
    let (_, files) = unpack(&bytes);
    let scene = files.iter().find(|(k, _)| k.ends_with(".tsanim")).map(|(_, v)| records(v)).unwrap();
    let pixel = scene.layers.values().find(|(kind, _)| *kind == 0).map(|(_, j)| j).unwrap();
    assert_eq!(pixel["v"], json!(4));
    assert!(pixel["op"].is_number(), "{}", pixel["op"]);
    let tf = &pixel["tf"];
    assert!(tf["p"].is_array() && tf["pv"].is_array() && tf.get("pX").is_none(), "{tf}");
    let paper = scene.layers.values().find(|(kind, _)| *kind == 11).map(|(_, j)| j).unwrap();
    assert!(paper["co"]["r"].is_number(), "{}", paper["co"]);
}

#[test]
fn fill_references_are_kept_and_changed_in_the_file() {
    let (mut p, state) = sample();
    p.scenes[0].layers[1].fill_reference = true;
    p.scenes[0].layers[1].drawings[0].layers[0].fill_reference = true;
    let back = read(&write(&p, &state, NOW).unwrap()).unwrap().project;
    assert!(back.scenes[0].layers[1].fill_reference && !back.scenes[0].layers[0].fill_reference);
    assert!(back.scenes[0].layers[1].drawings[0].layers[0].fill_reference);
    assert!(!back.scenes[0].layers[1].drawings[0].layers[1].fill_reference);
    // a layer read from the file and changed is written changed
    let mut edited = back.clone();
    edited.scenes[0].layers[1].fill_reference = false;
    edited.scenes[0].layers[0].fill_reference = true;
    let again = read(&write(&edited, &state, NOW).unwrap()).unwrap().project;
    assert!(!again.scenes[0].layers[1].fill_reference && again.scenes[0].layers[0].fill_reference);
    // a file without them reads none, and a layer that isn't one writes no key
    let plain = read(&write(&sample().0, &state, NOW).unwrap()).unwrap().project;
    assert!(plain.scenes.iter().flat_map(|c| c.layers.iter()).all(|r| !r.fill_reference));
    let (_, files) = unpack(&write(&sample().0, &state, NOW).unwrap());
    let scene = files.iter().find(|(k, _)| k.ends_with(".tsanim")).map(|(_, v)| records(v)).unwrap();
    assert!(scene.layers.values().all(|(_, j)| j.get("Fr").is_none()));
}

#[test]
fn transparency_locks_are_kept_and_changed_in_the_file() {
    let (mut p, state) = sample();
    p.scenes[0].layers[1].alpha_lock = true;
    p.scenes[0].layers[1].drawings[0].layers[0].alpha_lock = true;
    let bytes = write(&p, &state, NOW).unwrap();
    let back = read(&bytes).unwrap().project;
    assert!(back.scenes[0].layers[1].alpha_lock && !back.scenes[0].layers[0].alpha_lock);
    assert!(back.scenes[0].layers[1].drawings[0].layers[0].alpha_lock);
    assert!(!back.scenes[0].layers[1].drawings[0].layers[1].alpha_lock);
    // every row and pixel layer record of every scene carries the switch, on or off
    let (_, files) = unpack(&bytes);
    let scenes: Vec<SceneRecords> =
        files.iter().filter(|(k, _)| k.ends_with(".tsanim")).map(|(_, v)| records(v)).collect();
    assert_eq!(scenes.len(), 2);
    let locks: Vec<&Value> = scenes
        .iter()
        .flat_map(|s| s.layers.values())
        .filter(|(kind, _)| matches!(kind, 0 | 10))
        .map(|(_, j)| &j["aL"])
        .collect();
    assert!(locks.iter().all(|v| v.is_boolean()), "{locks:?}");
    assert_eq!(locks.iter().filter(|v| ***v == json!(true)).count(), 2);
    // read and changed: written changed, the rest of the record as it was
    let mut edited = back.clone();
    edited.scenes[0].layers[1].alpha_lock = false;
    edited.scenes[0].layers[0].alpha_lock = true;
    edited.scenes[0].layers[1].drawings[0].layers[0].alpha_lock = false;
    let again = read(&write(&edited, &state, NOW).unwrap()).unwrap().project;
    assert!(!again.scenes[0].layers[1].alpha_lock && again.scenes[0].layers[0].alpha_lock);
    assert!(!again.scenes[0].layers[1].drawings[0].layers[0].alpha_lock);
    assert_eq!(
        again.scenes[0].layers[1].drawings[0].layers[0].pixels,
        back.scenes[0].layers[1].drawings[0].layers[0].pixels
    );
}

/// Every layer record's masking record, across the scenes.
fn masking_records(files: &HashMap<String, Vec<u8>>) -> Vec<Value> {
    files
        .iter()
        .filter(|(k, _)| k.ends_with(".tsanim"))
        .flat_map(|(_, v)| records(v).layers.into_values())
        .filter_map(|(_, j)| j.get("MD").cloned())
        .collect()
}

/// Every layer record's guide key, across the scenes and symbol clips.
fn guide_keys(files: &HashMap<String, Vec<u8>>) -> Vec<Value> {
    files
        .iter()
        .filter(|(k, _)| k.ends_with(".tsanim"))
        .flat_map(|(_, v)| records(v).layers.into_values())
        .filter_map(|(_, j)| j.get(crate::mask::GUIDE).cloned())
        .collect()
}

/// Guides are kept in a key of their own on the layer's record, only for a guide (no masking
/// record for it), read back, taken off again, and kept when something else on the record changes.
/// A reader that doesn't know the key (an older version) reads the rest as before.
#[test]
fn guides_are_kept_in_a_key_of_their_own_only_where_one_is() {
    use crate::mask::Masking;
    let guide = Masking { guide: true, ..Masking::default() };
    let both = Masking { clipped: true, guide: true, ..Masking::default() };
    let (mut p, state) = sample();
    p.scenes[0].layers[0].masking = guide;
    p.scenes[0].layers[1].drawings[0].layers[0].masking = both;
    let bytes = write(&p, &state, NOW).unwrap();
    let back = read(&bytes).unwrap().project;
    assert_eq!(back.scenes[0].layers[0].masking, guide);
    assert_eq!(back.scenes[0].layers[1].masking, Masking::default());
    assert_eq!(back.scenes[0].layers[1].drawings[0].layers[0].masking, both);
    let (_, files) = unpack(&bytes);
    assert_eq!(guide_keys(&files), vec![json!(true), json!(true)]);
    // the masking record only for the masked one, its switches as ever (no guide in it)
    assert_eq!(masking_records(&files), vec![json!({"v": 1, "cl": true, "hM": false, "iv": false})]);
    // an older reader: the records' other keys read as they were
    assert!(records_of(&files).iter().all(|j| j.get("Na").is_some() && j.get("Vi").is_some()));
    // read and changed elsewhere: the key kept; taken off: gone
    let mut edited = back.clone();
    edited.scenes[0].layers[0].name = "Renamed".into();
    edited.scenes[0].layers[1].drawings[0].layers[0].masking.guide = false;
    let bytes = write(&edited, &state, NOW).unwrap();
    let again = read(&bytes).unwrap().project;
    assert_eq!((again.scenes[0].layers[0].name.as_str(), again.scenes[0].layers[0].masking), ("Renamed", guide));
    assert_eq!(
        again.scenes[0].layers[1].drawings[0].layers[0].masking,
        Masking { clipped: true, ..Masking::default() }
    );
    let (_, files) = unpack(&bytes);
    assert_eq!(guide_keys(&files), vec![json!(true)]);
}

/// Every layer record, across the scenes.
fn records_of(files: &HashMap<String, Vec<u8>>) -> Vec<Value> {
    files
        .iter()
        .filter(|(k, _)| k.ends_with(".tsanim"))
        .flat_map(|(_, v)| records(v).layers.into_values())
        .map(|(_, j)| j)
        .collect()
}

#[test]
fn masks_are_kept_in_the_file_only_where_a_switch_is_on() {
    use crate::mask::Masking;
    let clipped = Masking { clipped: true, ..Masking::default() };
    let hidden = Masking { hidden: true, inverted: true, ..Masking::default() };
    let (mut p, state) = sample();
    p.scenes[0].layers[0].masking = clipped;
    p.scenes[0].layers[1].drawings[0].layers[0].masking = clipped;
    p.scenes[0].layers[1].drawings[0].layers[1].masking = hidden;
    let bytes = write(&p, &state, NOW).unwrap();
    let back = read(&bytes).unwrap().project;
    assert_eq!(back.scenes[0].layers[0].masking, clipped);
    assert_eq!(back.scenes[0].layers[1].masking, Masking::default());
    assert_eq!(back.scenes[0].layers[1].drawings[0].layers[0].masking, clipped);
    assert_eq!(back.scenes[0].layers[1].drawings[0].layers[1].masking, hidden);
    // the record only where a switch is on
    let (_, files) = unpack(&bytes);
    let with = masking_records(&files);
    assert_eq!(with.len(), 3);
    assert!(with.contains(&json!({"v": 1, "cl": false, "hM": true, "iv": true})));
    // read and changed: written changed; every switch off: the record goes
    let mut edited = back.clone();
    edited.scenes[0].layers[0].masking = Masking::default();
    edited.scenes[0].layers[1].drawings[0].layers[1].masking = Masking { inverted: false, ..hidden };
    let bytes = write(&edited, &state, NOW).unwrap();
    let again = read(&bytes).unwrap().project;
    assert_eq!(again.scenes[0].layers[0].masking, Masking::default());
    assert_eq!(again.scenes[0].layers[1].drawings[0].layers[1].masking, Masking { hidden: true, ..Masking::default() });
    let (_, files) = unpack(&bytes);
    assert_eq!(masking_records(&files).len(), 2);
}

#[test]
fn blend_modes_are_kept_in_the_file_only_where_not_the_kinds_own() {
    use crate::blending::NORMAL;
    use crate::brush::BlendMode;
    let (mut p, state) = sample();
    let multiply = Blend::Mode(BlendMode::Multiply);
    p.scenes[0].layers[0].blend = Blend::Mode(BlendMode::Screen);
    p.scenes[0].layers[1].drawings[0].layers[0].blend = multiply;
    let bytes = write(&p, &state, NOW).unwrap();
    let back = read(&bytes).unwrap().project;
    assert_eq!(back.scenes[0].layers[0].blend, Blend::Mode(BlendMode::Screen));
    assert_eq!(back.scenes[0].layers[1].blend, Blend::PassThrough);
    assert_eq!(back.scenes[0].layers[1].drawings[0].layers[0].blend, multiply);
    assert_eq!(back.scenes[0].layers[1].drawings[0].layers[1].blend, NORMAL);
    let (_, files) = unpack(&bytes);
    let modes: Vec<i64> = files
        .iter()
        .filter(|(k, _)| k.ends_with(".tsanim"))
        .flat_map(|(_, v)| records(v).layers.into_values())
        .filter_map(|(_, j)| j.get("bM").and_then(Value::as_i64))
        .collect();
    let mut sorted = modes.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, [3, 8]);
    // read and changed back to the kind's own: the key goes
    let mut edited = back.clone();
    edited.scenes[0].layers[0].blend = Blend::PassThrough;
    let again = read(&write(&edited, &state, NOW).unwrap()).unwrap().project;
    assert_eq!(again.scenes[0].layers[0].blend, Blend::PassThrough);
    assert_eq!(again.scenes[0].layers[1].drawings[0].layers[0].blend, multiply);
}

#[test]
fn moved_rows_and_layers_are_written_in_their_new_order() {
    let (p, state) = sample();
    let back = read(&write(&p, &state, NOW).unwrap()).unwrap().project;
    let mut edited = back.clone();
    assert!(edited.scenes[0].move_row(0, 1));
    assert!(edited.scenes[0].layers[0].drawings[0].move_layer(0, 1));
    let again = read(&write(&edited, &state, NOW).unwrap()).unwrap().project;
    let rows: Vec<&str> = again.scenes[0].layers.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(rows, ["Body", "Shadow"]);
    let layers: Vec<&str> = again.scenes[0].layers[0].drawings[0].layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(layers, ["Layer 1", "Ink"]);
    assert_eq!(pictures(&again), pictures(&edited));
    // in a file with rows we don't show: the row moved under a group lands under it, nothing lost
    let files = rich_project();
    let opened = read(&pack(&files)).unwrap();
    let mut p = opened.project.clone();
    let names = |p: &Project| p.scenes[0].layers.iter().map(|r| r.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&p), ["Move", "Top", "Group", "Body", "Audio"]);
    assert!(crate::groups::move_block(&mut p.scenes[0].layers, 1, crate::groups::Drop::End).is_some());
    let bytes = write(&p, &opened.state, NOW).unwrap();
    let order = records(&unpack(&bytes).1["Animations/SCN-1.tsanim"]).clip["lO"].clone();
    let order: Vec<&str> = order.as_array().unwrap().iter().filter_map(Value::as_str).collect();
    let at = |id: &str| order.iter().position(|u| *u == id).unwrap();
    assert!(at("ROW-B") < at("G1"), "{order:?}");
    let mut sorted = order.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, ["BG1", "CAM-1", "G1", "ROW-B", "SND-1", "SYM-L", "TRF-1"]);
    assert_eq!(names(&read(&bytes).unwrap().project), ["Move", "Group", "Body", "Audio", "Top"]);
}

fn tooncraft_point(x: f32, y: f32) -> crate::geom::Vec2 {
    crate::geom::Vec2::new(x, y)
}

#[test]
fn a_turned_layer_keeps_its_pixels_and_its_transform() {
    let mut files = older_project();
    let mut clip: Value = serde_json::from_slice(&files["Animations/SCENE-1.tsanim"]).unwrap();
    // the paint layer turned half a turn round its pivot (20, 15), not moved
    let tf = &mut clip["ly"][5]["l"]["tf"];
    tf["pX"]["k"][0]["vl"]["vl"] = json!(20);
    tf["pY"]["k"][0]["vl"]["vl"] = json!(15);
    tf["r"]["k"][0]["vl"] = json!(std::f64::consts::PI);
    files.insert("Animations/SCENE-1.tsanim".into(), serde_json::to_vec(&clip).unwrap());
    let o = read::project(&MapSource(files)).unwrap();
    let paint = &o.project.scenes[0].layers[2].drawings[0].layers[0];
    assert_eq!(paint.pixels.painted_bounds(), crate::geom::IRect::new(10, 20, 14, 22));
    assert!((paint.transform.rotation - std::f32::consts::PI).abs() < 1e-6);
    // the area (10..14, 20..22) turned round (20, 15) shows at (26..30, 8..10)
    let m = paint.matrix_at(0, 12, false);
    let corner = m.apply(tooncraft_point(10.0, 20.0));
    assert!(corner.distance(tooncraft_point(30.0, 10.0)) < 1e-4, "{corner:?}");
    // written back untouched: its record as it was
    let bytes = write(&o.project, &o.state, NOW).unwrap();
    let (_, written) = unpack(&bytes);
    let scene = records(&written["Animations/SCENE-1.tsanim"]);
    assert_eq!(scene.layers["PIX-1"].1["tf"], clip["ly"][5]["l"]["tf"]);
}

#[test]
fn transforms_and_their_keys_are_written_and_read_back() {
    use crate::easing::{EaseKind, Easing};
    use crate::keyframes::{FLOAT, KeyValue, POINT, POSITION, ROTATION};
    let (mut p, state) = sample();
    let linear = Easing::new(EaseKind::Linear);
    let l = &mut p.scenes[0].layers[1].drawings[0].layers[1];
    l.settle_pivot();
    let pivot = l.transform.pivot.unwrap();
    l.transform.position = pivot + tooncraft_point(7.0, -3.0);
    l.transform.rotation = 0.5;
    l.transform.scale = tooncraft_point(2.0, -1.0);
    let pos = l.keyframes.channel_mut(POSITION, POINT).unwrap();
    pos.set(
        0,
        KeyValue::Point { at: pivot, inward: tooncraft_point(0.0, 0.0), outward: tooncraft_point(4.0, 0.0) },
        &linear,
    );
    pos.set(
        3,
        KeyValue::Point {
            at: pivot + tooncraft_point(10.0, 0.0),
            inward: tooncraft_point(0.0, 0.0),
            outward: tooncraft_point(0.0, 0.0),
        },
        &linear,
    );
    let rot = l.keyframes.channel_mut(ROTATION, FLOAT).unwrap();
    rot.set(0, KeyValue::Float(0.0), &linear);
    rot.set(2, KeyValue::Float(1.0), &linear);
    let (want_t, want_k) = (l.transform, l.keyframes.clone());
    let bytes = write(&p, &state, NOW).unwrap();
    // the short form, the keys in K
    let (_, files) = unpack(&bytes);
    let uuid = p.file.uuid(Kind::Object, p.scenes[0].layers[1].drawings[0].layers[1].id);
    // the scene holding the layer (the files come in no set order)
    let scene = files
        .iter()
        .filter(|(k, _)| k.ends_with(".tsanim"))
        .map(|(_, v)| records(v))
        .find(|r| r.layers.contains_key(&uuid))
        .unwrap();
    let rec = &scene.layers[&uuid].1;
    assert_eq!(rec["tf"]["s"], json!([2, -1]));
    assert!(rec["tf"].get("pX").is_none() && rec["tf"]["r"].is_number());
    assert!(rec["K"].as_array().unwrap().iter().any(|v| v == "pos"));
    let back = read(&bytes).unwrap().project;
    let l = &back.scenes[0].layers[1].drawings[0].layers[1];
    assert_eq!(l.transform, want_t);
    assert_eq!(l.keyframes.channel(POSITION), want_k.channel(POSITION));
    assert_eq!(l.keyframes.channel(ROTATION), want_k.channel(ROTATION));
    // moved again after reading: only the transform is written over the record
    let mut edited = back.clone();
    edited.scenes[0].layers[1].drawings[0].layers[1].transform.rotation = 0.25;
    let again = read(&write(&edited, &state, NOW).unwrap()).unwrap().project;
    assert_eq!(again.scenes[0].layers[1].drawings[0].layers[1].transform.rotation, 0.25);
}

#[test]
fn newer_versions_and_other_files_are_refused() {
    assert!(matches!(read(b"not a zip"), Err(Error::NotAProject(_))));
    let mut empty = ZipWriter::new(NOW);
    empty.file("P/readme.txt", b"hello");
    assert!(matches!(read(&empty.finish()), Err(Error::NotAProject(_))));
    let mut files = older_project();
    let mut data: Value = serde_json::from_slice(&files["data"]).unwrap();
    data["v"] = json!(9);
    files.insert("data".into(), serde_json::to_vec(&data).unwrap());
    assert!(matches!(read::project(&MapSource(files.clone())), Err(Error::Unsupported(_))));
    // a scene from a newer version, and nothing else to read
    data["v"] = json!(2);
    files.insert("data".into(), serde_json::to_vec(&data).unwrap());
    let mut clip: Value = serde_json::from_slice(&files["Animations/SCENE-1.tsanim"]).unwrap();
    clip["v"] = json!(6);
    files.insert("Animations/SCENE-1.tsanim".into(), serde_json::to_vec(&clip).unwrap());
    assert!(matches!(read::project(&MapSource(files.clone())), Err(Error::Unsupported(_))));
    files.remove("Animations/SCENE-1.tsanim");
    assert!(matches!(read::project(&MapSource(files)), Err(Error::Damaged(_))));
    // a project database from a newer version
    let (p, state) = sample();
    let (_, mut written) = unpack(&write(&p, &state, NOW).unwrap());
    let db = sqlitewrite::write(&[sqlitewrite::NewTable::new(
        "meta_i",
        &[("key", "TEXT"), ("value", "INTEGER")],
        &[0],
        vec![vec![Cell::Text("v".into()), Cell::Int(2)]],
    )]);
    written.insert("data".into(), db);
    assert!(matches!(read::project(&MapSource(written)), Err(Error::Unsupported(_))));
}

#[test]
fn damaged_files_are_refused_or_read_in_part_never_a_panic() {
    // a small project, so that each damaged copy reads quickly
    let mut p = Project::new("Tiny", 24, 16, 24);
    p.scenes[0].layers[0].drawings[0].layers[0].pixels.paste(2, 3, 8, 8, &disc(8, 8, [200, 100, 50]));
    let state = EditState::default();
    let bytes = write(&p, &state, NOW).unwrap();
    // whatever reads is written again: what it kept of the damage too
    let round = |read: Result<Opened, Error>| {
        if let Ok(o) = read {
            let _ = write(&o.project, &o.state, NOW);
        }
    };
    survives("project file", &bytes, |b| round(super::read(b)));
    // each file inside, damaged alone (the archive's checks would catch it otherwise)
    let (_, files) = unpack(&bytes);
    for (path, good) in &files {
        if path.starts_with("Thumbnails/") {
            continue;
        }
        survives(path, good, |b| {
            let mut damaged = files.clone();
            damaged.insert(path.clone(), b.to_vec());
            round(read::project(&MapSource(damaged)));
        });
    }
    // the older form's, and the files of a project with much we keep without showing it
    for project in [older_project(), rich_project()] {
        for (path, good) in &project {
            // pictures and files kept as they are: their damage is theirs
            if good.is_empty()
                || ["Textures/", "Thumbnails/", "Audio/", "Videos/", "Extra/"].iter().any(|d| path.starts_with(d))
            {
                continue;
            }
            survives(path, good, |b| {
                let mut damaged = project.clone();
                damaged.insert(path.clone(), b.to_vec());
                round(read::project(&MapSource(damaged)));
            });
        }
    }
    survives("project file with kept parts", &pack(&rich_project()), |b| round(super::read(b)));
}

#[test]
fn a_peek_reads_the_record_and_the_standing_picture_only() {
    let (p, state) = sample();
    let bytes = write(&p, &state, NOW).unwrap();
    let s = peek(&bytes).unwrap();
    assert_eq!((s.name.as_str(), s.width, s.height, s.fps), ("Walk Cycle", 160, 90, 12));
    assert_eq!((s.created, s.opened), (Some(NOW), Some(NOW)));
    assert_eq!(s.id, p.file.project);
    // the first scene's picture: its paper colour fills it where nothing is drawn
    let (w, h, px) = s.thumbnail.clone().unwrap();
    assert_eq!((w, h, px.len()), (600, 337, 600 * 337 * 4));
    assert_eq!(&px[..4], &[51, 102, 153, 255]);
    // as rendered for a project without a picture
    let (tw, th, own) = thumbnail(&p).unwrap();
    assert_eq!((tw, th), (600, 337));
    assert_eq!(own, px);
    // the older JSON form, and a file read back once made elsewhere
    let older = peek(&pack(&older_project())).unwrap();
    assert_eq!(older.id, "PROJ-1");
    assert!(peek(b"nothing").is_err());
    survives("peek", &bytes, |b| {
        let _ = peek(b);
    });
}

#[test]
fn file_names_lose_what_a_file_name_cannot_hold() {
    assert_eq!(file_name("My Animation"), "My Animation.tsproj");
    assert_eq!(file_name("a/b:c"), "a_b_c.tsproj");
    assert_eq!(file_name("///"), "_.tsproj");
    assert_eq!(file_name(""), "_.tsproj");
    assert_eq!(file_name("..hidden"), "_.tsproj");
}

/// The folder of the project [`rich_project`] makes.
const RICH: &str = "PRJ-1";

pub(super) fn t(s: &str) -> Cell {
    Cell::Text(s.to_owned())
}

pub(super) fn b(v: &Value) -> Cell {
    Cell::Blob(serde_json::to_vec(v).unwrap())
}

/// A table to write: its name, statement, key, row-id column and rows.
pub(super) type TableSpec<'a> = (&'a str, String, &'a [usize], Option<usize>, Vec<Vec<Cell>>);

pub(super) fn database(tables: Vec<TableSpec>) -> Vec<u8> {
    let tables: Vec<sqlitewrite::NewTable> = tables
        .iter()
        .map(|(name, sql, key, rowid, rows)| sqlitewrite::NewTable {
            sql: Some(sql),
            rowid: *rowid,
            ..sqlitewrite::NewTable::new(name, &[], key, rows.clone())
        })
        .collect();
    sqlitewrite::write(&tables)
}

/// A table of ours, as the file's databases declare them.
pub(super) fn ours<'a>(name: &'a str, columns: &str, key: &'a [usize], rows: Vec<Vec<Cell>>) -> TableSpec<'a> {
    (name, format!("CREATE TABLE \"{name}\" ({columns})"), key, None, rows)
}

/// A scene's database: its record, layers and drawings, `more` rows of `meta_i` and other tables.
pub(super) fn scene_database(
    record: &Value,
    layers: Vec<Vec<Cell>>,
    drawings: Vec<Vec<Cell>>,
    more: Vec<Vec<Cell>>,
    other: Vec<TableSpec>,
) -> Vec<u8> {
    let id = record["id"].as_str().unwrap();
    let mut meta = vec![vec![t("v"), Cell::Int(1)]];
    meta.extend(more);
    let mut tables = vec![
        ours("meta_i", "\"key\" TEXT NOT NULL, \"value\" INTEGER NOT NULL, PRIMARY KEY (\"key\")", &[0], meta),
        ours(
            "animationClip",
            "\"id\" TEXT PRIMARY KEY NOT NULL, \"data\" BLOB NOT NULL",
            &[0],
            vec![vec![t(id), b(record)]],
        ),
        ours(
            "layers",
            "\"id\" TEXT PRIMARY KEY NOT NULL, \"type\" INTEGER NOT NULL, \"data\" BLOB NOT NULL",
            &[0],
            layers,
        ),
        ours("drawings", "\"id\" TEXT PRIMARY KEY NOT NULL, \"data\" BLOB NOT NULL", &[0], drawings),
    ];
    tables.extend(other);
    database(tables)
}

/// A project in the database form holding what our model doesn't: a group, a symbol, a text, a
/// camera, a transform the rows hang from, a sound row, keyframes past the first, a drawing from a
/// newer version, a layer nothing lists, rows that aren't JSON, keys we don't use, rows and tables
/// we don't read, a scene we can't read, symbols' own scenes (one in the older form), sound, video
/// and other files, an empty folder, and journals left beside databases.
pub(crate) fn rich_project() -> HashMap<String, Vec<u8>> {
    let date = "2025-01-02T03:04:05Z";
    let key = |f: i64, v: Value| json!({"v": 1, "f": f, "vl": v, "e": {"md": 2, "tp": 0}});
    let channel = |v: Value| json!({"v": 1, "k": [key(0, v)]});
    let base = |id: &str, name: &str, drawing: Option<&str>| {
        json!({"V": 3, "Id": id, "Na": name, "Vi": true, "Lo": false, "DI": drawing,
               "MD": {"v": 1, "cl": false, "hM": false, "iv": false}, "LD": date})
    };
    let merge = |mut a: Value, b: Value| {
        a.as_object_mut().unwrap().extend(b.as_object().unwrap().clone());
        a
    };
    let row = |id: &str, name: &str, drawings: &[&str], more: Value| {
        let own =
            json!({"v": 3, "iA": false, "mu": false, "op": 1, "bM": 200, "oS": false, "aL": false, "dr": drawings});
        merge(merge(base(id, name, None), own), more)
    };
    let pixel = |id: &str, drawing: &str, more: Value| {
        let own = json!({"v": 4, "op": channel(json!(1)), "bM": 0, "aL": false, "lMD": date});
        merge(merge(base(id, "Paint", Some(drawing)), own), more)
    };
    let drawing = |id: &str, row: &str, s: u32, e: u32, ly: &[&str]| json!({"v": 3, "id": id, "l": row, "s": s, "e": e, "ly": ly, "lMD": date});
    let background =
        |id: &str, co: Value| merge(base(id, "Background", None), json!({"v": 2, "co": co, "if": false, "iS": false}));
    let clip = |id: &str, name: &str, order: &[&str], more: Value| {
        let own = json!({"v": 5, "lMD": date, "id": id, "na": name, "cD": "2025-01-01T00:00:00Z",
            "re": {"w": 64, "h": 48}, "fr": 12, "tH": {"v": 1, "r": [], "c": []}, "cL": null, "lO": order,
            "tF": 1, "ma": []});
        merge(own, more)
    };
    let layer = |id: &str, kind: i64, json: &Value| vec![t(id), Cell::Int(kind), b(json)];
    let drawn = |json: &Value| vec![t(json["id"].as_str().unwrap()), b(json)];
    let picture = |w: u16, h: u16, bgra: [u8; 4]| {
        let pixels = bgra.repeat(usize::from(w) * usize::from(h));
        texture::encode(&texture::Texture { width: w, height: h, pixels }).unwrap()
    };
    // the first scene; its paint layer moves its picture 5 right and 2 up, then on along keyframes
    let moved = |a: f64, b: f64| json!({"v": 1, "k": [key(0, json!({"v": 1, "vl": a, "i": 0, "o": 0})), key(5, json!({"v": 1, "vl": b, "i": 0, "o": 0}))]});
    let tf = json!({"v": 1, "pX": moved(25.0, 30.0), "pY": moved(13.0, 13.0), "r": channel(json!(0)),
        "sX": channel(json!(1)), "sY": channel(json!(1)), "pi": [20, 15], "aU": true});
    let paper =
        json!({"v": 1, "k": [key(0, json!({"r": 1, "g": 1, "b": 1})), key(10, json!({"r": 1, "g": 0, "b": 0}))]});
    let fading = json!({"v": 1, "k": [key(0, json!(0.75)), key(3, json!(0.25))]});
    let symbol_layer = json!({"v": 1, "cl": {"v": 1, "id": "CLP-SYM"}, "op": channel(json!(1)), "bM": 0,
        "t": channel(json!(1)), "oFR": false, "mu": false});
    let sound =
        json!({"v": 1, "vC": null, "aC": {"v": 1, "id": "AUD-1", "fT": "wav"}, "vo": channel(json!(1)), "sO": 0});
    let layers = vec![
        layer("BG1", 11, &merge(background("BG1", paper), json!({"zB": 2}))),
        layer(
            "G1",
            5,
            &merge(base("G1", "Group", None), json!({"v": 2, "op": channel(json!(0.5)), "bM": 200, "ch": ["ROW-A"]})),
        ),
        layer("ROW-A", 10, &row("ROW-A", "Body", &["DRW-1", "DRW-NEW", "DRW-2"], json!({"op": 0.8, "zR": 1}))),
        layer("PIX-1", 0, &pixel("PIX-1", "DRW-1", json!({"op": fading, "tf": tf, "zP": [1]}))),
        layer("TXT-1", 12, &merge(base("TXT-1", "Words", Some("DRW-1")), json!({"v": 3, "t": "Hello"}))),
        layer("PIX-K", 0, &pixel("PIX-K", "DRW-NEW", json!({}))),
        layer("PIX-2", 0, &pixel("PIX-2", "DRW-2", json!({}))),
        layer("SYM-L", 4, &merge(base("SYM-L", "Rock", None), symbol_layer)),
        layer("ROW-B", 10, &row("ROW-B", "Top", &["DRW-3"], json!({}))),
        layer("CAM-1", 6, &merge(base("CAM-1", "Camera", None), json!({"v": 1, "re": {"w": 64, "h": 48}}))),
        layer("TRF-1", 8, &merge(base("TRF-1", "Move", None), json!({"v": 1, "bo": {"o": [0, 0], "s": [64, 48]}}))),
        layer("SND-1", 10, &row("SND-1", "Audio", &["DRW-S"], json!({"iA": true}))),
        layer("AUD-L", 9, &merge(base("AUD-L", "Sound", Some("DRW-S")), sound)),
        layer("ORF-1", 3, &merge(base("ORF-1", "Path", Some("DRW-2")), json!({"v": 2}))),
        vec![t("BAD-1"), Cell::Int(3), Cell::Blob(vec![0xFF, 0x00])],
    ];
    let drawings = vec![
        drawn(&merge(drawing("DRW-1", "ROW-A", 1, 3, &["PIX-1", "TXT-1"]), json!({"zD": "x"}))),
        drawn(&json!({"v": 9, "id": "DRW-NEW", "l": "ROW-A", "s": 4, "e": 4, "ly": ["PIX-K"], "zN": true})),
        drawn(&drawing("DRW-2", "ROW-A", 5, 6, &["PIX-2"])),
        drawn(&drawing("DRW-3", "ROW-B", 1, 2, &[])),
        drawn(&drawing("DRW-S", "SND-1", 1, 9, &["AUD-L"])),
        vec![t("BAD-D"), Cell::Blob(b"not json".to_vec())],
    ];
    let first = clip(
        "SCN-1",
        "Opening",
        &["SND-1", "BG1", "G1", "SYM-L", "ROW-B", "CAM-1", "TRF-1"],
        // a camera layer the scene doesn't name as its camera: kept as it is (see the camera tests)
        json!({"cL": null, "tH": {"v": 1, "r": ["TRF-1"], "c": ["TRF-1", ["ROW-A", "ROW-B"]]},
               "ma": [{"v": 1, "s": 1, "e": 2, "cm": "hi", "cl": 0, "l": false}], "zC": true}),
    );
    let extra =
        ours("extra", "\"k\" TEXT PRIMARY KEY NOT NULL, \"v\" BLOB", &[0], vec![vec![t("a"), Cell::Blob(vec![1, 2])]]);
    let scene1 = scene_database(&first, layers, drawings, vec![vec![t("w"), Cell::Int(3)]], vec![extra]);
    // the second scene: a drawing whose layers are in a group, half there
    let inked = json!({"v": 2, "op": channel(json!(0.5)), "bM": 200, "ch": ["PIX-4", "TXT-C"]});
    let scene2 = scene_database(
        &clip("SCN-2", "Close-up", &["BG2", "ROW-C"], json!({})),
        vec![
            layer("BG2", 11, &background("BG2", channel(json!({"r": 0.2, "g": 0.4, "b": 0.6})))),
            layer("ROW-C", 10, &row("ROW-C", "Layer 1", &["DRW-4"], json!({}))),
            layer("GRP-C", 5, &merge(base("GRP-C", "Inked", Some("DRW-4")), inked)),
            layer("PIX-4", 0, &pixel("PIX-4", "DRW-4", json!({}))),
            layer("TXT-C", 12, &merge(base("TXT-C", "Caption", Some("DRW-4")), json!({"v": 3, "t": "Hi"}))),
        ],
        vec![drawn(&drawing("DRW-4", "ROW-C", 1, 1, &["GRP-C"]))],
        Vec::new(),
        Vec::new(),
    );
    // a symbol's own scene, and one in the older form
    let symbol = scene_database(
        &clip("CLP-SYM", "Rock", &["BGS", "ROW-S"], json!({"re": {"w": 16, "h": 16}})),
        vec![
            layer("BGS", 11, &background("BGS", channel(json!({"r": 1, "g": 1, "b": 1})))),
            layer("ROW-S", 10, &row("ROW-S", "Layer 1", &["DRW-SS"], json!({}))),
            layer("PIX-S", 0, &pixel("PIX-S", "DRW-SS", json!({}))),
        ],
        vec![drawn(&drawing("DRW-SS", "ROW-S", 1, 1, &["PIX-S"]))],
        Vec::new(),
        Vec::new(),
    );
    let old = json!({"v": 3, "id": "CLP-OLD", "na": "Old", "re": {"w": 8, "h": 8}, "fr": 24, "tF": 1,
        "cD": "2022-03-29T20:20:02Z", "lMD": "2022-04-09T12:16:38Z", "tH": {"v": 1, "r": [], "c": []}, "cL": null,
        "lO": ["BGO"], "ly": [{"v": 1, "t": 11, "l": background("BGO", channel(json!({"r": 1, "g": 1, "b": 1})))}],
        "dr": []});
    // the project
    let me = json!({"v": 1, "id": RICH, "na": "Rich", "re": {"w": 64, "h": 48}, "fr": 12, "cD": "2025-01-01T00:00:00Z",
        "oD": "2025-01-03T00:00:00Z", "tC": "SCN-1", "mO": 7, "zK": {"a": [1, 2]}});
    let ramp = json!([0.5, 0.4, 0.3, 0.2, 0.1]);
    let onion = json!({"v": 3, "b": 2, "a": 2, "bC": {"r": 1, "g": 0, "b": 0}, "aC": {"r": 0, "g": 0, "b": 1},
        "m": 0, "o": 0, "t": 0, "bO": ramp, "aO": ramp, "pE": true});
    let per_scene = json!(["SCN-1", {"v": 2, "dWf": 0, "dDD": 1, "nDS": 0, "oSE": true,
            "lo": {"v": 1, "s": 1, "e": null, "en": false, "md": 0}, "tM": 0, "sFW": 30, "cTH": null},
        "SCN-2", {"v": 2, "dWf": 1, "dDD": 2, "nDS": 1, "oSE": false,
            "lo": {"v": 1, "s": 1, "e": null, "en": true, "md": 1}, "tM": 1, "sFW": 40, "cTH": 120}]);
    let es = json!({"v": 6, "cF": 2, "sC": "SCN-1", "sAL": "ROW-A", "sCL": "PIX-1", "sD": "DRW-1", "sE": null,
        "ssAL": [], "ssCL": [], "ssAD": [], "ssEF": [], "sCG": [], "sKI": [], "hC": [], "eC": [], "sPC": [],
        "oS": onion, "eE": true, "mT": true, "pCS": per_scene,
        "exS": {"v": 1, "re": {"w": 64, "h": 48}, "cI": "CLP-SYM", "iA": true, "iT": false, "vC": 0},
        "hP": ["ROW-A", ["property.opacity"], "ROW-B", [], "SND-1", []], "cAG": ["G1"], "zE": 5});
    let others = json!({"v": 1, "dRI": [], "txD": ["TEX-OLD"], "tSD": [], "anD": [], "viD": [], "auD": []});
    let shared = |owner: &str, kind: i64, tex: &str, (w, h): (i64, i64), (x, y): (i64, i64)| {
        let n = Cell::Int;
        vec![t(owner), n(kind), t(tex), n(w), n(h), n(x), n(y), n(w), n(h)]
    };
    let ids = |list: &[&str]| list.iter().map(|id| vec![t(id)]).collect::<Vec<_>>();
    let id = "\"id\" TEXT PRIMARY KEY NOT NULL";
    let owner = "\"ownerId\" TEXT NOT NULL, \"ownerType\" INTEGER NOT NULL, \"textureId\" TEXT NOT NULL";
    let data = database(vec![
        ours(
            "meta_i",
            "\"key\" TEXT PRIMARY KEY NOT NULL, \"value\" INTEGER NOT NULL",
            &[0],
            vec![vec![t("v"), Cell::Int(1)], vec![t("sv"), Cell::Int(2)], vec![t("x9"), Cell::Int(42)]],
        ),
        ours(
            "meta_d",
            "\"key\" TEXT PRIMARY KEY NOT NULL, \"value\" BLOB NOT NULL",
            &[0],
            vec![
                vec![t("me"), b(&me)],
                vec![t("eS"), b(&es)],
                vec![t("oR"), b(&others)],
                vec![t("gS"), b(&json!({"gE": true, "gT": 1}))],
                vec![t("zz"), Cell::Blob(vec![1, 2, 3])],
            ],
        ),
        ours(
            "scenes",
            &format!("{id}, \"index\" INTEGER NOT NULL"),
            &[0],
            vec![vec![t("SCN-1"), Cell::Int(0)], vec![t("SCN-NEW"), Cell::Int(1)], vec![t("SCN-2"), Cell::Int(2)]],
        ),
        ours("res_anim_clips", id, &[0], ids(&["SCN-1", "SCN-NEW", "SCN-2", "CLP-SYM", "CLP-OLD"])),
        ours("res_video_clips", id, &[0], ids(&["VID-1"])),
        ours(
            "res_audio_clips",
            &format!("{id}, \"fileType\" INTEGER NOT NULL"),
            &[0],
            vec![vec![t("AUD-1"), t("wav")]],
        ),
        ours(
            "res_shared_textures",
            &format!(
                "{owner}, \"width\" INTEGER NOT NULL, \"height\" INTEGER NOT NULL, \"x\" INTEGER NOT NULL, \
                 \"y\" INTEGER NOT NULL, \"w\" INTEGER NOT NULL, \"h\" INTEGER NOT NULL, PRIMARY KEY (\"ownerId\", \"ownerType\")"
            ),
            &[0, 1],
            vec![
                shared("PIX-1", 1, "TEX-1", (4, 2), (10, 20)),
                shared("PIX-K", 1, "TEX-K", (2, 2), (1, 1)),
                shared("PIX-2", 1, "TEX-2", (2, 2), (0, 0)),
                shared("PIX-4", 1, "TEX-4", (3, 3), (5, 5)),
                shared("PIX-S", 1, "TEX-S", (2, 2), (0, 0)),
                shared("CLIPBOARD", 0, "TEX-C", (1, 1), (0, 0)),
            ],
        ),
        ours(
            "res_shared_owners",
            &format!("{owner}, \"index\" INTEGER NOT NULL, PRIMARY KEY (\"ownerId\", \"ownerType\")"),
            &[0, 1],
            vec![vec![t("PIX-2"), Cell::Int(1), t("TEX-2"), Cell::Int(0)]],
        ),
        (
            "folders",
            super::kept::FOLDERS_SQL.to_owned(),
            &[0],
            None,
            vec![
                // as the app writes it: holding the symbol's clip, the video, the other folder and
                // an id naming nothing
                vec![
                    t("F-1"),
                    t("Walks"),
                    t("2025-11-13 10:00:00.250"),
                    Cell::Blob(br#"["CLP-SYM","VID-1","F-2","GONE-1"]"#.to_vec()),
                    Cell::Blob(br#"{"cD":"2025-11-13T09:00:00Z"}"#.to_vec()),
                ],
                // made by hand: the date a number, the list text, no date it was made
                vec![t("F-2"), t("Runs"), Cell::Int(1_763_028_000), t("[]"), Cell::Null],
            ],
        ),
        (
            "notes",
            "CREATE TABLE notes (n INTEGER PRIMARY KEY, t TEXT UNIQUE)".to_owned(),
            &[],
            Some(0),
            vec![vec![Cell::Int(3), t("three")], vec![Cell::Int(9), t("nine")]],
        ),
    ]);
    // the four-by-two picture of the older project's paint layer
    let bgra: Vec<u8> = [[0, 0, 255, 255], [0, 255, 0, 255], [255, 0, 0, 255], [255, 255, 255, 255]]
        .into_iter()
        .chain([[64, 64, 64, 128]; 4])
        .flatten()
        .collect();
    let paint = texture::encode(&texture::Texture { width: 4, height: 2, pixels: bgra }).unwrap();
    let json_file = |v: Value| serde_json::to_vec(&v).unwrap();
    let mut files: HashMap<String, Vec<u8>> = [
        ("data", data),
        ("data-journal", b"stale".to_vec()),
        ("Animations/SCN-1.tsanim", scene1),
        ("Animations/SCN-1.tsanim-journal", b"stale".to_vec()),
        ("Animations/SCN-2.tsanim", scene2),
        ("Animations/SCN-NEW.tsanim", json_file(json!({"v": 9, "id": "SCN-NEW", "lO": []}))),
        ("Animations/CLP-SYM.tsanim", symbol),
        ("Animations/CLP-OLD.tsanim", json_file(old)),
        ("Textures/TEX-1", paint),
        ("Textures/TEX-K", picture(2, 2, [0, 200, 0, 255])),
        ("Textures/TEX-2", picture(2, 2, [200, 0, 0, 255])),
        ("Textures/TEX-4", picture(3, 3, [0, 0, 200, 255])),
        ("Textures/TEX-S", picture(2, 2, [255, 255, 255, 255])),
        ("Textures/TEX-C", picture(1, 1, [1, 2, 3, 255])),
        ("Textures/TEX-ORPHAN", b"not a picture".to_vec()),
        ("Thumbnails/SCN-1.png", b"first scene's thumbnail".to_vec()),
        ("Thumbnails/SCN-2.png", b"second scene's thumbnail".to_vec()),
        ("Thumbnails/CLP-SYM.png", b"symbol's thumbnail".to_vec()),
        (
            "Audio/AUD-1",
            json_file(json!({"v": 1, "id": "AUD-1", "na": "Beat", "fT": "wav", "cC": 2, "sR": 44100, "du": 1})),
        ),
        ("Audio/AUD-1.wav", b"RIFF sound".to_vec()),
        ("Videos/VID-1", json_file(json!({"v": 1, "id": "VID-1", "na": "Clip"}))),
        ("Videos/VID-1.mov", b"moov video".to_vec()),
        ("Extra/notes.txt", b"anything else".to_vec()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    files.insert("Empty/".into(), Vec::new());
    files
}

/// The project file holding `files` in folder [`RICH`] (keys ending in `/` are folders).
pub(crate) fn pack(files: &HashMap<String, Vec<u8>>) -> Vec<u8> {
    let mut zip = ZipWriter::new(NOW);
    zip.folder(RICH);
    let mut paths: Vec<&String> = files.keys().collect();
    paths.sort();
    for path in paths {
        match path.strip_suffix('/') {
            Some(dir) => zip.folder(&format!("{RICH}/{dir}")),
            None => zip.file(&format!("{RICH}/{path}"), &files[path]),
        }
    }
    zip.finish()
}

/// Rows in an order of their own, to compare tables whatever their rows' order.
fn sorted(rows: &[Vec<Cell>]) -> Vec<String> {
    let mut out: Vec<String> = rows.iter().map(|r| format!("{r:?}")).collect();
    out.sort();
    out
}

#[test]
fn everything_a_file_holds_comes_back_as_it_was() {
    let files = rich_project();
    let opened = read(&pack(&files)).unwrap();
    let p = &opened.project;
    // what it shows: two scenes; the rows of the first, one inside a group
    assert_eq!(p.scenes.len(), 2);
    let rows: Vec<(&str, f32, usize)> =
        p.scenes[0].layers.iter().map(|r| (r.name.as_str(), r.opacity, r.depth)).collect();
    assert_eq!(rows, [("Move", 1.0, 0), ("Top", 1.0, 0), ("Group", 0.5, 0), ("Body", 0.8, 1), ("Audio", 1.0, 0)]);
    let skipped: HashMap<&str, usize> = opened.skipped.iter().map(|(k, n)| (k.as_str(), *n)).collect();
    assert!(!skipped.contains_key("transform layer"));
    for what in ["symbol layer", "camera", "drawing from a newer version"] {
        assert_eq!(skipped.get(what), Some(&1), "{what}");
    }
    assert_eq!(skipped.get("video layer"), Some(&2));
    assert!(!skipped.keys().any(|k| k.contains("group")));
    assert_eq!(skipped.get("scene from a newer version"), Some(&1));
    // written as it is, every part of the file is back
    let bytes = write(p, &opened.state, NOW).unwrap();
    let (folder, written) = unpack(&bytes);
    assert_eq!(folder, RICH);
    let names: Vec<String> = ZipReader::new(&bytes).unwrap().names().map(str::to_owned).collect();
    assert!(names.contains(&format!("{RICH}/Empty/")), "{names:?}");
    // the files we don't read, byte for byte (the unchanged scenes' thumbnails among them); the
    // journals of databases written anew gone
    let rebuilt = [
        "data",
        "Animations/SCN-1.tsanim",
        "Animations/SCN-2.tsanim",
        "Animations/CLP-SYM.tsanim",
        "Animations/CLP-OLD.tsanim",
    ];
    for (path, data) in &files {
        if rebuilt.contains(&path.as_str()) || path.ends_with('/') || path.ends_with("-journal") {
            continue;
        }
        assert_eq!(written.get(path), Some(data), "{path}");
    }
    assert!(!written.contains_key("data-journal") && !written.contains_key("Animations/SCN-1.tsanim-journal"));
    // the scenes and the symbol's clip: every record, row and table as it was, the rows that
    // aren't JSON too
    assert_eq!((p.symbols.len(), p.symbols[0].clip.name.as_str(), p.symbols[0].width), (2, "Rock", 16));
    for scene in ["Animations/SCN-1.tsanim", "Animations/SCN-2.tsanim", "Animations/CLP-SYM.tsanim"] {
        let (before, after) = (records(&files[scene]), records(&written[scene]));
        assert_eq!(after.clip, before.clip, "{scene}");
        assert_eq!(after.layers, before.layers, "{scene}");
        assert_eq!(after.drawings, before.drawings, "{scene}");
        let (before, after) = (tables(&files[scene]), tables(&written[scene]));
        assert_eq!(after.len(), before.len(), "{scene}");
        for (name, rows) in &before {
            assert_eq!(sorted(&after[name]), sorted(rows), "{scene} {name}");
        }
    }
    // the symbol's scene of the older form: in the database form, its JSON the same
    let old: Value = serde_json::from_slice(&files["Animations/CLP-OLD.tsanim"]).unwrap();
    let converted = records(&written["Animations/CLP-OLD.tsanim"]);
    assert_eq!(converted.layers["BGO"], (11, old["ly"][0]["l"].clone()));
    let mut record = old.clone();
    for key in ["ly", "dr"] {
        record.as_object_mut().unwrap().remove(key);
    }
    record["v"] = json!(5);
    record["ma"] = json!([]);
    assert_eq!(converted.clip, record);
    // the project's database: every row as it was but the date the project was last opened
    let (before, after) = (tables(&files["data"]), tables(&written["data"]));
    assert_eq!(after.len(), before.len());
    for (name, rows) in &before {
        if name != "meta_d" && name != "folders" {
            assert_eq!(sorted(&after[name]), sorted(rows), "{name}");
        }
    }
    // the Library's folders: read into the project, written back in the app's own form (the id
    // naming nothing dropped; the hand-made row's date, list and date made rewritten)
    let walks = p.folders.iter().find(|f| f.name == "Walks").unwrap();
    let runs = p.folders.iter().find(|f| f.name == "Runs").unwrap();
    assert_eq!(
        walks.children,
        [
            crate::folders::FolderItem::Clip(p.symbols[0].clip.id),
            crate::folders::FolderItem::Kept("VID-1".into()),
            crate::folders::FolderItem::Folder(runs.id)
        ]
    );
    assert_eq!(
        (walks.modified, walks.created, runs.modified, runs.created),
        (1_763_028_000_250, 1_763_024_400, 1_763_028_000_000, 1_763_028_000)
    );
    let blob = |b: &[u8]| Cell::Blob(b.to_vec());
    assert_eq!(
        sorted(&after["folders"]),
        sorted(&[
            vec![
                t("F-1"),
                t("Walks"),
                t("2025-11-13 10:00:00.250"),
                blob(br#"["CLP-SYM","VID-1","F-2"]"#),
                blob(br#"{"cD":"2025-11-13T09:00:00Z"}"#),
            ],
            vec![
                t("F-2"),
                t("Runs"),
                t("2025-11-13 10:00:00.000"),
                blob(b"[]"),
                blob(br#"{"cD":"2025-11-13T10:00:00Z"}"#),
            ],
        ])
    );
    let not_me = |db: &HashMap<String, Vec<Vec<Cell>>>| {
        sorted(&db["meta_d"].iter().filter(|r| r[0] != t("me")).cloned().collect::<Vec<_>>())
    };
    assert_eq!(not_me(&after), not_me(&before));
    let mut me = meta(&before, "me");
    me["oD"] = json!(super::json::date(NOW));
    assert_eq!(meta(&after, "me"), me);
    // a table kept with its statement; one whose statement needs more than a plain key, with its
    // columns alone
    let statement =
        |db: &[u8], name: &str| sqlite::open(db).unwrap().tables().into_iter().find(|(n, _)| n == name).unwrap().1;
    assert_eq!(statement(&written["data"], "folders"), super::kept::FOLDERS_SQL);
    assert_eq!(statement(&written["data"], "notes"), "CREATE TABLE \"notes\" (\"n\" INTEGER, \"t\" TEXT)");
    // read again, the same; and written again, the same file
    let again = read(&bytes).unwrap();
    assert_eq!(again.skipped, opened.skipped);
    assert_eq!(shape(&again.project), shape(p));
    assert_eq!(pictures(&again.project), pictures(p));
    assert_eq!(again.state, opened.state);
    assert!(write(&again.project, &again.state, NOW).unwrap() == bytes, "written again, the file changed");
}

#[test]
fn edits_keep_the_parts_they_leave_alone_and_take_those_of_what_they_delete() {
    let files = rich_project();
    let opened = read(&pack(&files)).unwrap();
    let mut p = opened.project.clone();
    let mut state = opened.state.clone();
    {
        let scene = &mut p.scenes[0];
        // the transform layer on top read as a row; the row under it deleted, with its drawing
        assert_eq!((scene.layers[0].name.as_str(), scene.layers[0].is_transform_layer()), ("Move", true));
        assert_eq!(scene.layers[1].name, "Top");
        scene.layers.remove(1);
        // the row in the group renamed; its second drawing deleted, its first painted on
        assert!(scene.layers[1].is_group());
        let body = &mut scene.layers[2];
        body.name = "Torso".into();
        assert_eq!(body.drawings.len(), 2);
        body.drawings.remove(1);
        body.drawings[0].layers[0].pixels.paste(40, 30, 3, 3, &[255; 36]);
    }
    // a row added on top; the second scene's paper changed; the onion skin turned off
    let added = p.new_animation_layer("New");
    let added_uuid = p.file.uuid(Kind::Object, added.id);
    p.scenes[0].layers.insert(0, added);
    p.scenes[1].background = Rgba::new(0.5, 0.5, 0.5, 1.0);
    assert!(state.onion_enabled);
    state.onion_enabled = false;
    let bytes = write(&p, &state, NOW).unwrap();
    let (_, written) = unpack(&bytes);
    let (before, after) = (records(&files["Animations/SCN-1.tsanim"]), records(&written["Animations/SCN-1.tsanim"]));
    // what the edits leave alone, as it was
    for id in ["BG1", "G1", "TXT-1", "PIX-K", "SYM-L", "CAM-1", "TRF-1", "SND-1", "AUD-L"] {
        assert_eq!(after.layers.get(id), before.layers.get(id), "{id}");
    }
    for id in ["DRW-NEW", "DRW-S"] {
        assert_eq!(after.drawings.get(id), before.drawings.get(id), "{id}");
    }
    // what went with what was deleted
    for id in ["ROW-B", "PIX-2", "ORF-1"] {
        assert!(!after.layers.contains_key(id), "{id}");
    }
    for id in ["DRW-2", "DRW-3"] {
        assert!(!after.drawings.contains_key(id), "{id}");
    }
    // the renamed row: its keys we don't use and its own opacity kept, the kept drawing listed
    let body = &after.layers["ROW-A"].1;
    assert_eq!((&body["Na"], &body["zR"], &body["op"]), (&json!("Torso"), &json!(1), &json!(0.8)));
    assert_eq!(body["LD"], json!(super::json::date(NOW)));
    assert_eq!(body["dr"], json!(["DRW-1", "DRW-NEW"]));
    // the painted layer: its placement, keyframes and other keys as they were
    let (paint, was) = (&after.layers["PIX-1"].1, &before.layers["PIX-1"].1);
    assert_eq!((&paint["tf"], &paint["op"], &paint["zP"]), (&was["tf"], &was["op"], &json!([1])));
    assert_eq!(paint["lMD"], json!(super::json::date(NOW)));
    let drawing = &after.drawings["DRW-1"];
    assert_eq!((&drawing["ly"], &drawing["zD"]), (&json!(["PIX-1", "TXT-1"]), &json!("x")));
    assert_eq!(drawing["lMD"], before.drawings["DRW-1"]["lMD"]);
    // the scene's order: the deleted row out, the new one on top, the others in their places
    assert_eq!(after.clip["lO"], json!(["SND-1", "BG1", "G1", "SYM-L", "CAM-1", "TRF-1", added_uuid]));
    assert_eq!(after.clip["tH"], json!({"v": 1, "r": ["TRF-1"], "c": ["TRF-1", ["ROW-A"]]}));
    assert_eq!(
        (&after.clip["ma"], &after.clip["zC"], &after.clip["cL"]),
        (&before.clip["ma"], &json!(true), &Value::Null)
    );
    assert_eq!(after.clip["lMD"], json!(super::json::date(NOW)));
    let scene = tables(&written["Animations/SCN-1.tsanim"]);
    assert!(scene["layers"].iter().any(|r| r[0] == t("BAD-1")) && scene["drawings"].iter().any(|r| r[0] == t("BAD-D")));
    assert_eq!(scene["extra"], vec![vec![t("a"), Cell::Blob(vec![1, 2])]]);
    // the second scene's paper: its colour, the rest as it was
    let paper = &records(&written["Animations/SCN-2.tsanim"]).layers["BG2"].1;
    let paper_was = &records(&files["Animations/SCN-2.tsanim"]).layers["BG2"].1;
    assert_eq!(paper["co"]["k"][0]["vl"], json!({"r": 0.5, "g": 0.5, "b": 0.5}));
    assert_eq!(
        (&paper["if"], &paper["Na"], &paper["co"]["k"][0]["e"]),
        (&paper_was["if"], &paper_was["Na"], &paper_was["co"]["k"][0]["e"])
    );
    // the project: the deleted drawing's picture and owner list gone, the kept parts' pictures here
    let data = tables(&written["data"]);
    let owners: Vec<&str> = data["res_shared_textures"].iter().map(|r| r[0].as_text().unwrap()).collect();
    for owner in ["PIX-1", "PIX-K", "PIX-4", "PIX-S", "CLIPBOARD"] {
        assert!(owners.contains(&owner), "{owner}");
    }
    assert!(!owners.contains(&"PIX-2") && data["res_shared_owners"].is_empty());
    assert!(!written.contains_key("Textures/TEX-2"));
    for path in ["Textures/TEX-K", "Textures/TEX-4", "Textures/TEX-S", "Textures/TEX-C", "Textures/TEX-ORPHAN"] {
        assert_eq!(written[path], files[path], "{path}");
    }
    for path in ["Audio/AUD-1.wav", "Videos/VID-1.mov", "Animations/SCN-NEW.tsanim", "Extra/notes.txt"] {
        assert_eq!(written[path], files[path], "{path}");
    }
    let symbol = "Animations/CLP-SYM.tsanim";
    let (before, after) = (records(&files[symbol]), records(&written[symbol]));
    assert_eq!((after.clip, after.layers, after.drawings), (before.clip, before.layers, before.drawings));
    assert_ne!(written["Textures/TEX-1"], files["Textures/TEX-1"]);
    assert_ne!(written["Thumbnails/SCN-1.png"], files["Thumbnails/SCN-1.png"]);
    // the editor's state: the deleted row out of its lists, the onion skin in the scene's own part
    let (es, es_was) = (meta(&data, "eS"), meta(&tables(&files["data"]), "eS"));
    assert_eq!(es["hP"], json!(["ROW-A", ["property.opacity"], "SND-1", []]));
    assert_eq!((&es["pCS"][1]["oSE"], &es["pCS"][1]["dDD"]), (&json!(false), &json!(1)));
    assert_eq!(es["pCS"][3], es_was["pCS"][3]);
    assert_eq!((&es["zE"], &es["oS"], &es["exS"]), (&json!(5), &es_was["oS"], &es_was["exS"]));
    // read back: the edits show, and what isn't shown is still there
    let back = read(&bytes).unwrap();
    let rows: Vec<&str> = back.project.scenes[0].layers.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(rows, ["New", "Move", "Group", "Torso", "Audio"]);
    let painted = |p: &Project| p.scenes[0].layers[3].drawings[0].layers[0].pixels.clone();
    assert_eq!(painted(&back.project), painted(&p));
    assert_eq!(back.project.scenes[1].background, Rgba::new(0.5, 0.5, 0.5, 1.0));
    assert!(!back.state.onion_enabled);
    assert!(back.skipped.iter().any(|(k, _)| k == "symbol layer"));
}

#[test]
fn clean_up_leaves_out_the_kept_files_nothing_names() {
    let mut files = rich_project();
    // files of a deleted sound, video and clip left in the folder (nothing lists them)
    for path in ["Audio/AUD-GONE", "Audio/AUD-GONE.wav", "Videos/VID-GONE", "Videos/VID-GONE.mov"] {
        files.insert(path.into(), b"left over".to_vec());
    }
    files.insert("Animations/CLP-GONE.tsanim".into(), b"a clip nothing lists".to_vec());
    files.insert("Thumbnails/CLP-GONE.png".into(), b"its thumbnail".to_vec());
    files.insert("Textures/Deeper/TEX-X".into(), b"a folder of its own".to_vec());
    let opened = read(&pack(&files)).unwrap();
    let (p, state) = (&opened.project, &opened.state);
    let plain = write(p, state, NOW).unwrap();
    let (cleaned, dropped) = write_cleaned(p, state, NOW).unwrap();
    let mut dropped = dropped;
    dropped.sort();
    assert_eq!(
        dropped,
        [
            "Animations/CLP-GONE.tsanim",
            "Audio/AUD-GONE",
            "Audio/AUD-GONE.wav",
            "Textures/TEX-ORPHAN",
            "Thumbnails/CLP-GONE.png",
            "Videos/VID-GONE",
            "Videos/VID-GONE.mov",
        ]
    );
    let (_, kept_all) = unpack(&plain);
    let (_, kept_named) = unpack(&cleaned);
    for path in &dropped {
        assert!(kept_all.contains_key(path) && !kept_named.contains_key(path), "{path}");
    }
    // what the project names stays, and anything else
    for path in [
        "Audio/AUD-1.wav",
        "Videos/VID-1.mov",
        "Animations/SCN-NEW.tsanim",
        "Animations/CLP-SYM.tsanim",
        "Textures/TEX-K",
        "Textures/Deeper/TEX-X",
        "Extra/notes.txt",
        "Thumbnails/CLP-SYM.png",
    ] {
        assert_eq!(kept_named.get(path), kept_all.get(path), "{path}");
        assert!(kept_named.contains_key(path), "{path}");
    }
    assert!(cleaned.len() < plain.len());
    // read back, the same project; and once the files are let go, later saves leave them out too
    let back = read(&cleaned).unwrap();
    assert_eq!(shape(&back.project), shape(p));
    assert_eq!(pictures(&back.project), pictures(p));
    let mut without = p.clone();
    without.file = p.file.without_files(&dropped);
    assert_ne!(without.file, p.file, "a change to save");
    assert!(write(&without, state, NOW).unwrap() == cleaned);
    // nothing more to clean the second time
    assert!(write_cleaned(&back.project, &back.state, NOW).unwrap().1.is_empty());
    // a project never read from a file has nothing kept to leave out
    let fresh = Project::new("Fresh", 64, 48, 24);
    assert!(write_cleaned(&fresh, &EditState::default(), NOW).unwrap().1.is_empty());
}

#[test]
fn groups_are_read_as_groups_and_written_with_their_members() {
    let files = rich_project();
    let opened = read(&pack(&files)).unwrap();
    let group_was = &records(&files["Animations/SCN-2.tsanim"]).layers["GRP-C"];
    let layers = |p: &Project| p.scenes[1].layers[0].drawings[0].layers.clone();
    // the group over its layer, each with its own opacity
    let read_in = layers(&opened.project);
    let shape: Vec<(&str, usize, bool, f32)> =
        read_in.iter().map(|l| (l.name.as_str(), l.depth, l.is_group(), l.opacity)).collect();
    assert_eq!(shape, [("Inked", 0, true, 0.5), ("Paint", 1, false, 1.0)]);
    // a layer added on top of the drawing: above the group, which stays as it was
    let mut p = opened.project.clone();
    let mut top = p.new_drawing_layer("Ink");
    top.pixels.paste(1, 1, 2, 2, &[255; 16]);
    let top_uuid = p.file.uuid(Kind::Object, top.id);
    p.scenes[1].layers[0].drawings[0].layers.insert(0, top);
    let scene = records(&unpack(&write(&p, &opened.state, NOW).unwrap()).1["Animations/SCN-2.tsanim"]);
    assert_eq!(scene.drawings["DRW-4"]["ly"], json!(["GRP-C", top_uuid]));
    assert_eq!(&scene.layers["GRP-C"], group_was);
    // the group's layer replaced by a new one inside it: the group keeps its text
    let mut p = opened.project.clone();
    let mut fresh = p.new_drawing_layer("Fresh");
    fresh.depth = 1;
    let fresh_uuid = p.file.uuid(Kind::Object, fresh.id);
    p.scenes[1].layers[0].drawings[0].layers[1] = fresh;
    let scene = records(&unpack(&write(&p, &opened.state, NOW).unwrap()).1["Animations/SCN-2.tsanim"]);
    assert_eq!(scene.drawings["DRW-4"]["ly"], json!(["GRP-C"]));
    assert_eq!(scene.layers["GRP-C"].1["ch"], json!(["TXT-C", fresh_uuid]));
    assert_eq!(scene.layers[fresh_uuid.as_str()].1["PI"], json!("GRP-C"));
    assert!(!scene.layers.contains_key("PIX-4"));
    // its layer moved out on top: the group keeps its text, the layer no longer names it
    let mut p = opened.project.clone();
    let d = &mut p.scenes[1].layers[0].drawings[0];
    assert_eq!(crate::groups::move_block(&mut d.layers, 1, crate::groups::Drop::Above(0)), Some(0));
    let scene = records(&unpack(&write(&p, &opened.state, NOW).unwrap()).1["Animations/SCN-2.tsanim"]);
    assert_eq!(scene.drawings["DRW-4"]["ly"], json!(["GRP-C", "PIX-4"]));
    assert_eq!(scene.layers["GRP-C"].1["ch"], json!(["TXT-C"]));
    assert!(scene.layers["PIX-4"].1.get("PI").is_none());
    // opacities: each its own; the group's own values written over its record
    let mut p = opened.project.clone();
    {
        let d = &mut p.scenes[1].layers[0].drawings[0];
        d.layers[1].opacity = 0.25;
        d.layers[0].opacity = 0.75;
        d.layers[0].name = "Inks".into();
        d.layers[0].group = Some(crate::groups::Group { collapsed: true, ..Default::default() });
        d.layers[0].blend = Blend::Mode(crate::brush::BlendMode::Multiply);
    }
    p.scenes[0].layers[3].opacity = 0.2;
    let bytes = write(&p, &opened.state, NOW).unwrap();
    let written = unpack(&bytes).1;
    let second = records(&written["Animations/SCN-2.tsanim"]);
    assert_eq!(second.layers["PIX-4"].1["op"]["k"][0]["vl"], json!(0.25));
    let g = &second.layers["GRP-C"].1;
    let multiply = Blend::Mode(crate::brush::BlendMode::Multiply).raw();
    assert_eq!(
        (&g["op"]["k"][0]["vl"], &g["Na"], &g["co"], &g["bM"]),
        (&json!(0.75), &json!("Inks"), &json!(true), &json!(multiply))
    );
    assert_eq!(g["ch"], group_was.1["ch"]);
    let body = &records(&written["Animations/SCN-1.tsanim"]).layers["ROW-A"].1;
    assert!((body["op"].as_f64().unwrap() - 0.2).abs() < 1e-6, "{}", body["op"]);
    let back = read(&bytes).unwrap();
    let again = layers(&back.project);
    assert_eq!((again[1].opacity, again[0].opacity, again[0].is_collapsed()), (0.25, 0.75, true));
    assert_eq!(again[0].blend, Blend::Mode(crate::brush::BlendMode::Multiply));
    assert!((back.project.scenes[0].layers[3].opacity - 0.2).abs() < 1e-6);
}

#[test]
fn groups_made_here_are_written_with_their_members_and_read_back() {
    let mut p = Project::new("Groups", 16, 16, 24);
    let mut g = p.new_layer_group("Group 1");
    g.opacity = 0.5;
    let mut inner = p.new_drawing_layer("Inner");
    inner.depth = 1;
    inner.pixels.paste(1, 1, 2, 2, &[255; 16]);
    let outer = p.new_drawing_layer("Outer");
    let mut rows = p.new_row_group("Rows");
    rows.group = Some(crate::groups::Group { collapsed: true, ..Default::default() });
    let clip = &mut p.scenes[0];
    clip.layers[0].drawings[0].layers = vec![g, inner, outer];
    clip.layers[0].depth = 1;
    clip.layers.insert(0, rows);
    clip.settle_groups();
    let state = crate::projfile::EditState::default();
    let bytes = write(&p, &state, NOW).unwrap();
    let back = read(&bytes).unwrap().project;
    let clip = &back.scenes[0];
    let rows: Vec<(&str, usize, bool, bool)> =
        clip.layers.iter().map(|r| (r.name.as_str(), r.depth, r.is_group(), r.is_collapsed())).collect();
    assert_eq!(rows, [("Rows", 0, true, true), ("Layer 1", 1, false, false)]);
    let layers: Vec<(&str, usize, bool, f32)> =
        clip.layers[1].drawings[0].layers.iter().map(|l| (l.name.as_str(), l.depth, l.is_group(), l.opacity)).collect();
    assert_eq!(layers, [("Group 1", 0, true, 0.5), ("Inner", 1, false, 1.0), ("Outer", 0, false, 1.0)]);
    assert_eq!(clip.layers[1].drawings[0].layers[0].blend, Blend::PassThrough);
    assert_eq!(pictures(&back), pictures(&p));
    // the records as the app writes them: a plain opacity only when not 1, `co` only when true,
    // the members naming their group, only the top level in the drawing's list
    let scene = unpack(&bytes).1.into_iter().find(|(k, _)| k.starts_with("Animations/")).unwrap().1;
    let r = records(&scene);
    let id = |name: &str| r.layers.iter().find(|(_, (_, j))| j["Na"] == json!(name)).map(|(k, _)| k.clone()).unwrap();
    let (group, rows_group, inner, outer) = (id("Group 1"), id("Rows"), id("Inner"), id("Outer"));
    let g = &r.layers[&group].1;
    assert_eq!((&g["v"], &g["op"], g.get("co"), g.get("bM")), (&json!(2), &json!(0.5), None, None));
    assert_eq!(g["ch"], json!([inner]));
    assert!(g.get("tf").is_some() && g.get("lm").is_none() && g.get("sF").is_none());
    assert_eq!(r.layers[&rows_group].1["co"], json!(true));
    assert!(r.layers[&rows_group].1.get("op").is_none());
    assert_eq!(r.layers[&inner].1["PI"], json!(group));
    assert!(r.layers[&outer].1.get("PI").is_none());
    let drawing = r.drawings.values().next().unwrap();
    assert_eq!(drawing["ly"], json!([outer, group]));
}

#[test]
fn a_group_of_rows_shows_only_on_its_frames() {
    let mut p = Project::new("Span", 8, 8, 24);
    let mut g = p.new_row_group("Group");
    g.group = Some(crate::groups::Group { start: Some(2), end: Some(3), ..Default::default() });
    p.scenes[0].layers.insert(0, g);
    p.scenes[0].layers[1].depth = 1;
    let bytes = write(&p, &crate::projfile::EditState::default(), NOW).unwrap();
    let back = read(&bytes).unwrap().project;
    let g = &back.scenes[0].layers[0];
    assert_eq!(g.group.map(|g| (g.start, g.end)), Some((Some(2), Some(3))));
    assert!(!g.shows_on(1) && g.shows_on(2) && g.shows_on(3) && !g.shows_on(4));
}

#[test]
fn a_groups_loop_is_kept_and_changed_in_place() {
    use crate::playback::LoopMode;
    let mut p = Project::new("Loop", 8, 8, 24);
    let mut g = p.new_row_group("Group");
    g.group = Some(crate::groups::Group { end: Some(6), looping: Some(LoopMode::Boomerang), ..Default::default() });
    p.scenes[0].layers.insert(0, g);
    p.scenes[0].layers[1].depth = 1;
    let state = crate::projfile::EditState::default();
    let bytes = write(&p, &state, NOW).unwrap();
    let group_record = |bytes: &[u8]| {
        let scene = unpack(bytes).1.into_iter().find(|(k, _)| k.starts_with("Animations/")).unwrap().1;
        let r = records(&scene);
        r.layers.values().find(|(_, j)| j["Na"] == json!("Group")).map(|(_, j)| j.clone()).unwrap()
    };
    // back and forth kept as 1, the first frame left out while it has none
    let j = group_record(&bytes);
    assert_eq!((&j["lm"], j.get("sF"), &j["eF"]), (&json!(1), None, &json!(6)));
    let opened = read(&bytes).unwrap();
    assert_eq!(opened.project.scenes[0].layers[0].group.and_then(|g| g.looping), Some(LoopMode::Boomerang));
    // round and round, then no loop: patched over the record read
    let mut q = opened.project.clone();
    q.scenes[0].layers[0].group.as_mut().unwrap().looping = Some(LoopMode::Normal);
    let bytes = write(&q, &opened.state, NOW).unwrap();
    assert_eq!(group_record(&bytes)["lm"], json!(0));
    let opened = read(&bytes).unwrap();
    let mut q = opened.project.clone();
    q.scenes[0].layers[0].group.as_mut().unwrap().looping = None;
    let bytes = write(&q, &opened.state, NOW).unwrap();
    assert!(group_record(&bytes).get("lm").is_none());
    assert_eq!(read(&bytes).unwrap().project.scenes[0].layers[0].group.and_then(|g| g.looping), None);
}

#[test]
fn a_deleted_scene_takes_its_own_parts_and_leaves_the_rest() {
    let files = rich_project();
    let opened = read(&pack(&files)).unwrap();
    let mut p = opened.project.clone();
    assert_eq!(p.scenes[1].name, "Close-up");
    p.scenes.remove(1);
    let (_, written) = unpack(&write(&p, &opened.state, NOW).unwrap());
    for path in ["Animations/SCN-2.tsanim", "Thumbnails/SCN-2.png", "Textures/TEX-4"] {
        assert!(!written.contains_key(path), "{path}");
    }
    for path in ["Animations/SCN-NEW.tsanim", "Textures/TEX-S", "Thumbnails/SCN-1.png", "Thumbnails/CLP-SYM.png"] {
        assert_eq!(written[path], files[path], "{path}");
    }
    let symbol = "Animations/CLP-SYM.tsanim";
    assert_eq!(records(&written[symbol]).layers, records(&files[symbol]).layers);
    let data = tables(&written["data"]);
    let scenes: Vec<&str> = data["scenes"].iter().map(|r| r[0].as_text().unwrap()).collect();
    assert_eq!(scenes, ["SCN-1", "SCN-NEW"]);
    let clips: Vec<&str> = data["res_anim_clips"].iter().map(|r| r[0].as_text().unwrap()).collect();
    assert_eq!(clips, ["SCN-1", "SCN-NEW", "CLP-SYM", "CLP-OLD"]);
    assert!(!data["res_shared_textures"].iter().any(|r| r[0] == t("PIX-4")));
    let es = meta(&data, "eS");
    assert_eq!(es["pCS"].as_array().unwrap().len(), 2);
    assert_eq!(es["pCS"][0], "SCN-1");
    assert_eq!(meta(&data, "me")["tC"], "SCN-1");
}

/// The sample with a vector layer on top of its first drawing: a filled square and an open line.
fn vector_sample() -> (Project, EditState) {
    use crate::brush::{LineCap, LineJoin};
    use crate::geom::Vec2;
    use crate::vector::{VectorArt, VectorShape};
    let (mut p, state) = sample();
    let mut v = p.new_vector_layer("Lines");
    let square = vec![Vec2::new(20.0, 20.0), Vec2::new(60.0, 20.0), Vec2::new(60.0, 50.0), Vec2::new(20.0, 50.0)];
    let line = [Vec2::new(10.0, 70.0), Vec2::new(80.0, 60.0), Vec2::new(140.0, 75.0)];
    v.vector = Some(VectorArt {
        shapes: vec![
            VectorShape::filled(&[square], Rgba::new(0.25, 0.5, 0.75, 1.0)),
            VectorShape::stroked(&line, Rgba::BLACK, 6.0, LineCap::Round, LineJoin::Round),
        ]
        .into(),
    });
    v.redraw();
    p.scenes[0].layers[1].drawings[0].layers.insert(0, v);
    (p, state)
}

/// The records of the vector layers in a written project.
fn vector_records(bytes: &[u8]) -> Vec<Value> {
    let (_, files) = unpack(bytes);
    let mut scenes: Vec<(&String, &Vec<u8>)> = files.iter().filter(|(k, _)| k.ends_with(".tsanim")).collect();
    scenes.sort();
    scenes.iter().flat_map(|(_, v)| records(v).layers.into_values()).filter(|(k, _)| *k == 1).map(|(_, j)| j).collect()
}

/// A written project with the record of each vector layer changed by `f`.
fn with_vector_records(bytes: &[u8], f: impl Fn(&mut Value)) -> Vec<u8> {
    with_kind_records(bytes, 1, f)
}

/// The records of the layers of kind `kind` in a written project, by name.
fn kind_records(bytes: &[u8], kind: i64) -> Vec<Value> {
    let (_, files) = unpack(bytes);
    let mut out: Vec<Value> = files
        .iter()
        .filter(|(k, _)| k.ends_with(".tsanim"))
        .flat_map(|(_, v)| records(v).layers.into_values())
        .filter(|(k, _)| *k == kind)
        .map(|(_, j)| j)
        .collect();
    out.sort_by_key(|j| j["Na"].as_str().unwrap_or_default().to_owned());
    out
}

/// A written project with the record of each layer of kind `kind` changed by `f`.
fn with_kind_records(bytes: &[u8], kind: i64, f: impl Fn(&mut Value)) -> Vec<u8> {
    let (folder, mut files) = unpack(bytes);
    for (_, file) in files.iter_mut().filter(|(k, _)| k.ends_with(".tsanim")) {
        let all = tables(file);
        let clip: Value = serde_json::from_slice(all["animationClip"][0][1].as_bytes().unwrap()).unwrap();
        let layers = all["layers"]
            .iter()
            .map(|r| {
                let mut j: Value = serde_json::from_slice(r[2].as_bytes().unwrap()).unwrap();
                if r[1] == Cell::Int(kind) {
                    f(&mut j);
                }
                vec![r[0].clone(), r[1].clone(), b(&j)]
            })
            .collect();
        *file = scene_database(&clip, layers, all["drawings"].clone(), Vec::new(), Vec::new());
    }
    let mut zip = ZipWriter::new(NOW);
    zip.folder(&folder);
    let mut paths: Vec<&String> = files.keys().collect();
    paths.sort();
    for path in paths {
        zip.file(&format!("{folder}/{path}"), &files[path]);
    }
    zip.finish()
}

/// The sample with a vector group on top of its second row's drawing: a stroked open path whose
/// width, second point and fill are keyed, and a filled square with rounded corners.
fn path_sample() -> (Project, EditState) {
    use crate::easing::Easing;
    use crate::geom::Vec2;
    use crate::keyframes::{self, KeyValue};
    use crate::vector::path::{PathPoint, Subpath};
    use crate::vector::path_layer::{self, PathArt};
    use crate::vector::{Paint, VectorShape};
    let (mut p, state) = sample();
    let mut group = p.new_layer_group("Layer 9");
    group.group = Some(crate::groups::Group { collapsed: true, ..Default::default() });
    let line = PathArt {
        shape: VectorShape {
            subpaths: vec![Subpath {
                points: vec![
                    PathPoint { at: Vec2::new(10.0, 20.0), inward: None, outward: Some(Vec2::new(40.0, 0.0)) },
                    PathPoint { at: Vec2::new(120.0, 20.0), inward: Some(Vec2::new(90.0, 0.0)), outward: None },
                ],
                closed: false,
            }],
            stroke: Paint::Colour(Rgba::BLACK),
            stroke_width: 12.0,
            join: crate::brush::LineJoin::Round,
            cap: crate::brush::LineCap::Round,
            ..VectorShape::default()
        },
        end_trim: 0.75,
        ..PathArt::default()
    };
    let mut a = p.new_path_layer("Shape 1", line);
    let e = Easing::default();
    let w = a.keyframes.channel_mut(path_layer::STROKE_WIDTH, keyframes::FLOAT).unwrap();
    w.set(0, KeyValue::Float(12.0), &e);
    w.set(12, KeyValue::Float(30.0), &e);
    let cp = a.keyframes.channel_mut(&path_layer::point_channel(0, 1), keyframes::POINT).unwrap();
    let point =
        |x: f32, y: f32| KeyValue::Point { at: Vec2::new(x, y), inward: Vec2::new(-30.0, -20.0), outward: Vec2::ZERO };
    cp.set(0, point(120.0, 20.0), &e);
    cp.set(12, point(140.0, 60.0), &e);
    let fc = a.keyframes.channel_mut(path_layer::FILL, keyframes::FILL).unwrap();
    fc.set(0, KeyValue::Other(json!({"c": {"r": 1, "g": 0, "b": 0, "a": 1}})), &e);
    fc.set(12, KeyValue::Other(json!({"c": {"r": 0, "g": 0, "b": 1, "a": 1}})), &e);
    a.redraw();
    let corners = [Vec2::new(20.0, 40.0), Vec2::new(60.0, 40.0), Vec2::new(60.0, 80.0), Vec2::new(20.0, 80.0)];
    let filled = PathArt {
        shape: VectorShape {
            subpaths: vec![Subpath::polygon(&corners)],
            fill: Paint::Colour(Rgba::new(0.0, 0.5, 0.0, 1.0)),
            ..VectorShape::default()
        },
        corners: (0..4).map(|i| ((0, i), 6.0)).collect(),
        ..PathArt::default()
    };
    let mut b = p.new_path_layer("Shape 2", filled);
    b.opacity = 0.5;
    (a.depth, b.depth) = (1, 1);
    let layers = &mut p.scenes[0].layers[1].drawings[0].layers;
    for (i, l) in [group, a, b].into_iter().enumerate() {
        layers.insert(i, l);
    }
    p.scenes[0].layers[1].drawings[0].settle_groups();
    (p, state)
}

fn path_layers(p: &Project) -> Vec<&crate::project::DrawingLayer> {
    let all = p.scenes.iter().flat_map(|c| &c.layers).flat_map(|r| &r.drawings).flat_map(|d| &d.layers);
    all.filter(|l| l.is_path()).collect()
}

#[test]
fn path_layers_and_vector_groups_round_trip() {
    let (p, state) = path_sample();
    assert!(p.scenes[0].layers[1].drawings[0].is_vector_group(0));
    let bytes = write(&p, &state, NOW).unwrap();
    let back = read(&bytes).unwrap();
    assert!(back.skipped.is_empty(), "{:?}", back.skipped);
    let d = &back.project.scenes[0].layers[1].drawings[0];
    assert!(d.is_vector_group(0));
    assert_eq!(d.layers[0].group.map(|g| g.collapsed), Some(true));
    let (was, now) = (path_layers(&p), path_layers(&back.project));
    assert_eq!(now.len(), 2);
    for (a, b) in was.iter().zip(&now) {
        assert_eq!((&a.name, &a.path, &a.keyframes, a.transform), (&b.name, &b.path, &b.keyframes, b.transform));
        assert!((a.opacity - b.opacity).abs() < 1e-6);
        assert_eq!(a.pixels, b.pixels, "{}", a.name);
    }
    // the records: the current form, defaults left out, the keys under their own ids
    let rec = kind_records(&bytes, 3);
    let (line, square) = (&rec[0], &rec[1]);
    assert_eq!(line["v"], json!(2));
    assert_eq!(line["p"]["s"][0]["c"], json!(false));
    assert_eq!(line["p"]["s"][0]["p"][1]["i"], json!([-30, -20]));
    assert_eq!((&line["sW"], &line["jS"], &line["cS"], &line["eT"]), (&json!(12), &json!(1), &json!(1), &json!(0.75)));
    assert!(["fC", "sT", "sA", "op", "bM"].iter().all(|k| line.get(*k).is_none()), "{line}");
    let ids: Vec<&str> = line["K"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(ids, ["sw", "cp,0,1", "fc"]);
    assert_eq!(line["K"][5]["t"], json!(3));
    assert_eq!(line["K"][3]["v"][1]["p"], json!([140, 60]));
    assert_eq!(square["fC"]["c"]["g"], json!(0.5));
    let radius = |p: i64| [json!({"s": 0, "p": p}), json!(6)];
    let radii: Vec<Value> = (0..4).flat_map(radius).collect();
    assert_eq!(square["p"]["r"], Value::Array(radii));
    assert_eq!(square["op"], json!(0.5));
    assert!(square.get("sC").is_none() && square.get("K").is_none());
    let group = kind_records(&bytes, 5).into_iter().find(|g| g["Na"] == json!("Layer 9")).unwrap();
    assert_eq!(group["ch"].as_array().unwrap().len(), 2);
    // saved again unchanged, the records are the same; a change writes only what changed
    let again = write(&back.project, &back.state, NOW + 60).unwrap();
    assert_eq!(kind_records(&again, 3), rec);
    let mut edited = back.project.clone();
    let l = edited.scenes[0].layers[1].drawings[0].layers.iter_mut().find(|l| l.name == "Shape 2").unwrap();
    if let Some(art) = l.path.as_mut() {
        art.shape.stroke = crate::vector::Paint::Colour(Rgba::WHITE);
        art.shape.stroke_width = 4.0;
        art.corners.clear();
    }
    l.opacity = 1.0;
    let changed = kind_records(&write(&edited, &back.state, NOW + 120).unwrap(), 3);
    let s2 = &changed[1];
    assert_eq!(s2["Id"], square["Id"]);
    assert_eq!((&s2["sW"], &s2["sC"]["c"]["r"]), (&json!(4), &json!(1)));
    assert!(s2["p"].get("r").is_none() && s2.get("op").is_none(), "{s2}");
    assert_eq!(changed[0], rec[0]);
}

/// A path layer whose shape reaches past its canvas (a point past the top left) is read back
/// with its picture whole: drawn when first shown, past the canvas as it was drawn before saving.
#[test]
fn a_path_layer_reaching_past_its_canvas_reads_back_drawn_whole() {
    let (mut p, state) = path_sample();
    let l = p.scenes[0].layers[1].drawings[0].layers.iter_mut().find(|l| l.name == "Shape 2").unwrap();
    if let Some(art) = l.path.as_mut() {
        for point in art.shape.subpaths.iter_mut().flat_map(|s| s.points.iter_mut()).take(1) {
            point.at = crate::geom::Vec2::new(-30.0, -45.0);
        }
    }
    l.redraw();
    let drawn = l.clone();
    let art = drawn.path.as_ref().unwrap().drawn.bounds();
    assert!(art.x0 < 0 && art.y0 < 0, "{art:?}");
    let painted = drawn.pixels.content_bounds();
    assert!(painted.x0 < -10 && painted.y0 < -10, "drawn past the canvas: {painted:?}");
    let back = read(&write(&p, &state, NOW).unwrap()).unwrap();
    let l = path_layers(&back.project).into_iter().find(|l| l.name == "Shape 2").unwrap();
    assert!(l.pixels.has_beyond());
    for y in art.y0..art.y1 {
        for x in art.x0..art.x1 {
            assert_eq!(l.pixels.pixel_at(x, y), drawn.pixels.pixel_at(x, y), "({x}, {y})");
        }
    }
}

#[test]
fn a_keyed_path_layer_shows_each_frame_as_its_keys_say() {
    let (p, _) = path_sample();
    // the drawing lengthened to see its keys play
    let mut long = p.scenes[0].clone();
    long.layers[1].drawings[0].length = 13;
    let start = long.layers[1].drawings[0].start;
    let at = |f: u32| {
        let shown = p.with_symbols_at(&long, f, (p.width, p.height));
        shown.layers[1].drawings[0].layers.iter().find(|l| l.name == "Shape 1").unwrap().clone()
    };
    let (first, last) = (at(start), at(start + 12));
    let w = |l: &crate::project::DrawingLayer| l.path.as_ref().unwrap().drawn.shapes[0].stroke_width;
    assert_eq!((w(&first), w(&last)), (12.0, 30.0));
    assert_ne!(first.pixels, last.pixels);
    // the end point at its last key's place
    let end = last.path.as_ref().unwrap().keyed_at(&last.keyframes, 12).0.subpaths[0].points[1].at;
    assert_eq!(end, crate::geom::Vec2::new(140.0, 60.0));
}

#[test]
fn older_path_layers_read_and_change_to_the_current_form() {
    let (p, state) = path_sample();
    let bytes = write(&p, &state, NOW).unwrap();
    let key = |f: i64, vl: Value| json!({"v": 1, "f": f, "vl": vl, "e": {"md": 2, "tp": 0}});
    let one = |vl: Value| json!({"v": 1, "k": [key(0, vl)]});
    let older = with_kind_records(&bytes, 3, |j| {
        if j["Na"] != json!("Shape 2") {
            return;
        }
        let m = j.as_object_mut().unwrap();
        for k in ["p", "fC", "sC", "sW", "op", "tf", "K"] {
            m.remove(k);
        }
        let pt = |x: f64, y: f64| json!({"v": 1, "po": [x, y], "in": null, "ou": null, "pT": 0, "r": 5});
        let path =
            |x: f64| json!({"v": 1, "cp": [pt(20.0, 40.0), pt(x, 40.0), pt(x, 80.0), pt(20.0, 80.0)], "cl": true});
        let fill = |g: f64| json!({"v": 1, "c": {"r": 0, "g": g, "b": 0, "a": 1}, "g": null});
        let clear = json!({"v": 1, "c": {"r": 0, "g": 0, "b": 0, "a": 0}, "g": null});
        let still = json!({"v": 1, "vl": 0, "i": 0, "o": 0});
        m.insert("v".into(), json!(1));
        m.insert("op".into(), one(json!(1)));
        m.insert("bM".into(), json!(0));
        m.insert(
            "tf".into(),
            json!({"v": 1, "pX": one(still.clone()), "pY": one(still), "r": one(json!(0)), "sX": one(json!(1)),
                "sY": one(json!(1)), "pi": [0, 0], "aU": true}),
        );
        m.insert("p".into(), json!({"v": 1, "k": [key(0, path(60.0)), key(10, path(100.0))]}));
        m.insert("sC".into(), one(clear));
        m.insert("sW".into(), one(json!(0)));
        m.insert("fC".into(), json!({"v": 1, "k": [key(0, fill(0.5)), key(10, fill(1.0))]}));
        m.insert("sT".into(), one(json!(0)));
        m.insert("eT".into(), one(json!(1)));
        m.insert("jS".into(), json!(0));
        m.insert("cS".into(), json!(0));
        m.insert("sA".into(), json!(1));
    });
    let back = read(&older).unwrap();
    assert!(back.skipped.is_empty(), "{:?}", back.skipped);
    let l = path_layers(&back.project).into_iter().find(|l| l.name == "Shape 2").unwrap();
    let art = l.path.as_ref().unwrap();
    assert_eq!(art.shape.subpaths[0].points.len(), 4);
    assert!(art.shape.subpaths[0].closed);
    assert_eq!(art.corners.get(&(0, 2)), Some(&5.0));
    assert_eq!(art.shape.fill.colour(), Some(Rgba::new(0.0, 0.5, 0.0, 1.0)));
    let ids: Vec<&str> = l.keyframes.channels.iter().map(|c| c.id.as_str()).collect();
    assert!(ids.contains(&"fc") && ids.contains(&"cp,0,1") && ids.contains(&"cr,0,3"), "{ids:?}");
    assert!((127..=128).contains(&l.pixels.pixel(40, 60)[1]));
    // saved unchanged, the older record stays as it was
    let rec = kind_records(&write(&back.project, &back.state, NOW).unwrap(), 3);
    assert_eq!(rec[1]["v"], json!(1));
    // changed, it is written in the current form with its keys
    let mut edited = back.project.clone();
    let l = edited.scenes[0].layers[1].drawings[0].layers.iter_mut().find(|l| l.name == "Shape 2").unwrap();
    l.name = "Box".into();
    l.path.as_mut().unwrap().shape.stroke_width = 2.0;
    let written = write(&edited, &back.state, NOW).unwrap();
    let rec = kind_records(&written, 3);
    let r = rec.iter().find(|r| r["Na"] == json!("Box")).unwrap();
    assert_eq!(r["v"], json!(2));
    assert_eq!(r["sW"], json!(2));
    assert_eq!(r["p"]["s"][0]["p"][1]["p"], json!([60, 40]));
    assert!(r["tf"]["p"].is_array() && r.get("sC").is_none() && r.get("op").is_none(), "{r}");
    let ids: Vec<&str> = r["K"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(ids.contains(&"fc") && ids.contains(&"cp,0,1"), "{ids:?}");
    let reread = read(&written).unwrap().project;
    let box_of = |p: &Project| {
        path_layers(p).into_iter().find(|l| l.name == "Box").map(|l| (l.path.clone(), l.keyframes.clone()))
    };
    assert_eq!(box_of(&reread), box_of(&edited));
}

fn first_vector(p: &Project) -> &crate::project::DrawingLayer {
    p.scenes
        .iter()
        .flat_map(|c| &c.layers)
        .flat_map(|r| &r.drawings)
        .flat_map(|d| &d.layers)
        .find(|l| l.is_vector())
        .unwrap()
}

#[test]
fn vector_layers_round_trip_with_their_shapes() {
    let (p, state) = vector_sample();
    let bytes = write(&p, &state, NOW).unwrap();
    let back = read(&bytes).unwrap();
    assert!(back.skipped.is_empty(), "{:?}", back.skipped);
    let (was, now) = (first_vector(&p), first_vector(&back.project));
    assert_eq!(now.vector, was.vector);
    assert_eq!(now.pixels, was.pixels);
    assert_eq!(now.name, "Lines");
    // the record is the current form, defaults left out
    let rec = vector_records(&bytes);
    assert_eq!(rec.len(), 1);
    let r = &rec[0];
    assert_eq!(r["v"], json!(3));
    assert!(r.get("op").is_none() && r.get("st").is_none(), "{r}");
    assert!(r["tf"]["p"].is_array() && r["tf"]["pv"].is_array());
    assert_eq!(r["s"].as_array().unwrap().len(), 2);
    assert_eq!(r["s"][1]["p"]["s"][0]["c"], json!(false));
    assert_eq!(r["s"][1]["sW"], json!(6));
    // saved again unchanged, the record is the same; changed, it changes
    let again = write(&back.project, &back.state, NOW + 60).unwrap();
    assert_eq!(vector_records(&again), rec);
    let mut edited = back.project.clone();
    let layer = edited.scenes[0].layers[1].drawings[0].layers.iter_mut().find(|l| l.is_vector()).unwrap();
    if let Some(art) = layer.vector.as_mut() {
        art.shapes[0].fill = crate::vector::Paint::Colour(Rgba::new(1.0, 0.0, 0.0, 1.0));
    }
    layer.opacity = 0.5;
    layer.redraw();
    let changed = write(&edited, &back.state, NOW + 120).unwrap();
    let r2 = &vector_records(&changed)[0];
    assert_eq!(r2["Id"], r["Id"]);
    assert_eq!(r2["s"][0]["f"]["c"]["g"], json!(0));
    assert_eq!(r2["op"], json!(0.5));
    let reread = read(&changed).unwrap().project;
    assert_eq!(first_vector(&reread).vector, first_vector(&edited).vector);
}

#[test]
fn moved_and_older_vector_layers_read_where_they_show() {
    let (p, state) = vector_sample();
    let bytes = write(&p, &state, NOW).unwrap();
    // moved 10 across by its transform
    let moved = with_vector_records(&bytes, |j| {
        let p = j["tf"]["p"].clone();
        j["tf"]["p"] = json!([p[0].as_f64().unwrap() + 10.0, p[1]]);
    });
    let back = read(&moved).unwrap().project;
    let art = first_vector(&back).vector.clone().unwrap();
    // the shapes where they were drawn, the transform showing them 10 across
    let first = art.shapes[0].subpaths[0].points[0].at;
    assert!((first.x - 20.0).abs() < 1e-4 && (first.y - 20.0).abs() < 1e-4, "{first:?}");
    let shown = first_vector(&back).matrix_at(0, 24, false).apply(first);
    assert!((shown.x - 30.0).abs() < 1e-4 && (shown.y - 20.0).abs() < 1e-4, "{shown:?}");
    // saved after a change, the shapes and the transform stay as they were
    let mut edited = back.clone();
    let layer = edited.scenes[0].layers[1].drawings[0].layers.iter_mut().find(|l| l.is_vector()).unwrap();
    if let Some(a) = layer.vector.as_mut() {
        a.shapes.pop();
    }
    let reread = read(&write(&edited, &state, NOW).unwrap()).unwrap().project;
    assert_eq!(first_vector(&reread).vector.as_ref().unwrap().shapes[0].subpaths[0].points[0].at, first);
    assert_eq!(first_vector(&reread).transform, first_vector(&back).transform);
    // the older form: a stroke of curves becomes a filled shape, its opacity a channel
    let older = with_vector_records(&bytes, |j| {
        let m = j.as_object_mut().unwrap();
        for k in ["s", "tf", "op"] {
            m.remove(k);
        }
        let key = |v: Value| json!({"v": 1, "k": [{"v": 1, "f": 0, "vl": v, "e": {"md": 2, "tp": 0}}]});
        m.insert("v".into(), json!(2));
        m.insert("op".into(), key(json!(0.5)));
        m.insert("bM".into(), json!(0));
        m.insert(
            "tf".into(),
            json!({"v": 1, "pX": key(json!({"v": 1, "vl": 0, "i": 0, "o": 0})),
                "pY": key(json!({"v": 1, "vl": 0, "i": 0, "o": 0})), "r": key(json!(0)), "sX": key(json!(1)),
                "sY": key(json!(1)), "pi": [0, 0], "aU": true}),
        );
        m.insert(
            "st".into(),
            json!([{"v": 1, "co": {"r": 0, "g": 1, "b": 0, "a": 1},
                "sp": [[[0, 0], [0, 0], [20, 0], [20, 0], [20, 0], [20, 20], [20, 20], [20, 20], [0, 0], [0, 0]],
                       [[5, 5], [6, 6]]]}]),
        );
        m.insert("gF".into(), json!([]));
    });
    let back = read(&older).unwrap();
    let l = first_vector(&back.project);
    assert!((l.opacity - 0.5).abs() < 1e-6);
    let art = l.vector.as_ref().unwrap();
    assert_eq!(art.shapes.len(), 1);
    let s = &art.shapes[0];
    assert_eq!(s.subpaths.len(), 1);
    assert!(s.subpaths[0].closed);
    let pts: Vec<_> = s.subpaths[0].points.iter().map(|p| (p.at.x, p.at.y, p.inward, p.outward)).collect();
    assert_eq!(pts, vec![(0.0, 0.0, None, None), (20.0, 0.0, None, None), (20.0, 20.0, None, None)]);
    assert_eq!(s.fill, crate::vector::Paint::Colour(Rgba::new(0.0, 1.0, 0.0, 1.0)));
    assert_eq!(l.pixels.pixel(15, 5), [0, 255, 0, 255]);
    // changed, it is written in the current form
    let mut edited = back.project.clone();
    let layer = edited.scenes[0].layers[1].drawings[0].layers.iter_mut().find(|l| l.is_vector()).unwrap();
    if let Some(a) = layer.vector.as_mut() {
        let first = a.shapes[0].clone();
        a.shapes.push(first);
    }
    let r = &vector_records(&write(&edited, &back.state, NOW).unwrap())[0];
    assert_eq!(r["v"], json!(3));
    assert!(r.get("st").is_none() && r.get("gF").is_none());
    assert_eq!(r["op"], json!(0.5));
    assert_eq!(r["s"].as_array().unwrap().len(), 2);
    // a newer form is kept as it was, not read
    let newer = with_vector_records(&bytes, |j| j["v"] = json!(4));
    let back = read(&newer).unwrap();
    let layers =
        || back.project.scenes.iter().flat_map(|c| &c.layers).flat_map(|r| &r.drawings).flat_map(|d| &d.layers);
    assert!(layers().all(|l| !l.is_vector()));
    let kept = vector_records(&write(&back.project, &back.state, NOW).unwrap());
    assert_eq!(kept[0]["v"], json!(4));
}

#[test]
fn keyframes_round_trip_and_changed_ones_are_written() {
    use crate::easing::{EaseKind, Easing};
    use crate::keyframes::{Channel, FLOAT, KeyValue, Keyframes, OPACITY, POINT, POSITION};
    let (mut p, state) = sample();
    let mut op = Channel::new(OPACITY, FLOAT);
    op.set(0, KeyValue::Float(1.0), &Easing::new(EaseKind::Cubic));
    op.set(2, KeyValue::Float(0.25), &Easing::default());
    // a channel we keep but don't use
    let mut pos = Channel::new(POSITION, POINT);
    pos.set(
        1,
        KeyValue::Point {
            at: crate::geom::Vec2::new(5.0, 6.0),
            inward: crate::geom::Vec2::ZERO,
            outward: crate::geom::Vec2::new(1.0, 0.0),
        },
        &Easing::default(),
    );
    let layer = &mut p.scenes[0].layers[1].drawings[0].layers[1];
    layer.keyframes = Keyframes { channels: vec![op, pos] };
    let bytes = write(&p, &state, NOW).unwrap();
    let back = read(&bytes).unwrap().project;
    let read_back = &back.scenes[0].layers[1].drawings[0].layers[1];
    assert_eq!(read_back.keyframes, p.scenes[0].layers[1].drawings[0].layers[1].keyframes);
    assert!((read_back.opacity_at(1) - (1.0 - 0.75 * 0.5)).abs() < 1e-5);
    // saved unchanged, the record stays; a key moved, its K changes; all gone, no K
    // every scene's layer records (the scenes' files are named by UUIDs, in no set order)
    let records_of = |b: &[u8]| {
        let (_, files) = unpack(b);
        let mut layers = HashMap::new();
        for (_, bytes) in files.iter().filter(|(k, _)| k.ends_with(".tsanim")) {
            layers.extend(records(bytes).layers);
        }
        layers
    };
    let first = records_of(&bytes);
    let keyed: Vec<&Value> = first.values().filter(|(_, j)| j.get("K").is_some()).map(|(_, j)| j).collect();
    assert_eq!(keyed.len(), 1);
    assert_eq!(keyed[0]["K"].as_array().unwrap().len(), 4);
    assert_eq!(records_of(&write(&back, &state, NOW + 60).unwrap()), first);
    let mut edited = back.clone();
    let l = &mut edited.scenes[0].layers[1].drawings[0].layers[1];
    l.keyframes.channels[0].move_key(2, 3);
    let moved = records_of(&write(&edited, &state, NOW).unwrap());
    let k = moved.values().find_map(|(_, j)| j.get("K")).unwrap().clone();
    assert_eq!(k[1]["f"], json!([0, 3]));
    let l = &mut edited.scenes[0].layers[1].drawings[0].layers[1];
    l.keyframes.channels.clear();
    let gone = records_of(&write(&edited, &state, NOW).unwrap());
    assert!(gone.values().all(|(_, j)| j.get("K").is_none()));
}

/// Every scene's layer records in a written project, by UUID.
pub(super) fn all_layer_records(bytes: &[u8]) -> HashMap<String, (i64, Value)> {
    let (_, files) = unpack(bytes);
    let mut layers = HashMap::new();
    for (_, bytes) in files.iter().filter(|(k, _)| k.ends_with(".tsanim")) {
        layers.extend(records(bytes).layers);
    }
    layers
}

/// A written project with each scene's layer records changed by `f` (given each record's UUID
/// and kind), and `more` layer records added to the scene holding the row named "Body".
pub(super) fn with_layer_records(bytes: &[u8], f: impl Fn(&str, i64, &mut Value), more: Vec<Vec<Cell>>) -> Vec<u8> {
    let (folder, mut files) = unpack(bytes);
    let mut more = Some(more);
    let mut names: Vec<String> = files.keys().filter(|k| k.ends_with(".tsanim")).cloned().collect();
    names.sort();
    for name in names {
        let file = files.get_mut(&name).unwrap();
        let all = tables(file);
        let clip: Value = serde_json::from_slice(all["animationClip"][0][1].as_bytes().unwrap()).unwrap();
        let mut layers: Vec<Vec<Cell>> = all["layers"]
            .iter()
            .map(|r| {
                let mut j: Value = serde_json::from_slice(r[2].as_bytes().unwrap()).unwrap();
                f(r[0].as_text().unwrap(), r[1].as_int().unwrap(), &mut j);
                vec![r[0].clone(), r[1].clone(), b(&j)]
            })
            .collect();
        let has_body = all["layers"]
            .iter()
            .any(|r| serde_json::from_slice::<Value>(r[2].as_bytes().unwrap()).unwrap()["Na"] == json!("Body"));
        if has_body && let Some(m) = more.take() {
            layers.extend(m);
        }
        *file = scene_database(&clip, layers, all["drawings"].clone(), Vec::new(), Vec::new());
    }
    let mut zip = ZipWriter::new(NOW);
    zip.folder(&folder);
    let mut paths: Vec<&String> = files.keys().collect();
    paths.sort();
    for path in paths {
        zip.file(&format!("{folder}/{path}"), &files[path]);
    }
    zip.finish()
}

#[test]
fn effects_round_trip_as_records_listed_by_their_layer() {
    use crate::easing::Easing;
    use crate::effects::{self, Effect, EffectKind, StrokeAlign};
    use crate::keyframes::{FLOAT, KeyValue};
    let (mut p, state) = sample();
    let mut blur = Effect::new(p.new_id(), effects::GAUSSIAN_BLUR);
    blur.keyframes.channel_mut("ra", FLOAT).unwrap().set(0, KeyValue::Float(4.0), &Easing::default());
    blur.keyframes.channel_mut("ra", FLOAT).unwrap().set(2, KeyValue::Float(8.0), &Easing::default());
    let mut stroke = Effect::new(p.new_id(), effects::STROKE);
    stroke.kind = EffectKind::Stroke {
        width: 3.5,
        align: StrokeAlign::Inside,
        colour: Rgba::new(1.0, 0.0, 0.0, 0.5),
        anti_alias: false,
    };
    let adjust = Effect::new(p.new_id(), effects::ADJUSTMENTS);
    let mut shadow = Effect::new(p.new_id(), effects::DROP_SHADOW);
    shadow.visible = false;
    p.scenes[0].layers[1].drawings[0].layers[1].effects = vec![blur, stroke, adjust];
    p.scenes[0].layers[1].effects = vec![shadow];
    let bytes = write(&p, &state, NOW).unwrap();
    let records = all_layer_records(&bytes);
    let host = p.file.uuid(Kind::Object, p.scenes[0].layers[1].drawings[0].layers[1].id);
    let row = p.file.uuid(Kind::Object, p.scenes[0].layers[1].id);
    let fx: Vec<String> =
        p.scenes[0].layers[1].drawings[0].layers[1].effects.iter().map(|e| p.file.uuid(Kind::Object, e.id)).collect();
    assert_eq!(records[&host].1["Ef"], json!(fx));
    // each effect a record of its own kind, naming its layer, its defaults left out as the app does
    let (kind, bl) = &records[&fx[0]];
    assert_eq!(*kind, 100);
    assert_eq!((bl["r"].clone(), bl["LI"].clone(), bl["Na"].clone()), (json!(20), json!(host), json!("Gaussian Blur")));
    assert!(bl.get("cB").is_none() && bl.get("Vi").is_none() && bl.get("DI").is_none());
    assert_eq!(bl["K"][0], json!("ra"));
    let (kind, s) = &records[&fx[1]];
    assert_eq!(*kind, 128);
    assert_eq!((s["w"].clone(), s["a"].clone(), s["aA"].clone()), (json!(3.5), json!(0), json!(false)));
    assert_eq!(s["c"], json!({"r": 1, "g": 0, "b": 0, "a": 0.5}));
    let (kind, a) = &records[&fx[2]];
    assert_eq!(*kind, 104);
    assert!(["h", "s", "b", "c"].iter().all(|k| a.get(*k).is_none()));
    let shadow_uuid = p.file.uuid(Kind::Object, p.scenes[0].layers[1].effects[0].id);
    assert_eq!(records[&row].1["Ef"], json!([shadow_uuid]));
    let (kind, d) = &records[&shadow_uuid];
    assert_eq!(*kind, 101);
    assert_eq!((d["os"].clone(), d["Vi"].clone()), (json!([20, 20]), json!(false)));
    assert!((d["op"].as_f64().unwrap() - 0.6).abs() < 1e-6);
    assert!(d.get("gs").is_none());
    assert_eq!(d["c"], json!({"r": 0, "g": 0, "b": 0}));
    // read back the same; written again unchanged, every record as it was
    let back = read(&bytes).unwrap().project;
    let strip = |list: &[Effect]| list.iter().map(|e| Effect { id: 0, ..e.clone() }).collect::<Vec<_>>();
    assert_eq!(
        strip(&back.scenes[0].layers[1].drawings[0].layers[1].effects),
        strip(&p.scenes[0].layers[1].drawings[0].layers[1].effects)
    );
    assert_eq!(strip(&back.scenes[0].layers[1].effects), strip(&p.scenes[0].layers[1].effects));
    assert_eq!(all_layer_records(&write(&back, &state, NOW + 60).unwrap()), records);
    // a changed radius writes only its key; a deleted effect goes; the order is the layer's
    let mut edited = back.clone();
    let list = &mut edited.scenes[0].layers[1].drawings[0].layers[1].effects;
    if let EffectKind::GaussianBlur { radius, .. } = &mut list[0].kind {
        *radius = 12.5;
    }
    list.remove(1);
    list.swap(0, 1);
    let after = all_layer_records(&write(&edited, &state, NOW + 60).unwrap());
    assert!(!after.contains_key(&fx[1]));
    assert_eq!(after[&host].1["Ef"], json!([fx[2], fx[0]]));
    let mut expected = records[&fx[0]].1.clone();
    expected["r"] = json!(12.5);
    expected["LD"] = after[&fx[0]].1["LD"].clone();
    assert_eq!(after[&fx[0]].1, expected);
    // a copied drawing's effects get ids of their own
    let copy = edited.copy_drawing(&edited.scenes[0].layers[1].drawings[0].clone());
    assert_ne!(copy.layers[1].effects[0].id, edited.scenes[0].layers[1].drawings[0].layers[1].effects[0].id);
}

#[test]
fn effects_we_do_not_draw_and_unknown_entries_are_kept() {
    use crate::effects::{self, Effect, EffectKind};
    let (mut p, state) = sample();
    let blur = Effect::new(p.new_id(), effects::GAUSSIAN_BLUR);
    p.scenes[0].layers[1].drawings[0].layers[1].effects = vec![blur];
    let host = p.file.uuid(Kind::Object, p.scenes[0].layers[1].drawings[0].layers[1].id);
    let bytes = write(&p, &state, NOW).unwrap();
    let blur_uuid = all_layer_records(&bytes)[&host].1["Ef"][0].as_str().unwrap().to_owned();
    // an orient along the motion path with keys it doesn't use (kept as read), and an id naming
    // nothing, put before the blur
    let warp = json!({"V": 3, "Id": "WARP-1", "LI": host, "Na": "Bend", "LD": "2026-01-01T00:00:00Z",
        "w": 4, "h": 4, "o": [1, 2, 3], "z": [], "cZ": false});
    let more = vec![vec![t("WARP-1"), Cell::Int(125), b(&warp)]];
    let listed = json!(["WARP-1", "MISSING", blur_uuid]);
    let edited = with_layer_records(
        &bytes,
        |uuid, _, j| {
            if uuid == host {
                j["Ef"] = listed.clone();
            }
        },
        more,
    );
    let opened = read(&edited).unwrap();
    let l = &opened.project.scenes[0].layers[1].drawings[0].layers[1];
    assert_eq!(l.effects.len(), 2);
    assert_eq!(l.effects[0].kind, EffectKind::Orient);
    assert_eq!(l.effects[0].name, "Bend");
    assert!(!opened.skipped.iter().any(|(w, _)| w.contains("orient")));
    // saved: its record as it was, the list with its unknown entry in place
    let again = all_layer_records(&write(&opened.project, &state, NOW).unwrap());
    assert_eq!(again["WARP-1"], (125, warp.clone()));
    assert_eq!(again[&host].1["Ef"], listed);
    // the blur deleted: the others stay where they were
    let mut p2 = opened.project.clone();
    p2.scenes[0].layers[1].drawings[0].layers[1].effects.truncate(1);
    let after = all_layer_records(&write(&p2, &state, NOW).unwrap());
    assert_eq!(after[&host].1["Ef"], json!(["WARP-1", "MISSING"]));
    assert!(!after.contains_key(&blur_uuid));
}

#[test]
fn warp_and_mesh_effects_are_read_written_back_as_they_were_and_changed_only_where_they_changed() {
    use crate::effects::{self, EffectKind, mesh, warp};
    use crate::geom::Vec2;
    let (p, state) = sample();
    let host = p.file.uuid(Kind::Object, p.scenes[0].layers[1].drawings[0].layers[1].id);
    let bytes = write(&p, &state, NOW).unwrap();
    // a warp with one point pulled and raised by a drag, its y keyed; a mesh of a square and its
    // middle with one triangle cut and the middle keyed; each with a key we don't know
    let mut o = vec![json!([0, 0]); 16];
    o[9] = json!([0.05, 0]);
    let mut z = vec![json!(0); 16];
    z[9] = json!(-0.2);
    let wrp = json!({"V": 3, "Id": "WARP-1", "LI": host, "Na": "Warp", "LD": "2026-01-01T00:00:00Z",
        "K": ["cy,1,2", {"f": [0, 24], "e": [{"tp": 0}, {"tp": 0}], "t": 0, "v": [0, 0.08]}],
        "o": o, "z": z, "cZ": vec![false; 16], "zz": 1});
    let msh = json!({"V": 3, "Id": "MESH-1", "LI": host, "Na": "Mesh", "LD": "2026-01-01T00:00:00Z",
        "K": ["cx,4", {"f": [0, 12], "e": [{"tp": 0}, {"tp": 0}], "t": 0, "v": [512, 560]}],
        "cp": [[400, 300], [620, 300], [620, 520], [400, 520], [512, 410]],
        "i": [4, 0, 1, 4, 1, 2, 4, 3, 0], "dT": [262_914], "zz": 2});
    let edited = with_layer_records(
        &bytes,
        |uuid, _, j| {
            if uuid == host {
                j["Ef"] = json!(["WARP-1", "MESH-1"]);
            }
        },
        vec![vec![t("WARP-1"), Cell::Int(124), b(&wrp)], vec![t("MESH-1"), Cell::Int(123), b(&msh)]],
    );
    let opened = read(&edited).unwrap();
    let l = &opened.project.scenes[0].layers[1].drawings[0].layers[1];
    let EffectKind::Warp(w) = &l.effects[0].kind else { panic!("{:?}", l.effects[0].kind) };
    assert_eq!((w.offsets[9], w.depths[9]), (Vec2::new(0.05, 0.0), -0.2));
    assert!(l.effects[0].keyframes.float_at(&warp::channel(false, 1, 2), 24).is_some());
    let EffectKind::Mesh(m) = &l.effects[1].kind else { panic!("{:?}", l.effects[1].kind) };
    assert_eq!((m.points.len(), m.indices.len(), m.deleted.clone()), (5, 9, vec![[2, 3, 4]]));
    assert_eq!(l.effects[1].keyframes.float_at(&mesh::channel(true, 4), 6), Some(536.0));
    // saved untouched: each record byte for byte as it was
    let again = all_layer_records(&write(&opened.project, &state, NOW).unwrap());
    assert_eq!(again["WARP-1"], (effects::WARP, wrp.clone()));
    assert_eq!(again["MESH-1"], (effects::MESH, msh.clone()));
    // a warp point moved and a mesh point added (laid again): those keys alone written over them
    let mut changed = opened.project.clone();
    let list = &mut changed.scenes[0].layers[1].drawings[0].layers[1].effects;
    if let EffectKind::Warp(w) = &mut list[0].kind {
        w.offsets[0] = Vec2::new(-0.25, 0.0);
    }
    if let EffectKind::Mesh(m) = &mut list[1].kind {
        m.points.push(Vec2::new(700.0, 410.0));
        m.triangulate();
    }
    let after = all_layer_records(&write(&changed, &state, NOW + 60).unwrap());
    let mut expected = wrp.clone();
    expected["o"][0] = json!([-0.25, 0]);
    // the list written whole, each number as the app writes a float
    expected["o"][9] = json!([crate::projfile::json::num(0.05), 0]);
    expected["LD"] = after["WARP-1"].1["LD"].clone();
    assert_eq!(after["WARP-1"].1, expected);
    let m_after = &after["MESH-1"].1;
    assert_eq!(m_after["cp"].as_array().map(Vec::len), Some(6));
    assert_eq!(m_after["dT"], json!([262_914]));
    assert_eq!(m_after["zz"], json!(2));
    assert_eq!(m_after["K"], msh["K"]);
    // read back again: the same mesh
    let reread = read(&write(&changed, &state, NOW + 60).unwrap()).unwrap();
    let EffectKind::Mesh(m2) = &reread.project.scenes[0].layers[1].drawings[0].layers[1].effects[1].kind else {
        panic!()
    };
    let list = &changed.scenes[0].layers[1].drawings[0].layers[1].effects;
    assert_eq!(&list[1].kind, &EffectKind::Mesh(m2.clone()));
    // new ones write only the common keys
    let mut fresh = opened.project.clone();
    let (a, c) = (fresh.new_id(), fresh.new_id());
    let l = &mut fresh.scenes[0].layers[1].drawings[0].layers[0];
    l.effects.push(crate::effects::Effect::new(a, effects::WARP));
    l.effects.push(crate::effects::Effect::new(c, effects::MESH));
    let after = all_layer_records(&write(&fresh, &state, NOW).unwrap());
    for id in [a, c] {
        let rec = &after[&fresh.file.uuid(Kind::Object, id)].1;
        let mut keys: Vec<&str> = rec.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, vec!["Id", "LD", "LI", "Na", "V"], "{rec}");
    }
}

#[test]
fn a_perspective_effect_is_read_written_back_as_it_was_and_changed_only_where_it_changed() {
    use crate::effects::{self, EffectKind, perspective};
    use crate::geom::Vec2;
    let (p, state) = sample();
    let host = p.file.uuid(Kind::Object, p.scenes[0].layers[1].drawings[0].layers[1].id);
    let bytes = write(&p, &state, NOW).unwrap();
    // the top right corner pulled in and down, the bottom right's x keyed, a key we don't know
    let rec = json!({"V": 3, "Id": "PERSP-1", "LI": host, "Na": "Perspective", "LD": "2026-01-01T00:00:00Z",
        "K": ["cx,3", {"f": [0, 12], "e": [{"tp": 0}, {"tp": 0}], "t": 0, "v": [0, 0.25]}],
        "c1": [-0.125, 0.0625], "zz": 3});
    let edited = with_layer_records(
        &bytes,
        |uuid, _, j| {
            if uuid == host {
                j["Ef"] = json!(["PERSP-1"]);
            }
        },
        vec![vec![t("PERSP-1"), Cell::Int(121), b(&rec)]],
    );
    let opened = read(&edited).unwrap();
    assert!(opened.skipped.iter().all(|(w, _)| !w.contains("perspective")));
    let l = &opened.project.scenes[0].layers[1].drawings[0].layers[1];
    let EffectKind::Perspective(q) = &l.effects[0].kind else { panic!("{:?}", l.effects[0].kind) };
    assert_eq!(q.offsets, [Vec2::ZERO, Vec2::new(-0.125, 0.0625), Vec2::ZERO, Vec2::ZERO]);
    assert_eq!(l.effects[0].keyframes.float_at(&perspective::channel(true, 3), 6), Some(0.125));
    // saved untouched: byte for byte as it was
    let again = all_layer_records(&write(&opened.project, &state, NOW).unwrap());
    assert_eq!(again["PERSP-1"], (effects::PERSPECTIVE, rec.clone()));
    // the top right corner put back and the bottom left moved: c1 gone, c2 written, the rest kept
    let mut changed = opened.project.clone();
    if let EffectKind::Perspective(q) = &mut changed.scenes[0].layers[1].drawings[0].layers[1].effects[0].kind {
        q.offsets[1] = Vec2::ZERO;
        q.offsets[2] = Vec2::new(0.5, -0.25);
    }
    let after = all_layer_records(&write(&changed, &state, NOW + 60).unwrap());
    let mut expected = rec.clone();
    expected.as_object_mut().unwrap().remove("c1");
    expected["c2"] = json!([0.5, -0.25]);
    expected["LD"] = after["PERSP-1"].1["LD"].clone();
    assert_eq!(after["PERSP-1"].1, expected);
    // read back again: the same perspective
    let reread = read(&write(&changed, &state, NOW + 60).unwrap()).unwrap();
    let list = &reread.project.scenes[0].layers[1].drawings[0].layers[1].effects;
    assert_eq!(list[0].kind, changed.scenes[0].layers[1].drawings[0].layers[1].effects[0].kind);
    // a new one writes only the common keys
    let mut fresh = opened.project.clone();
    let a = fresh.new_id();
    fresh.scenes[0].layers[1].drawings[0].layers[0].effects.push(crate::effects::Effect::new(a, effects::PERSPECTIVE));
    let after = all_layer_records(&write(&fresh, &state, NOW).unwrap());
    let rec = &after[&fresh.file.uuid(Kind::Object, a)].1;
    let mut keys: Vec<&str> = rec.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, vec!["Id", "LD", "LI", "Na", "V"], "{rec}");
    assert_eq!(rec["Na"], json!("Perspective"));
}

#[test]
fn a_rig_of_bones_is_read_written_back_as_it_was_and_changed_only_where_it_changed() {
    use crate::bones::{self, Bones, VectorSkinning};
    use crate::effects::{self, EffectKind};
    let (p, state) = sample();
    let host = p.file.uuid(Kind::Object, p.scenes[0].layers[1].drawings[0].layers[1].id);
    let bytes = write(&p, &state, NOW).unwrap();
    // a rig of a root and a child on its tail, the child's turn keyed, with a key we don't know
    let rig = json!({"V": 3, "Id": "RIG-1", "LI": host, "Na": "Bones", "LD": "2026-01-01T00:00:00Z",
        "K": ["brot,1", {"f": [0, 12], "e": [{"tp": 0}, {"tp": 0}], "t": 0, "v": [0, 1.25]}],
        "b": [{"n": "B1", "p": [40, 30], "r": 0, "s": 50},
              {"n": "B2", "pa": 0, "p": [1, 0], "r": 0.5, "s": 30, "cs": {"miR": -1, "maR": 1, "igIK": true}}],
        "zz": 1});
    let edited = with_layer_records(
        &bytes,
        |uuid, _, j| {
            if uuid == host {
                j["Ef"] = json!(["RIG-1"]);
            }
        },
        vec![vec![t("RIG-1"), Cell::Int(122), b(&rig)]],
    );
    let opened = read(&edited).unwrap();
    let l = &opened.project.scenes[0].layers[1].drawings[0].layers[1];
    let EffectKind::Bones(read_rig) = &l.effects[0].kind else { panic!("{:?}", l.effects[0].kind) };
    assert_eq!(read_rig.vector_skinning, VectorSkinning::SmoothLegacy);
    assert_eq!(read_rig.bones.len(), 2);
    assert_eq!((read_rig.bones[1].parent, read_rig.bones[1].constraints.limits), (0, Some((-1.0, 1.0))));
    assert!(l.effects[0].keyframes.float_at(&bones::channel(bones::ROTATION, 1), 12).is_some());
    // saved untouched: the record as it was
    let again = all_layer_records(&write(&opened.project, &state, NOW).unwrap());
    assert_eq!(again["RIG-1"], (effects::BONES, rig.clone()));
    // a bone moved and the vector mode changed: those keys alone (and the date) written over it
    let mut changed = opened.project.clone();
    let list = &mut changed.scenes[0].layers[1].drawings[0].layers[1].effects;
    if let EffectKind::Bones(Bones { bones, vector_skinning }) = &mut list[0].kind {
        bones[0].position.x = 45.5;
        *vector_skinning = VectorSkinning::Localized;
    }
    let after = all_layer_records(&write(&changed, &state, NOW + 60).unwrap());
    let mut expected = rig.clone();
    expected["b"][0]["p"] = json!([45.5, 30]);
    expected["io"] = json!(1);
    expected["LD"] = after["RIG-1"].1["LD"].clone();
    assert_ne!(expected["LD"], rig["LD"]);
    assert_eq!(after["RIG-1"].1, expected);
    // back to the legacy mode: its key goes
    let list = &mut changed.scenes[0].layers[1].drawings[0].layers[1].effects;
    if let EffectKind::Bones(r) = &mut list[0].kind {
        r.vector_skinning = VectorSkinning::SmoothLegacy;
    }
    let after = all_layer_records(&write(&changed, &state, NOW + 60).unwrap());
    assert!(after["RIG-1"].1.get("io").is_none());
    // a rig added here is written as a new one is
    let mut fresh = opened.project.clone();
    let id = fresh.new_id();
    let mut new_rig = crate::effects::Effect::new(id, effects::BONES);
    if let EffectKind::Bones(r) = &mut new_rig.kind {
        r.bones.push(bones::Bone::new("B1", bones::NONE, crate::geom::Vec2::new(5.0, 6.0)));
    }
    fresh.scenes[0].layers[1].drawings[0].layers[0].effects.push(new_rig);
    let after = all_layer_records(&write(&fresh, &state, NOW).unwrap());
    let uuid = fresh.file.uuid(Kind::Object, id);
    let (kind, j) = &after[&uuid];
    assert_eq!(*kind, effects::BONES);
    assert_eq!((j["b"].clone(), j["io"].clone()), (json!([{"n": "B1", "p": [5, 6], "r": 0, "s": 0}]), json!(2)));
}

#[test]
fn a_symbol_made_here_is_written_as_its_own_clip_and_read_back() {
    use crate::symbol::TIME;
    let (mut p, state) = sample();
    let mut clip = p.scenes[0].clone();
    let layer = p.symbol_from_drawing(&mut clip, (p.width, p.height), 0, 0).unwrap();
    p.scenes[0] = clip;
    let bytes = write(&p, &state, NOW).unwrap();
    let (_, files) = unpack(&bytes);
    let sym = p.file.uuid(Kind::Object, p.symbols[0].clip.id);
    let scene = p.file.uuid(Kind::Object, p.scenes[0].id);
    // listed with the clips, not the scenes; its own clip and thumbnail
    let data = tables(&files["data"]);
    let clips: Vec<&str> = data["res_anim_clips"].iter().map(|r| r[0].as_text().unwrap()).collect();
    assert_eq!(clips.first(), Some(&scene.as_str()));
    assert_eq!(clips.last(), Some(&sym.as_str()));
    let scenes: Vec<&str> = data["scenes"].iter().map(|r| r[0].as_text().unwrap()).collect();
    assert_eq!(scenes.len(), p.scenes.len());
    assert!(!scenes.contains(&sym.as_str()));
    assert!(files.contains_key(&format!("Thumbnails/{sym}.png")));
    let own = records(&files[&format!("Animations/{sym}.tsanim")]);
    assert_eq!(
        (&own.clip["na"], &own.clip["re"], &own.clip["fr"]),
        (&json!("Symbol 1"), &json!({"w": 160, "h": 90}), &json!(12))
    );
    // the symbol layer as the file keeps a new one: nothing but its clip and placement
    let written = records(&files[&format!("Animations/{scene}.tsanim")]);
    let id = p.file.uuid(Kind::Object, layer);
    let (kind, json) = &written.layers[&id];
    assert_eq!(*kind, 4);
    assert_eq!((&json["v"], &json["cl"], &json["Na"]), (&json!(2), &json!({"v": 1, "id": sym}), &json!("Layer 1")));
    for key in ["op", "bM", "t", "oFR", "mu", "lo"] {
        assert!(json.get(key).is_none(), "{key}");
    }
    // read back: the clip with its drawing, the layer showing it
    let back = read(&bytes).unwrap();
    let q = &back.project;
    assert_eq!(q.symbols.len(), 1);
    assert_eq!((q.symbols[0].width, q.symbols[0].height, q.symbols[0].clip.name.as_str()), (160, 90, "Symbol 1"));
    let l = &q.scenes[0].layers[0].drawings[0].layers[0];
    assert_eq!(l.symbol.as_ref().map(|u| u.clip), Some(q.symbols[0].clip.id));
    let shown = &p.scenes[0].layers[0].drawings[0].layers[0];
    assert_eq!(l.pixels, shown.pixels);
    assert!(!back.skipped.iter().any(|(k, _)| k.contains("symbol")), "{:?}", back.skipped);
    // its settings changed: patched over the record read
    let mut q = q.clone();
    let l = &mut q.scenes[0].layers[0].drawings[0].layers[0];
    let u = l.symbol.as_mut().unwrap();
    u.time = 3;
    u.looping = false;
    u.mode = LoopMode::Boomerang;
    u.own_rate = false;
    let c = l.keyframes.channel_mut(TIME, crate::keyframes::INT).unwrap();
    c.set(2, crate::keyframes::KeyValue::Int(5), &crate::easing::Easing::default());
    let bytes = write(&q, &back.state, NOW).unwrap();
    let (_, files) = unpack(&bytes);
    let json = &records(&files[&format!("Animations/{scene}.tsanim")]).layers[&id].1;
    assert_eq!((&json["t"], &json["oFR"]), (&json!(3), &json!(false)));
    assert_eq!(json["lo"], json!({"v": 1, "s": null, "e": null, "en": false, "md": 1}));
    assert_eq!(json["K"][0], json!(TIME));
    let again = read(&bytes).unwrap();
    let u = again.project.scenes[0].layers[0].drawings[0].layers[0].symbol.clone().unwrap();
    assert_eq!((u.time, u.looping, u.mode, u.own_rate), (3, false, LoopMode::Boomerang, false));
}

/// Symbol layer record `j` put in the older form, its values kept as channels, its Time the keys
/// `time` (each a frame, a value and its curve's kind as the file numbers it).
fn older_symbol_record(j: &mut Value, time: &[(i64, i64, i64)]) {
    let key = |f: i64, vl: i64, tp: i64| json!({"v": 1, "f": f, "vl": vl, "e": {"tp": tp, "md": 2}});
    j["v"] = json!(1);
    j["op"] = json!({"v": 1, "k": [key(0, 1, 0)]});
    j["bM"] = json!(200);
    j["t"] = json!({"v": 1, "k": time.iter().map(|&(f, vl, tp)| key(f, vl, tp)).collect::<Vec<_>>()});
    j["oFR"] = json!(true);
    j["mu"] = json!(false);
    j["lo"] = json!({"v": 1, "s": null, "e": null, "en": true, "md": 0});
}

/// A file of the older form whose symbol layer shows a clip of three poses at its own rate,
/// looping, its Time one key. A key that holds keeps the clip on the pose picked all through the
/// drawing (read as a plain value, the clip played on round its poses, another on every frame);
/// a key on the drawing's first frame that doesn't hold is the plain value, the clip playing on.
#[test]
fn an_older_symbol_layers_one_time_key_that_holds_keeps_its_clip_on_that_frame() {
    use crate::easing::EaseKind;
    use crate::keyframes::KeyValue;
    use crate::symbol::TIME;
    let (mut p, state) = sample();
    let mut clip = p.scenes[0].clone();
    let layer = p.symbol_from_drawing(&mut clip, (p.width, p.height), 0, 0).unwrap();
    clip.layers[0].drawings[0].length = 6;
    p.scenes[0] = clip;
    // its clip: three poses, a frame each
    let poses = p.symbols[0].clip.id;
    let (second, third) = (p.new_drawing(2, 1), p.new_drawing(3, 1));
    let row = &mut p.symbol_mut(poses).unwrap().clip.layers[0];
    row.drawings[0].length = 1;
    row.drawings.extend([second, third]);
    let bytes = write(&p, &state, NOW).unwrap();
    let id = p.file.uuid(Kind::Object, layer);
    // (a curve's kind: 0 linear, 11 holding)
    let read_with = |time: &[(i64, i64, i64)]| {
        let older = with_layer_records(
            &bytes,
            |uuid, kind, j| {
                if uuid == id && kind == 4 {
                    older_symbol_record(j, time);
                }
            },
            Vec::new(),
        );
        read(&older).unwrap()
    };
    // the clip's frame shown on each of the drawing's six frames
    let shown = |q: &Project| -> Vec<u32> {
        let l = &q.scenes[0].layers[0].drawings[0].layers[0];
        let (u, s) = (l.symbol.as_ref().unwrap(), &q.symbols[0]);
        assert_eq!((u.own_rate, u.looping, u.mode, s.clip.length()), (true, true, LoopMode::Normal, 3));
        (0..6).map(|k| u.frame_at(&l.keyframes, k, q.scenes[0].rate(), s.clip.rate(), s.clip.length())).collect()
    };
    // held on the second pose
    let held = read_with(&[(0, 2, 11)]);
    assert_eq!(shown(&held.project), [2; 6]);
    let l = &held.project.scenes[0].layers[0].drawings[0].layers[0];
    let keys = &l.keyframes.channel(TIME).unwrap().keys;
    assert_eq!(
        (keys.len(), keys[0].frame, &keys[0].value, keys[0].easing.kind),
        (1, 0, &KeyValue::Int(2), EaseKind::Hold)
    );
    assert_eq!(l.symbol.as_ref().unwrap().time, 2);
    // not held: the plain value, the clip playing on round its poses
    let played = read_with(&[(0, 2, 0)]);
    assert_eq!(shown(&played.project), [2, 3, 1, 2, 3, 1]);
    assert!(played.project.scenes[0].layers[0].drawings[0].layers[0].keyframes.channel(TIME).is_none());
    // one key past the drawing's first frame: on its frame until there, then playing on
    assert_eq!(shown(&read_with(&[(2, 2, 0)]).project), [2, 2, 2, 3, 1, 2]);
    // more keys, as before: tweened between them, then playing on
    assert_eq!(shown(&read_with(&[(0, 1, 0), (2, 3, 0)]).project), [1, 2, 3, 1, 2, 3]);
    // saved untouched, still held; changed, its record is written in the current form, the key
    // that holds among its keys
    let mut q = held.project.clone();
    let again = read(&write(&q, &held.state, NOW).unwrap()).unwrap();
    assert_eq!(shown(&again.project), [2; 6]);
    q.scenes[0].layers[0].drawings[0].layers[0].symbol.as_mut().unwrap().muted = true;
    let bytes = write(&q, &held.state, NOW).unwrap();
    let (_, files) = unpack(&bytes);
    let scene = q.file.uuid(Kind::Object, q.scenes[0].id);
    let json = &records(&files[&format!("Animations/{scene}.tsanim")]).layers[&id].1;
    assert_eq!(
        (&json["v"], &json["t"], &json["mu"], &json["K"][0]),
        (&json!(2), &json!(2), &json!(true), &json!(TIME))
    );
    assert_eq!(json["K"][1]["e"][0]["tp"], json!(11));
    assert_eq!(shown(&read(&bytes).unwrap().project), [2; 6]);
}

/// `from` swapped for `to` (as long) throughout `bytes`.
fn swapped(bytes: &[u8], from: &str, to: &str) -> Vec<u8> {
    let (from, to) = (from.as_bytes(), to.as_bytes());
    assert_eq!(from.len(), to.len());
    let mut out = bytes.to_vec();
    let mut i = 0;
    while i + from.len() <= out.len() {
        if &out[i..i + from.len()] == from {
            out[i..i + from.len()].copy_from_slice(to);
            i += from.len();
        } else {
            i += 1;
        }
    }
    out
}

/// A file another tool wrote whose symbol layer names a clip the file holds but the project
/// doesn't list: the symbol is read and shown (it was left out, the scene nearly empty), and a save
/// lists it with the clips.
#[test]
fn a_symbol_whose_clip_the_project_doesnt_list_is_read_from_the_file() {
    let (mut p, state) = sample();
    let mut clip = p.scenes[0].clone();
    p.symbol_from_drawing(&mut clip, (p.width, p.height), 0, 0).unwrap();
    p.scenes[0] = clip;
    let bytes = write(&p, &state, NOW).unwrap();
    let (_, mut files) = unpack(&bytes);
    let sym = p.file.uuid(Kind::Object, p.symbols[0].clip.id);
    // the project's list names another clip in its place (one the file doesn't hold)
    let last = sym.chars().last().unwrap();
    let other = format!("{}{}", &sym[..sym.len() - 1], if last == '0' { '1' } else { '0' });
    let data = swapped(&files["data"], &sym, &other);
    files.insert("data".into(), data);
    let listed: Vec<String> =
        tables(&files["data"])["res_anim_clips"].iter().filter_map(|r| r[0].as_text().map(str::to_owned)).collect();
    assert!(!listed.contains(&sym) && listed.contains(&other), "{listed:?}");
    let back = read(&pack(&files)).unwrap();
    assert!(!back.skipped.iter().any(|(k, _)| k == "symbol layer of a clip not read"), "{:?}", back.skipped);
    let q = &back.project;
    assert_eq!(q.symbols.len(), 1);
    assert_eq!(q.file.uuid(Kind::Object, q.symbols[0].clip.id), sym);
    assert_eq!(q.symbols[0].clip.layers.len(), p.symbols[0].clip.layers.len());
    let l = &q.scenes[0].layers[0].drawings[0].layers[0];
    assert_eq!(l.symbol.as_ref().map(|u| u.clip), Some(q.symbols[0].clip.id));
    assert_eq!(l.pixels, p.scenes[0].layers[0].drawings[0].layers[0].pixels);
    // saved: listed with the clips again
    let again = write(q, &back.state, NOW).unwrap();
    let (_, files) = unpack(&again);
    let listed: Vec<String> =
        tables(&files["data"])["res_anim_clips"].iter().filter_map(|r| r[0].as_text().map(str::to_owned)).collect();
    assert!(listed.contains(&sym), "{listed:?}");
    assert_eq!(read(&again).unwrap().project.symbols.len(), 1);
}

#[test]
fn a_new_clip_and_a_symbol_row_put_in_from_the_library_round_trip() {
    let mut p = Project::new("Library", 40, 20, 24);
    let id = p.new_clip("Walk", (80, 40), 12);
    let mut d = p.new_drawing(1, 2);
    d.layers[0].pixels.paste(10, 10, 4, 4, &[255, 0, 0, 255].repeat(16));
    p.symbol_mut(id).unwrap().clip.layers[0].drawings.push(d);
    p.new_clip("Unnamed", (16, 16), 24);
    let mut scene = p.scenes[0].clone();
    let at = crate::clips::InsertAt {
        selected: Some(0),
        frame: 3,
        first_frame: false,
        drawing_length: 1,
        whole_canvas: false,
    };
    p.insert_symbol_row(&mut scene, (40, 20), id, at).unwrap();
    p.scenes[0] = scene;
    let bytes = write(&p, &crate::projfile::EditState::default(), NOW).unwrap();
    let back = read(&bytes).unwrap().project;
    let names: Vec<&str> = back.symbols.iter().map(|s| s.clip.name.as_str()).collect();
    assert_eq!(names, ["Walk", "Unnamed"]);
    let fresh = back.symbols.iter().find(|s| s.clip.name == "Unnamed").unwrap();
    assert_eq!((fresh.width, fresh.height, fresh.clip.layers.len()), (16, 16, 1));
    assert!(fresh.clip.layers[0].drawings.is_empty());
    let row = &back.scenes[0].layers[0];
    assert_eq!(row.name, "Walk");
    // two frames at 12 fps: four at 24, from frame 3
    assert_eq!((row.drawings[0].start, row.drawings[0].length), (3, 4));
    let l = &row.drawings[0].layers[0];
    let walk = back.symbols.iter().find(|s| s.clip.name == "Walk").unwrap().clip.id;
    assert_eq!(l.symbol.as_ref().map(|u| u.clip), Some(walk));
    assert_eq!(l.transform.pivot, Some(crate::geom::Vec2::new(12.0, 12.0)));
    assert_eq!(l.transform.position, crate::geom::Vec2::new(20.0, 10.0));
}

#[test]
fn library_folders_are_written_as_the_app_writes_them_and_read_back() {
    use crate::folders::FolderItem;
    let mut p = Project::new("Folders", 40, 20, 24);
    let walk = p.new_clip("Walk", (40, 20), 24);
    let run = p.new_clip("Run", (40, 20), 24);
    let f = p.new_folder("Cycles", None, 1_763_547_630_457);
    let g = p.new_folder("", Some(f), 1_763_547_631_000);
    p.move_to_folder(&[FolderItem::Clip(walk)], Some(g), 1_763_547_632_001);
    let bytes = write(&p, &crate::projfile::EditState::default(), NOW).unwrap();
    let (_, files) = unpack(&bytes);
    let db = sqlite::open(&files["data"]).unwrap();
    let sql = db.tables().into_iter().find(|(n, _)| n == "folders").unwrap().1;
    assert_eq!(
        sql,
        "CREATE TABLE \"folders\" (\"id\" TEXT PRIMARY KEY NOT NULL, \"name\" TEXT NOT NULL, \"lMD\" DATETIME NOT NULL, \
         \"children\" BLOB NOT NULL, \"otherData\" BLOB)"
    );
    let rows = &tables(&files["data"])["folders"];
    let uuid = |id| p.file.uuid(Kind::Object, id);
    let row_of = |id| rows.iter().find(|r| r[0] == Cell::Text(uuid(id))).unwrap().clone();
    let cycles = row_of(f);
    assert_eq!(cycles[1], Cell::Text("Cycles".into()));
    // changed when the sub-folder went in, to the millisecond, UTC
    assert_eq!(cycles[2], Cell::Text("2025-11-19 10:20:31.000".into()));
    assert_eq!(cycles[3], Cell::Blob(format!("[\"{}\"]", uuid(g)).into_bytes()));
    assert_eq!(cycles[4], Cell::Blob(br#"{"cD":"2025-11-19T10:20:30Z"}"#.to_vec()));
    let sub = row_of(g);
    assert_eq!(sub[3], Cell::Blob(format!("[\"{}\"]", uuid(walk)).into_bytes()));
    assert_eq!(sub[2], Cell::Text("2025-11-19 10:20:32.001".into()));
    let id = uuid(f);
    assert_eq!(id, id.to_uppercase());
    // read back: the same tree, the same names and dates
    let back = read(&bytes).unwrap().project;
    let by_name = |n: &str| back.folders.iter().find(|x| x.name == n).unwrap();
    let (cycles, sub) = (by_name("Cycles"), by_name(""));
    let walk_back = back.symbols.iter().find(|s| s.clip.name == "Walk").unwrap().clip.id;
    assert_eq!(cycles.children, [FolderItem::Folder(sub.id)]);
    assert_eq!(sub.children, [FolderItem::Clip(walk_back)]);
    assert_eq!((cycles.modified, cycles.created), (1_763_547_631_000, 1_763_547_630));
    assert_eq!(back.folder_items(None).len(), 2, "the folder and Run at the root");
    assert!(
        back.folder_items(None)
            .iter()
            .any(|i| matches!(i, FolderItem::Clip(c) if back.symbol(*c).unwrap().clip.name == "Run"))
    );
    let _ = run;
    // written again, the same rows
    let again = write(&back, &crate::projfile::EditState::default(), NOW).unwrap();
    assert_eq!(sorted(&tables(&unpack(&again).1["data"])["folders"]), sorted(rows));
}

#[test]
fn a_folder_row_that_cannot_be_read_holds_nothing_and_never_stops_the_project() {
    let mut p = Project::new("Folders", 40, 20, 24);
    p.new_folder("Odd", None, 0);
    let bytes = write(&p, &crate::projfile::EditState::default(), NOW).unwrap();
    let (_, mut files) = unpack(&bytes);
    // the folder's list and date made broken, and a project without the table at all
    let db = sqlite::open(&files["data"]).unwrap();
    let mut specs: Vec<(String, String, Vec<Vec<Cell>>)> =
        db.tables().into_iter().map(|(n, sql)| (n.clone(), sql, db.table(&n).unwrap().rows)).collect();
    for (name, _, rows) in &mut specs {
        if name == "folders" {
            for r in rows.iter_mut() {
                r[2] = Cell::Text("not a date".into());
                r[3] = Cell::Blob(b"{oops".to_vec());
                r[4] = Cell::Blob(b"7".to_vec());
            }
        }
    }
    let rebuilt = |specs: &[(String, String, Vec<Vec<Cell>>)]| {
        let tables: Vec<sqlitewrite::NewTable> = specs
            .iter()
            .map(|(n, sql, rows)| sqlitewrite::NewTable {
                sql: Some(sql.as_str()),
                ..sqlitewrite::NewTable::new(n, &[], &[0], rows.clone())
            })
            .collect();
        sqlitewrite::write(&tables)
    };
    files.insert("data".into(), rebuilt(&specs));
    let back = read(&pack(&files)).unwrap().project;
    assert_eq!(back.folders.len(), 1);
    let odd = &back.folders[0];
    assert!(odd.children.is_empty());
    assert_eq!((odd.name.as_str(), odd.modified, odd.created), ("Odd", 0, 0));
    specs.retain(|(n, _, _)| n != "folders");
    files.insert("data".into(), rebuilt(&specs));
    assert!(read(&pack(&files)).unwrap().project.folders.is_empty());
}

/// The sample with two text layers on its second row's drawing: a red, white-stroked, centred
/// title wrapping to 120 px in the interface font, its size and trim keyed, moved to (20, 10); and
/// a plain one with every default.
fn text_sample() -> (Project, EditState) {
    use crate::easing::Easing;
    use crate::keyframes::{self, KeyValue};
    use crate::text::{self, TextAlign, TextArt};
    let (mut p, state) = sample();
    let title = TextArt {
        text: "Hi\nyou".into(),
        colour: Rgba::new(1.0, 0.0, 0.0, 1.0),
        stroke_colour: Rgba::WHITE,
        stroke_width: 0.05,
        align: TextAlign::Center,
        font: "System Font Bold".into(),
        size: 30.0,
        wrap: true,
        width: 120.0,
        ..TextArt::default()
    };
    let mut a = p.new_text_layer("Title", title);
    a.transform.position = crate::geom::Vec2::new(20.0, 10.0);
    let e = Easing::default();
    let fs = a.keyframes.channel_mut(text::FONT_SIZE, keyframes::FLOAT).unwrap();
    fs.set(0, KeyValue::Float(30.0), &e);
    fs.set(4, KeyValue::Float(20.0), &e);
    let et = a.keyframes.channel_mut(text::END_TRIM, keyframes::FLOAT).unwrap();
    et.set(0, KeyValue::Float(0.5), &e);
    et.set(4, KeyValue::Float(1.0), &e);
    a.redraw();
    let b = p.new_text_layer("Plain", TextArt { text: "ok".into(), ..TextArt::default() });
    let layers = &mut p.scenes[0].layers[1].drawings[0].layers;
    layers.insert(0, b);
    layers.insert(0, a);
    (p, state)
}

fn text_layers(p: &Project) -> Vec<&crate::project::DrawingLayer> {
    let all = p.scenes.iter().flat_map(|c| &c.layers).flat_map(|r| &r.drawings).flat_map(|d| &d.layers);
    all.filter(|l| l.is_text()).collect()
}

#[test]
fn text_layers_round_trip() {
    let (p, state) = text_sample();
    let bytes = write(&p, &state, NOW).unwrap();
    let back = read(&bytes).unwrap();
    assert!(back.skipped.is_empty(), "{:?}", back.skipped);
    let (was, now) = (text_layers(&p), text_layers(&back.project));
    assert_eq!(now.len(), 2);
    for (a, b) in was.iter().zip(&now) {
        assert_eq!((&a.name, &a.text, &a.keyframes, a.transform), (&b.name, &b.text, &b.keyframes, b.transform));
        assert_eq!(a.pixels, b.pixels, "{}", a.name);
        assert!(!b.pixels.is_clear(), "{} is drawn", b.name);
    }
    // the records: the current form, defaults left out, the keys under their own ids
    let rec = kind_records(&bytes, 2);
    let (plain, title) = (&rec[0], &rec[1]);
    assert_eq!((&plain["v"], &plain["t"], &plain["fS"]), (&json!(5), &json!("ok"), &json!(100)));
    for k in ["co", "sC", "sW", "al", "fN", "li", "le", "eT", "lBM", "lBW", "op", "bM", "K", "ty", "wg", "st"] {
        assert!(plain.get(k).is_none(), "{k} in {plain}");
    }
    assert!(plain["tf"]["p"].is_array());
    assert_eq!((&title["t"], &title["al"], &title["fN"]), (&json!("Hi\nyou"), &json!(1), &json!("System Font Bold")));
    assert_eq!((&title["lBM"], &title["lBW"], &title["co"]["r"]), (&json!(1), &json!(120), &json!(1)));
    assert_eq!(title["sC"], json!({"r": 1, "g": 1, "b": 1, "a": 1}));
    assert_eq!(title["tf"]["p"], json!([20, 10]));
    let ids: Vec<&str> = title["K"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(ids, ["fs", "et"]);
    // saved again unchanged, the records are the same; a change writes only what changed
    let again = write(&back.project, &back.state, NOW + 60).unwrap();
    assert_eq!(kind_records(&again, 2), rec);
    let mut edited = back.project.clone();
    let l = edited.scenes[0].layers[1].drawings[0].layers.iter_mut().find(|l| l.name == "Plain").unwrap();
    if let Some(art) = l.text.as_mut() {
        art.text = "okay".into();
        art.align = crate::text::TextAlign::Right;
    }
    let changed = kind_records(&write(&edited, &back.state, NOW + 120).unwrap(), 2);
    assert_eq!(changed[0]["Id"], plain["Id"]);
    assert_eq!((&changed[0]["t"], &changed[0]["al"]), (&json!("okay"), &json!(2)));
    assert_eq!(changed[1], rec[1]);
}

#[test]
fn a_keyed_text_layer_shows_each_frame_as_its_keys_say() {
    let (p, _) = text_sample();
    let mut long = p.scenes[0].clone();
    long.layers[1].drawings[0].length = 5;
    let start = long.layers[1].drawings[0].start;
    let at = |f: u32| {
        let shown = p.with_symbols_at(&long, f, (p.width, p.height));
        shown.layers[1].drawings[0].layers.iter().find(|l| l.name == "Title").unwrap().clone()
    };
    let (first, last) = (at(start), at(start + 4));
    let laid = |l: &crate::project::DrawingLayer| l.text.as_ref().unwrap().laid.clone();
    assert_eq!((laid(&first).size, laid(&last).size), (30.0, 20.0));
    // half the characters at first ("Hi\n" of "Hi\nyou"): two lines, the second empty
    let lines = |l: &crate::project::DrawingLayer| laid(l).lines.iter().map(|x| x.glyphs.len()).collect::<Vec<_>>();
    assert_eq!(lines(&first), [2, 0]);
    assert_eq!(lines(&last), [2, 3]);
    assert_ne!(first.pixels, last.pixels);
}

#[test]
fn older_text_layers_read_and_change_to_the_current_form() {
    let (p, state) = text_sample();
    let bytes = write(&p, &state, NOW).unwrap();
    let key = |f: i64, vl: Value| json!({"v": 1, "f": f, "vl": vl, "e": {"md": 2, "tp": 0}});
    let one = |vl: Value| json!({"v": 1, "k": [key(0, vl)]});
    let older = with_kind_records(&bytes, 2, |j| {
        if j["Na"] != json!("Plain") {
            return;
        }
        let m = j.as_object_mut().unwrap();
        for k in ["t", "fS", "tf", "op", "K"] {
            m.remove(k);
        }
        let still = json!({"v": 1, "vl": 0, "i": 0, "o": 0});
        let black = json!({"r": 0, "g": 0, "b": 0, "a": 1});
        m.insert("v".into(), json!(3));
        m.insert("op".into(), one(json!(1)));
        m.insert("bM".into(), json!(0));
        m.insert(
            "tf".into(),
            json!({"v": 1, "pX": one(still.clone()), "pY": one(still), "r": one(json!(0)), "sX": one(json!(1)),
                "sY": one(json!(1)), "pi": [0, 0], "aU": false}),
        );
        m.insert("t".into(), json!("Go"));
        m.insert("co".into(), one(black.clone()));
        m.insert("sC".into(), one(black));
        m.insert("sW".into(), one(json!(0)));
        m.insert("al".into(), json!(1));
        m.insert("ty".into(), json!("System Font"));
        m.insert("wg".into(), json!(800));
        m.insert("st".into(), json!(0));
        m.insert("fS".into(), json!({"v": 1, "k": [key(0, json!(40)), key(10, json!(60))]}));
        m.insert("li".into(), one(json!(1)));
        m.insert("le".into(), one(json!(0)));
        m.insert("eT".into(), one(json!(1)));
        m.insert("lBM".into(), json!(0));
        m.insert("lBW".into(), json!(0));
    });
    let back = read(&older).unwrap();
    assert!(back.skipped.is_empty(), "{:?}", back.skipped);
    let l = text_layers(&back.project).into_iter().find(|l| l.name == "Plain").unwrap();
    let art = l.text.as_ref().unwrap();
    assert_eq!((art.text.as_str(), art.font.as_str(), art.size), ("Go", "System Font ExtraBold", 40.0));
    assert_eq!(art.align, crate::text::TextAlign::Center);
    let ids: Vec<&str> = l.keyframes.channels.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["fs"]);
    assert!(!l.pixels.is_clear());
    // saved unchanged, the older record stays as it was
    let rec = kind_records(&write(&back.project, &back.state, NOW).unwrap(), 2);
    assert_eq!((&rec[0]["v"], &rec[0]["ty"]), (&json!(3), &json!("System Font")));
    // changed, it is written in the current form with its keys
    let mut edited = back.project.clone();
    let l = edited.scenes[0].layers[1].drawings[0].layers.iter_mut().find(|l| l.name == "Plain").unwrap();
    l.name = "Go".into();
    l.text.as_mut().unwrap().letter_spacing = 0.25;
    let written = write(&edited, &back.state, NOW).unwrap();
    let rec = kind_records(&written, 2);
    let r = rec.iter().find(|r| r["Na"] == json!("Go")).unwrap();
    assert_eq!((&r["v"], &r["fN"], &r["fS"]), (&json!(5), &json!("System Font ExtraBold"), &json!(40)));
    assert_eq!((&r["le"], &r["al"]), (&json!(0.25), &json!(1)));
    for k in ["ty", "wg", "st", "co", "sC", "sW", "li", "eT", "lBM", "lBW", "op", "bM"] {
        assert!(r.get(k).is_none(), "{k} in {r}");
    }
    assert!(r["tf"]["p"].is_array());
    let ids: Vec<&str> = r["K"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(ids, ["fs"]);
    let reread = read(&written).unwrap().project;
    let of = |p: &Project| {
        text_layers(p).into_iter().find(|l| l.name == "Go").map(|l| (l.text.clone(), l.keyframes.clone()))
    };
    assert_eq!(of(&reread), of(&edited));
}

#[test]
fn newer_text_records_are_kept_as_read() {
    let (p, state) = text_sample();
    let bytes = write(&p, &state, NOW).unwrap();
    let newer = with_kind_records(&bytes, 2, |j| {
        if j["Na"] == json!("Plain") {
            j["v"] = json!(6);
            j["zz"] = json!("future");
        }
    });
    let back = read(&newer).unwrap();
    assert_eq!(text_layers(&back.project).len(), 1);
    assert!(back.skipped.iter().any(|s| s.0.contains("text layer")), "{:?}", back.skipped);
    let rec = kind_records(&write(&back.project, &back.state, NOW).unwrap(), 2);
    let kept = rec.iter().find(|r| r["Na"] == json!("Plain")).unwrap();
    assert_eq!((&kept["v"], &kept["zz"]), (&json!(6), &json!("future")));
}

/// The sample with a camera row on top of its first scene (keyed to move along), and its state.
fn camera_sample() -> (Project, EditState) {
    let (mut p, state) = sample();
    let (w, h) = (p.width, p.height);
    let mut cam = p.new_camera_row((w, h));
    let mut pos = crate::keyframes::Channel::new(crate::keyframes::POSITION, crate::keyframes::POINT);
    let point = |x: f32, y: f32| crate::keyframes::KeyValue::Point {
        at: crate::geom::Vec2::new(x, y),
        inward: crate::geom::Vec2::ZERO,
        outward: crate::geom::Vec2::ZERO,
    };
    pos.set(0, point(80.0, 45.0), &crate::easing::Easing::default());
    pos.set(9, point(88.0, 45.0), &crate::easing::Easing::default());
    cam.keyframes.channels.push(pos);
    p.scenes[0].layers.insert(0, cam);
    (p, state)
}

/// The first scene's records in written project `bytes`.
fn first_scene(p: &Project, bytes: &[u8]) -> SceneRecords {
    let (_, files) = unpack(bytes);
    records(&files[&format!("Animations/{}.tsanim", p.file.uuid(Kind::Object, p.scenes[0].id))])
}

#[test]
fn a_camera_is_written_as_the_app_writes_one_and_read_back() {
    let (p, state) = camera_sample();
    let bytes = write(&p, &state, NOW).unwrap();
    let cams = kind_records(&bytes, 6);
    assert_eq!(cams.len(), 1);
    let c = &cams[0];
    // the current record: version 2, the short transform, the resolution, the defaults left out
    assert_eq!((&c["v"], &c["re"], &c["Na"]), (&json!(2), &json!({"w": 160, "h": 90}), &json!("Camera")));
    assert_eq!((&c["tf"]["p"], &c["tf"]["pv"]), (&json!([80, 45]), &json!([80, 45])));
    assert!(c.get("oD").is_none() && c.get("aD").is_none() && c.get("pO").is_none(), "{c}");
    assert!(c["K"].as_array().is_some_and(|k| k.iter().any(|v| v == "pos")), "{c}");
    // the scene names it, and lists it on top
    let scene = first_scene(&p, &bytes);
    let id = c["Id"].as_str().unwrap();
    assert_eq!(scene.clip["cL"], json!(id));
    assert_eq!(scene.clip["lO"].as_array().and_then(|l| l.last()), Some(&json!(id)));
    // read back: the same camera on the same row, its keys too; written again, untouched
    let back = read(&bytes).unwrap();
    assert!(back.skipped.is_empty(), "{:?}", back.skipped);
    let row = &back.project.scenes[0].layers[0];
    assert_eq!(row.camera, p.scenes[0].layers[0].camera);
    assert_eq!((row.transform, &row.keyframes), (p.scenes[0].layers[0].transform, &p.scenes[0].layers[0].keyframes));
    let again = write(&back.project, &back.state, NOW + 60).unwrap();
    assert_eq!(kind_records(&again, 6), cams);
}

#[test]
fn a_cameras_changes_are_written_over_its_record_and_the_scene_forgets_a_deleted_one() {
    let (p, state) = camera_sample();
    let bytes = write(&p, &state, NOW).unwrap();
    // an older record as the bundled sample keeps it: version 1, the long transform, keys inside,
    // a key the app adds that we don't use
    let older = with_kind_records(&bytes, 6, |j| {
        let m = j.as_object_mut().unwrap();
        m.insert("v".into(), json!(1));
        m.remove("K");
        m.insert(
            "tf".into(),
            json!({"v": 1, "pi": [80, 45], "aU": true,
                "pX": {"v": 1, "k": [{"v": 1, "f": 0, "vl": {"v": 1, "vl": 80, "i": 0, "o": 0}, "e": {"md": 2, "tp": 0}},
                                     {"v": 1, "f": 19, "vl": {"v": 1, "vl": -100, "i": 0, "o": 0}, "e": {"md": 2, "tp": 0}}]},
                "pY": {"v": 1, "k": [{"v": 1, "f": 0, "vl": {"v": 1, "vl": 45, "i": 0, "o": 0}, "e": {"md": 2, "tp": 0}}]},
                "r": {"v": 1, "k": [{"v": 1, "f": 0, "vl": 0, "e": {"md": 2, "tp": 0}}]},
                "sX": {"v": 1, "k": [{"v": 1, "f": 0, "vl": 1.5, "e": {"md": 2, "tp": 0}}]},
                "sY": {"v": 1, "k": [{"v": 1, "f": 0, "vl": 1.5, "e": {"md": 2, "tp": 0}}]}}),
        );
        m.insert("oD".into(), json!(0.75));
        m.insert("aD".into(), json!(true));
        m.insert("zQ".into(), json!(7));
    });
    let opened = read(&older).unwrap();
    let mut p = opened.project.clone();
    let clip = &p.scenes[0];
    let row = &clip.layers[0];
    let cam = row.camera.unwrap();
    assert_eq!((cam.darkening, cam.always_darken, cam.width, cam.height), (0.75, true, 160, 90));
    // the long transform's keys read: the camera scaled 1.5 and moving left until frame 20
    let (_, m) = clip.camera_at(20).unwrap();
    let corner = m.apply(crate::geom::Vec2::ZERO);
    assert!((corner.x - (-100.0 - 120.0)).abs() < 1e-3 && (corner.y - (45.0 - 67.5)).abs() < 1e-3, "{corner:?}");
    // the scene runs to the camera's latest key as kept (19), past the drawings
    assert_eq!(clip.length(), 19);
    // unchanged, the record comes back as it was
    let same = write(&p, &opened.state, NOW + 60).unwrap();
    assert_eq!(kind_records(&same, 6), kind_records(&older, 6));
    // changed: the size and the darkening written over it, the rest kept
    if let Some(c) = p.scenes[0].layers[0].camera.as_mut() {
        c.width = 32;
        c.darkening = 0.5;
        c.always_darken = false;
    }
    let changed = write(&p, &opened.state, NOW + 60).unwrap();
    let c = &kind_records(&changed, 6)[0];
    assert_eq!((&c["v"], &c["re"], &c["zQ"]), (&json!(1), &json!({"w": 32, "h": 90}), &json!(7)));
    assert!(c.get("oD").is_none() && c.get("aD").is_none(), "{c}");
    assert_eq!(c["tf"]["pX"]["k"][1]["f"], json!(19));
    // deleted: its record goes and the scene names no camera
    p.scenes[0].layers.remove(0);
    let gone = write(&p, &opened.state, NOW + 60).unwrap();
    assert!(kind_records(&gone, 6).is_empty());
    assert_eq!(first_scene(&p, &gone).clip["cL"], Value::Null);
    // a newer camera is kept as it is and not shown
    let newer = with_kind_records(&bytes, 6, |j| {
        j.as_object_mut().unwrap().insert("v".into(), json!(3));
    });
    let o = read(&newer).unwrap();
    assert!(o.project.scenes[0].camera_row().is_none());
    assert!(o.skipped.iter().any(|(k, _)| k == "camera from a newer version"), "{:?}", o.skipped);
    assert_eq!(kind_records(&write(&o.project, &o.state, NOW).unwrap(), 6), kind_records(&newer, 6));
}

#[test]
fn a_scenes_thumbnail_shows_what_its_camera_frames_filling_the_picture() {
    use super::write::render_frame;
    let mut p = Project::new("t", 100, 80, 24);
    let red = [255u8, 0, 0, 255].repeat(50 * 80);
    let green = [0u8, 255, 0, 255].repeat(50 * 80);
    let px = &mut p.scenes[0].layers[0].drawings[0].layers[0].pixels;
    px.paste(0, 0, 50, 80, &red);
    px.paste(50, 0, 50, 80, &green);
    let at = |img: &[u8], w: u32, x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        [img[i], img[i + 1], img[i + 2]]
    };
    let without = render_frame(&p, &p.scenes[0], 1, 50, 40);
    assert_eq!((at(&without, 50, 5, 20), at(&without, 50, 45, 20)), ([255, 0, 0], [0, 255, 0]));
    // a square camera over the right half's middle: green everywhere, filling the wide picture
    let mut cam = p.new_camera_row((100, 80));
    if let Some(c) = cam.camera.as_mut() {
        (c.width, c.height) = (40, 40);
    }
    cam.transform = cam.camera.unwrap().placed_on((150, 80));
    p.scenes[0].layers.insert(0, cam);
    let through = render_frame(&p, &p.scenes[0], 1, 50, 40);
    for x in [0, 25, 49] {
        assert_eq!(at(&through, 50, x, 20), [0, 255, 0], "{x}");
    }
}

/// A thumbnail of a frame of many packed pictures (a file as it opens) takes each picture's tiles
/// once, not again at each point it looks up through them (a thread keeps only a few at hand, so a
/// frame of many found them again at every read, slow enough to hold up each save), and shows what
/// the same frame painted here shows.
#[test]
fn a_thumbnail_of_many_packed_pictures_takes_each_ones_tiles_once() {
    use super::write::render_frame;
    use std::time::Instant;
    let (w, h) = (1200, 900);
    let mut p = Project::new("Many", w, h, 24);
    let mut d = p.new_drawing(1, 2);
    for k in 1..16 {
        d.layers.push(p.new_drawing_layer(&format!("Layer {}", k + 1)));
    }
    for (k, l) in d.layers.iter_mut().enumerate() {
        let k = k as u32;
        l.pixels.paste(
            (k * 65) as i32,
            (k * 50) as i32,
            160,
            120,
            &disc(160, 120, [(k * 15) as u8, 200, 255 - k as u8]),
        );
        l.opacity = if k.is_multiple_of(3) { 0.5 } else { 1.0 };
    }
    p.scenes[0].layers[0].drawings = vec![d];
    let back = read(&write(&p, &EditState::default(), NOW).unwrap()).unwrap().project;
    let layers = &back.scenes[0].layers[0].drawings[0].layers;
    assert_eq!(layers.len(), 16);
    assert!(layers.iter().all(|l| !l.pixels.is_unpacked()), "all still packed");
    // 150 x 113 from 1200 x 900: 16 points a pixel, each through the 16 pictures
    let before = crate::raster::found_again_here();
    let t = Instant::now();
    let packed = render_frame(&back, &back.scenes[0], 1, 150, 113);
    let packed_ms = t.elapsed().as_secs_f64() * 1000.0;
    let found_again = crate::raster::found_again_here() - before;
    let t = Instant::now();
    let painted = render_frame(&p, &p.scenes[0], 1, 150, 113);
    let painted_ms = t.elapsed().as_secs_f64() * 1000.0;
    println!(
        "16 packed pictures of 1200 x 900 into 150 x 113: {packed_ms:.0} ms, tiles found again {found_again} times on this thread; painted here: {painted_ms:.0} ms"
    );
    assert!(found_again < 100, "tiles found again {found_again} times (at every point: millions)");
    assert!(packed == painted, "the same thumbnail");
    let corner = &packed[..4];
    assert!(packed.chunks(4).any(|px| px != corner), "the pictures show");
}

#[test]
fn transform_layers_and_the_transform_hierarchy_are_written_and_read_back() {
    let (mut p, state) = sample();
    let (w, h) = (p.width, p.height);
    let mut t = p.new_transform_row((w, h));
    t.transform.position = crate::geom::Vec2::new(30.0, 20.0);
    let (tid, rid) = (t.id, p.scenes[0].layers[0].id);
    p.scenes[0].layers.insert(0, t);
    p.scenes[0].hierarchy.add(tid, None, 0);
    p.scenes[0].hierarchy.add(rid, Some(tid), 0);
    p.scenes[0].settle_groups();
    let bytes = write(&p, &state, NOW).unwrap();
    let ts = kind_records(&bytes, 8);
    assert_eq!(ts.len(), 1);
    let r = &ts[0];
    // version 2, "Transform", its short transform, its box: 0.4 of the 90-pixel side round its origin
    assert_eq!((&r["v"], &r["Na"], &r["tf"]["p"]), (&json!(2), &json!("Transform"), &json!([30, 20])));
    assert_eq!(r["bo"], json!({"o": [-18, -18], "s": [36, 36]}));
    // the scene's hierarchy: the transform layer a root, the row under it, by UUID
    let scene = first_scene(&p, &bytes);
    let (tu, ru) = (p.file.uuid(Kind::Object, tid), p.file.uuid(Kind::Object, rid));
    assert_eq!(scene.clip["tH"], json!({"v": 1, "r": [tu], "c": [tu, [ru]]}));
    // read back: the same layer and links; the row follows it; written again, untouched
    let back = read(&bytes).unwrap();
    assert!(back.skipped.is_empty(), "{:?}", back.skipped);
    let c = &back.project.scenes[0];
    let (bt, br) = (&c.layers[0], &c.layers[1]);
    assert_eq!(
        (bt.transform_layer, bt.transform),
        (p.scenes[0].layers[0].transform_layer, p.scenes[0].layers[0].transform)
    );
    assert_eq!((c.hierarchy.roots.clone(), c.hierarchy.children_of(bt.id).to_vec()), (vec![bt.id], vec![br.id]));
    assert!(br.followed.is_some() && bt.drawings.is_empty());
    let again = write(&back.project, &back.state, NOW + 60).unwrap();
    assert_eq!(kind_records(&again, 8), ts);
    assert_eq!(first_scene(&back.project, &again).clip["tH"], scene.clip["tH"]);
    // the older record (version 1, its transform in channels) reads too
    let older = with_kind_records(&bytes, 8, |j| {
        let m = j.as_object_mut().unwrap();
        m.insert("v".into(), json!(1));
        m.insert(
            "tf".into(),
            json!({"v": 1, "pX": {"v": 1, "k": [{"v": 1, "f": 0, "vl": 12.0}]}, "pY": {"v": 1, "k": [{"v": 1, "f": 0, "vl": 8.0}]},
                   "r": {"v": 1, "k": [{"v": 1, "f": 0, "vl": 0.0}]}, "sX": {"v": 1, "k": [{"v": 1, "f": 0, "vl": 1.0}]},
                   "sY": {"v": 1, "k": [{"v": 1, "f": 0, "vl": 1.0}]}, "pi": [0, 0], "aU": true}),
        );
    });
    let old = read(&older).unwrap();
    let ot = &old.project.scenes[0].layers[0];
    assert_eq!(
        (ot.transform.position, ot.transform_layer.map(|t| t.bounds)),
        (crate::geom::Vec2::new(12.0, 8.0), Some([-18.0, -18.0, 36.0, 36.0]))
    );
    // a parent the file names but doesn't hold takes its list along
    let gone = with_clip_record(&bytes, |c| {
        c["tH"] = json!({"v": 1, "r": ["NOT-THERE"], "c": ["NOT-THERE", [ru], tu, []]});
    });
    let g = read(&gone).unwrap();
    assert!(
        g.project.scenes[0].hierarchy.is_empty() && g.project.scenes[0].layers.iter().all(|r| r.followed.is_none())
    );
}

/// `bytes` with every scene's record changed by `f`.
fn with_clip_record(bytes: &[u8], f: impl Fn(&mut Value)) -> Vec<u8> {
    let (folder, mut files) = unpack(bytes);
    for (_, file) in files.iter_mut().filter(|(k, _)| k.ends_with(".tsanim")) {
        let all = tables(file);
        let mut clip: Value = serde_json::from_slice(all["animationClip"][0][1].as_bytes().unwrap()).unwrap();
        f(&mut clip);
        let layers = all["layers"].clone();
        *file = scene_database(&clip, layers, all["drawings"].clone(), Vec::new(), Vec::new());
    }
    let mut zip = ZipWriter::new(NOW);
    zip.folder(&folder);
    let mut paths: Vec<&String> = files.keys().collect();
    paths.sort();
    for path in paths {
        zip.file(&format!("{folder}/{path}"), &files[path]);
    }
    zip.finish()
}

#[test]
fn frame_markers_are_written_and_read_back() {
    use crate::markers::FrameMarker;
    let (mut p, state) = sample();
    let walk = FrameMarker {
        start: 3,
        end: 7,
        comment: "walk".into(),
        colour: Some(Rgba::new(1.0, 0.5, 0.0, 1.0)),
        looped: true,
    };
    p.scenes[0].markers = vec![walk.clone(), FrameMarker::at(9)];
    let bytes = write(&p, &state, NOW).unwrap();
    let scene = first_scene(&p, &bytes);
    assert_eq!(
        scene.clip["ma"],
        json!([{"v": 1, "s": 3, "e": 7, "cm": "walk", "cl": {"r": 1.0, "g": 0.5, "b": 0.0}, "l": true},
               {"v": 1, "s": 9, "e": 9, "cm": "", "cl": null}])
    );
    let back = read(&bytes).unwrap();
    assert_eq!(back.project.scenes[0].markers, p.scenes[0].markers);
    // written again unchanged, then changed in place
    let again = write(&back.project, &back.state, NOW + 60).unwrap();
    assert_eq!(first_scene(&back.project, &again).clip["ma"], scene.clip["ma"]);
    let mut edited = back.project.clone();
    edited.scenes[0].markers.remove(1);
    let changed = write(&edited, &back.state, NOW + 120).unwrap();
    assert_eq!(first_scene(&edited, &changed).clip["ma"].as_array().map(Vec::len), Some(1));
    // an older scene record (before markers were kept) reads none
    let older = with_clip_record(&bytes, |c| c["v"] = json!(3));
    assert!(read(&older).unwrap().project.scenes[0].markers.is_empty());
}

#[test]
fn a_damaged_project_file_still_names_its_uuid_by_its_first_entry() {
    let (p, state) = sample();
    let bytes = write(&p, &state, NOW).unwrap();
    assert_eq!(folder_uuid(&bytes).as_deref(), Some(p.file.project.as_str()));
    // cut short: no list at its end, the first entry's header still names the folder
    let cut = &bytes[..200.min(bytes.len())];
    assert!(read(cut).is_err());
    assert_eq!(folder_uuid(cut).as_deref(), Some(p.file.project.as_str()));
    // its header gone too, or never a project's
    assert_eq!(folder_uuid(&bytes[..20]), None);
    assert_eq!(folder_uuid(b"not a project"), None);
    let mut zip = ZipWriter::new(NOW);
    zip.file("loose.txt", b"x");
    assert_eq!(folder_uuid(&zip.finish()), None, "no folder");
}

#[test]
fn the_papers_infinite_and_symbol_switches_are_read_written_and_kept_only_while_on() {
    // the first scene's paper (the project holds symbol clips too)
    let paper_of = |p: &Project, bytes: &[u8]| {
        let (_, files) = unpack(bytes);
        let uuid = p.file.uuid(Kind::Object, p.scenes[0].id);
        let scene = records(&files[&format!("Animations/{uuid}.tsanim")]);
        scene.layers.values().find(|(kind, _)| *kind == 11).map(|(_, j)| j.clone()).unwrap()
    };
    // a new scene's paper: a page, not in symbols, neither key written
    let (mut p, state) = sample();
    let paper = paper_of(&p, &write(&p, &state, NOW).unwrap());
    assert!(paper.get("if").is_none() && paper.get("iS").is_none(), "{paper}");
    // both on: written, read back
    p.scenes[0].background_infinite = true;
    p.scenes[0].background_in_symbols = true;
    let bytes = write(&p, &state, NOW).unwrap();
    let paper = paper_of(&p, &bytes);
    assert_eq!((&paper["if"], &paper["iS"]), (&json!(true), &json!(true)));
    let back = read(&bytes).unwrap().project;
    assert!(back.scenes[0].background_infinite && back.scenes[0].background_in_symbols);
    // read and written unchanged: kept; one turned off: its key gone, the other kept
    let again = paper_of(&back, &write(&back, &state, NOW).unwrap());
    assert_eq!((&again["if"], &again["iS"]), (&json!(true), &json!(true)));
    let mut edited = back.clone();
    edited.scenes[0].background_infinite = false;
    let bytes = write(&edited, &state, NOW).unwrap();
    let paper = paper_of(&edited, &bytes);
    assert!(paper.get("if").is_none(), "{paper}");
    assert_eq!(paper["iS"], json!(true));
    let back = read(&bytes).unwrap().project;
    assert!(!back.scenes[0].background_infinite && back.scenes[0].background_in_symbols);
}

/// A save given the last save's packs packs again only the pictures painted since, writes the
/// same file a save from scratch writes, and takes a fraction of its time (12 drawings of
/// 1920 × 1080 painted all over with noise, one painted again between saves).
#[test]
fn a_save_reusing_the_last_packs_packs_only_what_changed_and_writes_the_same_file() {
    use std::time::Instant;
    let (w, h) = (1920, 1080);
    let mut p = Project::new("Big", w, h, 24);
    let mut seed = 0x9e37_79b9_u32;
    let mut noise = |n: usize| -> Vec<u8> {
        (0..n)
            .map(|i| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                // premultiplied: each colour no more than its alpha
                if i % 4 == 3 { 255 } else { (seed >> 24) as u8 }
            })
            .collect()
    };
    let mut drawings = Vec::new();
    for k in 0..12 {
        let mut d = p.new_drawing(1 + k * 2, 2);
        d.layers[0].pixels.paste(0, 0, w, h, &noise((w * h * 4) as usize));
        drawings.push(d);
    }
    p.scenes[0].layers[0].drawings = drawings;
    let state = EditState::default();
    let t = Instant::now();
    let (first, packs) = write_reusing(&p, &state, 1_700_000_000, &Packs::default()).unwrap();
    let first_ms = t.elapsed().as_secs_f64() * 1000.0;
    assert_eq!((packs.len(), packs.fresh()), (12, 12));
    // the same file as a save from scratch
    assert_eq!(first, write(&p, &state, 1_700_000_000).unwrap());
    // one drawing painted again
    let fresh = noise(400 * 300 * 4);
    p.scenes[0].layers[0].drawings[5].layers[0].pixels.paste(100, 100, 400, 300, &fresh);
    let t = Instant::now();
    let whole = write(&p, &state, 1_700_000_100).unwrap();
    let whole_ms = t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    let (again, packs) = write_reusing(&p, &state, 1_700_000_100, &packs).unwrap();
    let again_ms = t.elapsed().as_secs_f64() * 1000.0;
    println!(
        "12 drawings 1920 x 1080: first save {first_ms:.0} ms; after one changed: from scratch {whole_ms:.0} ms, reusing {again_ms:.0} ms ({} of {} pictures packed, {} MB kept)",
        packs.fresh(),
        packs.len(),
        packs.bytes() >> 20
    );
    assert_eq!((packs.len(), packs.fresh()), (12, 1));
    assert_eq!(again, whole, "the same file");
    // read back: every picture as painted
    let back = read(&again).unwrap().project;
    for (a, b) in p.scenes[0].layers[0].drawings.iter().zip(&back.scenes[0].layers[0].drawings) {
        assert_eq!(a.layers[0].pixels.cropped(), b.layers[0].pixels.cropped());
    }
    assert!(again_ms < whole_ms * 0.75, "reusing {again_ms:.0} ms against {whole_ms:.0} ms from scratch");
}

/// After a save the pictures drawn on are backed by the bytes it packed: their copies (the undo
/// history's) share one, their tiles can be let go of (only the packed bytes stay, shared with
/// the save's packs), they read alike unpacked again, and the next save takes them as packed
/// without unpacking them.
#[test]
fn pictures_a_save_packed_are_backed_by_its_bytes_and_can_be_let_go_of() {
    let (w, h) = (640, 480);
    let mut p = Project::new("Backed", w, h, 24);
    let mut drawings = Vec::new();
    for k in 0..3u32 {
        let mut d = p.new_drawing(1 + k, 1);
        let px: Vec<u8> = (0..200 * 100).flat_map(|i| [(i % 251) as u8, k as u8 * 40, 9, 255]).collect();
        d.layers[0].pixels.paste(20 + k as i32 * 100, 30, 200, 100, &px);
        drawings.push(d);
    }
    p.scenes[0].layers[0].drawings = drawings;
    let painted: Vec<_> = p.scenes[0].layers[0].drawings.iter().map(|d| d.layers[0].pixels.clone()).collect();
    let state = EditState::default();
    let (first, mut packs) = write_reusing(&p, &state, 1_700_000_000, &Packs::default()).unwrap();
    let mut history = p.clone();
    let unshared = packs.bytes();
    let mut made = std::collections::HashMap::new();
    assert_eq!(packs.back(&mut p, &mut made), 3);
    // (the scene's thumbnail handed on holds them backed too, as the app's save has it)
    packs.back_thumbnails(&p);
    assert_eq!(packs.back(&mut history, &mut made), 3);
    assert_eq!(packs.back(&mut p, &mut made), 0, "backed already");
    assert!(unshared > 0 && packs.bytes() == 0, "the packed bytes are the pictures' now: {unshared}");
    for ((d, was), old) in
        p.scenes[0].layers[0].drawings.iter().zip(&painted).zip(&history.scenes[0].layers[0].drawings)
    {
        let r = &d.layers[0].pixels;
        assert!(r.packed_part().is_some() && r.is_unpacked() && r.stamp() == was.stamp());
        assert!(r.shares_all(&old.layers[0].pixels), "one picture for both copies");
        assert!(r.packed_part().unwrap().let_go());
        assert!(!r.is_unpacked());
    }
    // the next save, nothing changed: every picture taken as packed, none unpacked for it
    let (again, packs) = write_reusing(&p, &state, 1_700_000_000, &packs).unwrap();
    assert_eq!((packs.len(), packs.fresh()), (3, 0));
    assert_eq!(again, first);
    // (the scene's thumbnail is the one the save before drew: no picture read for it)
    let unpacked = p.scenes[0].layers[0].drawings.iter().filter(|d| d.layers[0].pixels.is_unpacked()).count();
    assert_eq!(unpacked, 0, "{unpacked} pictures unpacked by the save");
    // unpacked again, each as painted
    for (d, was) in p.scenes[0].layers[0].drawings.iter().zip(&painted) {
        assert_eq!(d.layers[0].pixels.cropped(), was.cropped());
    }
}

/// A file's pictures stay packed as it opens, and go back into a file written again without being
/// unpacked; unpacked, each is as painted. Twelve drawings of 1920 × 1080 noise: the open's time
/// against what unpacking them all (as every open did) adds.
#[test]
fn a_file_opens_with_its_pictures_packed_and_writes_them_back_without_unpacking() {
    use std::time::Instant;
    let (w, h) = (1920, 1080);
    let mut p = Project::new("Big", w, h, 24);
    let mut seed = 0x2545_f491_u32;
    let mut drawings = Vec::new();
    for k in 0..12 {
        let mut d = p.new_drawing(1 + k * 2, 2);
        let noise: Vec<u8> = (0..(w * h) as usize * 4)
            .map(|i| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                if i % 4 == 3 { 255 } else { (seed >> 24) as u8 }
            })
            .collect();
        d.layers[0].pixels.paste(0, 0, w, h, &noise);
        drawings.push(d);
    }
    p.scenes[0].layers[0].drawings = drawings;
    let bytes = write(&p, &EditState::default(), 1_700_000_000).unwrap();
    let t = Instant::now();
    let opened = read(&bytes).unwrap();
    let open_ms = t.elapsed().as_secs_f64() * 1000.0;
    let pictures: Vec<Raster> =
        opened.project.scenes[0].layers[0].drawings.iter().map(|d| d.layers[0].pixels.clone()).collect();
    assert_eq!(pictures.len(), 12);
    assert!(pictures.iter().all(|r| !r.is_unpacked()), "all still packed");
    let held = |rs: &[Raster]| rs.iter().map(Raster::painted_bytes).sum::<u64>() >> 20;
    assert_eq!(held(&pictures), 0, "no picture's pixels held yet");
    // written again as they were: none unpacked, the same pictures in the file
    let again = write(&opened.project, &opened.state, 1_700_000_100).unwrap();
    assert!(pictures.iter().all(|r| !r.is_unpacked()));
    // every one unpacked: what the open used to do on top, and the memory it held
    let t = Instant::now();
    for r in &pictures {
        r.pixel(0, 0);
    }
    let unpack_ms = t.elapsed().as_secs_f64() * 1000.0;
    let unpacked = held(&pictures);
    println!(
        "12 drawings 1920 x 1080: opened in {open_ms:.0} ms holding no pixels; unpacking them all: {unpack_ms:.0} ms and {unpacked} MB more"
    );
    assert!(unpacked >= 90, "{unpacked} MB");
    for (a, b) in p.scenes[0].layers[0].drawings.iter().zip(&pictures) {
        assert_eq!(a.layers[0].pixels.read_rect(a.layers[0].pixels.bounds()), b.read_rect(b.bounds()));
    }
    let back = read(&again).unwrap();
    for (a, b) in p.scenes[0].layers[0].drawings.iter().zip(&back.project.scenes[0].layers[0].drawings) {
        assert_eq!(a.layers[0].pixels.cropped(), b.layers[0].pixels.cropped());
    }
}

/// Pixels past the canvas (a selection dropped past the page) are saved as the file holds them,
/// the picture's area reaching past the canvas (its row's x and y negative), and read back whole,
/// then saved again alike.
#[test]
fn pixels_past_the_canvas_are_saved_and_read_back_whole() {
    let (mut p, state) = sample();
    let layer = &mut p.scenes[0].layers[1].drawings[0].layers[1];
    layer.pixels.paste_any(-12, -20, 20, 10, &[9, 8, 200, 255].repeat(20 * 10));
    let (id, want) = (layer.id, layer.pixels.content_bounds());
    let pixels = layer.pixels.read_rect_any(want);
    assert_eq!((want.x0, want.y0), (-12, -20));
    let bytes = write(&p, &state, NOW).unwrap();
    let (_, files) = unpack(&bytes);
    let db = sqlite::open(&files["data"]).unwrap();
    let shared = db.table("res_shared_textures").unwrap();
    let owner = p.file.uuid(Kind::Object, id);
    let row = shared.rows.iter().find(|r| shared.get(r, "ownerId") == Some(&Cell::Text(owner.clone()))).unwrap();
    assert_eq!(shared.get(row, "x"), Some(&Cell::Int(-12)));
    assert_eq!(shared.get(row, "y"), Some(&Cell::Int(-20)));
    assert_eq!(shared.get(row, "w"), Some(&Cell::Int(i64::from(want.width()))));
    let back = read(&bytes).unwrap();
    let r = &back.project.scenes[0].layers[1].drawings[0].layers[1].pixels;
    assert!(r.has_beyond());
    assert_eq!(r.content_bounds(), want);
    assert_eq!(r.read_rect_any(want), pixels);
    assert_eq!(pictures(&back.project), pictures(&p));
    let again = read(&write(&back.project, &back.state, NOW + 60).unwrap()).unwrap();
    let r = &again.project.scenes[0].layers[1].drawings[0].layers[1].pixels;
    assert_eq!((r.content_bounds(), r.read_rect_any(want)), (want, pixels));
}

#[test]
fn what_plugins_keep_in_a_project_is_written_once_there_is_some_and_read_back() {
    let (mut p, state) = sample();
    // nothing kept: no row
    let bytes = write(&p, &state, NOW).unwrap();
    let db = tables(&unpack(&bytes).1["data"]);
    assert!(!db["meta_d"].iter().any(|r| r[0] == Cell::Text("pD".into())));
    let first = read(&bytes).unwrap();
    assert!(first.project.plugin_data.is_empty());
    // kept: written as a new file and over one read, and read back whole
    let mut kept = serde_json::Map::new();
    kept.insert("poses".into(), json!([{ "angle": 1.5, "name": "Up" }]));
    p.plugin_data.insert("jane.rig".into(), kept.clone());
    let fresh = read(&write(&p, &state, NOW).unwrap()).unwrap();
    assert_eq!(fresh.project.plugin_data.get("jane.rig"), Some(&kept));
    let mut over = first.project;
    over.plugin_data.insert("jane.rig".into(), kept.clone());
    let bytes = write(&over, &first.state, NOW).unwrap();
    let mut back = read(&bytes).unwrap();
    assert_eq!(back.project.plugin_data, over.plugin_data);
    // changed and written again: one row, the new value; emptied: none
    back.project.plugin_data.get_mut("jane.rig").unwrap().insert("on".into(), json!(true));
    let bytes = write(&back.project, &back.state, NOW).unwrap();
    let db = tables(&unpack(&bytes).1["data"]);
    assert_eq!(db["meta_d"].iter().filter(|r| r[0] == Cell::Text("pD".into())).count(), 1);
    let mut again = read(&bytes).unwrap();
    assert_eq!(again.project.plugin_data["jane.rig"]["on"], json!(true));
    again.project.plugin_data.clear();
    let bytes = write(&again.project, &again.state, NOW).unwrap();
    let db = tables(&unpack(&bytes).1["data"]);
    assert!(!db["meta_d"].iter().any(|r| r[0] == Cell::Text("pD".into())));
}

#[test]
fn ids_marked_in_what_plugins_keep_name_the_same_objects_once_the_project_is_reopened() {
    let (mut p, state) = sample();
    // ids the reopened project gives its objects afresh: not those these had
    for _ in 0..50 {
        p.new_id();
    }
    let (row, layer) = (p.scenes[0].layers[1].id, p.scenes[0].layers[1].drawings[0].layers[0].id);
    let mut kept = serde_json::Map::new();
    kept.insert(
        "rig".into(),
        json!({ "row": { "$id": row }, "list": [{ "$id": layer }, { "$id": 987_654 }], "plain": 7, "$id": 3 }),
    );
    p.plugin_data.insert("jane.rig".into(), kept);
    let bytes = write(&p, &state, NOW).unwrap();
    // the file names them by their UUIDs
    let db = tables(&unpack(&bytes).1["data"]);
    let row_d = db["meta_d"].iter().find(|r| r[0] == Cell::Text("pD".into())).unwrap();
    let Cell::Blob(blob) = &row_d[1] else { panic!("{row_d:?}") };
    let text = String::from_utf8_lossy(blob);
    assert!(text.contains(&p.file.uuid(super::ids::Kind::Object, layer)), "{text}");
    // read back as the reopened objects' ids; one naming nothing, null; the rest as it was
    let back = read(&bytes).unwrap().project;
    let rig = &back.plugin_data["jane.rig"]["rig"];
    let (row2, layer2) = (back.scenes[0].layers[1].id, back.scenes[0].layers[1].drawings[0].layers[0].id);
    assert_eq!(rig["row"], json!({ "$id": row2 }));
    assert_eq!(rig["list"], json!([{ "$id": layer2 }, { "$id": null }]));
    assert_eq!((&rig["plain"], &rig["$id"]), (&json!(7), &json!(3)));
    // and the same once more, written from the reopened project
    let again = read(&write(&back, &state, NOW).unwrap()).unwrap().project;
    assert_eq!(
        again.plugin_data["jane.rig"]["rig"]["list"][0],
        json!({ "$id": again.scenes[0].layers[1].drawings[0].layers[0].id })
    );
}
