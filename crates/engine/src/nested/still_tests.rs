//! What stays the same in a symbol from frame to frame stays the same picture: to the canvas (its
//! texture), and to the effects over it.

use super::*;
use crate::colour::Rgba;
use crate::easing::Easing;
use crate::keyframes::{FLOAT, KeyValue, ROTATION};
use crate::project::{Drawing, Project};
use crate::symbol::SymbolPictures;
use crate::vector::{VectorArt, VectorShape};

const SIZE: (u32, u32) = (200, 150);

/// A rig of two vector parts over ten frames, each moved to its place; the second turning on keys
/// with `turns`. Shown as one symbol in a scene.
fn rig(turns: bool) -> Project {
    let mut p = Project::new("t", SIZE.0, SIZE.1, 24);
    let rows = (0..2)
        .map(|k| {
            let mut row = p.new_animation_layer("Part");
            let mut l = p.new_vector_layer("Lines");
            let square = [(20.0, 20.0), (70.0, 20.0), (70.0, 60.0), (20.0, 60.0)].map(|(x, y)| Vec2::new(x, y));
            l.vector = Some(VectorArt { shapes: vec![VectorShape::filled(&[square.to_vec()], Rgba::BLACK)].into() });
            l.redraw();
            l.transform.pivot = Some(Vec2::new(45.0, 40.0));
            l.transform.position = Vec2::new(60.0 + 70.0 * k as f32, 75.0);
            l.transform.rotation = 0.3;
            if turns && k == 1 {
                let turn = l.keyframes.channel_mut(ROTATION, FLOAT).unwrap();
                turn.set(0, KeyValue::Float(0.0), &Easing::default());
                turn.set(9, KeyValue::Float(90.0), &Easing::default());
            }
            row.drawings = vec![Drawing { id: p.new_id(), start: 1, length: 10, layers: vec![l] }];
            row
        })
        .collect();
    let clip = p.new_symbol("Rig", SIZE, 24, rows);
    let l = p.new_symbol_layer("Rig", clip, Vec2::ZERO);
    let drawing = Drawing { id: p.new_id(), start: 1, length: 10, layers: vec![l] };
    p.scenes[0].layers[0].drawings = vec![drawing];
    p
}

/// The rig's frame laid out at each of the scene's ten frames, its picture drawn when read beside
/// it.
fn laid(p: &mut Project) -> Vec<(Arc<Nested>, Raster)> {
    let mut pictures = SymbolPictures::default().with_gpu(true);
    (1..=10)
        .map(|f| {
            p.show_symbols(0, None, f, &mut pictures);
            let l = &p.scenes[0].layers[0].drawings[0].layers[0];
            (Arc::clone(of_layer(l).unwrap()), l.pixels.clone())
        })
        .collect()
}

#[test]
fn frames_that_show_the_same_are_one_picture() {
    let frames = laid(&mut rig(false));
    let numbers: HashSet<u64> = frames.iter().map(|(n, _)| n.key).collect();
    assert_eq!(numbers.len(), 1, "ten frames of a rig at rest");
}

#[test]
fn a_rigs_parts_at_rest_are_drawn_once_while_another_turns() {
    let mut p = rig(true);
    let frames = laid(&mut p);
    let numbers: HashSet<u64> = frames.iter().map(|(n, _)| n.key).collect();
    assert_eq!(numbers.len(), 10, "one turns at every frame");
    // each part's picture: the one at rest the same all along, the turning one another each frame
    let ids = |k: usize| -> HashSet<u64> {
        frames.iter().map(|(n, _)| n.items.iter().flat_map(Layered::leaves).nth(k).unwrap().id).collect()
    };
    // (bottom first: the second row is under the first)
    assert_eq!((ids(1).len(), ids(0).len()), (1, 10));
    // and what is laid shows what the picture drawn on the processor does
    for (f, (n, picture)) in frames.iter().enumerate() {
        for (x, y) in [(60, 75), (130, 75), (45, 60), (150, 90), (5, 5), (190, 140), (100, 75)] {
            let laid = n.colour_at(x as f32 + 0.5, y as f32 + 0.5).map(|v| (v * 255.0).round() as u8);
            assert_eq!(laid, picture.pixel(x, y), "frame {} at {x}, {y}", f + 1);
        }
    }
}
