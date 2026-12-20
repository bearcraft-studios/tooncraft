use super::*;
use crate::export::psd::tests::{Cursor, DVal, Ed, File, engine, read};
use crate::project::Project;
use crate::transform::Transform;

const RED: [u8; 4] = [255, 0, 0, 255];

/// A project's sources with no symbols.
fn src() -> PsdSource<'static> {
    PsdSource {
        ids: Box::leak(Box::new(FileIds::default())),
        symbols: &[],
        pictures: Box::leak(Box::new(SymbolPictures::default())),
    }
}

/// A scene 20 x 10: a group of rows G holding A (one layer, a red block at 2, 2); B at half opacity
/// with two layers, Ink (a block at 10, 5) over Paint; C, hidden, one layer.
fn scene() -> Clip {
    let mut p = Project::new("t", 20, 10, 24);
    let g = p.new_row_group("G");
    let mut a = p.new_animation_layer("A");
    a.depth = 1;
    a.drawings[0].layers[0].pixels.paste(2, 2, 2, 2, &RED.repeat(4));
    let mut b = p.new_animation_layer("B");
    b.opacity = 0.5;
    let mut ink = p.new_drawing_layer("Ink");
    ink.pixels.paste(10, 5, 1, 1, &RED);
    b.drawings[0].layers[0].name = "Paint".to_owned();
    b.drawings[0].layers.insert(0, ink);
    let mut c = p.new_animation_layer("C");
    c.visible = false;
    let mut clip = p.scenes[0].clone();
    clip.layers = vec![g, a, b, c];
    clip.settle_groups();
    clip
}

fn export(clip: &Clip, settings: PsdSettings) -> File {
    let bytes = frame_psd(clip, src(), 1, (20, 10), settings, &[0; 20 * 10 * 4], "Test", 2048).unwrap();
    // EXPORT_KEEP=<file> keeps the scene's PSD, to check with other programs
    if let Some(keep) = std::env::var_os("EXPORT_KEEP").filter(|_| settings == PsdSettings::default()) {
        std::fs::write(keep, &bytes).unwrap();
    }
    read(&bytes)
}

fn names(f: &File) -> Vec<&str> {
    f.records.iter().map(|r| r.name.as_str()).collect()
}

#[test]
fn rows_are_folders_only_when_they_must_be_and_a_lone_layer_takes_the_rows_name() {
    let f = export(&scene(), PsdSettings::default());
    // bottom first: the paper, C (hidden: a folder), B (half opacity: a folder), the group G
    // holding A's one layer named after A
    assert_eq!(
        names(&f),
        [
            "Background",
            "</Layer group>",
            "Layer 1",
            "C",
            "</Layer group>",
            "Paint",
            "Ink",
            "B",
            "</Layer group>",
            "A",
            "G",
        ]
    );
    let r = |name: &str| f.records.iter().find(|r| r.name == name).unwrap();
    // C's folder hidden; B's at 127; G open, Pass Through
    assert_eq!(r("C").flags & 2, 2);
    assert_eq!(r("B").opacity, 127);
    assert_eq!((&r("G").blend, &r("G").block(b"lsct").unwrap()[..4]), (b"pass", &[0, 0, 0, 1][..]));
    // A's pixels where they are, Ink's one pixel
    assert_eq!((r("A").rect, r("A").pixel(3, 3)), ([2, 2, 4, 4], RED));
    assert_eq!(r("Ink").rect, [10, 5, 11, 6]);
    // the paper: white, shown
    assert_eq!((r("Background").pixel(0, 0), r("Background").flags & 2), ([255, 255, 255, 255], 0));
}

#[test]
fn every_row_a_folder_when_asked_its_layers_keeping_their_names() {
    let f = export(&scene(), PsdSettings { rows_as_folders: true, ..PsdSettings::default() });
    let n = names(&f);
    assert_eq!(&n[n.len() - 5..], ["</Layer group>", "</Layer group>", "Layer 1", "A", "G"]);
}

#[test]
fn layers_lie_where_their_transforms_put_them_with_their_modes_clipping_and_locks() {
    let mut clip = scene();
    {
        let l = &mut clip.layers[1].drawings[0].layers[0];
        l.transform.position.x += 5.0;
        l.blend = crate::blending::Blend::Mode(crate::brush::BlendMode::Screen);
        l.alpha_lock = true;
    }
    clip.layers[2].drawings[0].layers[0].masking.clipped = true;
    let f = export(&clip, PsdSettings::default());
    let r = |name: &str| f.records.iter().find(|r| r.name == name).unwrap();
    assert_eq!((r("A").rect, &r("A").blend, r("A").flags & 1), ([7, 2, 9, 4], b"scrn", 1));
    assert_eq!(r("Ink").clipping, 1);
}

#[test]
fn a_drawings_groups_are_folders_open_unless_folded() {
    let mut p = Project::new("t", 20, 10, 24);
    let mut clip = p.scenes[0].clone();
    let mut g = p.new_layer_group("Shapes");
    g.group = Some(crate::groups::Group { collapsed: true, ..Default::default() });
    let mut inside = p.new_drawing_layer("Inside");
    inside.depth = 1;
    let d = &mut clip.layers[0].drawings[0];
    d.layers.insert(0, inside);
    d.layers.insert(0, g);
    d.settle_groups();
    let f = export(&clip, PsdSettings::default());
    // the drawing has two top-level layers: each keeps its own name
    assert_eq!(names(&f), ["Background", "Layer 1", "</Layer group>", "Inside", "Shapes"]);
    let shapes = f.records.last().unwrap();
    assert_eq!(&shapes.block(b"lsct").unwrap()[..4], &[0, 0, 0, 2]);
}

#[test]
fn effects_rasterized_make_a_row_one_layer_and_left_out_keep_it_as_it_is() {
    let mut p = Project::new("t", 20, 10, 24);
    let blur = crate::effects::Effect::new(p.new_id(), crate::effects::GAUSSIAN_BLUR);
    let mut clip = p.scenes[0].clone();
    clip.layers[0].name = "Soft".to_owned();
    clip.layers[0].drawings[0].layers[0].pixels.paste(8, 4, 2, 2, &RED.repeat(4));
    clip.layers[0].effects.push(blur);
    let left_out = export(&clip, PsdSettings::default());
    let sharp = &left_out.records[1];
    assert_eq!((sharp.name.as_str(), sharp.rect), ("Soft", [8, 4, 10, 6]));
    let rasterized = export(&clip, PsdSettings { rasterize_effects: true, ..PsdSettings::default() });
    assert_eq!(names(&rasterized), ["Background", "Soft"]);
    let soft = &rasterized.records[1];
    // blurred past the block
    assert!(soft.rect[0] < 8 && soft.rect[2] > 10);
}

/// Whether `data` holds `key` as a descriptor's key (a zero length and four letters, or its length
/// and letters).
fn has_key(data: &[u8], key: &str) -> bool {
    let mut k = if key.len() == 4 { vec![0; 4] } else { (key.len() as u32).to_be_bytes().to_vec() };
    k.extend_from_slice(key.as_bytes());
    data.windows(k.len()).any(|w| w == k)
}

#[test]
fn a_frame_animation_has_a_closed_folder_a_frame_the_last_on_top_and_shown() {
    // one row drawn on frames 1 and 2 (two drawings), exported as frames 1 to 3
    let mut p = Project::new("t", 20, 10, 24);
    let mut clip = p.scenes[0].clone();
    clip.layers[0].drawings[0].layers[0].pixels.paste(2, 2, 2, 2, &RED.repeat(4));
    let mut second = p.new_drawing(2, 2);
    second.layers[0].pixels.paste(12, 2, 2, 2, &RED.repeat(4));
    clip.layers[0].drawings.push(second);
    let frames: Vec<(Clip, u32)> = (1..=3).map(|f| (clip.clone(), f)).collect();
    let bytes = frames_psd(&frames, src(), 24, (20, 10), PsdSettings::default(), &[0; 800], "Test", 2048).unwrap();
    let f = read(&bytes);
    // the frame animation's resource: three frames of 4 hundredths, the last active
    let anim = &f.resources.iter().find(|(id, _)| *id == 4000).unwrap().1;
    assert_eq!(&anim[..8], b"maniIRFR");
    assert!(anim.windows(8).any(|w| w == b"8BIMAnDs") && anim.windows(8).any(|w| w == b"8BIMRoll"));
    for k in ["FrIn", "FrID", "FrDl", "FrGA", "FSts", "AFrm", "FsFr"] {
        assert!(has_key(anim, k), "{k}");
    }
    let delay = anim.windows(8).position(|w| w == [0, 0, 0, 0, b'F', b'r', b'D', b'l']).unwrap();
    assert_eq!(&anim[delay + 8..delay + 16], b"long\0\0\0\x04");
    // bottom first: frame 1's records (hidden), then frame 2's, then frame 3's on top (shown)
    let names: Vec<&str> = f.records.iter().map(|r| r.name.as_str()).collect();
    let per_frame = ["</Layer group>", "Background", "Layer 1"];
    assert_eq!(names.len(), 3 * (per_frame.len() + 1));
    for (k, frame) in names.chunks(per_frame.len() + 1).enumerate() {
        assert_eq!(&frame[..3], per_frame);
        assert_eq!(frame[3], format!("Frame {}", k + 1));
    }
    let last = f.records.len() - 1;
    for (i, r) in f.records.iter().enumerate() {
        assert_eq!(r.flags & 2 == 0, i > last - 4, "{} shown only on the last frame", r.name);
        let shmd = r.block(b"shmd").unwrap();
        assert_eq!(&shmd[4..12], b"8BIMmlst");
        assert!(has_key(shmd, "LaID") && has_key(shmd, "LaSt") && has_key(shmd, "FrLs"));
    }
    // the frame folders closed, in Normal
    let folder = f.records.last().unwrap();
    assert_eq!((&folder.block(b"lsct").unwrap()[..12], &folder.blend), (&b"\0\0\0\x028BIMnorm"[..], b"norm"));
    // each frame's own drawing: frame 1 the left block, frames 2 and 3 the right one
    let layer = |k: usize| &f.records[k * 4 + 2];
    assert_eq!((layer(0).rect, layer(1).rect, layer(2).rect), ([2, 2, 4, 4], [12, 2, 14, 4], [12, 2, 14, 4]));
}

#[test]
fn a_video_timeline_has_a_row_of_clips_a_row_each_drawing_lasting_its_frames() {
    // one row: a drawing on frames 1 and 2, then one of two layers on frames 3 to 5
    let mut p = Project::new("t", 20, 10, 24);
    let mut clip = p.scenes[0].clone();
    clip.layers[0].name = "Walk".to_owned();
    clip.layers[0].drawings[0].length = 2;
    clip.layers[0].drawings[0].layers[0].pixels.paste(2, 2, 2, 2, &RED.repeat(4));
    let mut second = p.new_drawing(3, 3);
    let mut top = p.new_drawing_layer("Top");
    top.pixels.paste(12, 2, 2, 2, &RED.repeat(4));
    second.layers.insert(0, top);
    second.layers[1].pixels.paste(6, 6, 1, 1, &RED);
    clip.layers[0].drawings.push(second);
    let bytes =
        video_psd(&[(clip, 0)], src(), 5, 24, (20, 10), PsdSettings::default(), &[0; 800], "Test", 2048).unwrap();
    let f = read(&bytes);
    let ids: Vec<u16> = f.resources.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, [1057, 1005, 1064, 1075, 1078, 1044]);
    let timeline = &f.resources[3].1;
    assert_eq!(&timeline[..4], &16u32.to_be_bytes());
    for k in ["frameStep", "frameRate", "duration", "workOutTime", "globalTrackList", "hasMotion"] {
        assert!(has_key(timeline, k), "{k}");
    }
    // bottom first: the paper, the row's end, the first drawing, the second (laid together,
    // unnamed), the row's start: a row of clips (sub-kind 1), open
    let names: Vec<&str> = f.records.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Background", "</Layer group>", "Layer 1", "", "Walk"]);
    let row = &f.records[4];
    assert_eq!(&row.block(b"lsct").unwrap()[..16], b"\0\0\0\x018BIMpass\0\0\0\x01");
    // the second drawing: both its layers in one picture
    assert_eq!(f.records[3].rect, [6, 2, 14, 7]);
    // each lasting its frames: the second from frame 2 (from 0) for 3, as hundredths of 2400
    let span = |r: &crate::export::psd::tests::Rec| {
        let shmd = r.block(b"shmd").unwrap();
        assert_eq!(&shmd[4..12], b"8BIMtmln");
        let at = shmd.windows(8).position(|w| w == b"\0\0\0\0Strt").unwrap();
        // Strt: an object (class null) of numerator and denominator
        let num = shmd.windows(9).skip(at).position(|w| w == b"numerator").unwrap() + at + 9 + 4;
        i32::from_be_bytes(shmd[num..num + 4].try_into().unwrap())
    };
    assert_eq!((span(&f.records[2]), span(&f.records[3]), span(&f.records[0])), (0, 200, 0));
}

#[test]
fn a_vector_layer_is_kept_as_a_closed_folder_of_its_shapes_unless_rasterized() {
    use crate::colour::Rgba;
    use crate::geom::Vec2;
    use crate::vector::{Paint, VectorShape};
    let mut p = Project::new("t", 20, 10, 24);
    let mut clip = p.scenes[0].clone();
    let mut v = p.new_vector_layer("Ink");
    let square = vec![Vec2::new(5.0, 2.0), Vec2::new(10.0, 2.0), Vec2::new(10.0, 7.0), Vec2::new(5.0, 7.0)];
    let mut outlined = VectorShape::filled(std::slice::from_ref(&square), Rgba::new(1.0, 0.0, 0.0, 1.0));
    outlined.fill = Paint::None;
    outlined.stroke = Paint::Colour(Rgba::new(0.0, 0.0, 1.0, 0.5));
    outlined.stroke_width = 3.0;
    let art = v.vector.as_mut().unwrap();
    art.shapes = vec![VectorShape::filled(&[square], Rgba::new(1.0, 0.0, 0.0, 1.0)), outlined].into();
    v.redraw();
    // moved right by 2: its paths with it
    v.transform.position.x += 2.0;
    clip.layers[0].drawings[0].layers = vec![v];
    let f = export(&clip, PsdSettings::default());
    // bottom first: the paper, the folder's end, the filled shape, the outlined one, the folder (named
    // after the row: the drawing's one layer)
    let names: Vec<&str> = f.records.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Background", "</Layer group>", "Layer 1", "Layer 1", "Layer 1"]);
    let folder = &f.records[4];
    assert_eq!(&folder.block(b"lsct").unwrap()[..4], &[0, 0, 0, 2]);
    let [filled, outlined] = [&f.records[2], &f.records[3]];
    assert!(filled.channels.is_empty() && filled.rect == [0; 4]);
    // the path: version 3, the fill rule records, a closed part of four points, at fractions of the
    // canvas (x 7 of 20 = 0.35, y 2 of 10 = 0.2)
    let mask = filled.block(b"vmsk").unwrap();
    assert_eq!(&mask[..8], &[0, 0, 0, 3, 0, 0, 0, 0]);
    let record = |k: usize| &mask[8 + 26 * k..8 + 26 * (k + 1)];
    assert_eq!((&record(0)[..2], &record(1)[..2]), (&[0, 6][..], &[0, 8][..]));
    assert_eq!(&record(2)[..4], &[0, 0, 0, 4]);
    let anchor = record(3);
    let fixed = |at: usize| i32::from_be_bytes(anchor[at..at + 4].try_into().unwrap()) as f64 / 16_777_216.0;
    assert_eq!(&anchor[..2], &[0, 2]);
    assert!((fixed(10) - 0.2).abs() < 1e-6 && (fixed(14) - 0.35).abs() < 1e-6);
    // the fill's colour; the stroke style only for the stroked one (a half-blue stroke 3 wide, its
    // fill off), none for the filled one
    let soco = filled.block(b"SoCo").unwrap();
    assert!(soco.windows(4).any(|w| w == b"RGBC"));
    let enabled = |d: &[u8], k: &str| {
        let at = d.windows(k.len()).position(|w| w == k.as_bytes()).unwrap() + k.len();
        assert_eq!(&d[at..at + 4], b"bool");
        d[at + 4] == 1
    };
    assert!(filled.block(b"vstk").is_none());
    let b = outlined.block(b"vstk").unwrap().to_vec();
    assert_eq!((enabled(&b, "strokeEnabled"), enabled(&b, "fillEnabled")), (true, false));
    let width = b.windows(20).position(|w| w == b"strokeStyleLineWidth").unwrap() + 20;
    assert_eq!(&b[width..width + 8], b"UntF#Pxl");
    assert_eq!(f64::from_be_bytes(b[width + 8..width + 16].try_into().unwrap()), 3.0);
    // rasterized: one layer of pixels
    let flat = export(&clip, PsdSettings { rasterize_vectors: true, ..PsdSettings::default() });
    assert_eq!(flat.records.len(), 2);
    assert_eq!(flat.records[1].pixel(9, 4), RED);
}

#[test]
fn a_path_layer_keeps_its_pixels_with_its_path_and_a_gradient_fill_and_stroke() {
    use crate::colour::Rgba;
    use crate::geom::Vec2;
    use crate::vector::gradient::{Gradient, GradientKind, Stop};
    use crate::vector::path::Subpath;
    use crate::vector::path_layer::PathArt;
    use crate::vector::{Paint, VectorShape};
    let mut p = Project::new("t", 20, 10, 24);
    let mut clip = p.scenes[0].clone();
    // a square 4..12 x 1..9; a linear fill red to half-clear blue across it from its left to its
    // right (8 long, the square 8 wide: 100 %), a radial stroke out from its middle
    let corners = [Vec2::new(4.0, 1.0), Vec2::new(12.0, 1.0), Vec2::new(12.0, 9.0), Vec2::new(4.0, 9.0)];
    let fill = Gradient {
        kind: GradientKind::Linear,
        stops: vec![
            Stop { colour: Rgba::new(1.0, 0.0, 0.0, 1.0), at: 0.0 },
            Stop { colour: Rgba::new(0.5, 0.25, 0.0, 1.0), at: 0.3 },
            Stop { colour: Rgba::new(0.0, 0.0, 1.0, 0.5), at: 1.0 },
        ],
        start: Vec2::new(4.0, 5.0),
        end: Vec2::new(12.0, 5.0),
    };
    let stroke =
        Gradient { kind: GradientKind::Radial, start: Vec2::new(8.0, 5.0), end: Vec2::new(8.0, 1.0), ..fill.clone() };
    let art = PathArt {
        shape: VectorShape {
            subpaths: vec![Subpath::polygon(&corners)],
            fill: Paint::of_gradient(&fill),
            stroke: Paint::of_gradient(&stroke),
            stroke_width: 2.0,
            ..VectorShape::default()
        },
        ..PathArt::default()
    };
    let l = p.new_path_layer("Shape 1", art);
    clip.layers[0].drawings[0].layers = vec![l];
    let f = export(&clip, PsdSettings::default());
    let r = f.records.iter().find(|r| r.name == "Layer 1").unwrap();
    // its pixels, as rasterized
    let flat = export(&clip, PsdSettings { rasterize_vectors: true, ..PsdSettings::default() });
    let flat_r = flat.records.iter().find(|r| r.name == "Layer 1").unwrap();
    assert!(!r.channels.is_empty());
    assert_eq!((r.rect, &r.channels), (flat_r.rect, &flat_r.channels));
    assert!(flat_r.block(b"vmsk").is_none() && flat_r.block(b"GdFl").is_none());
    // the path, and the fill as a gradient fill
    assert!(r.block(b"vmsk").is_some() && r.block(b"SoCo").is_none());
    let mut c = Cursor::new(r.block(b"GdFl").unwrap());
    assert_eq!(c.u32(), 16);
    let d = c.descriptor();
    assert_eq!(d.keys(), ["Dthr", "gradientsInterpolationMethod", "Angl", "Type", "Algn", "Scl ", "Grad"]);
    assert_eq!(d.get("Dthr"), &DVal::Bool(false));
    assert_eq!(d.get("Algn"), &DVal::Bool(true));
    assert_eq!(
        d.get("gradientsInterpolationMethod"),
        &DVal::Enum("gradientInterpolationMethodType".into(), "Smoo".into())
    );
    assert_eq!(d.get("Type"), &DVal::Enum("GrdT".into(), "Lnr ".into()));
    assert_eq!(d.get("Angl"), &DVal::Unit("#Ang".into(), 0.0));
    let DVal::Unit(unit, scale) = d.get("Scl ") else { panic!() };
    assert_eq!(unit, "#Prc");
    assert!((scale - 100.0).abs() < 1e-3, "{scale}");
    let grad = d.get("Grad").obj();
    assert_eq!(grad.class, "Grdn");
    assert_eq!(grad.keys(), ["Nm  ", "GrdF", "Intr", "Clrs", "Trns"]);
    assert_eq!((grad.get("GrdF"), grad.get("Intr").f64()), (&DVal::Enum("GrdF".into(), "CstS".into()), 4096.0));
    let colours = grad.get("Clrs").list();
    assert_eq!(colours.len(), 3);
    let second = colours[1].obj();
    assert_eq!(second.class, "Clrt");
    let clr = second.get("Clr ").obj();
    // 8 bits a part, cut: 0.25 x 255 = 63.75 is 63
    assert_eq!((clr.class.as_str(), clr.get("Rd  ").f64(), clr.get("Grn ").f64()), ("RGBC", 127.0, 63.0));
    assert_eq!(second.get("Type"), &DVal::Enum("Clry".into(), "UsrS".into()));
    // places over 4096, cut: 0.3 x 4096 = 1228.8 is 1228
    assert_eq!((second.get("Lctn"), second.get("Mdpn")), (&DVal::Long(1228), &DVal::Long(50)));
    let opacities = grad.get("Trns").list();
    let last = opacities[2].obj();
    assert_eq!(last.class, "TrnS");
    assert_eq!((last.get("Opct"), last.get("Lctn")), (&DVal::Unit("#Prc".into(), 50.0), &DVal::Long(4096)));
    // the stroke: a gradient layer, at full opacity, radial, its radius half the square: 100 %; the
    // line up the page turned 90 degrees
    let mut c = Cursor::new(r.block(b"vstk").unwrap());
    c.u32();
    let s = c.descriptor();
    assert_eq!((s.get("strokeEnabled"), s.get("fillEnabled")), (&DVal::Bool(true), &DVal::Bool(true)));
    assert_eq!(s.get("strokeStyleOpacity"), &DVal::Unit("#Prc".into(), 100.0));
    assert_eq!(s.get("strokeStyleMiterLimit"), &DVal::Double(10.0));
    let content = s.get("strokeStyleContent").obj();
    assert_eq!(content.class, "gradientLayer");
    assert_eq!(content.get("Type"), &DVal::Enum("GrdT".into(), "Rdl ".into()));
    assert!((content.get("Angl").f64() - 90.0).abs() < 1e-3);
    assert!((content.get("Scl ").f64() - 100.0).abs() < 1e-3);
}

#[test]
fn the_stroke_style_is_left_out_for_a_stroke_that_shows_nothing_and_the_fill_switch_follows_alpha() {
    use crate::colour::Rgba;
    use crate::geom::Vec2;
    use crate::vector::gradient::{Gradient, GradientKind, Stop};
    use crate::vector::{Paint, VectorShape};
    let square = vec![Vec2::new(5.0, 2.0), Vec2::new(10.0, 2.0), Vec2::new(10.0, 7.0), Vec2::new(5.0, 7.0)];
    let clear = |a: Rgba| Gradient {
        kind: GradientKind::Linear,
        stops: vec![Stop { colour: a, at: 0.0 }, Stop { colour: Rgba::new(0.0, 0.0, 1.0, 0.0), at: 1.0 }],
        start: Vec2::new(5.0, 2.0),
        end: Vec2::new(10.0, 7.0),
    };
    let shape = |fill: Paint, stroke: Paint, width: f32| VectorShape {
        fill,
        stroke,
        stroke_width: width,
        ..VectorShape::filled(std::slice::from_ref(&square), Rgba::new(1.0, 0.0, 0.0, 1.0))
    };
    let red = Paint::Colour(Rgba::new(1.0, 0.0, 0.0, 1.0));
    let clear_red = Paint::Colour(Rgba::new(1.0, 0.0, 0.0, 0.0));
    let shapes = vec![
        // a clear red stroke, an all-clear gradient stroke, no stroke, an unseen width: no style
        shape(red.clone(), clear_red.clone(), 3.0),
        shape(red.clone(), Paint::of_gradient(&clear(Rgba::new(1.0, 0.0, 0.0, 0.0))), 3.0),
        shape(red.clone(), Paint::None, 3.0),
        shape(red.clone(), red.clone(), 0.0),
        // a stroke that shows: the style, the fill switch off for a clear red fill (its colour still
        // written) and for an all-clear gradient (still its gradient), on for a stop that shows
        shape(clear_red.clone(), red.clone(), 1.0),
        shape(Paint::of_gradient(&clear(Rgba::new(1.0, 0.0, 0.0, 0.0))), red.clone(), 1.0),
        shape(Paint::of_gradient(&clear(Rgba::new(1.0, 0.0, 0.0, 0.1))), red.clone(), 1.0),
    ];
    let mut p = Project::new("t", 20, 10, 24);
    let mut clip = p.scenes[0].clone();
    let mut v = p.new_vector_layer("Ink");
    v.vector.as_mut().unwrap().shapes = shapes.into();
    v.redraw();
    clip.layers[0].drawings[0].layers = vec![v];
    let f = export(&clip, PsdSettings::default());
    // bottom first: the paper, the folder's end, the shapes in order, the folder
    let records = &f.records[2..9];
    let styled: Vec<bool> = records.iter().map(|r| r.block(b"vstk").is_some()).collect();
    assert_eq!(styled, [false, false, false, false, true, true, true]);
    let fill_on = |r: &crate::export::psd::tests::Rec| {
        let mut c = Cursor::new(r.block(b"vstk").unwrap());
        c.u32();
        c.descriptor().get("fillEnabled").clone()
    };
    let on: Vec<DVal> = records[4..].iter().map(fill_on).collect();
    assert_eq!(on, [DVal::Bool(false), DVal::Bool(false), DVal::Bool(true)]);
    let mut c = Cursor::new(records[4].block(b"SoCo").unwrap());
    c.u32();
    assert_eq!(c.descriptor().get("Clr ").obj().get("Rd  ").f64(), 255.0);
    assert!(records[5].block(b"GdFl").is_some() && records[5].block(b"SoCo").is_none());
}

#[test]
fn a_video_clips_video_and_sound_rows_and_a_camera_leave_nothing() {
    // a video's own clip: its video row over its sound row, a hidden camera and a picture row
    let mut p = Project::new("t", 20, 10, 24);
    let id = p.add_video("beach", std::sync::Arc::new(Vec::new()), (20, 10), 24.0, 1.0).unwrap();
    let clip_id = p.new_video_clip(id, true).unwrap();
    let mut clip = (*p.symbol(clip_id).unwrap().clip).clone();
    // the video row's picture as the deck gives it
    clip.layers[0].drawings[0].layers[0].pixels.paste(0, 0, 2, 2, &RED.repeat(4));
    let mut camera = p.new_camera_row((20, 10));
    camera.visible = false;
    clip.layers.insert(0, camera);
    let mut a = p.new_animation_layer("A");
    a.drawings[0].layers[0].pixels.paste(2, 2, 2, 2, &RED.repeat(4));
    clip.layers.insert(0, a);
    let names: Vec<&str> = clip.layers.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["A", "Camera", "Video", "Audio"]);
    for f in [
        read(&frame_psd(&clip, src(), 1, (20, 10), PsdSettings::default(), &[0; 800], "Test", 2048).unwrap()),
        read(
            &video_psd(&[(clip.clone(), 0)], src(), 24, 24, (20, 10), PsdSettings::default(), &[0; 800], "Test", 2048)
                .unwrap(),
        ),
    ] {
        // the paper (hidden in a video's clip) and A alone
        let n: Vec<&str> =
            f.records.iter().map(|r| r.name.as_str()).filter(|n| !n.is_empty() && !n.starts_with("</")).collect();
        assert!(n.first() == Some(&"Background") && n.last() == Some(&"A"), "{n:?}");
        assert!(!n.iter().any(|n| ["Video", "Audio", "Camera"].contains(n)), "{n:?}");
    }
}

#[test]
fn a_scene_with_a_camera_is_written_through_it_on_the_cameras_canvas() {
    // red on the canvas's left half, green on its right; a 10 x 10 camera over the right half
    let mut p = Project::new("t", 20, 10, 24);
    let mut clip = p.scenes[0].clone();
    let green = [0, 255, 0, 255];
    let px = &mut clip.layers[0].drawings[0].layers[0].pixels;
    px.paste(0, 0, 10, 10, &RED.repeat(100));
    px.paste(10, 0, 10, 10, &green.repeat(100));
    let mut camera = p.new_camera_row((20, 10));
    let c = crate::camera::Camera::new(10, 10);
    camera.camera = Some(c);
    camera.transform = c.placed_on((30, 10));
    clip.layers.insert(0, camera.clone());
    assert_eq!(psd_canvas(&clip, (20, 10)), (10, 10));
    let f = read(&frame_psd(&clip, src(), 1, (10, 10), PsdSettings::default(), &[0; 400], "Test", 2048).unwrap());
    assert_eq!((f.width, f.height), (10, 10));
    let layer = f.records.iter().find(|r| r.name == "Layer 1").unwrap();
    // what the camera frames: green, over the camera's whole picture
    assert_eq!((layer.rect, layer.pixel(0, 0), layer.pixel(9, 9)), ([0, 0, 10, 10], green, green));
    // turned a half turn over the canvas's middle (20 x 10): the halves change places
    let c = crate::camera::Camera::new(20, 10);
    camera.camera = Some(c);
    camera.transform = Transform { rotation: std::f32::consts::PI, ..c.placed_on((20, 10)) };
    clip.layers[0] = camera;
    assert_eq!(psd_canvas(&clip, (20, 10)), (20, 10));
    let f = read(&frame_psd(&clip, src(), 1, (20, 10), PsdSettings::default(), &[0; 800], "Test", 2048).unwrap());
    let layer = f.records.iter().find(|r| r.name == "Layer 1").unwrap();
    assert_eq!((layer.pixel(2, 5), layer.pixel(17, 5)), (green, RED));
    // no camera: the canvas
    assert_eq!(psd_canvas(&p.scenes[0], (20, 10)), (20, 10));
}

/// PSD_LIVE_KEEP=<folder> keeps a test's PSD there as `name`, to check with other programs.
fn keep(name: &str, bytes: &[u8]) {
    if let Some(dir) = std::env::var_os("PSD_LIVE_KEEP") {
        std::fs::write(std::path::Path::new(&dir).join(name), bytes).unwrap();
    }
}

/// A project's sources.
fn src_of(p: &Project) -> PsdSource<'_> {
    PsdSource { ids: &p.file, symbols: &p.symbols, pictures: Box::leak(Box::new(p.waiting_pictures())) }
}

#[test]
fn a_text_layer_is_kept_live_beside_its_pixels_unless_text_is_rasterized() {
    let mut p = Project::new("t", 200, 100, 24);
    let art = crate::text::TextArt {
        text: "Hi\nyou".into(),
        size: 20.0,
        colour: crate::colour::Rgba::new(1.0, 0.0, 0.0, 1.0),
        ..crate::text::TextArt::default()
    };
    let mut l = p.new_text_layer("Words", art.clone());
    l.transform.position = crate::geom::Vec2::new(30.0, 40.0);
    let mut clip = p.scenes[0].clone();
    clip.layers[0].name = "A".into();
    clip.layers[0].drawings[0].layers = vec![l];
    let export = |rasterize_text| {
        let settings = PsdSettings { rasterize_text, ..PsdSettings::default() };
        let bytes = frame_psd(&clip, src_of(&p), 1, (200, 100), settings, &[0; 200 * 100 * 4], "Test", 2048).unwrap();
        keep(if rasterize_text { "text-flat.psd" } else { "text-live.psd" }, &bytes);
        read(&bytes)
    };
    let live = export(false);
    let flat = export(true);
    // named after its row, its pixels as the rasterized one's
    let (r, flat_r) =
        (live.records.iter().find(|r| r.name == "A").unwrap(), flat.records.iter().find(|r| r.name == "A").unwrap());
    assert!(!r.channels[3].1.is_empty());
    assert_eq!((r.rect, &r.channels), (flat_r.rect, &flat_r.channels));
    assert!(flat_r.block(b"TySh").is_none() && flat.global(b"Txt2").is_none());
    let mut c = Cursor::new(r.block(b"TySh").unwrap());
    c.u16();
    let m: Vec<f64> = (0..6).map(|_| c.f64()).collect();
    // the anchor: the first baseline at the left, where the layer's origin lands plus the baseline
    let (laid, _, _) = art.lay_out(&Default::default(), 0).unwrap();
    let base = laid.lines[0].baseline;
    assert_eq!(m, [1.0, 0.0, 0.0, 1.0, 30.0, f64::from(40.0 + base)]);
    c.take(6);
    let d = c.descriptor();
    assert_eq!(d.get("Txt ").text(), "Hi\ryou");
    let bounds = d.get("bounds").obj();
    assert_eq!((bounds.get("Left").f64(), bounds.get("Top ").f64()), (0.0, f64::from((-base / 72.0) * 72.0)));
    assert!((bounds.get("Rght").f64() - f64::from(laid.width)).abs() < 1e-3);
    let DVal::Raw(engine_bytes) = d.get("EngineData") else { panic!() };
    let e = engine(engine_bytes);
    let lengths: Vec<&str> = e.at(&["EngineDict", "StyleRun", "RunLengthArray"]).list().iter().map(Ed::num).collect();
    // "Hi" and its break, then "you" and the closing return
    assert_eq!(lengths, ["3", "4"]);
    let sheet = e.at(&["EngineDict", "StyleRun", "RunArray"]).list()[0].at(&["StyleSheet", "StyleSheetData"]);
    assert_eq!(sheet.get("FontSize").num(), "20");
    let fill: Vec<&str> = sheet.at(&["FillColor", "Values"]).list().iter().map(Ed::num).collect();
    assert_eq!(fill, ["1.0", "1.0", "0.0", "0.0"]);
    assert!(live.global(b"Txt2").is_some());
}

/// A project 20 x 10 whose scene shows symbol "Symbol 1" (a red block 2 x 2 at 2, 2 on frame 1,
/// at 6, 2 on frame 2) on two rows, the second moved 5, 3; and a third row showing its frame 2.
fn symbols() -> (Project, Clip) {
    let mut p = Project::new("t", 20, 10, 24);
    let mut clip = p.scenes[0].clone();
    let row = &mut clip.layers[0];
    row.drawings[0].length = 1;
    row.drawings[0].layers[0].pixels.paste(2, 2, 2, 2, &RED.repeat(4));
    let mut second = row.drawings[0].clone();
    (second.id, second.layers[0].id) = (p.new_id(), p.new_id());
    second.start = 2;
    second.layers[0].pixels = Raster::new(20, 10);
    second.layers[0].pixels.paste(6, 2, 2, 2, &RED.repeat(4));
    row.drawings.push(second);
    let at = p.symbol_from_rows(&mut clip, (20, 10), &[0], None, 1).unwrap();
    // copies of the row with ids of their own
    let mut copy = |name: &str| {
        let mut r = clip.layers[at].clone();
        r.name = name.into();
        (r.id, r.drawings[0].id, r.drawings[0].layers[0].id) = (p.new_id(), p.new_id(), p.new_id());
        r
    };
    let mut moved = copy("Moved");
    moved.drawings[0].layers[0].transform.position.x += 5.0;
    moved.drawings[0].layers[0].transform.position.y += 3.0;
    let mut later = copy("Later");
    later.drawings[0].layers[0].symbol.as_mut().unwrap().time = 2;
    clip.layers.insert(0, moved);
    clip.layers.insert(0, later);
    (p, clip)
}

#[test]
fn a_symbol_layer_is_a_smart_object_showing_its_frame_as_a_psd_kept_once() {
    let (p, clip) = symbols();
    let shown = p.with_symbols_at(&clip, 1, (20, 10));
    let bytes = frame_psd(&shown, src_of(&p), 1, (20, 10), PsdSettings::default(), &[0; 800], "Test", 2048).unwrap();
    keep("symbols.psd", &bytes);
    let f = read(&bytes);
    let rec = |name: &str| f.records.iter().find(|r| r.name == name).unwrap();
    let placed = |name: &str| {
        let mut c = Cursor::new(rec(name).block(b"PlLd").unwrap());
        c.take(8);
        let n = c.u8() as usize;
        let id = String::from_utf8(c.take(n).to_vec()).unwrap();
        c.take(16);
        (id, (0..8).map(|_| c.f64()).collect::<Vec<_>>())
    };
    let (still, still_corners) = placed("Symbol 1");
    let (moved, moved_corners) = placed("Moved");
    let (later, _) = placed("Later");
    // where its clip's canvas lies: as it is, and moved 5, 3
    assert_eq!(still_corners, [0.0, 0.0, 20.0, 0.0, 20.0, 10.0, 0.0, 10.0]);
    assert_eq!(moved_corners, [5.0, 3.0, 25.0, 3.0, 25.0, 13.0, 5.0, 13.0]);
    // one file for each frame shown: the same frame shares one
    assert_eq!(still, moved);
    assert_ne!(still, later);
    assert_eq!((still.len(), still.to_uppercase()), (36, still.clone()));
    // its pixels beside it, where they show
    assert_eq!((rec("Moved").pixel(8, 6), rec("Later").pixel(7, 3), rec("Later").pixel(3, 3)), (RED, RED, [0; 4]));
    // the layer's own id, as the project file keeps it
    let mut c = Cursor::new(rec("Symbol 1").block(b"SoLd").unwrap());
    c.take(12);
    let d = c.descriptor();
    let layer = &shown.layers[2].drawings[0].layers[0];
    assert_eq!(d.get("placed").text(), p.file.uuid(crate::projfile::Kind::Object, layer.id));
    assert_eq!((d.get("Idnt").text(), d.get("Sz  ").obj().get("Wdth").f64()), (still.clone(), 20.0));

    let files = linked(&f);
    assert_eq!(
        files.iter().map(|(id, name, _)| (id.as_str(), name.as_str())).collect::<Vec<_>>(),
        [(later.as_str(), "Symbol 1.psd"), (still.as_str(), "Symbol 1.psd")]
    );
    // the PSDs inside: the clip's frame at its own size, the paper hidden, no flattened picture
    for (id, _, data) in &files {
        let inner = read(data);
        assert_eq!((inner.width, inner.height), (20, 10));
        assert!(inner.composite.iter().all(Vec::is_empty) && inner.globals.is_empty());
        let paper = inner.records.first().unwrap();
        assert_eq!((paper.name.as_str(), paper.flags & 2), ("Background", 2));
        let block = inner.records.iter().find(|r| r.name == "Layer 1").unwrap();
        let at = if *id == later { (7, 3) } else { (3, 3) };
        assert_eq!(block.pixel(at.0, at.1), RED);
    }
}

/// The files of a PSD's `lnk2`: id, name and bytes.
fn linked(f: &File) -> Vec<(String, String, Vec<u8>)> {
    let Some(lnk) = f.global(b"lnk2") else { return Vec::new() };
    let mut c = Cursor::new(lnk);
    let mut out = Vec::new();
    while c.left() >= 8 {
        let len = c.u64() as usize;
        if len == 0 {
            break;
        }
        let start = c.at;
        c.take(8);
        let n = c.u8() as usize;
        let id = String::from_utf8(c.take(n).to_vec()).unwrap();
        let name = String::from_utf16(&c.unicode()).unwrap().trim_end_matches('\0').to_owned();
        c.take(8);
        let size = c.u64() as usize;
        c.u8();
        let data = c.take(size).to_vec();
        c.at = start + len;
        c.take((4 - c.at % 4) % 4);
        out.push((id, name, data));
    }
    out
}

#[test]
fn a_symbol_inside_a_symbol_nests_and_a_symbol_inside_itself_is_pixels() {
    let mut p = Project::new("t", 20, 10, 24);
    let mut clip = p.scenes[0].clone();
    clip.layers[0].drawings[0].layers[0].pixels.paste(2, 2, 2, 2, &RED.repeat(4));
    p.symbol_from_rows(&mut clip, (20, 10), &[0], Some("Inner".into()), 1).unwrap();
    p.symbol_from_rows(&mut clip, (20, 10), &[0], Some("Outer".into()), 1).unwrap();
    let shown = p.with_symbols_at(&clip, 1, (20, 10));
    let f = read(&frame_psd(&shown, src_of(&p), 1, (20, 10), PsdSettings::default(), &[0; 800], "Test", 2048).unwrap());
    let outer = linked(&f);
    assert_eq!(outer.len(), 1);
    assert_eq!(outer[0].1, "Outer.psd");
    let inner_file = read(&outer[0].2);
    let inner = linked(&inner_file);
    assert_eq!(inner.iter().map(|(_, n, _)| n.as_str()).collect::<Vec<_>>(), ["Inner.psd"]);
    let deepest = read(&inner[0].2);
    assert!(deepest.globals.is_empty());
    assert_eq!(deepest.records.iter().find(|r| r.name == "Layer 1").unwrap().pixel(3, 3), RED);

    // the outer clip showing itself: that layer is its pixels only
    let outer_id = p.symbols.iter().find(|s| s.clip.name == "Outer").unwrap().clip.id;
    let mut q = p.clone();
    let looped = q.new_symbol_layer("Loop", outer_id, crate::geom::Vec2::ZERO);
    q.symbol_mut(outer_id).unwrap().clip.layers[0].drawings[0].layers.push(looped);
    let shown = q.with_symbols_at(&clip, 1, (20, 10));
    let f = read(&frame_psd(&shown, src_of(&q), 1, (20, 10), PsdSettings::default(), &[0; 800], "Test", 2048).unwrap());
    let nested = read(&linked(&f)[0].2);
    let looped = nested.records.iter().find(|r| r.name == "Loop").unwrap();
    assert!(looped.block(b"PlLd").is_none() && looped.block(b"SoLd").is_none());
}

#[test]
fn a_psd_needing_more_records_than_a_file_holds_is_refused() {
    // 32 767 records fit (the count is a signed 16-bit number); one more doesn't
    let ends = |n: usize| (0..n).map(|_| Entry::end()).collect::<Vec<_>>();
    assert_eq!(fits(&ends(MAX_RECORDS)), Ok(()));
    assert_eq!(fits(&ends(MAX_RECORDS + 1)), Err(TooManyLayers { needed: 32_768 }));
    // a scene of 16 400 rows of one layer each, each its own folder: 49 201 records with the paper
    let mut p = Project::new("t", 4, 4, 24);
    let mut clip = p.scenes[0].clone();
    clip.layers = (0..16_400).map(|i| p.new_animation_layer(&format!("R{i}"))).collect();
    let folders = PsdSettings { rows_as_folders: true, ..PsdSettings::default() };
    let made = frame_psd(&clip, src(), 1, (4, 4), folders, &[0; 64], "Test", 2048);
    assert_eq!(made, Err(TooManyLayers { needed: 49_201 }));
    // as plain layers they fit: 16 401 records
    let made = frame_psd(&clip, src(), 1, (4, 4), PsdSettings::default(), &[0; 64], "Test", 2048).unwrap();
    assert_eq!(read(&made).records.len(), 16_401);
}
