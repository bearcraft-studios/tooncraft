//! A press beside an open menu or popover only closes it: the press, and its let-go, reach
//! nothing under it, the button or row that opened the menu included (a second tap there closes
//! the menu, never opens it again). Each open menu says where its card is every frame
//! ([`beside`]); a press beside every card is taken out of the next frame's input before egui or
//! any of the editor's own handlers see it. A wheel or a press on an open card is the card's alone:
//! what lies under it (the timeline, the canvas, the panels) asks [`over_card`] and leaves it be.

use egui::{Context, Event, PointerButton, Pos2, RawInput, Rect, TouchId, TouchPhase, Ui};

/// The guard, kept by egui between frames (`ui::prepare` adds it).
#[derive(Default)]
pub struct MenuGuard {
    /// The open menus' cards laid out this frame, for the next frame's input.
    cards: Vec<Rect>,
    /// The cards the frame before laid out (the ones open as this frame's input came).
    shown: Vec<Rect>,
    /// Where this frame's press beside every card was, taken out of the input.
    taken: Option<Pos2>,
    /// A taken press still held: the mouse's buttons, and touches.
    buttons: Vec<PointerButton>,
    touches: Vec<TouchId>,
}

impl MenuGuard {
    /// Takes out of `events` a press beside every one of `cards` and what follows it up to its
    /// let-go; where such a press came, if one did.
    fn sift(&mut self, cards: &[Rect], events: &mut Vec<Event>) -> Option<Pos2> {
        let beside = |at: Pos2| !cards.is_empty() && !cards.iter().any(|r| r.contains(at));
        let mut taken = None;
        events.retain(|e| match e {
            Event::PointerButton { pos, button, pressed: true, .. } if beside(*pos) => {
                self.buttons.push(*button);
                taken = Some(*pos);
                false
            }
            Event::PointerButton { button, pressed: false, .. } if self.buttons.contains(button) => {
                self.buttons.retain(|b| b != button);
                false
            }
            Event::Touch { id, phase: TouchPhase::Start, pos, .. } if beside(*pos) => {
                self.touches.push(*id);
                taken = Some(*pos);
                false
            }
            Event::Touch { id, phase, .. } if self.touches.contains(id) => {
                if matches!(phase, TouchPhase::End | TouchPhase::Cancel) {
                    self.touches.retain(|t| t != id);
                }
                false
            }
            // the window losing the pointer ends whatever was held
            Event::PointerGone | Event::WindowFocused(false) => {
                // A touch can lose its matching End/Cancel when the window loses focus or the
                // pointer leaves. Do not let its ID suppress a later, unrelated touch.
                self.buttons.clear();
                self.touches.clear();
                true
            }
            _ => true,
        });
        taken
    }
}

impl egui::Plugin for MenuGuard {
    fn debug_name(&self) -> &'static str {
        "menu guard"
    }

    fn input_hook(&mut self, _ctx: &Context, input: &mut RawInput) {
        // only the frame just drawn's cards count: a menu not drawn again is gone
        let cards = std::mem::take(&mut self.cards);
        self.taken = self.sift(&cards, &mut input.events);
        self.shown = cards;
    }
}

/// Whether the pointer is over an open menu's or popover's card: its wheel and presses are the
/// card's, never what lies under it (the timeline's frames scrolling while a popover's list is
/// wheeled, a press on a card starting a drag on the frames under it).
pub fn over_card(ui: &Ui) -> bool {
    let Some(at) = ui.input(|i| i.pointer.hover_pos()) else { return false };
    ui.ctx().with_plugin::<MenuGuard, _>(|g| g.shown.iter().any(|r| r.contains(at))).unwrap_or(false)
}

/// Whether the pointer is over an open card other than one holding `own` (a list on a popover's
/// card, as the scenes popover's, takes its own presses; one under another card doesn't).
pub fn over_card_beside(ui: &Ui, own: Rect) -> bool {
    let Some(at) = ui.input(|i| i.pointer.hover_pos()) else { return false };
    let mine = own.center();
    ui.ctx()
        .with_plugin::<MenuGuard, _>(|g| g.shown.iter().any(|r| r.contains(at) && !r.contains(mine)))
        .unwrap_or(false)
}

/// Places outside an open popover's card that are its own all the same (the canvas gizmo it
/// edits): a press there in the next frame isn't taken, so the popover sees it.
pub fn own(ui: &Ui, places: impl IntoIterator<Item = Rect>) {
    let places: Vec<Rect> = places.into_iter().collect();
    let _ = ui.ctx().with_plugin::<MenuGuard, _>(|g| g.cards.extend(places));
}

/// The card `card` of a menu or popover open this frame: true when a press landed beside it
/// this frame (the menu then closes). A press beside every open card was taken by the guard and
/// reaches nothing else; one on another open card (a menu over a popover) still closes this one.
pub fn beside(ui: &Ui, card: Rect) -> bool {
    let taken = ui
        .ctx()
        .with_plugin::<MenuGuard, _>(|g| {
            g.cards.push(card);
            g.taken
        })
        .flatten();
    taken.is_some_and(|at| !card.contains(at))
        || ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| !card.contains(at)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(x: f32, y: f32, pressed: bool) -> Event {
        Event::PointerButton {
            pos: egui::pos2(x, y),
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn touch(id: u64, phase: TouchPhase, x: f32, y: f32) -> Event {
        Event::Touch { device_id: egui::TouchDeviceId(0), id: TouchId(id), phase, pos: egui::pos2(x, y), force: None }
    }

    #[test]
    fn a_press_beside_the_cards_is_taken_with_its_let_go_and_one_on_them_is_left() {
        let card = Rect::from_min_size(egui::pos2(100.0, 100.0), egui::vec2(200.0, 100.0));
        let mut g = MenuGuard::default();
        // on the card: left alone
        let mut events = vec![press(150.0, 150.0, true), press(150.0, 150.0, false)];
        assert_eq!(g.sift(&[card], &mut events), None);
        assert_eq!(events.len(), 2);
        // beside it: the press goes, its moves stay (a hover), its let-go goes, frames later too
        let mut events = vec![Event::PointerMoved(egui::pos2(20.0, 20.0)), press(20.0, 20.0, true)];
        assert_eq!(g.sift(&[card], &mut events), Some(egui::pos2(20.0, 20.0)));
        assert_eq!(events, vec![Event::PointerMoved(egui::pos2(20.0, 20.0))]);
        let mut events = vec![Event::PointerMoved(egui::pos2(30.0, 20.0)), press(30.0, 20.0, false)];
        assert_eq!(g.sift(&[], &mut events), None);
        assert_eq!(events, vec![Event::PointerMoved(egui::pos2(30.0, 20.0))]);
        // with no menu open, nothing is taken
        let mut events = vec![press(20.0, 20.0, true), press(20.0, 20.0, false)];
        assert_eq!(g.sift(&[], &mut events), None);
        assert_eq!(events.len(), 2);
        // a touch beside: taken to its end, another touch on the card left
        let mut events = vec![touch(1, TouchPhase::Start, 20.0, 20.0), touch(2, TouchPhase::Start, 150.0, 150.0)];
        assert!(g.sift(&[card], &mut events).is_some());
        assert_eq!(events, vec![touch(2, TouchPhase::Start, 150.0, 150.0)]);
        let mut events = vec![touch(1, TouchPhase::Move, 25.0, 20.0), touch(1, TouchPhase::End, 25.0, 20.0)];
        g.sift(&[], &mut events);
        assert!(events.is_empty());
        let mut events = vec![touch(1, TouchPhase::Start, 25.0, 20.0)];
        g.sift(&[], &mut events);
        assert_eq!(events.len(), 1);
    }

    #[test]
    fn losing_focus_or_pointer_clears_held_touches() {
        let card = Rect::from_min_size(egui::pos2(100.0, 100.0), egui::vec2(200.0, 100.0));
        for interruption in [Event::WindowFocused(false), Event::PointerGone] {
            let mut g = MenuGuard::default();
            let mut events = vec![touch(7, TouchPhase::Start, 20.0, 20.0)];
            assert!(g.sift(&[card], &mut events).is_some());
            assert!(g.touches.contains(&TouchId(7)));

            let mut events = vec![interruption];
            g.sift(&[card], &mut events);
            assert!(g.touches.is_empty(), "the interrupted touch must be released");

            // Reusing the same platform touch ID must behave as a fresh touch.
            let mut events = vec![touch(7, TouchPhase::Start, 20.0, 20.0)];
            assert!(g.sift(&[card], &mut events).is_some());
            assert!(events.is_empty(), "the new outside press is taken");
            assert!(g.touches.contains(&TouchId(7)));
        }
    }

}
