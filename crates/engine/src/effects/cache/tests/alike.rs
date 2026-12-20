//! A symbol layer under effects the processor runs, its clip showing the same on many frames: its
//! effects are made once for each look, not again at each frame.

use super::super::*;
use crate::easing::{EaseKind, Easing};
use crate::effects;
use crate::geom::Vec2;
use crate::keyframes::{INT, KeyValue};
use crate::project::{Drawing, Id, Project};
use crate::symbol::{SymbolPictures, TIME};

const FRAMES: u32 = 24;

/// A row of one drawing over [`FRAMES`] frames showing symbol `clip`, held on another of its frames
/// every three (as picking its markers keys it) with `talks`.
fn showing(p: &mut Project, clip: Id, talks: bool) -> AnimationLayer {
    let mut row = p.new_animation_layer("Row");
    let mut l = p.new_symbol_layer("Symbol", clip, Vec2::new(32.0, 32.0));
    if talks {
        for k in 0..i64::from(FRAMES / 3) {
            let time = l.keyframes.channel_mut(TIME, INT).unwrap();
            time.set(3 * k, KeyValue::Int(1 + (k * 2) % 3), &Easing::new(EaseKind::Hold));
        }
    }
    row.drawings = vec![Drawing { id: p.new_id(), start: 1, length: FRAMES, layers: vec![l] }];
    row
}

/// A character of a still body and a mouth of three drawings, talking, in a scene under a shadow: the
/// shadow is made once for each mouth over the scene's 24 frames and never again as they are played
/// round, and each frame shows what one made for it alone does.
#[test]
fn a_talking_characters_shadow_is_made_once_for_each_mouth() {
    let mut p = Project::new("t", 64, 64, 24);
    let mut mouths = p.new_animation_layer("Mouths");
    mouths.drawings = (0..3u32)
        .map(|k| {
            let mut d = p.new_drawing(k + 1, 1);
            d.layers[0].pixels.paste(20, 30, 6 + 5 * k, 4, &[90, 10, 20, 255].repeat(((6 + 5 * k) * 4) as usize));
            d
        })
        .collect();
    let mouth = p.new_symbol("Mouth", (64, 64), 24, vec![mouths]);
    let mut body = p.new_animation_layer("Body");
    body.drawings[0].length = FRAMES;
    body.drawings[0].layers[0].pixels.paste(16, 10, 30, 40, &[60, 90, 160, 255].repeat(30 * 40));
    let rows = vec![showing(&mut p, mouth, true), body];
    let character = p.new_symbol("Character", (64, 64), 24, rows);
    let mut row = showing(&mut p, character, false);
    let shadow = Effect::new(p.new_id(), effects::DROP_SHADOW);
    row.drawings[0].layers[0].effects.push(shadow);
    let id = row.drawings[0].layers[0].id;
    p.scenes[0].layers = vec![row];
    let shown = |p: &mut Project, pictures: &mut SymbolPictures, cache: &mut EffectCache, frame: u32| {
        p.show_symbols(0, None, frame, pictures);
        cache.update(&p.scenes[0], frame, 2048, &p.file.clone());
        cache.get(id).unwrap().clone()
    };
    let (mut pictures, mut cache) = (SymbolPictures::default().with_gpu(true), EffectCache::default());
    let mut made = Vec::new();
    for round in 0..2 {
        for frame in 1..=FRAMES {
            let kept = shown(&mut p, &mut pictures, &mut cache, frame);
            if round == 0 {
                let mut alone = (SymbolPictures::default().with_gpu(true), EffectCache::default());
                let own = shown(&mut p, &mut alone.0, &mut alone.1, frame);
                let all = own.bounds();
                assert_eq!(kept.read_rect(all), own.read_rect(all), "frame {frame}");
            }
        }
        made.push(cache.made());
    }
    println!("{FRAMES} frames played twice: {} shadows made, then {} more", made[0], made[1] - made[0]);
    assert_eq!(made, [3, 3], "one for each mouth, none again");
}
