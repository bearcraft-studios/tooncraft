//! Videos: the movie files a project holds, the clips that show them, and the pictures shown.
//!
//! A project keeps each video as a QuickTime movie with a few facts about it: its name, its
//! picture's size, its frame rate (not always whole) and its length in seconds. Taking a video in
//! makes the video and a clip of its own, the video's size and rate, named after it, whose paper is
//! hidden: a video row on top (one cell over the clip; frame `f` shows the movie `(f − 1) / fps`
//! seconds in, filling the clip's canvas, while `f` is within its `trunc(seconds × fps)` frames)
//! and, when the movie has sound, a sound row "Audio" playing the movie's own sound over the same
//! frames. The clip's file name is the video's, a slash and its own. Scenes show the clip as any
//! other, through symbol layers; several of them share one clip.
//!
//! The movie itself is decoded by the system: each video is given a [`FrameSource`] that hands its
//! pictures over, decoded ahead where it can (the canvas shows what is ready and asks for the rest)
//! or at once where a picture must be had (exports).

use std::fmt;
use std::sync::Arc;

use crate::audio::{Sound, SoundType};
use crate::colour::Rgba;
use crate::project::{AnimationLayer, Clip, Drawing, Id, MAX_FPS, MIN_FPS, Project};
use crate::projfile::{Kind, random_uuid};
use crate::raster::Raster;
use crate::symbol::Symbol;

/// The widest and tallest video taken in.
pub const MAX_SIDE: u32 = 4096;
/// A video row's name.
pub const ROW_NAME: &str = "Video";
/// The sound row a video's clip holds when its movie has sound.
pub const SOUND_ROW_NAME: &str = "Audio";
/// The name a video taken in without one gets.
pub const UNNAMED: &str = "Video Clip";
/// The rate a movie that names none is taken at.
pub const DEFAULT_FPS: f32 = 30.0;

/// Where a video's pictures come from.
pub trait FrameSource: Send + Sync {
    /// Picture `index` (from 0) straight from the movie, premultiplied (as every layer's
    /// picture). With `wait`, decoded now if it isn't yet; without, the picture if it is ready, else
    /// (once asked for, to be ready soon) the nearest one that is, marked as not the one wanted.
    fn picture(&self, index: u32, wait: bool) -> Option<(Arc<Raster>, bool)>;

    /// As [`FrameSource::picture`] without waiting, for a frame drawn ahead of the one shown: asks
    /// for nothing (the frame shown says what is decoded, and in which order).
    fn ready(&self, index: u32) -> Option<(Arc<Raster>, bool)> {
        self.picture(index, false)
    }
}

/// A video the project holds.
#[derive(Clone)]
pub struct Video {
    pub id: Id,
    pub name: String,
    /// The picture's size in pixels, upright.
    pub width: u32,
    pub height: u32,
    /// Pictures a second, as the movie names it, and how long it lasts (seconds).
    pub fps: f32,
    pub duration: f64,
    /// The movie file.
    pub bytes: Arc<Vec<u8>>,
    /// Its movie has sound (its clip gets a sound row of it); not kept in files but by that row.
    pub sound: bool,
    /// Its pictures, once the system can decode them.
    pub source: Option<Arc<dyn FrameSource>>,
}

impl PartialEq for Video {
    fn eq(&self, other: &Video) -> bool {
        self.id == other.id
            && self.name == other.name
            && (self.width, self.height) == (other.width, other.height)
            && self.fps.to_bits() == other.fps.to_bits()
            && self.duration.to_bits() == other.duration.to_bits()
            && self.sound == other.sound
            && (Arc::ptr_eq(&self.bytes, &other.bytes) || self.bytes == other.bytes)
    }
}

impl fmt::Debug for Video {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Video")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("size", &(self.width, self.height))
            .field("fps", &self.fps)
            .field("duration", &self.duration)
            .field("bytes", &self.bytes.len())
            .field("source", &self.source.is_some())
            .finish()
    }
}

/// How much longer than the length a system names the movie's own boxes must say it lasts for
/// theirs to be taken: half as long again, and half a second more (a system reading a movie in
/// fragments may give its first fragment's length alone).
const LONGER_BY: (f64, f64) = (1.5, 0.5);

/// The rate and length a video of movie `bytes` runs at, from what a system (or a file) names,
/// `fps` and `duration`: as named, but where the movie's own boxes name them (see
/// [`crate::export::movie::read_timing`]) a rate not named (nothing above 0) is theirs, and a
/// length not named, or far shorter than theirs (see [`LONGER_BY`]), is theirs. A rate named by
/// neither is [`DEFAULT_FPS`]; a length, 0.
pub fn timing_of(fps: f32, duration: f64, bytes: &[u8]) -> (f32, f64) {
    let given = |v: f64| v.is_finite() && v > 0.0;
    let own = crate::export::movie::read_timing(bytes);
    let fps = if given(f64::from(fps)) {
        fps
    } else {
        own.and_then(|t| t.fps).filter(|f| given(*f)).map_or(DEFAULT_FPS, |f| f as f32)
    };
    let duration = match own.map(|t| t.seconds).filter(|s| given(*s)) {
        Some(s) if !given(duration) || (s > duration * LONGER_BY.0 && s - duration > LONGER_BY.1) => s,
        _ if given(duration) => duration,
        _ => 0.0,
    };
    (fps, duration)
}

impl Video {
    /// A video of `bytes` (a movie) with its facts, its rate and length where the movie's own
    /// boxes say better (see [`timing_of`]).
    pub fn new(id: Id, name: &str, bytes: Arc<Vec<u8>>, size: (u32, u32), fps: f32, duration: f64) -> Video {
        let (fps, duration) = timing_of(fps, duration, &bytes);
        Video {
            id,
            name: name.to_owned(),
            width: size.0.max(1),
            height: size.1.max(1),
            fps,
            duration,
            bytes,
            sound: false,
            source: None,
        }
    }

    /// How many frames its clip shows it on: its whole frames, `trunc(seconds × fps)`.
    pub fn frames(&self) -> u32 {
        let n = (self.duration * f64::from(self.fps)).trunc();
        if n.is_finite() { n.clamp(0.0, f64::from(u32::MAX)) as u32 } else { 0 }
    }

    /// The picture its clip's frame `frame` (from 1) shows: none past its frames.
    pub fn index_at(&self, frame: u32) -> Option<u32> {
        (1..=self.frames()).contains(&frame).then(|| frame - 1)
    }

    /// When picture `index` starts, seconds into the movie.
    pub fn seconds_of(&self, index: u32) -> f64 {
        f64::from(index) / f64::from(self.fps)
    }

    /// The rate its clip runs at: the movie's, whole.
    pub fn clip_fps(&self) -> u32 {
        (self.fps.round() as u32).clamp(MIN_FPS, MAX_FPS)
    }

    /// What `"<w> x <h>px <fps>fps"` the Library says of it.
    pub fn info(&self) -> String {
        let fps = f64::from(self.fps);
        let fps = if (fps - fps.round()).abs() < 1e-3 { format!("{}", fps.round()) } else { format!("{fps:.2}") };
        format!("{} x {}px {}fps", self.width, self.height, fps)
    }

    /// The picture its clip shows at frame `frame` on a canvas `canvas` (the clip's): the movie's
    /// picture filling it; a clear one past its frames or while there is none. With `wait`, decoded
    /// now; the flag says whether the picture shown is the one wanted (else a neighbour, for now).
    pub fn picture_at(&self, frame: u32, canvas: (u32, u32), wait: bool) -> (Raster, bool) {
        self.filled_from(frame, canvas, |source, index| source.picture(index, wait))
    }

    /// As [`Video::picture_at`], for a frame drawn ahead of the one shown (see
    /// [`FrameSource::ready`]).
    pub fn picture_ready_at(&self, frame: u32, canvas: (u32, u32)) -> (Raster, bool) {
        self.filled_from(frame, canvas, |source, index| source.ready(index))
    }

    fn filled_from(
        &self,
        frame: u32,
        canvas: (u32, u32),
        give: impl FnOnce(&dyn FrameSource, u32) -> Option<(Arc<Raster>, bool)>,
    ) -> (Raster, bool) {
        let (w, h) = (canvas.0.max(1), canvas.1.max(1));
        let Some(index) = self.index_at(frame) else { return (Raster::new(w, h), true) };
        let Some(source) = &self.source else { return (Raster::new(w, h), true) };
        match give(source.as_ref(), index) {
            Some((p, exact)) => (filling(&p, (w, h)), exact),
            None => (Raster::new(w, h), false),
        }
    }
}

/// `picture` made to fill `canvas`, scaled when its size isn't the canvas's.
fn filling(picture: &Raster, canvas: (u32, u32)) -> Raster {
    if (picture.width(), picture.height()) == canvas {
        return picture.clone();
    }
    let mut bytes = Vec::new();
    crate::export::render::resample(picture, canvas.0, canvas.1, false, &mut bytes);
    let mut r = Raster::new(canvas.0, canvas.1);
    r.paste(0, 0, canvas.0, canvas.1, &bytes);
    r
}

impl Project {
    /// Video `id`.
    pub fn video(&self, id: Id) -> Option<&Video> {
        self.videos.iter().find(|v| v.id == id)
    }

    /// A video taken in: the movie `bytes`, `size` pixels at `fps` for `duration` seconds (a
    /// length or rate not given: the movie's own, see [`Video::new`]), named `name`. None when it
    /// is wider or taller than [`MAX_SIDE`], or no length is known for it (its clip would show
    /// nothing).
    pub fn add_video(
        &mut self,
        name: &str,
        bytes: Arc<Vec<u8>>,
        size: (u32, u32),
        fps: f32,
        duration: f64,
    ) -> Option<Id> {
        if size.0 > MAX_SIDE || size.1 > MAX_SIDE || size.0 == 0 || size.1 == 0 {
            return None;
        }
        let name = if name.trim().is_empty() { UNNAMED } else { name.trim() };
        let video = Video::new(0, name, bytes, size, fps, duration);
        if video.duration <= 0.0 {
            return None;
        }
        let id = self.new_id();
        self.videos.push(Video { id, ..video });
        Some(id)
    }

    /// A new video row showing video `video` on a canvas of `canvas` pixels: one drawing over its
    /// frames (one at least) holding the layer its pictures are given to.
    pub fn new_video_row(&mut self, video: Id, canvas: (u32, u32)) -> AnimationLayer {
        let frames = self.video(video).map_or(1, Video::frames).max(1);
        let mut row = self.new_animation_layer(ROW_NAME);
        let mut layer = self.new_drawing_layer("");
        layer.pixels = Raster::new(canvas.0.max(1), canvas.1.max(1));
        row.drawings = vec![Drawing { id: self.new_id(), start: 1, length: frames, layers: vec![layer] }];
        row.video = Some(video);
        row
    }

    /// The clip a video is shown through: the first whose file name starts with the video's.
    pub fn video_clip_of(&self, video: Id) -> Option<Id> {
        let prefix = format!("{}/", self.file.uuid(Kind::Object, video));
        self.symbols.iter().map(|s| s.clip.id).find(|&c| self.file.uuid(Kind::Object, c).starts_with(&prefix))
    }

    /// The video a clip shows, by its file name (a video's clip is named after it).
    pub fn video_of_clip(&self, clip: Id) -> Option<Id> {
        let name = self.file.uuid(Kind::Object, clip);
        let (video, _) = name.split_once('/')?;
        self.videos.iter().map(|v| v.id).find(|&v| self.file.uuid(Kind::Object, v) == video)
    }

    /// A new clip for video `video`: its size and rate, named after it, its paper hidden; its video
    /// row on top and, with `sound`, a sound row "Audio" of the movie's own sound under it over the
    /// same frames. Its file name is the video's, a slash and a new one. Its id; none without the
    /// video.
    pub fn new_video_clip(&mut self, video: Id, sound: bool) -> Option<Id> {
        let v = self.video(video)?.clone();
        if let Some(x) = self.videos.iter_mut().find(|x| x.id == video) {
            x.sound |= sound;
        }
        let size = (v.width, v.height);
        let mut layers = vec![self.new_video_row(video, size)];
        if sound {
            let sound_id = self.new_id();
            let mut s = Sound::new(sound_id, &v.name, SoundType::M4a, Vec::new());
            s.bytes = v.bytes.clone();
            s.video = Some(video);
            s.duration = v.duration;
            self.sounds.push(s);
            let mut row = self.new_sound_row(SOUND_ROW_NAME, sound_id, 1, v.frames().max(1));
            if let Some(l) = row.drawings.first_mut().and_then(|d| d.layers.first_mut()) {
                l.name = String::new();
            }
            layers.push(row);
        }
        let id = self.new_id();
        let clip = Clip {
            id,
            name: v.name.clone(),
            fps: v.clip_fps(),
            layers,
            background: Rgba::WHITE,
            background_visible: false,
            background_infinite: false,
            background_in_symbols: false,
            paper: Default::default(),
            thumbnail_frame: 1,
            hierarchy: Default::default(),
            markers: Vec::new(),
            exact_fps: crate::project::exact_rate(f64::from(v.fps)),
        };
        self.symbols.push(Symbol { clip: clip.into(), width: size.0, height: size.1 });
        let name = format!("{}/{}", self.file.uuid(Kind::Object, video), random_uuid());
        self.file.assign(Kind::Object, id, name);
        Some(id)
    }

    /// Takes video `id` out of the project (the Library's Delete): its clip and the symbols showing
    /// it stay, showing nothing of it. Whether there was one.
    pub fn delete_video(&mut self, id: Id) -> bool {
        let before = self.videos.len();
        self.videos.retain(|v| v.id != id);
        self.videos.len() != before
    }

    /// Video `video`'s own sound in its clips as a video kept with a length of `was` frames left it
    /// (a sound row "Audio" made that long: one drawing from frame 1 for `was` frames playing the
    /// movie's own sound), made as long as the video's frames now. Whether any was.
    pub fn lengthen_own_sound(&mut self, video: Id, was: u32) -> bool {
        let Some(frames) = self.video(video).map(Video::frames).filter(|f| *f > was) else { return false };
        let own: Vec<Id> = self.sounds.iter().filter(|s| s.video == Some(video)).map(|s| s.id).collect();
        let prefix = format!("{}/", self.file.uuid(Kind::Object, video));
        let clips: Vec<Id> = self
            .symbols
            .iter()
            .map(|s| s.clip.id)
            .filter(|&c| self.file.uuid(Kind::Object, c).starts_with(&prefix))
            .collect();
        let mut any = false;
        for clip in clips {
            let Some(s) = self.symbol_mut(clip) else { continue };
            for row in s.clip.layers.iter_mut().filter(|r| r.sound) {
                let [d] = row.drawings.as_mut_slice() else { continue };
                let plays_own = d.layers.iter().any(|l| l.audio.as_ref().is_some_and(|a| own.contains(&a.sound)));
                if plays_own && (d.start, d.length) == (1, was) {
                    d.length = frames;
                    any = true;
                }
            }
        }
        any
    }

    /// Video `id`'s own sound, if a clip plays it.
    pub fn video_sound(&self, id: Id) -> Option<&Sound> {
        self.sounds.iter().find(|s| s.video == Some(id))
    }
}

#[cfg(test)]
mod tests;
