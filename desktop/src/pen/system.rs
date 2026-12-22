//! A pen on Windows, read from the system's pointer messages as they reach the window (before
//! winit makes its touches of them): which pointers are pens (winit gives a pen with no pressure
//! as a touch with no force, so a pen landing lightly was taken for a finger), each pen's pressure,
//! lean and buttons, the device it belongs to (named in the log the first time it is heard from),
//! and pens the system lifted. The system's own handling of a pen held still or tapped (a ring
//! growing round it for a right click, ripples, flicks) is turned off: on the canvas a pen held
//! still paints. A tablet whose driver has Windows Ink off reaches the window only as the mouse:
//! its pen is then read through the driver's WinTab (`super::wintab`), which these messages feed.

#![allow(unsafe_code)]

use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Controls::{
    FEEDBACK_PEN_BARRELVISUALIZATION, FEEDBACK_PEN_DOUBLETAP, FEEDBACK_PEN_PRESSANDHOLD, FEEDBACK_PEN_RIGHTTAP,
    FEEDBACK_PEN_TAP, POINTER_DEVICE_INFO, POINTER_DEVICE_TYPE_EXTERNAL_PEN, POINTER_DEVICE_TYPE_INTEGRATED_PEN,
    POINTER_DEVICE_TYPE_TOUCH, POINTER_DEVICE_TYPE_TOUCH_PAD, SetWindowFeedbackSetting,
};
use windows::Win32::UI::Input::Pointer::{
    GetPointerDevice, GetPointerDevices, GetPointerFrameInfo, GetPointerInfo, GetPointerPenInfo, GetPointerType,
    POINTER_INFO, POINTER_PEN_INFO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, GWLP_WNDPROC, GetMessageExtraInfo, POINTER_INPUT_TYPE, PT_PEN, PT_TOUCH, RemovePropW, SetPropW,
    SetWindowLongPtrW, WM_ACTIVATE, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_POINTERDOWN, WM_POINTERUP, WM_POINTERUPDATE, WM_RBUTTONDBLCLK, WM_RBUTTONDOWN, WM_RBUTTONUP, WNDPROC,
};
use windows::core::{PCWSTR, w};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// What a pen's info gives (`penMask`): its pressure (out of 1024) and its tilts.
const PEN_MASK_PRESSURE: u32 = 0x1;
const PEN_MASK_TILT_X: u32 = 0x4;
const PEN_MASK_TILT_Y: u32 = 0x8;
/// A mouse message's buttons held (its `wparam`): the left, right and middle, and the two side ones.
const MOUSE_BUTTONS: usize = 0x0001 | 0x0002 | 0x0010 | 0x0020 | 0x0040;
/// A pointer message's flags (its `wparam`'s high word): touching, and taken back (with its lift).
const POINTER_FLAG_INCONTACT: u32 = 0x4;
const POINTER_FLAG_CANCELED: u32 = 0x8000;

/// The pen gestures a tablet service asks a window for (its property of this name, or its answer
/// to `WM_TABLET_QUERYSYSTEMGESTURESTATUS`): press and hold, the tap and barrel ripples, flicks,
/// all off.
const PEN_SERVICE: PCWSTR = w!("MicrosoftTabletPenServiceProperty");
const WM_TABLET_QUERYSYSTEMGESTURESTATUS: u32 = 0x02CC;
/// A pointer device was added or taken away.
const WM_POINTERDEVICECHANGE: u32 = 0x0238;
const PEN_GESTURES_OFF: usize = 0x0000_0001 | 0x0000_0008 | 0x0000_0010 | 0x0001_0000;

/// winit's procedure for the window, called after ours.
static WINIT: AtomicIsize = AtomicIsize::new(0);

/// What a pointer is, as the system said: a pen with its last pressure (0..1, none when it gives
/// none), lean and whether it touches (a pen above the tablet may still give a little pressure);
/// or a finger.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pointer {
    pub pen: bool,
    pub pressure: Option<f32>,
    pub lean: Option<(f32, f32)>,
    pub contact: Option<bool>,
}

static POINTERS: Mutex<Option<HashMap<u64, Pointer>>> = Mutex::new(None);
/// Pens the system lifted (their pointer's up) and when, for the app to see their touches end.
static LIFTED: Mutex<Vec<(u64, std::time::Instant)>> = Mutex::new(Vec::new());
/// The pen devices named in the log so far; whether a pen came as the system's pointer at all.
static LOGGED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
static INK_PEN: AtomicBool = AtomicBool::new(false);
static MOUSE_TOLD: AtomicBool = AtomicBool::new(false);
/// Wakes the app for a lift seen here.
static WAKE: Mutex<Option<winit::event_loop::EventLoopProxy<()>>> = Mutex::new(None);

/// What the system last said of pointer `id`.
pub fn pointer(id: u64) -> Option<Pointer> {
    POINTERS.lock().ok()?.as_ref()?.get(&id).copied()
}

/// The pens the system lifted since the last call, and when.
pub fn take_lifted() -> Vec<(u64, std::time::Instant)> {
    LIFTED.lock().map(|mut l| std::mem::take(&mut *l)).unwrap_or_default()
}

/// The mouse pressed: the way strokes come told once, a tablet's pen moving the mouse (read through
/// WinTab) or the mouse itself.
fn mouse_pressed() {
    if MOUSE_TOLD.swap(true, Ordering::Relaxed) {
        return;
    }
    match (super::mouse_pen(), INK_PEN.load(Ordering::Relaxed)) {
        (Some(_), _) => {
            log::info!("input: the pen moves the mouse, its pressure read through WinTab (Windows Ink off)")
        }
        (None, false) => log::info!("input: the mouse presses, no pen has come as the system's pointer or WinTab's"),
        (None, true) => log::info!("input: the mouse presses (the pen comes as the system's pointer)"),
    }
}

pub fn watch(window: &winit::window::Window, wake: winit::event_loop::EventLoopProxy<()>) {
    if let Ok(mut w) = WAKE.lock() {
        *w = Some(wake);
    }
    let Ok(handle) = window.window_handle() else { return };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else { return };
    let hwnd = HWND(handle.hwnd.get() as *mut core::ffi::c_void);
    let ours = pointer_messages as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
    // SAFETY: the window is this thread's own and lives as long as the app; winit's procedure,
    // kept, is called for every message after ours
    let winit = unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, ours as usize as isize) };
    WINIT.store(winit, Ordering::Relaxed);
    quiet_pen_gestures(hwnd);
    list_devices();
    // a tablet whose driver has Windows Ink off: its pen read through WinTab
    super::wintab::open(hwnd);
}

/// The system's pointer devices (pens, touch screens, touch pads) as it lists them, each told in
/// the log the first time it is listed: at the start, and again as devices come and go.
fn list_devices() {
    let mut count = 0u32;
    // SAFETY: a count to fill, no devices asked for yet
    if unsafe { GetPointerDevices(&mut count, None) }.is_err() {
        log::info!("pointer devices: the system lists none");
        return;
    }
    let mut devices = vec![POINTER_DEVICE_INFO::default(); count.min(64) as usize];
    let mut room = devices.len() as u32;
    // SAFETY: room for as many devices as said
    if unsafe { GetPointerDevices(&mut room, Some(devices.as_mut_ptr())) }.is_err() {
        return;
    }
    if count == 0 {
        log::info!(
            "pointer devices: none (no pen or touch screen the system knows; a tablet may still move the mouse)"
        );
    }
    for d in devices.iter().take(room as usize) {
        let end = d.productString.iter().position(|c| *c == 0).unwrap_or(d.productString.len());
        let name = String::from_utf16_lossy(d.productString.get(..end).unwrap_or_default());
        let kind = match d.pointerDeviceType {
            t if t == POINTER_DEVICE_TYPE_INTEGRATED_PEN => "a screen's pen",
            t if t == POINTER_DEVICE_TYPE_EXTERNAL_PEN => "a tablet's pen",
            t if t == POINTER_DEVICE_TYPE_TOUCH => "a touch screen",
            t if t == POINTER_DEVICE_TYPE_TOUCH_PAD => "a touch pad",
            _ => "another pointer",
        };
        if LOGGED.lock().is_ok_and(|mut logged| logged.insert(format!("listed {name} {kind}"))) {
            log::info!("pointer device: {name} ({kind}, up to {} contacts)", d.maxActiveContacts);
        }
    }
}

/// The system's press-and-hold ring, tap and barrel ripples and flicks turned off for `hwnd`.
fn quiet_pen_gestures(hwnd: HWND) {
    let off: i32 = 0;
    for feedback in [
        FEEDBACK_PEN_PRESSANDHOLD,
        FEEDBACK_PEN_TAP,
        FEEDBACK_PEN_DOUBLETAP,
        FEEDBACK_PEN_RIGHTTAP,
        FEEDBACK_PEN_BARRELVISUALIZATION,
    ] {
        // SAFETY: the window is this thread's own; the setting is a BOOL as large as said (a system
        // without the setting leaves it as it was)
        let _ = unsafe {
            SetWindowFeedbackSetting(hwnd, feedback, 0, size_of::<i32>() as u32, Some((&raw const off).cast()))
        };
    }
    // SAFETY: the window is this thread's own; the property's value is the flags themselves, taken
    // off again as the window goes
    if let Err(e) = unsafe { SetPropW(hwnd, PEN_SERVICE, Some(HANDLE(PEN_GESTURES_OFF as *mut core::ffi::c_void))) } {
        log::warn!("pen: the system's press and hold stays on: {e}");
    }
}

/// Pen `id`'s device as the system has it, named in the log the first time it is heard from.
fn name_device(id: u32, pressure: bool, lean: bool) {
    let mut pointer = POINTER_INFO::default();
    // SAFETY: `pointer` is an info to fill for this pointer
    if unsafe { GetPointerInfo(id, &mut pointer) }.is_err() {
        return;
    }
    let mut device = POINTER_DEVICE_INFO::default();
    // SAFETY: `device` is an info to fill for the device the system just named
    if unsafe { GetPointerDevice(pointer.sourceDevice, &mut device) }.is_err() {
        return;
    }
    let name = device.productString;
    let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
    let name = String::from_utf16_lossy(name.get(..end).unwrap_or_default());
    if LOGGED.lock().is_ok_and(|mut logged| logged.insert(name.clone())) {
        let kind = if device.pointerDeviceType == POINTER_DEVICE_TYPE_INTEGRATED_PEN {
            "a screen's pen"
        } else {
            "a tablet's pen"
        };
        let pressure = if pressure { "pressure 0..1024" } else { "no pressure" };
        let lean = if lean { "lean" } else { "no lean" };
        log::info!("pen: {name} ({kind}, {pressure}, {lean}), read as the system's pen pointer (Windows Ink)");
    }
}

/// A pointer message: the pointer's kind, a pen's pressure, lean, buttons and contact kept by
/// pointer (and its device named), a pen's lift noted; then the message on to winit.
unsafe extern "system" fn pointer_messages(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_TABLET_QUERYSYSTEMGESTURESTATUS {
        return LRESULT(PEN_GESTURES_OFF as isize);
    }
    // Windows shutting down or logging off: the project is saved first
    if let Some(answer) = crate::session_end::message(hwnd, msg, wparam) {
        return answer;
    }
    // a pointer device plugged in or out: the list told again (the new ones)
    if msg == WM_POINTERDEVICECHANGE {
        list_devices();
    }
    if msg == WM_DESTROY {
        // SAFETY: the property this window was given
        let _ = unsafe { RemovePropW(hwnd, PEN_SERVICE) };
    }
    // the mouse the system makes of a finger: the finger comes as itself (winit's touch), so one
    // finger would press twice
    if from_touch(msg) {
        return LRESULT(0);
    }
    // WinTab's packets: the pen as the mouse, with its pressure (Windows Ink off)
    if super::wintab::message(hwnd, msg, wparam, lparam) {
        return LRESULT(0);
    }
    // the window coming to the front (the low word not WA_INACTIVE) or going back: its WinTab
    // context is seen to once winit and the system have done with it
    if msg == WM_ACTIVATE {
        let result = to_winit(hwnd, msg, wparam, lparam);
        super::wintab::activated(hwnd, wparam.0 & 0xFFFF != 0);
        return result;
    }
    // the mouse's own moving the pointer, or pressing, with no packet from the pen: not the pen
    // (the pointer in the window's pixels, a signed word each in `lparam`)
    if msg == WM_MOUSEMOVE || msg == WM_LBUTTONDOWN {
        super::wintab::mouse_at((i32::from(lparam.0 as u16 as i16), i32::from((lparam.0 >> 16) as u16 as i16)));
    }
    // a tablet's pen moving the mouse pressing, and up again: the mouse with no button held
    match msg {
        WM_LBUTTONDOWN => {
            super::wintab::pressed();
            mouse_pressed();
        }
        WM_MOUSEMOVE | WM_LBUTTONUP if wparam.0 & MOUSE_BUTTONS == 0 => super::wintab::pen_up(hwnd),
        _ => {}
    }
    if msg == WM_POINTERDOWN || msg == WM_POINTERUPDATE || msg == WM_POINTERUP {
        // the pointer's id is the low word of `wparam`, its flags the high
        let id = (wparam.0 & 0xFFFF) as u32;
        let flags = ((wparam.0 >> 16) & 0xFFFF) as u32;
        let mut kind = POINTER_INPUT_TYPE::default();
        // SAFETY: `kind` is a type to fill for this pointer
        let known = unsafe { GetPointerType(id, &mut kind) }.is_ok();
        if known && kind == PT_PEN {
            // the system gives the pen itself (Windows Ink on): WinTab's packets wait
            super::wintab::ink_pen();
            let mut info = POINTER_PEN_INFO::default();
            // SAFETY: `info` is a pen info to fill for this pointer
            let read = unsafe { GetPointerPenInfo(id, &mut info) }.is_ok();
            let pressure =
                (read && info.penMask & PEN_MASK_PRESSURE != 0).then(|| info.pressure.min(1024) as f32 / 1024.0);
            let tilted = read && info.penMask & (PEN_MASK_TILT_X | PEN_MASK_TILT_Y) != 0;
            let lean = tilted.then(|| super::lean_of(info.tiltX as f32, info.tiltY as f32));
            if msg == WM_POINTERDOWN && !INK_PEN.swap(true, Ordering::Relaxed) {
                log::info!("input: the pen's strokes come as the system's pen pointer");
            }
            if msg == WM_POINTERDOWN {
                name_device(id, pressure.is_some(), lean.is_some());
            }
            // touching as the message says: a pen moving above the tablet isn't (its lift is still
            // touching: the stroke's last moves winit hands on from its history come before it)
            let contact = msg == WM_POINTERUP || flags & POINTER_FLAG_INCONTACT != 0;
            let p = Pointer { pen: true, pressure, lean, contact: Some(contact) };
            if let Ok(mut all) = POINTERS.lock() {
                all.get_or_insert_with(HashMap::new).insert(u64::from(id), p);
            }
            if msg == WM_POINTERUP || flags & POINTER_FLAG_CANCELED != 0 {
                if let Ok(mut l) = LIFTED.lock() {
                    l.push((u64::from(id), std::time::Instant::now()));
                }
                if let Some(wake) = WAKE.lock().ok().and_then(|w| w.clone()) {
                    let _ = wake.send_event(());
                }
            }
        } else if known && kind == PT_TOUCH {
            note_fingers(frame_fingers(id));
        }
    }
    to_winit(hwnd, msg, wparam, lparam)
}

/// Whether mouse message `msg` is one the system made of a finger on a touch screen (a pen's are
/// left: a pen moving the mouse draws as the mouse).
fn from_touch(msg: u32) -> bool {
    let mouse = matches!(
        msg,
        WM_MOUSEMOVE
            | WM_LBUTTONDOWN
            | WM_LBUTTONUP
            | WM_LBUTTONDBLCLK
            | WM_RBUTTONDOWN
            | WM_RBUTTONUP
            | WM_RBUTTONDBLCLK
    );
    // SAFETY: no arguments; the extra word of the message being handled
    mouse && touch_marked(unsafe { GetMessageExtraInfo() }.0 as u32)
}

/// Whether a mouse message's extra word (its low 32 bits) is the system's mark of one made of a
/// touch: its signature in the high 24 bits, the touch's bit (a pen's mark lacks it) set.
fn touch_marked(extra: u32) -> bool {
    extra & 0xFFFF_FF80 == 0xFF51_5780
}

/// The touch screen's contacts in pointer `id`'s frame (every finger on it then), `id` among them:
/// winit reads the whole frame from the first message of it and skips the others, so a finger
/// landing beside another may come with no message of its own.
fn frame_fingers(id: u32) -> Vec<u64> {
    let mut ids = vec![u64::from(id)];
    let mut count = 0u32;
    // SAFETY: asks for the frame's count alone
    if unsafe { GetPointerFrameInfo(id, &mut count, None) }.is_err() || count == 0 {
        return ids;
    }
    let mut frame = vec![POINTER_INFO::default(); count.min(256) as usize];
    let mut filled = frame.len() as u32;
    // SAFETY: `frame` holds `filled` pointer infos to fill
    if unsafe { GetPointerFrameInfo(id, &mut filled, Some(frame.as_mut_ptr())) }.is_ok() {
        let touches = frame.iter().take(filled as usize).filter(|p| p.pointerType == PT_TOUCH);
        ids.extend(touches.map(|p| u64::from(p.pointerId)).filter(|p| *p != u64::from(id)));
    }
    ids
}

/// Notes touches `ids` as fingers (a pen's id may come back as a finger's).
pub fn note_fingers(ids: impl IntoIterator<Item = u64>) {
    if let Ok(mut all) = POINTERS.lock() {
        let all = all.get_or_insert_with(HashMap::new);
        for id in ids {
            all.insert(id, Pointer::default());
        }
    }
}

/// The message on to winit's procedure for the window.
fn to_winit(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let winit = WINIT.load(Ordering::Relaxed);
    // SAFETY: the procedure winit set, as SetWindowLongPtrW gave it back, for its own window
    let winit: WNDPROC = unsafe { std::mem::transmute::<isize, WNDPROC>(winit) };
    // SAFETY: winit's procedure, for its window and the message as it came
    unsafe { CallWindowProcW(winit, hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_mouse_the_system_makes_of_a_finger_is_dropped() {
        // a finger's (the touch's bit set, the low bits its number), a pen's, the mouse's own
        assert!(touch_marked(0xFF51_5780));
        assert!(touch_marked(0xFF51_5781));
        assert!(!touch_marked(0xFF51_5700));
        assert!(!touch_marked(0));
        assert!(!touch_marked(0x1234_5680));
        // the extra word as the system gives it, widened with its sign
        assert!(touch_marked(LPARAM(0xFF51_5780u32 as i32 as isize).0 as u32));
        // only mouse messages are looked at
        assert!(!from_touch(WM_POINTERDOWN));
    }
}
