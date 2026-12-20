//! What the render thread (Android) does while what the canvas shows hasn't changed: waits to be
//! told of a change, or draws again for what comes or moves on its own: pictures unpacked or
//! symbols' frames drawn ahead as they come, vector layers' sharp pictures while they are drawn
//! and sent, and the selection's hatching as it drifts, no oftener than it moves half a pixel.
//! Every frame drawn while nothing changes keeps the device's GPU awake: [`idle`] is what counts
//! them.

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use std::time::Duration;

use crate::State;

/// What the render thread does next while what the canvas shows hasn't changed.
#[derive(Clone, Copy, Debug, PartialEq)]
// (the cause is read by the tests' frame counter)
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) enum Idle {
    /// Draws a frame after waiting this long (sooner when told of a change), for `Cause`.
    Draw(Duration, Cause),
    /// Looks again after this long, drawing nothing.
    Look(Duration),
    /// Waits this long to be told of a change, drawing nothing.
    Wait(Duration),
}

/// Why a frame is drawn though nothing changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cause {
    /// Pictures being unpacked, or one came (drawn clear in its place until then).
    Unpacked,
    /// The picture behind an open symbol, or symbols' frames drawn ahead, came.
    Symbols,
    /// The selection's hatching drifted.
    Hatching,
    /// Vector layers' sharp pictures being drawn or sent.
    Sharp,
}

/// How often pictures being unpacked, symbols' frames owed and the picture behind an open symbol
/// are looked for.
const COMING: Duration = Duration::from_millis(16);
/// How often frames come while vector layers' sharp pictures are drawn or sent.
const SHARP: Duration = Duration::from_millis(8);
/// How often the device is looked at while nothing changes, and while a stroke is laid (should a
/// move have come as the thread began to wait).
const STILL: Duration = Duration::from_millis(500);
const PAINTING: Duration = Duration::from_millis(4);

/// The selection's hatching (`tooncraft_gpu`'s hatch.wgsl): its stripes' phase grows
/// [`HATCH_ACROSS`] across the screen, [`HATCH_DOWN`] down it and [`HATCH_SPEED`] a second.
pub(crate) const HATCH_ACROSS: f64 = 600.0;
pub(crate) const HATCH_DOWN: f64 = 200.0;
pub(crate) const HATCH_SPEED: f64 = 3.0;
/// How far the hatching drifts between frames at most (screen pixels): it looks as smooth as on
/// every display frame.
pub(crate) const HATCH_STEP_PIXELS: f64 = 0.5;
/// The hatching's frames never come oftener than the display's, nor further apart than this.
const HATCH_STEP_LEAST: Duration = Duration::from_millis(16);
const HATCH_STEP_MOST: Duration = Duration::from_millis(250);

/// How long the selection's hatching takes to drift [`HATCH_STEP_PIXELS`] on a screen `size`
/// pixels (the window's).
pub(crate) fn hatch_step(size: (u32, u32)) -> Duration {
    let (w, h) = (f64::from(size.0.max(1)), f64::from(size.1.max(1)));
    // the phase's change a pixel, along the stripes' drift
    let per_pixel = (HATCH_ACROSS / w).hypot(HATCH_DOWN / h);
    let seconds = HATCH_STEP_PIXELS * per_pixel / HATCH_SPEED;
    Duration::from_secs_f64(seconds).clamp(HATCH_STEP_LEAST, HATCH_STEP_MOST)
}

/// What the render thread does next, `st` showing what it last drew (`painting`: a stroke is
/// laid with the canvas's own thread drawing).
pub(crate) fn idle(st: &mut State, painting: bool) -> Idle {
    // pictures being unpacked: drawn again as they come (a clear one in each's place until then)
    let unpacked = tooncraft_engine::raster::unpacked_count();
    if tooncraft_engine::unpack::unpacking() || st.unpacked_seen != unpacked {
        st.unpacked_seen = unpacked;
        return Idle::Draw(COMING, Cause::Unpacked);
    }
    // the picture behind an open symbol being made on its thread: drawn again as it comes
    if st.editor.context_coming() {
        let made = crate::editor::context_ahead::made_count();
        if st.context_seen != made {
            st.context_seen = made;
            return Idle::Draw(Duration::ZERO, Cause::Symbols);
        }
        if !st.editor.symbols_owed() {
            return Idle::Look(COMING);
        }
    }
    // symbols' frames the frame owes drawn ahead: drawn again as they come
    if st.editor.symbols_owed() {
        let ahead = crate::editor::symbols_ahead::made_count();
        if st.ahead_seen != ahead {
            st.ahead_seen = ahead;
            return Idle::Draw(Duration::ZERO, Cause::Symbols);
        }
        return Idle::Look(COMING);
    }
    // playing: the next frame looked for (the hatching and the rest drawn with those)
    if st.editor.playing() && !st.sharp.busy() {
        return Idle::Look(crate::playback_steps::LOOK);
    }
    // the selection's hatching drifts (none while nothing hatches: an area still being drawn, or
    // the hatching hidden)
    if st.editor.hatching_shows() {
        return Idle::Draw(hatch_step(st.window_size), Cause::Hatching);
    }
    if st.sharp.busy() {
        return Idle::Draw(SHARP, Cause::Sharp);
    }
    Idle::Wait(if painting { PAINTING } else { STILL })
}

/// The frames the render thread draws for `causes` in `seconds` of `st` standing still (its
/// waits added up as if none were cut short; a frame drawn at once taken as a display frame's
/// time): the frame counter while nothing changes.
#[cfg(test)]
pub(crate) fn frames_while_idle(st: &mut State, seconds: f64, causes: &[Cause]) -> u32 {
    let (mut t, mut frames) = (0.0, 0);
    while t < seconds {
        match idle(st, false) {
            Idle::Draw(after, cause) => {
                t += after.as_secs_f64().max(1.0 / 60.0);
                frames += u32::from(causes.contains(&cause));
            }
            Idle::Look(after) | Idle::Wait(after) => t += after.as_secs_f64(),
        }
    }
    frames
}

#[cfg(test)]
mod tests {
    use tooncraft_engine::project::Project;
    use tooncraft_engine::projfile::EditState;

    use super::*;
    use crate::Session;

    /// Every cause but pictures unpacked (the count is the process's, and other tests unpack).
    const OWN: [Cause; 3] = [Cause::Symbols, Cause::Hatching, Cause::Sharp];

    fn session(window: (u32, u32)) -> std::sync::Arc<Session> {
        let s = Session::new();
        let mut p = Project::new("p", 400, 300, 24);
        p.scenes[0].layers[0].drawings[0].layers[0].pixels.paste(150, 100, 100, 100, &[0, 0, 0, 255].repeat(100 * 100));
        s.with(|st| {
            st.editor.open(p, &EditState::default());
            st.window_size = window;
        });
        s.set_viewport(window.0 as f32, window.1 as f32, 1.0, 0.0, 0.0, 0.0, 0.0);
        s.fit();
        s
    }

    /// The hatching's drift between two frames `step` apart on a `size` screen, in pixels.
    fn drift(size: (u32, u32), step: Duration) -> f64 {
        let per_pixel = (HATCH_ACROSS / f64::from(size.0)).hypot(HATCH_DOWN / f64::from(size.1));
        HATCH_SPEED * step.as_secs_f64() / per_pixel
    }

    /// Standing still, a canvas draws nothing; with a selection its hatching drifts, a frame each
    /// half pixel (it drew one every 16 ms, about 60 a second, whatever the screen: on a phone in
    /// portrait the stripes move 5 px a second, under a tenth of a pixel a frame), and none while
    /// nothing hatches (the hatching hidden, or only an area being drawn).
    #[test]
    fn a_canvas_standing_still_draws_frames_only_as_its_selections_hatching_drifts() {
        for (window, most) in [((1080, 2400), 12), ((2400, 1080), 22), ((2560, 1600), 25), ((1600, 2560), 18)] {
            let s = session(window);
            let still = s.with(|st| frames_while_idle(st, 10.0, &OWN));
            assert_eq!(still, 0, "{window:?}: nothing selected");
            assert!(s.edit(|e| e.select_layer_contents()));
            let frames = s.with(|st| frames_while_idle(st, 10.0, &OWN)) as f64 / 10.0;
            let step = hatch_step(window);
            eprintln!(
                "{window:?}: {frames:.1} frames a second with a selection (was 60), {:.0} ms apart, the hatching \
                 {:.2} px on each",
                step.as_secs_f64() * 1000.0,
                drift(window, step)
            );
            assert!(frames <= f64::from(most), "{window:?}: {frames} frames a second");
            assert!(frames >= 4.0, "{window:?}: the hatching still drifts ({frames} frames a second)");
            assert!(drift(window, step) <= HATCH_STEP_PIXELS + 1e-6, "{window:?}: smooth");
            // hidden: nothing drifts
            s.edit(|e| e.set_selection_visibility(0.0));
            assert_eq!(s.with(|st| frames_while_idle(st, 10.0, &OWN)), 0, "{window:?}: hatching hidden");
            s.edit(|e| e.set_selection_visibility(1.0));
            assert!(s.edit(|e| e.clear_selection()));
            assert_eq!(s.with(|st| frames_while_idle(st, 10.0, &OWN)), 0, "{window:?}: let go");
        }
        // a small window's stripes are close together and drift slowly: a frame each quarter
        // second; a huge one's never come oftener than the display's frames
        assert_eq!(hatch_step((200, 200)), HATCH_STEP_MOST);
        assert_eq!(hatch_step((100_000, 100_000)), HATCH_STEP_LEAST);
    }

    /// The numbers here are the shader's.
    #[test]
    fn the_hatchings_drift_is_the_shaders() {
        let shader = include_str!("../../gpu/src/shaders/hatch.wgsl");
        assert!(shader.contains("sin(600.0 * uvs.x + 200.0 * uvs.y + 3.0 * h.screen.z)"));
        assert_eq!((HATCH_ACROSS, HATCH_DOWN, HATCH_SPEED), (600.0, 200.0, 3.0));
    }
}
