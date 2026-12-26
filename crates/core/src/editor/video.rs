//! Media put into the timeline: Add Layer's Video (a movie taken in as a video with a clip of its
//! own, shown in the open clip as a symbol), Image (a picture as a one-frame clip shown the same
//! way, or as a pixel layer) and Image Sequence (pictures one a frame on a new row); the Library's
//! Videos and Audio Clips put in again; the video row's place on the timeline.
//!
//! A video taken in and its clip stay when the insert is undone (they were there before the
//! undo step began), as the Library keeps them.

use std::sync::Arc;

use tooncraft_engine::audio::{Pcm, Sound};
use tooncraft_engine::folders::FolderItem;
use tooncraft_engine::project::{Drawing, Id, Project};
use tooncraft_engine::projfile::Kind;
use tooncraft_engine::raster::Raster;
use tooncraft_engine::video::{self, Video};

use super::Editor;
use crate::editor::Step;
use crate::library_import::Picture;

/// Why a movie wasn't taken in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum VideoRefusal {
    /// Wider or taller than 4096 pixels.
    TooLarge,
    /// Not a movie the system reads (no picture track).
    Unreadable,
    /// One only ffmpeg reads here, and it isn't installed (on Linux and Macs).
    NeedsFfmpeg,
}

/// What the Library's import took in, and each movie it couldn't (its file's name and why).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TakenIn {
    pub clips: u32,
    /// Pictures placed as pixel layers.
    pub layers: u32,
    pub videos: u32,
    pub sounds: u32,
    pub failed: Vec<(String, VideoRefusal)>,
}

/// What a movie is, as the system read it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MovieFacts {
    pub size: (u32, u32),
    pub fps: f32,
    pub duration: f64,
    pub sound: bool,
}

impl MovieFacts {
    /// What the log says of movie `bytes` as the system read it: its facts, and the rate and
    /// length it is taken at where the movie's own boxes say better (see
    /// `tooncraft_engine::video::timing_of`); whether that leaves it no length (it isn't taken in).
    pub(crate) fn told(&self, bytes: &[u8]) -> (bool, String) {
        let mut line = format!(
            "a movie as the system read it: {} × {} pixels, {:.3} fps, {:.3} s, {}",
            self.size.0,
            self.size.1,
            self.fps,
            self.duration,
            if self.sound { "with sound" } else { "no sound" }
        );
        let (fps, duration) = video::timing_of(self.fps, self.duration, bytes);
        let lost = duration <= 0.0;
        if lost {
            line.push_str("; no length known, from the system or the movie: not taken in");
        } else if fps.to_bits() != self.fps.to_bits() || duration.to_bits() != self.duration.to_bits() {
            line.push_str(&format!("; taken as the movie itself says: {fps:.3} fps, {duration:.3} s"));
        }
        (lost, line)
    }
}

/// A new image sequence row's name, and a picture's row's (its clip's) name.
pub const SEQUENCE_ROW: &str = "Image Sequence";
pub const IMAGE_ROW: &str = "Image";

/// One file of an image sequence: a picture read, or an SVG file's bytes.
#[derive(Debug)]
pub(crate) enum SequenceFile {
    Picture(Picture),
    Svg(super::svg_import::SvgFile),
}

/// The name a file of `name` gives what is made of it: its name without its extension.
pub fn stem(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match base.rsplit_once('.') {
        Some((s, _)) if !s.is_empty() => s.to_owned(),
        _ => base.to_owned(),
    }
}

/// `picture`'s first frame as a layer's picture on a canvas `canvas`: shrunk to fit it when
/// larger (never enlarged), centred.
pub(super) fn placed_picture(picture: &Picture, canvas: (u32, u32)) -> Option<Raster> {
    let (rgba, _) = picture.frames.first()?;
    let (w, h) = (picture.width.max(1), picture.height.max(1));
    let (cw, ch) = (canvas.0.max(1), canvas.1.max(1));
    let img = image::RgbaImage::from_raw(w, h, rgba.clone())?;
    let k = if w <= cw && h <= ch { 1.0 } else { (cw as f32 / w as f32).min(ch as f32 / h as f32) };
    let img = if k < 1.0 {
        let (nw, nh) = (((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1));
        image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let premultiplied: Vec<u8> = img
        .as_raw()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, a]| {
            let m = |c: u8| ((u16::from(c) * u16::from(a) + 127) / 255) as u8;
            [m(r), m(g), m(b), a]
        })
        .collect();
    let mut r = Raster::new(cw, ch);
    let (x, y) = ((cw as i32 - img.width() as i32) / 2, (ch as i32 - img.height() as i32) / 2);
    r.paste(x, y, img.width(), img.height(), &premultiplied);
    Some(r)
}

impl Editor {
    /// A video's picture or sound arrived from the decoder: drawn again (no undo step).
    pub(crate) fn media_changed(&mut self) {
        self.changed();
    }

    /// Whether a video's picture the current frame shows is still being decoded (its symbols
    /// shown again to find out).
    pub(crate) fn videos_pending(&mut self) -> bool {
        self.show_symbols();
        self.symbol_pictures.pending
    }

    /// Whether the selected row is a video row.
    pub fn video_selected(&self) -> bool {
        self.clip().and_then(|c| c.layers.get(self.layer)).is_some_and(|r| r.is_video())
    }

    /// A movie taken in (Add Layer › Video): `bytes` named `name`, as the system read it. The
    /// video and its clip are made (a sound row of the movie's own sound in it when it has sound),
    /// then the clip goes into the open clip as the Library puts clips in: one undo step.
    pub fn import_video(&mut self, name: &str, bytes: Vec<u8>, facts: MovieFacts) -> Result<Id, VideoRefusal> {
        let (w, h) = facts.size;
        if w > video::MAX_SIDE || h > video::MAX_SIDE {
            return Err(VideoRefusal::TooLarge);
        }
        let name = stem(name);
        let id = self
            .project
            .add_video(&name, Arc::new(bytes), facts.size, facts.fps, facts.duration)
            .ok_or(VideoRefusal::Unreadable)?;
        if let Some(v) = self.project.videos.iter_mut().find(|v| v.id == id) {
            v.sound = facts.sound;
        }
        self.project.new_video_clip(id, facts.sound);
        self.insert_video(id);
        Ok(id)
    }

    /// Video `id` put into the open clip (the Library's Videos): its clip (the first named after
    /// it, else a new one: with a sound row when its movie has a sound track, whether or not a
    /// row played it when the project was read), as the Library puts clips in. One undo step.
    pub fn insert_video(&mut self, id: Id) -> bool {
        let clip = match self.project.video_clip_of(id) {
            Some(c) => c,
            None => {
                let sound = self
                    .project
                    .video(id)
                    .is_some_and(|v| v.sound || tooncraft_engine::export::movie::has_sound_track(&v.bytes));
                match self.project.new_video_clip(id, sound) {
                    Some(c) => c,
                    None => return false,
                }
            }
        };
        self.insert_clip(clip)
    }

    /// Sound `id` put in again (the Library's Audio Clips): a new sound row at the top holding all
    /// of it from the current frame, selected. One undo step.
    pub fn insert_sound(&mut self, id: Id) -> bool {
        let Some(s) = self.project.sounds.iter().find(|s| s.id == id && s.video.is_none()) else { return false };
        let (name, seconds) = (s.name.clone(), s.duration);
        let (start, length) = (self.frame.max(1), super::sound::frames_of(seconds, self.rate()));
        self.step(Step::SoundAdded, |e| {
            let mut row = e.project.new_sound_row(&name, id, start, length);
            if let Some(l) = row.drawings.first_mut().and_then(|d| d.layers.first_mut()) {
                l.name = String::new();
            }
            let Some(clip) = e.clip_mut() else { return false };
            clip.layers.insert(0, row);
            e.layer = 0;
            e.drawing_layer = 0;
            e.clear_secondary_in_step()
        })
    }

    /// A picture taken in (Add Layer › Image) named `name`: with `as_symbol` (Settings' Import
    /// Images as Symbols) a clip of its own, its size, the open clip's rate, its paper hidden, one
    /// row "Image" holding it on frame 1, put in as the Library puts clips in; else a pixel layer
    /// on a new row named after it, centred and shrunk to fit, put in the same place. One undo
    /// step.
    pub(crate) fn import_image(&mut self, name: &str, picture: &Picture, as_symbol: bool) -> bool {
        if as_symbol {
            let Some(id) = self.image_clip(name, picture) else { return false };
            return self.insert_picture_clip(id);
        }
        self.step(Step::Import, |e| e.place_picture(name, picture))
    }

    /// A clip of picture `picture` (from a file named `name`, after which it is named): its
    /// size, the open clip's rate, its paper hidden, one row "Image" holding its first frame on
    /// frame 1. No undo step of its own.
    fn image_clip(&mut self, name: &str, picture: &Picture) -> Option<Id> {
        let still: Vec<(Vec<u8>, u32)> = picture.frames.iter().take(1).map(|(p, _)| (p.clone(), 1)).collect();
        if still.is_empty() {
            return None;
        }
        let fps = self.fps();
        let id = self.project.picture_clip(&stem(name), (picture.width, picture.height), fps, &still);
        if let Some(s) = self.project.symbol_mut(id) {
            s.clip.background_visible = false;
            if let Some(row) = s.clip.layers.first_mut() {
                IMAGE_ROW.clone_into(&mut row.name);
            }
        }
        Some(id)
    }

    /// Picture `picture` (from a file named `name`) as a pixel layer on a new row named after it,
    /// right above the selected one, centred and shrunk to fit, from the current frame (or the
    /// first, as Settings say) for the default drawing length. No undo step of its own.
    pub(crate) fn place_picture(&mut self, name: &str, picture: &Picture) -> bool {
        let name = stem(name);
        let canvas = self.canvas_size();
        let Some(pixels) = placed_picture(picture, canvas) else { return false };
        let (frame, first) = (self.frame.max(1), self.first_frame_start);
        let length = self.drawing_length.max(1);
        let mut d = self.project.new_drawing(if first { 1 } else { frame }, length);
        if let Some(l) = d.layers.first_mut() {
            l.name.clone_from(&name);
            l.pixels = pixels;
        }
        self.add_media_row(&name, vec![d])
    }

    /// Pictures and SVG files taken in (Add Layer › Image Sequence), by their names' order: one
    /// new row "Image Sequence" right above the selected row, file k on frame k (from 1), a picture
    /// centred and shrunk to fit, an SVG file's shapes as path layers in a group over the drawing's
    /// layer (see `svg_import`); the row selected. One undo step; how many went in (those that
    /// can't be read are left out).
    pub(crate) fn import_image_sequence(&mut self, mut files: Vec<(String, SequenceFile)>) -> u32 {
        files.sort_by(|a, b| natural_cmp(&a.0, &b.0));
        let canvas = self.canvas_size();
        let mut count = 0;
        self.step(Step::Import, |e| {
            let mut drawings = Vec::new();
            for (name, file) in files {
                let frame = drawings.len() as u32 + 1;
                let d = match file {
                    SequenceFile::Picture(p) => placed_picture(&p, canvas).map(|pixels| {
                        let mut d = e.project.new_drawing(frame, 1);
                        if let Some(l) = d.layers.first_mut() {
                            l.pixels = pixels;
                        }
                        d
                    }),
                    SequenceFile::Svg(file) => e.svg_frame(&name, file, frame),
                };
                drawings.extend(d);
            }
            count = drawings.len() as u32;
            count > 0 && e.add_media_row(SEQUENCE_ROW, drawings)
        });
        count
    }

    /// A new row `name` holding `drawings`, right above the selected row, selected (inside a
    /// step).
    fn add_media_row(&mut self, name: &str, drawings: Vec<Drawing>) -> bool {
        let mut row = self.project.new_animation_layer(name);
        row.drawings = drawings;
        let at = self.layer;
        let Some(clip) = self.clip_mut() else { return false };
        let (place, depth) = super::groups::place_new(&clip.layers, at);
        row.depth = depth;
        clip.layers.insert(place.min(clip.layers.len()), row);
        self.layer = place;
        self.drawing_layer = 0;
        self.clear_secondary_in_step()
    }

    /// Video `id` renamed (the Library's Rename), no undo step.
    pub fn rename_video(&mut self, id: Id, name: &str) -> bool {
        let name = name.trim();
        let Some(v) = self.project.videos.iter_mut().find(|v| v.id == id).filter(|_| !name.is_empty()) else {
            return false;
        };
        if v.name == name {
            return false;
        }
        name.clone_into(&mut v.name);
        self.changed();
        true
    }

    /// Sound `id` renamed (the Library's Rename), no undo step.
    pub fn rename_sound(&mut self, id: Id, name: &str) -> bool {
        let name = name.trim();
        let Some(s) = self.project.sounds.iter_mut().find(|s| s.id == id && s.video.is_none()) else { return false };
        if name.is_empty() || s.name == name {
            return false;
        }
        name.clone_into(&mut s.name);
        self.changed();
        true
    }

    /// Videos and sounds `ids` taken out of the project (the Library's Delete): the clips, rows
    /// and symbols using them stay, showing and playing nothing of them. One undo step.
    pub(crate) fn delete_media(&mut self, ids: &[Id]) -> bool {
        self.step(Step::MediaDeleted, |e| {
            let mut any = false;
            for &id in ids {
                any |= e.project.delete_video(id);
                let before = e.project.sounds.len();
                e.project.sounds.retain(|s| s.id != id || s.video.is_some());
                any |= e.project.sounds.len() != before;
            }
            any
        })
    }

    /// The videos the Library lists, and the sounds (a video's own left out).
    pub(crate) fn library_videos(&self) -> impl Iterator<Item = &Video> {
        self.project.videos.iter()
    }

    pub(crate) fn library_sounds(&self) -> impl Iterator<Item = &Sound> {
        self.project.sounds.iter().filter(|s| s.video.is_none())
    }

    /// A movie the Library took in (`bytes` named `name`, as the system read it): the video, at
    /// the Videos tab's top level, and its clip (a sound row of the movie's own sound in it when
    /// it has sound) in the Library's open folder. No undo step of its own.
    pub(crate) fn library_add_video(
        &mut self,
        name: &str,
        bytes: Vec<u8>,
        facts: MovieFacts,
    ) -> Result<Id, VideoRefusal> {
        let (w, h) = facts.size;
        if w > video::MAX_SIDE || h > video::MAX_SIDE {
            return Err(VideoRefusal::TooLarge);
        }
        let id = self
            .project
            .add_video(&stem(name), Arc::new(bytes), facts.size, facts.fps, facts.duration)
            .ok_or(VideoRefusal::Unreadable)?;
        if let Some(v) = self.project.videos.iter_mut().find(|v| v.id == id) {
            v.sound = facts.sound;
        }
        if let Some(clip) = self.project.new_video_clip(id, facts.sound) {
            let (open, now) = (self.open_folder(), crate::unix_now_ms());
            self.project.move_to_folder(&[FolderItem::Clip(clip)], open, now);
        }
        Ok(id)
    }

    /// A sound the Library took in, kept as a 44.1 kHz WAV file in its open folder; its id. No
    /// undo step of its own.
    pub(crate) fn library_add_sound(&mut self, name: &str, pcm: &Pcm) -> Option<Id> {
        let id = self.add_sound(name, pcm)?;
        let (open, now) = (self.open_folder(), crate::unix_now_ms());
        let item = FolderItem::Kept(self.project.file.uuid(Kind::Object, id));
        self.project.move_to_folder(&[item], open, now);
        Some(id)
    }

    /// A picture the Library took in as a clip of its own in its open folder: a still one as Add
    /// Layer › Image makes it, an animated one a drawing a frame, each as long as it showed (its
    /// size, the open clip's rate); its id. No undo step of its own.
    pub(crate) fn library_add_picture(&mut self, name: &str, picture: &Picture) -> Option<Id> {
        let id = if picture.frames.len() > 1 {
            let fps = self.fps();
            let frames: Vec<(Vec<u8>, u32)> = picture
                .frames
                .iter()
                .map(|(px, ms)| (px.clone(), crate::library_import::frames_for(*ms, fps)))
                .collect();
            let name = crate::library_import::clip_name(name);
            self.project.picture_clip(&name, (picture.width, picture.height), fps, &frames)
        } else {
            self.image_clip(name, picture)?
        };
        let (open, now) = (self.open_folder(), crate::unix_now_ms());
        self.project.move_to_folder(&[FolderItem::Clip(id)], open, now);
        Some(id)
    }

    /// Several files the Library took in (several picked at once): pictures as clips in its open
    /// folder, or with `as_symbols` off (Settings' Import Images as Symbols) still pictures as
    /// pixel layers on new rows in the open clip; movies as videos with their clips; sounds kept as
    /// 44.1 kHz WAV files. Nothing else goes into the open clip. One undo step.
    pub(crate) fn library_take_in(
        &mut self,
        pictures: &[(String, Picture)],
        movies: Vec<(String, Vec<u8>, MovieFacts)>,
        sounds: Vec<(String, Pcm)>,
        as_symbols: bool,
    ) -> TakenIn {
        let mut out = TakenIn::default();
        if pictures.is_empty() && movies.is_empty() && sounds.is_empty() {
            return out;
        }
        self.step(Step::Import, |e| {
            for (name, picture) in pictures {
                if as_symbols || picture.frames.len() > 1 {
                    if e.library_add_picture(name, picture).is_some() {
                        out.clips += 1;
                    }
                } else if e.place_picture(name, picture) {
                    out.layers += 1;
                }
            }
            for (name, bytes, facts) in movies {
                match e.library_add_video(&name, bytes, facts) {
                    Ok(_) => out.videos += 1,
                    Err(why) => out.failed.push((name, why)),
                }
            }
            for (name, pcm) in sounds {
                if e.library_add_sound(&name, &pcm).is_some() {
                    out.sounds += 1;
                }
            }
            out.clips + out.layers + out.videos + out.sounds > 0
        });
        self.changed();
        out
    }

    /// The videos' sounds waiting to be read from their movies: the sound's id, the video's file
    /// name and movie.
    pub fn video_sounds_to_decode(&self) -> Vec<(Id, String, Arc<Vec<u8>>)> {
        let p: &Project = &self.project;
        p.sounds
            .iter()
            .filter(|s| s.pcm.is_none())
            .filter_map(|s| {
                let v = p.video(s.video?)?;
                Some((s.id, p.file.uuid(tooncraft_engine::projfile::Kind::Object, v.id), v.bytes.clone()))
            })
            .collect()
    }
}

/// Names in the order a person counts them: runs of digits by their value ("2" before "10").
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                    let mut s = String::new();
                    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
                        s.push(c);
                        it.next();
                    }
                    s
                };
                let (m, n) = (take(&mut x), take(&mut y));
                let (m, n) = (m.trim_start_matches('0'), n.trim_start_matches('0'));
                let order = m.len().cmp(&n.len()).then_with(|| m.cmp(n));
                if order != std::cmp::Ordering::Equal {
                    return order;
                }
            }
            (Some(c), Some(d)) => {
                let order = c.to_lowercase().cmp(d.to_lowercase());
                if order != std::cmp::Ordering::Equal {
                    return order;
                }
                x.next();
                y.next();
            }
        }
    }
}

#[cfg(test)]
mod tests;
