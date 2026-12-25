//! A Mac tablet's pen, which winit gives as the mouse. Each mouse event a pen makes carries its
//! tablet point (pressure, tilt, side buttons), and which end is near the tablet comes with its
//! proximity: read by a monitor of the app's events (`events`), which sees each just before winit
//! does. What the events come to is worked out apart from the system's calls, so that it is tested
//! everywhere: a pen moves the mouse pointer, at such a pressure and lean ([`apply`] keeps it for
//! the mouse's samples), or it left its tablet, or the mouse (or trackpad) moves it.
//!
//! Only a tablet point makes a pen: a Force Touch trackpad's clicks have a pressure too, and are
//! the mouse's.

// what reads the events is the Mac's; what they come to is tested everywhere
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use super::{FLAG_BARREL, MOUSE, MousePen};

/// How long after a pen was last heard of, still near its tablet, an event with no tablet point is
/// its own all the same (seconds): some drivers leave the point out of the press or the lift, which
/// would then press fully, as the mouse's.
const PEN_QUIET: f64 = 0.2;

/// What an event is to the middle button: its press, a drag with it held, its release, or none of
/// those.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Middle {
    Down,
    Held,
    Up,
    Other,
}

/// What an event says of a tablet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Said {
    /// A tool came near the tablet: a pen's eraser end, or the tablet's own mouse (`puck`), else a
    /// pen's tip.
    Near { eraser: bool, puck: bool },
    /// The tool left it.
    Left,
    /// A tablet point: the pressure (0..1), the tilt (each -1..1, towards the right and up the
    /// tablet) and whether a side button is held.
    Point { pressure: f32, tilt: (f64, f64), side: bool },
    /// Nothing: the mouse's own event, or the trackpad's.
    Nothing,
}

/// One of the app's mouse or tablet events: when it came (seconds on the system's clock), what it
/// is to the middle button and what it says of a tablet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub at: f64,
    pub middle: Middle,
    pub said: Said,
}

/// What moves the mouse pointer after an event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Moves {
    /// A tablet's pen, with its lean (none: its tablet has given none) and its buttons' flags.
    Pen { pen: MousePen, lean: Option<(f32, f32)>, flags: u32 },
    /// What did before (the pen's own event without its tablet point).
    AsBefore,
    /// Nothing yet: the pen left its tablet.
    PenLeft,
    /// The mouse, or the trackpad.
    Mouse,
}

/// A Mac tablet's pen from one event to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MacPen {
    eraser: bool,
    /// The tool near the tablet is the tablet's own mouse, which draws as a mouse.
    puck: bool,
    /// When the pen was last heard of, while it is near.
    heard: Option<f64>,
    /// Its tablet has given a tilt: one that has none always gives an upright one.
    tilts: bool,
    /// The middle button went down and hasn't come up.
    middle_down: bool,
    /// The log was told how the pen's strokes come, and the mouse's.
    told: (bool, bool),
}

impl MacPen {
    pub const NEW: Self =
        MacPen { eraser: false, puck: false, heard: None, tilts: false, middle_down: false, told: (false, false) };

    /// Takes `event`: what moves the pointer now. `middle_pressed` asks the system whether the
    /// middle button is down (only asked where the events don't tell: a side button's tablet point
    /// may come just before the click it gives).
    ///
    /// The tablet's driver gives each side button as a click of its own choosing. Given as the right
    /// button (or as no click) it is the pen's barrel button, which does what Pen Button is set to;
    /// given as the middle button it is that button, which moves the canvas as the mouse's does, and
    /// no barrel press as well.
    pub fn event(&mut self, event: Event, middle_pressed: impl FnOnce() -> bool) -> Moves {
        let middle = self.middle_down || event.middle != Middle::Other;
        match event.middle {
            Middle::Down | Middle::Held => self.middle_down = true,
            Middle::Up => self.middle_down = false,
            Middle::Other => {}
        }
        match event.said {
            Said::Near { eraser, puck } => {
                (self.eraser, self.puck) = (eraser, puck);
                if puck {
                    self.heard = None;
                    return Moves::Mouse;
                }
                self.heard = Some(event.at);
                // it presses nothing until its first point says so: a press that comes before one
                // starts a stroke thin, not at its full width
                Moves::Pen { pen: MousePen { pressure: 0.0, eraser }, lean: None, flags: 0 }
            }
            Said::Left => {
                (self.eraser, self.puck, self.heard) = (false, false, None);
                Moves::PenLeft
            }
            Said::Point { .. } if self.puck => Moves::Mouse,
            Said::Point { pressure, tilt, side } => {
                self.heard = Some(event.at);
                self.tilts |= tilt != (0.0, 0.0);
                let lean = self.tilts.then(|| {
                    let (x, y) = degrees(tilt);
                    super::lean_of(x, y)
                });
                let pressure = if pressure.is_finite() { pressure.clamp(0.0, 1.0) } else { 0.0 };
                let flags = if side && !middle && !middle_pressed() { FLAG_BARREL } else { 0 };
                Moves::Pen { pen: MousePen { pressure, eraser: self.eraser }, lean, flags }
            }
            Said::Nothing if self.heard.is_some_and(|t| (0.0..=PEN_QUIET).contains(&(event.at - t))) => Moves::AsBefore,
            Said::Nothing => {
                self.heard = None;
                Moves::Mouse
            }
        }
    }

    /// The left button went down: how its strokes come, for the log, the first time the pen's do
    /// and the first time the mouse's do.
    pub fn pressed(&mut self, pen: bool) -> Option<&'static str> {
        let told = if pen { &mut self.told.0 } else { &mut self.told.1 };
        if std::mem::replace(told, true) {
            return None;
        }
        Some(match (pen, self.tilts) {
            (true, true) => {
                "input: the pen moves the mouse, its pressure and lean read from the system's tablet events"
            }
            (true, false) => {
                "input: the pen moves the mouse, its pressure read from the system's tablet events (no lean so far)"
            }
            (false, _) => "input: the mouse presses (its event carries no tablet pen)",
        })
    }
}

/// A Mac tablet's tilt (each -1..1, towards the right and up the tablet) as degrees towards the
/// right and towards the user, spread over 60 either way.
fn degrees((x, y): (f64, f64)) -> (f32, f32) {
    let spread = |v: f64| if v.is_finite() { (v.clamp(-1.0, 1.0) * 60.0) as f32 } else { 0.0 };
    (spread(x), -spread(y))
}

/// Keeps what an event came to for the mouse's samples, the pointer at `place` (window pixels, where
/// it is over the window).
pub fn apply(moves: Moves, place: Option<(f32, f32)>) {
    match moves {
        Moves::Pen { pen, lean, flags } => {
            super::set_mouse_pen(Some((pen, lean)));
            if let Some(at) = place {
                super::keep_fine_mouse_pen_at(at, pen, None);
            }
            super::pen_flags(MOUSE, flags);
        }
        Moves::AsBefore => {}
        Moves::PenLeft => {
            super::mouse_pen_left();
            super::pen_flags(MOUSE, 0);
        }
        Moves::Mouse => {
            super::set_mouse_pen(None);
            super::pen_flags(MOUSE, 0);
        }
    }
}

/// The app's events as the system gives them. Unsafe as the system's calls are.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub mod events {
    use std::cell::{Cell, RefCell};
    use std::ptr::NonNull;

    use block2::RcBlock;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSEvent, NSEventButtonMask, NSEventMask, NSEventSubtype, NSEventType, NSPointingDeviceType};
    use winit::event_loop::EventLoopProxy;

    use super::{Event, MacPen, Middle, Moves, Said};

    /// The middle button's number in a mouse event, and among the mouse's buttons pressed now.
    const MIDDLE: isize = 2;
    const MIDDLE_PRESSED: usize = 1 << 2;
    /// The tablets named in the log at most.
    const NAMED: usize = 8;

    /// Starts reading the pens, `wake` waking the app as one leaves its tablet (its hover ends).
    pub fn watch(wake: EventLoopProxy<()>) {
        let mask = NSEventMask::LeftMouseDown
            | NSEventMask::LeftMouseUp
            | NSEventMask::LeftMouseDragged
            | NSEventMask::RightMouseDown
            | NSEventMask::RightMouseUp
            | NSEventMask::RightMouseDragged
            | NSEventMask::OtherMouseDown
            | NSEventMask::OtherMouseUp
            | NSEventMask::OtherMouseDragged
            | NSEventMask::MouseMoved
            | NSEventMask::TabletPoint
            | NSEventMask::TabletProximity;
        let pen = Cell::new(MacPen::NEW);
        let named = RefCell::new(Vec::new());
        let monitor = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            // SAFETY: the system hands the monitor a live event, for as long as it runs
            let e = unsafe { event.as_ref() };
            let mut state = pen.get();
            let read = read(e);
            let moves = state.event(read, || NSEvent::pressedMouseButtons() & MIDDLE_PRESSED != 0);
            super::apply(moves, place(e));
            if matches!(read.said, Said::Near { .. }) {
                name(e, &named);
            }
            if e.r#type() == NSEventType::LeftMouseDown
                && let Some(line) = state.pressed(super::super::mouse_pen().is_some())
            {
                log::info!("{line}");
            }
            pen.set(state);
            if moves == Moves::PenLeft {
                // (the loop closed: the app is ending)
                let _ = wake.send_event(());
            }
            // the event as it came, for winit to take as ever
            event.as_ptr()
        });
        // SAFETY: the monitor gives back the event it was given
        match unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &monitor) } {
            // it watches for as long as the app runs
            Some(watching) => {
                std::mem::forget(watching);
                log::info!("pens read from the system's tablet events");
            }
            None => log::warn!("a tablet's pen isn't read: no monitor of the app's events"),
        }
    }

    /// What `event` says.
    fn read(event: &NSEvent) -> Event {
        let kind = event.r#type();
        // the middle button, as the events of the mouse's other buttons say (a button's number is
        // only asked of them)
        let others = [NSEventType::OtherMouseDown, NSEventType::OtherMouseDragged, NSEventType::OtherMouseUp];
        let middle = if !others.contains(&kind) || event.buttonNumber() != MIDDLE {
            Middle::Other
        } else if kind == NSEventType::OtherMouseDown {
            Middle::Down
        } else if kind == NSEventType::OtherMouseUp {
            Middle::Up
        } else {
            Middle::Held
        };
        // a subtype is only asked of a mouse's event (a tablet's own has none)
        let own = kind == NSEventType::TabletPoint || kind == NSEventType::TabletProximity;
        let subtype = (!own).then(|| event.subtype());
        let said = if kind == NSEventType::TabletProximity || subtype == Some(NSEventSubtype::TabletProximity) {
            if event.isEnteringProximity() {
                let tool = event.pointingDeviceType();
                Said::Near { eraser: tool == NSPointingDeviceType::Eraser, puck: tool == NSPointingDeviceType::Cursor }
            } else {
                Said::Left
            }
        } else if kind == NSEventType::TabletPoint || subtype == Some(NSEventSubtype::TabletPoint) {
            let tilt = event.tilt();
            let side = NSEventButtonMask::PenLowerSide | NSEventButtonMask::PenUpperSide;
            Said::Point {
                pressure: event.pressure(),
                tilt: (tilt.x, tilt.y),
                side: event.buttonMask().intersects(side),
            }
        } else {
            Said::Nothing
        };
        Event { at: event.timestamp(), middle, said }
    }

    /// Where `event` has the pointer in its window, in pixels, as winit gives it.
    fn place(event: &NSEvent) -> Option<(f32, f32)> {
        let window = event.window(MainThreadMarker::new()?)?;
        // (winit's view, whose y goes down from its top)
        let at = window.contentView()?.convertPoint_fromView(event.locationInWindow(), None);
        let scale = window.backingScaleFactor();
        Some(((at.x * scale) as f32, (at.y * scale) as f32))
    }

    /// The tablet and the kind of tool a proximity event says, told in the log the first time each
    /// comes (the numbers of its make and model, not of the pen itself).
    fn name(event: &NSEvent, named: &RefCell<Vec<(usize, usize, usize)>>) {
        let Ok(mut named) = named.try_borrow_mut() else { return };
        let tool = event.pointingDeviceType();
        let this = (event.vendorID(), event.tabletID(), tool.0);
        if named.contains(&this) || named.len() >= NAMED {
            return;
        }
        named.push(this);
        let kind = match tool {
            NSPointingDeviceType::Pen => "a pen",
            NSPointingDeviceType::Eraser => "a pen's eraser end",
            NSPointingDeviceType::Cursor => "a tablet's mouse",
            _ => "a tool of a kind not said",
        };
        log::info!("pen: {kind} near a tablet (vendor {:#06x}, model {:#06x})", this.0, this.1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pen;
    use crate::ui::mouse_event;
    use tooncraft_core::{Phase, PointerKind};

    fn point(at: f64, pressure: f32) -> Event {
        Event { at, middle: Middle::Other, said: Said::Point { pressure, tilt: (0.0, 0.0), side: false } }
    }

    fn said(at: f64, said: Said) -> Event {
        Event { at, middle: Middle::Other, said }
    }

    const PEN_NEAR: Said = Said::Near { eraser: false, puck: false };

    /// The events' pen as it reaches the canvas: each event kept as the monitor keeps it, with the
    /// pointer at `x`.
    fn came(state: &mut MacPen, event: Event, x: f32) -> Moves {
        let moves = state.event(event, || false);
        apply(moves, Some((x, 20.0)));
        moves
    }

    /// (#121) A pen's stroke on a Mac reaches the canvas as a pen's, each sample at the pressure of
    /// its own event though all are taken at the next frame.
    #[test]
    fn a_mac_pens_stroke_carries_its_pressure_and_lean_to_the_canvas() {
        let _one = pen::tests::mouse_pointer_tests();
        let mut p = MacPen::NEW;
        came(&mut p, said(1.0, PEN_NEAR), 10.0);
        let events = [(10.0, 0.1), (11.0, 0.4), (12.5, 0.8), (14.0, 0.3)];
        for (k, (x, pressure)) in events.into_iter().enumerate() {
            let said = Said::Point { pressure, tilt: (0.5, 0.0), side: false };
            came(&mut p, Event { at: 1.0 + k as f64 * 0.005, middle: Middle::Other, said }, x);
        }
        for (x, pressure) in events {
            let e = mouse_event(Phase::Move, (x, 20.0), 0.0);
            assert_eq!((e.kind, e.pressure, e.x), (PointerKind::Pen, pressure, x));
            // half tilted to the right: 30 degrees from upright, a quarter turn clockwise from up
            assert!((e.tilt - 30f32.to_radians()).abs() < 1e-4, "{}", e.tilt);
            assert!((e.orientation - std::f32::consts::FRAC_PI_2).abs() < 1e-4, "{}", e.orientation);
        }
    }

    /// The press may come before the first tablet point, or without one: it presses the least, not
    /// fully (a blot, or a start at the brush's full width).
    #[test]
    fn a_press_before_the_first_pressure_starts_a_stroke_thin() {
        let _one = pen::tests::mouse_pointer_tests();
        let mut p = MacPen::NEW;
        came(&mut p, said(1.0, PEN_NEAR), 10.0);
        came(&mut p, said(1.01, Said::Nothing), 10.0);
        let down = mouse_event(Phase::Down, (10.0, 20.0), 0.0);
        assert_eq!(down.kind, PointerKind::Pen);
        assert!(down.pressure > 0.0 && down.pressure < 0.01, "{}", down.pressure);
        // nor does a point with no pressure at all press fully
        came(&mut p, point(1.02, 0.0), 11.0);
        assert!(mouse_event(Phase::Down, (11.0, 20.0), 0.0).pressure < 0.01);
        // pressing, then a lift its driver sends with no point: still the pen's, as last read
        came(&mut p, point(1.03, 0.4), 12.0);
        assert_eq!(came(&mut p, said(1.04, Said::Nothing), 12.0), Moves::AsBefore);
        let up = mouse_event(Phase::Up, (12.0, 20.0), 0.0);
        assert_eq!((up.kind, up.pressure), (PointerKind::Pen, 0.4));
    }

    /// A pen flicked off its tablet is gone before its last moves and its lift are taken: they are
    /// the pen's all the same, at their own pressures, and end the stroke without a blot.
    #[test]
    fn a_stroke_flicked_off_the_tablet_ends_as_the_pens() {
        let _one = pen::tests::mouse_pointer_tests();
        let mut p = MacPen::NEW;
        for (at, x, pressure) in [(1.0, 10.0, 0.6), (1.005, 14.0, 0.2), (1.01, 18.0, 0.0)] {
            came(&mut p, point(at, pressure), x);
        }
        assert_eq!(came(&mut p, said(1.012, Said::Left), 19.0), Moves::PenLeft);
        assert_eq!(pen::mouse_pen(), None);
        let at = |phase, x| {
            let e = mouse_event(phase, (x, 20.0), 0.0);
            (e.kind, e.pressure)
        };
        assert_eq!(at(Phase::Move, 14.0), (PointerKind::Pen, 0.2));
        assert_eq!(at(Phase::Up, 18.0), (PointerKind::Pen, 1.0 / 1024.0));
        // the mouse taken up: at once the mouse, however soon after
        assert_eq!(came(&mut p, said(1.02, Said::Nothing), 18.0), Moves::Mouse);
        assert_eq!(at(Phase::Down, 18.0), (PointerKind::Mouse, 1.0));
    }

    /// A mouse's or a trackpad's events (a Force Touch one's clicks have a pressure) hold no tablet
    /// point, and are never a pen's; nor are those of a tablet's own mouse.
    #[test]
    fn a_mouse_or_a_trackpad_is_no_pen() {
        let _one = pen::tests::mouse_pointer_tests();
        let mut p = MacPen::NEW;
        assert_eq!(came(&mut p, said(1.0, Said::Nothing), 10.0), Moves::Mouse);
        let down = mouse_event(Phase::Down, (10.0, 20.0), 0.0);
        assert_eq!((down.kind, down.pressure), (PointerKind::Mouse, 1.0));
        // a pen left lying on its tablet, not heard of for a while: the mouse beside it is a mouse
        came(&mut p, point(2.0, 0.3), 10.0);
        assert_eq!(came(&mut p, said(2.1, Said::Nothing), 11.0), Moves::AsBefore);
        assert_eq!(came(&mut p, said(2.5, Said::Nothing), 12.0), Moves::Mouse);
        assert_eq!(mouse_event(Phase::Down, (12.0, 20.0), 0.0).kind, PointerKind::Mouse);
        // the tablet's own mouse
        assert_eq!(came(&mut p, said(3.0, Said::Near { eraser: false, puck: true }), 12.0), Moves::Mouse);
        assert_eq!(came(&mut p, point(3.01, 0.0), 12.0), Moves::Mouse);
        assert_eq!(mouse_event(Phase::Down, (12.0, 20.0), 0.0).pressure, 1.0);
        // it left, a pen came: a pen again
        came(&mut p, said(4.0, Said::Left), 12.0);
        came(&mut p, said(4.1, PEN_NEAR), 12.0);
        assert!(matches!(came(&mut p, point(4.11, 0.5), 12.0), Moves::Pen { .. }));
    }

    #[test]
    fn the_eraser_end_is_the_pens_until_it_leaves() {
        let mut p = MacPen::NEW;
        let eraser = |m| matches!(m, Moves::Pen { pen: MousePen { eraser: true, .. }, .. });
        assert!(eraser(p.event(said(1.0, Said::Near { eraser: true, puck: false }), || false)));
        assert!(eraser(p.event(point(1.01, 0.5), || false)));
        p.event(said(1.1, Said::Left), || false);
        assert!(!eraser(p.event(point(1.2, 0.5), || false)));
    }

    /// A tablet without tilt always says upright: its pen gives no lean (as a pen that doesn't say
    /// has it), where one that tilts and stands upright a moment does.
    #[test]
    fn only_a_tablet_that_tilts_gives_a_lean() {
        let _one = pen::tests::mouse_pointer_tests();
        let mut p = MacPen::NEW;
        came(&mut p, point(1.0, 0.5), 10.0);
        assert_eq!(pen::mouse_lean(), None);
        let e = mouse_event(Phase::Move, (10.0, 20.0), 0.0);
        assert_eq!((e.tilt, e.orientation), (0.0, tooncraft_core::editor::NO_LEAN));
        let tilted = Said::Point { pressure: 0.5, tilt: (0.0, -0.5), side: false };
        came(&mut p, said(1.1, tilted), 10.0);
        // tilted towards the user, its top leans down the screen
        let (tilt, towards) = pen::mouse_lean().unwrap();
        assert!((tilt - 30f32.to_radians()).abs() < 1e-4 && (towards - std::f32::consts::PI).abs() < 1e-4);
        came(&mut p, point(1.2, 0.5), 10.0);
        assert_eq!(pen::mouse_lean().map(|l| l.0), Some(0.0));
        // full tilt right and up the tablet (away from the user); past full is full
        assert_eq!(degrees((1.0, 1.0)), (60.0, -60.0));
        assert_eq!(degrees((-0.5, -2.0)), (-30.0, 60.0));
        assert_eq!(degrees((f64::NAN, 0.0)).0, 0.0);
    }

    /// A side button its driver gives as the middle button moves the canvas, as the mouse's does,
    /// and is no press of the pen's button; given as the right button, or as no click, it is.
    #[test]
    fn a_side_button_given_as_the_middle_button_is_no_pen_button() {
        let mut p = MacPen::NEW;
        let mut at = 0.0;
        let mut flags = |middle, side, pressed: bool| {
            at += 0.01;
            let said = Said::Point { pressure: 0.0, tilt: (0.0, 0.0), side };
            match p.event(Event { at, middle, said }, || pressed) {
                Moves::Pen { flags, .. } => flags,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(flags(Middle::Other, true, false), FLAG_BARREL);
        assert_eq!(flags(Middle::Other, false, false), 0);
        // its press, its drags, a point of its own between them and its release: never the pen's
        for middle in [Middle::Down, Middle::Held, Middle::Other, Middle::Held, Middle::Up] {
            assert_eq!(flags(middle, true, false), 0, "{middle:?}");
        }
        assert_eq!(flags(Middle::Other, true, false), FLAG_BARREL);
        // a point that comes just before its middle click: the system already has it down
        assert_eq!(flags(Middle::Other, true, true), 0);
        // the mouse's own middle button, no side button held
        assert_eq!(flags(Middle::Down, false, true), 0);
        assert_eq!(flags(Middle::Up, false, false), 0);
    }

    /// A side button held as the pen leaves counts again the next time it is pressed.
    #[test]
    fn a_side_button_is_let_go_as_the_pen_leaves() {
        let _one = pen::tests::mouse_pointer_tests();
        let side = Said::Point { pressure: 0.0, tilt: (0.0, 0.0), side: true };
        let mut p = MacPen::NEW;
        pen::pen_flags(MOUSE, 0);
        let _ = pen::take_button_presses();
        came(&mut p, said(1.0, side), 10.0);
        came(&mut p, said(1.01, side), 10.0);
        came(&mut p, said(1.02, Said::Left), 10.0);
        came(&mut p, said(2.0, side), 10.0);
        assert_eq!(pen::take_button_presses(), 2);
        came(&mut p, said(3.0, Said::Left), 10.0);
    }

    #[test]
    fn the_log_says_once_how_the_pens_and_the_mouses_strokes_come() {
        let mut p = MacPen::NEW;
        assert!(p.pressed(false).is_some_and(|l| l.contains("the mouse presses")));
        assert_eq!(p.pressed(false), None);
        p.event(said(1.0, Said::Point { pressure: 0.5, tilt: (0.1, 0.0), side: false }), || false);
        assert!(p.pressed(true).is_some_and(|l| l.contains("pressure and lean")));
        assert_eq!((p.pressed(true), p.pressed(false)), (None, None));
    }
}
