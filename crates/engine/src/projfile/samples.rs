//! Project files built record by record in the database form, as other copies of the format
//! write them: for tests here and in the crates above (the apps use none of this).

use serde_json::{Value, json};

use super::kept;
use super::sqlite::Value as Cell;
use super::sqlitewrite::{self, NewTable};
use super::zip::ZipWriter;
use crate::texture::{self, Texture};

/// The project's folder in [`rig`]'s file.
const RIG_PROJECT: &str = "RIG-PROJECT";
/// The scene of [`rig`]'s file.
const RIG_SCENE: &str = "RIG-SCENE";
const DATE: &str = "2026-12-01T10:00:00Z";

/// A character's rig as a downloaded project has it, made of groups alone (no bones, no mesh), on
/// a 200 × 100 canvas at 24 frames a second, in its one scene. Top row first:
///
/// - **Walker**, a group of rows (its pivot at (115, 62)): **Torso** (a drawing on frames 1–24
///   whose one layer has a square at (105..125, 40..64)) and **Legs** (one at (105..125, 64..86));
/// - **Character**, a row whose drawing (frames 1–24) holds, top layer first:
///   - **Rig**, a group of layers (its pivot at (50, 45)): **Head** (44..56, 26..38), **Arm** (a
///     group, its pivot at the shoulder (62, 46): **Hand** (72..78, 43..49) and **Upper Arm**
///     (62..70, 42..50)) and **Body** (40..60, 40..60);
///   - **Prop** (150..170, 40..60), beside the rig.
///
/// The file was left on frame 1 with Prop selected. Each part is a painted square; each group
/// lists its members bottom first and they name it, as the format has it.
pub fn rig() -> Vec<u8> {
    let key = |v: Value| json!({"v": 1, "f": 0, "vl": v, "e": {"md": 2, "tp": 0}});
    let channel = |v: Value| json!({"v": 1, "k": [key(v)]});
    let at = |v: f64| channel(json!({"v": 1, "vl": v, "i": 0, "o": 0}));
    // a transform with its pivot at (x, y), put back there: it moves nothing
    let pivoted = |x: f64, y: f64| {
        json!({"v": 1, "pX": at(x), "pY": at(y), "r": channel(json!(0)), "sX": channel(json!(1)),
               "sY": channel(json!(1)), "pi": [x, y], "aU": true})
    };
    let base = |id: &str, name: &str, drawing: Option<&str>, group: Option<&str>| {
        let mut b = json!({"V": 3, "Id": id, "Na": name, "Vi": true, "Lo": false, "DI": drawing,
            "MD": {"v": 1, "cl": false, "hM": false, "iv": false}, "LD": DATE});
        if let (Some(g), Some(o)) = (group, b.as_object_mut()) {
            o.insert("PI".into(), json!(g));
        }
        b
    };
    let merge = |mut a: Value, b: Value| {
        if let (Some(a), Some(b)) = (a.as_object_mut(), b.as_object()) {
            a.extend(b.clone());
        }
        a
    };
    let row = |id: &str, name: &str, drawing: &str, group: Option<&str>| {
        merge(
            base(id, name, None, group),
            json!({"v": 3, "iA": false, "mu": false, "op": 1, "bM": 200, "oS": false, "aL": false,
                   "dr": [drawing]}),
        )
    };
    let group = |id: &str, name: &str, drawing: Option<&str>, parent: Option<&str>, members: &[&str], p: Value| {
        merge(base(id, name, drawing, parent), json!({"v": 2, "op": channel(json!(1)), "ch": members, "tf": p}))
    };
    let pixel = |id: &str, name: &str, drawing: &str, parent: Option<&str>, [x0, y0, x1, y1]: [u32; 4]| {
        let middle = (f64::from(x0 + x1) / 2.0, f64::from(y0 + y1) / 2.0);
        merge(
            base(id, name, Some(drawing), parent),
            json!({"v": 4, "op": channel(json!(1)), "bM": 0, "aL": false, "lMD": DATE,
                   "tf": pivoted(middle.0, middle.1)}),
        )
    };
    let drawing = |id: &str, row: &str, layers: &[&str]| json!({"v": 3, "id": id, "l": row, "s": 1, "e": 24, "ly": layers, "lMD": DATE});
    // the painted parts: their places and colours
    let parts = [
        ("PIX-TORSO", "Torso", "DRW-TORSO", None, [105, 40, 125, 64], [40, 90, 200, 255]),
        ("PIX-LEGS", "Legs", "DRW-LEGS", None, [105, 64, 125, 86], [30, 30, 120, 255]),
        ("PIX-HEAD", "Head", "DRW-CHAR", Some("GRP-RIG"), [44, 26, 56, 38], [240, 200, 150, 255]),
        ("PIX-HAND", "Hand", "DRW-CHAR", Some("GRP-ARM"), [72, 43, 78, 49], [240, 200, 150, 255]),
        ("PIX-UPPER", "Upper Arm", "DRW-CHAR", Some("GRP-ARM"), [62, 42, 70, 50], [200, 40, 40, 255]),
        ("PIX-BODY", "Body", "DRW-CHAR", Some("GRP-RIG"), [40, 40, 60, 60], [200, 40, 40, 255]),
        ("PIX-PROP", "Prop", "DRW-CHAR", None, [150, 40, 170, 60], [90, 60, 20, 255]),
    ];
    let blob = |v: &Value| Cell::Blob(serde_json::to_vec(v).unwrap_or_default());
    let text = |s: &str| Cell::Text(s.to_owned());
    let layer = |id: &str, kind: i64, v: &Value| vec![text(id), Cell::Int(kind), blob(v)];
    let white = channel(json!({"r": 1, "g": 1, "b": 1}));
    let paper = merge(base("BG", "Background", None, None), json!({"v": 2, "co": white, "if": false, "iS": false}));
    let mut layers = vec![
        layer("BG", 11, &paper),
        layer(
            "ROW-WALKER",
            5,
            &group("ROW-WALKER", "Walker", None, None, &["ROW-LEGS", "ROW-TORSO"], pivoted(115.0, 62.0)),
        ),
        layer("ROW-TORSO", 10, &row("ROW-TORSO", "Torso", "DRW-TORSO", Some("ROW-WALKER"))),
        layer("ROW-LEGS", 10, &row("ROW-LEGS", "Legs", "DRW-LEGS", Some("ROW-WALKER"))),
        layer("ROW-CHAR", 10, &row("ROW-CHAR", "Character", "DRW-CHAR", None)),
        layer(
            "GRP-RIG",
            5,
            &group("GRP-RIG", "Rig", Some("DRW-CHAR"), None, &["PIX-BODY", "GRP-ARM", "PIX-HEAD"], pivoted(50.0, 45.0)),
        ),
        layer(
            "GRP-ARM",
            5,
            &group(
                "GRP-ARM",
                "Arm",
                Some("DRW-CHAR"),
                Some("GRP-RIG"),
                &["PIX-UPPER", "PIX-HAND"],
                pivoted(62.0, 46.0),
            ),
        ),
    ];
    let mut shared = Vec::new();
    let mut textures = Vec::new();
    for (id, name, drawing, parent, area, colour) in parts {
        layers.push(layer(id, 0, &pixel(id, name, drawing, parent, area)));
        let [x0, y0, x1, y1] = area;
        let (w, h) = (x1 - x0, y1 - y0);
        let texture = format!("TEX-{id}");
        let picture = Texture {
            width: u16::try_from(w).unwrap_or(0),
            height: u16::try_from(h).unwrap_or(0),
            pixels: colour.repeat((w * h) as usize),
        };
        textures.push((texture.clone(), texture::encode(&picture).unwrap_or_default()));
        let n = |v: u32| Cell::Int(i64::from(v));
        shared.push(vec![text(id), Cell::Int(1), text(&texture), n(w), n(h), n(x0), n(y0), n(w), n(h)]);
    }
    let drawings = [
        drawing("DRW-TORSO", "ROW-TORSO", &["PIX-TORSO"]),
        drawing("DRW-LEGS", "ROW-LEGS", &["PIX-LEGS"]),
        drawing("DRW-CHAR", "ROW-CHAR", &["PIX-PROP", "GRP-RIG"]),
    ];
    let drawings: Vec<Vec<Cell>> =
        drawings.iter().map(|d| vec![text(d.get("id").and_then(Value::as_str).unwrap_or_default()), blob(d)]).collect();
    let scene = json!({"v": 5, "lMD": DATE, "id": RIG_SCENE, "na": "Scene 1", "cD": DATE,
        "re": {"w": 200, "h": 100}, "fr": 24, "tH": {"v": 1, "r": [], "c": []}, "cL": null,
        "lO": ["BG", "ROW-CHAR", "ROW-WALKER"], "tF": 1, "ma": []});
    let scene_db = sqlitewrite::write(&[
        NewTable::new("meta_i", &kept::META_I, &[0], vec![vec![text("v"), Cell::Int(1)]]),
        NewTable::new("animationClip", &kept::CLIP_ROW, &[0], vec![vec![text(RIG_SCENE), blob(&scene)]]),
        NewTable::new("layers", &kept::LAYERS, &[0], layers),
        NewTable::new("drawings", &kept::DRAWINGS, &[0], drawings),
    ]);
    let me = json!({"v": 1, "id": RIG_PROJECT, "na": "Rig", "re": {"w": 200, "h": 100}, "fr": 24, "cD": DATE,
        "oD": DATE, "tC": RIG_SCENE});
    let edit = json!({"v": 6, "cF": 1, "sC": RIG_SCENE, "sAL": "ROW-CHAR", "sCL": "PIX-PROP", "sD": "DRW-CHAR",
        "sE": null, "ssAL": [], "ssCL": [], "ssAD": [], "ssEF": [], "sCG": [], "sKI": [], "hC": [], "eC": [],
        "sPC": [], "eE": true, "mT": true});
    let data = sqlitewrite::write(&[
        NewTable::new("meta_i", &kept::META_I, &[0], vec![vec![text("v"), Cell::Int(1)]]),
        NewTable::new("meta_d", &kept::META_D, &[0], vec![vec![text("me"), blob(&me)], vec![text("eS"), blob(&edit)]]),
        NewTable::new("scenes", &kept::SCENES, &[0], vec![vec![text(RIG_SCENE), Cell::Int(0)]]),
        NewTable::new("res_anim_clips", &kept::CLIPS, &[0], vec![vec![text(RIG_SCENE)]]),
        NewTable::new("res_shared_textures", &kept::SHARED, &[0, 1], shared),
    ]);
    let mut zip = ZipWriter::new(1_764_583_200);
    zip.folder(RIG_PROJECT);
    zip.file(&format!("{RIG_PROJECT}/data"), &data);
    zip.file(&format!("{RIG_PROJECT}/Animations/{RIG_SCENE}.tsanim"), &scene_db);
    for (name, bytes) in &textures {
        zip.file(&format!("{RIG_PROJECT}/Textures/{name}"), bytes);
    }
    zip.finish()
}

#[cfg(test)]
mod tests {
    use crate::project::Project;

    /// Each row's name, depth and whether it is a group; each drawing layer's too, under its row.
    fn outline(p: &Project) -> Vec<(String, usize, bool)> {
        let mut out = Vec::new();
        for r in &p.scenes[0].layers {
            out.push((r.name.clone(), r.depth, r.is_group()));
            for d in r.drawings.iter().filter(|d| d.covers(1)) {
                for l in &d.layers {
                    out.push((format!("  {}", l.name), l.depth, l.is_group()));
                }
            }
        }
        out
    }

    #[test]
    fn a_rig_of_groups_without_bones_comes_in_as_groups_holding_its_parts_where_they_were_drawn() {
        let opened = super::super::read(&super::rig()).unwrap();
        let p = &opened.project;
        let o = |n: &str, d: usize, g: bool| (n.to_owned(), d, g);
        assert_eq!(
            outline(p),
            [
                o("Walker", 0, true),
                o("Torso", 1, false),
                o("  Torso", 0, false),
                o("Legs", 1, false),
                o("  Legs", 0, false),
                o("Character", 0, false),
                o("  Rig", 0, true),
                o("  Head", 1, false),
                o("  Arm", 1, true),
                o("  Hand", 2, false),
                o("  Upper Arm", 2, false),
                o("  Body", 1, false),
                o("  Prop", 0, false),
            ]
        );
        assert!(opened.skipped.is_empty(), "{:?}", opened.skipped);
        // the parts where they were painted, the groups moving nothing
        let character = &p.scenes[0].layers[3].drawings[0];
        let hand = &character.layers[3];
        assert_eq!((hand.pixels.painted_bounds().x0, hand.pixels.painted_bounds().y0), (72, 43));
        assert!(hand.transform.is_identity() && hand.groups.iter().all(|g| g.transform.is_identity()));
        assert_eq!(character.layers[2].transform.pivot, Some(crate::geom::Vec2::new(62.0, 46.0)));
        // the file's selection: Prop, on the character's row
        assert_eq!((opened.state.layer, opened.state.drawing_layer), (3, 6));
    }
}
