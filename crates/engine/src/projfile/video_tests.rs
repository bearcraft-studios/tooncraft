//! Videos, their clips (video rows and the movie's own sound) and the symbols showing them in
//! project files.

use std::sync::Arc;

use serde_json::{Value, json};

use super::ids::Kind;
use super::sound_tests::{NOW, records, table, unpack};
use super::sqlite::Value as Cell;
use super::*;
use crate::clips::InsertAt;
use crate::project::{Id, Project};

/// A project with a 2 s video at 29.97 fps (with sound) taken in: the video, its clip, and a row
/// showing it in the scene from frame 3.
fn with_video() -> (Project, Id, Id) {
    let mut p = Project::new("Film", 64, 48, 24);
    let v = p.add_video("beach", Arc::new(b"movie bytes".to_vec()), (320, 180), 29.97, 2.0).unwrap();
    let clip = p.new_video_clip(v, true).unwrap();
    let mut scene = p.scenes[0].clone();
    let at = InsertAt { selected: Some(0), frame: 3, first_frame: false, drawing_length: 1, whole_canvas: false };
    p.insert_symbol_row(&mut scene, (64, 48), clip, at).unwrap();
    p.scenes[0] = scene;
    (p, v, clip)
}

#[test]
fn a_video_taken_in_is_written_as_the_app_keeps_it() {
    let (p, v, clip) = with_video();
    let files = unpack(&write(&p, &EditState::default(), NOW).unwrap());
    let vid = p.file.uuid(Kind::Object, v);
    // the movie, its facts (every key), its row in the videos' table
    assert_eq!(files[&format!("Videos/{vid}.mov")], b"movie bytes");
    let meta: Value = serde_json::from_slice(&files[&format!("Videos/{vid}")]).unwrap();
    let keys: Vec<&str> = meta.as_object().unwrap().keys().map(String::as_str).collect();
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, ["du", "fr", "id", "lMD", "na", "re", "v"]);
    assert_eq!((&meta["v"], &meta["id"], &meta["na"]), (&json!(1), &json!(vid), &json!("beach")));
    assert_eq!(meta["re"], json!({"w": 320, "h": 180}));
    assert!((meta["fr"].as_f64().unwrap() - 29.97).abs() < 1e-5, "{}", meta["fr"]);
    assert_eq!(meta["du"], json!(2.0));
    assert_eq!(table(&files["data"], "res_video_clips"), vec![vec![Cell::Text(vid.clone())]]);
    // its clip: named after it, among the clips, in a folder of its name
    let name = p.file.uuid(Kind::Object, clip);
    assert!(name.starts_with(&format!("{vid}/")));
    assert!(table(&files["data"], "res_anim_clips").iter().any(|r| r[0] == Cell::Text(name.clone())));
    let db = &files[&format!("Animations/{name}.tsanim")];
    let clip_row = &super::sqlite::open(db).unwrap().table("animationClip").unwrap().rows[0];
    let record: Value = serde_json::from_slice(clip_row[1].as_bytes().unwrap()).unwrap();
    assert_eq!(record["re"], json!({"w": 320, "h": 180}));
    assert!((record["fr"].as_f64().unwrap() - 29.97).abs() < 1e-5);
    let (layers, drawings) = records(db);
    // the video row: kind 12, `v` 1 and the video's handle, no drawings
    let s = p.symbol(clip).unwrap();
    let (kind, row) = &layers[&p.file.uuid(Kind::Object, s.clip.layers[0].id)];
    assert_eq!(*kind, 12);
    assert_eq!(
        (&row["v"], &row["cl"], &row["DI"], &row["Na"]),
        (&json!(1), &json!({"v": 1, "id": vid}), &Value::Null, &json!("Video"))
    );
    assert!(row.get("dr").is_none() && row.get("op").is_none() && row.get("tf").is_none());
    // the sound row: 59 frames (trunc(2 × 29.97)) of the movie's own sound (`vC`, no `aC`)
    let sound_row = &s.clip.layers[1];
    let (kind, r) = &layers[&p.file.uuid(Kind::Object, sound_row.id)];
    assert_eq!((*kind, &r["iA"], &r["Na"]), (10, &json!(true), &json!("Audio")));
    let d = &drawings[&p.file.uuid(Kind::Object, sound_row.drawings[0].id)];
    assert_eq!((&d["s"], &d["e"]), (&json!(1), &json!(59)));
    let (kind, piece) = &layers[&p.file.uuid(Kind::Object, sound_row.drawings[0].layers[0].id)];
    assert_eq!((*kind, &piece["vC"]), (9, &json!({"v": 1, "id": vid})));
    assert!(piece.get("aC").is_none());
    // no sound file of its own
    assert!(table(&files["data"], "res_audio_clips").is_empty());
    assert!(!files.keys().any(|k| k.starts_with("Audio/")));
    // the hidden paper, the video row on top
    let paper = record["lO"][0].as_str().unwrap();
    assert_eq!((layers[paper].0, &layers[paper].1["Vi"]), (11, &json!(false)));
    let top = record["lO"].as_array().unwrap().last().unwrap().as_str().unwrap();
    assert_eq!(layers[top].0, 12);
}

#[test]
fn a_video_and_its_clip_are_read_back_and_written_again_as_they_were() {
    let (p, _, _) = with_video();
    let bytes = write(&p, &EditState::default(), NOW).unwrap();
    let opened = read(&bytes).unwrap();
    let q = &opened.project;
    assert_eq!(q.videos.len(), 1);
    let v = &q.videos[0];
    assert_eq!((v.name.as_str(), v.width, v.height, v.duration), ("beach", 320, 180, 2.0));
    assert!((v.fps - 29.97).abs() < 1e-5);
    assert_eq!(v.bytes.as_slice(), b"movie bytes");
    assert_eq!(v.frames(), 59);
    // its clip found by its name, its rows as made
    let clip = q.video_clip_of(v.id).unwrap();
    assert_eq!(q.video_of_clip(clip), Some(v.id));
    let s = q.symbol(clip).unwrap();
    assert_eq!((s.width, s.height, s.clip.fps), (320, 180, 30));
    assert!(!s.clip.background_visible);
    assert_eq!(s.clip.layers[0].video, Some(v.id));
    assert_eq!((s.clip.layers[0].drawings[0].start, s.clip.layers[0].drawings[0].length), (1, 59));
    let piece = s.clip.layers[1].drawings[0].layers[0].audio.as_ref().unwrap();
    let sound = q.sounds.iter().find(|x| x.id == piece.sound).unwrap();
    assert_eq!(sound.video, Some(v.id));
    assert_eq!(sound.bytes.as_slice(), b"movie bytes");
    // the scene's row shows the clip
    let row = &q.scenes[0].layers[0];
    assert_eq!(row.drawings[0].layers[0].symbol.as_ref().unwrap().clip, clip);
    // written again unchanged: the same records, facts and tables
    let first = unpack(&bytes);
    let again = unpack(&write(q, &opened.state, NOW + 60).unwrap());
    let name = q.file.uuid(Kind::Object, clip);
    let vid = q.file.uuid(Kind::Object, v.id);
    let path = format!("Animations/{name}.tsanim");
    let (before, _) = records(&first[&path]);
    let (after, _) = records(&again[&path]);
    assert_eq!(before, after);
    for path in [format!("Videos/{vid}"), format!("Videos/{vid}.mov")] {
        assert_eq!(again[&path], first[&path], "{path}");
    }
    assert_eq!(table(&again["data"], "res_video_clips"), table(&first["data"], "res_video_clips"));
}

#[test]
fn a_video_renamed_or_deleted_is_written_so() {
    let (p, _, _) = with_video();
    let opened = read(&write(&p, &EditState::default(), NOW).unwrap()).unwrap();
    let mut q = opened.project.clone();
    let (v, vid) = (q.videos[0].id, q.file.uuid(Kind::Object, q.videos[0].id));
    q.videos[0].name = "sea".into();
    let files = unpack(&write(&q, &opened.state, NOW + 60).unwrap());
    let meta: Value = serde_json::from_slice(&files[&format!("Videos/{vid}")]).unwrap();
    assert_eq!((&meta["na"], &meta["re"], &meta["du"]), (&json!("sea"), &json!({"w": 320, "h": 180}), &json!(2.0)));
    // deleted: its files and its row go; its clip stays, the row naming it kept as read
    assert!(q.delete_video(v));
    let files = unpack(&write(&q, &opened.state, NOW + 120).unwrap());
    assert!(!files.keys().any(|k| k.starts_with("Videos/")), "{:?}", files.keys().collect::<Vec<_>>());
    assert!(table(&files["data"], "res_video_clips").is_empty());
    let clip = q.symbols.iter().find(|s| q.file.uuid(Kind::Object, s.clip.id).starts_with(&vid)).unwrap();
    let (layers, _) = records(&files[&format!("Animations/{}.tsanim", q.file.uuid(Kind::Object, clip.clip.id))]);
    assert!(layers.values().any(|(kind, r)| *kind == 12 && r["cl"]["id"] == json!(vid)));
}

/// A project as an import the system named a length of `kept` seconds for left it (none, or a
/// movie in fragments' first fragment's): the video kept so, its clip's video row and own sound as
/// short, a row showing it in the scene.
fn kept_with_length(kept: f64) -> (Project, Vec<u8>) {
    let movie = Arc::new(crate::export::movie::plain_movie(48, 24));
    let mut p = Project::new("Film", 64, 48, 24);
    let id = p.new_id();
    let video = crate::video::Video::new(id, "beach", movie, (320, 240), 24.0, 2.0);
    p.videos.push(crate::video::Video { duration: kept, ..video });
    let clip = p.new_video_clip(id, true).unwrap();
    let mut scene = p.scenes[0].clone();
    let at = InsertAt { selected: Some(0), frame: 1, first_frame: false, drawing_length: 1, whole_canvas: false };
    p.insert_symbol_row(&mut scene, (64, 48), clip, at).unwrap();
    p.scenes[0] = scene;
    let bytes = write(&p, &EditState::default(), NOW).unwrap();
    (p, bytes)
}

#[test]
fn a_video_kept_with_no_length_or_far_too_short_opens_whole_and_is_written_with_its_movies_own() {
    // no length, and 0.1 s (2 frames) of a 2 s movie
    for (kept, frames) in [(0.0, 1), (0.1, 2)] {
        let (p, bytes) = kept_with_length(kept);
        // the file as such an import wrote it: that length, the sound row as short
        let files = unpack(&bytes);
        let vid = p.file.uuid(Kind::Object, p.videos[0].id);
        let meta: Value = serde_json::from_slice(&files[&format!("Videos/{vid}")]).unwrap();
        assert_eq!(meta["du"], json!(kept));
        let clip_name = p.file.uuid(Kind::Object, p.symbols[0].clip.id);
        let sound_drawing = p.file.uuid(Kind::Object, p.symbols[0].clip.layers[1].drawings[0].id);
        let (_, drawings) = records(&files[&format!("Animations/{clip_name}.tsanim")]);
        assert_eq!((&drawings[&sound_drawing]["s"], &drawings[&sound_drawing]["e"]), (&json!(1), &json!(frames)));
        // opened: the movie's own length, its clip whole, shown in the scene, nothing left out
        let opened = read(&bytes).unwrap();
        assert!(opened.skipped.is_empty(), "{kept}: {:?}", opened.skipped);
        let q = &opened.project;
        let v = &q.videos[0];
        assert_eq!((v.duration, v.fps, v.frames()), (2.0, 24.0, 48), "{kept}");
        let clip = q.video_clip_of(v.id).unwrap();
        let s = q.symbol(clip).unwrap();
        let rows: Vec<(u32, u32)> = s.clip.layers.iter().map(|r| (r.drawings[0].start, r.drawings[0].length)).collect();
        assert_eq!(rows, [(1, 48), (1, 48)], "{kept}");
        assert_eq!(s.clip.layers[0].video, Some(v.id));
        let sound = q.video_sound(v.id).unwrap();
        assert_eq!((sound.duration, sound.bytes.len()), (2.0, v.bytes.len()));
        assert_eq!(q.scenes[0].layers[0].drawings[0].layers[0].symbol.as_ref().unwrap().clip, clip);
        // written again: the length found and the sound row kept, nothing else of the video changed
        let again_bytes = write(q, &opened.state, NOW + 60).unwrap();
        let again = unpack(&again_bytes);
        let meta2: Value = serde_json::from_slice(&again[&format!("Videos/{vid}")]).unwrap();
        assert_eq!(meta2["du"], json!(2.0));
        for key in ["id", "na", "re", "fr", "v"] {
            assert_eq!(meta2[key], meta[key], "{key}");
        }
        let (_, drawings) = records(&again[&format!("Animations/{clip_name}.tsanim")]);
        assert_eq!((&drawings[&sound_drawing]["s"], &drawings[&sound_drawing]["e"]), (&json!(1), &json!(48)));
        // opened from that: the same, its facts now kept as they are (written back unchanged)
        let back = read(&again_bytes).unwrap();
        let w = &back.project.videos[0];
        assert_eq!((w.duration, w.frames()), (2.0, 48));
        let unchanged = unpack(&write(&back.project, &back.state, NOW + 120).unwrap());
        assert_eq!(unchanged[&format!("Videos/{vid}")], again[&format!("Videos/{vid}")]);
    }
}
