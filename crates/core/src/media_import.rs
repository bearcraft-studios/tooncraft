//! Imports run on a thread of their own while the progress sheet shows: the Library's Import from
//! Files and from Photos (pictures, movies, sounds, brushes, palettes), Add Layer › Video, Add
//! Audio's imports and Add Layer › Image and Image Sequence. Each file is read and decoded in turn off the
//! interface's thread (movies, and the sounds the engine doesn't read, by the system's decoder);
//! what they gave goes into the project on the interface's next call once they all are read.
//!
//! The sheet shows at once: its title (the import's, or while one file of a Library import is
//! read that file's kind's), a bar split evenly among the files (each file's part filled as it is
//! read), and Cancel. Cancel stops the import before its next block or file: the files read before
//! it go in, the one being read and those after it don't, and nothing is told.
//!
//! A project file picked in the Library is taken into the open project whole (see
//! [`tooncraft_engine::merge`]): its clips (its scenes too, after the open project's own when the
//! canvas size and frame rate are the same), videos, sounds and folders, its folders and loose
//! items in the Library's open folder; nothing goes into the open clip and the Library stays open.
//!
//! From the Library, one file picked goes into the open clip as well (a movie's clip as a symbol,
//! a sound on a new sound row, a picture as Add Layer › Image puts it) and the Library closes;
//! several stay in the Library alone (but still pictures with Settings' Import Images as Symbols
//! off, which are always placed as pixel layers), one undo step, the Library staying open. Of the
//! files that couldn't be taken in, the first is told.

use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;
use tooncraft_engine::audio::{self, Pcm, SoundType};

use crate::Session;
use crate::editor::svg_import::{SvgFile, SvgPlace};
use crate::editor::video::{MovieFacts, VideoRefusal, stem};
use crate::library_import::{BRUSH_ENDINGS, ImportReport, PALETTE_ENDINGS, PICTURE_ENDINGS, Picture, decode_picture};
use crate::settings::Pref;
use crate::video::VideoDecoder;
use crate::video_api::WantsFfmpeg;

/// A file a picker handed over, where it lies on disk (what the system hands over only as a
/// stream the interface first copies into a file of its own).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ImportPath {
    pub name: String,
    pub path: String,
}

/// What an import is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ImportFor {
    /// The Library's "+" › Import from Files or from Photos.
    Library,
    /// Add Layer › Video: one movie, put into the open clip.
    Video,
    /// Add Layer › Image: one picture put into the open clip as Settings' Import Images as Symbols
    /// says; an SVG file's shapes as path layers in the selected row's drawing; a PSD as the Library
    /// takes one.
    Image,
    /// Add Audio's Import from Files or from Photos: one sound (or a movie's), on a new sound row.
    Audio,
    /// Add Layer › Image Sequence: pictures, one a frame on a new row.
    ImageSequence,
}

/// The progress sheet: its title, how far the import is (0 to 1), and whether Cancel shows.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ProgressSheet {
    pub title: String,
    pub fraction: f32,
    pub cancellable: bool,
}

/// The movies taken in, by the endings of their names (the system decodes them).
pub const MOVIE_ENDINGS: [&str; 3] = ["mov", "mp4", "m4v"];
/// The sounds taken in, by the endings of their names.
pub const SOUND_ENDINGS: [&str; 7] = ["wav", "aif", "aiff", "mp3", "m4a", "aac", "flac"];

/// How much of a file is read at once (the bar moves and Cancel is heard between blocks).
const BLOCK: usize = 1 << 20;

/// The sheet's titles: a Library import's, and each kind of file's (a Library import shows the
/// kind's while that file is read).
pub const IMPORTING: &str = "Importing";
pub const IMPORTING_VIDEO: &str = "Importing Video Clip";
pub const IMPORTING_AUDIO: &str = "Importing Audio Clip";
pub const IMPORTING_IMAGE: &str = "Importing Image";
pub const IMPORTING_GIF: &str = "Importing GIF";
pub const IMPORTING_SEQUENCE: &str = "Importing Image Sequence";
pub const IMPORTING_PSD: &str = "Importing PSD";
pub const IMPORTING_SVG: &str = "Importing SVG";
pub const IMPORTING_PROJECT: &str = "Importing Project";

/// The sheet's title for an import as a whole.
fn import_title(target: ImportFor) -> &'static str {
    match target {
        ImportFor::Library => IMPORTING,
        ImportFor::Video => IMPORTING_VIDEO,
        ImportFor::Image => IMPORTING_IMAGE,
        ImportFor::Audio => IMPORTING_AUDIO,
        ImportFor::ImageSequence => IMPORTING_SEQUENCE,
    }
}

/// The movie and sound endings a picker offers for Add Audio (sounds, and movies for their sound)
/// and the Library (with pictures, brushes and palettes).
#[uniffi::export]
pub fn sound_import_endings() -> Vec<String> {
    SOUND_ENDINGS.iter().chain(MOVIE_ENDINGS.iter()).map(|s| (*s).to_owned()).collect()
}

/// An import under way.
#[derive(Debug)]
pub(crate) struct Job {
    target: ImportFor,
    files: usize,
    title: Mutex<&'static str>,
    progress: Mutex<f32>,
    cancelled: AtomicBool,
    /// What its files gave, once they all are read.
    gathered: Mutex<Option<Gathered>>,
    /// When it started (for the log).
    started: std::time::Instant,
    /// The memory free as it started (bytes, where known): a project file is read within it.
    free: Option<u64>,
    /// Where an SVG file's layers go: they are made for it on the import's thread.
    svg_place: Option<SvgPlace>,
    /// Tells whether a file that couldn't be read wants ffmpeg (see `video_api`).
    wants_ffmpeg: Option<WantsFfmpeg>,
}

/// What the files of an import gave: what was taken, and the first that couldn't be (none when
/// that was the one Cancel stopped, or every one was taken).
#[derive(Debug, Default)]
pub(crate) struct Gathered {
    pub taken: Vec<Taken>,
    pub failed: Option<String>,
}

impl Job {
    fn new(target: ImportFor, files: usize) -> Job {
        Job {
            target,
            files,
            title: Mutex::new(import_title(target)),
            progress: Mutex::new(0.0),
            cancelled: AtomicBool::new(false),
            gathered: Mutex::new(None),
            started: std::time::Instant::now(),
            free: None,
            svg_place: None,
            wants_ffmpeg: None,
        }
    }

    /// Its files the decoder gives nothing of looked at by `wants`.
    fn asking(self, wants: Option<WantsFfmpeg>) -> Job {
        Job { wants_ffmpeg: wants, ..self }
    }

    /// Its SVG files' layers made for `place`.
    fn placing(self, place: Option<SvgPlace>) -> Job {
        Job { svg_place: place, ..self }
    }

    /// Its project files read within `free` bytes of memory (where known).
    fn within(self, free: Option<u64>) -> Job {
        Job { free, ..self }
    }

    fn set_progress(&self, v: f32) {
        *self.progress.lock() = v.clamp(0.0, 1.0);
    }

    fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

/// The import under way in `st`, if any, called off and let go of: the project it was for is left
/// (or another opens), so what it reads goes nowhere, never into the project open next.
pub(crate) fn call_off(st: &mut crate::State) {
    if let Some(job) = st.import.take() {
        job.cancelled.store(true, Ordering::SeqCst);
        crate::applog::work::told("import", false, "an import under way was called off: its project was left");
    }
}

/// What a file gave.
#[derive(Debug)]
pub(crate) enum Taken {
    Picture(String, Picture),
    Movie(String, Vec<u8>, MovieFacts),
    Sound(String, Pcm),
    Brushes(String, Vec<u8>),
    Palette(Vec<u8>),
    Psd(String, Vec<u8>),
    /// A project file, read on the import's thread (a big one takes seconds): only taken in on
    /// the interface's.
    Project(Box<tooncraft_engine::project::Project>),
    /// An SVG file (its shapes go in as path layers).
    Svg(String, SvgFile),
}

fn ending(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// File `path` read whole, the job's bar moving from `base` over `share` as it is; an empty line
/// when the job was called off.
fn read_file(job: &Job, path: &str, base: f32, share: f32) -> Result<Vec<u8>, String> {
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let size = file.metadata().map(|m| m.len()).unwrap_or(0).max(1);
    let mut bytes = Vec::with_capacity(crate::projects_import::set_aside(size));
    let mut block = vec![0u8; BLOCK];
    loop {
        if job.cancelled() {
            return Err(String::new());
        }
        let n = file.read(&mut block).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(block.get(..n).unwrap_or_default());
        job.set_progress(base + share * (bytes.len() as f32 / size as f32).min(1.0));
    }
    Ok(bytes)
}

fn refusal(why: VideoRefusal) -> String {
    crate::video_api::video_refusal_text(why).pop().unwrap_or_default()
}

/// File `f` taken in for `target` (`decoder`: the system's): what it gave, or a line saying why
/// not (empty when the job was called off). While it is read the sheet's title is its kind's.
fn take(
    job: &Job,
    decoder: Option<&Arc<dyn VideoDecoder>>,
    target: ImportFor,
    f: &ImportPath,
    (base, share): (f32, f32),
) -> Result<Taken, String> {
    let end = ending(&f.name);
    let nested = |title: &'static str| {
        if target == ImportFor::Library {
            *job.title.lock() = title;
        }
    };
    let movie_named = MOVIE_ENDINGS.contains(&end.as_str());
    if movie_named && target != ImportFor::Audio {
        // a movie: what the system reads of it; without pictures, its sound
        let facts = decoder.and_then(|d| d.probe(f.path.clone())).filter(|v| v.width > 0 && v.height > 0);
        if let Some(facts) = facts {
            nested(IMPORTING_VIDEO);
            if facts.width > tooncraft_engine::video::MAX_SIDE || facts.height > tooncraft_engine::video::MAX_SIDE {
                return Err(refusal(VideoRefusal::TooLarge));
            }
            let bytes = read_file(job, &f.path, base, share)?;
            let movie = MovieFacts {
                size: (facts.width, facts.height),
                fps: facts.fps as f32,
                duration: facts.duration,
                sound: facts.has_sound,
            };
            let (lost, line) = movie.told(&bytes);
            crate::applog::work::told("import", lost, &line);
            return Ok(Taken::Movie(f.name.clone(), bytes, movie));
        }
        if target == ImportFor::Video {
            return Err(refusal(crate::video_api::unread(job.wants_ffmpeg, &f.path)));
        }
    }
    if SOUND_ENDINGS.contains(&end.as_str()) || movie_named || target == ImportFor::Audio {
        nested(IMPORTING_AUDIO);
        let bytes = read_file(job, &f.path, base, share * 0.5)?;
        let kind = SoundType::sniff(&bytes).or_else(|| SoundType::from_extension(&end));
        let pcm = match kind {
            Some(k) if k.read_here() && !movie_named => audio::decode(&bytes),
            _ => decoder.and_then(|d| d.sound(f.path.clone())).map(|s| s.pcm()),
        };
        if job.cancelled() {
            return Err(String::new());
        }
        job.set_progress(base + share);
        return match pcm.filter(|p| p.frames() > 0) {
            Some(pcm) => {
                let channels = if pcm.channels == 1 { "mono" } else { "stereo" };
                crate::applog::work::told(
                    "import",
                    false,
                    &format!(
                        "the sound of a {} ({} KB) read: {:.2} s at {} Hz, {channels}",
                        crate::applog::work::kind_of(&f.name),
                        bytes.len() / 1024,
                        pcm.seconds(),
                        pcm.rate
                    ),
                );
                Ok(Taken::Sound(stem(&f.name), pcm))
            }
            None if crate::video_api::unread(job.wants_ffmpeg, &f.path) == VideoRefusal::NeedsFfmpeg => {
                Err(refusal(VideoRefusal::NeedsFfmpeg))
            }
            None if movie_named => Err("the movie has no sound".to_owned()),
            None => Err("the sound couldn't be read".to_owned()),
        };
    }
    if target == ImportFor::Library
        && (BRUSH_ENDINGS.contains(&end.as_str()) || PALETTE_ENDINGS.contains(&end.as_str()))
    {
        let bytes = read_file(job, &f.path, base, share)?;
        return Ok(if BRUSH_ENDINGS.contains(&end.as_str()) {
            Taken::Brushes(f.name.clone(), bytes)
        } else {
            Taken::Palette(bytes)
        });
    }
    // a project file by its ending, or by what it holds when its name lost the ending on its way
    // here (a download or a share names it "….zip", or gives it no ending at all)
    let project_held = || {
        !PICTURE_ENDINGS.contains(&end.as_str())
            && tooncraft_engine::projfile::peek_path(std::path::Path::new(&f.path)).is_ok()
    };
    if target == ImportFor::Library && (end == crate::library_import::PROJECT_ENDING || project_held()) {
        nested(IMPORTING_PROJECT);
        // read here, away from the interface's thread, which then only takes it in: a piece at a
        // time within the memory free, as opening one is (an asset pack can take more than the
        // device holds), never the whole file at once
        let opened = crate::read_project_within(std::path::Path::new(&f.path), job.free).map_err(|e| match e {
            crate::FileError::NotEnoughMemory { .. } => e.to_string(),
            _ => crate::library_import::UNREADABLE_PROJECT.to_owned(),
        })?;
        if job.cancelled() {
            return Err(String::new());
        }
        job.set_progress(base + share);
        return Ok(Taken::Project(Box::new(opened.project)));
    }
    if matches!(target, ImportFor::Library | ImportFor::ImageSequence)
        && crate::editor::svg_import::SVG_ENDINGS.contains(&end.as_str())
    {
        nested(IMPORTING_SVG);
        let bytes = read_file(job, &f.path, base, share * SVG_READ_SHARE)?;
        let making = (base + share * SVG_READ_SHARE, share * (1.0 - SVG_READ_SHARE));
        return svg_file(job, &f.name, bytes, making);
    }
    if target == ImportFor::Library && crate::psd_import::PSD_ENDINGS.contains(&end.as_str()) {
        nested(IMPORTING_PSD);
        let bytes = read_file(job, &f.path, base, share)?;
        return Ok(Taken::Psd(f.name.clone(), bytes));
    }
    nested(if end == "gif" { IMPORTING_GIF } else { IMPORTING_IMAGE });
    let bytes = read_file(job, &f.path, base, share)?;
    if target == ImportFor::Image && crate::editor::svg_import::is_svg(&f.name, &bytes) {
        return svg_file(job, &f.name, bytes, (base + share, 0.0));
    }
    if matches!(target, ImportFor::Library | ImportFor::Image) && crate::psd_import::is_psd(&f.name, &bytes) {
        return Ok(Taken::Psd(f.name.clone(), bytes));
    }
    match decode_picture(&bytes) {
        Ok(p) => Ok(Taken::Picture(f.name.clone(), p)),
        Err(why) => Err(match end.as_str() {
            "ttf" | "otf" => "fonts can't be taken into the Library".to_owned(),
            _ => why,
        }),
    }
}

/// The share of an SVG's part of the bar its reading fills (its layers made fill the rest).
const SVG_READ_SHARE: f32 = 0.1;

/// SVG file `bytes` with its layers made (a large file's take seconds), the bar moving from `base`
/// over `share` meanwhile; an empty line when the job was called off.
fn svg_file(job: &Job, name: &str, bytes: Vec<u8>, (base, share): (f32, f32)) -> Result<Taken, String> {
    let file = match job.svg_place {
        Some(place) => SvgFile::made(name, bytes, place, &mut |f| {
            job.set_progress(base + share * f);
            !job.cancelled()
        })
        .ok_or_else(String::new)?,
        None => bytes.into(),
    };
    Ok(Taken::Svg(name.to_owned(), file))
}

/// Every file of `files` taken in for `target`, in turn, the bar split evenly among them: what
/// they gave, and the first that couldn't be. Called off, it stops there.
pub(crate) fn gather(
    job: &Job,
    decoder: Option<&Arc<dyn VideoDecoder>>,
    target: ImportFor,
    files: &[ImportPath],
) -> Gathered {
    let mut out = Gathered::default();
    // the first file that wasn't taken, and why (none: Cancel stopped it)
    let mut first: Option<Option<String>> = None;
    let n = files.len().max(1) as f32;
    for (i, f) in files.iter().enumerate() {
        if job.cancelled() {
            break;
        }
        let short = f.name.rsplit(['/', '\\']).next().unwrap_or(&f.name).to_owned();
        match take(job, decoder, target, f, (i as f32 / n, 1.0 / n)) {
            Ok(t) => out.taken.push(t),
            Err(why) if why.is_empty() => break,
            Err(why) => {
                first.get_or_insert(Some(format!("{short}: {why}")));
            }
        }
        *job.title.lock() = import_title(target);
        job.set_progress((i + 1) as f32 / n);
    }
    if job.cancelled() {
        first.get_or_insert(None);
    }
    out.failed = first.flatten();
    out
}

impl Session {
    /// What `taken` (of `files` picked) holds put in for `target`; `report` told of it. How many
    /// project files were taken in (the Library stays open for them).
    fn put_in(&self, target: ImportFor, files: usize, taken: Vec<Taken>, report: &mut ImportReport) -> u32 {
        let as_symbols = self.with(|st| st.prefs.on(Pref::ImagesAsSymbols));
        let mut projects = 0;
        let mut pictures = Vec::new();
        let (mut movies, mut sounds, mut svgs) = (Vec::new(), Vec::new(), Vec::new());
        for t in taken {
            match t {
                Taken::Picture(name, p) => pictures.push((name, p)),
                // into the open clip's drawing, each one an undo step (an image sequence's own
                // frames)
                Taken::Svg(name, file) if target == ImportFor::ImageSequence => svgs.push((name, file)),
                Taken::Svg(name, file) => match self.edit(|e| e.import_svg_file(&name, file)) {
                    Ok(()) => report.clips += 1,
                    Err(why) => report.failed.push(format!("{name}: {why}")),
                },
                Taken::Movie(name, bytes, facts) => movies.push((name, bytes, facts)),
                Taken::Sound(name, pcm) => sounds.push((name, pcm)),
                Taken::Brushes(name, bytes) => match self.import_brushes(bytes, name.clone()) {
                    Ok(note) => {
                        report.others += 1;
                        report.notes.extend(note);
                    }
                    Err(e) => report.failed.push(format!("{name}: {e}")),
                },
                Taken::Palette(bytes) => match self.import_palette(bytes) {
                    Ok(_) => report.others += 1,
                    Err(e) => report.failed.push(e.to_string()),
                },
                // into the open project whole, each one an undo step
                Taken::Project(project) => {
                    let m = self.edit(|e| e.import_project(*project));
                    projects += 1;
                    report.clips += u32::try_from(m.scenes + m.clips).unwrap_or(u32::MAX);
                    report.videos += u32::try_from(m.videos).unwrap_or(u32::MAX);
                    report.sounds += u32::try_from(m.sounds).unwrap_or(u32::MAX);
                }
                // into the open clip, each one an undo step
                Taken::Psd(name, bytes) => {
                    let options = self.psd_options();
                    match self.edit(|e| e.import_psd(&name, &bytes, options)) {
                        Ok(made) => {
                            report.clips += 1;
                            if made.missing_image {
                                report.notes.push(format!("{name}: {}", crate::psd_import::NO_FLATTENED_PICTURE));
                            }
                        }
                        Err(why) => report.failed.push(format!("{name}: {why}")),
                    }
                }
            }
        }
        match target {
            // one file picked: kept in the Library and put into the open clip as well
            ImportFor::Library if files == 1 => {
                if let Some((name, bytes, facts)) = movies.pop() {
                    let made = self.edit(|e| e.library_add_video(&name, bytes, facts).map(|id| e.insert_video(id)));
                    match made {
                        Ok(_) => report.videos += 1,
                        Err(why) => report.failed.push(format!("{name}: {}", refusal(why))),
                    }
                } else if let Some((name, pcm)) = sounds.pop() {
                    if self.edit(|e| e.library_add_sound(&name, &pcm).is_some_and(|id| e.insert_sound(id))) {
                        report.sounds += 1;
                    }
                } else if let Some((name, picture)) = pictures.pop() {
                    let still = picture.frames.len() <= 1;
                    let done = if as_symbols || !still {
                        self.edit(|e| {
                            e.library_add_picture(&name, &picture).is_some_and(|id| e.insert_picture_clip(id))
                        })
                    } else {
                        self.edit(|e| e.import_image(&name, &picture, false))
                    };
                    if done {
                        report.clips += 1;
                    }
                }
            }
            ImportFor::Library => {
                let done = self.edit(|e| e.library_take_in(&pictures, movies, sounds, as_symbols));
                report.clips += done.clips + done.layers;
                report.videos += done.videos;
                report.sounds += done.sounds;
                report.failed.extend(done.failed.into_iter().map(|(name, why)| format!("{name}: {}", refusal(why))));
            }
            ImportFor::Video => {
                for (name, bytes, facts) in movies {
                    match self.edit(|e| e.import_video(&name, bytes, facts)) {
                        Ok(_) => report.videos += 1,
                        Err(why) => report.failed.push(format!("{name}: {}", refusal(why))),
                    }
                }
            }
            ImportFor::Image => {
                for (name, picture) in pictures {
                    if self.edit(|e| e.import_image(&name, &picture, as_symbols)) {
                        report.clips += 1;
                    } else {
                        report.failed.push(format!("{name}: the picture couldn't be put in"));
                    }
                }
            }
            ImportFor::Audio => {
                for (name, pcm) in sounds {
                    if self.edit(|e| e.import_sound(&name, &pcm, false)) {
                        report.sounds += 1;
                    }
                }
            }
            ImportFor::ImageSequence => {
                use crate::editor::video::SequenceFile;
                let files: Vec<(String, SequenceFile)> = pictures
                    .into_iter()
                    .map(|(name, p)| (name, SequenceFile::Picture(p)))
                    .chain(svgs.into_iter().map(|(name, file)| (name, SequenceFile::Svg(file))))
                    .collect();
                report.clips += self.edit(|e| e.import_image_sequence(files));
            }
        }
        projects
    }
}

#[uniffi::export]
impl Session {
    /// Starts taking in `files` for `target` on a thread of its own: the progress sheet shows
    /// while they are read, and the next [`Session::import_done`] after puts in what they gave.
    /// False while another import runs.
    pub fn start_import(&self, target: ImportFor, files: Vec<ImportPath>) -> bool {
        let (svg_place, wants) = self.with(|st| (st.editor.svg_place(), st.media.wants_ffmpeg));
        let job = Job::new(target, files.len()).within(self.memory_free()).placing(svg_place).asking(wants);
        let job = Arc::new(job);
        let decoder = self.with(|st| {
            if st.import.is_some() || st.rasterize.is_some() {
                return None;
            }
            st.import = Some(job.clone());
            Some(st.media.deck.decoder())
        });
        let Some(decoder) = decoder else {
            crate::applog::work::told("import", true, "an import asked for while another ran: refused");
            return false;
        };
        let kinds: Vec<String> = files.iter().map(|f| crate::applog::work::kind_of(&f.name)).collect();
        crate::applog::work::told(
            "import",
            false,
            &format!("import started for {target:?}: {} files ({})", files.len(), kinds.join(", ")),
        );
        let (worker, shared) = (job.clone(), Arc::downgrade(&self.shared));
        let spawned = std::thread::Builder::new().name("import".into()).spawn(move || {
            let gathered = gather(&worker, decoder.as_ref(), target, &files);
            *worker.gathered.lock() = Some(gathered);
            if let Some(s) = shared.upgrade() {
                s.wake.notify_all();
            }
        });
        if let Err(e) = spawned {
            crate::applog::work::told("import", true, &format!("the import's thread couldn't start: {e}"));
            *job.gathered.lock() =
                Some(Gathered { taken: Vec::new(), failed: Some("The import couldn't start.".to_owned()) });
        }
        true
    }

    /// The progress sheet while an import's files are read, or rows are rasterized or merged.
    pub fn progress_sheet(&self) -> Option<ProgressSheet> {
        let Some(job) = self.with(|st| st.import.clone()) else { return self.rasterize_sheet() };
        if job.gathered.lock().is_some() {
            return None;
        }
        let title = (*job.title.lock()).to_owned();
        Some(ProgressSheet { title, fraction: *job.progress.lock(), cancellable: true })
    }

    /// Whether an import is under way (or read, waiting for [`Session::import_done`]);
    /// rows being rasterized go the same way, under the same sheet.
    pub fn importing(&self) -> bool {
        self.with(|st| st.import.is_some() || st.rasterize.is_some())
    }

    /// The sheet's Cancel: the import stops; the file being read and those after it don't go in.
    pub fn cancel_import(&self) {
        if let Some(job) = self.with(|st| st.import.clone()) {
            job.cancelled.store(true, Ordering::SeqCst);
        }
        self.cancel_rasterize();
    }

    /// Once an import's files are read: what they gave put in, and what it did (told once; none
    /// while it runs).
    pub fn import_done(&self) -> Option<ImportReport> {
        let Some(job) = self.with(|st| st.import.clone()) else {
            // rows rasterized: put in, with nothing to tell
            return self.rasterize_over().map(|_| ImportReport::default());
        };
        let gathered = job.gathered.lock().take()?;
        self.with(|st| st.import = None);
        let mut report = ImportReport::default();
        let projects = self.put_in(job.target, job.files, gathered.taken, &mut report);
        // what went in is saved at once, as after every import
        if report.clips + report.videos + report.sounds + report.others > 0 {
            let now = self.shared.now();
            self.with(|st| st.autosave.due_now(now));
        }
        // one alert: the first file that wasn't taken (none when that was Cancel's)
        let stopped = job.cancelled() && gathered.failed.is_none();
        crate::applog::work::told(
            "import",
            gathered.failed.is_some() || !report.failed.is_empty(),
            &format!(
                "import for {:?} {} in {} ms: {} clips, {} videos, {} sounds, {} others taken; {} refused{}{}",
                job.target,
                if job.cancelled() { "cancelled" } else { "done" },
                job.started.elapsed().as_millis(),
                report.clips,
                report.videos,
                report.sounds,
                report.others,
                report.failed.len(),
                gathered
                    .failed
                    .as_deref()
                    .map_or_else(String::new, |f| format!("; stopped: {}", crate::applog::work::why_only(f))),
                report
                    .failed
                    .first()
                    .map_or_else(String::new, |f| format!("; the first refused: {}", crate::applog::work::why_only(f)))
            ),
        );
        let first = if stopped { None } else { gathered.failed.or_else(|| report.failed.first().cloned()) };
        report.failed = first.into_iter().collect();
        report.close_library = job.target == ImportFor::Library
            && job.files == 1
            && report.failed.is_empty()
            && !job.cancelled()
            && projects == 0
            && report.clips + report.videos + report.sounds + report.others > 0;
        Some(report)
    }
}

#[cfg(test)]
#[path = "media_import/tests.rs"]
mod tests;
