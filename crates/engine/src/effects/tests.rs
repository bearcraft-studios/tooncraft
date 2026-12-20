//! Effects: their settings and file keys, values at frames, and what each pass draws.

use serde_json::json;

use super::render::{self, Img, apply, effect_blur, gaussian_blur, img_of, passes};
use super::*;
use crate::easing::Easing;
use crate::keyframes::KeyValue;
use crate::raster::Raster;

#[test]
fn new_effects_start_with_the_apps_settings_and_names() {
    assert_eq!(EffectKind::new(GAUSSIAN_BLUR), EffectKind::GaussianBlur { radius: 20.0, clip_to_bounds: false });
    let EffectKind::DropShadow { radius, colour, opacity, offset, global } = EffectKind::new(DROP_SHADOW) else {
        panic!()
    };
    assert_eq!((radius, colour, opacity, offset, global), (20.0, Rgba::BLACK, 0.6, Vec2::new(20.0, 20.0), true));
    assert_eq!(EffectKind::new(PIXELATE), EffectKind::Pixelate { cell_size: 20, pivot: Vec2::new(0.5, 0.5) });
    let EffectKind::ChromaKey { colour, threshold, feathering } = EffectKind::new(CHROMA_KEY) else { panic!() };
    assert_eq!((colour.rgb_hex(), threshold, feathering), (0x00B140, 0.12, 0.2));
    assert_eq!(EffectKind::new(SHARPNESS), EffectKind::Sharpness { amount: 0.2 });
    assert_eq!(EffectKind::new(HALFTONE), EffectKind::Halftone { size: 10.0, rotation: 0.0, bleed: 0.7 });
    assert_eq!(
        EffectKind::new(STROKE),
        EffectKind::Stroke { width: 5.0, align: StrokeAlign::Outside, colour: Rgba::BLACK, anti_alias: true }
    );
    assert_eq!(EffectKind::new(SPIN), EffectKind::Spin { speed: 1.0, clockwise: true });
    let EffectKind::Noise { target, operation, min, max, seed } = EffectKind::new(NOISE) else { panic!() };
    assert_eq!((target.as_str(), operation, min, max, seed), ("y", Operation::Add, -10.0, 10.0, 0));
    assert_eq!(EffectKind::new(ORIENT), EffectKind::Orient);
    assert_eq!(EffectKind::new(WARP), EffectKind::Warp(crate::distort::Warp::default()));
    assert_eq!(EffectKind::new(MESH), EffectKind::Mesh(mesh::Mesh::default()));
    assert_eq!(EffectKind::new(TURBULENT_DISPLACE), EffectKind::TurbulentDisplace(turbulence::Turbulence::default()));
    for kind in (100..=106).chain(120..=129) {
        assert!(is_effect(kind));
        assert_eq!(EffectKind::new(kind).file_kind(), kind);
        assert_ne!(default_name(kind), "Effect");
    }
    assert!(!is_effect(10) && !is_effect(107) && !is_effect(130));
    let e = Effect::new(7, ADJUSTMENTS);
    assert_eq!((e.name.as_str(), e.visible), ("Adjustments", true));
    // what changes nothing is passed by
    assert!(e.kind.is_identity());
    assert!(EffectKind::GaussianBlur { radius: 0.0, clip_to_bounds: true }.is_identity());
    assert!(
        EffectKind::Stroke { width: 4.0, align: StrokeAlign::Center, colour: Rgba::TRANSPARENT, anti_alias: true }
            .is_identity()
    );
    assert!(EffectKind::new(SPIN).is_identity() && !EffectKind::new(SPIN).draws());
}

#[test]
fn settings_read_with_defaults_for_missing_keys_and_write_leaving_out_what_the_app_leaves_out() {
    let blur = Effect::read(1, GAUSSIAN_BLUR, &json!({"Na": "Soft", "Vi": false, "r": 7.5, "cB": true}));
    assert_eq!((blur.name.as_str(), blur.visible), ("Soft", false));
    assert_eq!(blur.kind, EffectKind::GaussianBlur { radius: 7.5, clip_to_bounds: true });
    assert_eq!(Effect::read(1, GAUSSIAN_BLUR, &json!({})).kind, EffectKind::new(GAUSSIAN_BLUR));
    let shadow = Effect::read(1, DROP_SHADOW, &json!({"c": {"r": 1, "g": 0.5, "b": 0}, "os": [3, -4], "gs": false}));
    let EffectKind::DropShadow { colour, offset, global, opacity, .. } = shadow.kind.clone() else { panic!() };
    assert_eq!((colour, offset, global, opacity), (Rgba::new(1.0, 0.5, 0.0, 1.0), Vec2::new(3.0, -4.0), false, 0.6));
    // pixelate's cell is a whole number; a fraction is cut
    assert_eq!(
        Effect::read(1, PIXELATE, &json!({"cs": 12.9, "pv": [0, 1]})).kind,
        EffectKind::Pixelate { cell_size: 12, pivot: Vec2::new(0.0, 1.0) }
    );
    let stroke = Effect::read(1, STROKE, &json!({"w": 2, "a": 1, "c": {"r": 0, "g": 0, "b": 1, "a": 0.25}}));
    assert_eq!(
        stroke.kind,
        EffectKind::Stroke {
            width: 2.0,
            align: StrokeAlign::Center,
            colour: Rgba::new(0.0, 0.0, 1.0, 0.25),
            anti_alias: true
        }
    );
    // the keys as written: defaults the app leaves out are left out
    let out = |k: &EffectKind| k.keys().into_iter().filter_map(|(k, v)| v.map(|v| (k, v))).collect::<Vec<_>>();
    assert_eq!(out(&EffectKind::new(GAUSSIAN_BLUR)), vec![("r", json!(20))]);
    assert_eq!(out(&EffectKind::new(ADJUSTMENTS)), vec![]);
    assert_eq!(
        out(&EffectKind::Adjustments { hue: 0.5, saturation: 0.0, brightness: -0.25, contrast: 0.0 }),
        vec![("h", json!(0.5)), ("b", json!(-0.25))]
    );
    assert_eq!(out(&EffectKind::new(SPIN)), vec![("s", json!(1))]);
    assert_eq!(out(&EffectKind::new(NOISE)).len(), 5);
    let s = out(&EffectKind::new(STROKE));
    assert_eq!(s, vec![("w", json!(5)), ("a", json!(2)), ("c", json!({"r": 0, "g": 0, "b": 0, "a": 1}))]);
    // a new record: the common keys, the host, then the settings
    let mut e = Effect::new(3, CHROMA_KEY);
    e.visible = false;
    let j = e.json("FX", "HOST", "2026-11-14T00:00:00Z");
    assert_eq!(
        (j["V"].clone(), j["Id"].clone(), j["LI"].clone(), j["Vi"].clone()),
        (json!(3), json!("FX"), json!("HOST"), json!(false))
    );
    assert_eq!(j["Na"], json!("Chroma Key"));
    assert!(j.get("K").is_none() && j.get("DI").is_none());
    // read back the same
    let back = Effect::read(3, CHROMA_KEY, &j);
    assert_eq!(back, e);
}

#[test]
fn keyed_settings_take_their_keys_values_and_are_kept_in_range() {
    let mut e = Effect::new(1, DROP_SHADOW);
    let lin = Easing::default();
    let k = &mut e.keyframes;
    k.channel_mut("ra", FLOAT).unwrap().set(0, KeyValue::Float(0.0), &lin);
    k.channel_mut("ra", FLOAT).unwrap().set(10, KeyValue::Float(5000.0), &lin);
    k.channel_mut("os.x", FLOAT).unwrap().set(0, KeyValue::Float(-10.0), &lin);
    k.channel_mut("os.x", FLOAT).unwrap().set(4, KeyValue::Float(10.0), &lin);
    let red = KeyValue::Other(json!({"r": 1, "g": 0, "b": 0}));
    let blue = KeyValue::Other(json!({"r": 0, "g": 0, "b": 1}));
    k.channel_mut("co", RGB).unwrap().set(0, red, &lin);
    k.channel_mut("co", RGB).unwrap().set(2, blue, &lin);
    let EffectKind::DropShadow { radius, offset, colour, .. } = e.at(1) else { panic!() };
    assert!((radius - 500.0).abs() < 1e-3);
    assert_eq!(offset, Vec2::new(-5.0, 20.0));
    assert!(colour.r > 0.0 && colour.b > 0.0 && colour.a == 1.0);
    // the radius stops at 1000
    let EffectKind::DropShadow { radius, colour, .. } = e.at(9) else { panic!() };
    assert_eq!((radius, colour.rgb_hex()), (1000.0, 0x0000FF));
    // pixelate's int channel: mixed, then cut toward zero
    let mut p = Effect::new(1, PIXELATE);
    p.keyframes.channel_mut("cs", INT).unwrap().set(0, KeyValue::Int(0), &lin);
    p.keyframes.channel_mut("cs", INT).unwrap().set(4, KeyValue::Int(3), &lin);
    let cells: Vec<i64> = (0..5)
        .map(|f| match p.at(f) {
            EffectKind::Pixelate { cell_size, .. } => cell_size,
            _ => -1,
        })
        .collect();
    assert_eq!(cells, vec![0, 0, 1, 2, 3]);
    // adjustments' saturation keys under "sa", not the file's "s"
    let mut a = Effect::new(1, ADJUSTMENTS);
    a.keyframes.channel_mut("sa", FLOAT).unwrap().set(0, KeyValue::Float(0.5), &lin);
    assert!(matches!(a.at(3), EffectKind::Adjustments { saturation, .. } if saturation == 0.5));
    // hidden effects and identity ones are left out of the drawn list
    let mut hidden = Effect::new(2, GAUSSIAN_BLUR);
    hidden.visible = false;
    let list = [hidden, Effect::new(3, ADJUSTMENTS), Effect::new(4, SPIN), Effect::new(5, STROKE)];
    assert_eq!(drawn_at(&list, 0), vec![EffectKind::new(STROKE)]);
}

/// A picture of `w` × `h` with an opaque `rgb` rectangle at `x`, `y` of `rw` × `rh`.
fn layer_with_rect(w: u32, h: u32, (x, y, rw, rh): (i32, i32, u32, u32), rgb: [u8; 3]) -> Raster {
    let mut r = Raster::new(w, h);
    let px: Vec<u8> = (0..rw * rh).flat_map(|_| [rgb[0], rgb[1], rgb[2], 255]).collect();
    r.paste(x, y, rw, rh, &px);
    r
}

fn alpha(r: &Raster, x: u32, y: u32) -> u8 {
    r.pixel(x, y)[3]
}

#[test]
fn the_blur_spreads_as_a_gaussian_of_sigma_027_radius() {
    // one opaque column in a wide picture: across it the alpha falls as the Gaussian's profile
    let mut img = img_of(81, 3, |x, _| if x == 40 { [1.0; 4] } else { [0.0; 4] });
    gaussian_blur(&mut img, render::SIGMA_PER_RADIUS * 20.0);
    let sigma = 5.4f32;
    let norm = 1.0 / (sigma * (2.0 * std::f32::consts::PI).sqrt());
    for d in [0usize, 3, 5, 8, 12] {
        let want = norm * (-((d * d) as f32) / (2.0 * sigma * sigma)).exp();
        let got = img.px[81 + 40 + d][3];
        assert!((got - want).abs() < 2e-3, "at {d}: {got} vs {want}");
    }
    let total: f32 = (0..81).map(|x| img.px[81 + x][3]).sum();
    assert!((total - 1.0).abs() < 1e-3);
}

#[test]
fn the_effects_blur_runs_the_gaussian_twice_spreading_as_sigma_038_radius() {
    // one opaque column: two passes of σ = 5.4 spread it as one Gaussian of σ = 5.4 √2 = 7.64
    let mut img = img_of(161, 3, |x, _| if x == 80 { [1.0; 4] } else { [0.0; 4] });
    effect_blur(&mut img, 20.0);
    let sigma = render::SIGMA_PER_RADIUS * 20.0 * std::f32::consts::SQRT_2;
    let norm = 1.0 / (sigma * (2.0 * std::f32::consts::PI).sqrt());
    for d in [0usize, 4, 8, 12, 20] {
        let want = norm * (-((d * d) as f32) / (2.0 * sigma * sigma)).exp();
        let got = img.px[161 + 80 + d][3];
        assert!((got - want).abs() < 1e-3, "at {d}: {got} vs {want}");
    }
    let total: f32 = (0..161).map(|x| img.px[161 + x][3]).sum();
    assert!((total - 1.0).abs() < 1e-3);
}

/// Where a falling edge across row `y` of `r` crosses `level` (0..1 of opaque), between pixels.
fn crossing(r: &Raster, y: u32, xs: std::ops::Range<u32>, level: f32) -> f32 {
    let a = |x: u32| f32::from(alpha(r, x, y)) / 255.0;
    xs.clone()
        .find(|&x| (a(x) - level) * (a(x + 1) - level) <= 0.0 && a(x) != a(x + 1))
        .map_or(f32::NAN, |x| x as f32 + (a(x) - level) / (a(x) - a(x + 1)))
}

#[test]
fn a_blurred_edge_is_as_wide_as_the_apps() {
    // a hard edge at x 100 (opaque to its left): the 25–75 % width of the blurred edge is
    // 1.349 σ. The app's Gaussian Blur of 20 px (seen in its own export, scaled to the canvas)
    // spreads it 10.4 px (σ 7.7); a single pass of σ = 0.27 r gave 7.3 px
    let layer = layer_with_rect(240, 60, (0, 0, 100, 60), [255, 255, 255]);
    let out =
        apply(&layer, &[EffectKind::GaussianBlur { radius: 20.0, clip_to_bounds: false }], 2048, [1.0, 0.0, 0.0, 1.0])
            .unwrap();
    let width = crossing(&out, 30, 60..160, 0.25) - crossing(&out, 30, 60..160, 0.75);
    let want = 1.349 * render::SIGMA_PER_RADIUS * 20.0 * std::f32::consts::SQRT_2;
    println!("blurred edge 25–75 %: {width:.2} px (want {want:.2}, one pass {:.2})", want / std::f32::consts::SQRT_2);
    assert!((width - want).abs() < 0.4, "{width} vs {want}");
}

#[test]
fn the_twice_run_blur_stays_quick_enough() {
    // the second pass doubles the blur's work: a 512 × 512 picture at the default 20 px, timed
    let mut img = img_of(512, 512, |x, y| if (x / 32 + y / 32) % 2 == 0 { [1.0; 4] } else { [0.0; 4] });
    let start = std::time::Instant::now();
    effect_blur(&mut img, 20.0);
    let took = start.elapsed().as_secs_f64();
    println!("blur of 512 × 512 at 20 px, two passes: {:.0} ms", took * 1000.0);
    assert!(took < 4.0, "{took} s");
}

#[test]
fn the_blur_grows_past_the_layer_unless_clipped_to_its_bounds() {
    let layer = layer_with_rect(200, 120, (60, 40, 80, 40), [0, 0, 0]);
    let open =
        apply(&layer, &[EffectKind::GaussianBlur { radius: 10.0, clip_to_bounds: false }], 2048, [1.0, 0.0, 0.0, 1.0])
            .unwrap();
    // spreads out past the edge, fading; the middle stays solid
    assert!(alpha(&open, 55, 60) > 0 && alpha(&open, 55, 60) < 128);
    assert!(alpha(&open, 51, 60) < alpha(&open, 55, 60));
    assert_eq!(alpha(&open, 100, 60), 255);
    assert!(alpha(&open, 60, 60) > 100 && alpha(&open, 60, 60) < 160);
    assert_eq!(alpha(&open, 45, 60), 0);
    let clipped =
        apply(&layer, &[EffectKind::GaussianBlur { radius: 10.0, clip_to_bounds: true }], 2048, [1.0, 0.0, 0.0, 1.0])
            .unwrap();
    // nothing outside the layer's rectangle, and its edges stay solid (the edge repeats)
    assert_eq!(alpha(&clipped, 59, 60), 0);
    assert_eq!(alpha(&clipped, 60, 60), 255);
    assert_eq!(alpha(&clipped, 139, 79), 255);
    // nothing painted, or nothing to do: none
    assert!(apply(&Raster::new(10, 10), &[EffectKind::new(GAUSSIAN_BLUR)], 2048, [1.0, 0.0, 0.0, 1.0]).is_none());
    assert!(apply(&layer, &[], 2048, [1.0, 0.0, 0.0, 1.0]).is_none());
}

#[test]
fn a_layer_larger_than_the_quality_allows_is_worked_on_smaller() {
    let layer = layer_with_rect(300, 100, (0, 40, 300, 20), [255, 255, 255]);
    let blur = [EffectKind::GaussianBlur { radius: 8.0, clip_to_bounds: false }];
    let full = apply(&layer, &blur, 2048, [1.0, 0.0, 0.0, 1.0]).unwrap();
    let small = apply(&layer, &blur, 128, [1.0, 0.0, 0.0, 1.0]).unwrap();
    // about the same spread, the scaled radius making up for the smaller picture
    for y in [30u32, 36, 40, 50, 64] {
        let (a, b) = (i32::from(alpha(&full, 150, y)), i32::from(alpha(&small, 150, y)));
        assert!((a - b).abs() < 40, "row {y}: {a} vs {b}");
    }
    assert_eq!(render::cap(0), 512);
    assert_eq!(render::cap(3), 4096);
}

#[test]
fn the_drop_shadow_is_the_tinted_silhouette_blurred_and_moved_under_the_layer() {
    let layer = layer_with_rect(120, 120, (20, 20, 40, 40), [255, 255, 255]);
    let shadow = EffectKind::DropShadow {
        radius: 0.0,
        colour: Rgba::new(1.0, 0.0, 0.0, 1.0),
        opacity: 0.5,
        offset: Vec2::new(20.0, 10.0),
        global: true,
    };
    let out = apply(&layer, std::slice::from_ref(&shadow), 2048, [1.0, 0.0, 0.0, 1.0]).unwrap();
    // the layer itself on top
    assert_eq!(out.pixel(30, 30), [255, 255, 255, 255]);
    // the shadow where it was moved to: red at half strength
    assert_eq!(out.pixel(70, 55), [128, 0, 0, 128]);
    assert_eq!(out.pixel(85, 55), [0, 0, 0, 0]);
    // blurred, it spreads; turned 90° and scaled ×2 in global space, the offset keeps its way
    let blurred = EffectKind::DropShadow {
        radius: 10.0,
        colour: Rgba::new(1.0, 0.0, 0.0, 1.0),
        opacity: 0.5,
        offset: Vec2::new(20.0, 10.0),
        global: true,
    };
    let soft = apply(&layer, std::slice::from_ref(&blurred), 2048, [1.0, 0.0, 0.0, 1.0]).unwrap();
    assert!(soft.pixel(81, 55)[3] > 0);
    let turned = [0.0, 2.0, -2.0, 0.0];
    let local = passes::shadow_reach(10.0, Vec2::new(20.0, 10.0), true, 1.0, turned);
    assert!((local.1.x - 5.0).abs() < 1e-5 && (local.1.y + 10.0).abs() < 1e-5, "{local:?}");
    assert!((local.0 - 5.0).abs() < 1e-4);
    let own = passes::shadow_reach(10.0, Vec2::new(20.0, 10.0), false, 1.0, turned);
    assert_eq!(own, (10.0, Vec2::new(20.0, 10.0)));
}

#[test]
fn pixelate_shows_one_pixel_per_cell_with_the_grid_anchored_by_the_pivot() {
    let src = img_of(10, 1, |x, _| [x as f32 / 10.0, 0.0, 0.0, 1.0]);
    let red = |img: &Img| img.px.iter().map(|p| (p[0] * 10.0).round() as i32).collect::<Vec<_>>();
    // pivot 0: cells start at the left edge, each showing its first pixel
    let mut a = src.clone();
    passes::pixelate(&mut a, 4.0, Vec2::new(0.0, 0.0));
    assert_eq!(red(&a), vec![0, 0, 0, 0, 4, 4, 4, 4, 8, 8]);
    // pivot 1: the grid lines up with the right edge (shift 2); each cell shows the pixel the
    // shift puts at its start, 2 inside it
    let mut b = src.clone();
    passes::pixelate(&mut b, 4.0, Vec2::new(1.0, 0.0));
    assert_eq!(red(&b), vec![0, 0, 4, 4, 4, 4, 8, 8, 8, 8]);
}

#[test]
fn chroma_key_takes_out_the_key_colour_and_fades_at_the_edge_of_the_threshold() {
    let green = [CHROMA_GREEN.r, CHROMA_GREEN.g, CHROMA_GREEN.b];
    let mut img = img_of(3, 1, |x, _| match x {
        0 => [green[0], green[1], green[2], 1.0],
        1 => [1.0, 0.0, 0.0, 1.0],
        _ => [0.0, 0.62, 0.3, 1.0],
    });
    passes::chroma_key(&mut img, green, 0.12, 0.2);
    // the key itself: gone, colour and all
    assert_eq!(img.px[0], [0.0, 0.0, 0.0, 0.0]);
    // far from it: untouched
    assert_eq!(img.px[1], [1.0, 0.0, 0.0, 1.0]);
    // near: kept partly or gone
    assert!(img.px[2][3] < 1.0);
}

#[test]
fn adjustments_turn_the_hue_and_change_saturation_brightness_and_contrast() {
    let (h, s, v) = {
        let [h, s, v] = passes::to_hsb([1.0, 0.5, 0.0]);
        (h, s, v)
    };
    assert!((h - 30.0 / 360.0).abs() < 1e-5 && (s - 1.0).abs() < 1e-5 && v == 1.0);
    let back = passes::from_hsb([h, s, v]);
    assert!(back.iter().zip([1.0, 0.5, 0.0]).all(|(a, b)| (a - b).abs() < 1e-5));
    let mut img = img_of(1, 1, |_, _| [0.5, 0.0, 0.0, 0.5]);
    // a third of a turn: red becomes green; alpha untouched
    passes::adjust(&mut img, 1.0 / 3.0, 0.0, 0.0, 0.0);
    let p = img.px[0];
    assert!(p[0].abs() < 1e-4 && (p[1] - 0.5).abs() < 1e-4 && p[3] == 0.5);
    // no saturation: grey by the luma weights
    let mut grey = img_of(1, 1, |_, _| [1.0, 0.0, 0.0, 1.0]);
    passes::adjust(&mut grey, 0.0, -1.0, 0.0, 0.0);
    assert!((grey.px[0][0] - 0.2125).abs() < 1e-5 && (grey.px[0][1] - 0.2125).abs() < 1e-5);
    // brightness clamps; contrast doesn't
    let mut c = img_of(1, 1, |_, _| [0.9, 0.5, 0.1, 1.0]);
    passes::adjust(&mut c, 0.0, 0.0, 0.2, 1.0);
    assert!((c.px[0][0] - 1.5).abs() < 1e-5 && (c.px[0][1] - 0.9).abs() < 1e-5 && (c.px[0][2] - 0.1).abs() < 1e-5);
}

#[test]
fn sharpness_pushes_each_pixel_from_its_neighbours_alpha_too() {
    let mut img = img_of(3, 3, |x, y| if (x, y) == (1, 1) { [0.6, 0.6, 0.6, 1.0] } else { [0.4, 0.4, 0.4, 1.0] });
    passes::sharpen(&mut img, 0.2);
    // centre 0.6 against 0.4 round it: 0.6 + 1 × 0.2
    assert!((img.px[4][0] - 0.8).abs() < 1e-5);
    let mut edge = img_of(3, 1, |x, _| if x == 1 { [1.0; 4] } else { [0.0; 4] });
    passes::sharpen(&mut edge, 1.0);
    assert_eq!(edge.px[0][3], 0.0);
    assert_eq!(edge.px[1][3], 1.0);
}

#[test]
fn halftone_draws_black_dots_as_large_as_the_colour_is_dark() {
    let mut dark = img_of(20, 20, |_, _| [0.0, 0.0, 0.0, 1.0]);
    passes::halftone(&mut dark, 10.0, 0.0, 0.0);
    // a cell's middle covered, the corner between four cells open (radius 5, no bleed)
    assert_eq!(dark.px[5 * 20 + 5], [0.0, 0.0, 0.0, 1.0]);
    assert!(dark.px[0][3] < 0.1);
    let mut light = img_of(20, 20, |_, _| [1.0, 1.0, 1.0, 1.0]);
    passes::halftone(&mut light, 10.0, 0.0, 0.7);
    assert!(light.px.iter().all(|p| p[3] == 0.0));
    // a full bleed reaches the corners
    let mut bled = img_of(20, 20, |_, _| [0.0, 0.0, 0.0, 1.0]);
    passes::halftone(&mut bled, 10.0, 0.0, 1.0);
    assert!(bled.px[0][3] > 0.5);
}

/// A Turbulent Displace takes each pixel from a little way off: an opaque bar wobbles, no pixel
/// further from it than the intensity's reach, the same for the same seed and another for
/// another; without anti-aliasing each pixel is one of the picture's own.
#[test]
fn a_turbulent_displace_wobbles_the_picture_within_its_reach() {
    use super::turbulence::Turbulence;
    let layer = layer_with_rect(400, 200, (100, 95, 200, 10), [0, 0, 0]);
    let t = Turbulence { intensity: 0.3, size: 40.0, complexity: 2.0, ..Turbulence::default() };
    let run = |t: &Turbulence| {
        apply(&layer, &[EffectKind::TurbulentDisplace(t.at_frame(0))], 2048, [1.0, 0.0, 0.0, 1.0]).unwrap()
    };
    let out = run(&t);
    // nothing further than 30 px (the reach) above or below the bar; some of it moved off its rows
    let row_ink = |r: &Raster, y: u32| (0..400).map(|x| u32::from(alpha(r, x, y))).sum::<u32>();
    for y in (0..64).chain(136..200) {
        assert_eq!(row_ink(&out, y), 0, "row {y}");
    }
    let moved: u32 = (64..95).chain(105..136).map(|y| row_ink(&out, y)).sum();
    assert!(moved > 255 * 200, "{moved}");
    // nor past its ends by more than the reach
    for x in (0..69).chain(331..400) {
        assert!((0..200).all(|y| alpha(&out, x, y) == 0), "column {x}");
    }
    // the same seed the same, another seed another
    assert_eq!(out, run(&t));
    assert_ne!(out, run(&Turbulence { seed: 2, ..t.clone() }));
    // a step of evolution another field
    assert_ne!(out, run(&Turbulence { evolution: 1.0, ..t.clone() }));
    // nearest pixels: none mixed
    let hard = run(&Turbulence { anti_alias: false, ..t.clone() });
    assert!((0..200).all(|y| (0..400).all(|x| matches!(alpha(&hard, x, y), 0 | 255))));
    // no intensity: nothing to do
    assert!(EffectKind::TurbulentDisplace(Turbulence { intensity: 0.0, ..t }).is_identity());
}

#[test]
fn strokes_run_outside_inside_or_across_the_edge() {
    let layer = layer_with_rect(80, 80, (30, 30, 20, 20), [255, 255, 255]);
    let red = Rgba::new(1.0, 0.0, 0.0, 1.0);
    let run = |align, aa| {
        apply(
            &layer,
            &[EffectKind::Stroke { width: 4.0, align, colour: red, anti_alias: aa }],
            2048,
            [1.0, 0.0, 0.0, 1.0],
        )
        .unwrap()
    };
    let outside = run(StrokeAlign::Outside, true);
    assert_eq!(outside.pixel(40, 40), [255, 255, 255, 255]);
    assert_eq!(outside.pixel(27, 40), [255, 0, 0, 255]);
    assert_eq!(outside.pixel(24, 40)[3], 0);
    let inside = run(StrokeAlign::Inside, true);
    assert_eq!(inside.pixel(31, 40), [255, 0, 0, 255]);
    assert_eq!(inside.pixel(40, 40), [255, 255, 255, 255]);
    assert_eq!(inside.pixel(29, 40)[3], 0);
    let center = run(StrokeAlign::Center, true);
    assert_eq!(center.pixel(29, 40), [255, 0, 0, 255]);
    assert_eq!(center.pixel(31, 40), [255, 0, 0, 255]);
    assert_eq!(center.pixel(40, 40), [255, 255, 255, 255]);
    // without anti-aliasing, hard to the width along the sides (the window stops there)
    let hard = run(StrokeAlign::Outside, false);
    assert_eq!(hard.pixel(26, 40), [255, 0, 0, 255]);
    assert_eq!(hard.pixel(25, 40)[3], 0);
    // a wide stroke takes the exact distances
    let wide = apply(
        &layer,
        &[EffectKind::Stroke { width: 50.0, align: StrokeAlign::Outside, colour: red, anti_alias: true }],
        2048,
        [1.0, 0.0, 0.0, 1.0],
    )
    .unwrap();
    assert_eq!(wide.pixel(1, 40), [255, 0, 0, 255]);
}

/// A `w` × `h` layer of a shape in `rgb` with a smooth edge: each pixel's alpha the part of it the
/// shape covers (16 × 16 samples, to the byte), the shape given by its signed distance at a point
/// of the layer (below nought inside).
fn shape_layer(w: u32, h: u32, sd: &dyn Fn(f32, f32) -> f32, rgb: [u8; 3]) -> Raster {
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let inside = (0..256)
                .filter(|k| {
                    sd(x as f32 + ((k % 16) as f32 + 0.5) / 16.0, y as f32 + ((k / 16) as f32 + 0.5) / 16.0) <= 0.0
                })
                .count();
            let a = (inside as f32 / 256.0 * 255.0).round();
            px.extend(rgb.map(|c| (f32::from(c) * a / 255.0).round() as u8));
            px.push(a as u8);
        }
    }
    let mut r = Raster::new(w, h);
    r.paste(0, 0, w, h, &px);
    r
}

/// A disc's signed distance (centre, radius).
fn disc_at(cx: f32, cy: f32, r: f32) -> impl Fn(f32, f32) -> f32 {
    move |x, y| (x - cx).hypot(y - cy) - r
}

/// A line's signed distance: round-ended, from `a` to `b`, `r` either side of its middle.
fn line_at(a: (f32, f32), b: (f32, f32), r: f32) -> impl Fn(f32, f32) -> f32 {
    move |x, y| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        (x - a.0 - t * dx).hypot(y - a.1 - t * dy) - r
    }
}

/// What a black anti-aliased stroke `width` wide should make of a white pixel of alpha `a` whose
/// middle lies `sd` from the shape's true edge (below nought inside): the stroke measured from that
/// edge, full to its width (half of it either side, centred) and fading out over 0.9 of a pixel
/// past it, then laid with the layer as each alignment lays it.
fn ideal_stroke(a: f32, sd: f32, width: f32, align: StrokeAlign) -> [f32; 4] {
    let rim = |d: f32, half: f32| {
        let t = ((d - half) / 0.9).clamp(0.0, 1.0);
        1.0 - t * t * (3.0 - 2.0 * t)
    };
    match align {
        StrokeAlign::Outside => {
            let c = rim(sd.max(0.0), width);
            [a, a, a, a + c * (1.0 - a)]
        }
        StrokeAlign::Center => {
            let c = rim(sd.abs(), width / 2.0) * (1.0 - (2.0 - width).max(0.0) * 0.6 * (a - 0.5).abs());
            let v = a * (1.0 - c);
            [v, v, v, c + v]
        }
        StrokeAlign::Inside => {
            let v = (1.0 - rim((-sd).max(0.0), width)) * a;
            [v, v, v, a]
        }
    }
}

/// A shape to stroke: its name, its layer's size and its signed distance.
type Shape = (&'static str, (u32, u32), Box<dyn Fn(f32, f32) -> f32>);

/// The shapes the stroke's rim is checked round: a circle, a diagonal line and a shallow line,
/// with the layer's size.
fn rim_shapes() -> [Shape; 3] {
    [
        ("a circle", (80, 80), Box::new(disc_at(40.37, 39.81, 20.3))),
        ("a diagonal line", (80, 80), Box::new(line_at((14.2, 66.7), (65.6, 13.3), 3.1))),
        ("a shallow line", (124, 52), Box::new(line_at((10.2, 18.7), (112.6, 32.3), 3.1))),
    ]
}

#[test]
fn anti_aliased_strokes_follow_a_smooth_edge_smoothly() {
    // the reported case: a stroke 2.8 wide round smooth line art, its rim stepping a pixel at a
    // time with the pixels' middles rather than following the edge
    let width = 2.8;
    let (mut worst, mut bad) = (0.0f32, Vec::new());
    for (name, (w, h), sd) in rim_shapes() {
        let layer = shape_layer(w, h, &*sd, [255, 255, 255]);
        for align in [StrokeAlign::Outside, StrokeAlign::Center, StrokeAlign::Inside] {
            let kind = EffectKind::Stroke { width, align, colour: Rgba::BLACK, anti_alias: true };
            let out = apply(&layer, &[kind], 2048, [1.0, 0.0, 0.0, 1.0]).unwrap();
            let (mut max, mut off, mut rim) = (0.0f32, 0, 0);
            // across each column: how far the outline's extent (the alpha added up) is from the ideal's
            let mut extent = 0.0f32;
            for x in 0..w {
                let (mut got_sum, mut want_sum) = (0.0f32, 0.0f32);
                for y in 0..h {
                    let a = f32::from(layer.pixel(x, y)[3]) / 255.0;
                    let want = ideal_stroke(a, sd(x as f32 + 0.5, y as f32 + 0.5), width, align);
                    let got = out.pixel(x, y).map(|v| f32::from(v) / 255.0);
                    let e = got.iter().zip(want).map(|(g, w)| (g - w).abs()).fold(0.0, f32::max);
                    max = max.max(e);
                    off += usize::from(e > 0.25);
                    rim += usize::from(want != [a; 4]);
                    (got_sum, want_sum) = (got_sum + got[3], want_sum + want[3]);
                }
                if (20..w - 20).contains(&x) {
                    extent = extent.max((got_sum - want_sum).abs());
                }
            }
            println!(
                "{name}, {align:?}, 2.8 wide: the most a pixel is off {max:.3} (bound 0.1), {off} of the {rim} pixels \
                 it touches off by over a quarter (bound 0), the outline's extent across a column off by up to \
                 {extent:.3} px (bound 0.15 along the shallow line)"
            );
            worst = worst.max(max);
            if max > 0.1 || off > 0 {
                bad.push(format!("{name}, {align:?}: {max} at worst, {off} pixels off by over a quarter"));
            }
            if align == StrokeAlign::Outside && name == "a shallow line" && extent > 0.15 {
                bad.push(format!("{name}: the outline's extent off by {extent} px"));
            }
        }
    }
    println!("at worst {worst:.3} off");
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn strokes_without_anti_aliasing_stay_hard() {
    for (name, (w, h), sd) in rim_shapes() {
        let layer = shape_layer(w, h, &*sd, [255, 255, 255]);
        for align in [StrokeAlign::Outside, StrokeAlign::Center, StrokeAlign::Inside] {
            let kind = EffectKind::Stroke { width: 2.8, align, colour: Rgba::BLACK, anti_alias: false };
            let out = apply(&layer, &[kind], 2048, [1.0, 0.0, 0.0, 1.0]).unwrap();
            let (mut soft, mut drawn) = (0, 0);
            for y in 0..h {
                for x in 0..w {
                    let (was, now) = (layer.pixel(x, y), out.pixel(x, y));
                    // outside the layer: the stroke there wholly or not at all; within its opaque
                    // part (inside): black or the layer's white
                    let hard = match align {
                        StrokeAlign::Inside => was[3] < 255 || now == [0, 0, 0, 255] || now == was,
                        _ => was[3] > 0 || now[3] == 0 || now == [0, 0, 0, 255],
                    };
                    soft += usize::from(!hard);
                    drawn += usize::from(now != was);
                }
            }
            println!("{name}, {align:?}, not anti-aliased: {drawn} pixels stroked, {soft} of them soft (bound 0)");
            assert!(drawn > 0 && soft == 0, "{name}, {align:?}: {soft} soft pixels");
        }
    }
}

/// Line art (a ring, a diagonal and a shallow line, grey) with a black stroke 2.8 wide outside,
/// over white and blown up eight times, as a PNG in the folder `FX_PICTURES_TO` names.
#[test]
#[ignore = "pictures to look at, drawn by hand: FX_PICTURES_TO=<folder>"]
fn a_strokes_rim_drawn_to_a_picture() {
    let Ok(dir) = std::env::var("FX_PICTURES_TO") else { return };
    let (w, h) = (150u32, 90u32);
    let ring = disc_at(42.3, 44.6, 27.2);
    let diagonal = line_at((84.2, 78.1), (138.6, 12.3), 2.6);
    let shallow = line_at((70.5, 24.2), (118.4, 33.9), 1.9);
    let art = move |x: f32, y: f32| (ring(x, y).abs() - 2.4).min(diagonal(x, y)).min(shallow(x, y));
    let layer = shape_layer(w, h, &art, [90, 90, 90]);
    let kind = EffectKind::Stroke { width: 2.8, align: StrokeAlign::Outside, colour: Rgba::BLACK, anti_alias: true };
    let out = apply(&layer, &[kind], 2048, [1.0, 0.0, 0.0, 1.0]).unwrap();
    let k = 8u32;
    let mut rgb = Vec::with_capacity((w * h * k * k * 3) as usize);
    for y in 0..h * k {
        for x in 0..w * k {
            let p = out.pixel(x / k, y / k);
            rgb.extend((0..3).map(|c| p[c].saturating_add(255 - p[3])));
        }
    }
    let png = crate::export::image::png(w * k, h * k, &rgb, 3);
    std::fs::write(std::path::Path::new(&dir).join("stroke-2.8-outside.png"), png).unwrap();
}

#[test]
fn effects_run_in_order_each_on_what_the_last_made() {
    let layer = layer_with_rect(100, 100, (40, 40, 20, 20), [0, 0, 0]);
    let blur = EffectKind::GaussianBlur { radius: 6.0, clip_to_bounds: false };
    let stroke = EffectKind::Stroke { width: 3.0, align: StrokeAlign::Outside, colour: Rgba::WHITE, anti_alias: true };
    let blur_then_stroke = apply(&layer, &[blur.clone(), stroke.clone()], 2048, [1.0, 0.0, 0.0, 1.0]).unwrap();
    let stroke_then_blur = apply(&layer, &[stroke, blur], 2048, [1.0, 0.0, 0.0, 1.0]).unwrap();
    // stroked after the blur, the whole faint halo counts as covered: the stroke sits beyond it
    assert_eq!(blur_then_stroke.pixel(32, 50)[3], 255);
    assert_ne!(blur_then_stroke, stroke_then_blur);
}

#[test]
fn a_warp_record_reads_and_writes_as_the_app_keeps_it() {
    use crate::projfile::json::num;
    // one point (1 across, 2 down: number 9) pulled, raised to the front by a drag
    let mut o = vec![json!([0, 0]); 16];
    o[9] = json!([0.05, 0.0]);
    let mut z = vec![json!(0); 16];
    z[9] = json!(-0.2);
    let v = json!({"o": o, "z": z, "cZ": vec![false; 16]});
    let EffectKind::Warp(w) = EffectKind::read(WARP, &v) else { panic!("not a warp") };
    assert_eq!(w.offsets[9], Vec2::new(0.05, 0.0));
    assert_eq!(w.depths[9], -0.2);
    assert!(w.custom.iter().all(|c| !c));
    let keys = EffectKind::Warp(w).keys();
    let get = |k: &str| keys.iter().find(|(key, _)| *key == k).and_then(|(_, v)| v.clone());
    let mut want_o = vec![json!([0, 0]); 16];
    want_o[9] = json!([num(0.05), 0]);
    assert_eq!(get("o"), Some(json!(want_o)));
    assert_eq!(get("z").unwrap()[9], num(-0.2));
    assert_eq!(get("cZ"), Some(json!(vec![false; 16])));
    // a new warp writes none of them; depths all nought: neither depths nor their flags
    assert!(EffectKind::new(WARP).keys().iter().all(|(_, v)| v.is_none()));
    let flat_depths = crate::distort::Warp { offsets: w.offsets, ..Default::default() };
    let keys = EffectKind::Warp(flat_depths).keys();
    assert!(keys.iter().any(|(k, v)| *k == "o" && v.is_some()));
    assert!(keys.iter().all(|(k, v)| *k == "o" || v.is_none()));
    // lists of the wrong length read as nought; the grid is 4 × 4 whatever `w` and `h` say
    let EffectKind::Warp(short) = EffectKind::read(WARP, &json!({"w": 5, "h": 2, "o": [[1, 1]], "z": [1]})) else {
        panic!()
    };
    assert_eq!(short, crate::distort::Warp::default());
}

#[test]
fn a_warps_keys_replace_its_points_offsets() {
    let mut e = Effect::new(1, WARP);
    let EffectKind::Warp(w) = &mut e.kind else { panic!() };
    w.offsets[9] = Vec2::new(0.05, 0.0);
    let ch = e.keyframes.channel_mut(&warp::channel(false, 1, 2), crate::keyframes::FLOAT).unwrap();
    ch.set(0, KeyValue::Float(0.0), &Easing::default());
    ch.set(24, KeyValue::Float(0.08), &Easing::default());
    assert_eq!(warp::channel(true, 3, 0), "cx,3,0");
    let EffectKind::Warp(at) = e.at(12) else { panic!() };
    // y halfway between its keys, x its plain offset
    assert!((at.offsets[9].y - 0.04).abs() < 1e-6 && at.offsets[9].x == 0.05);
    assert_eq!(at.offsets[0], Vec2::ZERO);
}

/// A 90 × 90 red picture with a 3 × 3 blue dot whose middle is at (30.5, 30.5): a third of the way
/// across and down.
fn dotted() -> Raster {
    let mut r = layer_with_rect(90, 90, (0, 0, 90, 90), [255, 0, 0]);
    let blue: Vec<u8> = (0..9).flat_map(|_| [0, 0, 255, 255]).collect();
    r.paste(29, 29, 3, 3, &blue);
    r
}

#[test]
fn a_warp_moves_pixels_where_its_patch_takes_them() {
    let src = dotted();
    // every point a quarter of the box right: the whole picture 22.5 pixels right
    let w = crate::distort::Warp { offsets: [Vec2::new(0.25, 0.0); 16], ..Default::default() };
    let wide = Raster::new(128, 90);
    let mut src_wide = wide.clone();
    src_wide.paste(0, 0, 90, 90, &src.read_rect(crate::geom::IRect::new(0, 0, 90, 90)));
    let out = apply(&src_wide, &[EffectKind::Warp(w)], 2048, [1.0, 0.0, 0.0, 1.0]).unwrap();
    assert!(out.pixel(30 + 22, 30)[2] > 200, "the dot moved with it: {:?}", out.pixel(52, 30));
    assert!(out.pixel(30, 30)[2] < 64);
    assert_eq!(alpha(&out, 10, 45), 0, "the left quarter left clear");
    assert_eq!(alpha(&out, 100, 45), 255);
    // the point a third across and down pulled 0.3 of the box down: the surface there moves by
    // its Bernstein weight squared, (3 · ⅓ · (⅔)²)² · 0.3 · 90 = 5.33 pixels
    let mut w = crate::distort::Warp::default();
    w.offsets[5] = Vec2::new(0.0, 0.3);
    let at = w.at(Vec2::new(30.5 / 90.0, 30.5 / 90.0));
    let moved = (at.y * 90.0 - 30.5, at.x * 90.0 - 30.5);
    assert!((moved.0 - 5.33).abs() < 0.02 && moved.1.abs() < 1e-4, "{moved:?}");
    let out = apply(&src, &[EffectKind::Warp(w)], 2048, [1.0, 0.0, 0.0, 1.0]).unwrap();
    assert!(out.pixel(30, 35)[2] > 200, "the dot's middle now 5.3 lower: {:?}", out.pixel(30, 35));
    assert!(out.pixel(30, 29)[2] < 64, "{:?}", out.pixel(30, 29));
    // the corners stay put, the picture's edge where it was
    assert_eq!(alpha(&out, 0, 0), 255);
    assert_eq!(alpha(&out, 89, 89), 255);
}

#[test]
fn a_warp_pulled_past_its_box_grows_the_picture_and_cuts_what_lies_outside_its_patch() {
    // the box (20 to 70 across) with its top left point pulled half a box left
    let src = layer_with_rect(128, 64, (20, 0, 50, 50), [255, 255, 255]);
    let mut w = crate::distort::Warp::default();
    w.offsets[0] = Vec2::new(-0.5, 0.0);
    let out = apply(&src, &[EffectKind::Warp(w)], 2048, [1.0, 0.0, 0.0, 1.0]).unwrap();
    // the top left corner now at x -5 of the box's 20: the top row reaches left past 20
    assert!(alpha(&out, 4, 0) > 0, "{}", alpha(&out, 4, 0));
    // the bottom left corner where it was, nothing below the box
    assert_eq!(alpha(&out, 20, 49), 255);
    assert_eq!(alpha(&out, 10, 49), 0);
    assert_eq!(alpha(&out, 40, 55), 0);
}

/// A 100 × 100 picture whose red rises 2 a pixel across and green 2 a pixel down.
fn ramp() -> Raster {
    let mut r = Raster::new(100, 100);
    let px: Vec<u8> = (0..100u32 * 100).flat_map(|k| [(k % 100) as u8 * 2, (k / 100) as u8 * 2, 0, 255]).collect();
    r.paste(0, 0, 100, 100, &px);
    r
}

/// A mesh over the ramp: its corners and middle, the middle shown at `middle`.
fn ramp_mesh(middle: Vec2) -> mesh::Mesh {
    let mut m = mesh::Mesh {
        points: vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(100.0, 0.0),
            Vec2::new(100.0, 100.0),
            Vec2::new(0.0, 100.0),
            Vec2::new(50.0, 50.0),
        ],
        ..mesh::Mesh::default()
    };
    m.triangulate();
    m.shown = m.points.clone();
    m.shown[4] = middle;
    m
}

#[test]
fn a_mesh_carries_each_triangles_pixels_to_where_its_points_show() {
    let src = ramp();
    let m = ramp_mesh(Vec2::new(70.0, 60.0));
    assert_eq!(m.triangles().count(), 4);
    let out = apply(&src, &[EffectKind::Mesh(m)], 2048, [1.0, 0.0, 0.0, 1.0]).unwrap();
    // pixel (60, 30)'s middle lies in the top triangle, now (0, 0), (100, 0), (70, 60): about a
    // quarter, a quarter and half of its corners; taken from the resting triangle's same mix,
    // (50.33, 25.42): red 2 · 49.83, green 2 · 24.92
    let p = out.pixel(60, 30);
    assert!((i32::from(p[0]) - 100).abs() <= 1 && (i32::from(p[1]) - 50).abs() <= 1, "{p:?}");
    // a point the middle doesn't reach (by the square's right edge, in a triangle that kept two
    // of its corners) moves less
    let edge = out.pixel(99, 10);
    assert!((i32::from(edge[0]) - 198).abs() <= 2 && (i32::from(edge[1]) - 20).abs() <= 4, "{edge:?}");
    // resting where it rests: the picture as it was inside the square
    let flat = apply(&src, &[EffectKind::Mesh(ramp_mesh(Vec2::new(50.0, 50.0)))], 2048, [1.0, 0.0, 0.0, 1.0]).unwrap();
    for (x, y) in [(5, 5), (50, 50), (73, 21), (94, 88)] {
        assert_eq!(flat.pixel(x, y), src.pixel(x, y), "{x}, {y}");
    }
}

#[test]
fn only_a_meshs_triangles_are_drawn() {
    let src = ramp();
    let mut m = ramp_mesh(Vec2::new(50.0, 50.0));
    // the bottom triangle (2, 3, 4) cut away: clear there
    m.deleted.push([2, 3, 4]);
    m.triangulate();
    m.shown = m.points.clone();
    let out = apply(&src, &[EffectKind::Mesh(m.clone())], 2048, [1.0, 0.0, 0.0, 1.0]).unwrap();
    assert_eq!(alpha(&out, 50, 90), 0);
    assert_eq!(alpha(&out, 50, 10), 255);
    // under three points (or no triangle) the picture passes as it is
    let few = mesh::Mesh { points: m.points[..2].to_vec(), ..mesh::Mesh::default() };
    assert!(EffectKind::Mesh(few).is_identity());
}

#[test]
fn a_mesh_carried_far_from_its_picture_draws_it_as_sharp_as_it_was() {
    use crate::geom::IRect;
    // a block 40 a side checked black and white pixel by pixel (any mixing of neighbours greys
    // it), every point of its mesh shown 150 further right; the working size 64: the block fits
    // it, the box round the block and where it shows together (190 long) does not, and only where
    // it shows is drawn
    let mut src = Raster::new(256, 64);
    let px: Vec<u8> = (0..40u32 * 40)
        .flat_map(|k| if (k % 40 + k / 40) % 2 == 0 { [255, 255, 255, 255] } else { [0, 0, 0, 255] })
        .collect();
    src.paste(10, 10, 40, 40, &px);
    let mut m = mesh::Mesh {
        points: vec![Vec2::new(10.0, 10.0), Vec2::new(50.0, 10.0), Vec2::new(50.0, 50.0), Vec2::new(10.0, 50.0)],
        ..mesh::Mesh::default()
    };
    m.triangulate();
    m.shown = m.points.iter().map(|p| *p + Vec2::new(150.0, 0.0)).collect();
    let out = apply(&src, &[EffectKind::Mesh(m)], 64, [1.0, 0.0, 0.0, 1.0]).unwrap();
    // the block as it was, 150 further right: every pixel the same, none greyed, nothing round it
    assert_eq!(out.content_bounds(), IRect::new(160, 10, 200, 50));
    let greyed = (10..50u32)
        .flat_map(|y| (10..50u32).map(move |x| (x, y)))
        .filter(|&(x, y)| out.pixel(x + 150, y) != src.pixel(x, y))
        .count();
    assert_eq!(greyed, 0, "of 1600 pixels");
}

/// A keystone: the right side squeezed to its middle half (top right a quarter down, bottom right
/// a quarter up).
fn keystone() -> crate::distort::Perspective {
    let mut p = crate::distort::Perspective::default();
    p.offsets[1] = Vec2::new(0.0, 0.25);
    p.offsets[3] = Vec2::new(0.0, -0.25);
    p
}

#[test]
fn a_perspective_maps_its_corners_and_keeps_lines_straight() {
    let p = keystone();
    // the corners where they were moved to, the middle where the diagonals cross: (2/3, 1/2)
    for (k, q) in [(0.0, 0.0), (1.0, 0.25), (0.0, 1.0), (1.0, 0.75)].into_iter().enumerate() {
        let c = crate::distort::CORNERS[k];
        assert!(p.at(c).distance(Vec2::new(q.0, q.1)) < 1e-5, "corner {k}: {:?}", p.at(c));
    }
    let mid = p.at(Vec2::new(0.5, 0.5));
    assert!((mid.x - 2.0 / 3.0).abs() < 1e-5 && (mid.y - 0.5).abs() < 1e-5, "{mid:?}");
    assert!(p.back(mid).unwrap().distance(Vec2::new(0.5, 0.5)) < 1e-5);
    // a quarter of the way along the top: on the top edge, 0.4 across (the squeezed side is the far
    // one: its half crowds toward it, weights 1 and 2: 0.25 · 2 / (0.75 + 0.5))
    let q = p.at(Vec2::new(0.25, 0.0));
    assert!((q.y - q.x * 0.25).abs() < 1e-5 && (q.x - 0.4).abs() < 1e-5, "{q:?}");
    assert!(p.is_valid());
    // the top right corner pulled past the top left: folded, not taken (nothing drawn)
    let mut folded = crate::distort::Perspective::default();
    folded.offsets[1] = Vec2::new(-1.5, 0.0);
    assert!(!folded.is_valid());
    assert!(EffectKind::Perspective(folded).is_identity());
    // a turn of a hundredth isn't enough
    let mut thin = crate::distort::Perspective::default();
    thin.offsets[3] = Vec2::new(-0.995, 0.0);
    assert!(!thin.is_valid());
}

#[test]
fn a_perspective_carries_the_picture_into_its_quad() {
    let src = ramp();
    let out = apply(&src, &[EffectKind::Perspective(keystone())], 2048, [1.0, 0.0, 0.0, 1.0]).unwrap();
    // the middle of the picture (red 100, green 100) now two thirds across
    let [r, g, _, a] = out.pixel(66, 49);
    assert_eq!(a, 255);
    assert!((i32::from(r) - 99).abs() <= 3 && (i32::from(g) - 99).abs() <= 3, "{r} {g}");
    // the middle line stays level: green 100 all along it
    assert!((i32::from(out.pixel(95, 49)[1]) - 99).abs() <= 3, "{:?}", out.pixel(95, 49));
    // past the squeezed side's top and bottom: clear; the left side as it was
    assert_eq!(alpha(&out, 95, 5), 0);
    assert_eq!(alpha(&out, 95, 95), 0);
    assert_eq!(out.pixel(0, 0), src.pixel(0, 0));
    assert_eq!(alpha(&out, 1, 98), 255);
    // keyed corners: the record's offsets replaced at the frame
    let mut e = Effect::new(1, PERSPECTIVE);
    let ch = e.keyframes.channel_mut(&perspective::channel(true, 3), crate::keyframes::FLOAT).unwrap();
    ch.set(0, KeyValue::Float(0.0), &Easing::default());
    ch.set(10, KeyValue::Float(-0.5), &Easing::default());
    let EffectKind::Perspective(p) = e.at(5) else { panic!("not a perspective") };
    assert_eq!(p.offsets[3], Vec2::new(-0.25, 0.0));
    assert_eq!(drawn_at(&[e.clone()], 0), Vec::<EffectKind>::new(), "flat at the first key: passed by");
    assert_eq!(drawn_at(&[e], 5).len(), 1);
}

#[test]
fn shapes_under_a_mesh_are_worked_on_at_the_quality_s_full_size() {
    use crate::geom::IRect;
    use crate::vector::{Paint, VectorArt, VectorShape, path::Subpath};
    // the scale: the shapes' box (102 × 52) fitted into the quality's square, its longer side 2048
    assert_eq!(render::full_size_scale(IRect::new(9, 9, 111, 61), 2048), Some(2048.0 / 102.0));
    assert_eq!(render::full_size_scale(IRect::EMPTY, 2048), None);
    let blur = EffectKind::new(GAUSSIAN_BLUR);
    for k in [PIXELATE, HALFTONE, PERSPECTIVE, MESH, WARP] {
        assert!(render::needs_full_size(&[blur.clone(), EffectKind::new(k)]), "{k}");
    }
    assert!(!render::needs_full_size(&[blur, EffectKind::new(STROKE), EffectKind::new(ADJUSTMENTS)]));
    // a 4 × 4 square at (10, 10) blown up five times by a mesh: drawn at full size its two edges
    // across row 30 stay two pixels wide each; drawn from its pixels they smear over five each
    let square = VectorShape {
        subpaths: vec![Subpath::polygon(&[
            Vec2::new(10.0, 10.0),
            Vec2::new(14.0, 10.0),
            Vec2::new(14.0, 14.0),
            Vec2::new(10.0, 14.0),
        ])],
        fill: Paint::Colour(crate::colour::Rgba::new(1.0, 1.0, 1.0, 1.0)),
        ..VectorShape::default()
    };
    let art = VectorArt { shapes: vec![square].into() };
    let mut m = mesh::Mesh {
        points: vec![Vec2::new(8.0, 8.0), Vec2::new(16.0, 8.0), Vec2::new(16.0, 16.0), Vec2::new(8.0, 16.0)],
        ..mesh::Mesh::default()
    };
    m.triangulate();
    m.shown = vec![Vec2::new(8.0, 8.0), Vec2::new(48.0, 8.0), Vec2::new(48.0, 48.0), Vec2::new(8.0, 48.0)];
    let fx = [EffectKind::Mesh(m)];
    let id = [1.0, 0.0, 0.0, 1.0];
    let full = render::apply_art(&art, (64, 64), &fx, 256, id).unwrap();
    let plain = apply(&art.render(64, 64), &fx, 256, id).unwrap();
    let soft = |r: &Raster| (0..64).filter(|&x| (11..=244).contains(&alpha(r, x, 30))).count();
    let (sharp, smeared) = (soft(&full), soft(&plain));
    assert!(sharp <= 4 && smeared >= 8, "soft pixels: full size {sharp}, from its pixels {smeared}");
    // both cover the same place: the square now 18 to 38
    for r in [&full, &plain] {
        assert_eq!(alpha(r, 28, 30), 255);
        assert_eq!(alpha(r, 5, 30), 0);
        assert_eq!(alpha(r, 45, 30), 0);
    }
}

/// A mesh bending a layer's picture past its own canvas-sized area keeps what lands there, as far
/// as a picture reaches: the layer moved shows it (a layer moved 280 px down with its forearm
/// turned up was cut flat 280 px down the canvas, along its own top edge).
#[test]
fn a_mesh_bending_a_picture_past_its_edges_keeps_what_lands_there() {
    let mut layer = Raster::new(64, 64);
    layer.paste(10, 10, 10, 10, &[255u8; 10 * 10 * 4]);
    let rest = [Vec2::new(8.0, 8.0), Vec2::new(22.0, 8.0), Vec2::new(22.0, 22.0), Vec2::new(8.0, 22.0)];
    let mut m = mesh::Mesh { points: rest.to_vec(), ..mesh::Mesh::default() };
    m.triangulate();
    let id = [1.0, 0.0, 0.0, 1.0];
    // carried 30 px up and 50 px right: the square lands at (60, -20)-(70, -10), past the top and
    // the right; and 30 px up alone, in part on the page
    for (shift, inside) in [(Vec2::new(50.0, -30.0), false), (Vec2::new(0.0, -15.0), true)] {
        let mut m = m.clone();
        m.shown = rest.iter().map(|p| *p + shift).collect();
        let out = apply(&layer, &[EffectKind::Mesh(m)], 256, id).unwrap();
        let (x0, y0) = (10 + shift.x as i32, 10 + shift.y as i32);
        let square = out.read_rect_any(crate::geom::IRect::new(x0 + 2, y0 + 2, x0 + 8, y0 + 8));
        let solid = square.chunks(4).filter(|p| p[3] >= 250).count();
        println!(
            "carried by {shift:?}: {solid} of 36 pixels (nearly) solid in the square's middle, past the canvas {}",
            out.has_beyond()
        );
        assert_eq!(solid, 36, "carried by {shift:?}: the square's middle");
        assert!(out.has_beyond(), "carried by {shift:?}");
        if inside {
            // its part on the page as before
            assert_eq!((alpha(&out, 14, 2), alpha(&out, 14, 10)), (255, 0));
        }
    }
    // a mesh keeping to the page holds nothing past it
    let mut inner = m.clone();
    inner.shown = rest.iter().map(|p| *p + Vec2::new(20.0, 20.0)).collect();
    let out = apply(&layer, &[EffectKind::Mesh(inner)], 256, id).unwrap();
    assert!(!out.has_beyond());
    assert_eq!(alpha(&out, 35, 35), 255);
}

/// A ball drawn partly past the page's top (its pixels kept there) casts its whole drop shadow:
/// the band under the edge matches the same ball on a taller page, where an effect seeing only
/// the page's part left a white gap there.
#[test]
fn the_drop_shadow_of_pixels_past_the_page_falls_on_it_with_no_gap() {
    use crate::geom::IRect;
    // a ball 80 across, its middle 10 below the page's top: 30 of it past the page
    let ball: Vec<u8> = (0..90 * 90)
        .flat_map(|i| {
            let (x, y) = ((i % 90) as f32 - 44.5, (i / 90) as f32 - 44.5);
            if x * x + y * y <= 40.0 * 40.0 { [40, 40, 200, 255] } else { [0; 4] }
        })
        .collect();
    let shadow = EffectKind::DropShadow {
        radius: 6.0,
        colour: Rgba::new(0.0, 0.0, 0.0, 1.0),
        opacity: 1.0,
        offset: Vec2::new(20.0, 30.0),
        global: true,
    };
    let run = |layer: &Raster| apply(layer, std::slice::from_ref(&shadow), 4096, [1.0, 0.0, 0.0, 1.0]).unwrap();
    let mut kept = Raster::new(200, 200);
    kept.paste_any(55, -35, 90, 90, &ball);
    let mut cut = Raster::new(200, 200);
    cut.paste(55, -35, 90, 90, &ball);
    let mut taller = Raster::new(200, 260);
    taller.paste(55, 25, 90, 90, &ball);
    let (kept, cut, taller) = (run(&kept), run(&cut), run(&taller));
    // the band under the top edge: rows 0 to 30, every column
    let (mut worst_kept, mut worst_cut) = (0u8, 0u8);
    for y in 0..30 {
        for x in 0..200 {
            let want = taller.pixel(x, y + 60)[3];
            worst_kept = worst_kept.max(kept.pixel(x, y)[3].abs_diff(want));
            worst_cut = worst_cut.max(cut.pixel(x, y)[3].abs_diff(want));
        }
    }
    println!("the shadow's band under the edge: kept within {worst_kept} of the taller page, cut {worst_cut} off");
    assert!(worst_kept <= 2, "{worst_kept}");
    assert!(worst_cut >= 100, "the cut ball's shadow left a gap: {worst_cut}");
    // past the page, the ball and its shadow are kept as well
    assert_eq!(kept.pixel_at(100, -20)[3], 255);
    assert!(kept.content_bounds().y0 < 0 && kept.content_bounds() != IRect::EMPTY);
}
