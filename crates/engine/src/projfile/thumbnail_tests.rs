//! Clips' thumbnails kept from one save to the next (see `thumbnails`): a clip the file read had
//! no thumbnail of is drawn once, not at every save, and drawn again as soon as it (or a clip it
//! shows) changes; and the thumbnails a project taken in came with are written without drawing.

use super::tests::{NOW, unpack};
use super::thumbnails::drawn_here;
use super::*;
use crate::geom::Vec2;
use crate::project::{Id, Project};

const SIZE: (u32, u32) = (320, 180);

/// A square of `rgb` painted on the first layer of a drawing of a new row, the row handed back.
fn painted_row(p: &mut Project, name: &str, at: (i32, i32), rgb: [u8; 3]) -> crate::project::AnimationLayer {
    let mut row = p.new_animation_layer(name);
    let mut d = p.new_drawing(1, 1);
    let px: Vec<u8> = [rgb[0], rgb[1], rgb[2], 255].repeat(40 * 30);
    d.layers[0].pixels.paste(at.0, at.1, 40, 30, &px);
    row.drawings = vec![d];
    row
}

/// A clip showing clip `inner` through a symbol layer.
fn showing(p: &mut Project, name: &str, inner: Id) -> Id {
    let mut row = p.new_animation_layer(name);
    let mut d = p.new_drawing(1, 1);
    d.layers[0] = p.new_symbol_layer("Inner", inner, Vec2::new(160.0, 90.0));
    row.drawings = vec![d];
    p.new_symbol(name, SIZE, 24, vec![row])
}

/// A save reusing `before`: its file, its packs and how many thumbnails it drew.
fn save(p: &Project, before: &Packs) -> (Vec<u8>, Packs, u64) {
    let was = drawn_here();
    let (bytes, packs) = write_reusing(p, &EditState::default(), NOW, before).unwrap();
    (bytes, packs, drawn_here() - was)
}

/// A project read from its file, then two clips made (one showing the other), with no thumbnail
/// in the file: each drawn by the first save only; both drawn again when the inner one changes,
/// the outer alone when it does; each time the file a save from scratch writes.
#[test]
fn a_clips_thumbnail_one_save_drew_is_written_again_while_it_shows_the_same() {
    let mut p = Project::new("Clips", SIZE.0, SIZE.1, 24);
    let row = painted_row(&mut p, "Old", (5, 5), [90, 90, 90]);
    p.new_symbol("Old", SIZE, 24, vec![row]);
    let mut p = read(&write(&p, &EditState::default(), NOW).unwrap()).unwrap().project;
    let row = painted_row(&mut p, "Inner", (10, 10), [200, 30, 30]);
    let inner = p.new_symbol("Inner", SIZE, 24, vec![row]);
    let outer = showing(&mut p, "Outer", inner);
    let scratch = |p: &Project| write(p, &EditState::default(), NOW).unwrap();

    let (first, packs, drawn) = save(&p, &Packs::default());
    assert_eq!(drawn, 2, "the two new clips' thumbnails drawn; the scene's and the old clip's the file's");
    assert_eq!(first, scratch(&p));
    assert_eq!(packs.thumbnails().len(), 2);
    let (again, packs, drawn) = save(&p, &packs);
    assert_eq!(drawn, 0, "nothing drawn again");
    assert_eq!(again, first, "the same file");

    // the inner clip painted on: it and the clip showing it drawn again
    let more: Vec<u8> = [0, 0, 255, 255].repeat(30 * 30);
    p.symbol_mut(inner).unwrap().clip.layers[0].drawings[0].layers[0].pixels.paste(200, 100, 30, 30, &more);
    let (changed, packs, drawn) = save(&p, &packs);
    assert_eq!(drawn, 2, "the inner clip and the outer showing it");
    assert_eq!(changed, scratch(&p));
    assert_ne!(changed, again);
    // the outer moved its symbol layer: only it
    p.symbol_mut(outer).unwrap().clip.layers[0].drawings[0].layers[0].transform.position = Vec2::new(40.0, 20.0);
    let (moved, packs, drawn) = save(&p, &packs);
    assert_eq!(drawn, 1, "the outer clip alone");
    assert_eq!(moved, scratch(&p));
    // a clip deleted: its thumbnail isn't handed on
    let (_, packs, drawn) = save(&p, &packs);
    assert_eq!((drawn, packs.thumbnails().len()), (0, 2));
    p.symbols.retain(|s| s.clip.id != outer);
    let (_, packs, drawn) = save(&p, &packs);
    assert_eq!((drawn, packs.thumbnails().len()), (0, 1));
}

/// A scene made since the file was read keeps its thumbnail from one save to the next too, and
/// one painted on is drawn again.
#[test]
fn a_new_scenes_thumbnail_is_drawn_once_and_again_when_it_changes() {
    let p = Project::new("Scenes", SIZE.0, SIZE.1, 24);
    let mut p = read(&write(&p, &EditState::default(), NOW).unwrap()).unwrap().project;
    let mut scene = p.scenes[0].clone();
    scene.id = p.new_id();
    scene.layers = vec![painted_row(&mut p, "Row", (30, 30), [10, 120, 10])];
    p.scenes.push(scene);
    let (first, packs, drawn) = save(&p, &Packs::default());
    assert_eq!(drawn, 1);
    let (again, packs, drawn) = save(&p, &packs);
    assert_eq!((drawn, again == first), (0, true));
    let more: Vec<u8> = [255, 255, 0, 255].repeat(10 * 10);
    p.scenes[1].layers[0].drawings[0].layers[0].pixels.paste(100, 100, 10, 10, &more);
    let (changed, _, drawn) = save(&p, &packs);
    assert_eq!(drawn, 1);
    assert_eq!(changed, write(&p, &EditState::default(), NOW).unwrap());
}

/// After a save its pictures are backed by its bytes and let go of (as on a phone short of memory):
/// the thumbnails handed on hold them as backed, so the next save finds their clips the same
/// without unpacking any, and draws nothing.
#[test]
fn thumbnails_handed_on_hold_the_pictures_as_backed_and_unpack_none() {
    let p = Project::new("Backed", SIZE.0, SIZE.1, 24);
    let mut p = read(&write(&p, &EditState::default(), NOW).unwrap()).unwrap().project;
    for k in 0..3u8 {
        let row = painted_row(&mut p, "Clip", (20 * i32::from(k), 10), [k * 60, 100, 200]);
        p.new_symbol(&format!("Clip {k}"), SIZE, 24, vec![row]);
    }
    let (first, mut packs, drawn) = save(&p, &Packs::default());
    assert_eq!(drawn, 3);
    let mut made = std::collections::HashMap::new();
    assert_eq!(packs.back(&mut p, &mut made), 3);
    packs.back_thumbnails(&p);
    let pictures = || p.symbols.iter().map(|s| s.clip.layers[0].drawings[0].layers[0].pixels.clone());
    for r in pictures() {
        assert!(r.packed_part().unwrap().let_go());
    }
    let (again, _, drawn) = save(&p, &packs);
    assert_eq!(drawn, 0);
    assert_eq!(again, first);
    let unpacked = pictures().filter(crate::raster::Raster::is_unpacked).count();
    assert_eq!(unpacked, 0, "{unpacked} pictures unpacked to tell their clips the same");
}

/// A pack of clips (and its scene) taken into a project: the thumbnails its file came with go to
/// the next save, which writes each as the pack's file had it and draws none; a merged clip
/// changed before that save is drawn.
#[test]
fn the_thumbnails_a_project_taken_in_came_with_are_written_without_drawing() {
    let mut pack = Project::new("Pack", SIZE.0, SIZE.1, 24);
    let mut clips = Vec::new();
    for k in 0..3u8 {
        let row = painted_row(&mut pack, "Part", (30 * i32::from(k), 20), [200, k * 70, 40]);
        clips.push(pack.new_symbol(&format!("Part {k}"), SIZE, 24, vec![row]));
    }
    showing(&mut pack, "Body", clips[0]);
    let pack_file = write(&pack, &EditState::default(), NOW).unwrap();
    let (_, pack_files) = unpack(&pack_file);
    let pack = read(&pack_file).unwrap().project;
    let ids_before = pack.file.clone();
    let part_read = pack.symbols.iter().find(|s| s.clip.name == "Part 1").unwrap().clip.id;

    let open = Project::new("Open", SIZE.0, SIZE.1, 24);
    let mut open = read(&write(&open, &EditState::default(), NOW).unwrap()).unwrap().project;
    let (merged, ids) = open.merge_mapped(pack, None, 0);
    assert_eq!((merged.scenes, merged.clips), (1, 4));
    let given = Thumbnails::merged(&ids_before, &ids, &open);
    assert_eq!(given.len(), 5, "the scene's and the four clips'");

    let mut before = Packs::default();
    before.give_thumbnails(given.clone());
    let (bytes, packs, drawn) = save(&open, &before);
    assert_eq!(drawn, 0, "none drawn");
    assert_eq!(packs.thumbnails().len(), 5, "handed on");
    let (_, files) = unpack(&bytes);
    for (old, new) in &ids {
        let was = &pack_files[&format!("Thumbnails/{}.png", ids_before.uuid(Kind::Object, *old))];
        let now = &files[&format!("Thumbnails/{}.png", open.file.uuid(Kind::Object, *new))];
        assert_eq!(was, now, "the pack's own thumbnail");
    }
    // and each the thumbnail a save draws
    assert_eq!(bytes, write(&open, &EditState::default(), NOW).unwrap());

    // a merged clip painted on before the save: drawn
    let part = ids[&part_read];
    let more: Vec<u8> = [0, 255, 0, 255].repeat(8 * 8);
    open.symbol_mut(part).unwrap().clip.layers[0].drawings[0].layers[0].pixels.paste(150, 90, 8, 8, &more);
    let mut before = Packs::default();
    before.give_thumbnails(given);
    let (bytes, _, drawn) = save(&open, &before);
    assert_eq!(drawn, 1);
    assert_eq!(bytes, write(&open, &EditState::default(), NOW).unwrap());
}
