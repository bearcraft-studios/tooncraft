//! The pipette and its loupe. While the pipette is in hand a loupe shows over the canvas: a ring
//! whose upper half is the colour under its middle and whose lower half the colour from before
//! the pipette was taken up. Picked from the bar, the loupe starts in the middle of the screen and
//! takes the colour there at once; a drag anywhere moves it by as much as the pointer moves
//! (never under the finger), taking the colour under it as it goes, kept inside the screen. A tap
//! takes the colour under it and puts the pipette down again: back to the tool before it, or to
//! the brush after the eraser or the smudge tool.
//!
//! A pointer held still for 0.4 s on the canvas takes the pipette up for as long as it stays down
//! (Settings › Gestures › Pipette: with a finger, with the pen, and in the fill tool; see
//! [`crate::touch`]): what the press had begun is called off and the loupe shows 40 points above
//! the pointer, following it; the lift puts the pipette down again.
//!
//! When the pointer lifts, the colour kept is the newest one the loupe rested on for at least
//! 0.033 s, so the slip of a lifting finger doesn't change it. Putting the pipette down makes its
//! colour a recent one. Picking a colour is no undo step.

use std::collections::VecDeque;

use tooncraft_engine::colour::Rgba;
use tooncraft_engine::geom::Vec2;

use super::{Editor, Tool};
use crate::touch::{TAP_SLOP, TAP_TIME};

/// A pointer held this long (seconds) without moving away takes the pipette up.
pub const LONG_PRESS: f64 = 0.4;
/// It may wander this far (interface units) and still be held.
pub const LONG_PRESS_SLOP: f32 = 10.0;
/// The loupe taken up by a long press shows this far (interface units) above the pointer.
pub const LOUPE_LIFT: f32 = 40.0;
/// When the pointer lifts, a place the loupe left sooner than this (seconds) doesn't count.
pub const SETTLE: f64 = 0.033;
/// How many of the last places are looked back through when the pointer lifts.
const HISTORY: usize = 5;

/// The loupe's look (interface units): a circle `size` across edged `border` thick in `dark`,
/// with a `halo` of `light` round it; inside the edge the colour ring, `ring` thick, its upper
/// part (down to `split` below the middle) the current colour and the rest the previous one;
/// in the middle a cross of four `tick_width` × `tick_length` ticks in `light`, `tick_gap` from
/// the middle. Colours `0xRRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct PipetteLooks {
    pub size: f32,
    pub border: f32,
    pub halo: f32,
    pub ring: f32,
    pub split: f32,
    pub tick_gap: f32,
    pub tick_length: f32,
    pub tick_width: f32,
    pub dark: u32,
    pub light: u32,
}

/// The loupe as measured.
pub const LOOKS: PipetteLooks = PipetteLooks {
    size: 110.0,
    border: 2.0,
    halo: 3.0,
    ring: 14.0,
    split: 2.0,
    tick_gap: 1.0,
    tick_length: 2.0,
    tick_width: 1.0,
    dark: 0x18_18_18,
    light: 0xF0_F0_F0,
};

/// The loupe on the screen: its middle (interface units), the colour under it and the colour
/// before the pipette was taken up (`0xRRGGBB`).
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct PipetteLoupe {
    pub x: f32,
    pub y: f32,
    pub current: u32,
    pub previous: u32,
}

/// A pointer moving the loupe.
#[derive(Clone, Debug)]
struct Press {
    /// Where the pointer went down and where it last was (screen units), and when.
    from: Vec2,
    last: Vec2,
    down: f64,
    last_time: f64,
    moved: bool,
    /// The last places with the colour there and how long the place before each was kept.
    history: VecDeque<Rest>,
}

#[derive(Clone, Copy, Debug)]
struct Rest {
    kept_before: f64,
    at: Vec2,
    colour: Rgba,
}

/// The pipette's state.
#[derive(Clone, Debug, Default)]
pub(super) struct Pipette {
    /// The loupe's middle on the canvas (canvas units).
    at: Option<Vec2>,
    /// The colour before the pipette was taken up.
    previous: Option<Rgba>,
    /// Taken up by a long press: put down when it lifts.
    held: bool,
    /// The tool before it.
    back_to: Option<Tool>,
    press: Option<Press>,
}

impl Editor {
    // ---- taken up and put down ----

    /// The pipette is taken up (`tool` is the one before it): the loupe in the middle of the
    /// screen, or where a long press put it, takes the colour under it.
    pub(super) fn pipette_taken_up(&mut self, before: Tool) {
        self.pp.back_to = Some(before);
        self.pp.previous = Some(self.colour());
        if self.pp.at.is_none() {
            let middle = Vec2::new(self.viewport.width / 2.0, self.viewport.height / 2.0);
            self.pp.at = self.view.screen_to_canvas(middle);
        }
        self.pipette_take();
    }

    /// The pipette is put down: its colour becomes a recent one, and the loupe goes back to the
    /// middle of the screen for next time.
    pub(super) fn pipette_put_down(&mut self) {
        self.remember_colour();
        self.pp = Pipette::default();
    }

    /// Whether a long press may take the pipette up now (the press under way holds none of the
    /// tool's handles, neither Liquify nor the mesh's smudge is in use, and the crop tool isn't in
    /// hand: its presses are its rectangle's).
    pub fn long_press_allowed(&self) -> bool {
        // (a mesh's point held, as the transform tool's handles: a slow drag of it is a drag)
        if self.cropping() || self.guide_pressing() || self.gradient_pressed() || self.mesh_point_held() {
            return false;
        }
        match self.tool {
            Tool::Pipette => false,
            Tool::Smudge => !self.liquify_active(),
            // (the mesh's smudge held still is a brush at rest)
            Tool::Mesh => !self.mesh_smudge_active(),
            Tool::Pointer => !self.transform_pressing(),
            Tool::Path => !self.path_pressing(),
            // (a bone held, as a mesh's point: a slow drag of it is a drag)
            Tool::Bone => !self.bone_held(),
            // a text being edited takes its presses itself
            Tool::Text => !self.text_editing(),
            _ => true,
        }
    }

    /// A long press at screen point `at` (at time `now`) takes the pipette up until it lifts:
    /// what the press began is called off (the caller does that), the loupe shows above it and
    /// follows it.
    pub fn long_press_pipette(&mut self, at: Vec2, now: f64) {
        let density = self.viewport.density.max(1e-3);
        let lifted = self.clamped(at - Vec2::new(0.0, LOUPE_LIFT * density));
        let before = self.tool;
        // the pipette is taken up from where it is (a tool change: lifted pixels drop, a lasso
        // closes)
        self.pp.at = self.view.screen_to_canvas(lifted);
        self.pick_tool(Tool::Pipette);
        self.pp.back_to = Some(before);
        self.pp.held = true;
        self.pipette_begin(at, now);
    }

    // ---- the pointer ----

    /// A pointer goes down at screen point `at` with the pipette: the loupe takes the colour under
    /// it (where it is, not under the pointer).
    pub(super) fn pipette_begin(&mut self, at: Vec2, now: f64) {
        let colour = self.pipette_take();
        let mut history = VecDeque::with_capacity(HISTORY);
        if let Some(colour) = colour {
            history.push_back(Rest { kept_before: 0.0, at: self.loupe_screen(), colour });
        }
        self.pp.press = Some(Press { from: at, last: at, down: now, last_time: now, moved: false, history });
        self.changed();
    }

    /// The pointer moves to `at`: the loupe moves as much, kept on the screen, and takes the
    /// colour under it.
    pub(super) fn pipette_to(&mut self, at: Vec2, now: f64) {
        let Some(press) = self.pp.press.as_ref() else { return };
        let (last, from) = (press.last, press.from);
        let slop = TAP_SLOP * self.viewport.density.max(1e-3);
        let moved = at.distance(from) > slop;
        let to = self.clamped(self.loupe_screen() + (at - last));
        self.pp.at = self.view.screen_to_canvas(to);
        let colour = self.pipette_take();
        if let Some(press) = self.pp.press.as_mut() {
            press.last = at;
            press.moved |= moved;
            if let Some(colour) = colour {
                if press.history.len() == HISTORY {
                    press.history.pop_front();
                }
                press.history.push_back(Rest { kept_before: now - press.last_time, at: to, colour });
            }
            press.last_time = now;
        }
        self.changed();
    }

    /// The pointer lifts (at time `now`, where it last moved to): the loupe goes back to the
    /// newest place it rested on (see [`SETTLE`]) with that colour; a long press's pipette is put
    /// down, and so is the pipette after a tap.
    pub(super) fn pipette_end(&mut self, now: f64) {
        let Some(press) = self.pp.press.take() else { return };
        // newest first (the lift's own place first): a place counts once the pointer stayed on it
        // long enough; when the place found is the oldest kept, the one before the lift's
        let rests: Vec<&Rest> = press.history.iter().rev().collect();
        let settled = rests.iter().position(|r| r.kept_before > SETTLE);
        let kept = match settled {
            Some(k) => rests.get(k + 1).or(rests.get(1)).copied(),
            None => rests.first().copied(),
        };
        if let Some(rest) = kept {
            self.pp.at = self.view.screen_to_canvas(rest.at);
            self.set_colour(rest.colour);
        }
        let tap = !press.moved && now - press.down <= TAP_TIME;
        if self.pp.held || tap {
            self.pipette_back();
        }
        self.changed();
    }

    /// A gesture took the pointer: the colour is kept as it is, and a long press's pipette put
    /// down.
    pub(super) fn pipette_cancel(&mut self) {
        if self.pp.press.take().is_some() && self.pp.held {
            self.pipette_back();
        }
    }

    pub(super) fn pipette_pressing(&self) -> bool {
        self.pp.press.is_some()
    }

    /// Back to the tool before the pipette (the brush after the eraser or the smudge tool).
    fn pipette_back(&mut self) {
        let back = match self.pp.back_to {
            Some(Tool::Eraser | Tool::Smudge) | None => Tool::Brush,
            Some(t) => t,
        };
        self.pick_tool(back);
    }

    // ---- the loupe ----

    /// The loupe while the pipette is in hand.
    pub fn pipette_loupe(&self) -> Option<PipetteLoupe> {
        if self.tool != Tool::Pipette {
            return None;
        }
        let density = self.viewport.density.max(1e-3);
        let at = self.loupe_screen();
        let current = self.colour().rgb_hex();
        Some(PipetteLoupe {
            x: at.x / density,
            y: at.y / density,
            current,
            previous: self.pp.previous.map_or(current, |c| c.rgb_hex()),
        })
    }

    /// The loupe's middle on the screen (screen units).
    fn loupe_screen(&self) -> Vec2 {
        let middle = Vec2::new(self.viewport.width / 2.0, self.viewport.height / 2.0);
        self.pp.at.map_or(middle, |p| self.view.to_screen().apply(p))
    }

    /// `p` kept on the screen.
    fn clamped(&self, p: Vec2) -> Vec2 {
        let (w, h) = ((self.viewport.width - 1.0).max(0.0), (self.viewport.height - 1.0).max(0.0));
        Vec2::new(p.x.clamp(0.0, w), p.y.clamp(0.0, h))
    }

    /// The loupe takes the colour under it; returns it.
    fn pipette_take(&mut self) -> Option<Rgba> {
        let c = self.sample(self.loupe_screen())?;
        self.set_colour(c);
        Some(c)
    }
}

#[cfg(test)]
mod tests;
