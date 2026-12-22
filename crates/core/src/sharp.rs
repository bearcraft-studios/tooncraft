//! Vector and path layers kept sharp on the canvas past 100 %: each one the frame shows as drawn
//! has its shapes drawn again at the view's scale over the part in sight (see
//! `tooncraft_gpu::Sharp`), away from the frames on a worker of its own, so that no frame waits
//! for them. A batch is begun for the view as it is, and when it is done the next one for the view
//! as it is then: while the view moves (a pinch) they follow it as fast as they are drawn, and the
//! last ones show meanwhile (scaled, while they hold what shows; else their layers' own pictures
//! show, blended at the view's scale).
//! At 100 % or less the vector layers placed scaled or turned have theirs drawn through their
//! placing at the canvas's own pixels, so that one scaled down shows smooth rather than jagged.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use tooncraft_engine::vector::{VectorArt, path_layer};
use tooncraft_gpu as gpu;
use tooncraft_gpu::{Sharp, SharpLayer};

use crate::editor::Editor;

/// A layer the frame shows: its id, its picture's stamp and its map to the canvas.
pub(crate) type Shown = (u64, u64, [f32; 6]);

struct Job {
    id: u64,
    art: VectorArt,
    stamp: u64,
    transform: [f32; 6],
    /// The part of the canvas its picture is to hold.
    holds: [f32; 4],
}

/// A batch being drawn on the worker.
struct Making {
    plane: [f32; 6],
    holds: [f32; 4],
    /// Told to the worker when the batch is no longer wanted.
    stop: Arc<AtomicBool>,
    drawn: mpsc::Receiver<(u64, SharpLayer)>,
    left: usize,
    done: HashMap<u64, SharpLayer>,
}

impl Drop for Making {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(crate) struct SharpVectors {
    shown: Option<Arc<Sharp>>,
    making: Option<Making>,
    target: (u32, u32),
    /// Whether the renderer is sending the pictures (see `Renderer::sharp_sending`): as it was at
    /// the frame's start, and from when new ones are handed to it until the next frame's start
    /// says otherwise (those taking more than the frame to send are wanted further frames).
    sending: bool,
    /// Held by a test to keep the workers from drawing (20 s at most).
    #[cfg(test)]
    pub(crate) hold: Arc<parking_lot::Mutex<()>>,
}

/// The open clip's vector and path layers (an SVG's shapes come in as path layers): their shapes
/// and their pictures' stamps, by id. A path layer's shapes are what it drew last, so one whose
/// keys change it from frame to frame is left out (its picture may be drawn elsewhere, ahead of
/// them). One a stroke is under way on is left out: its picture runs ahead of its shapes until
/// the pen lifts, so one drawn from its shapes would show it without the stroke.
fn vector_layers(editor: &Editor) -> HashMap<u64, (&VectorArt, u64)> {
    let mut out = HashMap::new();
    let stroked = editor.vector_stroked();
    for row in editor.clip().map_or(&[][..], |c| &c.layers[..]) {
        for l in row.drawings.iter().flat_map(|d| &d.layers).filter(|l| Some(l.id) != stroked) {
            let art = match (l.vector.as_ref(), l.path.as_ref()) {
                (Some(art), _) => art,
                (None, Some(p)) if !path_layer::keyed(&l.keyframes) => &p.drawn,
                _ => continue,
            };
            out.insert(l.id, (art, l.pixels.stamp()));
        }
    }
    out
}

/// `jobs` drawn in `plane` on a worker (which calls `ready` first), each sent when drawn, until
/// `stop`.
fn draw_away(
    jobs: Vec<Job>,
    plane: [f32; 6],
    stop: Arc<AtomicBool>,
    ready: impl FnOnce() + Send + 'static,
) -> Option<mpsc::Receiver<(u64, SharpLayer)>> {
    let (send, drawn) = mpsc::channel();
    std::thread::Builder::new()
        .name("sharp vectors".into())
        .spawn(move || {
            ready();
            for job in jobs {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let s = gpu::draw_sharp(&job.art, job.transform, job.stamp, plane, job.holds);
                if send.send((job.id, s)).is_err() {
                    return;
                }
            }
        })
        .ok()?;
    Some(drawn)
}

impl SharpVectors {
    /// The target's size in pixels, and whether the renderer is still sending sharp pictures.
    pub(crate) fn set_target(&mut self, size: (u32, u32), sending: bool) {
        self.target = size;
        self.sending = sending;
    }

    /// Whether frames are wanted to finish them: a batch being drawn, or pictures being sent.
    pub(crate) fn busy(&self) -> bool {
        self.making.is_some() || self.sending
    }

    /// One frame's step at `view` (canvas to target pixels), the frame showing `shown`: the
    /// pictures to show it with. Never waits for them to be drawn.
    pub(crate) fn step(&mut self, editor: &Editor, shown: &[Shown], view: [f32; 6]) -> Option<Arc<Sharp>> {
        let still = !editor.playing();
        // past 100 %: the view's plane over the part in sight; at 100 % or less: the canvas's own,
        // over all a composite round the page reaches (a layer laid out farther off: where it
        // lies), for the vector layers placed scaled or turned
        let in_canvas = still && gpu::at_most_100(view);
        let found = match gpu::plane_for(view).filter(|_| still) {
            Some(plane) => gpu::holds_for(view, self.target)
                .zip(gpu::in_sight(view, self.target))
                .map(|(holds, sight)| (plane, holds, sight)),
            None if in_canvas => {
                let holds = gpu::canvas_holds(editor.canvas_size());
                Some((gpu::UNMOVED, holds, holds))
            }
            None => None,
        };
        let Some((plane, holds, sight)) = found else {
            // (the pictures let go of away from the frame)
            gpu::let_go((self.shown.take(), self.making.take()));
            return None;
        };
        if let Some(m) = self.making.as_mut() {
            while let Ok((id, s)) = m.drawn.try_recv() {
                m.done.insert(id, s);
                m.left = m.left.saturating_sub(1);
            }
            let ended = m.left > 0 && matches!(m.drawn.try_recv(), Err(mpsc::TryRecvError::Disconnected));
            if m.left == 0 || ended {
                let (plane, holds, done) = (m.plane, m.holds, std::mem::take(&mut m.done));
                self.making = None;
                gpu::let_go(self.shown.replace(Arc::new(Sharp::new(plane, holds, done))));
                self.sending = true;
            } else {
                return self.shown.clone();
            }
        }
        let arts = vector_layers(editor);
        // (a layer whose picture is still being unpacked, a clear one standing in, keeps the sharp
        // picture it showed meanwhile: none is drawn for the stand-in)
        let standing_in = |stamp: u64| stamp == tooncraft_engine::raster::PLACEHOLDER_STAMP;
        let wanted: Vec<Shown> = shown
            .iter()
            .copied()
            .filter(|(id, stamp, t)| {
                arts.get(id).is_some_and(|a| a.1 == *stamp || standing_in(*stamp)) && (!in_canvas || gpu::resized(*t))
            })
            .collect();
        if wanted.is_empty() {
            gpu::let_go(self.shown.take());
            return None;
        }
        // at the view's scale and holding what shows: only the layers changed since; else all again
        let kept = self.shown.as_ref().filter(|s| s.plane[0] == plane[0] && gpu::holds(s.holds, sight));
        let (plane, holds, mut done) = match kept {
            Some(s) => (s.plane, s.holds, s.layers.clone()),
            None => (plane, holds, HashMap::new()),
        };
        let before = done.len();
        done.retain(|id, _| wanted.iter().any(|w| w.0 == *id));
        let jobs: Vec<Job> = wanted
            .iter()
            .filter(|(_, stamp, _)| !standing_in(*stamp))
            .filter(|(id, stamp, t)| done.get(id).is_none_or(|s| s.stamp != *stamp || s.transform != *t))
            .filter_map(|&(id, stamp, transform)| {
                let art = arts.get(&id)?.0.clone();
                let canvas = editor.canvas_size();
                let holds = if in_canvas { gpu::canvas_holds_of(&art, transform, canvas) } else { holds };
                Some(Job { id, art, stamp, transform, holds })
            })
            .collect();
        if jobs.is_empty() {
            if kept.is_some() && done.len() != before {
                // (a layer no longer shown: its picture goes)
                gpu::let_go(self.shown.replace(Arc::new(Sharp::new(plane, holds, done))));
                self.sending = true;
            }
            return self.shown.clone();
        }
        let stop = Arc::new(AtomicBool::new(false));
        let left = jobs.len();
        #[cfg(test)]
        let hold = Arc::clone(&self.hold);
        let ready = move || {
            #[cfg(test)]
            drop(hold.try_lock_for(std::time::Duration::from_secs(20)));
        };
        if let Some(drawn) = draw_away(jobs, plane, stop.clone(), ready) {
            self.making = Some(Making { plane, holds, stop, drawn, left, done });
        }
        self.shown.clone()
    }
}
