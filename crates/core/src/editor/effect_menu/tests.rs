use tooncraft_engine::effects;
use tooncraft_engine::project::Project;

use super::*;
use crate::editor::Viewport;

/// An editor on a 40 × 20 canvas whose layer has a white block at (10..20, 5..15) and a Drop Shadow,
/// the transform tool in hand (effects show).
fn editor() -> Editor {
    let mut p = Project::new("fx", 40, 20, 24);
    p.scenes[0].layers[0].drawings[0].layers[0].pixels.paste(10, 5, 10, 10, &[255; 400]);
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
    e.pick_tool(crate::editor::Tool::Pointer);
    assert!(e.add_effect(false, effects::DROP_SHADOW));
    e
}

#[test]
fn the_effect_rows_menu_and_the_headers_offer_what_applies() {
    use EffectAction as A;
    let mut e = editor();
    assert_eq!(
        e.effect_menu(false, false),
        [vec![A::Rename, A::Copy, A::Deselect], vec![A::Delete], vec![A::RasterizeEffect]]
    );
    assert_eq!(e.effect_menu(false, true), [vec![A::RasterizeEffects]]);
    // a row takes no Rasterize Effects
    assert_eq!(e.effect_menu(true, true), Vec::<Vec<A>>::new());
    // copied: Paste offered, and pasting puts a copy under it with a new id, selected
    assert!(e.effect_action(false, A::Copy));
    assert!(e.effect_menu(false, false)[0].contains(&A::Paste));
    let first = e.effects(false)[0].id;
    assert!(e.effect_action(false, A::Paste));
    let list = e.effects(false);
    assert_eq!(list.len(), 2);
    assert!(list[1].id != first && e.effect_pick == Some(list[1].id));
    // a row doesn't take a Drop Shadow? it does: rows take everything but the point modifiers
    assert!(e.effect_menu(true, true)[0].contains(&A::Paste));
    // copying effects drops copied rows, and the reverse
    assert!(e.copy_rows(0));
    assert!(!e.effect_menu(false, true).iter().flatten().any(|a| *a == A::Paste));
    // rename, deselect, delete: one undo step each where they change something
    assert!(e.rename_effect(false, first, "Shadow"));
    assert_eq!(e.effects(false)[0].name, "Shadow");
    assert!(!e.rename_effect(false, first, "  "));
    assert!(e.effect_action(false, A::Deselect) && e.effect_pick.is_none());
    e.select_effect(Some(first));
    assert!(e.effect_action(false, A::Delete));
    assert_eq!(e.effects(false).len(), 1);
}

#[test]
fn rasterize_effects_bakes_the_shown_effects_into_a_new_pixel_layer() {
    let mut e = editor();
    let before = e.current_drawing().unwrap().layers[0].clone();
    assert!(e.effect_action(false, EffectAction::RasterizeEffects));
    let l = &e.current_drawing().unwrap().layers[0];
    // the same name and place, a new id, no effects; the shadow (down-right of the block) in its
    // pixels, the block itself still white
    assert!(l.id != before.id && l.name == before.name && l.effects.is_empty() && l.opacity == 1.0);
    assert_eq!(l.pixels.pixel(15, 10), [255, 255, 255, 255]);
    let shadowed = (20..30).any(|x| (15..20).any(|y| l.pixels.pixel(x, y)[3] > 0));
    assert!(shadowed, "no shadow drawn in");
    assert_eq!(before.pixels.pixel(25, 18)[3], 0);
    // one undo step back to the layer with its effect
    assert!(e.undo());
    assert_eq!(e.current_drawing().unwrap().layers[0].effects.len(), 1);
}

#[test]
fn rasterize_selected_effect_keeps_later_effects_live() {
    let mut e = editor();
    let first = e.effects(false)[0].id;
    assert!(e.add_effect(false, effects::GAUSSIAN_BLUR));
    let later = e.effects(false)[1].id;
    e.select_effect(Some(first));
    assert!(e.effect_action(false, EffectAction::RasterizeEffect));
    let layer = &e.current_drawing().unwrap().layers[0];
    assert_eq!(layer.effects.len(), 1);
    assert_eq!(layer.effects[0].id, later);
    assert_eq!(e.effects(false)[0].id, later);
    let shadow_baked = (20..30).any(|x| (15..20).any(|y| layer.pixels.pixel(x, y)[3] > 0));
    assert!(shadow_baked, "the selected Drop Shadow was not baked into the pixels");
    assert!(e.undo());
    assert_eq!(e.effects(false).len(), 2);
}

#[test]
fn rasterize_selected_middle_effect_keeps_both_neighbours_editable() {
    let mut project = Project::new("fx", 40, 20, 24);
    let layer = &mut project.scenes[0].layers[0].drawings[0].layers[0];
    layer.pixels.paste(10, 5, 10, 10, &[255; 400]);
    let first = Effect::new(project.new_id(), effects::GAUSSIAN_BLUR);
    let selected = Effect::new(project.new_id(), effects::DROP_SHADOW);
    let last = Effect::new(project.new_id(), effects::GAUSSIAN_BLUR);
    let (first_id, selected_id, last_id) = (first.id, selected.id, last.id);
    project.scenes[0].layers[0].drawings[0].layers[0].effects = vec![first, selected, last];

    let mut e = Editor::new(project);
    e.pick_tool(crate::editor::Tool::Pointer);
    e.select_effect(Some(selected_id));
    assert!(e.effect_action(false, EffectAction::RasterizeEffect));

    let remaining = &e.current_drawing().unwrap().layers[0].effects;
    assert_eq!(remaining.iter().map(|fx| fx.id).collect::<Vec<_>>(), vec![first_id, last_id]);
    assert!(e.effect_pick.is_none(), "the removed effect must no longer be selected");
    let baked_shadow =
        (20..30).any(|x| (15..20).any(|y| e.current_drawing().unwrap().layers[0].pixels.pixel(x, y)[3] > 0));
    assert!(baked_shadow, "the selected Drop Shadow was not baked into the pixels");
    assert!(e.undo());
    assert_eq!(
        e.current_drawing().unwrap().layers[0].effects.iter().map(|fx| fx.id).collect::<Vec<_>>(),
        vec![first_id, selected_id, last_id]
    );
}

#[test]
fn rasterize_selected_effect_keeps_sibling_layers_untouched() {
    let mut project = Project::new("fx", 40, 20, 24);
    let mut above = project.new_drawing_layer("Above");
    above.pixels.paste(1, 1, 4, 4, &[255; 64]);
    let mut target = project.new_drawing_layer("Target");
    target.pixels.paste(10, 5, 10, 10, &[255; 400]);
    target.effects.push(Effect::new(project.new_id(), effects::DROP_SHADOW));
    target.effects.push(Effect::new(project.new_id(), effects::GAUSSIAN_BLUR));
    let later = target.effects[1].id;
    let mut below = project.new_drawing_layer("Below");
    below.pixels.paste(30, 1, 4, 4, &[255; 64]);
    let (above_id, below_id) = (above.id, below.id);
    project.scenes[0].layers[0].drawings[0].layers = vec![above, target, below];

    let mut e = Editor::new(project);
    e.select_drawing_layer(1);
    let selected = e.effects(false)[0].id;
    e.select_effect(Some(selected));
    assert!(e.effect_action(false, EffectAction::RasterizeEffect));

    let layers = &e.current_drawing().unwrap().layers;
    assert_eq!(layers.len(), 3);
    assert_eq!(layers[0].id, above_id, "the layer above must remain untouched");
    assert_eq!(layers[2].id, below_id, "the layer below must remain untouched");
    assert_eq!(layers[1].name, "Target");
    assert_eq!(layers[1].effects.len(), 1);
    assert_eq!(layers[1].effects[0].id, later, "later effects stay editable");
    assert!(e.undo());
    assert_eq!(e.current_drawing().unwrap().layers[1].effects.len(), 2);
}

#[test]
fn the_menu_opens_left_of_the_panel_centred_on_the_tapped_row() {
    // the row's menu (Rename, Copy, Deselect | Delete | Rasterize Effect) from a row whose left is
    // at 790, its middle 205: 224 tall, 547.5 … 778 across and 93 … 317 down as measured (the
    // capture's card edge half a point outside)
    let c = effect_menu_card(790.0, 205.0, 3, 5, 50.0, 744.0);
    assert_eq!((c.x, c.right(), c.y, c.height), (548.0, 778.0, 93.0, 224.0));
    // the header's (Rasterize Effects alone) at its title (790 + 9), its middle 166: 139 … 193,
    // its right edge 787 as the capture's
    let h = effect_menu_card(790.0 + EFFECT_MENU_HEADER_X, 166.0, 1, 1, 50.0, 744.0);
    assert_eq!((h.right(), h.y, h.height), (787.0, 139.0, 54.0));
    // kept on the screen
    assert_eq!(effect_menu_card(790.0, 60.0, 3, 6, 50.0, 744.0).y, 60.0);
    assert_eq!(effect_action_icon(EffectAction::Delete), crate::icons::Icon::Trash);
}
