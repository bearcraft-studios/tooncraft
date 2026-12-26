//! Sound rows on the timeline: sounds taken in (kept as 44.1 kHz WAV files, each a new sound row at
//! the top holding it from the current frame), their pieces muted, turned up or down, moved into
//! their sound and split, the Properties panel's Audio card, the waveforms their cells show, and
//! what playback's sound needs of the editor.

use crate::editor::Step;
use std::sync::Arc;

use tooncraft_engine::audio::mix::Piece;
use tooncraft_engine::audio::{self, Pcm, Sound, SoundType, wav};
use tooncraft_engine::playback::LoopMode;
use tooncraft_engine::project::{Drawing, Id};

use super::Editor;

/// What playback's sound follows of the editor: whether it plays, where, at what rate, over which
/// frames and how it loops.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cue {
    pub playing: bool,
    pub frame: u32,
    pub scene: usize,
    pub open: Option<Id>,
    /// The clip's frames a second, whole or not.
    pub rate: f64,
    /// The frames playback runs over (first and last).
    pub range: (u32, u32),
    pub looping: Option<LoopMode>,
    /// Playback's run (a new one each start, and each move while playing).
    pub run: u64,
}

/// What playback runs over: the scene, the clip open in it, the frames, the loop and the rate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PlayKey {
    scene: usize,
    open: Option<Id>,
    range: (u32, u32),
    looping: Option<LoopMode>,
    rate: f64,
}

impl PlayKey {
    fn of(cue: &Cue) -> PlayKey {
        PlayKey { scene: cue.scene, open: cue.open, range: cue.range, looping: cue.looping, rate: cue.rate }
    }
}

/// The longest a piece taken in runs, frames.
const MOST_FRAMES: u32 = 100_000;

/// The name a sound taken in without one gets.
pub const UNNAMED: &str = "Unnamed Audio";

/// The frames a piece of a sound of `seconds` runs at `rate` frames a second (whole or not): the
/// whole frames it fills, one at least.
pub fn frames_of(seconds: f64, rate: f64) -> u32 {
    let rate = if rate.is_finite() { rate.max(1.0) } else { 1.0 };
    let f = (seconds.max(0.0) * rate + 1e-9).floor();
    if f.is_finite() { (f as u32).clamp(1, MOST_FRAMES) } else { 1 }
}

/// What the Volume slider's label says: "Muted" at its low end, else the whole decibels.
pub fn volume_label(db: f32) -> String {
    if db <= audio::MUTED { "Muted".to_owned() } else { format!("{} dB", db.round() as i32) }
}

/// The Properties panel's Audio card for the selected piece of sound.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SoundCard {
    /// Its volume (decibels; the slider runs from −30, "Muted", to +10) and what its label says.
    pub volume: f32,
    pub volume_label: String,
    pub volume_min: f32,
    pub volume_max: f32,
    /// How many frames into its sound it starts, and the most the slider goes to (its length).
    pub offset: u32,
    pub offset_max: u32,
}

/// Gives the sounds of `to` that aren't decoded the samples those of `from` with the same id have
/// (undo brings back a project from before they were).
pub(super) fn carry_decoded(from: &[Sound], to: &mut [Sound]) {
    for s in to.iter_mut().filter(|s| s.pcm.is_none()) {
        if let Some(done) = from.iter().find(|f| f.id == s.id && f.pcm.is_some()) {
            s.pcm.clone_from(&done.pcm);
            s.peaks.clone_from(&done.peaks);
            (s.channels, s.rate, s.duration) = (done.channels, done.rate, done.duration);
        }
    }
}

/// A sound file's samples as kept: 16-bit, at 44.1 kHz, its channels (two at most) kept.
pub fn kept_form(pcm: &Pcm) -> Pcm {
    pcm.resampled(audio::RATE)
}

impl Editor {
    pub(crate) fn sound_cue(&self) -> Cue {
        let (rate, len) = (self.rate(), self.length());
        let looping = self.looping.enabled.then_some(self.looping.mode);
        Cue {
            playing: self.player.is_playing(),
            frame: self.frame,
            scene: self.scene,
            open: self.open_symbol(),
            rate,
            range: self.looping.range(len),
            looping,
            run: self.player.run(),
        }
    }

    /// What playback runs over now.
    pub(crate) fn play_key_now(&self) -> PlayKey {
        PlayKey::of(&self.sound_cue())
    }

    /// After a command, at time `now`: while playing, a frame moved by anything but playback (a
    /// tap on the timeline, scrubbing) or a change to what playback runs over (the loop, the
    /// clip's length or rate) starts a new run from the frame shown, for the sound to start again
    /// there with it. What playback's sound follows then.
    pub(crate) fn keep_playback_in_step(&mut self, now: f64) -> Cue {
        let mut cue = self.sound_cue();
        if !cue.playing {
            self.play_key = None;
            return cue;
        }
        let key = PlayKey::of(&cue);
        let moved = self.frame != self.player.shown();
        if self.play_key != Some(key) || moved {
            if self.play_key.is_some() {
                crate::applog::trail("playback", &format!("moved to frame {} while playing", self.frame));
                self.player.moved(now, self.frame, cue.rate);
                cue.run = self.player.run();
            }
            self.play_key = Some(key);
        }
        cue
    }

    /// The sound goes out through another output from time `now`: while playing, a new run from
    /// the frame shown, for the sound to start there with it.
    pub(crate) fn playback_on_new_output(&mut self, now: f64) {
        if self.player.is_playing() && self.play_key.is_some() {
            let rate = self.rate();
            self.player.moved(now, self.frame, rate);
        }
    }

    /// Playback's run and the frames it has stepped in it.
    pub(crate) fn playback_place(&self) -> (u64, u64) {
        (self.player.run(), self.player.steps())
    }

    /// The open clip's pieces of sound, as playback hears them.
    pub(crate) fn sound_pieces(&self) -> Vec<Piece> {
        self.clip().map(|c| crate::sound::pieces(&self.project, c)).unwrap_or_default()
    }

    /// The open clip's sound on frame `frame` alone, as a step of scrubbing hears it.
    pub(crate) fn sound_pieces_at(&self, frame: u32) -> Vec<Piece> {
        self.clip().map(|c| crate::sound::pieces_in(&self.project, c, frame, frame)).unwrap_or_default()
    }

    /// Whether the open clip has sound: a sound row, or one in a symbol it shows.
    pub fn has_sound(&self) -> bool {
        self.clip().is_some_and(|c| crate::sound::has_sound(&self.project, c))
    }

    /// Takes in a sound (`pcm`, its samples, named `name`): kept as a 44.1 kHz WAV file, placed
    /// from the current frame for as many whole frames as it lasts, on a new sound row at the top
    /// (selected), or with `into_selected` in the selected sound row when it has room there. False
    /// when there is nothing to take.
    pub fn import_sound(&mut self, name: &str, pcm: &Pcm, into_selected: bool) -> bool {
        if pcm.frames() == 0 {
            return false;
        }
        let name = if name.trim().is_empty() { UNNAMED.to_owned() } else { name.trim().to_owned() };
        let seconds = pcm.seconds();
        self.step(Step::SoundAdded, |e| {
            let Some(id) = e.add_sound(&name, pcm) else { return false };
            let (start, length) = (e.frame.max(1), frames_of(seconds, e.rate()));
            let end = start.saturating_add(length - 1);
            // into the selected sound row when nothing there is in the way
            let fits = into_selected
                && e.clip().and_then(|c| c.layers.get(e.layer)).is_some_and(|r| {
                    r.sound && !r.locked && r.drawings.iter().all(|d| d.end() < start || d.start > end)
                });
            if fits {
                let d = e.project.new_sound_drawing("", id, start, length);
                let at = e.layer;
                let Some(row) = e.clip_mut().and_then(|c| c.layers.get_mut(at)) else { return false };
                let place = row.drawings.iter().position(|x| x.start > start).unwrap_or(row.drawings.len());
                row.drawings.insert(place, d);
                return true;
            }
            let mut row = e.project.new_sound_row(&name, id, start, length);
            if let Some(l) = row.drawings.first_mut().and_then(|d| d.layers.first_mut()) {
                l.name = String::new();
            }
            let Some(clip) = e.clip_mut() else { return false };
            clip.layers.insert(0, row);
            e.layer = 0;
            true
        })
    }

    /// Sound `pcm` named `name` kept in the project as a 44.1 kHz WAV file (on no row); its id,
    /// none when it holds nothing.
    pub(crate) fn add_sound(&mut self, name: &str, pcm: &Pcm) -> Option<Id> {
        if pcm.frames() == 0 {
            return None;
        }
        let name = if name.trim().is_empty() { UNNAMED.to_owned() } else { name.trim().to_owned() };
        let kept = kept_form(pcm);
        let id = self.project.new_id();
        let mut sound = Sound::new(id, &name, SoundType::Wav, Vec::new());
        sound.bytes = Arc::new(wav::encode(&kept));
        // (its samples read where the file holds them, not kept again beside it)
        sound.set_pcm(audio::decode_kept(&sound.bytes).unwrap_or(kept));
        sound.duration = pcm.seconds();
        self.project.sounds.push(sound);
        Some(id)
    }

    /// The sounds still waiting to be decoded (kinds the engine doesn't read, from older files):
    /// their ids, kinds and files.
    pub fn sounds_to_decode(&self) -> Vec<(Id, SoundType, Arc<Vec<u8>>)> {
        self.project.sounds.iter().filter(|s| s.pcm.is_none()).map(|s| (s.id, s.kind, s.bytes.clone())).collect()
    }

    /// The samples the system decoded sound `id` to (no undo step: nothing the user did).
    pub fn sound_decoded(&mut self, id: Id, pcm: Pcm) -> bool {
        let Some(s) = self.project.sounds.iter_mut().find(|s| s.id == id && s.pcm.is_none()) else { return false };
        if pcm.frames() == 0 {
            return false;
        }
        s.set_pcm(kept_form(&pcm));
        self.changed();
        true
    }

    /// A sound row's mute (its speaker in the row's header).
    pub fn set_row_muted(&mut self, index: usize, muted: bool) -> bool {
        self.edit_row(Step::Mute, index, |r| r.sound && std::mem::replace(&mut r.muted, muted) != muted)
    }

    /// The selected sound row's piece on the current frame: its row and drawing indices.
    fn current_piece(&self) -> Option<(usize, usize)> {
        let row = self.clip()?.layers.get(self.layer).filter(|r| r.sound)?;
        let d = row.drawing_at(self.frame)?;
        row.drawings.get(d)?.layers.iter().any(|l| l.audio.is_some()).then_some((self.layer, d))
    }

    fn piece(&self, (r, d): (usize, usize)) -> Option<&Drawing> {
        self.clip()?.layers.get(r)?.drawings.get(d)
    }

    /// Whether the frames bar's Split Audio Clip shows: the selected row is a sound row with a
    /// piece on the current frame.
    pub fn can_split_sound(&self) -> bool {
        self.current_piece().is_some()
    }

    /// Split Audio Clip: the piece under the current frame cut there (nothing on its first frame),
    /// the second part going on into the sound where the first stops.
    pub fn split_sound(&mut self) -> bool {
        let Some((r, i)) = self.current_piece() else { return false };
        let frame = self.frame;
        if self.piece((r, i)).is_none_or(|d| d.start >= frame) {
            return false;
        }
        self.step(Step::SoundSplit, |e| {
            let Some(first) = e.piece((r, i)).cloned() else { return false };
            let mut second = e.project.copy_drawing(&first);
            let moved = frame - first.start;
            second.start = frame;
            second.length = first.end() - frame + 1;
            for l in &mut second.layers {
                if let Some(a) = l.audio.as_mut() {
                    a.offset = a.offset.saturating_add(moved);
                }
                // its keys stay where they were heard
                l.keyframes.shift(-i64::from(moved));
            }
            let Some(row) = e.clip_mut().and_then(|c| c.layers.get_mut(r)) else { return false };
            let Some(d) = row.drawings.get_mut(i) else { return false };
            d.length = moved;
            row.drawings.insert(i + 1, second);
            true
        })
    }

    /// The Audio card for the selected sound row's piece on the current frame.
    pub fn sound_card(&self) -> Option<SoundCard> {
        let d = self.piece(self.current_piece()?)?;
        let local = i64::from(self.frame) - i64::from(d.start);
        let (l, a) = d.layers.iter().find_map(|l| Some((l, l.audio.as_ref()?)))?;
        let volume = l.keyframes.float_at(audio::VOLUME, local).unwrap_or(a.volume);
        Some(SoundCard {
            volume,
            volume_label: volume_label(volume),
            volume_min: audio::MUTED,
            volume_max: audio::LOUDEST,
            offset: a.offset,
            offset_max: d.length,
        })
    }

    /// The Audio card's Volume: the piece's (a key at the current frame where it has keys).
    pub fn set_sound_volume(&mut self, db: f32) -> bool {
        let Some((r, i)) = self.current_piece() else { return false };
        if !db.is_finite() {
            return false;
        }
        let db = db.clamp(audio::QUIETEST, audio::LOUDEST);
        let frame = self.frame;
        let key = ("sound volume", self.piece((r, i)).map_or(0, |d| d.id));
        self.step_merging(Step::Volume, key, |e| {
            let Some(d) = e.clip_mut().and_then(|c| c.layers.get_mut(r)).and_then(|row| row.drawings.get_mut(i)) else {
                return false;
            };
            let local = i64::from(frame) - i64::from(d.start);
            let mut changed = false;
            for l in &mut d.layers {
                let Some(a) = l.audio.as_mut() else { continue };
                match l.keyframes.channel_mut(audio::VOLUME, tooncraft_engine::keyframes::FLOAT) {
                    Some(c) if !c.keys.is_empty() => {
                        let easing = tooncraft_engine::easing::Easing::default();
                        c.set(local, tooncraft_engine::keyframes::KeyValue::Float(db), &easing);
                        changed = true;
                    }
                    _ => changed |= std::mem::replace(&mut a.volume, db) != db,
                }
            }
            changed
        })
    }

    /// The Audio card's Offset: how many frames into its sound the piece starts.
    pub fn set_sound_offset(&mut self, frames: f32) -> bool {
        let Some((r, i)) = self.current_piece() else { return false };
        if !frames.is_finite() {
            return false;
        }
        let offset = frames.max(0.0).trunc().min(u32::MAX as f32) as u32;
        let key = ("sound offset", self.piece((r, i)).map_or(0, |d| d.id));
        self.step_merging(Step::SoundOffset, key, |e| {
            e.clip_mut().and_then(|c| c.layers.get_mut(r)).and_then(|row| row.drawings.get_mut(i)).is_some_and(|d| {
                let mut changed = false;
                for a in d.layers.iter_mut().filter_map(|l| l.audio.as_mut()) {
                    changed |= std::mem::replace(&mut a.offset, offset) != offset;
                }
                changed
            })
        })
    }

    /// The waveform of drawing `id`'s piece of sound across `columns` columns (one a point): each
    /// column's bar, as a share of the cell's height less its 2-point margins (a full swing 90 %
    /// of it, louder held at all of it), drawn from the sound as it is (volume and mute don't
    /// change it). Empty when it isn't a piece whose sound is decoded.
    pub fn cell_wave(&self, id: Id, columns: usize) -> Vec<f32> {
        self.cell_wave_in(id, columns, 0..columns.min(1 << 14))
    }

    /// Those of [`Editor::cell_wave`]'s `columns` bars in `shown` alone: the part of the cell on the
    /// screen.
    pub fn cell_wave_in(&self, id: Id, columns: usize, shown: std::ops::Range<usize>) -> Vec<f32> {
        let Some(clip) = self.clip() else { return Vec::new() };
        let fps = clip.rate();
        let Some(d) = clip.layers.iter().filter(|r| r.sound).flat_map(|r| &r.drawings).find(|d| d.id == id) else {
            return Vec::new();
        };
        let Some(a) = d.layers.iter().find_map(|l| l.audio.as_ref()) else { return Vec::new() };
        let Some(sound) = self.project.sounds.iter().find(|s| s.id == a.sound) else { return Vec::new() };
        let (Some(peaks), Some(pcm)) = (&sound.peaks, &sound.pcm) else { return Vec::new() };
        let from = f64::from(a.offset) / fps;
        let to = from + f64::from(d.length.max(1)) / fps;
        peaks
            .columns_of(pcm, from, to, columns, shown.start..shown.end.min(shown.start.saturating_add(1 << 14)))
            .into_iter()
            .map(|(lo, hi)| ((hi - lo) * 0.9).clamp(0.0, 1.0))
            .collect()
    }
}

#[cfg(test)]
mod tests;
