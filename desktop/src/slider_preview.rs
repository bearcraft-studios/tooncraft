//! The top bar's Size and Strength sliders' preview in egui: the core's picture and value in a card
//! under the slider while it is held; after a tap on the knob it stays, its value typed into.
//! Everything it shows and decides is the core's.

use egui::{Align2, Color32, ColorImage, Rect, Sense, TextureOptions, Ui, pos2, vec2};
use tooncraft_core::Session;
use tooncraft_core::chrome::slider::BarSliderLift;

use crate::ui::{Popover, UiState, c, popover_card, semibold};

/// The preview while open: which slider (`strength`: Strength), where that slider is, whether it
/// stays after a tap on the knob (`kept`), the value as typed so far, and the picture's texture.
pub struct PreviewUi {
    pub strength: bool,
    pub slider: Rect,
    pub kept: bool,
    typed: Option<String>,
    texture: Option<egui::TextureHandle>,
}

impl PreviewUi {
    /// The preview of the Size (`strength`: Strength) slider at `slider`, kept after a tap or not.
    pub fn new(strength: bool, slider: Rect, kept: bool) -> PreviewUi {
        PreviewUi { strength, slider, kept, typed: None, texture: None }
    }
}

/// The Size (`strength`: Strength) slider at `slider` was pressed (`pressed`) or let go (`lifted`)
/// this frame: a press opens the preview where the core shows one; the lift closes it, unless it
/// was a tap on the knob (then it stays).
pub fn follow(
    session: &Session,
    state: &mut UiState,
    pressed: bool,
    lifted: Option<BarSliderLift>,
    strength: bool,
    slider: Rect,
) {
    if pressed && session.slider_previews(strength) {
        let texture = state.slider_preview.take().and_then(|p| p.texture);
        state.slider_preview = Some(PreviewUi { texture, ..PreviewUi::new(strength, slider, false) });
        state.popover = Some(Popover::SliderPreview);
    }
    let Some(lift) = lifted else { return };
    let ours = state.slider_preview.as_ref().is_some_and(|p| p.strength == strength);
    if state.popover == Some(Popover::SliderPreview) && ours {
        if lift.tap {
            if let Some(p) = state.slider_preview.as_mut() {
                p.kept = true;
            }
        } else {
            state.popover = None;
        }
    }
}

/// Draws the preview: its card's rect (the slider's beside it while held, so a press there doesn't
/// close it), or none when there is nothing to show.
pub fn popover(ui: &mut Ui, session: &Session, state: &mut UiState, screen: Rect) -> Option<Rect> {
    let look = tooncraft_core::slider_preview_look();
    let ppp = ui.ctx().pixels_per_point();
    let p = state.slider_preview.as_mut()?;
    let side = (look.side * ppp).round().max(1.0) as u32;
    let preview = session.slider_preview(p.strength, side)?;
    let place = tooncraft_core::slider_preview_place(
        p.slider.left() - screen.left(),
        p.slider.width(),
        p.slider.bottom() - screen.top(),
        screen.width(),
    );
    let (x, y) = (place.first().copied().unwrap_or(0.0), place.get(1).copied().unwrap_or(0.0));
    let card = Rect::from_min_size(screen.min + vec2(x, y), vec2(look.side, look.side));
    let image = ColorImage::from_rgba_premultiplied(
        [preview.picture.width as usize, preview.picture.height as usize],
        &preview.picture.pixels,
    );
    let texture = match p.texture.as_mut() {
        Some(t) => {
            t.set(image, TextureOptions::LINEAR);
            t.id()
        }
        None => {
            let t = ui.ctx().load_texture("slider preview", image, TextureOptions::LINEAR);
            let id = t.id();
            p.texture = Some(t);
            id
        }
    };
    let label = Rect::from_min_size(
        pos2(card.left(), card.bottom() - look.label_bottom - look.label_height),
        vec2(card.width(), look.label_height),
    );
    let (strength, kept) = (p.strength, p.kept);
    let mut typed = p.typed.take();
    egui::Area::new(ui.scope_id().with("slider preview"))
        .constrain(false)
        .order(egui::Order::Foreground)
        .fixed_pos(card.min)
        .show(ui.ctx(), |ui| {
            // the card is this area's, so a press on it finds the popover
            let ground = ui.allocate_rect(card, Sense::click());
            let painter = ui.painter().clone();
            popover_card(&painter, card);
            painter.image(texture, card, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            let colour = c(look.label_colour);
            if !kept {
                painter.text(label.center(), Align2::CENTER_CENTER, &preview.label, semibold(look.label_size), colour);
                return;
            }
            // kept after a tap: a tap on it starts typing into the value
            if typed.is_none() && ground.clicked() {
                typed = Some(preview.label.clone());
            }
            match typed.as_mut() {
                None => {
                    painter.text(
                        label.center(),
                        Align2::CENTER_CENTER,
                        &preview.label,
                        semibold(look.label_size),
                        colour,
                    );
                }
                Some(text) => {
                    let edit = ui.put(
                        label,
                        egui::TextEdit::singleline(text)
                            .font(semibold(look.label_size))
                            .text_color(colour)
                            .margin(egui::Margin::ZERO)
                            .frame(egui::Frame::NONE)
                            .align(egui::Align2::CENTER_CENTER),
                    );
                    if !edit.has_focus() && !edit.lost_focus() {
                        edit.request_focus();
                    }
                    crate::ui::open_all_chosen(ui, &edit, text);
                    if edit.changed() {
                        session.type_slider_value(strength, text.clone());
                    }
                    if edit.lost_focus() {
                        typed = None;
                    }
                }
            }
        });
    if let Some(p) = state.slider_preview.as_mut() {
        p.typed = typed;
    }
    Some(if kept { card } else { card.union(p_slider(state)) })
}

/// The slider the open preview belongs to.
fn p_slider(state: &UiState) -> Rect {
    state.slider_preview.as_ref().map_or(Rect::NOTHING, |p| p.slider)
}
