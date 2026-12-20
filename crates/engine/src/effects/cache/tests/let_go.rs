//! Layers shown from their file's packed pictures under effects the processor runs: the effects'
//! pictures outlast the layers' own, which memory lets go of.

use std::sync::Arc;

use super::super::*;
use crate::effects;
use crate::project::Project;
use crate::raster::PackedSource;
use crate::texture::{Texture, encode};

/// A row of `frames` drawings read from a file (a square on each), under a shadow.
fn opened(frames: u32) -> Project {
    let mut p = Project::new("t", 64, 64, 24);
    let mut row = p.new_animation_layer("Row");
    row.drawings = (1..=frames)
        .map(|f| {
            let mut d = p.new_drawing(f, 1);
            let pixels = [40 * f as u8, 60, 90, 255].repeat(16 * 16);
            let bytes = encode(&Texture { width: 16, height: 16, pixels }).unwrap();
            let source = PackedSource { bytes: Arc::new(bytes), at: (20, 20), area: (16, 16) };
            d.layers[0].pixels = Raster::packed(64, 64, source);
            d
        })
        .collect();
    row.effects.push(Effect::new(p.new_id(), effects::DROP_SHADOW));
    p.scenes[0].layers = vec![row];
    p
}

/// Four frames played round three times, each picture let go of once its frame is past: each shadow
/// is made once, and from the second time round no picture is unpacked for it. (Each was made again
/// every time round, its picture's tiles being new.)
#[test]
fn a_shadow_is_made_once_though_its_layers_picture_is_let_go_of() {
    let p = opened(4);
    let id = p.scenes[0].layers[0].id;
    let mut cache = EffectCache::default();
    let (mut first, mut unpacked) = (Vec::new(), 0);
    for round in 0..3 {
        for f in 1..=4u32 {
            let own = p.scenes[0].layers[0].drawings[f as usize - 1].layers[0].pixels.packed_part().unwrap();
            own.let_go();
            cache.update(&p.scenes[0], f, 2048, &p.file);
            unpacked += usize::from(round > 0 && own.is_unpacked());
            let shown = cache.get(id).unwrap();
            let shown = shown.read_rect(shown.bounds());
            if round == 0 {
                first.push(shown);
            } else {
                assert_eq!(shown, first[f as usize - 1], "frame {f}");
            }
        }
    }
    println!("4 frames played 3 times: {} shadows made, {unpacked} pictures unpacked again for them", cache.made());
    assert_eq!((cache.made(), unpacked), (4, 0));
}
