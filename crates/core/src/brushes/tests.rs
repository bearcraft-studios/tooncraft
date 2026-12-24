use tooncraft_engine::brush::file;

use super::*;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tooncraft-brushes-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn names(lib: &BrushLibrary) -> Vec<&str> {
    lib.collections.iter().map(|c| c.name.as_str()).collect()
}

fn at(lib: &BrushLibrary, name: &str) -> usize {
    lib.collections.iter().position(|c| c.name == name).unwrap_or_else(|| panic!("{name}"))
}

const STOCK: [&str; 8] = ["Sketch", "Ink", "Paint", "Vectors", "Pixels", "Airbrushes", "Watercolors", "Fills"];

#[test]
fn the_default_library_has_the_stock_sets_then_our_brushes_from_before_with_unique_ids() {
    let lib = BrushLibrary::defaults();
    let mut all = STOCK.to_vec();
    all.push(LEGACY_NAME);
    assert_eq!(names(&lib), all);
    let mut ids = std::collections::HashSet::new();
    for c in &lib.collections {
        assert!(!c.brushes.is_empty());
        assert!(BrushLibrary::is_shipped_collection(&c.id), "{}", c.id);
        for b in &c.brushes {
            assert!(ids.insert(b.id.clone()), "{}", b.id);
            assert_eq!(b.clone().clamped(), *b, "{} is out of range", b.id);
            assert!(tooncraft_engine::brush::textures::find(&b.shape).is_some(), "{}", b.id);
            assert!(tooncraft_engine::brush::textures::find(&b.grain).is_some(), "{}", b.id);
            assert_eq!(BrushLibrary::factory(&b.id).as_ref(), Some(b));
        }
    }
    for id in [DEFAULT_BRUSH, DEFAULT_ERASER, DEFAULT_SMUDGE] {
        assert!(lib.find(id).is_some(), "{id}");
    }
    // the Legacy collection holds our five collections' brushes from before, whole, in their order
    let legacy = &lib.collections[at(&lib, LEGACY_NAME)];
    assert_eq!(legacy.id, LEGACY_COLLECTION);
    let before: Vec<BrushSettings> = legacy::collections().into_iter().flat_map(|c| c.brushes).collect();
    assert_eq!(legacy.brushes, before);
    assert_eq!(legacy.brushes.len(), 22);
    let pressure = legacy.brushes.iter().find(|b| b.id == "tooncraft.brush.pressure_round").unwrap();
    assert_eq!(
        (pressure.size_pressure, pressure.spacing, pressure.max_size, pressure.default_size),
        (0.8, 0.1, 512.0, 0.1)
    );
    // the brush tool's default: the tapered round, its settings each within 3 % of that brush's
    let (c, i) = lib.find(DEFAULT_BRUSH).unwrap();
    let b = lib.get(c, i).unwrap();
    assert_eq!((lib.collections[c].name.as_str(), b.name.as_str()), ("Paint", "Tapered Round"));
    for (now, before) in
        [(b.size_pressure, 0.8), (b.spacing, 0.1), (b.smoothing, 0.1), (b.max_size, 512.0), (b.default_size, 0.1)]
    {
        assert!((now / before - 1.0).abs() <= 0.03, "{now} against {before}");
    }
}

#[test]
fn the_library_keeps_changes_in_its_folder() {
    let dir = temp("kept");
    assert_eq!(BrushLibrary::load_kept(&dir), (BrushLibrary::defaults(), false));
    let mut lib = BrushLibrary::defaults();
    lib.get_mut(0, 0).unwrap().spacing = 0.5;
    lib.collections.swap(0, 1);
    lib.save(&dir).unwrap();
    let list: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("library.json")).unwrap()).unwrap();
    assert_eq!(list["v"], serde_json::json!(LIBRARY_VERSION));
    assert_eq!(BrushLibrary::load_kept(&dir), (lib.clone(), false));
    // a damaged brush file falls back to ours
    let first = lib.get(1, 0).unwrap().id.clone();
    std::fs::write(dir.join(file_name(&first, "tsbrush")), b"{not json").unwrap();
    let back = BrushLibrary::load(&dir);
    assert_eq!(back.get(1, 0), BrushLibrary::factory(&first).as_ref());
    // a missing collection file falls back to ours too
    std::fs::remove_file(dir.join(file_name(LEGACY_COLLECTION, "tsbrushes"))).unwrap();
    let back = BrushLibrary::load(&dir);
    assert_eq!(back.collections.last().map(|c| c.brushes.len()), Some(22));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn brushes_and_collections_are_made_copied_renamed_and_deleted_but_ours_kept() {
    let mut lib = BrushLibrary::defaults();
    let paint = at(&lib, "Paint");
    let n = lib.collections[paint].brushes.len();
    assert_eq!(lib.new_brush(paint), Some(0));
    let made = lib.get(paint, 0).unwrap().clone();
    assert_eq!((made.name.as_str(), made.spacing), (UNNAMED, 0.1));
    assert_eq!(lib.collections[paint].brushes.len(), n + 1);
    // a copy keeps the name with an id of its own, right after
    assert_eq!(lib.duplicate_brush(paint, 0), Some(1));
    assert_eq!(lib.get(paint, 1).unwrap().name, UNNAMED);
    assert_ne!(lib.get(paint, 1).unwrap().id, made.id);
    assert!(lib.rename_brush(paint, 1, "  Mine "));
    assert!(!lib.rename_brush(paint, 1, "   "));
    assert_eq!(lib.get(paint, 1).unwrap().name, "Mine");
    assert!(lib.delete_brush(paint, 1));
    // ours (stock and from before) can't be deleted, only put back as they ship
    for id in [DEFAULT_BRUSH, "tooncraft.brush.pressure_round"] {
        let ours = lib.find(id).unwrap();
        let shipped = lib.get(ours.0, ours.1).unwrap().spacing;
        assert!(!lib.delete_brush(ours.0, ours.1));
        lib.get_mut(ours.0, ours.1).unwrap().spacing = 0.9;
        assert!(lib.reset_brush(ours.0, ours.1));
        assert_eq!(lib.get(ours.0, ours.1).unwrap().spacing, shipped);
    }
    assert!(!lib.reset_brush(paint, 0));
    // collections
    assert_eq!(lib.new_collection(), 0);
    assert_eq!(lib.collections[0].name, UNNAMED);
    assert!(lib.rename_collection(0, "Set"));
    let paint = at(&lib, "Paint");
    assert_eq!(lib.duplicate_collection(paint), Some(0));
    assert_eq!(lib.collections[0].name, "Paint");
    assert_ne!(lib.collections[0].brushes[1].id, lib.collections[paint + 1].brushes[1].id);
    assert!(lib.delete_collection(0));
    assert!(!lib.delete_collection(1), "Sketch ships with the app");
    assert!(!lib.delete_collection(lib.collections.len() - 1), "so does Legacy");
    assert!(lib.delete_collection(0));
    assert_eq!(lib.collections.len(), 9);
}

#[test]
fn imported_brushes_and_collections_land_with_ids_of_their_own() {
    let mut lib = BrushLibrary::defaults();
    let b = lib.get(0, 0).unwrap().clone();
    let one = pack::Pack { brushes: vec![b.clone()], ..pack::Pack::default() };
    assert_eq!(lib.import(one, "x", 1, false), Some((1, 0)));
    assert_eq!(lib.get(1, 0).unwrap().name, b.name);
    assert_ne!(lib.get(1, 0).unwrap().id, b.id);
    // a collection from the common image editors' file goes on top
    let set =
        pack::Pack { collection: Some(String::new()), brushes: vec![b.clone(), b.clone()], ..pack::Pack::default() };
    assert_eq!(lib.import(set, "Inks", 1, true), Some((0, 0)));
    assert_eq!((lib.collections[0].name.as_str(), lib.collections[0].brushes.len()), ("Inks", 2));
    assert_ne!(lib.collections[0].brushes[0].id, lib.collections[0].brushes[1].id);
    // one from a brush or collection file at the end, as the app puts it
    let n = lib.collections.len();
    let shared = pack::Pack { collection: Some("Shared".into()), brushes: vec![b], ..pack::Pack::default() };
    assert_eq!(lib.import(shared, "file", 0, false), Some((n, 0)));
    assert_eq!(lib.collections[n].name, "Shared");
    assert_eq!(lib.import(pack::Pack::default(), "", 0, false), None);
}

#[test]
fn the_folder_lets_go_of_brushes_no_longer_in_the_library() {
    let dir = temp("gone");
    let mut lib = BrushLibrary::defaults();
    lib.new_brush(0);
    let id = lib.get(0, 0).unwrap().id.clone();
    lib.save(&dir).unwrap();
    assert!(dir.join(file_name(&id, "tsbrush")).exists());
    assert!(lib.delete_brush(0, 0));
    std::fs::write(dir.join("notes.txt"), b"keep me").unwrap();
    lib.save(&dir).unwrap();
    assert!(!dir.join(file_name(&id, "tsbrush")).exists());
    assert!(dir.join("notes.txt").exists());
    assert_eq!(BrushLibrary::load(&dir), lib);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_library_kept_before_the_stock_sets_takes_them_and_keeps_every_brush_of_the_users() {
    let dir = temp("earlier");
    // the user's own collection on top (with a brush of theirs and a copy of one of ours), Inking
    // renamed, Painting with a brush of theirs added, Pencil changed, Texture's order changed
    let mut before = legacy::collections();
    let mut mine = BrushSettings::new_brush();
    mine.id = "5d1c0d9e-0f4b-4d5e-9e1e-3d3c2b1a0f9e".into();
    mine.name = "My Brush".into();
    mine.spacing = 0.33;
    let mut copy = before[0].brushes[1].clone();
    copy.id = "a1b2c3d4-e5f6-4a5b-8c7d-9e0f1a2b3c4d".into();
    before.insert(
        0,
        Collection {
            id: "0f6e5d4c-3b2a-4190-8f7e-6d5c4b3a2918".into(),
            name: "Mine".into(),
            icon: USER_COLLECTION_ICON,
            brushes: vec![mine.clone(), copy.clone()],
        },
    );
    before[2].name = "My Inks".into();
    let mut added = BrushSettings::new_brush();
    added.id = "9f8e7d6c-5b4a-4392-8a1b-0c9d8e7f6a5b".into();
    added.name = "Added".into();
    before[3].brushes.insert(0, added.clone());
    before[1].brushes[0].spacing = 0.27;
    before[5].brushes.reverse();
    keep_as_earlier(&dir, &before);

    let (lib, earlier) = BrushLibrary::load_kept(&dir);
    assert!(earlier);
    // the user's collections where they were, then the stock sets, then Legacy
    let mut want = vec!["Mine", "My Inks", "Painting"];
    want.extend(STOCK);
    want.push(LEGACY_NAME);
    assert_eq!(names(&lib), want);
    assert_eq!(lib.collections[0].brushes, vec![mine, copy]);
    assert_eq!(lib.collections[1].brushes, before[2].brushes);
    assert_eq!(lib.collections[2].brushes, before[3].brushes);
    assert_eq!(lib.collections[2].icon, Icon::CollectionBrush);
    // Legacy: the collections left as they shipped, in the user's order, each brush as changed
    let legacy = lib.collections.last().unwrap();
    let folded: Vec<&BrushSettings> =
        [&before[1], &before[4], &before[5]].into_iter().flat_map(|c| &c.brushes).collect();
    assert_eq!(legacy.brushes.iter().collect::<Vec<_>>(), folded);
    assert_eq!(legacy.brushes[0].spacing, 0.27);
    // every brush once, every brush of ours there
    let mut ids = std::collections::HashSet::new();
    for b in lib.collections.iter().flat_map(|c| &c.brushes) {
        assert!(ids.insert(b.id.clone()), "{} twice", b.id);
    }
    for b in BrushLibrary::defaults().collections.iter().flat_map(|c| &c.brushes) {
        assert!(lib.find(&b.id).is_some(), "{}", b.id);
    }
    // the kept collections that shipped stay ones that can't be deleted
    let mut edited = lib.clone();
    assert!(!edited.delete_collection(1) && !edited.delete_collection(2));

    // kept whole: the folded collections' files go, everything else stays, and it reads back the same
    lib.save(&dir).unwrap();
    for gone in ["tooncraft.brushes.sketching", "tooncraft.brushes.vector", "tooncraft.brushes.texture"] {
        assert!(!dir.join(file_name(gone, "tsbrushes")).exists(), "{gone}");
    }
    for b in lib.collections.iter().flat_map(|c| &c.brushes) {
        assert!(dir.join(file_name(&b.id, "tsbrush")).exists(), "{}", b.id);
    }
    assert!(!std::fs::read_dir(&dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().ends_with(".new")));
    assert_eq!(BrushLibrary::load_kept(&dir), (lib, false));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_library_kept_before_the_stock_sets_with_nothing_changed_comes_back_as_a_new_one() {
    let dir = temp("untouched");
    keep_as_earlier(&dir, &legacy::collections());
    assert_eq!(BrushLibrary::load_kept(&dir), (BrushLibrary::defaults(), true));
    // a list with no version is an earlier version's too; a collection named whose file is gone
    // comes back as it shipped (Inking's brushes first in Legacy, then those no list named)
    write_json(&dir, "library.json", &serde_json::json!({"collections": ["tooncraft.brushes.inking"]})).unwrap();
    std::fs::remove_file(dir.join(file_name("tooncraft.brushes.inking", "tsbrushes"))).unwrap();
    let (lib, earlier) = BrushLibrary::load_kept(&dir);
    assert!(earlier);
    assert_eq!(names(&lib), names(&BrushLibrary::defaults()));
    let legacy = &lib.collections[at(&lib, LEGACY_NAME)].brushes;
    let groups = legacy::collections();
    let mut want: Vec<&BrushSettings> = groups[1].brushes.iter().collect();
    want.extend(groups.iter().enumerate().filter(|(k, _)| *k != 1).flat_map(|(_, c)| &c.brushes));
    assert_eq!(legacy.iter().collect::<Vec<_>>(), want);
    // a list naming nothing readable stands for the defaults
    write_json(&dir, "library.json", &serde_json::json!({"v": 1, "collections": ["gone"]})).unwrap();
    assert_eq!(BrushLibrary::load_kept(&dir), (BrushLibrary::defaults(), true));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A brush of a collection folded into Legacy whose file can't be read as the stock sets come: its
/// file stays, and Legacy names it, so that it is there again once it can be read.
#[test]
fn a_brush_not_read_as_its_collection_goes_into_legacy_comes_back_later() {
    let dir = temp("folded-unread");
    let mut before = legacy::collections();
    let mut mine = BrushSettings::new_brush();
    mine.id = "3c8d5e2a-1b4f-4e6d-9a7c-2f1e0d9c8b7b".into();
    let group = before[0].id.clone();
    before[0].brushes.push(mine.clone());
    keep_as_earlier(&dir, &before);
    let at_brush = dir.join(file_name(&mine.id, "tsbrush"));
    let whole = std::fs::read(&at_brush).unwrap();
    std::fs::write(&at_brush, b"{cut").unwrap();
    let (lib, earlier) = BrushLibrary::load_kept(&dir);
    assert!(earlier && lib.find(&mine.id).is_none());
    lib.save(&dir).unwrap();
    assert!(!dir.join(file_name(&group, "tsbrushes")).exists());
    std::fs::write(&at_brush, whole).unwrap();
    let (lib, _) = BrushLibrary::load_kept(&dir);
    let (collection, _) = lib.find(&mine.id).expect("named by the collection its own went into");
    assert_eq!(lib.collections[collection].name, LEGACY_NAME);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_library_cut_short_while_kept_reads_its_last_whole_list() {
    // the list is written last: brushes and collections written, the list not yet, reads as before
    let dir = temp("cut");
    keep_as_earlier(&dir, &legacy::collections());
    let (lib, _) = BrushLibrary::load_kept(&dir);
    for c in &lib.collections {
        for b in &c.brushes {
            write_json(&dir, &file_name(&b.id, "tsbrush"), &file::write(b)).unwrap();
        }
    }
    assert_eq!(BrushLibrary::load_kept(&dir), (lib, true));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn previews_show_a_stroke() {
    let lib = BrushLibrary::defaults();
    for c in &lib.collections {
        for b in &c.brushes {
            let px = preview(b, 250, 80);
            assert_eq!(px.len(), 250 * 80 * 4);
            let painted = px.chunks(4).filter(|p| p[3] > 0).count();
            assert!(painted > 150, "{}: {painted}", b.id);
        }
    }
}

/// The log says what a brush lays: a stock shape by its name, a missing one as the hard round that
/// stands in for it, and a vector brush as one (#116: every brush "like hard round").
#[test]
fn a_brush_s_words_tell_the_shape_it_really_lays() {
    let lib = BrushLibrary::defaults();
    let stamped = lib.collections.iter().flat_map(|c| &c.brushes).find(|b| b.mode == BrushMode::Pixel).unwrap();
    let shape = textures::find(&stamped.shape).unwrap().name;
    assert_eq!(tip_words(stamped), format!("the shape “{shape}”"));
    let lost = BrushSettings { shape: "someone.else".into(), grain: "nobody".into(), ..stamped.clone() };
    assert_eq!(
        tip_words(&lost),
        "a hard round, as its shape's picture is missing, plain, as its grain's picture is missing"
    );
    // a grain's picture is no shape's
    let mixed = BrushSettings { shape: stamped.grain.clone(), ..stamped.clone() };
    assert_eq!(tip_words(&mixed), "a hard round, as its shape's picture is missing");
    let vector = BrushSettings { mode: BrushMode::VectorStroke, ..lost };
    assert_eq!(tip_words(&vector), "vector strokes");
}

/// A library naming pictures that aren't there says so in the log as it is read, once, with the
/// brushes' names; the one we ship says nothing.
#[test]
fn a_library_with_missing_pictures_tells_the_log_which_brushes() {
    use crate::applog::notes::capture::captured;
    let mut lib = BrushLibrary::defaults();
    let ((), lines) = captured(|| tell_missing_pictures(&lib));
    assert!(lines.is_empty(), "{lines:?}");
    let place =
        lib.collections.iter().position(|c| c.brushes.iter().filter(|b| b.mode == BrushMode::Pixel).count() >= 2);
    let brushes = &mut lib.collections[place.unwrap()].brushes;
    let mut names = Vec::new();
    for b in brushes.iter_mut().filter(|b| b.mode == BrushMode::Pixel).take(2) {
        b.shape = "gone".into();
        names.push(format!("“{}”", b.name));
    }
    let ((), lines) = captured(|| tell_missing_pictures(&lib));
    assert_eq!(lines.len(), 1, "{lines:?}");
    let said = format!("brushes whose picture is missing, a plain one in its place: 2 ({})", names.join(", "));
    assert!(lines[0].contains(&said), "{}", lines[0]);
}

fn made(lib: &mut BrushLibrary, name: &str) -> String {
    lib.new_brush(0);
    lib.rename_brush(0, 0, name);
    lib.get(0, 0).unwrap().id.clone()
}

/// Two windows keep their brushes in one folder: each writes what changed in it alone. A brush
/// made in one is still there after the other keeps its own, what either deleted is gone, what
/// either renamed is renamed.
#[test]
fn a_brush_made_in_another_window_stays_as_this_one_keeps_its_own() {
    let dir = temp("windows");
    let mut start = BrushLibrary::defaults();
    let both = made(&mut start, "Both");
    let unwanted = made(&mut start, "Unwanted");
    start.save(&dir).unwrap();
    let (mut one, mut other) = (BrushLibrary::load(&dir), BrushLibrary::load(&dir));

    let ink = made(&mut one, "Ink");
    one.new_collection();
    one.rename_collection(0, "Mine");
    let washes = made(&mut one, "Wash");
    one.keep(&dir, &start).unwrap();
    // (the second window knows of none of it)
    let chalk = made(&mut other, "Chalk");
    let (c, i) = other.find(&unwanted).unwrap();
    assert!(other.delete_brush(c, i));
    let (c, i) = other.find(&both).unwrap();
    assert!(other.rename_brush(c, i, "Of Both"));
    let there = other.keep(&dir, &start).unwrap().unwrap();

    let now = BrushLibrary::load(&dir);
    assert_eq!(now, there);
    let name = |id: &str| now.find(id).and_then(|(c, i)| now.get(c, i)).map(|b| b.name.as_str());
    let of = [&ink, &washes, &chalk, &both, &unwanted].map(|id| name(id));
    assert_eq!(of, [Some("Ink"), Some("Wash"), Some("Chalk"), Some("Of Both"), None]);
    assert_eq!(now.collections[0].name, "Mine");
    // the first window keeps on: the brush the second made stays, one it deletes goes
    let kept = one.clone();
    let (c, i) = one.find(&washes).unwrap();
    assert!(one.delete_brush(c, i));
    one.keep(&dir, &kept).unwrap();
    let now = BrushLibrary::load(&dir);
    assert!(now.find(&chalk).is_some() && now.find(&ink).is_some() && now.find(&washes).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// What can't be read is not gone: with the list damaged the collections there are found again; a
/// collection damaged, its brushes; a brush damaged stays a file, named, there again once it reads.
/// Keeping the library deletes none of them.
#[test]
fn a_brush_folder_partly_unreadable_loses_no_brush() {
    let dir = temp("unreadable");
    let mut lib = BrushLibrary::defaults();
    lib.new_collection();
    lib.rename_collection(0, "Mine");
    let (ink, wash) = (made(&mut lib, "Ink"), made(&mut lib, "Wash"));
    let mine = lib.collections[0].id.clone();
    lib.save(&dir).unwrap();
    let keep_a_new_one = || {
        let was = BrushLibrary::load(&dir);
        let mut now = was.clone();
        let last = now.collections.len() - 1;
        now.new_brush(last);
        now.keep(&dir, &was).unwrap();
        BrushLibrary::load(&dir)
    };
    let has = |lib: &BrushLibrary| [&ink, &wash].map(|id| lib.find(id).is_some());

    std::fs::write(dir.join("library.json"), b"{cut").unwrap();
    assert_eq!(BrushLibrary::load_kept(&dir), (lib.clone(), false));
    assert_eq!(has(&keep_a_new_one()), [true, true]);

    std::fs::write(dir.join(file_name(&mine, "tsbrushes")), b"{cut").unwrap();
    let back = keep_a_new_one();
    assert_eq!(has(&back), [true, true]);
    assert_eq!(back.collections[0].id, mine);

    let file = dir.join(file_name(&ink, "tsbrush"));
    let whole = std::fs::read(&file).unwrap();
    std::fs::write(&file, b"{cut").unwrap();
    assert_eq!(has(&keep_a_new_one()), [false, true]);
    assert!(file.exists());
    std::fs::write(&file, whole).unwrap();
    assert_eq!(has(&BrushLibrary::load(&dir)), [true, true]);
    let _ = std::fs::remove_dir_all(&dir);
}
