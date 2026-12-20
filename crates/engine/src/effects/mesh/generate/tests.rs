use super::super::Cover;
use super::*;

/// A picture `w` × `h` with the alpha `alpha` gives at each pixel's middle.
fn picture(w: u32, h: u32, alpha: impl Fn(f32, f32) -> u8) -> Raster {
    let px: Vec<u8> = (0..w * h)
        .flat_map(|k| {
            let a = alpha((k % w) as f32 + 0.5, (k / w) as f32 + 0.5);
            [a / 2, 0, 0, a]
        })
        .collect();
    let mut r = Raster::new(w, h);
    r.paste(0, 0, w, h, &px);
    r
}

fn ink(on: bool) -> u8 {
    if on { 255 } else { 0 }
}

fn off(x: f32, y: f32, cx: f32, cy: f32) -> f32 {
    (x - cx).hypot(y - cy)
}

/// How far `x`, `y` is from the line through `points`.
fn from_line(x: f32, y: f32, points: &[(f32, f32)]) -> f32 {
    let p = Vec2::new(x, y);
    points
        .windows(2)
        .map(|w| {
            let (a, b) = (Vec2::new(w[0].0, w[0].1), Vec2::new(w[1].0, w[1].1));
            let t = ((p - a).dot(b - a) / (b - a).dot(b - a)).clamp(0.0, 1.0);
            p.distance(a.lerp(b, t))
        })
        .fold(f32::INFINITY, f32::min)
}

/// What a mesh made over a picture comes to: its points, its triangles, the pixels of paint it
/// doesn't cover, the pixels it covers and how many parts its triangles make.
#[derive(Debug)]
struct Look {
    points: usize,
    triangles: usize,
    missed: usize,
    covers: usize,
    parts: usize,
}

fn look(m: &Mesh, r: &Raster) -> Look {
    let tris = m.resting_triangles();
    let cover = Cover::new(&tris);
    let (mut missed, mut covers) = (0, 0);
    for y in 0..r.height() {
        for x in 0..r.width() {
            let held = cover.holds(Vec2::new(x as f32 + 0.5, y as f32 + 0.5));
            covers += usize::from(held);
            missed += usize::from(!held && r.pixel(x, y)[3] >= LEAST_ALPHA);
        }
    }
    // triangles sharing a point are of one part
    let mut part: Vec<usize> = (0..m.points.len()).collect();
    let root = |part: &[usize], mut i: usize| {
        while part[i] != i {
            i = part[i];
        }
        i
    };
    for [a, b, c] in m.triangles() {
        for q in [b, c] {
            let (u, v) = (root(&part, a), root(&part, q));
            part[u] = v;
        }
    }
    let parts = (0..part.len()).filter(|&i| part[i] == i).count();
    Look { points: m.points.len(), triangles: m.triangles().count(), missed, covers, parts }
}

fn holds(m: &Mesh, x: f32, y: f32) -> bool {
    Cover::new(&m.resting_triangles()).holds(Vec2::new(x, y))
}

fn disc() -> Raster {
    picture(600, 600, |x, y| ink(off(x, y, 300.0, 300.0) <= 200.0))
}

#[test]
fn a_mesh_covers_a_disc_and_goes_little_past_it() {
    let r = disc();
    let m = over(&r, 1.0, Vec2::ZERO).unwrap();
    let l = look(&m, &r);
    println!("a disc 400 across at 100 %: {l:?}");
    assert_eq!((l.missed, l.parts), (0, 1));
    assert!(l.triangles > l.points, "{l:?}");
    // its edge bends cleanly: the outline a little outside the paint, all the way round
    let paint = std::f32::consts::PI * 200.0 * 200.0;
    assert!(l.covers as f32 > paint * 1.005 && (l.covers as f32) < paint * 1.08, "{} of {paint}", l.covers);
    let mut edges = std::collections::HashMap::new();
    for [a, b, c] in m.triangles() {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            *edges.entry((u.min(v), u.max(v))).or_insert(0) += 1;
        }
    }
    let round: Vec<(usize, usize)> = edges.iter().filter(|(_, n)| **n == 1).map(|(e, _)| *e).collect();
    assert!(round.len() >= 30, "{}", round.len());
    for (u, v) in round {
        for k in 0..=8 {
            let p = m.points[u].lerp(m.points[v], k as f32 / 8.0);
            let d = off(p.x, p.y, 300.0, 300.0) - 200.0;
            assert!(d > 0.5 && d < 8.0, "the outline {d} px from the edge at {p:?}");
        }
    }
    // every point about the spacing (400 / 12 px) from its nearest
    let s = 400.0 / 12.0;
    for (i, p) in m.points.iter().enumerate() {
        let near = m.points.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, q)| p.distance(*q));
        let near = near.fold(f32::INFINITY, f32::min);
        assert!(near > 0.4 * s && near < 1.3 * s, "point {i}: {near} of {s}");
    }
}

#[test]
fn a_hole_is_left_open_and_a_small_one_filled() {
    let ring = picture(600, 600, |x, y| ink((100.0..=250.0).contains(&off(x, y, 300.0, 300.0))));
    for share in [0.5, 1.0, 2.0] {
        let m = over(&ring, share, Vec2::ZERO).unwrap();
        let l = look(&m, &ring);
        println!("a ring at {share}: {l:?}");
        assert_eq!((l.missed, l.parts), (0, 1));
        assert!(!holds(&m, 300.0, 300.0) && !holds(&m, 340.0, 320.0), "the hole at {share}");
    }
    // a pinprick of a hole gets no outline of its own
    let pricked = picture(600, 600, |x, y| {
        let d = off(x, y, 300.0, 300.0);
        ink(d <= 200.0 && d > 6.0)
    });
    let m = over(&pricked, 1.0, Vec2::ZERO).unwrap();
    assert!(holds(&m, 300.0, 300.0));
    let whole = over(&disc(), 1.0, Vec2::ZERO).unwrap();
    assert_eq!(m.points.len(), whole.points.len());
}

#[test]
fn parts_standing_apart_get_meshes_of_their_own() {
    let two = picture(700, 500, |x, y| {
        ink(off(x, y, 150.0, 200.0) <= 110.0 || ((400.0..600.0).contains(&x) && (250.0..460.0).contains(&y)))
    });
    for share in [0.5, 1.0, 2.0] {
        let m = over(&two, share, Vec2::ZERO).unwrap();
        let l = look(&m, &two);
        println!("two islands at {share}: {l:?}");
        assert_eq!((l.missed, l.parts), (0, 2), "{share}");
        assert!(!holds(&m, 330.0, 225.0), "nothing between them at {share}");
    }
    // the gaps between fingers stay open
    let hand = picture(800, 800, |x, y| {
        let finger = (0..5).any(|k| (100.0 + k as f32 * 120.0..190.0 + k as f32 * 120.0).contains(&x));
        ink((finger && (100.0..500.0).contains(&y)) || ((100.0..670.0).contains(&x) && (450.0..700.0).contains(&y)))
    });
    let m = over(&hand, 0.5, Vec2::ZERO).unwrap();
    let l = look(&m, &hand);
    println!("a hand at 0.5: {l:?}");
    assert_eq!(l.missed, 0);
    for k in 0..4 {
        for y in [140.0, 250.0, 400.0] {
            assert!(!holds(&m, 205.0 + k as f32 * 120.0, y), "gap {k} at {y}");
        }
    }
}

#[test]
fn a_thin_line_is_held_all_along() {
    let way = [(60.0, 540.0), (240.0, 180.0), (540.0, 70.0)];
    let r = picture(600, 600, |x, y| ink(from_line(x, y, &way) <= 1.0));
    for share in [0.5, 1.0, 5.0] {
        let m = over(&r, share, Vec2::ZERO).unwrap();
        let l = look(&m, &r);
        println!("a line 2 px wide at {share}: {l:?}");
        assert_eq!((l.missed, l.parts), (0, 1), "{share}");
    }
    // a ribbon along it (its margin 4.8 px each side), not the box round it
    let l = look(&over(&r, 1.0, Vec2::ZERO).unwrap(), &r);
    assert!(l.covers < 600 * 600 / 20, "{l:?}");
    // and the least there can be: one pixel
    let dot = picture(64, 64, |x, y| ink(x.floor() == 30.0 && y.floor() == 12.0));
    let m = over(&dot, 1.0, Vec2::ZERO).unwrap();
    assert_eq!(look(&m, &dot).missed, 0);
    assert!(m.draws() && m.points.len() <= 8, "{}", m.points.len());
}

#[test]
fn an_empty_picture_gets_no_mesh() {
    assert_eq!(over(&Raster::new(500, 500), 1.0, Vec2::ZERO), None);
    // nor does paint too faint to see
    let half = |a: u8| picture(100, 100, move |x, _| if x < 50.0 { a } else { 0 });
    assert_eq!(over(&half(LEAST_ALPHA - 1), 1.0, Vec2::ZERO), None);
    assert!(over(&half(LEAST_ALPHA), 1.0, Vec2::ZERO).is_some());
}

#[test]
fn paint_past_the_canvas_is_meshed_too() {
    let mut r = Raster::new(300, 300);
    r.paste_any(-60, 100, 160, 80, &[255u8; 160 * 80 * 4]);
    assert!(r.has_beyond());
    let m = over(&r, 1.0, Vec2::ZERO).unwrap();
    for (x, y) in [(-59.0, 101.0), (-59.0, 179.0), (99.0, 101.0), (20.0, 140.0)] {
        assert!(holds(&m, x, y), "{x}, {y}");
    }
    // and the whole of it moved by an offset
    let moved = over(&r, 1.0, Vec2::new(40.5, -10.0)).unwrap();
    assert_eq!(moved.points.len(), m.points.len());
    let by = moved.points[0] - m.points[0];
    assert!((by.x - 40.5).abs() < 0.13 && (by.y + 10.0).abs() < 0.13, "{by:?}");
}

#[test]
fn a_smaller_spacing_gives_more_points_and_never_past_the_most() {
    let r = disc();
    let count = |share: f32| over(&r, share, Vec2::ZERO).unwrap().points.len();
    let counts: Vec<usize> = [0.5, 0.67, 1.0, 2.0, 5.0].map(count).to_vec();
    println!("a disc at 50, 67, 100, 200 and 500 %: {counts:?} points");
    assert!(counts.windows(2).all(|w| w[0] > w[1]), "{counts:?}");
    // half the spacing: some three to four times the points (the outline's grow twofold)
    let grown = counts[0] as f32 / counts[2] as f32;
    assert!((2.8..4.2).contains(&grown), "{grown}");
    // past the slider's ends the ends
    assert_eq!((count(0.01), count(100.0), count(f32::NAN)), (counts[0], counts[4], counts[2]));
    // thousands of specks at the least spacing: still bounded, every one held
    let mut seed = 3u32;
    let mut next = || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) as f32 / 65_536.0
    };
    let specks: std::collections::HashSet<(u32, u32)> = (0..3000)
        .map(|_| {
            let (a, d) = (next() * std::f32::consts::TAU, (next() * next()).sqrt() * 480.0);
            ((500.0 + d * a.cos()) as u32, (500.0 + d * a.sin()) as u32)
        })
        .collect();
    let r = picture(1000, 1000, |x, y| ink(specks.contains(&(x as u32, y as u32))));
    let m = over(&r, 0.5, Vec2::ZERO).unwrap();
    let l = look(&m, &r);
    println!("{} specks at 50 %: {l:?}", specks.len());
    assert!(l.points <= MOST_MADE && l.missed == 0, "{l:?}");
}

#[test]
fn a_mesh_made_by_itself_is_laid_again_and_read_back_as_it_was() {
    let r = picture(900, 900, |x, y| {
        let d = off(x, y, 450.0, 450.0);
        ink((120.0..400.0).contains(&d) && !((440.0..480.0).contains(&x) && y < 450.0))
    });
    let m = over(&r, 0.5, Vec2::ZERO).unwrap();
    assert!(m.points.len() > 256, "{}", m.points.len());
    assert!(!holds(&m, 450.0, 450.0) && !holds(&m, 460.0, 200.0));
    let mut again = m.clone();
    again.triangulate();
    assert_eq!(again, m);
    // through the file, where a cut triangle's numbers hold a byte each
    let record: serde_json::Map<String, serde_json::Value> =
        m.keys().into_iter().filter_map(|(k, v)| Some((k.to_owned(), v?))).collect();
    let text = serde_json::Value::Object(record).to_string();
    let mut back = Mesh::read(&serde_json::from_str(&text).unwrap());
    assert_eq!((&back.points, &back.indices), (&m.points, &m.indices));
    back.triangulate();
    assert_eq!(back.indices, m.indices, "laid again, the hollows stay open");
    println!("{} points, {} triangles: {} bytes of the file", m.points.len(), m.triangles().count(), text.len());
}

/// A figure with limbs, strands of hair and holes on a layer 2000 × 2000: how long its mesh takes.
#[test]
fn a_mesh_over_a_large_layer_comes_quickly() {
    let hair: Vec<Vec<(f32, f32)>> = (0..14)
        .map(|k| {
            let (x, k) = (700.0 + k as f32 * 45.0, k as f32);
            vec![(x, 300.0), (x - 120.0 + k * 20.0, 800.0), (x - 200.0 + k * 35.0, 1250.0)]
        })
        .collect();
    let limbs = [
        (vec![(850.0, 1000.0), (350.0, 1500.0), (150.0, 1850.0)], 70.0),
        (vec![(1150.0, 1000.0), (1800.0, 1200.0)], 70.0),
        (vec![(930.0, 1400.0), (800.0, 1900.0)], 90.0),
        (vec![(1080.0, 1400.0), (1250.0, 1900.0)], 90.0),
    ];
    let r = picture(2000, 2000, |x, y| {
        let body = (800.0..1200.0).contains(&x) && (900.0..1500.0).contains(&y);
        let head = (200.0..320.0).contains(&off(x, y, 1000.0, 520.0));
        ink(body
            || head
            || hair.iter().any(|h| from_line(x, y, h) <= 9.0)
            || limbs.iter().any(|(way, wide)| from_line(x, y, way) <= *wide))
    });
    for share in [0.5, 1.0, 2.0] {
        // the best of three, as the machine may be busy
        let mut best = std::time::Duration::MAX;
        let mut made = None;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            made = over(&r, share, Vec2::ZERO);
            best = best.min(t.elapsed());
        }
        let l = look(&made.unwrap(), &r);
        println!("2000 x 2000 at {share}: {:.1} ms, {l:?}", best.as_secs_f64() * 1e3);
        assert_eq!(l.missed, 0);
        let most = if cfg!(debug_assertions) { 1500 } else { 250 };
        assert!(best.as_millis() < most, "{best:?}");
    }
}
