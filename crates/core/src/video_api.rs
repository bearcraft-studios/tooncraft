//! Media on the session: the system's movie decoder given by the interface, movies taken in (Add
//! Layer › Video), pictures and picture sequences (Add Layer › Image, Image Sequence), and keeping
//! every video's pictures and its own sound coming from the decoder.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

pub use tooncraft_engine::audio::edges::FirstPicture;
use tooncraft_engine::projfile::Kind;

use crate::editor::video::{MovieFacts, VideoRefusal};
use crate::library_import::{ImportFile, decode_picture};
use crate::settings::Pref;
use crate::video::{MOVIE, VideoDeck, VideoDecoder};
use crate::{Session, Shared, State};

/// The movie kinds Add Layer › Video offers (the system decodes them), as media types and as
/// the endings of the files' names.
#[uniffi::export]
pub fn video_import_types() -> Vec<String> {
    vec!["video/*".to_owned()]
}

#[uniffi::export]
pub fn video_import_endings() -> Vec<String> {
    ["mov", "mp4", "m4v"].iter().map(|s| (*s).to_owned()).collect()
}

/// What is said when a movie isn't taken in: the alert's title and message.
#[uniffi::export]
pub fn video_refusal_text(why: VideoRefusal) -> Vec<String> {
    let message = match why {
        VideoRefusal::TooLarge => "Videos larger than 4096 × 4096 pixels can't be imported.",
        VideoRefusal::Unreadable => "The file isn't a video that can be imported, or it is damaged.",
        VideoRefusal::NeedsFfmpeg => NEEDS_FFMPEG,
    };
    vec!["Import Failed".to_owned(), message.to_owned()]
}

/// What is said of a movie or a sound only ffmpeg reads here where it isn't installed: that, and
/// how to get it (nothing is wrong with the file).
#[cfg(target_os = "macos")]
pub(crate) const NEEDS_FFMPEG: &str = "macOS can't read this kind of file, but ffmpeg can, and it isn't installed. Get it \
     with Homebrew (brew.sh): open Terminal, type \u{201C}brew install ffmpeg\u{201D}, then import the file again.";
#[cfg(not(target_os = "macos"))]
pub(crate) const NEEDS_FFMPEG: &str = "Videos and most sounds are read with ffmpeg, and it isn't installed. Install \
     \u{201C}ffmpeg\u{201D} with your system's package manager (on Ubuntu and Debian: sudo apt install ffmpeg), then \
     import the file again.";

/// The Add Layer › Image alert: its title and its buttons (Cancel last).
#[uniffi::export]
pub fn image_add_text() -> Vec<String> {
    ["Import Image", "Import from Photos", "Import from Files", "Cancel"].iter().map(|s| (*s).to_owned()).collect()
}

/// When the first pictures of the movie at `path` show, by its edits (see [`FirstPicture`]).
pub fn first_picture(path: &std::path::Path) -> Option<FirstPicture> {
    let file = std::fs::File::open(path).ok()?;
    tooncraft_engine::audio::edges::first_picture(&mut std::io::BufReader::new(file))
}

/// Whether the file at a path, which the decoder gave nothing of, is one ffmpeg would read were it
/// installed.
pub type WantsFfmpeg = fn(&std::path::Path) -> bool;

/// The session's media: the decoder's deck, and the videos whose sound is being read.
#[derive(Debug)]
pub(crate) struct Media {
    pub deck: Arc<VideoDeck>,
    /// Tells of a file that couldn't be read whether that is for want of ffmpeg (none: this
    /// system's decoder never uses it).
    pub wants_ffmpeg: Option<WantsFfmpeg>,
    /// Those asked for in the project open, by their files' names (forgotten as another opens, or
    /// the same again: its sounds are to be read again).
    sounds_asked: HashMap<String, Asked>,
}

/// How reading a sound goes: how often it was tried, and when it is tried again after it failed
/// (none: being read, read, or given up on).
#[derive(Clone, Copy, Debug)]
struct Asked {
    tries: u32,
    again: Option<Instant>,
}

/// How often a sound that can't be read is tried (the system's decoder may be taken by another app,
/// or its service gone for a moment, as the app comes back), and how long between.
const SOUND_TRIES: u32 = 3;
const SOUND_AGAIN: Duration = Duration::from_secs(2);

impl Default for Media {
    fn default() -> Media {
        Media { deck: VideoDeck::new(), wants_ffmpeg: None, sounds_asked: HashMap::new() }
    }
}

impl Media {
    /// Another project opens (or the same one again): every sound it keeps is to be read for it.
    pub(crate) fn opened(&mut self) {
        self.sounds_asked.clear();
    }

    /// Gives every video its picture source and starts reading the sounds of videos not yet
    /// read (each once), when there is a decoder.
    pub(crate) fn keep(st: &mut State, shared: &Weak<Shared>) {
        let deck = st.media.deck.clone();
        if !deck.has_decoder() {
            return;
        }
        let p = &mut st.editor.project;
        for i in 0..p.videos.len() {
            let Some(v) = p.videos.get(i).filter(|v| v.source.is_none()) else { continue };
            let key = p.file.uuid(Kind::Object, v.id);
            let source = deck.source(&key, v);
            if let Some(v) = p.videos.get_mut(i) {
                v.source = Some(source);
            }
        }
        // and the sounds a project keeps as compressed files (those of videos come from their movies)
        let of_videos = st.editor.video_sounds_to_decode();
        let kept = st.editor.sounds_to_decode().into_iter().filter(|(id, ..)| of_videos.iter().all(|v| v.0 != *id));
        let p = &st.editor.project;
        let kept: Vec<_> = kept
            .map(|(id, kind, bytes)| (id, p.file.uuid(Kind::Object, id), kind.extension(), bytes))
            .filter(|(.., bytes)| !bytes.is_empty())
            .collect();
        let of_videos = of_videos.into_iter().map(|(id, key, bytes)| (id, key, MOVIE, bytes));
        for (sound, key, ending, bytes) in of_videos.chain(kept) {
            let tries = match st.media.sounds_asked.get(&key) {
                None => 1,
                Some(a) if a.again.is_some_and(|at| Instant::now() >= at) => a.tries + 1,
                Some(_) => continue,
            };
            st.media.sounds_asked.insert(key.clone(), Asked { tries, again: None });
            // (a sound's id is its project's own: one read for a project left is no other's)
            let open = st.opens;
            let (deck, shared) = (deck.clone(), shared.clone());
            let spawned = std::thread::Builder::new().name("video sound".into()).spawn(move || {
                // (a decoder that falls over is one that gave nothing)
                let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    deck.sound_of(&key, ending, &bytes).map(|s| s.pcm())
                }));
                let Some(s) = shared.upgrade() else { return };
                let mut st = s.state.lock();
                if st.opens != open {
                    return;
                }
                let Ok(Some(pcm)) = read else {
                    let last = tries >= SOUND_TRIES;
                    log::warn!(
                        "a project's .{ending} sound couldn't be read (try {tries}): {}",
                        if last { "it is silent, without a waveform" } else { "tried again" }
                    );
                    if let Some(a) = st.media.sounds_asked.get_mut(&key).filter(|_| !last) {
                        a.again = Some(Instant::now() + SOUND_AGAIN);
                    }
                    return;
                };
                if tries > 1 {
                    log::info!("a project's .{ending} sound read at try {tries}");
                }
                st.editor.sound_decoded(sound, pcm);
                s.wake.notify_all();
            });
            if spawned.is_err() {
                log::warn!("couldn't start reading a video's sound");
            }
        }
    }
}

#[uniffi::export]
impl Session {
    /// The system's movie decoder, and the folder movies are written to for it.
    pub fn set_video_decoder(&self, decoder: Arc<dyn VideoDecoder>, folder: String) {
        let weak = Arc::downgrade(&self.shared);
        self.with(|st| {
            st.media.deck.set_decoder(decoder, PathBuf::from(folder));
            let ready = weak.clone();
            st.media.deck.on_ready(move || {
                if let Some(s) = ready.upgrade() {
                    s.state.lock().editor.media_changed();
                    s.wake.notify_all();
                }
            });
        });
    }

    /// How much memory the device had free when the app started (bytes): under 2 GB, a movie over
    /// 2000 pixels on a side counts as two against Video Decoding Memory Usage.
    pub fn set_device_memory(&self, available: u64) {
        self.with(|st| st.media.deck.set_low_memory(available < crate::video::LOW_MEMORY));
    }

    /// Whether pictures of videos are being decoded (the interface draws again until none are).
    pub fn videos_busy(&self) -> bool {
        self.with(|st| st.media.deck.busy())
    }

    /// Add Layer › Video: the movie at `path` (named `name`) taken in, as the system reads it,
    /// and put into the open clip. None when done, else why not.
    pub fn import_video(&self, name: String, path: String) -> Option<VideoRefusal> {
        let started = std::time::Instant::now();
        let what = format!("a {} movie", crate::applog::work::kind_of(&name));
        let refused = self.import_video_at(&name, &path);
        let ms = started.elapsed().as_millis();
        match refused {
            None => crate::applog::work::told("import", false, &format!("{what} taken in in {ms} ms")),
            Some(why) => crate::applog::work::told("import", true, &format!("{what} refused ({ms} ms): {why:?}")),
        }
        refused
    }
}

/// Why nothing was read of the movie at `path`: for want of ffmpeg, or the file itself.
pub(crate) fn unread(wants: Option<WantsFfmpeg>, path: &str) -> VideoRefusal {
    if wants.is_some_and(|w| w(std::path::Path::new(path))) {
        VideoRefusal::NeedsFfmpeg
    } else {
        VideoRefusal::Unreadable
    }
}

impl Session {
    /// Where the decoder uses ffmpeg (the desktop app on Linux and Macs): `wants` tells of a file it
    /// gave nothing of whether ffmpeg is what it wants, so that this is said and not the file blamed.
    pub fn set_wants_ffmpeg(&self, wants: WantsFfmpeg) {
        self.with(|st| st.media.wants_ffmpeg = Some(wants));
    }

    /// [`Session::import_video`]'s work.
    fn import_video_at(&self, name: &str, path: &str) -> Option<VideoRefusal> {
        let path = path.to_owned();
        let (decoder, wants) = self.with(|st| (st.media.deck.decoder(), st.media.wants_ffmpeg));
        let Some(facts) = decoder.and_then(|d| d.probe(path.clone())) else { return Some(unread(wants, &path)) };
        if facts.width > tooncraft_engine::video::MAX_SIDE || facts.height > tooncraft_engine::video::MAX_SIDE {
            return Some(VideoRefusal::TooLarge);
        }
        let Ok(bytes) = std::fs::read(&path) else { return Some(VideoRefusal::Unreadable) };
        let movie = MovieFacts {
            size: (facts.width, facts.height),
            fps: facts.fps as f32,
            duration: facts.duration,
            sound: facts.has_sound,
        };
        let (lost, line) = movie.told(&bytes);
        crate::applog::work::told("import", lost, &line);
        self.edit(|e| e.import_video(name, bytes, movie)).err()
    }
}

#[uniffi::export]
impl Session {
    /// Add Layer › Image: picture `bytes` (named `name`) put into the open clip, as Settings'
    /// Import Images as Symbols says; an SVG file's shapes as path layers in the selected row's
    /// drawing (see `editor::svg_import`); a PSD (the system's picture pickers offer them) as the
    /// Library's Import takes one, its layers kept as Settings' Import › PSD says. False when it
    /// isn't a picture, an SVG or a PSD read.
    pub fn import_image(&self, name: String, bytes: Vec<u8>) -> bool {
        let what = format!("a {} picture ({} KB)", crate::applog::work::kind_of(&name), bytes.len() / 1024);
        let done = if crate::editor::svg_import::is_svg(&name, &bytes) {
            self.edit(|e| e.import_svg(&name, &bytes).is_ok())
        } else if crate::psd_import::is_psd(&name, &bytes) {
            let options = self.psd_options();
            self.edit(|e| e.import_psd(&name, &bytes, options).is_ok())
        } else {
            match decode_picture(&bytes) {
                Ok(picture) => self.with(|st| {
                    let as_symbol = st.prefs.on(Pref::ImagesAsSymbols);
                    st.editor.import_image(&name, &picture, as_symbol)
                }),
                Err(e) => {
                    crate::applog::work::told("import", true, &format!("{what} couldn't be read: {e}"));
                    return false;
                }
            }
        };
        crate::applog::work::told(
            "import",
            !done,
            &format!("{what} {}", if done { "taken in" } else { "not taken in" }),
        );
        done
    }

    /// Add Layer › Image Sequence: the pictures and SVG files among `files` on a new row, one a
    /// frame in their names' order. How many were put in.
    pub fn import_image_sequence(&self, files: Vec<ImportFile>) -> u32 {
        use crate::editor::video::SequenceFile;
        let items: Vec<(String, SequenceFile)> = files
            .into_iter()
            .filter_map(|f| {
                if crate::editor::svg_import::is_svg(&f.name, &f.bytes) {
                    return Some((f.name, SequenceFile::Svg(f.bytes.into())));
                }
                decode_picture(&f.bytes).ok().map(|p| (f.name, SequenceFile::Picture(p)))
            })
            .collect();
        let read = items.len();
        let put = self.edit(|e| e.import_image_sequence(items));
        crate::applog::work::told(
            "import",
            put == 0,
            &format!("an image sequence: {read} pictures read, {put} put in"),
        );
        put
    }

    /// Waits up to `ms` milliseconds for the pictures of videos the current frame shows to be
    /// decoded (a still picture made of the editor, as a snapshot is). Whether they all were.
    pub fn settle_videos(&self, ms: u32) -> bool {
        let until = std::time::Instant::now() + std::time::Duration::from_millis(u64::from(ms));
        loop {
            if !self.with(|st| st.editor.videos_pending()) {
                return true;
            }
            if std::time::Instant::now() > until {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// Whether the selected row is a video row (no drawings: the frames bar's drawing buttons hide).
    pub fn video_selected(&self) -> bool {
        self.edit(|e| e.video_selected())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound_api::SoundSamples;
    use crate::video::{VideoFacts, VideoPicture};

    /// Movies of 8 × 6 pixels, a second at 10 fps with sound, each picture red by its time and
    /// green; "big" ones 4100 wide; "bad" ones not movies.
    struct Painted;

    impl VideoDecoder for Painted {
        fn probe(&self, path: String) -> Option<VideoFacts> {
            if path.contains("bad") {
                return None;
            }
            let width = if path.contains("big") { 4100 } else { 8 };
            Some(VideoFacts { width, height: 6, fps: 10.0, duration: 1.0, has_sound: true })
        }

        fn picture(&self, _path: String, seconds: f64) -> Option<VideoPicture> {
            let red = (seconds * 100.0).round() as u8;
            Some(VideoPicture {
                width: 8,
                height: 6,
                pixels: [red, 200, 0, 255].repeat(48),
                layout: Default::default(),
            })
        }

        fn sound(&self, _path: String) -> Option<SoundSamples> {
            let level = 16_384i16.to_le_bytes();
            Some(SoundSamples { rate: 44_100, channels: 1, samples: level.repeat(44_100) })
        }

        fn close(&self, _path: String) {}
    }

    fn movie(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("tooncraft-session-videos-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(name);
        let _ = std::fs::write(&path, b"movie");
        path.to_string_lossy().into_owned()
    }

    fn session() -> Arc<Session> {
        let s = Session::new();
        let folder = std::env::temp_dir().join(format!("tooncraft-session-decoded-{}", std::process::id()));
        s.set_video_decoder(Arc::new(Painted), folder.to_string_lossy().into_owned());
        s
    }

    /// A project may keep a sound as the compressed file it came as: the system reads it once the
    /// project is open (nothing did: its row was silent, without a waveform).
    #[test]
    fn a_projects_compressed_sound_is_read_when_it_opens() {
        let s = session();
        assert!(s.import_sound("Song.mp3".into(), Vec::new(), Painted.sound(String::new())));
        s.edit(|e| {
            let kept = &mut e.project.sounds[0];
            (kept.kind, kept.bytes) = (tooncraft_engine::audio::SoundType::Mp3, Arc::new(b"ID3 song".to_vec()));
            (kept.pcm, kept.peaks) = (None, None);
        });
        let read = || s.edit(|e| e.project.sounds[0].pcm.as_ref().map(|p| p.frames()));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while read().is_none() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(read(), Some(44_100));
        assert!(s.edit(|e| e.project.sounds[0].peaks.is_some()));
    }

    #[test]
    fn a_movie_taken_in_shows_on_the_canvas_and_its_sound_is_read_from_it() {
        let s = session();
        assert_eq!(s.import_video("walk.mov".into(), movie("walk.mov")), None);
        s.go_to_frame(4);
        assert!(s.settle_videos(60_000));
        // the symbol row's picture: frame 4 at 24 fps is 0.125 s into the clip at its own 10 fps:
        // its frame 2, the movie's picture 1 (0.1 s in)
        let px = s.edit(|e| e.clip().map(|c| c.layers[0].drawings[0].layers[0].pixels.pixel(2, 2)));
        assert_eq!(px, Some([10, 200, 0, 255]));
        // the sound read from the movie in the background, then heard through the symbol (waited
        // for as long as a loaded machine may take to run that thread: how soon isn't asked here)
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let read = || s.edit(|e| e.project.sounds.iter().any(|x| x.video.is_some() && x.pcm.is_some()));
        while !read() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(read());
        let heard = s.edit(|e| e.clip().map(|c| crate::sound::pieces(&e.project, c).len()));
        assert_eq!(heard, Some(1));
    }

    #[test]
    fn a_file_that_isnt_a_movie_or_is_too_large_is_refused() {
        let s = session();
        assert_eq!(s.import_video("bad.txt".into(), movie("bad.txt")), Some(VideoRefusal::Unreadable));
        assert_eq!(s.import_video("big.mov".into(), movie("big.mov")), Some(VideoRefusal::TooLarge));
        let missing = std::env::temp_dir().join("tooncraft-no-such-movie.mov").to_string_lossy().into_owned();
        assert_eq!(s.import_video("x.mov".into(), missing), Some(VideoRefusal::Unreadable));
        assert!(s.edit(|e| e.project.videos.is_empty()));
        assert_eq!(video_refusal_text(VideoRefusal::TooLarge).len(), 2);
        // the same file where ffmpeg is what it wants: that is said, with how to get it
        s.set_wants_ffmpeg(|p| p.to_string_lossy().ends_with(".txt"));
        assert_eq!(s.import_video("bad.txt".into(), movie("bad.txt")), Some(VideoRefusal::NeedsFfmpeg));
        assert_eq!(s.import_video("bad.mkv".into(), movie("bad.mkv")), Some(VideoRefusal::Unreadable));
        let said = video_refusal_text(VideoRefusal::NeedsFfmpeg);
        assert!(said[1].contains("ffmpeg") && said[1].contains("install") && !said[1].contains("damaged"), "{said:?}");
    }
}
