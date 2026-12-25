//! The timeline's, the Library's and Select From Markers' pictures, made one at a time away from
//! the interface's thread.
//!
//! The interfaces keep the pictures they show, a bounded number of them ([`KEPT_PICTURES`], the
//! least recently shown let go first). A cell whose picture is missing, or older than what it
//! shows, asks for it with [`Session::want_picture`] and keeps showing what it had meanwhile. One
//! worker makes the pictures asked for one at a time, the latest asked for first, from a copy of
//! what they show (the session is held only while that is copied). It waits while the animation
//! plays, and lets go of what was asked for long ago (a cell scrolled away). [`Session::take_pictures`]
//! hands over those made for the timeline, [`Session::take_clip_pictures`] the Library's (its
//! clips' pictures: a big rig's take long, so the Library asks for its cells' as they show and
//! opens at once), [`Session::take_marker_pictures`] Select From Markers' (a symbol clip at each
//! of its markers: a face's dozens of mouths take seconds, so the picker opens at once too).
//!
//! The panels' small pictures (the Layers panel's and the Bone Bindings page's thumbnails, the brush
//! library's previews) come the same way, taken with [`Session::take_panel_pictures`], but from a
//! worker of their own, so that a rig's picture taking seconds never holds one up, and while the
//! animation plays too (the panel shows the layers of the drawing played). Each comes with the
//! version it was really made at; one whose layer or brush is gone by then is let go. (Drawn by the
//! interface itself, the session held, a thumbnail took a tablet a quarter to half a second after
//! each change, and the brush library's previews most of a second as it opened.)

use std::sync::{Arc, Weak};
use std::time::Duration;

use tooncraft_engine::brush::BrushSettings;
use tooncraft_engine::project::{Clip, Drawing, Project};

use crate::plugins::Plugins;
use crate::{Session, Shared, State, Thumbnail};

/// How many pictures an interface keeps of each kind (drawings', groups of rows').
pub const KEPT_PICTURES: u32 = 600;
/// [`KEPT_PICTURES`], for the interfaces.
#[uniffi::export]
pub fn kept_pictures() -> u32 {
    KEPT_PICTURES
}

/// How many asks are kept waiting at most: older ones are let go.
pub const MOST_WANTED: usize = 256;
/// How many made pictures wait to be taken at most: older ones are let go.
const MOST_MADE: usize = 256;
/// How long the worker waits before looking again (while playing, or with nothing asked).
const IDLE: Duration = Duration::from_millis(100);

/// Which picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum PictureKey {
    /// What drawing `drawing` on row `row` shows `frame` frames into it.
    Drawing { row: u32, drawing: u64, frame: u32 },
    /// What row `row`'s group of rows shows at frame `frame`.
    Group { row: u32, frame: u32 },
    /// The Library's picture of clip `clip`, cut to fill `width` × `height` pixels.
    Clip { clip: u64, width: u32, height: u32 },
    /// Select From Markers' picture of marker `index` of the selected symbol layer's clip (the
    /// clip at the marker's first frame), cut to fill `width` × `height` pixels.
    Marker { index: u32, width: u32, height: u32 },
    /// The Layers panel's thumbnail of the current drawing's layer whose id is `layer`.
    Layer { layer: u64, width: u32, height: u32 },
    /// The Bone Bindings page's thumbnail of the drawing layer whose id is `layer`.
    BoundLayer { layer: u64, width: u32, height: u32 },
    /// Brush `index` of collection `collection` drawn across the picture.
    Brush { collection: u32, index: u32, width: u32, height: u32 },
}

/// Whose small pictures (see [`Session::take_panel_pictures`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PanelPictures {
    /// The Layers panel's ([`PictureKey::Layer`]).
    Layers,
    /// The Bone Bindings page's ([`PictureKey::BoundLayer`]).
    BoundLayers,
    /// The brush library's ([`PictureKey::Brush`]).
    Brushes,
}

/// Which interface's pictures: each takes its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Taker {
    Timeline,
    Library,
    Markers,
    Panel(PanelPictures),
}

/// The workers, one for each: the panels' small pictures and the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Worker {
    Cells,
    Panels,
}

impl PictureKey {
    fn taker(&self) -> Taker {
        match self {
            PictureKey::Drawing { .. } | PictureKey::Group { .. } => Taker::Timeline,
            PictureKey::Clip { .. } => Taker::Library,
            PictureKey::Marker { .. } => Taker::Markers,
            PictureKey::Layer { .. } => Taker::Panel(PanelPictures::Layers),
            PictureKey::BoundLayer { .. } => Taker::Panel(PanelPictures::BoundLayers),
            PictureKey::Brush { .. } => Taker::Panel(PanelPictures::Brushes),
        }
    }

    fn worker(&self) -> Worker {
        match self.taker() {
            Taker::Timeline | Taker::Library | Taker::Markers => Worker::Cells,
            Taker::Panel(_) => Worker::Panels,
        }
    }
}

/// The most bytes of symbols' frames a Library picture keeps while it is made (each let go once
/// drawn into what holds it): a big rig's picture made within a tablet's memory.
pub const CLIP_PICTURE_FRAMES: u64 = 32 << 20;

/// A picture made: which, the version it was asked for at (a panel's: the one it was made at), and
/// the picture (none: nothing shows).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MadePicture {
    pub key: PictureKey,
    pub version: u64,
    pub picture: Option<Thumbnail>,
}

/// What a worker is at: the picture being made, and whether it runs.
#[derive(Debug, Default)]
struct Desk {
    making: Option<(PictureKey, u64)>,
    working: bool,
}

/// The asks and the pictures made, and the workers.
#[derive(Debug, Default)]
pub(crate) struct Pictures {
    /// Asked for (the latest last), each at its version.
    wanted: Vec<(PictureKey, u64)>,
    made: Vec<MadePicture>,
    cells: Desk,
    panels: Desk,
    /// How many have been made (tests).
    count: u64,
}

impl Pictures {
    fn ask(&mut self, key: PictureKey, version: u64) {
        if self.desk(key.worker()).making == Some((key, version))
            || self.made.iter().any(|m| m.key == key && m.version == version)
        {
            return;
        }
        self.wanted.retain(|(k, _)| *k != key);
        self.wanted.push((key, version));
        if self.wanted.len() > MOST_WANTED {
            let over = self.wanted.len() - MOST_WANTED;
            self.wanted.drain(..over);
        }
    }

    /// Whether `taker`'s pictures are asked for, being made or made and not yet taken.
    fn pending(&self, taker: Taker) -> bool {
        self.wanted.iter().any(|(k, _)| k.taker() == taker)
            || [&self.cells, &self.panels].iter().any(|d| d.making.is_some_and(|(k, _)| k.taker() == taker))
            || self.made.iter().any(|m| m.key.taker() == taker)
    }

    fn desk(&mut self, worker: Worker) -> &mut Desk {
        match worker {
            Worker::Cells => &mut self.cells,
            Worker::Panels => &mut self.panels,
        }
    }

    /// `worker` takes on its latest ask, if there is one.
    fn next(&mut self, worker: Worker) -> Option<(PictureKey, u64)> {
        let at = self.wanted.iter().rposition(|(k, _)| k.worker() == worker)?;
        let ask = self.wanted.remove(at);
        self.desk(worker).making = Some(ask);
        Some(ask)
    }

    /// `taker`'s pictures made, handed over; the others' stay.
    fn take(&mut self, taker: Taker) -> Vec<MadePicture> {
        let (theirs, others) = std::mem::take(&mut self.made).into_iter().partition(|m| m.key.taker() == taker);
        self.made = others;
        theirs
    }

    fn done(&mut self, made: MadePicture) {
        self.desk(made.key.worker()).making = None;
        self.count += 1;
        self.made.retain(|m| m.key != made.key);
        self.made.push(made);
        if self.made.len() > MOST_MADE {
            let over = self.made.len() - MOST_MADE;
            self.made.drain(..over);
        }
    }
}

/// What a picture is made from, copied out of the session.
enum Source {
    Drawing(Drawing, u32),
    Group(Box<Clip>, usize, u32),
    /// The project's symbol clips (shared, not copied), clip `id` and the size to fill.
    Clip(Box<Project>, u64, (u32, u32)),
    /// The same, clip `id`, the frame shown and the size to fill.
    Marker(Box<Project>, u64, u32, (u32, u32)),
    /// A drawing's layer with what it holds, alone in it, and the size.
    Layer(Drawing, (u32, u32)),
    /// A brush, the plugins whose engines may draw it, and the size.
    Brush(Box<BrushSettings>, Option<Arc<Plugins>>, (u32, u32)),
}

impl Source {
    /// What panel picture `key` is made from, and its version now; none for one gone (or another
    /// worker's).
    fn of_panel(st: &State, key: PictureKey) -> Option<(Source, u64)> {
        let e = &st.editor;
        let layer = |d: &Drawing, i: usize, size| {
            let (d, version) = e.layer_thumbnail_source(d, i)?;
            Some((Source::Layer(d, size), version))
        };
        match key {
            PictureKey::Layer { layer: id, width, height } => {
                layer(e.current_drawing()?, e.place_of_layer(id)?, (width, height))
            }
            PictureKey::BoundLayer { layer: id, width, height } => {
                let (d, i) = e.binding_layer(id)?;
                layer(d, i, (width, height))
            }
            PictureKey::Brush { collection, index, width, height } => {
                let brush = e.library().get(collection as usize, index as usize)?;
                let source = Source::Brush(Box::new(brush.clone()), st.plugins.clone(), (width, height));
                Some((source, crate::brush_api::version(brush)))
            }
            _ => None,
        }
    }

    fn make(&self) -> Option<Thumbnail> {
        let (width, height, pixels) = match self {
            Source::Drawing(d, frame) => tooncraft_engine::thumbnail::drawing_picture(d, *frame)?,
            Source::Group(clip, row, frame) => tooncraft_engine::thumbnail::group_picture(clip, *row, *frame)?,
            Source::Clip(project, id, (w, h)) => {
                let (w, h) = ((*w).clamp(1, 2048), (*h).clamp(1, 2048));
                let (sw, sh, rgba) =
                    tooncraft_engine::projfile::symbol_thumbnail_within(project, *id, CLIP_PICTURE_FRAMES)?;
                (w, h, crate::library::cover(sw, sh, &rgba, w, h))
            }
            Source::Marker(project, id, start, (w, h)) => {
                return crate::editor::markers::marker_picture(project, *id, *start, *w, *h);
            }
            Source::Layer(d, (w, h)) => {
                let (w, h) = ((*w).clamp(1, 1024), (*h).clamp(1, 1024));
                (w, h, crate::editor::layer_thumbnail(d, 0, w, h)?)
            }
            Source::Brush(brush, plugins, (w, h)) => {
                return Some(crate::brush_api::preview_picture(brush, plugins.as_deref(), *w, *h));
            }
        };
        Some(Thumbnail { width, height, pixels })
    }
}

/// The worker: makes the pictures asked for while the session lives.
fn work(shared: &Weak<Shared>) {
    loop {
        let Some(sh) = shared.upgrade() else { return };
        // the latest ask, unless the animation plays
        let playing = sh.state.lock().editor.playing();
        let job = {
            let mut q = sh.pictures.lock();
            // (an ask held back while playing waits its turn)
            let ask = if playing { None } else { q.next(Worker::Cells) };
            if ask.is_none() {
                sh.pictures_wake.wait_for(&mut q, IDLE);
            }
            ask
        };
        let Some((key, version)) = job else { continue };
        // a copy of what it shows (the drawings' pictures are shared, not copied)
        let source = {
            let st = sh.state.lock();
            let clip = st.editor.clip();
            match key {
                PictureKey::Drawing { row, drawing, frame } => clip
                    .and_then(|c| c.layers.get(row as usize))
                    .and_then(|r| r.drawings.get(r.drawing_index(drawing)?))
                    .map(|d| Source::Drawing(d.clone(), frame)),
                PictureKey::Group { row, frame } => {
                    clip.map(|c| Source::Group(Box::new(c.clone()), row as usize, frame))
                }
                // (no scene copied: the symbol clips are shared with the project)
                PictureKey::Clip { clip, width, height } => {
                    let p = &st.editor.project;
                    p.symbol(clip).map(|_| Source::Clip(Box::new(p.frame_copy(usize::MAX)), clip, (width, height)))
                }
                PictureKey::Marker { index, width, height } => st.editor.marker_source(index).map(|(clip, start)| {
                    Source::Marker(Box::new(st.editor.project.frame_copy(usize::MAX)), clip, start, (width, height))
                }),
                // (the panels' worker's)
                PictureKey::Layer { .. } | PictureKey::BoundLayer { .. } | PictureKey::Brush { .. } => None,
            }
        };
        drop(sh);
        let picture = source.and_then(|s| s.make());
        let Some(sh) = shared.upgrade() else { return };
        sh.pictures.lock().done(MadePicture { key, version, picture });
    }
}

/// The panels' worker: makes the small pictures asked for, playing or not, and ends once none has
/// been asked for a while (the next ask starts it again).
fn work_for_panels(shared: &Weak<Shared>) {
    loop {
        let Some(sh) = shared.upgrade() else { return };
        let ask = {
            let mut q = sh.pictures.lock();
            let mut ask = q.next(Worker::Panels);
            if ask.is_none() {
                sh.pictures_wake.wait_for(&mut q, IDLE);
                ask = q.next(Worker::Panels);
            }
            q.panels.working = ask.is_some();
            ask
        };
        let Some((key, _)) = ask else { return };
        // a copy of what it shows (its pixels shared, not copied): the session let go of at once
        let source = Source::of_panel(&sh.state.lock(), key);
        drop(sh);
        let made = source.map(|(s, version)| MadePicture { key, version, picture: s.make() });
        let Some(sh) = shared.upgrade() else { return };
        let mut q = sh.pictures.lock();
        match made {
            Some(made) => q.done(made),
            // (gone: another drawing's layer by now, say)
            None => q.panels.making = None,
        }
    }
}

#[uniffi::export]
impl Session {
    /// The interface lacks picture `key` at `version` (or has an older one): it is made away from
    /// the interface's thread, the latest asked for first, and handed over by
    /// [`Session::take_pictures`] (and its fellows). Asking again for one asked for already moves it
    /// to the front.
    pub fn want_picture(&self, key: PictureKey, version: u64) {
        let worker = key.worker();
        let start = {
            let mut q = self.shared.pictures.lock();
            q.ask(key, version);
            !std::mem::replace(&mut q.desk(worker).working, true)
        };
        if start {
            let weak = Arc::downgrade(&self.shared);
            let (name, run): (_, fn(&Weak<Shared>)) = match worker {
                Worker::Cells => ("pictures", work),
                Worker::Panels => ("panel pictures", work_for_panels),
            };
            let spawned = std::thread::Builder::new().name(name.into()).spawn(move || run(&weak));
            if spawned.is_err() {
                self.shared.pictures.lock().desk(worker).working = false;
            }
        }
        self.shared.pictures_wake.notify_all();
    }

    /// The small pictures made for `panel` since the last call, to keep, each with the version it was
    /// made at (another than asked for when its layer or brush changed meanwhile).
    pub fn take_panel_pictures(&self, panel: PanelPictures) -> Vec<MadePicture> {
        self.shared.pictures.lock().take(Taker::Panel(panel))
    }

    /// Whether small pictures for `panel` are asked for or made and not yet taken (the interface
    /// looks again soon).
    pub fn panel_pictures_pending(&self, panel: PanelPictures) -> bool {
        self.shared.pictures.lock().pending(Taker::Panel(panel))
    }

    /// The timeline's pictures made since the last call, to keep.
    pub fn take_pictures(&self) -> Vec<MadePicture> {
        self.shared.pictures.lock().take(Taker::Timeline)
    }

    /// The Library's pictures made since the last call (see [`PictureKey::Clip`]), to keep.
    pub fn take_clip_pictures(&self) -> Vec<MadePicture> {
        self.shared.pictures.lock().take(Taker::Library)
    }

    /// Select From Markers' pictures made since the last call (see [`PictureKey::Marker`]; their
    /// version is [`Session::marker_picker_version`]'s), to keep.
    pub fn take_marker_pictures(&self) -> Vec<MadePicture> {
        self.shared.pictures.lock().take(Taker::Markers)
    }

    /// Whether the timeline's pictures are asked for or made and not yet taken (the interface
    /// looks again soon).
    pub fn pictures_pending(&self) -> bool {
        self.shared.pictures.lock().pending(Taker::Timeline)
    }

    /// As [`Session::pictures_pending`], for the Library's pictures.
    pub fn clip_pictures_pending(&self) -> bool {
        self.shared.pictures.lock().pending(Taker::Library)
    }

    /// As [`Session::pictures_pending`], for Select From Markers' pictures.
    pub fn marker_pictures_pending(&self) -> bool {
        self.shared.pictures.lock().pending(Taker::Markers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Phase, PointerEvent, PointerKind};
    use std::time::Instant;

    fn pen(s: &Session, phase: Phase, x: f32, y: f32) {
        s.pointer(PointerEvent {
            id: 1,
            phase,
            kind: PointerKind::Pen,
            x,
            y,
            pressure: 0.5,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time: 0.0,
        });
    }

    /// Takes pictures until `n` have come (or 10 s go by).
    fn take(s: &Session, n: usize) -> Vec<MadePicture> {
        let t = Instant::now();
        let mut got = Vec::new();
        while got.len() < n && t.elapsed() < Duration::from_secs(10) {
            got.extend(s.take_pictures());
            std::thread::sleep(Duration::from_millis(2));
        }
        got
    }

    #[test]
    fn pictures_asked_for_are_made_away_from_the_caller_latest_first() {
        let s = Session::with_canvas(1920, 1080, 24);
        s.set_viewport(300.0, 200.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        pen(&s, Phase::Down, 100.0, 100.0);
        pen(&s, Phase::Move, 150.0, 120.0);
        pen(&s, Phase::Up, 200.0, 100.0);
        let tl = s.timeline();
        let cell = tl.rows[0].cells[0].clone();
        let key = |frame| PictureKey::Drawing { row: 0, drawing: cell.id, frame };
        // (the worker started by a first ask)
        s.want_picture(key(9), cell.version);
        assert_eq!(take(&s, 1).len(), 1);
        // asking returns at once, while making a picture takes a while
        let t = Instant::now();
        let direct = s.drawing_picture(0, cell.id, 0);
        let made = t.elapsed();
        let t = Instant::now();
        for f in 0..4 {
            s.want_picture(key(f), cell.version);
        }
        let asked = t.elapsed();
        assert!(s.pictures_pending());
        let got = take(&s, 4);
        println!(
            "four asks took {} µs on the caller's thread; one picture made there {} µs",
            asked.as_micros(),
            made.as_micros()
        );
        assert!(asked < made, "{asked:?} {made:?}");
        assert_eq!(got.len(), 4);
        // the same picture the interface used to make itself
        let made = got.iter().find(|m| m.key == key(0)).unwrap();
        assert_eq!(made.picture, direct);
        assert_eq!(made.version, cell.version);
        assert!(direct.is_some());
        // made one at a time, the latest asked first
        assert_eq!(got[0].key, key(3));
        assert!(!s.pictures_pending());
        // an ask already made and taken is made again only when asked again
        s.want_picture(key(0), cell.version);
        assert_eq!(take(&s, 1).len(), 1);
    }

    #[test]
    fn nothing_is_made_while_the_animation_plays() {
        let s = Session::with_canvas(400, 300, 24);
        s.set_viewport(300.0, 200.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        pen(&s, Phase::Down, 100.0, 100.0);
        pen(&s, Phase::Up, 150.0, 100.0);
        s.add_drawing();
        let cell = s.timeline().rows[0].cells[0].clone();
        s.play_pause();
        s.want_picture(PictureKey::Drawing { row: 0, drawing: cell.id, frame: 0 }, cell.version);
        std::thread::sleep(Duration::from_millis(300));
        assert!(s.take_pictures().is_empty(), "held back while playing");
        assert!(s.pictures_pending());
        s.play_pause();
        assert_eq!(take(&s, 1).len(), 1, "made once playback stops");
    }

    /// A clip's picture for the Library is made away from the caller (the ask returns at once), the
    /// same picture the Library drew itself, and handed over apart from the timeline's: neither
    /// takes the other's. A stroke in the scene leaves its version; a change to a symbol clip
    /// moves it on.
    #[test]
    fn the_librarys_pictures_are_made_away_and_taken_apart_from_the_timelines() {
        let s = Session::with_canvas(400, 300, 24);
        s.set_viewport(300.0, 200.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        pen(&s, Phase::Down, 100.0, 100.0);
        pen(&s, Phase::Move, 150.0, 120.0);
        pen(&s, Phase::Up, 200.0, 100.0);
        let id = s.with(|st| {
            let e = &mut st.editor;
            let d = e.current_drawing_id().unwrap();
            assert!(e.create_symbol_from_drawing(0, d));
            e.project.symbols[0].clip.id
        });
        s.open_clip_library();
        let item = s.clip_library().items.into_iter().find(|i| i.id == id).unwrap();
        let key = PictureKey::Clip { clip: id, width: 90, height: 60 };
        let cell = s.timeline().rows[0].cells[0].clone();
        let timeline_key = PictureKey::Drawing { row: 0, drawing: cell.id, frame: 0 };
        let t = Instant::now();
        s.want_picture(key, item.version);
        s.want_picture(timeline_key, cell.version);
        let asked = t.elapsed();
        assert!(s.clip_pictures_pending());
        let started = Instant::now();
        let (mut clips, mut timeline) = (Vec::new(), Vec::new());
        while (clips.is_empty() || timeline.is_empty()) && started.elapsed() < Duration::from_secs(10) {
            timeline.extend(s.take_pictures());
            clips.extend(s.take_clip_pictures());
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(asked < Duration::from_millis(20), "{asked:?}");
        assert_eq!(clips.len(), 1);
        assert!(timeline.iter().all(|m| m.key.taker() == Taker::Timeline));
        assert_eq!((clips[0].key, clips[0].version), (key, item.version));
        assert_eq!(clips[0].picture, s.clip_thumbnail(id, 90, 60));
        assert!(clips[0].picture.as_ref().is_some_and(|p| p.pixels.iter().any(|v| *v < 255)));
        assert!(!s.clip_pictures_pending());
        // a stroke in the scene: the same version; a change inside the clip: another
        pen(&s, Phase::Down, 120.0, 140.0);
        pen(&s, Phase::Up, 160.0, 150.0);
        let after = s.clip_library().items.into_iter().find(|i| i.id == id).unwrap();
        assert_eq!(after.version, item.version);
        s.with(|st| st.editor.project.symbols[0].clip.name = "Walk".into());
        let renamed = s.clip_library().items.into_iter().find(|i| i.id == id).unwrap();
        assert_ne!(renamed.version, item.version);
    }

    /// A 1920 × 1080 session whose one row holds a symbol of `n` one-frame drawings (a face's
    /// mouths: a black block of its own on each), a marker on each, the symbol layer selected.
    fn mouths(n: u32) -> Arc<Session> {
        let s = Session::with_canvas(1920, 1080, 24);
        s.set_viewport(1200.0, 800.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        s.with(|st| {
            let e = &mut st.editor;
            let d = e.current_drawing_id().unwrap();
            assert!(e.create_symbol_from_drawing(0, d));
            let drawings: Vec<_> = (0..n)
                .map(|k| {
                    let mut d = e.project.new_drawing(k + 1, 1);
                    let px = &mut d.layers[0].pixels;
                    let (w, h) = (px.width(), px.height());
                    let (bw, bh) = (w / 4 + k * w / 60, h / 10 + k * h / 90);
                    let (x, y) = ((w - bw) / 2, h / 2 + k * h / 80);
                    px.paste(x as i32, y as i32, bw, bh, &[0, 0, 0, 255].repeat((bw * bh) as usize));
                    d
                })
                .collect();
            let sym = &mut e.project.symbols[0];
            sym.clip.layers[0].drawings = drawings;
            sym.clip.markers = (1..=n)
                .map(|f| tooncraft_engine::markers::FrameMarker {
                    comment: format!("mouth {f}"),
                    ..tooncraft_engine::markers::FrameMarker::at(f)
                })
                .collect();
        });
        s
    }

    /// Select From Markers' pictures (each the symbol's clip drawn at a marker's first frame) are
    /// made away from the picker, the session not held while each is drawn: its asks and its
    /// other calls answer at once while they come, where it drew every cell's itself as it opened
    /// before (seconds for a face's dozens of mouths on a tablet: the app stopped answering). Each
    /// is the picture it drew, and they are taken apart from the timeline's and the Library's.
    #[test]
    fn select_from_markers_pictures_are_made_away_from_the_picker() {
        let n = 12;
        let s = mouths(n);
        assert_eq!(s.marker_picker().len(), n as usize);
        let version = s.marker_picker_version();
        let (w, h) = (240, 240);
        // as the picker drew them before: each in the call, the session held
        let t = Instant::now();
        let direct: Vec<_> = (0..n).map(|m| s.with(|st| st.editor.marker_thumbnail(m, w, h))).collect();
        let before = t.elapsed();
        assert!(direct.iter().all(Option::is_some));
        // as it asks now: every cell's, then its other calls every few milliseconds until all came
        let t = Instant::now();
        for m in 0..n {
            s.want_picture(PictureKey::Marker { index: m, width: w, height: h }, version);
        }
        let asked = t.elapsed();
        assert!(s.marker_pictures_pending());
        let (mut got, mut others) = (Vec::new(), Vec::new());
        let mut worst = Duration::ZERO;
        let started = Instant::now();
        while got.len() < n as usize && started.elapsed() < Duration::from_secs(60) {
            let t = Instant::now();
            got.extend(s.take_marker_pictures());
            let _ = s.marker_picker_matching(String::new());
            let _ = s.marker_picker_version();
            let _ = s.marker_pictures_pending();
            worst = worst.max(t.elapsed());
            others.extend(s.take_pictures());
            others.extend(s.take_clip_pictures());
            std::thread::sleep(Duration::from_millis(5));
        }
        let all = started.elapsed();
        println!("{n} marker pictures of 1920 × 1080 at {w} px: {before:?} drawn in the calls before");
        println!("now asked in {asked:?}, the picker's calls {worst:?} at most while they came ({all:?} in all)");
        assert_eq!(got.len(), n as usize);
        assert!(others.is_empty(), "the timeline and the Library take none of them");
        assert!(!s.marker_pictures_pending());
        for m in &got {
            let PictureKey::Marker { index, width, height } = m.key else { panic!("{:?}", m.key) };
            assert_eq!((width, height, m.version), (w, h, version));
            assert_eq!(m.picture, direct[index as usize], "marker {index}: the picture the picker drew");
        }
        // the picker never waits on a picture: under a picture's own time, and never long
        let one = before / n;
        assert!(asked < Duration::from_millis(20), "{asked:?}");
        assert!(worst < Duration::from_millis(50) && worst < one, "{worst:?} (one picture drawn: {one:?})");
    }

    /// Takes `panel`'s pictures until none is asked for or being made (or 30 s go by), telling the
    /// longest a call of the interface's (its panel's rows and these) took meanwhile.
    fn take_panel(s: &Session, panel: PanelPictures) -> (Vec<MadePicture>, Duration) {
        let started = Instant::now();
        let (mut got, mut worst) = (Vec::new(), Duration::ZERO);
        while s.panel_pictures_pending(panel) && started.elapsed() < Duration::from_secs(30) {
            let t = Instant::now();
            let _ = s.drawing_layers();
            got.extend(s.take_panel_pictures(panel));
            worst = worst.max(t.elapsed());
            std::thread::sleep(Duration::from_millis(1));
        }
        (got, worst)
    }

    /// A 1920 × 1080 session with four painted layers in its drawing, two of them in a group.
    fn layers() -> Arc<Session> {
        let s = Session::with_canvas(1920, 1080, 24);
        s.set_viewport(1200.0, 800.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        s.add_drawing_layer();
        s.add_layer_group();
        s.add_drawing_layer();
        s.add_drawing_layer();
        s.with(|st| {
            let d = st.editor.current_drawing_mut().unwrap();
            for (k, l) in d.layers.iter_mut().filter(|l| !l.is_group()).enumerate() {
                let (w, h) = (1200, 700);
                let px: Vec<u8> = (0..w * h).flat_map(|i| [(i % 97) as u8, (60 * k) as u8, 30, 255]).collect();
                l.pixels.paste(100 * k as i32, 80 * k as i32, w, h, &px);
            }
        });
        s
    }

    /// The Layers panel's thumbnails and the brush library's previews are made away from the
    /// interface: asked for and taken while the session is held (by a frame, a save), and none of
    /// the interface's calls waits while they are made. (It drew each itself, the session held: a
    /// quarter to half a second a thumbnail on a tablet.) They are the pictures it drew.
    #[test]
    fn layer_thumbnails_and_brush_previews_come_without_the_interface_waiting() {
        let s = layers();
        let rows = s.drawing_layers();
        assert!(rows.len() >= 5 && rows.iter().any(|l| l.group), "{}", rows.len());
        let side = 1024;
        let t = Instant::now();
        let direct: Vec<_> = rows.iter().map(|l| s.drawing_layer_thumbnail(l.index, side, side)).collect();
        let before = t.elapsed();
        let view = s.brush_library();
        let brushes = view.brushes.len().min(6);
        let t = Instant::now();
        let previews: Vec<_> = (0..brushes).map(|i| s.brush_preview(view.shown, i as u32, 1150, 400)).collect();
        let before_brushes = t.elapsed();
        // asked for with the session held elsewhere: every call answers all the same
        let (told, heard) = std::sync::mpsc::channel();
        let held = s.shared.state.lock();
        let (asking, asked_rows, shown) = (Arc::clone(&s), rows.clone(), view.clone());
        std::thread::spawn(move || {
            let t = Instant::now();
            for l in &asked_rows {
                asking.want_picture(PictureKey::Layer { layer: l.id, width: side, height: side }, l.version);
            }
            for (i, b) in shown.brushes.iter().take(brushes).enumerate() {
                let key = PictureKey::Brush { collection: shown.shown, index: i as u32, width: 1150, height: 400 };
                asking.want_picture(key, b.version);
            }
            let none = asking.take_panel_pictures(PanelPictures::Layers).is_empty();
            let _ = told.send((t.elapsed(), none, asking.panel_pictures_pending(PanelPictures::Brushes)));
        });
        let (asked, none, pending) = heard.recv_timeout(Duration::from_secs(10)).expect("the interface waited");
        assert!(none && pending);
        drop(held);
        let (previewed, worst_brushes) = take_panel(&s, PanelPictures::Brushes);
        let (made, worst) = take_panel(&s, PanelPictures::Layers);
        println!(
            "{} thumbnails held the interface {before:?} before, {brushes} previews {before_brushes:?}",
            rows.len()
        );
        println!("now asked for in {asked:?}, its calls {:?} at most while they came", worst.max(worst_brushes));
        assert_eq!((made.len(), previewed.len()), (rows.len(), brushes));
        for (l, was) in rows.iter().zip(direct) {
            let m =
                made.iter().find(|m| m.key == PictureKey::Layer { layer: l.id, width: side, height: side }).unwrap();
            assert_eq!(m.version, l.version);
            assert!(m.picture == was && was.is_some(), "{}: the picture the panel drew", l.name);
        }
        for (i, was) in previews.into_iter().enumerate() {
            let is = |m: &&MadePicture| matches!(m.key, PictureKey::Brush { index, .. } if index as usize == i);
            let m = previewed.iter().find(is).unwrap();
            assert_eq!(m.version, view.brushes[i].version);
            assert!(m.picture == was && was.is_some(), "{}: the preview the library drew", view.brushes[i].name);
        }
        let one = (before / rows.len() as u32).min(before_brushes / brushes as u32);
        assert!(asked < one, "{asked:?} (one picture drawn: {one:?})");
        assert!(worst.max(worst_brushes) < one, "{worst:?} {worst_brushes:?} (one picture drawn: {one:?})");
    }

    /// A small picture comes at the version it was made at, also while the animation plays and the
    /// timeline's wait; one whose layer or brush is gone is let go of; and a layer moved, hidden or
    /// faded keeps its picture's version, while one painted on moves it on.
    #[test]
    fn a_panels_picture_is_told_with_its_own_version_and_one_gone_is_let_go() {
        let s = layers();
        let row = s.drawing_layers().into_iter().find(|l| !l.group).unwrap();
        let key = |layer| PictureKey::Layer { layer, width: 40, height: 40 };
        s.add_drawing();
        s.with(|st| st.editor.go_to_frame(1));
        s.play_pause();
        let cell = s.timeline().rows[0].cells[0].clone();
        s.want_picture(PictureKey::Drawing { row: 0, drawing: cell.id, frame: 0 }, cell.version);
        let shown = s.drawing_layers().into_iter().find(|l| !l.group).unwrap();
        s.want_picture(key(shown.id), 1);
        s.want_picture(key(u64::MAX), 1);
        s.want_picture(PictureKey::Brush { collection: 999, index: 0, width: 40, height: 20 }, 1);
        let (made, _) = take_panel(&s, PanelPictures::Layers);
        assert!(made.iter().all(|m| m.key == key(shown.id) && m.version != 1), "{made:?}");
        assert!(take_panel(&s, PanelPictures::Brushes).0.is_empty());
        assert!(!s.panel_pictures_pending(PanelPictures::Layers) && !s.panel_pictures_pending(PanelPictures::Brushes));
        assert!(s.pictures_pending(), "the timeline's still wait");
        s.play_pause();
        s.with(|st| st.editor.go_to_frame(1));
        let version = || s.drawing_layers().into_iter().find(|l| l.id == row.id).map(|l| l.version);
        assert_eq!(version(), Some(row.version));
        let change = |f: &dyn Fn(&mut tooncraft_engine::project::DrawingLayer)| {
            s.with(|st| {
                f(st.editor.current_drawing_mut().unwrap().layers.iter_mut().find(|l| l.id == row.id).unwrap())
            });
        };
        change(&|l| (l.visible, l.opacity, l.transform.position.x) = (false, 0.5, 300.0));
        assert_eq!(version(), Some(row.version), "only laid otherwise");
        change(&|l| l.pixels.paste(5, 5, 9, 9, &[255; 4 * 81]));
        assert_ne!(version(), Some(row.version));
    }

    #[test]
    fn asks_and_made_pictures_are_bounded() {
        let mut q = Pictures::default();
        for f in 0..1000 {
            q.ask(PictureKey::Group { row: 0, frame: f }, 1);
        }
        assert_eq!(q.wanted.len(), MOST_WANTED);
        // the latest kept
        assert_eq!(q.wanted.last().map(|w| w.0), Some(PictureKey::Group { row: 0, frame: 999 }));
        // asked again: one ask, moved to the front
        q.ask(PictureKey::Group { row: 0, frame: 800 }, 1);
        assert_eq!(q.wanted.len(), MOST_WANTED);
        assert_eq!(q.wanted.last().map(|w| w.0), Some(PictureKey::Group { row: 0, frame: 800 }));
        for f in 0..1000 {
            q.done(MadePicture { key: PictureKey::Group { row: 1, frame: f }, version: 1, picture: None });
        }
        assert_eq!(q.made.len(), MOST_MADE);
        assert_eq!(q.count, 1000);
    }
}
