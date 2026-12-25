//! A pen the app reads itself, where winit reads none. On Wayland winit has no tablet protocol,
//! and a compositor that no longer makes a mouse of a pen for the apps without it (KWin from 6.8)
//! gives the app nothing of the pen at all: its tools are read from the tablet protocol on winit's
//! own connection (`wayland`), and what they do is handed to the app as the touches a pen makes on
//! Windows (a touch with a pressure while it draws; a touch moving that never started while it
//! hovers), with its lean beside them. Under X11 (XWayland too) winit gives a tablet's pen as the
//! mouse, without pressure or lean.
//!
//! On a Mac winit gives a tablet's pen as the mouse too: its pressure, lean, eraser end and side
//! buttons are read from the system's tablet events just before winit takes them (`mac`), for the
//! mouse's samples to carry (see [`mouse_pen_at`]).
//!
//! On Windows the system's pointer messages are read as they reach the window (`system`): which
//! pointers are pens, their pressure, lean and lifts. A tablet whose driver has Windows Ink off
//! moves the mouse pointer instead: its pressure, eraser end, lean and buttons are read from the
//! driver's WinTab packets (`wintab`), for the mouse's samples to carry (see [`mouse_pen_at`]).
//! What drivers do oddly with taps and strokes is kept whole by `guard`.

// what reads the protocol is Linux's; the mapping is tested everywhere (WinTab's glue is marked for the others)
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A tablet's pen moving the mouse pointer (WinTab, Windows Ink off; a Mac): its pressure (0..1) and
/// whether its eraser end is the one on the tablet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MousePen {
    pub pressure: f32,
    /// (as the driver says it; the app has no eraser end to switch to)
    #[allow(dead_code)]
    pub eraser: bool,
}

/// The tablet's pen moving the mouse pointer.
struct MouseReadings {
    /// The pen as last read, while it is what moves the pointer.
    pen: Option<MousePen>,
    /// Its lean, if its tablet gives one.
    lean: Option<(f32, f32)>,
    /// Its latest readings, newest last: the mouse's moves come apart from them, and each takes the
    /// reading made where it is, not the latest, which may be ahead of it or behind. They stay once
    /// the pen left the tablet (see [`mouse_pen_left`]), until something else moves the pointer.
    trail: VecDeque<Reading>,
}

impl MouseReadings {
    const NONE: Self = MouseReadings { pen: None, lean: None, trail: VecDeque::new() };
}

#[cfg(not(test))]
static MOUSE_READINGS: Mutex<MouseReadings> = Mutex::new(MouseReadings::NONE);
#[cfg(test)]
thread_local! {
    /// (a test's own: the pen of one test made the mouse of the tests beside it a pen's)
    static MOUSE_READINGS: Mutex<MouseReadings> = const { Mutex::new(MouseReadings::NONE) };
}

/// Does `what` with the readings of the pen moving the mouse pointer.
fn with_mouse<R>(what: impl FnOnce(&mut MouseReadings) -> R) -> Option<R> {
    #[cfg(not(test))]
    return MOUSE_READINGS.lock().ok().map(|mut m| what(&mut m));
    #[cfg(test)]
    MOUSE_READINGS.with(|m| m.lock().ok().map(|mut m| what(&mut m)))
}

/// The barrel turn of the pen moving the mouse pointer.
#[cfg_attr(not(windows), allow(dead_code))]
static MOUSE_ROLL: Mutex<Option<f32>> = Mutex::new(None);

/// A reading of the pen moving the mouse pointer: where it put the pointer (window pixels), and
/// where the pen itself was, finer than the pointer's whole pixels, if its tablet says.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Reading {
    pointer: (f32, f32),
    pen: MousePen,
    fine: Option<(f32, f32)>,
}

/// How many readings the trail keeps: more than come in while a slow frame is drawn.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
const TRAIL: usize = 64;

/// The mouse pointer's id among the pointers whose flags are kept.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub const MOUSE: u64 = u64::MAX;

/// A pen's flags: its barrel button held; its second barrel button (a flag of our own: Windows's
/// pen flags have one barrel button).
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
const FLAG_BARREL: u32 = 0x1;
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
const FLAG_SECOND_BARREL: u32 = 0x100;

/// Each pointer's last flags, and how many times a barrel button went down since the app last
/// asked.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
static FLAGS: Mutex<Option<HashMap<u64, u32>>> = Mutex::new(None);
static PRESSES: AtomicUsize = AtomicUsize::new(0);

/// The tablet pen moving the mouse pointer, if one is (none: a mouse, or a system that gives the
/// pen as a pen).
pub fn mouse_pen() -> Option<MousePen> {
    with_mouse(|m| m.pen).flatten()
}

/// The tablet pen moving the mouse pointer, as it was read with the pointer at `at` (window
/// pixels) if it was lately, else as last read; none while it isn't a pen that moves it. A pen just
/// gone from its tablet still made the moves and the lift that wait for the frame: they are its own,
/// not a mouse's pressing fully (a blot at the stroke's end).
pub fn mouse_pen_at(at: (f32, f32)) -> Option<MousePen> {
    with_mouse(|m| {
        let latest = m.pen.or_else(|| m.trail.back().map(|r| r.pen))?;
        Some(reading_at(&m.trail, at).map_or(latest, |r| r.pen))
    })
    .flatten()
}

/// Where the tablet pen moving the mouse pointer was (window pixels, finer than the pointer's
/// whole ones), as read with the pointer at `at` lately; none if it wasn't, or its tablet doesn't
/// say.
pub fn mouse_pen_fine_at(at: (f32, f32)) -> Option<(f32, f32)> {
    with_mouse(|m| reading_at(&m.trail, at)?.fine).flatten()
}

/// The lean of the tablet pen moving the mouse pointer, if its tablet gives one.
pub fn mouse_lean() -> Option<(f32, f32)> {
    with_mouse(|m| m.lean).flatten()
}

/// The latest reading in `trail` made with the pointer at `at`.
fn reading_at(trail: &VecDeque<Reading>, at: (f32, f32)) -> Option<Reading> {
    let near = |p: (f32, f32)| (p.0 - at.0).abs() < 1e-3 && (p.1 - at.1).abs() < 1e-3;
    trail.iter().rev().find(|r| near(r.pointer)).copied()
}

/// The pen moving the mouse pointer was read with the pointer at `at`, itself at `fine` (window
/// pixels, finer than whole ones) if its tablet says.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
fn keep_fine_mouse_pen_at(at: (f32, f32), pen: MousePen, fine: Option<(f32, f32)>) {
    with_mouse(|m| {
        if m.trail.len() >= TRAIL {
            m.trail.pop_front();
        }
        m.trail.push_back(Reading { pointer: at, pen, fine });
    });
}

/// What moves the mouse pointer now: a tablet's pen with its lean (none: its tablet doesn't say),
/// or (none) something else.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
fn set_mouse_pen(pen: Option<(MousePen, Option<(f32, f32)>)>) {
    with_mouse(|m| {
        m.pen = pen.map(|(p, _)| p);
        m.lean = pen.and_then(|(_, l)| l);
        // another pointer moving it: the pen's readings are past
        if pen.is_none() {
            m.trail.clear();
        }
    });
    if pen.is_none() {
        set_mouse_pen_roll(None);
    }
}

/// The tablet pen moving the mouse pointer left its tablet, and nothing else has moved the pointer
/// yet: its last readings stay for its events not taken yet (see [`mouse_pen_at`]).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn mouse_pen_left() {
    with_mouse(|m| m.pen = None);
}

/// The barrel turn (radians clockwise) of the tablet pen moving the mouse pointer, if its tablet
/// gives one.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
fn set_mouse_pen_roll(roll: Option<f32>) {
    if let Ok(mut r) = MOUSE_ROLL.lock() {
        *r = roll.filter(|_| mouse_pen().is_some());
    }
}

/// Pointer `id`'s pen flags as they now are: a press of either barrel button counted.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
fn pen_flags(id: u64, flags: u32) {
    let Ok(mut all) = FLAGS.lock() else { return };
    let before = all.get_or_insert_with(Default::default).insert(id, flags).unwrap_or(0);
    let pressed = |flag: u32| flags & flag != 0 && before & flag == 0;
    if pressed(FLAG_BARREL) || pressed(FLAG_SECOND_BARREL) {
        PRESSES.fetch_add(1, Ordering::Relaxed);
    }
}

/// How many times a tablet pen's barrel buttons were pressed since the last call (WinTab's, a
/// Mac's).
pub fn take_button_presses() -> usize {
    PRESSES.swap(0, Ordering::Relaxed)
}

/// Where the record of how far the app last got with a tablet driver's WinTab is kept (the app's
/// folder), set before [`watch`].
static RECORD_FOLDER: Mutex<Option<std::path::PathBuf>> = Mutex::new(None);
/// The record's file: "trying" and the app's version while WinTab is started, "made" once it is.
#[cfg_attr(not(windows), allow(dead_code))]
const WINTAB_RECORD: &str = "wintab.txt";

pub fn set_record_folder(folder: std::path::PathBuf) {
    if let Ok(mut f) = RECORD_FOLDER.lock() {
        *f = Some(folder);
    }
}

/// Whether the record (`saved`) says this version (`version`) was starting a driver's WinTab when
/// the app last went: the driver took it down, so WinTab stays off.
#[cfg_attr(not(windows), allow(dead_code))]
fn wintab_off(saved: &str, version: &str) -> bool {
    saved.trim() == format!("trying {version}")
}

/// A tablet driver's WinTab is about to be started: whether it is to be. Not if the run before
/// died in it with this version (the record saying "trying"): it stays off then, with a line in the
/// log. Else the record says "trying" until [`wintab_made`].
#[cfg_attr(not(windows), allow(dead_code))]
fn wintab_trying() -> bool {
    let version = env!("TOONCRAFT_VERSION");
    let path = RECORD_FOLDER.lock().ok().and_then(|f| f.clone()).map(|f| f.join(WINTAB_RECORD));
    let saved = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    if wintab_off(&saved, version) {
        log::warn!(
            "WinTab off: the tablet's driver took the app down as this version last started it, so the pen comes \
             through Windows Ink or as the mouse (deleting {WINTAB_RECORD} in the app's folder tries WinTab again)"
        );
        return false;
    }
    if let Some(p) = &path
        && let Err(e) = std::fs::write(p, format!("trying {version}"))
    {
        log::warn!("WinTab: its record couldn't be kept: {}", e.kind());
    }
    true
}

/// WinTab is started (or there is none to start): the record says "made".
#[cfg_attr(not(windows), allow(dead_code))]
fn wintab_made() {
    let path = RECORD_FOLDER.lock().ok().and_then(|f| f.clone()).map(|f| f.join(WINTAB_RECORD));
    if let Some(p) = path
        && let Err(e) = std::fs::write(p, format!("made {}", env!("TOONCRAFT_VERSION")))
    {
        log::warn!("WinTab: its record couldn't be kept: {}", e.kind());
    }
}

/// The ids of the pens read here: apart from the system's touches (which count up from small
/// numbers) and the mouse.
const FIRST_ID: u64 = 0x5045_4E00_0000;
const LAST_ID: u64 = FIRST_ID + 0xFFFF_FFFF;

/// The barrel's buttons (linux/input-event-codes.h: BTN_STYLUS, BTN_STYLUS2, BTN_STYLUS3).
const BARREL_BUTTONS: [u32; 3] = [0x14b, 0x14c, 0x149];

/// Whether touch `id` is a pen read here: its lean comes with its samples, not from winit.
pub fn reads(id: u64) -> bool {
    (FIRST_ID..=LAST_ID).contains(&id)
}

/// One event of a tablet tool's, as the protocol gives them: each group of them ends with a
/// frame, and what they did together is handed on then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ToolEvent {
    /// The tool says it gives a pressure (one that doesn't, a tablet's mouse, presses fully).
    GivesPressure,
    /// Came into the tablet's range over a surface: the window's (true) or another.
    ProximityIn {
        on_window: bool,
    },
    ProximityOut,
    /// The tip touched the tablet, or left it.
    Down,
    Up,
    /// Where it is on the surface, logical pixels.
    Motion {
        x: f64,
        y: f64,
    },
    /// 0..65535.
    Pressure(u32),
    /// Degrees towards the right and towards the user (each -90..90).
    Tilt {
        x: f64,
        y: f64,
    },
    Button {
        button: u32,
        pressed: bool,
    },
    /// The end of a group.
    Frame,
    /// The tool is gone (its tablet unplugged).
    Removed,
}

/// What a pen did, for the app: where it is in the window (logical pixels), its pressure (0..1),
/// and its lean (its tilt from upright and the way its top leans, clockwise from up, radians;
/// none from a pen that doesn't say).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PenSample {
    pub id: u64,
    pub phase: PenPhase,
    pub x: f64,
    pub y: f64,
    pub pressure: f32,
    pub lean: Option<(f32, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PenPhase {
    /// Over the window, its tip up.
    Hover,
    Down,
    Move,
    Up,
    /// Out of the tablet's range, or off the window.
    Gone,
    /// A barrel button pressed (it stands in for a double tap on the pen).
    Button,
}

/// A tool as its events build up between frames.
#[derive(Default)]
struct Tool {
    id: u64,
    /// In range over the window, and leaving it in this group.
    over: bool,
    leaving: bool,
    at: (f64, f64),
    gives_pressure: bool,
    pressure: f32,
    tilt: Option<(f64, f64)>,
    /// The tip on the tablet; whether it came down in this group (a tap down and up in one group
    /// still draws); whether the app was told it is down.
    tip: bool,
    landed: bool,
    told_tip: bool,
    /// The barrel buttons held, and those pressed in this group.
    held: Vec<u32>,
    presses: u32,
    /// Named in the log (as it first landed).
    named: bool,
}

/// The tablet tools by the protocol's key for each (an object id; a number in tests).
pub struct Tools<K> {
    tools: HashMap<K, Tool>,
    next_id: u64,
}

impl<K: Eq + Hash + Clone> Default for Tools<K> {
    fn default() -> Self {
        Tools { tools: HashMap::new(), next_id: FIRST_ID }
    }
}

impl<K: Eq + Hash + Clone> Tools<K> {
    /// Tool `key` said `event`: what it did, at the end of a group (or as it went).
    pub fn event(&mut self, key: &K, event: ToolEvent) -> Vec<PenSample> {
        if !self.tools.contains_key(key) {
            let id = self.next_id;
            self.next_id = if id >= LAST_ID { FIRST_ID } else { id + 1 };
            self.tools.insert(key.clone(), Tool { id, ..Tool::default() });
        }
        let Some(t) = self.tools.get_mut(key) else { return Vec::new() };
        match event {
            ToolEvent::GivesPressure => t.gives_pressure = true,
            ToolEvent::ProximityIn { on_window } => {
                t.over = on_window;
                t.leaving = false;
            }
            ToolEvent::ProximityOut => t.leaving = t.over,
            ToolEvent::Down => {
                t.tip = true;
                t.landed = true;
            }
            ToolEvent::Up => t.tip = false,
            ToolEvent::Motion { x, y } => t.at = (x, y),
            ToolEvent::Pressure(p) => {
                t.gives_pressure = true;
                t.pressure = pressure_of(p);
            }
            ToolEvent::Tilt { x, y } => t.tilt = Some((x, y)),
            ToolEvent::Button { button, pressed } if BARREL_BUTTONS.contains(&button) => {
                let was = t.held.contains(&button);
                t.held.retain(|b| *b != button);
                if pressed {
                    t.held.push(button);
                    if !was {
                        t.presses += 1;
                    }
                }
            }
            ToolEvent::Button { .. } => {}
            ToolEvent::Frame => return frame(t),
            ToolEvent::Removed => {
                // unplugged over the window: its stroke ends and it goes
                t.leaving = t.over;
                let out = frame(t);
                self.tools.remove(key);
                return out;
            }
        }
        Vec::new()
    }
}

/// What tool `t` did in the group just ended.
fn frame(t: &mut Tool) -> Vec<PenSample> {
    let presses = std::mem::take(&mut t.presses);
    let landed = std::mem::take(&mut t.landed);
    if !t.over && !t.leaving {
        return Vec::new();
    }
    let pressure = if t.gives_pressure { t.pressure } else { 1.0 };
    let lean = t.tilt.map(|(x, y)| lean_of(x as f32, y as f32));
    let sample = |phase| PenSample { id: t.id, phase, x: t.at.0, y: t.at.1, pressure, lean };
    let mut out = Vec::new();
    let down = t.tip && !t.leaving;
    // its first landing: what it gives, in the log
    if (down || landed) && !std::mem::replace(&mut t.named, true) {
        let pressure = if t.gives_pressure { "pressure" } else { "no pressure" };
        let lean = if t.tilt.is_some() { "lean" } else { "no lean" };
        log::info!("pen: a tool lands ({pressure}, {lean}), read through Wayland's tablet protocol");
    }
    match (down, t.told_tip) {
        (true, false) => out.push(sample(PenPhase::Down)),
        (true, true) => out.push(sample(PenPhase::Move)),
        (false, true) => out.push(sample(PenPhase::Up)),
        (false, false) if landed => {
            out.push(sample(PenPhase::Down));
            out.push(sample(PenPhase::Up));
        }
        (false, false) if !t.leaving => out.push(sample(PenPhase::Hover)),
        (false, false) => {}
    }
    for _ in 0..presses {
        out.push(sample(PenPhase::Button));
    }
    t.told_tip = down;
    if t.leaving {
        out.push(sample(PenPhase::Gone));
        t.over = false;
        t.leaving = false;
        t.tip = false;
    }
    out
}

/// A pressure as the protocol gives it (0..65535) as 0..1.
pub fn pressure_of(raw: u32) -> f32 {
    raw.min(65535) as f32 / 65535.0
}

/// The lean of a pen tilted `tilt_x` degrees towards the right and `tilt_y` towards the user
/// (each -90..90): its angle from upright, and the way its top leans, clockwise from up.
pub fn lean_of(tilt_x: f32, tilt_y: f32) -> (f32, f32) {
    // short of flat, where the tangent runs off
    let tangent = |degrees: f32| degrees.clamp(-89.9, 89.9).to_radians().tan();
    let (x, y) = (tangent(tilt_x), tangent(tilt_y));
    (x.hypot(y).atan(), x.atan2(-y).rem_euclid(std::f32::consts::TAU))
}

/// The window event winit would make of `sample` (as a pen gives it on Windows), for a window at
/// `scale` physical pixels a logical one; none for a button.
pub fn window_event(sample: &PenSample, scale: f64) -> Option<winit::event::WindowEvent> {
    use winit::dpi::PhysicalPosition;
    use winit::event::{DeviceId, Force, Touch, TouchPhase, WindowEvent};
    let device_id = DeviceId::dummy();
    let location = PhysicalPosition::new(sample.x * scale, sample.y * scale);
    let pressed = Some(Force::Normalized(f64::from(sample.pressure)));
    let touch = |phase, force| WindowEvent::Touch(Touch { device_id, phase, location, force, id: sample.id });
    Some(match sample.phase {
        // a hovering pen: a touch moving that never started, no pressure
        PenPhase::Hover => touch(TouchPhase::Moved, None),
        PenPhase::Down => touch(TouchPhase::Started, pressed),
        PenPhase::Move => touch(TouchPhase::Moved, pressed),
        PenPhase::Up => touch(TouchPhase::Ended, pressed),
        PenPhase::Gone => WindowEvent::CursorLeft { device_id },
        PenPhase::Button => return None,
    })
}

/// Starts reading the pens on Wayland, and on Windows the system's pointer messages (which
/// pointers are pens, their pressure, lean and lifts), on a Mac its tablet events, `wake` waking
/// the app for what they do (see [`take_samples`], [`take_lifted`]).
pub fn watch(window: &winit::window::Window, wake: winit::event_loop::EventLoopProxy<()>) {
    #[cfg(target_os = "linux")]
    wayland::watch(window, wake);
    #[cfg(windows)]
    system::watch(window, wake);
    #[cfg(target_os = "macos")]
    {
        // (the app's events, not one window's)
        let _ = window;
        mac::events::watch(wake);
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    let _ = (window, wake);
}

/// Whether touch `id` is a pen: one read here (Wayland), or one the system says is (Windows), even
/// as it lands with no pressure (which winit gives as a touch with no force, as a finger's).
pub fn is_pen(id: u64) -> bool {
    #[cfg(windows)]
    if system::pointer(id).is_some_and(|p| p.pen) {
        return true;
    }
    reads(id)
}

/// Whether touch `id` is a finger, as the system says (Windows): a touch screen's fingers may have
/// a pressure, and aren't pens for it.
pub fn is_finger(id: u64) -> bool {
    #[cfg(windows)]
    if system::pointer(id).is_some_and(|p| !p.pen) {
        return true;
    }
    let _ = id;
    false
}

/// Whether touch `id`, pressing with a pressure or none (`pressed`), is a pen's: one the system or
/// this app says is a pen, even with none; else one with a pressure, but not a finger the system
/// says is one (a touch screen's fingers may have a pressure, and move and turn the canvas all the
/// same).
pub fn touch_is_pen(id: u64, pressed: bool) -> bool {
    is_pen(id) || (pressed && !is_finger(id))
}

/// Notes touches `ids` as a touch screen's fingers, as the system tells them (Windows).
#[cfg(all(windows, test))]
pub fn note_fingers(ids: impl IntoIterator<Item = u64>) {
    system::note_fingers(ids);
}

/// Whether pen `id` touches, as the system last said (Windows); none where it says nothing.
pub fn contact(id: u64) -> Option<bool> {
    #[cfg(windows)]
    if let Some(p) = system::pointer(id).filter(|p| p.pen) {
        return p.contact;
    }
    let _ = id;
    None
}

/// When the tip of the tablet's pen moving the mouse pointer last touched and last went up, as
/// its driver's WinTab packets say (Windows, Windows Ink off); none of either where nothing says.
pub fn mouse_tip() -> (Option<std::time::Instant>, Option<std::time::Instant>) {
    #[cfg(windows)]
    {
        wintab::tip()
    }
    #[cfg(not(windows))]
    {
        (None, None)
    }
}

/// The system's own reading of pen `id`: its pressure (0..1, none when it gives none) and lean.
pub fn reading(id: u64) -> (Option<f32>, Option<(f32, f32)>) {
    #[cfg(windows)]
    if let Some(p) = system::pointer(id).filter(|p| p.pen) {
        return (p.pressure, p.lean);
    }
    let _ = id;
    (None, None)
}

/// The pens the system lifted since the last call (Windows), whose touches may not have ended, and
/// when.
pub fn take_lifted() -> Vec<(u64, std::time::Instant)> {
    #[cfg(windows)]
    {
        system::take_lifted()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Stops reading the pens, before winit closes the connection they are read on.
pub fn stop() {
    #[cfg(target_os = "linux")]
    wayland::stop();
}

/// What the pens read here did since the last call.
pub fn take_samples() -> Vec<PenSample> {
    #[cfg(target_os = "linux")]
    {
        wayland::take_samples()
    }
    #[cfg(not(target_os = "linux"))]
    {
        Vec::new()
    }
}

/// The cursor the interface wants, shown for a pen over the window as for the mouse.
pub fn set_cursor(icon: egui::CursorIcon) {
    #[cfg(target_os = "linux")]
    wayland::set_cursor(icon);
    #[cfg(not(target_os = "linux"))]
    let _ = icon;
}

pub mod guard;
pub(crate) mod mac;
#[cfg(windows)]
mod system;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(windows)]
#[allow(unsafe_code)]
mod wintab;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The tests of what moves the mouse pointer, one at a time: it is the app's, not a test's.
    pub(crate) fn mouse_pointer_tests() -> std::sync::MutexGuard<'static, ()> {
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[test]
    fn a_tablets_pen_moving_the_mouse_carries_its_reading_where_it_was_made_and_its_presses() {
        let _one = mouse_pointer_tests();
        set_mouse_pen(None);
        assert_eq!(mouse_pen_at((10.0, 10.0)), None);
        let pen = |pressure| MousePen { pressure, eraser: false };
        set_mouse_pen(Some((pen(0.4), Some((0.3, 1.0)))));
        keep_fine_mouse_pen_at((10.0, 10.0), pen(0.2), Some((10.25, 9.75)));
        keep_fine_mouse_pen_at((11.0, 10.0), pen(0.6), None);
        // each move takes the reading made where it was, else the latest
        assert_eq!(mouse_pen_at((10.0, 10.0)), Some(pen(0.2)));
        assert_eq!(mouse_pen_at((11.0, 10.0)), Some(pen(0.6)));
        assert_eq!(mouse_pen_at((50.0, 50.0)), Some(pen(0.4)));
        assert_eq!(mouse_pen_fine_at((10.0, 10.0)), Some((10.25, 9.75)));
        assert_eq!(mouse_lean(), Some((0.3, 1.0)));
        // a barrel button pressed twice, held between: two presses
        let _ = take_button_presses();
        pen_flags(MOUSE, FLAG_BARREL);
        pen_flags(MOUSE, FLAG_BARREL);
        pen_flags(MOUSE, 0);
        pen_flags(MOUSE, FLAG_SECOND_BARREL);
        assert_eq!(take_button_presses(), 2);
        // gone from its tablet: its moves and its lift still waiting for the frame are its own
        mouse_pen_left();
        assert_eq!(mouse_pen(), None);
        assert_eq!(mouse_pen_at((10.0, 10.0)), Some(pen(0.2)));
        assert_eq!(mouse_pen_at((50.0, 50.0)), Some(pen(0.6)), "as last read, not pressing fully");
        assert_eq!(mouse_lean(), Some((0.3, 1.0)));
        // the mouse again: nothing of the pen
        set_mouse_pen(None);
        pen_flags(MOUSE, 0);
        assert_eq!((mouse_pen_at((10.0, 10.0)), mouse_lean(), mouse_pen_fine_at((10.0, 10.0))), (None, None, None));
        // the record: off only after this version was left trying
        assert!(wintab_off("trying 1.2", "1.2") && !wintab_off("made 1.2", "1.2") && !wintab_off("trying 1.1", "1.2"));
    }

    /// Feeds `events` of tool 7, then gives what came of them.
    fn run(tools: &mut Tools<u32>, events: &[ToolEvent]) -> Vec<PenSample> {
        events.iter().flat_map(|e| tools.event(&7, *e)).collect()
    }

    fn phases(samples: &[PenSample]) -> Vec<PenPhase> {
        samples.iter().map(|s| s.phase).collect()
    }

    #[test]
    fn a_tools_events_come_out_a_frame_at_a_time_as_hovering_drawing_and_leaving() {
        use ToolEvent as E;
        let mut tools = Tools::default();
        // the tool describes itself, comes in over the window and hovers: nothing until its frame
        let near = [E::GivesPressure, E::ProximityIn { on_window: true }, E::Motion { x: 10.0, y: 20.0 }];
        assert!(run(&mut tools, &near).is_empty());
        let hover = run(&mut tools, &[E::Frame]);
        assert_eq!(phases(&hover), [PenPhase::Hover]);
        assert_eq!((hover[0].x, hover[0].y, hover[0].lean), (10.0, 20.0, None));
        assert!(reads(hover[0].id));
        // down, two moves, up: one sample each frame, however many of its axes the frame changed
        let down = run(&mut tools, &[E::Down, E::Pressure(0), E::Motion { x: 11.0, y: 20.0 }, E::Frame]);
        let moved = run(
            &mut tools,
            &[E::Pressure(65535), E::Tilt { x: 30.0, y: 0.0 }, E::Motion { x: 12.0, y: 21.0 }, E::Frame],
        );
        let pressed = run(&mut tools, &[E::Pressure(32768), E::Frame]);
        let up = run(&mut tools, &[E::Up, E::Pressure(0), E::Frame]);
        assert_eq!(phases(&down), [PenPhase::Down]);
        assert_eq!(phases(&moved), [PenPhase::Move]);
        assert_eq!(phases(&pressed), [PenPhase::Move]);
        assert_eq!(phases(&up), [PenPhase::Up]);
        // pressure 0..65535 as 0..1; the place and tilt held from frame to frame
        assert_eq!((down[0].pressure, moved[0].pressure, up[0].pressure), (0.0, 1.0, 0.0));
        assert!((pressed[0].pressure - 0.5).abs() < 1e-4);
        assert_eq!((pressed[0].x, pressed[0].y), (12.0, 21.0));
        // tilted 30° to the right: 30° from upright, leaning a quarter turn clockwise from up
        let (tilt, towards) = pressed[0].lean.unwrap();
        assert!((tilt - 30f32.to_radians()).abs() < 1e-4 && (towards - std::f32::consts::FRAC_PI_2).abs() < 1e-4);
        // hovering again, then out of range: gone
        assert_eq!(phases(&run(&mut tools, &[E::Motion { x: 5.0, y: 5.0 }, E::Frame])), [PenPhase::Hover]);
        assert_eq!(phases(&run(&mut tools, &[E::ProximityOut, E::Frame])), [PenPhase::Gone]);
        // nothing more from it until it comes back
        assert!(run(&mut tools, &[E::Motion { x: 6.0, y: 6.0 }, E::Frame]).is_empty());
    }

    #[test]
    fn leaving_the_tablets_range_while_drawing_ends_the_stroke_and_a_quick_tap_still_draws() {
        use ToolEvent as E;
        let mut tools = Tools::default();
        run(&mut tools, &[E::ProximityIn { on_window: true }, E::Frame]);
        run(&mut tools, &[E::Down, E::Pressure(40000), E::Frame]);
        let left = run(&mut tools, &[E::ProximityOut, E::Frame]);
        assert_eq!(phases(&left), [PenPhase::Up, PenPhase::Gone]);
        // down and up within one frame: a tap
        run(&mut tools, &[E::ProximityIn { on_window: true }, E::Frame]);
        let tap = run(&mut tools, &[E::Down, E::Pressure(30000), E::Up, E::Frame]);
        assert_eq!(phases(&tap), [PenPhase::Down, PenPhase::Up]);
        // unplugged while drawing: its stroke ends too
        run(&mut tools, &[E::Down, E::Frame]);
        assert_eq!(phases(&run(&mut tools, &[E::Removed])), [PenPhase::Up, PenPhase::Gone]);
    }

    #[test]
    fn a_tool_over_another_surface_says_nothing_and_each_tool_has_its_own_pointer() {
        use ToolEvent as E;
        let mut tools = Tools::default();
        let away = [E::ProximityIn { on_window: false }, E::Motion { x: 1.0, y: 1.0 }, E::Down, E::Frame];
        assert!(run(&mut tools, &away).is_empty());
        let pen = run(&mut tools, &[E::Up, E::ProximityIn { on_window: true }, E::Frame]);
        let eraser =
            [E::ProximityIn { on_window: true }, E::Frame].iter().flat_map(|e| tools.event(&8, *e)).collect::<Vec<_>>();
        assert_ne!(pen[0].id, eraser[0].id);
        assert!(reads(pen[0].id) && reads(eraser[0].id) && !reads(0) && !reads(u64::MAX));
    }

    #[test]
    fn a_tool_without_pressure_presses_fully_and_barrel_buttons_count_once_a_press() {
        use ToolEvent as E;
        let mut tools = Tools::default();
        let down = run(&mut tools, &[E::ProximityIn { on_window: true }, E::Down, E::Frame]);
        assert_eq!(phases(&down), [PenPhase::Down]);
        assert_eq!(down[0].pressure, 1.0);
        // the first barrel button pressed, held through two frames, let go; a button not on the
        // barrel (a pad's) left out
        let press = E::Button { button: 0x14b, pressed: true };
        let pressed = run(&mut tools, &[press, E::Button { button: 0x110, pressed: true }, E::Frame]);
        assert_eq!(phases(&pressed), [PenPhase::Move, PenPhase::Button]);
        assert_eq!(phases(&run(&mut tools, &[press, E::Frame])), [PenPhase::Move]);
        let released = run(&mut tools, &[E::Button { button: 0x14b, pressed: false }, E::Frame]);
        assert_eq!(phases(&released), [PenPhase::Move]);
        let second = run(&mut tools, &[E::Button { button: 0x14c, pressed: true }, E::Frame]);
        assert_eq!(phases(&second), [PenPhase::Move, PenPhase::Button]);
    }

    #[test]
    fn a_tilt_becomes_a_lean_clockwise_from_up() {
        let (tilt, _) = lean_of(0.0, 0.0);
        assert_eq!(tilt, 0.0);
        // towards the user (down the screen) is half a turn; towards the left three quarters
        let (tilt, towards) = lean_of(0.0, 45.0);
        assert!((tilt - 45f32.to_radians()).abs() < 1e-4 && (towards - std::f32::consts::PI).abs() < 1e-4);
        let (_, towards) = lean_of(-20.0, 0.0);
        assert!((towards - 3.0 * std::f32::consts::FRAC_PI_2).abs() < 1e-4);
        // leaning across both: its true lean, more than either; flat stays short of a quarter turn
        let (tilt, towards) = lean_of(40.0, -40.0);
        assert!(tilt > 40f32.to_radians() && tilt < std::f32::consts::FRAC_PI_2);
        assert!((towards - std::f32::consts::FRAC_PI_4).abs() < 1e-4);
        let (tilt, _) = lean_of(90.0, 0.0);
        assert!(tilt < std::f32::consts::FRAC_PI_2 && tilt > 89f32.to_radians());
        assert_eq!(pressure_of(70000), 1.0);
    }

    #[test]
    fn samples_become_the_touches_a_pen_makes_on_windows() {
        use winit::event::{Force, TouchPhase, WindowEvent};
        let at = |phase, pressure| PenSample { id: FIRST_ID, phase, x: 100.0, y: 50.5, pressure, lean: None };
        let touch = |s: PenSample| match window_event(&s, 1.5) {
            Some(WindowEvent::Touch(t)) => (t.phase, t.location.x, t.location.y, t.force, t.id),
            other => panic!("{other:?}"),
        };
        let hover = touch(at(PenPhase::Hover, 0.0));
        assert_eq!(hover, (TouchPhase::Moved, 150.0, 75.75, None, FIRST_ID));
        assert_eq!(touch(at(PenPhase::Down, 0.25)).0, TouchPhase::Started);
        assert_eq!(touch(at(PenPhase::Move, 0.5)).3, Some(Force::Normalized(0.5)));
        assert_eq!(touch(at(PenPhase::Up, 0.0)).0, TouchPhase::Ended);
        assert!(matches!(window_event(&at(PenPhase::Gone, 0.0), 1.0), Some(WindowEvent::CursorLeft { .. })));
        assert!(window_event(&at(PenPhase::Button, 0.0), 1.0).is_none());
    }
}
