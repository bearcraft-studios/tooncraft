//! Sound on the session: taking sound files in, the system's decoded samples, the sound rows'
//! mute, volume and split, their cells' waveforms, and the output's deck.
//!
//! Samples cross to the interfaces as bytes: 16-bit numbers, little-endian, channels interleaved.

use std::sync::Arc;

use tooncraft_engine::audio::edges::Edges;
use tooncraft_engine::audio::{self, Pcm, SoundType};

use crate::Session;
use crate::editor::sound::SoundCard;
use crate::sound::{Recorder, RecordingView, SoundOut};

/// Decoded sound as the system hands it in: `rate` frames a second of `channels` interleaved,
/// 16-bit little-endian.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SoundSamples {
    pub rate: u32,
    pub channels: u16,
    pub samples: Vec<u8>,
}

impl SoundSamples {
    pub(crate) fn pcm(&self) -> Pcm {
        Pcm::new(self.rate, self.channels, i16s(&self.samples))
    }

    /// One sound of `parts` following each other: at the rate and channels most of it has (a
    /// decoder may find a file's own only once it has begun).
    pub fn joined(mut parts: Vec<SoundSamples>) -> Option<SoundSamples> {
        if parts.len() < 2 {
            return parts.pop();
        }
        let most = parts.iter().max_by_key(|p| p.samples.len())?;
        let (rate, channels) = (most.rate, most.channels);
        let mut samples = Vec::with_capacity(parts.iter().map(|p| p.samples.len()).sum());
        for p in parts {
            if (p.rate, p.channels) == (rate, channels) {
                samples.extend(p.samples);
                continue;
            }
            let pcm = p.pcm().resampled(rate);
            for (l, r) in (0..pcm.frames()).map(|i| pcm.frame(i)) {
                match channels {
                    1 => samples.extend(audio::to_i16((l + r) * 0.5).to_le_bytes()),
                    n => (0..n).for_each(|c| samples.extend(audio::to_i16(if c == 1 { r } else { l }).to_le_bytes())),
                }
            }
        }
        Some(SoundSamples { rate, channels, samples })
    }

    /// The samples a decoder gave of all the file at `path` holds, without the silence its encoder
    /// put before and after the sound, and with that a movie leaves before its sound starts: as the
    /// file itself tells (see [`audio::edges`]), for a decoder that doesn't go by it.
    pub fn as_the_file_tells(self, path: &std::path::Path) -> SoundSamples {
        let told = std::fs::File::open(path).ok().and_then(|f| Edges::read(&mut std::io::BufReader::new(f)));
        let Some(edges) = told else { return self };
        let frame = 2 * usize::from(self.channels.max(1));
        let cut = edges.cut(self.rate, self.samples.len() / frame);
        let mut samples = silence(cut.wait, self.channels);
        samples.extend(self.samples.get(cut.from * frame..cut.to * frame).unwrap_or_default());
        SoundSamples { samples, ..self }
    }

    /// The same for a decoder that goes by what some kinds of files tell and not others', and starts
    /// a late sound where it starts: only what is still over what the file says is cut.
    pub fn as_the_file_tells_if_longer(self, path: &std::path::Path) -> SoundSamples {
        let told = std::fs::File::open(path).ok().and_then(|f| Edges::read(&mut std::io::BufReader::new(f)));
        let Some(edges) = told else { return self };
        let frame = 2 * usize::from(self.channels.max(1));
        let cut = edges.cut_if_longer(self.rate, self.samples.len() / frame);
        let mut samples = silence(cut.wait, self.channels);
        samples.extend(self.samples.get(cut.from * frame..cut.to * frame).unwrap_or_default());
        SoundSamples { samples, ..self }
    }
}

/// `frames` frames of silence.
fn silence(frames: usize, channels: u16) -> Vec<u8> {
    vec![0; frames * 2 * usize::from(channels.max(1))]
}

/// The silence that goes before a movie's sound when the first of it is to be heard `micros` after
/// the movie starts (as the system's decoder says), so that it stays with its pictures: none for
/// what is only an encoder's block out. Little-endian 16-bit samples, as [`SoundSamples`]'.
#[uniffi::export]
pub fn sound_silence_before(micros: i64, rate: u32, channels: u16) -> Vec<u8> {
    match micros {
        50_000..=600_000_000 => silence((micros as f64 * 1e-6 * f64::from(rate)).round() as usize, channels),
        _ => Vec::new(),
    }
}

/// Little-endian bytes as 16-bit samples (an odd last byte left out).
pub(crate) fn i16s(bytes: &[u8]) -> Vec<i16> {
    bytes.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect()
}

/// 16-bit samples as little-endian bytes.
pub(crate) fn bytes_of(samples: &[i16]) -> Vec<u8> {
    samples.iter().flat_map(|s| s.to_le_bytes()).collect()
}

/// A sound waiting for the system to decode it: its id, its file's kind (extension) and bytes.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SoundToDecode {
    pub id: u64,
    pub extension: String,
    pub bytes: Vec<u8>,
}

/// The kind a file's name or bytes show; none for a file that isn't a sound we take.
fn kind_of(name: &str, bytes: &[u8]) -> Option<SoundType> {
    let ext = std::path::Path::new(name).extension().and_then(|e| e.to_str()).and_then(SoundType::from_extension);
    SoundType::sniff(bytes).or(ext)
}

/// The Add Audio alert's buttons, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SoundAddItem {
    Record,
    ImportFiles,
    ImportPhotos,
}

/// The Add Audio alert: its title and buttons.
#[uniffi::export]
pub fn sound_add_menu() -> Vec<SoundAddItem> {
    vec![SoundAddItem::Record, SoundAddItem::ImportFiles, SoundAddItem::ImportPhotos]
}

#[uniffi::export]
pub fn sound_add_title() -> String {
    "Add Audio".to_owned()
}

#[uniffi::export]
pub fn sound_add_label(item: SoundAddItem) -> String {
    match item {
        SoundAddItem::Record => "Record",
        SoundAddItem::ImportFiles => "Import from Files",
        SoundAddItem::ImportPhotos => "Import from Photos",
    }
    .to_owned()
}

/// The Audio Recording sheet's title, its size (points), and the alert when the microphone is refused.
#[uniffi::export]
pub fn recording_title() -> String {
    "Audio Recording".to_owned()
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct RecordingSizes {
    pub width: f32,
    pub height: f32,
    pub corner: f32,
    pub title_size: f32,
    pub title_top: f32,
    pub title_inset: f32,
    pub title_height: f32,
    /// The stack's insets (top, sides, bottom).
    pub stack_top: f32,
    pub stack_side: f32,
    pub stack_bottom: f32,
    pub name_size: f32,
    pub name_height: f32,
    pub name_gap: f32,
    pub meters_height: f32,
    pub meter_height: f32,
    pub button: f32,
}

#[uniffi::export]
pub fn recording_sizes() -> RecordingSizes {
    RecordingSizes {
        width: 612.0,
        height: 460.0,
        corner: 10.0,
        title_size: 40.0,
        title_top: 22.0,
        title_inset: 29.0,
        title_height: 48.0,
        stack_top: 120.0,
        stack_side: 50.0,
        stack_bottom: 50.0,
        name_size: 18.0,
        name_height: 40.0,
        name_gap: 20.0,
        meters_height: 110.0,
        meter_height: 48.0,
        button: 60.0,
    }
}

/// The Audio Recording sheet's width on a screen `screen_width` wide: as measured, on a narrower
/// one with 10 left at each side (its title, meters and button follow).
#[uniffi::export]
pub fn recording_sheet_width(screen_width: f32) -> f32 {
    recording_sizes().width.min(screen_width - 20.0).max(0.0)
}

/// The alert when the microphone is refused: its title and message.
#[uniffi::export]
pub fn recording_denied_text() -> Vec<String> {
    vec!["Missing Permission".to_owned(), "ToonCraft needs the microphone to record audio.".to_owned()]
}

#[uniffi::export]
impl Session {
    /// The deck the interface's sound output reads from.
    pub fn sound_out(&self) -> Arc<SoundOut> {
        self.with(|st| st.sound.out.clone())
    }

    /// Whether a file named `name` is a sound the app takes in (by its extension).
    pub fn is_sound_file(&self, name: &str) -> bool {
        let ext = std::path::Path::new(name).extension().and_then(|e| e.to_str());
        ext.and_then(SoundType::from_extension).is_some()
    }

    /// Whether a sound file of this kind needs the system to decode it first (WAV and AIFF are
    /// read here).
    pub fn sound_needs_decoding(&self, name: &str, bytes: Vec<u8>) -> bool {
        kind_of(name, &bytes).is_some_and(|k| !k.read_here())
    }

    /// Takes in sound file `name` (its `bytes`; with its samples when the system decoded them, as it
    /// must for MP3, AAC and FLAC): kept as a 44.1 kHz WAV file, on a new sound row at the top
    /// holding all of it from the current frame. False when it isn't a sound that could be read.
    pub fn import_sound(&self, name: String, bytes: Vec<u8>, decoded: Option<SoundSamples>) -> bool {
        let what = format!("a {} sound ({} KB)", crate::applog::work::kind_of(&name), bytes.len() / 1024);
        let refused = |why: &str| {
            crate::applog::work::told("import", true, &format!("{what} not taken in: {why}"));
            false
        };
        if kind_of(&name, &bytes).is_none() && decoded.is_none() {
            return refused("not a sound the app reads, and the system decoded none");
        }
        let stem = std::path::Path::new(&name).file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_owned();
        let Some(pcm) = decoded.map(|d| d.pcm()).or_else(|| audio::decode(&bytes)) else {
            return refused("it couldn't be decoded");
        };
        let done = self.edit(|e| e.import_sound(&stem, &pcm, false));
        if done {
            crate::applog::work::told("import", false, &format!("{what} taken in"));
        } else {
            refused("the open clip took no sound row");
        }
        done
    }

    /// Whether the open clip has a sound row (the output need only run then).
    pub fn has_sound(&self) -> bool {
        self.edit(|e| e.has_sound())
    }

    /// The Properties panel's Audio card for the selected sound row's piece (none without one).
    pub fn sound_card(&self) -> Option<SoundCard> {
        self.edit(|e| e.sound_card())
    }

    /// The Audio card's Offset slider: frames into the sound.
    pub fn set_sound_offset(&self, frames: f32) -> bool {
        self.edit(|e| e.set_sound_offset(frames))
    }

    // ---- the Audio Recording sheet ----

    /// Opens the sheet (Add Layer › Audio › Record): it waits for the microphone's permission.
    pub fn recording_open(&self) {
        self.with(|st| st.sound.recorder = Some(Recorder::new()));
    }

    /// The system's answer to asking for the microphone.
    pub fn recording_permission(&self, granted: bool) {
        self.with(|st| {
            if let Some(r) = st.sound.recorder.as_mut() {
                r.permission(granted);
            }
        });
    }

    /// The name field's text.
    pub fn set_recording_name(&self, name: String) {
        self.with(|st| {
            if let Some(r) = st.sound.recorder.as_mut().filter(|r| r.stage != crate::sound::RecordingStage::Recording) {
                r.name = name;
            }
        });
    }

    /// The red button while ready: recording starts (the microphone's samples to `recording_push`).
    pub fn recording_start(&self) -> bool {
        self.with(|st| st.sound.recorder.as_mut().is_some_and(Recorder::start))
    }

    /// The microphone's next samples: `channels` interleaved at `rate`, 16-bit little-endian.
    pub fn recording_push(&self, samples: Vec<u8>, rate: u32, channels: u16) {
        let samples = i16s(&samples);
        self.with(|st| {
            if let Some(r) = st.sound.recorder.as_mut() {
                r.push(&samples, rate, channels);
            }
        });
    }

    /// The red button while recording: the sheet closes and what was recorded goes in (into the
    /// selected sound row when it has room, else a new one at the top). False when nothing was.
    pub fn recording_stop(&self) -> bool {
        self.with(|st| {
            let Some(r) = st.sound.recorder.take() else { return false };
            st.editor.import_sound(&r.name, &r.sound(), true)
        })
    }

    /// The sheet put away: whatever was recorded goes.
    pub fn recording_close(&self) {
        self.with(|st| st.sound.recorder = None);
    }

    /// What the sheet shows (none while it is closed).
    pub fn recording_view(&self) -> Option<RecordingView> {
        self.with(|st| st.sound.recorder.as_ref().map(Recorder::view))
    }

    /// The sounds of the open project still to be decoded by the system.
    pub fn sounds_to_decode(&self) -> Vec<SoundToDecode> {
        let list = self.edit(|e| e.sounds_to_decode());
        list.into_iter()
            .map(|(id, kind, bytes)| SoundToDecode {
                id,
                extension: kind.extension().to_owned(),
                bytes: (*bytes).clone(),
            })
            .collect()
    }

    /// Sound `id` as the system decoded it.
    pub fn sound_decoded(&self, id: u64, decoded: SoundSamples) -> bool {
        let pcm = decoded.pcm();
        self.edit(|e| e.sound_decoded(id, pcm))
    }

    /// Mutes or unmutes sound row `index` (its row's speaker).
    pub fn set_row_muted(&self, index: u32, muted: bool) -> bool {
        self.edit(|e| e.set_row_muted(index as usize, muted))
    }

    pub fn can_split_sound(&self) -> bool {
        self.edit(|e| e.can_split_sound())
    }

    /// The frames bar's Split Audio Clip: the selected sound row's piece cut at the current frame.
    pub fn split_sound(&self) -> bool {
        self.edit(|e| e.split_sound())
    }

    pub fn set_sound_volume(&self, volume: f32) -> bool {
        self.edit(|e| e.set_sound_volume(volume))
    }

    /// The waveform of sound cell `id` over `columns` columns: each column's lowest and highest
    /// sample (−1..1), in pairs.
    pub fn cell_wave(&self, id: u64, columns: u32) -> Vec<f32> {
        self.edit(|e| e.cell_wave(id, columns as usize))
    }

    /// The `count` of those `columns` bars from bar `first` on (the part of the cell on the screen:
    /// a long sound's cell is many screens wide, and is drawn again at each frame played).
    pub fn cell_wave_part(&self, id: u64, columns: u32, first: u32, count: u32) -> Vec<f32> {
        let shown = first as usize..first.saturating_add(count) as usize;
        self.edit(|e| e.cell_wave_in(id, columns as usize, shown))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::{ExportJobKind, ExportTab};
    use crate::export_api::ExportControl;

    /// A second of a quiet tone at 48 kHz as a WAV file.
    fn tone() -> Vec<u8> {
        let samples = (0..48_000).map(|n| audio::to_i16(0.25 * (n as f32 * 0.05).sin())).collect();
        audio::wav::encode(&Pcm::new(48_000, 1, samples))
    }

    #[test]
    fn the_recording_sheet_is_as_measured_and_never_wider_than_the_screen() {
        assert_eq!(recording_sheet_width(1194.0), 612.0);
        assert_eq!(recording_sheet_width(632.0), 612.0);
        // a 360 dp phone upright: whole, the title's 330 or so inside it
        assert_eq!(recording_sheet_width(500.0), 480.0);
    }

    #[test]
    fn a_movie_of_a_scene_with_sound_carries_a_track_as_long_as_its_pictures() {
        let s = Session::with_canvas(200, 100, 24);
        let has_audio_card = |s: &Session| {
            s.export_page(false).cards.iter().flat_map(|c| &c.rows).any(|r| r.control == ExportControl::IncludeAudio)
        };
        s.export_open();
        assert!(!has_audio_card(&s));
        assert!(s.import_sound("Tone.wav".into(), tone(), None));
        s.export_open();
        s.set_export_tab(ExportTab::Video);
        assert!(has_audio_card(&s));
        let dir = std::env::temp_dir().join(format!("tooncraft-sound-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let info = s.export_start(dir.to_string_lossy().into_owned()).unwrap();
        assert_eq!((info.kind, info.steps, info.fps, info.audio), (ExportJobKind::Video, 24, 24, true));
        // a second of 44.1 kHz stereo: as long as the 24 frames
        let pcm = s.export_audio().unwrap();
        assert_eq!((pcm.rate, pcm.channels, pcm.samples.len()), (44_100, 2, 44_100 * 4));
        let back = pcm.pcm();
        // the tone's sample at 0.5 s, read at 44.1 kHz
        let want = 0.25 * (24_000.0f32 * 0.05).sin();
        assert!((audio::from_i16(back.samples[2 * 22_050]) - want).abs() < 0.002);
        assert!(s.export_audio_wav().is_some_and(|w| w.len() == 44 + 44_100 * 4));
        // the encoder's output into the movie: 44 units of 1024 frames
        s.export_video_config(vec![0, 0, 0, 1, 0x67, 0x64, 0, 0x1F, 0, 0, 0, 1, 0x68, 0xEE]);
        s.export_video_sample(vec![0, 0, 0, 1, 0x65, 1, 2, 3], 0, true).unwrap();
        s.export_audio_config(vec![0x12, 0x10]);
        for k in 0..44u8 {
            s.export_audio_unit(vec![0x21, k, 0x40]).unwrap();
        }
        let r = s.export_finish().unwrap();
        let a = tooncraft_engine::export::movie::read_audio_track(&std::fs::read(&r.path).unwrap()).unwrap();
        assert_eq!((a.rate, a.channels, a.samples.len(), a.config.as_slice()), (44_100, 2, 44, &[0x12, 0x10][..]));
        // Include Audio off: no sound track
        s.export_open();
        s.set_export_tab(ExportTab::Video);
        s.export_toggle(ExportControl::IncludeAudio, false);
        let info = s.export_start(dir.to_string_lossy().into_owned()).unwrap();
        assert!(!info.audio && s.export_audio().is_none());
        s.export_cancel();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `seconds` of a 44.1 kHz click track: a click (eight loud samples) where each frame starts at
    /// `rate` frames a second, silence between.
    fn clicks(rate: f64, seconds: f64) -> Vec<u8> {
        let len = (seconds * 44_100.0) as usize;
        let mut samples = vec![0i16; len];
        for j in 0.. {
            let at = (f64::from(j) * 44_100.0 / rate) as usize;
            if at >= len {
                break;
            }
            samples.iter_mut().skip(at).take(8).for_each(|s| *s = 30_000);
        }
        audio::wav::encode(&Pcm::new(44_100, 1, samples))
    }

    /// Where the clicks in a movie's sound start, seconds in: each loud sample after a quiet one.
    fn click_times(pcm: &Pcm) -> Vec<f64> {
        let c = usize::from(pcm.channels);
        let loud = |i: usize| audio::from_i16(pcm.samples[i * c]).abs() > 0.5;
        let frames = pcm.samples.len() / c;
        (0..frames).filter(|&i| loud(i) && (i == 0 || !loud(i - 1))).map(|i| i as f64 / f64::from(pcm.rate)).collect()
    }

    /// A movie of `s`'s scene at `fps`: its sound's clicks are those of the scene's `frames` frames
    /// (the `j`-th shown `j` / `scene_rate` s in), each heard once and within a movie frame of where
    /// its frame shows; the sound 44.1 kHz stereo and as long as the pictures within a frame.
    fn assert_clicks_on_their_frames(s: &Session, fps: u32, scene_rate: f64, frames: u32) {
        s.export_open();
        s.set_export_tab(ExportTab::Video);
        s.export_slider(ExportControl::Fps, (fps - 1) as f32 / 59.0);
        let dir = std::env::temp_dir().join(format!("tooncraft-click-export-{}-{fps}", std::process::id()));
        let info = s.export_start(dir.to_string_lossy().into_owned()).unwrap();
        assert_eq!((info.fps, info.audio), (fps, true));
        let frame = 1.0 / f64::from(fps);
        let pictures = f64::from(info.steps) * frame;
        let pcm = s.export_audio().unwrap().pcm();
        assert_eq!((pcm.rate, pcm.channels), (44_100, 2));
        let heard = pcm.samples.len() as f64 / 2.0 / 44_100.0;
        assert!((heard - pictures).abs() <= frame, "at {fps} fps: sound {heard} s, pictures {pictures} s");
        // the j-th scene frame is shown j / scene_rate s in (to a movie frame), skipped or not
        let want: Vec<f64> = (0..frames).map(|j| f64::from(j) / scene_rate).filter(|t| *t < heard).collect();
        let got = click_times(&pcm);
        let off: Vec<(usize, f64)> =
            got.iter().zip(&want).enumerate().map(|(i, (g, w))| (i, g - w)).filter(|(_, d)| d.abs() > frame).collect();
        assert!(
            got.len() == want.len() && off.is_empty(),
            "at {fps} fps: {} clicks heard for {} frames; off by more than a frame: {:?}",
            got.len(),
            want.len(),
            &off[..off.len().min(6)]
        );
        s.export_cancel();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_movie_at_any_rate_hears_each_scene_frame_once_on_its_frame() {
        // two seconds of a 24 fps scene with a click on each frame, made into movies at its own
        // rate, more, fewer and between
        let s = Session::with_canvas(200, 100, 24);
        assert!(s.import_sound("Clicks.wav".into(), clicks(24.0, 2.0), None));
        for fps in [24, 60, 30, 25, 12, 48] {
            assert_clicks_on_their_frames(&s, fps, 24.0, 48);
        }
    }

    #[test]
    fn a_scene_at_a_rate_that_isnt_whole_keeps_its_sound_on_its_frames_throughout() {
        // forty seconds of a 29.97 fps scene (whole frames of 30 at a 1001st longer) with a click on
        // each frame, made into a 30 fps movie: frame by frame its sound stays with its pictures
        let rate = 30_000.0 / 1001.0;
        let s = Session::with_canvas(200, 100, 30);
        assert!(s.import_sound("Clicks.wav".into(), clicks(rate, 40.0), None));
        s.with(|st| st.editor.project.scenes[0].exact_fps = Some(rate));
        assert_clicks_on_their_frames(&s, 30, 30.0, 1199);
    }

    #[test]
    fn a_prores_movie_takes_its_sound_unit_by_unit_or_from_a_movie_of_sound_alone() {
        use tooncraft_engine::export::movie::{self, Container, MovieWriter};
        let s = Session::with_canvas(200, 100, 24);
        assert!(s.import_sound("Tone.wav".into(), tone(), None));
        s.export_open();
        s.set_export_tab(ExportTab::Video);
        s.export_choose(ExportControl::FileType, 1);
        s.export_toggle(ExportControl::IncludeTransparency, true);
        // the Audio card comes before the Codec card
        let titles: Vec<String> = s.export_page(true).cards.iter().filter_map(|c| c.title.clone()).collect();
        let at = |t: &str| titles.iter().position(|x| x == t).unwrap();
        assert!(at("Audio") < at("Codec"), "{titles:?}");
        let dir = std::env::temp_dir().join(format!("tooncraft-prores-sound-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let start = |s: &Session| {
            let info = s.export_start(dir.to_string_lossy().into_owned()).unwrap();
            assert_eq!((info.kind, info.steps, info.audio), (ExportJobKind::Files, 24, true));
            for _ in 0..info.steps {
                s.export_step().unwrap();
            }
        };
        let check = |path: &str| {
            let bytes = std::fs::read(path).unwrap();
            let v = movie::read_video(&bytes).unwrap();
            assert_eq!((&v.kind, v.samples.len()), (b"ap4h", 24));
            let a = movie::read_audio_track(&bytes).unwrap();
            assert_eq!((a.rate, a.channels, a.samples.len(), a.config.as_slice()), (44_100, 2, 44, &[0x12, 0x10][..]));
        };
        // the encoder's units one by one (Android)
        start(&s);
        s.export_audio_config(vec![0x12, 0x10]);
        for k in 0..44u8 {
            s.export_audio_unit(vec![0x21, k, 0x40]).unwrap();
        }
        check(&s.export_finish().unwrap().path);
        // a movie of the sound alone, as the system's writer makes it (the desktop)
        start(&s);
        let sound_only = dir.join("sound.mp4");
        let mut w = MovieWriter::new(std::fs::File::create(&sound_only).unwrap(), Container::Mp4, 16, 16, 24).unwrap();
        w.audio(44_100, 2, &[0x12, 0x10]);
        for k in 0..44u8 {
            w.audio_sample(&[0x21, k, 0x40]).unwrap();
        }
        w.finish().unwrap();
        s.export_audio_rewrap(sound_only.to_string_lossy().into_owned()).unwrap();
        check(&s.export_finish().unwrap().path);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn samples_cross_as_little_endian_bytes() {
        let s = SoundSamples { rate: 8000, channels: 2, samples: bytes_of(&[1, -2, 300, i16::MIN, 7]) };
        assert_eq!(s.samples.len(), 10);
        // a frame cut short is left out
        assert_eq!(s.pcm(), Pcm::new(8000, 2, vec![1, -2, 300, i16::MIN]));
        assert_eq!(kind_of("a.MP3", b""), Some(SoundType::Mp3));
        assert_eq!(kind_of("a.bin", b"RIFF\0\0\0\0WAVEfmt "), Some(SoundType::Wav));
        assert_eq!(kind_of("notes.txt", b"hello there!"), None);
    }

    /// A decoder that finds a file's own rate and channels once it has begun: one sound of both.
    #[test]
    fn parts_at_other_rates_are_joined_as_most_of_the_sound_is() {
        let part = |rate, channels, samples: &[i16]| SoundSamples { rate, channels, samples: bytes_of(samples) };
        assert_eq!(SoundSamples::joined(Vec::new()), None);
        let one = part(22_050, 1, &[1, 2, 3]);
        assert_eq!(SoundSamples::joined(vec![one.clone()]), Some(one));
        let got = SoundSamples::joined(vec![part(48_000, 2, &[900, 500].repeat(8)), part(24_000, 1, &[100; 60])]);
        let got = got.unwrap();
        assert_eq!((got.rate, got.channels), (24_000, 1));
        assert_eq!(i16s(&got.samples), [vec![700; 4], vec![100; 60]].concat());
        let got = SoundSamples::joined(vec![part(8000, 1, &[7; 2]), part(8000, 2, &[1, 2].repeat(9))]).unwrap();
        assert_eq!(i16s(&got.samples), [vec![7; 4], [1, 2].repeat(9)].concat());
    }

    #[test]
    fn a_sound_that_starts_late_has_silence_first() {
        assert_eq!(sound_silence_before(400_000, 44_100, 2).len(), 17_640 * 4);
        // an encoder's block out, or before the start, is none; nor is a time no movie has
        for micros in [0, 23_220, -23_220, i64::MIN, i64::MAX] {
            assert!(sound_silence_before(micros, 48_000, 1).is_empty());
        }
    }
}
