//! Exporting: the settings (the app's, the project's and the sheet's own), and the jobs that turn
//! the project into files: a movie, an animated GIF, a picture, a sequence of pictures (of the
//! frames, or of each row's drawings), or the project file.
//!
//! A job works on its own copy of the project, a step at a time, so the interface can show its
//! progress and call it off; its frames are drawn ahead of the steps, several at once (see
//! `export_frames`). An H.264 movie's frames go out to the system's encoder (the
//! interface's part), and its encoded pictures come back here to be put in the file; a movie that
//! keeps its transparency is ProRes 4444, encoded here.

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use tooncraft_engine::audio::{self, Pcm};
use tooncraft_engine::export::frames::{self, At, Range};
use tooncraft_engine::export::gif::{GifOptions, GifWriter};
use tooncraft_engine::export::image::ImageFormat;
use tooncraft_engine::export::movie::{Container, MovieWriter, VideoCodec};
use tooncraft_engine::export::psd_frame::{self, PsdSettings, PsdSource};
use tooncraft_engine::export::render::{self, Antialiasing, Resampling};
use tooncraft_engine::project::{Clip, Drawing, Project};
use tooncraft_engine::projfile::ProjectExport;

use crate::export_frames::{self, Ahead, Got, GpuSmoothing, Make, Source, Stopper};

/// The size effects are worked on within for exports: the high render quality's (whether an
/// export follows Settings' quality is to check on the reference).
const EFFECT_CAP: u32 =
    tooncraft_engine::effects::render::QUALITY_CAPS[tooncraft_engine::effects::render::DEFAULT_QUALITY];

/// The sheet's tabs (its export types), in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, uniffi::Enum)]
pub enum ExportTab {
    #[default]
    Video,
    Gif,
    Image,
    ImageSequence,
    Psd,
    Project,
}

impl ExportTab {
    pub const ALL: [ExportTab; 6] = [
        ExportTab::Video,
        ExportTab::Gif,
        ExportTab::Image,
        ExportTab::ImageSequence,
        ExportTab::Psd,
        ExportTab::Project,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ExportTab::Video => "Video",
            ExportTab::Gif => "GIF",
            ExportTab::Image => "Image",
            ExportTab::ImageSequence => "Image Sequence",
            ExportTab::Psd => "PSD",
            ExportTab::Project => "Project",
        }
    }

    pub fn index(self) -> usize {
        ExportTab::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }

    fn from_index(i: i64) -> ExportTab {
        usize::try_from(i).ok().and_then(|i| ExportTab::ALL.get(i)).copied().unwrap_or_default()
    }

    /// Whether the type takes one frame.
    pub fn single_frame(self, psd: PsdMode) -> bool {
        match self {
            ExportTab::Image => true,
            ExportTab::Psd => psd == PsdMode::SingleFrame,
            _ => false,
        }
    }
}

/// A movie's codec as chosen (kept in the project); only with transparency on in a QuickTime movie
/// does it matter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Codec {
    #[default]
    H264,
    Hevc,
    ProRes4444,
}

impl Codec {
    pub const ALL: [Codec; 3] = [Codec::H264, Codec::Hevc, Codec::ProRes4444];

    pub fn label(self) -> &'static str {
        match self {
            Codec::H264 => "H.264",
            Codec::Hevc => "HEVC/H.265",
            Codec::ProRes4444 => "ProRes 4444",
        }
    }

    pub fn from_raw(v: u8) -> Codec {
        Codec::ALL.get(usize::from(v)).copied().unwrap_or_default()
    }

    pub fn raw(self) -> u8 {
        Codec::ALL.iter().position(|c| *c == self).unwrap_or(0) as u8
    }
}

/// The codecs keeping transparency that movies can be made with here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AlphaCodecs {
    pub hevc: bool,
    pub prores: bool,
}

impl AlphaCodecs {
    /// Ours on every platform: ProRes 4444 by our own encoder; HEVC with alpha by none (no system
    /// encoder of Android's or Windows' has it).
    pub const OURS: AlphaCodecs = AlphaCodecs { hevc: false, prores: true };

    /// Whether the Codec card shows (its Include Transparency switch).
    pub fn card(self) -> bool {
        self.hevc || self.prores
    }

    /// Whether the card has its Codec row: only with both to choose between.
    pub fn choice(self) -> bool {
        self.hevc && self.prores
    }
}

impl Default for AlphaCodecs {
    fn default() -> AlphaCodecs {
        AlphaCodecs::OURS
    }
}

/// The codec a movie is made with: H.264 unless a QuickTime movie keeps its transparency; then the
/// kept codec, or the other one keeping transparency where it isn't to be had (H.264 at the last).
pub fn movie_codec(container: Container, transparency: bool, kept: Codec, can: AlphaCodecs) -> Codec {
    if container != Container::QuickTime || !transparency {
        return Codec::H264;
    }
    match kept {
        Codec::H264 => Codec::H264,
        Codec::Hevc if can.hevc => Codec::Hevc,
        Codec::ProRes4444 if can.prores => Codec::ProRes4444,
        Codec::Hevc if can.prores => Codec::ProRes4444,
        Codec::ProRes4444 if can.hevc => Codec::Hevc,
        _ => Codec::H264,
    }
}

/// The kept codec once Include Transparency is switched on: H.264 becomes HEVC, and so does ProRes
/// 4444 where it isn't to be had.
pub fn codec_with_transparency(kept: Codec, can: AlphaCodecs) -> Codec {
    match kept {
        Codec::H264 => Codec::Hevc,
        Codec::ProRes4444 if !can.prores => Codec::Hevc,
        c => c,
    }
}

/// Anti-aliasing quality, best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AaQuality {
    Best,
    #[default]
    High,
    Medium,
    Low,
    None,
}

impl AaQuality {
    pub const ALL: [AaQuality; 5] =
        [AaQuality::Best, AaQuality::High, AaQuality::Medium, AaQuality::Low, AaQuality::None];

    /// How many times a frame is drawn to smooth it: Best 33, High 17, Medium 9, Low and None once.
    pub fn passes(self) -> usize {
        match self {
            AaQuality::Best => 33,
            AaQuality::High => 17,
            AaQuality::Medium => 9,
            AaQuality::Low | AaQuality::None => 1,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AaQuality::Best => "Best (Slowest)",
            AaQuality::High => "High",
            AaQuality::Medium => "Medium",
            AaQuality::Low => "Low",
            AaQuality::None => "None (Fastest)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AaMode {
    #[default]
    Automatic,
    AlwaysEnabled,
}

impl AaMode {
    pub const ALL: [AaMode; 2] = [AaMode::Automatic, AaMode::AlwaysEnabled];

    pub fn label(self) -> &'static str {
        match self {
            AaMode::Automatic => "Automatic",
            AaMode::AlwaysEnabled => "Always Enabled",
        }
    }
}

/// What a PSD export makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PsdMode {
    #[default]
    SingleFrame,
    FrameTimeline,
    VideoTimeline,
    PsdSequence,
}

impl PsdMode {
    pub const ALL: [PsdMode; 4] =
        [PsdMode::SingleFrame, PsdMode::FrameTimeline, PsdMode::VideoTimeline, PsdMode::PsdSequence];

    pub fn label(self) -> &'static str {
        match self {
            PsdMode::SingleFrame => "Single Frame",
            PsdMode::FrameTimeline => "Frame Timeline",
            PsdMode::VideoTimeline => "Video Timeline",
            PsdMode::PsdSequence => "PSD Sequence",
        }
    }
}

pub const RESAMPLINGS: [Resampling; 3] =
    [Resampling::Standard, Resampling::Nearest, Resampling::NearestWithSharpVectors];

pub fn resampling_label(r: Resampling) -> &'static str {
    match r {
        Resampling::Standard => "Standard",
        Resampling::Nearest => "Nearest Neighbor",
        Resampling::NearestWithSharpVectors => "Nearest With Sharp Vectors",
    }
}

pub fn image_label(f: ImageFormat) -> &'static str {
    match f {
        ImageFormat::Png => "PNG",
        ImageFormat::Jpeg => "JPEG",
        ImageFormat::Tiff => "TIFF",
        ImageFormat::Bmp => "BMP",
        ImageFormat::Tga => "TGA",
    }
}

pub const CONTAINERS: [Container; 2] = [Container::Mp4, Container::QuickTime];

pub fn container_label(c: Container) -> &'static str {
    match c {
        Container::Mp4 => "MP4",
        Container::QuickTime => "MOV",
    }
}

/// The ranges, as the sheet's segments name them.
pub const RANGES: [(Range, &str); 2] = [(Range::CurrentClip, "Current Clip"), (Range::AllScenes, "All Scenes")];

/// The PSD options, kept with the app's export settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PsdOptions {
    pub mode: PsdMode,
    /// Effects rasterized (else left out).
    pub rasterize_effects: bool,
    pub rasterize_vectors: bool,
    pub rasterize_text: bool,
    pub groups: bool,
}

impl Default for PsdOptions {
    fn default() -> PsdOptions {
        PsdOptions {
            mode: PsdMode::SingleFrame,
            rasterize_effects: true,
            rasterize_vectors: false,
            rasterize_text: false,
            groups: false,
        }
    }
}

/// The export settings the app keeps across projects.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExportPrefs {
    pub tab: ExportTab,
    pub video_file: Container,
    pub image_file: ImageFormat,
    /// 0..1.
    pub jpeg_quality: f32,
    /// 1..16.
    pub gif_bit_depth: u32,
    /// 0..1.
    pub gif_threshold: f32,
    pub dithering: bool,
    pub resampling: Resampling,
    pub aa_quality: AaQuality,
    pub aa_mode: AaMode,
    pub drawing_sequences: bool,
    pub psd: PsdOptions,
}

impl ExportPrefs {
    /// How the export smooths its frames: the quality's passes when its resampling is Standard
    /// (Nearest keeps pixels crisp) or with Always Enabled; with Always Enabled whatever the frame
    /// shows, else only frames showing something moved, turned or scaled.
    pub fn antialiasing(&self) -> Antialiasing {
        let always = self.aa_mode == AaMode::AlwaysEnabled;
        let passes = if self.resampling == Resampling::Standard || always { self.aa_quality.passes() } else { 1 };
        Antialiasing { passes, always }
    }
}

impl Default for ExportPrefs {
    fn default() -> ExportPrefs {
        ExportPrefs {
            tab: ExportTab::Video,
            video_file: Container::Mp4,
            image_file: ImageFormat::Png,
            jpeg_quality: 1.0,
            gif_bit_depth: 16,
            gif_threshold: 0.5,
            dithering: true,
            resampling: Resampling::Standard,
            aa_quality: AaQuality::High,
            aa_mode: AaMode::Automatic,
            drawing_sequences: false,
            psd: PsdOptions::default(),
        }
    }
}

fn index_of<T: PartialEq + Copy>(all: &[T], v: T) -> i64 {
    all.iter().position(|x| *x == v).unwrap_or(0) as i64
}

fn pick<T: Copy + Default>(all: &[T], i: Option<i64>) -> Option<T> {
    i.and_then(|i| usize::try_from(i).ok()).and_then(|i| all.get(i)).copied()
}

impl ExportPrefs {
    /// The GIF tab's settings as the GIF's own.
    pub fn gif_options(&self) -> GifOptions {
        GifOptions {
            bit_depth: self.gif_bit_depth,
            dithering: self.dithering,
            alpha_threshold: (self.gif_threshold * 255.0) as u8,
        }
    }

    /// From the settings file's `export` object, leniently.
    pub fn from_json(v: &Value) -> ExportPrefs {
        let d = ExportPrefs::default();
        let int = |k: &str| v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite()).map(|x| x.round() as i64);
        let num = |k: &str| v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite());
        let flag = |k: &str, d: bool| v.get(k).and_then(Value::as_bool).unwrap_or(d);
        let p = v.get("psd");
        let pint = |k: &str| p.and_then(|p| p.get(k)).and_then(Value::as_f64).map(|x| x.round() as i64);
        let pflag = |k: &str, d: bool| p.and_then(|p| p.get(k)).and_then(Value::as_bool).unwrap_or(d);
        ExportPrefs {
            tab: int("tab").map_or(d.tab, ExportTab::from_index),
            video_file: pick(&CONTAINERS, int("videoFileType")).unwrap_or(d.video_file),
            image_file: pick(&ImageFormat::ALL, int("imageFileType")).unwrap_or(d.image_file),
            jpeg_quality: num("jpegQuality").map_or(d.jpeg_quality, |x| x.clamp(0.0, 1.0) as f32),
            gif_bit_depth: int("gifBitDepth").map_or(d.gif_bit_depth, |x| x.clamp(1, 16) as u32),
            gif_threshold: num("gifAlphaThreshold").map_or(d.gif_threshold, |x| x.clamp(0.0, 1.0) as f32),
            dithering: flag("dithering", d.dithering),
            resampling: pick(&RESAMPLINGS, int("resampling")).unwrap_or(d.resampling),
            aa_quality: pick(&AaQuality::ALL, int("aaQuality")).unwrap_or(d.aa_quality),
            aa_mode: pick(&AaMode::ALL, int("aaMode")).unwrap_or(d.aa_mode),
            drawing_sequences: flag("drawingSequences", d.drawing_sequences),
            psd: PsdOptions {
                mode: pick(&PsdMode::ALL, pint("mode")).unwrap_or(d.psd.mode),
                rasterize_effects: pflag("rasterizeEffects", d.psd.rasterize_effects),
                rasterize_vectors: pflag("rasterizeVectors", d.psd.rasterize_vectors),
                rasterize_text: pflag("rasterizeText", d.psd.rasterize_text),
                groups: pflag("groups", d.psd.groups),
            },
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "tab": self.tab.index(),
            "videoFileType": index_of(&CONTAINERS, self.video_file),
            "imageFileType": index_of(&ImageFormat::ALL, self.image_file),
            "jpegQuality": self.jpeg_quality,
            "gifBitDepth": self.gif_bit_depth,
            "gifAlphaThreshold": self.gif_threshold,
            "dithering": self.dithering,
            "resampling": index_of(&RESAMPLINGS, self.resampling),
            "aaQuality": index_of(&AaQuality::ALL, self.aa_quality),
            "aaMode": index_of(&AaMode::ALL, self.aa_mode),
            "drawingSequences": self.drawing_sequences,
            "psd": {
                "mode": index_of(&PsdMode::ALL, self.psd.mode),
                "rasterizeEffects": self.psd.rasterize_effects,
                "rasterizeVectors": self.psd.rasterize_vectors,
                "rasterizeText": self.psd.rasterize_text,
                "groups": self.psd.groups,
            },
        })
    }
}

/// The largest export side.
pub const MOST_SIDE: u32 = 8192;

/// The sheet's own settings, while it is open.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportSheet {
    pub name: String,
    pub range: Range,
    /// Numbered across the range, from 1.
    pub first: u32,
    pub last: u32,
    /// The single frame (Image, a single-frame PSD), numbered across the range.
    pub frame: u32,
    pub keep_aspect: bool,
    pub fps: u32,
    /// The preview's frame, numbered across the range.
    pub preview: u32,
}

/// What a project's range holds.
pub fn spans(project: &Project, range: Range, scene: usize) -> Vec<(usize, u32)> {
    frames::spans(project, range, scene)
}

/// `frame` of `scene` numbered across `range`.
pub fn numbered(project: &Project, range: Range, scene: usize, frame: u32) -> u32 {
    match range {
        Range::CurrentClip => frame,
        Range::AllScenes => {
            let before: u32 = project.scenes.iter().take(scene).map(|c| c.length()).sum();
            before + frame
        }
    }
}

impl ExportSheet {
    /// The sheet as it opens on `range` of `project`, at `frame` of `scene` (the clip exported:
    /// its rate the sheet's).
    pub fn open(project: &Project, range: Range, scene: usize, frame: u32) -> ExportSheet {
        let total = frames::total(&spans(project, range, scene)).max(1);
        let fps = project.scenes.get(scene).map_or(24, |c| c.fps);
        ExportSheet {
            name: project.name.clone(),
            range,
            first: 1,
            last: total,
            frame: numbered(project, range, scene, frame).clamp(1, total),
            keep_aspect: true,
            fps,
            preview: 1,
        }
    }

    /// Keeps the frames within a range of `total` frames.
    pub fn clamp(&mut self, total: u32) {
        let total = total.max(1);
        self.last = self.last.clamp(1, total);
        self.first = self.first.clamp(1, self.last);
        self.frame = self.frame.clamp(1, total);
        self.preview = self.preview.clamp(1, total);
    }
}

/// A name as a file's: path separators and characters file systems refuse cut out, the pieces
/// joined by underscores ("_" when nothing is left).
pub fn file_name(name: &str) -> String {
    let parts: Vec<&str> = name
        .split(|c: char| matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control())
        .collect();
    let joined = parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("_");
    let trimmed = joined.trim().trim_end_matches('.').to_owned();
    if trimmed.is_empty() { "_".to_owned() } else { trimmed }
}

/// A frame's number in a sequence: from 1, padded with zeros to as many digits as `count` has.
pub fn numbered_name(stem: &str, n: usize, count: usize, extension: &str) -> String {
    let digits = count.max(1).to_string().len();
    format!("{stem}_{n:0digits$}.{extension}")
}

/// A movie's bit rate: a fifth of a bit a pixel a frame, at least a megabit a second.
pub fn bit_rate(width: u32, height: u32, fps: u32) -> u32 {
    let bits = f64::from(width) * f64::from(height) * f64::from(fps.max(1)) * 0.2;
    bits.clamp(1_000_000.0, f64::from(u32::MAX)) as u32
}

/// What a job makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ExportJobKind {
    /// The frames go through the system's encoder: [`crate::Session::export_video_frame`] and back.
    Video,
    /// The job makes its files itself, a step at a time.
    Files,
}

/// A job as it starts.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ExportJobInfo {
    pub kind: ExportJobKind,
    /// Its steps (a movie's frames).
    pub steps: u32,
    /// A movie with a sound track (its samples from `Session::export_audio`, AAC through the
    /// system's encoder).
    pub audio: bool,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bit_rate: u32,
}

/// How far a job has got.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct ExportProgress {
    pub done: u32,
    pub steps: u32,
}

/// A finished export: its file or folder, the name to give it, its media type.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ExportResult {
    pub path: String,
    pub file_name: String,
    pub mime: String,
    pub folder: bool,
}

#[derive(Debug, Clone, PartialEq, uniffi::Error)]
pub enum ExportError {
    /// Nothing to export (no frames, or no job).
    Nothing,
    /// The file couldn't be written, as the system says.
    Write {
        reason: String,
    },
    /// The movie couldn't be made.
    Video {
        reason: String,
    },
    Cancelled,
    /// A PSD would need more layers than a file holds (`needed` of them, a folder counting twice).
    TooManyLayers {
        needed: u32,
    },
}

impl std::fmt::Display for ExportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExportError::Nothing => write!(f, "There's nothing to export."),
            ExportError::Write { reason } => write!(f, "The export couldn't be written: {reason}"),
            ExportError::Video { reason } => write!(f, "The video couldn't be made: {reason}"),
            ExportError::Cancelled => write!(f, "The export was called off."),
            ExportError::TooManyLayers { needed } => write!(
                f,
                "A PSD file can hold {} layers at most, and this one would need {needed}.",
                tooncraft_engine::export::psd::MAX_RECORDS
            ),
        }
    }
}

impl From<psd_frame::TooManyLayers> for ExportError {
    fn from(e: psd_frame::TooManyLayers) -> ExportError {
        ExportError::TooManyLayers { needed: u32::try_from(e.needed).unwrap_or(u32::MAX) }
    }
}

impl From<std::io::Error> for ExportError {
    fn from(e: std::io::Error) -> ExportError {
        ExportError::Write { reason: e.to_string() }
    }
}

/// One step of a job.
enum Step {
    /// A frame (scene, frame) for a movie, a GIF or a picture, lasting `seconds` in a GIF.
    Frame(At),
    /// A frame of a sequence, saved as file `n` of `count`.
    SequenceFrame { at: At, n: usize, count: usize },
    /// A drawing on its own: into `folder`, file `n` of `count` of its row.
    Drawing { scene: usize, row: usize, drawing: usize, folder: PathBuf, stem: String, n: usize, count: usize },
    /// The project file.
    ProjectFile,
    /// A frame as a layered PSD.
    Psd(At),
    /// A frame of a sequence of PSDs, saved as file `n` of `count`.
    PsdFrame { at: At, n: usize, count: usize },
    /// Frames as a PSD's frame animation, its flattened picture frame `still`.
    PsdFrames { frames: Vec<At>, still: At },
    /// Scenes (each with its first frame on the timeline, from 0) as a PSD's video timeline of
    /// `total` frames, its flattened picture frame `still`.
    PsdVideo { scenes: Vec<(usize, u32)>, total: u32, still: At },
}

/// The program named in the PSDs it writes.
pub const APP_NAME: &str = "ToonCraft";
/// A PSD's media type.
pub const PSD_MIME: &str = "image/vnd.adobe.photoshop";

/// The name of file `n` of a sequence of `count` PSDs: the number padded to one more digit than
/// the count has.
pub fn psd_sequence_name(stem: &str, n: usize, count: usize) -> String {
    let digits = count.max(1).to_string().len() + 1;
    format!("{stem}_{n:0digits$}.psd")
}

/// The size of the PSDs of scene `scene` of `project`: its camera's picture's when it has a camera,
/// else the project's canvas's.
fn psd_size(project: &Project, scene: usize) -> (u32, u32) {
    let canvas = (project.width, project.height);
    project.scenes.get(scene).map_or(canvas, |c| psd_frame::psd_canvas(c, canvas))
}

/// Runs `f` with what `project`'s PSDs are drawn from besides their scenes: its file ids, its
/// symbol clips (shown by smart objects) and what their frames are drawn with.
fn with_source<R>(project: &Project, f: impl FnOnce(PsdSource<'_>) -> R) -> R {
    let pictures = project.waiting_pictures();
    f(PsdSource { ids: &project.file, symbols: &project.symbols, pictures: &pictures })
}

/// Frame `at` of `project` as a layered PSD, the project's canvas's size (its camera's picture's
/// when the scene has a camera), its flattened picture drawn at that size. Refused when it would
/// need more layers than a PSD holds.
pub fn psd_of(project: &Project, at: At, settings: PsdSettings) -> Result<Vec<u8>, ExportError> {
    let canvas = (project.width, project.height);
    let Some(clip) = project.scenes.get(at.scene) else { return Ok(Vec::new()) };
    let size = psd_size(project, at.scene);
    let shown = project.with_symbols_at(clip, at.frame, canvas);
    let composite =
        render::frame(&shown, &project.file, at.frame, canvas, size.0, size.1, Resampling::Standard, EFFECT_CAP);
    with_source(project, |src| {
        psd_frame::frame_psd(&shown, src, at.frame, size, settings, &composite, APP_NAME, EFFECT_CAP)
    })
    .map_err(ExportError::from)
}

/// `frames` of `project` as a PSD's frame animation (at the first frame's scene's rate), its
/// flattened picture frame `still`; refused as [`psd_of`] is.
pub fn psd_frames_of(
    project: &Project,
    frames: &[At],
    still: At,
    settings: PsdSettings,
) -> Result<Vec<u8>, ExportError> {
    let canvas = (project.width, project.height);
    let shown: Vec<_> = frames
        .iter()
        .filter_map(|a| project.scenes.get(a.scene).map(|c| (project.with_symbols_at(c, a.frame, canvas), a.frame)))
        .collect();
    let fps = frames.first().and_then(|a| project.scenes.get(a.scene)).map_or(24, |c| c.fps);
    let size = frames.first().map_or(canvas, |a| psd_size(project, a.scene));
    let composite = draw(project, still, size.0, size.1, Resampling::Standard, Antialiasing::NONE);
    with_source(project, |src| {
        psd_frame::frames_psd(&shown, src, fps, size, settings, &composite, APP_NAME, EFFECT_CAP)
    })
    .map_err(ExportError::from)
}

/// `scenes` of `project` (each with its first frame on the timeline) as a PSD's video timeline of
/// `total` frames (at the first scene's rate), its flattened picture frame `still`; symbols shown
/// as on each scene's first frame; refused as [`psd_of`] is.
pub fn psd_video_of(
    project: &Project,
    scenes: &[(usize, u32)],
    total: u32,
    still: At,
    settings: PsdSettings,
) -> Result<Vec<u8>, ExportError> {
    let canvas = (project.width, project.height);
    let shown: Vec<_> = scenes
        .iter()
        .filter_map(|&(s, offset)| project.scenes.get(s).map(|c| (project.with_symbols_at(c, 1, canvas), offset)))
        .collect();
    let fps = scenes.first().and_then(|(s, _)| project.scenes.get(*s)).map_or(24, |c| c.fps);
    let size = scenes.first().map_or(canvas, |&(s, _)| psd_size(project, s));
    let composite = draw(project, still, size.0, size.1, Resampling::Standard, Antialiasing::NONE);
    with_source(project, |src| {
        psd_frame::video_psd(&shown, src, total, fps, size, settings, &composite, APP_NAME, EFFECT_CAP)
    })
    .map_err(ExportError::from)
}

enum Output {
    Movie(Option<MovieWriter<BufWriter<File>>>),
    Gif(Option<GifWriter<BufWriter<File>>>),
    Picture,
    Folder,
    ProjectFile,
}

/// An export under way.
pub struct ExportJob {
    project: Arc<Project>,
    steps: Vec<Step>,
    done: usize,
    width: u32,
    height: u32,
    fps: u32,
    resampling: Resampling,
    /// How frames are smoothed.
    aa: Antialiasing,
    format: ImageFormat,
    quality: f32,
    output: Output,
    /// The project file's bytes (a Project export), made as the job starts.
    project_file: Vec<u8>,
    /// How frames go into PSDs.
    psd: PsdSettings,
    result: ExportResult,
    /// A movie's sound, 44.1 kHz stereo, as long as the movie.
    audio: Option<Pcm>,
    /// A ProRes movie: its frames encoded here, a step each.
    prores: bool,
    /// The frames made ahead of the steps asking for them (none for a job of one frame or none).
    ahead: Option<Ahead>,
    /// Where its frames are smoothed on the GPU, if they are (those made ahead and those drawn
    /// here alike).
    gpu: Option<Arc<GpuSmoothing>>,
}

impl std::fmt::Debug for ExportJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExportJob").field("done", &self.done).field("steps", &self.steps.len()).finish_non_exhaustive()
    }
}

/// Everything a job is started from.
pub struct JobSettings<'a> {
    pub project: &'a Project,
    pub scene: usize,
    pub sheet: &'a ExportSheet,
    pub prefs: &'a ExportPrefs,
    pub export: &'a ProjectExport,
    /// The project file, for a Project export.
    pub project_file: Vec<u8>,
    /// The codecs keeping transparency to be had.
    pub codecs: AlphaCodecs,
    /// The memory free and all there is, where the system says (bytes): how many frames are
    /// drawn at once is kept within a share of it.
    pub memory: (Option<u64>, Option<u64>),
    /// The GPU the canvas draws on, where there is one: frames are smoothed on it.
    pub(crate) gpu: Option<export_frames::ExportGpu>,
}

/// A movie's least side: below it the system encoders refuse the size (Windows' software H.264
/// encoder takes 48, a graphics card's 50 and up, both sides).
pub const MOVIE_LEAST_SIDE: u32 = 64;

/// A movie's largest side.
pub const MOVIE_MOST_SIDE: u32 = 4096;

/// The most 16 × 16 blocks a movie's picture may hold (H.264's level 5.2, which the system
/// encoders stop at: 4096 × 2304).
pub const MOVIE_MOST_BLOCKS: u64 = 36_864;

/// The size a movie of `width` × `height` is encoded at: scaled down (the shape kept) to fit
/// [`MOVIE_MOST_SIDE`] and [`MOVIE_MOST_BLOCKS`], scaled up to [`MOVIE_LEAST_SIDE`] on its
/// shorter side, and even (encoders take even sizes).
pub fn movie_size(width: u32, height: u32) -> (u32, u32) {
    let (w, h) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let blocks = |w: f64, h: f64| (w / 16.0).ceil() * (h / 16.0).ceil();
    let most = f64::from(MOVIE_MOST_SIDE);
    let room = MOVIE_MOST_BLOCKS as f64;
    let mut scale = (most / w).min(most / h).min((room * 256.0 / (w * h)).sqrt()).min(1.0);
    // the blocks are whole: a step or two smaller while the edges' blocks don't fit
    for _ in 0..64 {
        if blocks(w * scale, h * scale) <= room {
            break;
        }
        scale *= 0.995;
    }
    let least = f64::from(MOVIE_LEAST_SIDE);
    if w.min(h) * scale < least {
        scale = least / w.min(h);
    }
    let side = |v: f64| {
        let v = (v * scale).round().clamp(least, most) as u32;
        v & !1
    };
    (side(w), side(h))
}

/// The export's size: the project's kept size, else the canvas's.
pub fn export_size(project: &Project, export: &ProjectExport) -> (u32, u32) {
    let (w, h) = export.size.unwrap_or((project.width, project.height));
    (w.clamp(1, MOST_SIDE), h.clamp(1, MOST_SIDE))
}

/// A frame of `project` drawn for an export.
pub fn draw(project: &Project, at: At, width: u32, height: u32, resampling: Resampling, aa: Antialiasing) -> Vec<u8> {
    draw_on(project, at, export_frames::Drawn { width, height, resampling, aa, cap: EFFECT_CAP }, None)
}

/// As [`draw`], smoothed on the GPU where `gpu` can.
fn draw_on(project: &Project, at: At, drawn: export_frames::Drawn, gpu: Option<&GpuSmoothing>) -> Vec<u8> {
    match project.scenes.get(at.scene) {
        Some(clip) => {
            let shown = project.with_symbols_at(clip, at.frame, (project.width, project.height));
            export_frames::draw_frame(&shown, project, at.frame, drawn, gpu)
        }
        None => vec![0; drawn.width as usize * drawn.height as usize * 4],
    }
}

/// A drawing on its own (its layers at their opacities, the row's left out), over clear, smoothed
/// on the processor (as the export draws it without a GPU).
#[cfg(test)]
pub(crate) fn draw_drawing(
    project: &Project,
    d: &Drawing,
    width: u32,
    height: u32,
    resampling: Resampling,
    aa: Antialiasing,
) -> Vec<u8> {
    draw_drawing_on(project, d, export_frames::Drawn { width, height, resampling, aa, cap: EFFECT_CAP }, None)
}

/// A drawing on its own (its layers at their opacities, the row's left out), over clear, smoothed on
/// the GPU where `gpu` can.
fn draw_drawing_on(project: &Project, d: &Drawing, drawn: export_frames::Drawn, gpu: Option<&GpuSmoothing>) -> Vec<u8> {
    let clip = project.with_symbols_at(&drawing_clip(d), 1, (project.width, project.height));
    export_frames::draw_frame(&clip, project, 1, drawn, gpu)
}

/// A clip of drawing `d` alone, from frame 1, on a row of its own (shown whole, normally).
fn drawing_clip(d: &Drawing) -> Clip {
    let mut clip = Clip {
        id: 0,
        name: String::new(),
        fps: 24,
        layers: Vec::new(),
        background: tooncraft_engine::colour::Rgba::WHITE,
        background_visible: false,
        background_infinite: false,
        background_in_symbols: false,
        paper: Default::default(),
        thumbnail_frame: 1,
        hierarchy: Default::default(),
        markers: Vec::new(),
        exact_fps: None,
    };
    let mut drawing = d.clone();
    drawing.start = 1;
    clip.layers.push(tooncraft_engine::project::AnimationLayer {
        id: 0,
        name: String::new(),
        visible: true,
        locked: false,
        onion_skin: false,
        opacity: 1.0,
        fill_reference: false,
        alpha_lock: false,
        drawings: vec![drawing],
        effects: Vec::new(),
        groups: Vec::new(),
        masking: Default::default(),
        blend: tooncraft_engine::blending::Blend::PassThrough,
        group: None,
        depth: 0,
        transform: Default::default(),
        keyframes: Default::default(),
        camera: None,
        sound: false,
        muted: false,
        video: None,
        parallax: tooncraft_engine::parallax::ParallaxLink::default(),
        transform_layer: None,
        followed: None,
    });
    clip
}

/// `name` made unique among `taken` ("Name", "Name 2", ...), and taken.
fn unique(name: String, taken: &mut Vec<String>) -> String {
    let mut out = name.clone();
    let mut n = 2;
    while taken.iter().any(|t| t.eq_ignore_ascii_case(&out)) {
        out = format!("{name} {n}");
        n += 1;
    }
    taken.push(out.clone());
    out
}

impl ExportJob {
    /// Starts a job writing into `folder` (made if missing).
    pub fn start(s: JobSettings<'_>, folder: &Path) -> Result<(ExportJob, ExportJobInfo), ExportError> {
        std::fs::create_dir_all(folder)?;
        let p = s.prefs;
        let sheet = s.sheet;
        let stem = file_name(&sheet.name);
        let spans = spans(s.project, sheet.range, s.scene);
        let total = frames::total(&spans);
        // a project file needs no frames (a part of a project has no scene)
        if total == 0 && p.tab != ExportTab::Project {
            return Err(ExportError::Nothing);
        }
        let (mut width, mut height) = export_size(s.project, s.export);
        let (first, last) = (sheet.first.clamp(1, total.max(1)), sheet.last.clamp(1, total.max(1)));
        let rate = frames::rate(s.project, &spans);
        let at = |n: u32| frames::locate(&spans, n);
        let mut steps = Vec::new();
        let mut fps = sheet.fps.clamp(1, 60);
        let tab = p.tab;
        let codec = movie_codec(p.video_file, s.export.transparency, Codec::from_raw(s.export.codec), s.codecs);
        let prores = tab == ExportTab::Video && codec == Codec::ProRes4444;
        let (output, result) = match tab {
            ExportTab::Video => {
                (width, height) = movie_size(width, height);
                steps = frames::plan(first, last.max(first), rate, fps)
                    .into_iter()
                    .filter_map(at)
                    .map(Step::Frame)
                    .collect();
                let path = folder.join(format!("{stem}.{}", p.video_file.extension()));
                let file = BufWriter::new(File::create(&path)?);
                let video = if prores { VideoCodec::ProRes4444 } else { VideoCodec::H264 };
                let movie = MovieWriter::with_codec(file, p.video_file, video, width, height, fps)?;
                (
                    Output::Movie(Some(movie)),
                    ExportResult {
                        path: path.to_string_lossy().into_owned(),
                        file_name: format!("{stem}.{}", p.video_file.extension()),
                        mime: p.video_file.mime().to_owned(),
                        folder: false,
                    },
                )
            }
            ExportTab::Gif => {
                steps = frames::plan(first, last.max(first), rate, fps)
                    .into_iter()
                    .filter_map(at)
                    .map(Step::Frame)
                    .collect();
                let path = folder.join(format!("{stem}.gif"));
                let opts = p.gif_options();
                let gif = GifWriter::new(BufWriter::new(File::create(&path)?), width, height, opts)?;
                (
                    Output::Gif(Some(gif)),
                    ExportResult {
                        path: path.to_string_lossy().into_owned(),
                        file_name: format!("{stem}.gif"),
                        mime: "image/gif".to_owned(),
                        folder: false,
                    },
                )
            }
            ExportTab::Image => {
                steps.extend(at(sheet.frame.clamp(1, total)).map(Step::Frame));
                let name = format!("{stem}.{}", p.image_file.extension());
                (
                    Output::Picture,
                    ExportResult {
                        path: folder.join(&name).to_string_lossy().into_owned(),
                        file_name: name,
                        mime: p.image_file.mime().to_owned(),
                        folder: false,
                    },
                )
            }
            ExportTab::ImageSequence => {
                let dir = folder.join(&stem);
                if dir.exists() {
                    std::fs::remove_dir_all(&dir)?;
                }
                std::fs::create_dir_all(&dir)?;
                if p.drawing_sequences {
                    steps = drawing_steps(s.project, &spans, first, last, &dir);
                } else {
                    let count = (first..=last).count();
                    steps = (first..=last)
                        .enumerate()
                        .filter_map(|(i, n)| at(n).map(|at| Step::SequenceFrame { at, n: i + 1, count }))
                        .collect();
                }
                (
                    Output::Folder,
                    ExportResult {
                        path: dir.to_string_lossy().into_owned(),
                        file_name: stem.clone(),
                        mime: "inode/directory".to_owned(),
                        folder: true,
                    },
                )
            }
            ExportTab::Project => {
                steps.push(Step::ProjectFile);
                let name = crate::project_file_name(sheet.name.clone());
                (
                    Output::ProjectFile,
                    ExportResult {
                        path: folder.join(&name).to_string_lossy().into_owned(),
                        file_name: name,
                        mime: "application/octet-stream".to_owned(),
                        folder: false,
                    },
                )
            }
            ExportTab::Psd => {
                // a PSD is the canvas's size
                (width, height) = (s.project.width, s.project.height);
                match p.psd.mode {
                    PsdMode::SingleFrame => {
                        steps.extend(at(sheet.frame.clamp(1, total)).map(Step::Psd));
                        let name = format!("{stem}.psd");
                        (
                            Output::Picture,
                            ExportResult {
                                path: folder.join(&name).to_string_lossy().into_owned(),
                                file_name: name,
                                mime: PSD_MIME.to_owned(),
                                folder: false,
                            },
                        )
                    }
                    PsdMode::PsdSequence => {
                        let dir = folder.join(&stem);
                        if dir.exists() {
                            std::fs::remove_dir_all(&dir)?;
                        }
                        std::fs::create_dir_all(&dir)?;
                        let count = (first..=last).count();
                        steps = (first..=last)
                            .enumerate()
                            .filter_map(|(i, n)| at(n).map(|at| Step::PsdFrame { at, n: i + 1, count }))
                            .collect();
                        (
                            Output::Folder,
                            ExportResult {
                                path: dir.to_string_lossy().into_owned(),
                                file_name: stem.clone(),
                                mime: "inode/directory".to_owned(),
                                folder: true,
                            },
                        )
                    }
                    PsdMode::FrameTimeline | PsdMode::VideoTimeline => {
                        let Some(still) = at(sheet.frame.clamp(1, total)) else { return Err(ExportError::Nothing) };
                        steps.push(if p.psd.mode == PsdMode::FrameTimeline {
                            Step::PsdFrames { frames: (first..=last).filter_map(at).collect(), still }
                        } else {
                            // every scene of the range end to end, whatever its first and last frames
                            let mut offset = 0;
                            let scenes = spans
                                .iter()
                                .map(|&(scene, len)| {
                                    let at = (scene, offset);
                                    offset += len;
                                    at
                                })
                                .collect();
                            Step::PsdVideo { scenes, total, still }
                        });
                        let name = format!("{stem}.psd");
                        (
                            Output::Picture,
                            ExportResult {
                                path: folder.join(&name).to_string_lossy().into_owned(),
                                file_name: name,
                                mime: PSD_MIME.to_owned(),
                                folder: false,
                            },
                        )
                    }
                }
            }
        };
        if steps.is_empty() {
            return Err(ExportError::Nothing);
        }
        if tab != ExportTab::Video && tab != ExportTab::Gif {
            fps = rate;
        }
        // a movie's sound when Include Audio is on and something exported has sound
        let audio =
            (tab == ExportTab::Video && s.export.audio).then(|| movie_sound(s.project, &steps, rate, fps)).flatten();
        let mut output = output;
        if let (Some(_), Output::Movie(Some(m))) = (&audio, &mut output) {
            m.audio(audio::RATE, 2, &[]);
        }
        let project = Arc::new(s.project.clone());
        let aa = p.antialiasing();
        let gpu = s.gpu.clone().map(|g| Arc::new(GpuSmoothing::new(g, s.memory.1)));
        let ahead = (steps.len() > 1).then(|| {
            let drawn = export_frames::Drawn { width, height, resampling: p.resampling, aa, cap: EFFECT_CAP };
            let (order, sources): (Vec<usize>, Vec<Source>) =
                steps.iter().enumerate().filter_map(|(i, step)| Some((i, frame_source(&project, step)?))).unzip();
            let budget = export_frames::memory_budget(s.memory.0, s.memory.1);
            let cores = std::thread::available_parallelism().map_or(2, std::num::NonZero::get);
            let workers = export_frames::workers(cores, width, height, aa.passes > 1, budget);
            Ahead::new(Arc::clone(&project), order, sources, drawn, workers, gpu.clone())
        });
        let info = ExportJobInfo {
            kind: if tab == ExportTab::Video && !prores { ExportJobKind::Video } else { ExportJobKind::Files },
            steps: u32::try_from(steps.len()).unwrap_or(u32::MAX),
            audio: audio.is_some(),
            width,
            height,
            fps,
            bit_rate: bit_rate(width, height, fps),
        };
        let job = ExportJob {
            project,
            steps,
            done: 0,
            width,
            height,
            fps,
            resampling: p.resampling,
            aa,
            format: p.image_file,
            quality: p.jpeg_quality,
            output,
            project_file: s.project_file,
            psd: PsdSettings {
                rasterize_effects: p.psd.rasterize_effects,
                rows_as_folders: p.psd.groups,
                rasterize_vectors: p.psd.rasterize_vectors,
                rasterize_text: p.psd.rasterize_text,
            },
            result,
            audio,
            prores,
            ahead,
            gpu,
        };
        Ok((job, info))
    }

    /// Stops the frames made ahead from anywhere (an export called off while a step waits for one).
    pub(crate) fn stopper(&self) -> Option<Stopper> {
        self.ahead.as_ref().map(Ahead::stopper)
    }

    /// How many frames are drawn at once (one where none are made ahead).
    pub fn frames_at_once(&self) -> usize {
        self.ahead.as_ref().map_or(1, Ahead::worker_count)
    }

    /// The count of its frames smoothed on the GPU, if they are smoothed there. (Only the count:
    /// whoever keeps it past the job's end holds neither the GPU's device nor the textures the
    /// frames were smoothed in.)
    pub(crate) fn gpu_smoothing(&self) -> Option<Arc<std::sync::atomic::AtomicU64>> {
        self.gpu.as_ref().map(|g| Arc::clone(&g.smoothed))
    }

    /// Frame step `index` made as `make`: taken from the frames made ahead, else drawn here.
    fn made(&mut self, index: usize, make: Make) -> Result<Vec<u8>, ExportError> {
        let failed = || match make {
            Make::Picture { .. } => ExportError::Write { reason: "the picture couldn't be encoded".into() },
            _ => ExportError::Video { reason: "a frame couldn't be made".into() },
        };
        if let Some(ahead) = self.ahead.as_mut() {
            match ahead.take(index, make) {
                Got::Made(bytes) => return Ok(bytes),
                Got::Failed => return Err(failed()),
                Got::Stopped => return Err(ExportError::Cancelled),
                Got::Missing => {}
            }
        }
        let (w, h) = (self.width, self.height);
        let drawn =
            export_frames::Drawn { width: w, height: h, resampling: self.resampling, aa: self.aa, cap: EFFECT_CAP };
        let gpu = self.gpu.as_deref();
        let px = match self.steps.get(index) {
            Some(Step::Frame(at) | Step::SequenceFrame { at, .. }) => draw_on(&self.project, *at, drawn, gpu),
            Some(Step::Drawing { scene, row, drawing, .. }) => {
                let d = self.project.scenes.get(*scene).and_then(|c| c.layers.get(*row)?.drawings.get(*drawing));
                let Some(d) = d else { return Err(ExportError::Nothing) };
                draw_drawing_on(&self.project, d, drawn, gpu)
            }
            _ => return Err(ExportError::Nothing),
        };
        export_frames::finish(px, w, h, make).ok_or_else(failed)
    }

    pub fn progress(&self) -> ExportProgress {
        ExportProgress {
            done: u32::try_from(self.done).unwrap_or(u32::MAX),
            steps: u32::try_from(self.steps.len()).unwrap_or(u32::MAX),
        }
    }

    /// A picture file's frame, as the export's format and quality make it.
    fn picture_make(&self) -> Make {
        Make::Picture { format: self.format, quality: self.quality }
    }

    /// Does the next step of a job making its own files; its progress after.
    pub fn step(&mut self) -> Result<ExportProgress, ExportError> {
        let index = self.done;
        let Some(step) = self.steps.get(index) else { return Ok(self.progress()) };
        match step {
            Step::Frame(_) => {
                let seconds = 1.0 / f64::from(self.fps.max(1));
                if matches!(self.output, Output::Gif(_)) {
                    let rgba = self.made(index, Make::Pixels)?;
                    if let Output::Gif(Some(gif)) = &mut self.output {
                        gif.frame(&rgba, seconds)?;
                    }
                } else if matches!(self.output, Output::Movie(_)) && self.prores {
                    let frame = self.made(index, Make::ProRes)?;
                    let pts_us = index as i64 * 1_000_000 / i64::from(self.fps.max(1));
                    if let Output::Movie(Some(movie)) = &mut self.output {
                        movie.frame(&frame, pts_us)?;
                    }
                } else if matches!(self.output, Output::Picture) {
                    let bytes = self.made(index, self.picture_make())?;
                    crate::write_whole(Path::new(&self.result.path), &bytes)?;
                }
            }
            Step::SequenceFrame { n, count, .. } => {
                let stem = file_name(&self.result.file_name);
                let name = numbered_name(&stem, *n, *count, self.format.extension());
                let path = Path::new(&self.result.path).join(name);
                let bytes = self.made(index, self.picture_make())?;
                write_frame_file(&path, &bytes)?;
            }
            Step::Drawing { scene, row, drawing, folder, stem, n, count } => {
                let there = self.project.scenes.get(*scene).and_then(|c| c.layers.get(*row)?.drawings.get(*drawing));
                if there.is_some() {
                    let path = folder.join(numbered_name(stem, *n, *count, self.format.extension()));
                    let folder = folder.clone();
                    let bytes = self.made(index, self.picture_make())?;
                    std::fs::create_dir_all(&folder)?;
                    write_frame_file(&path, &bytes)?;
                }
            }
            Step::ProjectFile => crate::write_whole(Path::new(&self.result.path), &self.project_file)?,
            Step::Psd(at) => crate::write_whole(Path::new(&self.result.path), &psd_of(&self.project, *at, self.psd)?)?,
            Step::PsdFrame { at, n, count } => {
                let name = psd_sequence_name(&file_name(&self.result.file_name), *n, *count);
                crate::write_whole(&Path::new(&self.result.path).join(name), &psd_of(&self.project, *at, self.psd)?)?;
            }
            Step::PsdFrames { frames, still } => {
                let bytes = psd_frames_of(&self.project, frames, *still, self.psd)?;
                crate::write_whole(Path::new(&self.result.path), &bytes)?;
            }
            Step::PsdVideo { scenes, total, still } => {
                let bytes = psd_video_of(&self.project, scenes, *total, *still, self.psd)?;
                crate::write_whole(Path::new(&self.result.path), &bytes)?;
            }
        }
        self.done += 1;
        Ok(self.progress())
    }

    /// A movie's frame `index` for the encoder: I420 (or NV12 with `interleaved`); none when it
    /// couldn't be made or the job was called off meanwhile.
    pub fn video_frame(&mut self, index: usize, interleaved: bool) -> Option<Vec<u8>> {
        let Some(Step::Frame(_)) = self.steps.get(index) else { return None };
        self.made(index, Make::Planes { interleaved }).ok()
    }

    /// The encoder's parameter sets (a byte stream).
    pub fn video_config(&mut self, data: &[u8]) {
        if let Output::Movie(Some(m)) = &mut self.output {
            m.config(data);
        }
    }

    /// An encoded picture (a byte stream) shown at `pts_us`.
    pub fn video_sample(&mut self, data: &[u8], pts_us: i64, key: bool) -> Result<(), ExportError> {
        if let Output::Movie(Some(m)) = &mut self.output {
            m.sample(data, pts_us, key)?;
            self.done = (self.done + 1).min(self.steps.len());
        }
        Ok(())
    }

    /// Takes the pictures of the movie at `path` (as a system's writer made it) into the job's, and
    /// its sound when the job has some.
    pub fn rewrap(&mut self, path: &Path) -> Result<(), ExportError> {
        let bytes = std::fs::read(path)?;
        let track = tooncraft_engine::export::movie::read_track(&bytes)
            .ok_or_else(|| ExportError::Video { reason: "the encoder's movie couldn't be read".into() })?;
        let sound = self.audio.as_ref().and_then(|_| tooncraft_engine::export::movie::read_audio_track(&bytes));
        if let Output::Movie(Some(m)) = &mut self.output {
            m.config_units(&[&track.sps, &track.pps]);
            for (data, pts, key) in &track.samples {
                m.sample_prefixed(data, *pts, *key)?;
            }
            if let Some(a) = sound {
                m.audio_config(&a.config);
                m.audio_lead(a.lead);
                for unit in &a.samples {
                    m.audio_sample(unit)?;
                }
            }
            self.done = self.steps.len();
        }
        Ok(())
    }

    /// Takes the sound of the movie at `path` (a system's writer's, sound alone) into the job's.
    pub fn rewrap_sound(&mut self, path: &Path) -> Result<(), ExportError> {
        if self.audio.is_none() {
            return Ok(());
        }
        let bytes = std::fs::read(path)?;
        let sound = tooncraft_engine::export::movie::read_audio_track(&bytes)
            .ok_or_else(|| ExportError::Video { reason: "the encoder's sound couldn't be read".into() })?;
        if let Output::Movie(Some(m)) = &mut self.output {
            m.audio_config(&sound.config);
            m.audio_lead(sound.lead);
            for unit in &sound.samples {
                m.audio_sample(unit)?;
            }
        }
        Ok(())
    }

    /// A movie's sound for the encoder: 44.1 kHz stereo, as long as the movie (none without).
    pub fn audio(&self) -> Option<&Pcm> {
        self.audio.as_ref()
    }

    /// The sound encoder's setup (its AudioSpecificConfig).
    pub fn audio_config(&mut self, data: &[u8]) {
        if let Output::Movie(Some(m)) = &mut self.output {
            m.audio_config(data);
        }
    }

    /// The sound encoder's next access unit (1024 frames).
    pub fn audio_unit(&mut self, data: &[u8]) -> Result<(), ExportError> {
        if let Output::Movie(Some(m)) = &mut self.output {
            m.audio_sample(data)?;
        }
        Ok(())
    }

    /// Whether every step is done.
    pub fn is_done(&self) -> bool {
        self.done >= self.steps.len()
    }

    /// Finishes the files; what was made.
    pub fn finish(mut self) -> Result<ExportResult, ExportError> {
        let path = PathBuf::from(&self.result.path);
        let ended = end_output(&mut self.output);
        settle(&path, self.result.folder, ended)?;
        Ok(self.result)
    }

    /// Calls the job off: what it wrote goes.
    pub fn cancel(self) {
        let path = PathBuf::from(&self.result.path);
        drop(self.output);
        take_away(&path, self.result.folder);
    }
}

/// A job's writers ended: a movie that holds no pictures is an error, and what each buffered is
/// written out and on the disk (a disk that filled up as it ended is told, not lost as the writer goes).
fn end_output(output: &mut Output) -> Result<(), ExportError> {
    match output {
        Output::Movie(m) => match m.take() {
            Some(m) if m.frames() == 0 => {
                Err(ExportError::Video { reason: "the device's video encoder gave back no pictures".into() })
            }
            Some(m) => Ok(written(m.finish()?)?),
            None => Ok(()),
        },
        Output::Gif(g) => match g.take() {
            Some(g) => Ok(written(g.finish()?)?),
            None => Ok(()),
        },
        Output::Picture | Output::Folder | Output::ProjectFile => Ok(()),
    }
}

/// A writer's buffered tail written out, its output back (an error, where dropping it hid one).
fn ended<W: std::io::Write>(out: BufWriter<W>) -> std::io::Result<W> {
    out.into_inner().map_err(|e| e.into_error())
}

/// A file written whole and on the disk.
fn written(out: BufWriter<File>) -> std::io::Result<()> {
    ended(out)?.sync_all()
}

/// What a job left at `path` after it `ended`, checked as every export kind is: an error, or a file
/// or folder that came out empty, takes it away.
fn settle(path: &Path, folder: bool, ended: Result<(), ExportError>) -> Result<(), ExportError> {
    let made = ended.and_then(|()| check_made(path));
    if made.is_err() {
        take_away(path, folder);
    }
    made
}

/// Whether `path` holds something: a file with bytes, or a folder with such a file somewhere in it.
fn holds_bytes(path: &Path) -> bool {
    match std::fs::metadata(path) {
        Ok(m) if m.is_dir() => std::fs::read_dir(path).is_ok_and(|d| d.flatten().any(|e| holds_bytes(&e.path()))),
        Ok(m) => m.len() > 0,
        Err(_) => false,
    }
}

/// What an export made at `path` checked before it is called made (the movie, the GIF, the picture,
/// the sequence's folder or its zip, the project file): it must hold bytes.
pub fn check_made(path: &Path) -> Result<(), ExportError> {
    if holds_bytes(path) { Ok(()) } else { Err(ExportError::Write { reason: "the file came out empty".into() }) }
}

/// What an export left at `path` taken away (one failed or called off leaves nothing behind).
pub fn take_away(path: &Path, folder: bool) {
    let _ = if folder { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
}

/// A copy of what was made (`made` bytes) into the user's place (the gallery, a folder picked)
/// checked: all `copied` of it there.
pub fn check_copied(made: u64, copied: u64) -> Result<(), ExportError> {
    if made > 0 && copied == made {
        Ok(())
    } else {
        Err(ExportError::Write { reason: format!("it was saved only in part ({copied} of {made} bytes)") })
    }
}

/// About how many bytes a job writes: a movie at its bit rate (and its sound's), files at a byte a
/// pixel (pictures packed as their formats do).
pub fn estimated_bytes(info: &ExportJobInfo) -> u64 {
    let steps = u64::from(info.steps.max(1));
    match info.kind {
        ExportJobKind::Video => {
            let seconds = steps as f64 / f64::from(info.fps.max(1));
            let bits = f64::from(info.bit_rate) + if info.audio { 128_000.0 } else { 0.0 };
            (seconds * bits / 8.0) as u64
        }
        ExportJobKind::Files => steps * u64::from(info.width) * u64::from(info.height),
    }
}

/// Room kept beyond a job's estimate (the system's own needs as it writes).
const SPACE_MARGIN: u64 = 32 << 20;

/// Under this much free, a failed export's words tell the free space.
const LOW_SPACE: u64 = 1 << 30;

/// An amount of bytes in words: `850 MB`, `1.2 GB`.
fn amount(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64)
    } else {
        format!("{} MB", bytes >> 20)
    }
}

/// What to tell before a job starts that won't fit in the `free` bytes where it writes (none when
/// it fits).
pub fn space_short(info: &ExportJobInfo, free: u64) -> Option<String> {
    let need = estimated_bytes(info) + SPACE_MARGIN;
    (need > free).then(|| {
        format!(
            "This export needs about {} of space, and only {} is free on this device. Free some space and try again.",
            amount(need),
            amount(free)
        )
    })
}

/// A failed export in words, with the free space (`free` bytes where it was written, if known) when
/// it is short, the likely cause.
pub fn failure_text(error: &ExportError, free: Option<u64>) -> String {
    let text = error.to_string();
    match (error, free) {
        (ExportError::Write { .. } | ExportError::Video { .. }, Some(free)) if free < LOW_SPACE => {
            format!("{text}. Only {} is free on this device: free some space and try again.", amount(free))
        }
        _ => text,
    }
}

/// A sequence's picture file written into the job's folder as it is: the folder is the job's own
/// and handed out only once every file is in it (a job cut short leaves nothing anyone takes), so
/// unlike the user's files each isn't written beside and flushed to the disk first.
fn write_frame_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, bytes)
}

/// What step `step` of a job draws, when it is a frame drawn whole (a movie's, a GIF's, a
/// sequence's, a drawing's on its own).
fn frame_source(project: &Project, step: &Step) -> Option<Source> {
    match step {
        Step::Frame(at) | Step::SequenceFrame { at, .. } => Some(Source::Frame(*at)),
        Step::Drawing { scene, row, drawing, .. } => {
            let d = project.scenes.get(*scene)?.layers.get(*row)?.drawings.get(*drawing)?;
            Some(Source::Drawing(Box::new(drawing_clip(d))))
        }
        _ => None,
    }
}

/// A movie's sound: for its `k`-th frame (0 on), trunc(44100 · (k + 1) / fps) − trunc(44100 · k / fps)
/// samples (so the sound runs exactly as long as the pictures) from the moment that frame shows:
/// k · rate / fps of the range's frames after its first, as [`frames::plan`] steps through them at
/// the range's `rate`, timed at its scene's own rate (whole or not). A movie at another rate than
/// its scenes' so hears them straight through, rather than each scene frame's start again for each
/// movie frame showing it. None when no exported scene has sound.
fn movie_sound(project: &Project, steps: &[Step], rate: u32, fps: u32) -> Option<Pcm> {
    let frames: Vec<At> = steps.iter().filter_map(|s| if let Step::Frame(at) = s { Some(*at) } else { None }).collect();
    let heard = |scene: usize| project.scenes.get(scene).is_some_and(|c| crate::sound::has_sound(project, c));
    if !frames.iter().any(|at| heard(at.scene)) {
        return None;
    }
    let sr = f64::from(audio::RATE);
    let per = sr / f64::from(fps.max(1));
    let (rate, fps) = (u64::from(rate.max(1)), u64::from(fps.max(1)));
    let mut pieces: std::collections::HashMap<usize, Vec<audio::mix::Piece>> = std::collections::HashMap::new();
    let mut samples = Vec::with_capacity((per * frames.len() as f64) as usize * 2 + 2);
    for (k, at) in frames.iter().enumerate() {
        let n = ((per * (k + 1) as f64).trunc() - (per * k as f64).trunc()).max(0.0) as usize;
        let Some(clip) = project.scenes.get(at.scene) else { continue };
        let own = pieces.entry(at.scene).or_insert_with(|| crate::sound::pieces(project, clip));
        // where in its scene the frame shows, in fps-ths of a frame: whole (the plan's frame for
        // the k-th) and how far into it
        let into = u64::from(at.frame.max(1) - 1) * fps + (k as u64 * rate) % fps;
        let start = (sr * into as f64 / (fps as f64 * clip.rate())).trunc() / sr;
        samples.extend(audio::mix::mix_pcm(own, audio::RATE, 2, start, n).samples.iter());
    }
    Some(Pcm::new(audio::RATE, 2, samples))
}

/// The steps of a sequence of each row's drawings in `first..=last` (numbered across `spans`):
/// a folder for each scene, in it one for each visible row, in it a picture for each drawing.
fn drawing_steps(project: &Project, spans: &[(usize, u32)], first: u32, last: u32, dir: &Path) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut scene_names = Vec::new();
    let mut offset = 0u32;
    for &(scene, len) in spans {
        let Some(clip) = project.scenes.get(scene) else { continue };
        let (lo, hi) = (offset + 1, offset + len);
        offset += len;
        if hi < first || lo > last {
            continue;
        }
        let scene_dir = dir.join(unique(file_name(&clip.name), &mut scene_names));
        let mut row_names = Vec::new();
        for (r, row) in clip.layers.iter().enumerate().filter(|(_, r)| r.visible) {
            let shown: Vec<usize> = row
                .drawings
                .iter()
                .enumerate()
                .filter(|(_, d)| d.start + offset - len <= last && d.end() + offset - len >= first)
                .map(|(i, _)| i)
                .collect();
            if shown.is_empty() {
                continue;
            }
            let stem = unique(file_name(&row.name), &mut row_names);
            let folder = scene_dir.join(&stem);
            let count = shown.len();
            for (k, drawing) in shown.into_iter().enumerate() {
                steps.push(Step::Drawing {
                    scene,
                    row: r,
                    drawing,
                    folder: folder.clone(),
                    stem: stem.clone(),
                    n: k + 1,
                    count,
                });
            }
        }
    }
    steps
}

/// Packs `folder` into a zip at `out` (stored, the folder's name at its root), written as it goes.
pub fn zip_folder(folder: &Path, out: &Path) -> std::io::Result<()> {
    use std::io::Write;
    let root = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Export".into());
    let mut files = Vec::new();
    let mut stack = vec![(folder.to_path_buf(), root.clone())];
    while let Some((dir, name)) = stack.pop() {
        files.push((None, format!("{name}/")));
        let mut entries: Vec<_> = std::fs::read_dir(&dir)?.filter_map(Result::ok).collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let child = format!("{name}/{}", e.file_name().to_string_lossy());
            if e.file_type()?.is_dir() {
                stack.push((e.path(), child));
            } else {
                files.push((Some(e.path()), child));
            }
        }
    }
    let mut w = BufWriter::new(File::create(out)?);
    let mut central = Vec::new();
    let mut at = 0u64;
    let (time, date) = (0u16, 0x21u16);
    let mut count = 0u16;
    for (path, name) in &files {
        let data = match path {
            Some(p) => std::fs::read(p)?,
            None => Vec::new(),
        };
        let crc = tooncraft_engine::projfile::zip::crc32(&data);
        let size = u32::try_from(data.len()).map_err(|_| std::io::Error::other("a file is too big to zip"))?;
        let offset = u32::try_from(at).map_err(|_| std::io::Error::other("the zip is too big"))?;
        let n = name.as_bytes();
        let mut head = Vec::with_capacity(30 + n.len());
        head.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        head.extend_from_slice(&20u16.to_le_bytes());
        head.extend_from_slice(&0x0800u16.to_le_bytes());
        head.extend_from_slice(&0u16.to_le_bytes());
        head.extend_from_slice(&time.to_le_bytes());
        head.extend_from_slice(&date.to_le_bytes());
        head.extend_from_slice(&crc.to_le_bytes());
        head.extend_from_slice(&size.to_le_bytes());
        head.extend_from_slice(&size.to_le_bytes());
        head.extend_from_slice(&(n.len() as u16).to_le_bytes());
        head.extend_from_slice(&0u16.to_le_bytes());
        head.extend_from_slice(n);
        w.write_all(&head)?;
        w.write_all(&data)?;
        at += (head.len() + data.len()) as u64;
        central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(head.get(4..30).unwrap_or_default());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        let attributes: u32 = if path.is_none() { 0x41ED_0010 } else { 0 };
        central.extend_from_slice(&attributes.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(n);
        count = count.saturating_add(1);
    }
    let start = u32::try_from(at).map_err(|_| std::io::Error::other("the zip is too big"))?;
    w.write_all(&central)?;
    let mut end = Vec::with_capacity(22);
    end.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    end.extend_from_slice(&[0, 0, 0, 0]);
    end.extend_from_slice(&count.to_le_bytes());
    end.extend_from_slice(&count.to_le_bytes());
    end.extend_from_slice(&(central.len() as u32).to_le_bytes());
    end.extend_from_slice(&start.to_le_bytes());
    end.extend_from_slice(&0u16.to_le_bytes());
    w.write_all(&end)?;
    w.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_psd_needing_too_many_layers_is_refused_with_how_many_it_would_need() {
        let e = ExportError::from(psd_frame::TooManyLayers { needed: 40_000 });
        assert_eq!(e, ExportError::TooManyLayers { needed: 40_000 });
        let text = e.to_string();
        assert!(text.contains("32767") && text.contains("40000"), "{text}");
    }

    #[test]
    fn the_quality_cards_anti_aliasing_sets_the_passes_and_when_they_run() {
        let with =
            |q, m, r| ExportPrefs { aa_quality: q, aa_mode: m, resampling: r, ..ExportPrefs::default() }.antialiasing();
        let (std, near) = (Resampling::Standard, Resampling::Nearest);
        // the default: High, Automatic, Standard
        assert_eq!(ExportPrefs::default().antialiasing(), Antialiasing { passes: 17, always: false });
        let passes: Vec<usize> = AaQuality::ALL.iter().map(|q| with(*q, AaMode::Automatic, std).passes).collect();
        assert_eq!(passes, [33, 17, 9, 1, 1]);
        // Nearest keeps its pixels unless Always Enabled
        assert_eq!(with(AaQuality::Best, AaMode::Automatic, near).passes, 1);
        assert_eq!(with(AaQuality::Best, AaMode::Automatic, Resampling::NearestWithSharpVectors).passes, 1);
        assert_eq!(with(AaQuality::Best, AaMode::AlwaysEnabled, near), Antialiasing { passes: 33, always: true });
    }

    #[test]
    fn movies_are_sized_as_the_system_encoders_take_them() {
        let cases = [
            ((1, 1), (64, 64)),
            ((1920, 1080), (1920, 1080)),
            ((1921, 1081), (1920, 1080)),
            ((3840, 2160), (3840, 2160)),
            ((4096, 2160), (4096, 2160)),
            ((101, 51), (126, 64)),
            ((4096, 4096), (3072, 3072)),
            ((7680, 4320), (4096, 2304)),
            ((8192, 8192), (3072, 3072)),
            ((1, 4096), (64, 4096)),
            ((8192, 1), (4096, 64)),
        ];
        for ((w, h), want) in cases {
            assert_eq!(movie_size(w, h), want, "{w} x {h}");
        }
        for w in (1..=MOST_SIDE).step_by(97) {
            for h in (1..=MOST_SIDE).step_by(89) {
                let (mw, mh) = movie_size(w, h);
                assert!(mw % 2 == 0 && mh % 2 == 0, "{w} x {h}: {mw} x {mh}");
                assert!((MOVIE_LEAST_SIDE..=MOVIE_MOST_SIDE).contains(&mw), "{w} x {h}: {mw}");
                assert!((MOVIE_LEAST_SIDE..=MOVIE_MOST_SIDE).contains(&mh), "{w} x {h}: {mh}");
                let blocks = u64::from(mw.div_ceil(16)) * u64::from(mh.div_ceil(16));
                assert!(blocks <= MOVIE_MOST_BLOCKS, "{w} x {h}: {mw} x {mh}");
            }
        }
    }

    #[test]
    fn psds_keep_text_live_and_symbols_as_smart_objects_in_every_mode() {
        let has = |b: &[u8], key: &[u8]| b.windows(key.len()).any(|w| w == key);
        let mut project = Project::new("p", 40, 20, 24);
        let mut clip = project.scenes[0].clone();
        clip.layers[0].drawings[0].layers[0].pixels.paste(2, 2, 2, 2, &[255, 0, 0, 255].repeat(4));
        project.symbol_from_rows(&mut clip, (40, 20), &[0], None, 1).unwrap();
        let art = tooncraft_engine::text::TextArt { text: "Hi".into(), size: 10.0, ..Default::default() };
        let mut words = project.new_animation_layer("Words");
        words.drawings[0].layers = vec![project.new_text_layer("Words", art)];
        clip.layers.insert(0, words);
        project.scenes[0] = clip;
        let at = At { scene: 0, frame: 1 };
        let live = PsdSettings::default();
        // PSD_LIVE_KEEP=<folder> keeps the single frame, to check with other programs
        if let Some(dir) = std::env::var_os("PSD_LIVE_KEEP") {
            std::fs::write(std::path::Path::new(&dir).join("core-live.psd"), psd_of(&project, at, live).unwrap())
                .unwrap();
        }
        for bytes in [
            psd_of(&project, at, live).unwrap(),
            psd_frames_of(&project, &[at, At { scene: 0, frame: 2 }], at, live).unwrap(),
            psd_video_of(&project, &[(0, 0)], 1, at, live).unwrap(),
        ] {
            for key in [&b"8BIMTySh"[..], b"8BIMTxt2", b"8BIMSoLd", b"8BIMPlLd", b"8BIMlnk2", b"liFD"] {
                assert!(has(&bytes, key), "{}", String::from_utf8_lossy(key));
            }
            // the symbol's file by name, in UTF-16
            let name: Vec<u8> = "Symbol 1.psd".encode_utf16().flat_map(u16::to_be_bytes).collect();
            assert!(has(&bytes, &name));
        }
        // text rasterized: pixels only
        let flat = psd_of(&project, at, PsdSettings { rasterize_text: true, ..live }).unwrap();
        assert!(!has(&flat, b"8BIMTySh") && !has(&flat, b"8BIMTxt2") && has(&flat, b"8BIMSoLd"));
    }

    #[test]
    fn a_scene_with_a_camera_gives_psds_of_the_cameras_size() {
        // height and width are the header's bytes 14..18 and 18..22
        let size = |b: &[u8]| {
            let be = |r: std::ops::Range<usize>| u32::from_be_bytes(b[r].try_into().unwrap());
            (be(18..22), be(14..18))
        };
        let mut project = Project::new("p", 120, 80, 24);
        let at = At { scene: 0, frame: 1 };
        assert_eq!(size(&psd_of(&project, at, PsdSettings::default()).unwrap()), (120, 80));
        let mut cam = project.new_camera_row((120, 80));
        let c = tooncraft_engine::camera::Camera::new(64, 48);
        cam.camera = Some(c);
        cam.transform = c.placed_on((120, 80));
        project.scenes[0].layers.insert(0, cam);
        for bytes in [
            psd_of(&project, at, PsdSettings::default()).unwrap(),
            psd_frames_of(&project, &[at, At { scene: 0, frame: 2 }], at, PsdSettings::default()).unwrap(),
            psd_video_of(&project, &[(0, 0)], 1, at, PsdSettings::default()).unwrap(),
        ] {
            assert_eq!(size(&bytes), (64, 48));
        }
    }

    #[test]
    fn a_movie_keeps_transparency_in_quicktime_with_the_kept_codec_or_the_other() {
        use Codec::{H264, Hevc, ProRes4444 as ProRes};
        let (mov, mp4) = (Container::QuickTime, Container::Mp4);
        let none = AlphaCodecs { hevc: false, prores: false };
        let both = AlphaCodecs { hevc: true, prores: true };
        let hevc = AlphaCodecs { hevc: true, prores: false };
        let ours = AlphaCodecs::OURS;
        // H.264 unless a QuickTime movie keeps its transparency
        for kept in Codec::ALL {
            assert_eq!(movie_codec(mp4, true, kept, both), H264);
            assert_eq!(movie_codec(mov, false, kept, both), H264);
        }
        let cases = [
            (H264, both, H264),
            (Hevc, both, Hevc),
            (ProRes, both, ProRes),
            (Hevc, ours, ProRes),
            (ProRes, ours, ProRes),
            (ProRes, hevc, Hevc),
            (Hevc, none, H264),
            (ProRes, none, H264),
        ];
        for (kept, can, made) in cases {
            assert_eq!(movie_codec(mov, true, kept, can), made, "{kept:?} with {can:?}");
        }
        // switching transparency on: H.264 becomes HEVC, ProRes too where it isn't to be had
        assert_eq!(codec_with_transparency(H264, ours), Hevc);
        assert_eq!(codec_with_transparency(Hevc, ours), Hevc);
        assert_eq!(codec_with_transparency(ProRes, ours), ProRes);
        assert_eq!(codec_with_transparency(ProRes, hevc), Hevc);
        assert!(ours.card() && !ours.choice() && both.choice() && !none.card());
    }

    #[test]
    fn names_become_file_names() {
        assert_eq!(file_name("My Toon"), "My Toon");
        assert_eq!(file_name("a/b:c"), "a_b_c");
        assert_eq!(file_name("//"), "_");
        assert_eq!(file_name("x//y"), "x_y");
        assert_eq!(numbered_name("Walk", 3, 12, "png"), "Walk_03.png");
        assert_eq!(numbered_name("Walk", 3, 9, "png"), "Walk_3.png");
        assert_eq!(numbered_name("Walk", 7, 120, "tga"), "Walk_007.tga");
    }

    #[test]
    fn the_app_settings_read_back_and_default() {
        let d = ExportPrefs::default();
        assert_eq!(
            (d.tab, d.video_file, d.image_file, d.gif_bit_depth),
            (ExportTab::Video, Container::Mp4, ImageFormat::Png, 16)
        );
        assert!(d.dithering && (d.gif_threshold - 0.5).abs() < 1e-6 && (d.jpeg_quality - 1.0).abs() < 1e-6);
        assert_eq!((d.aa_quality, d.aa_mode, d.resampling), (AaQuality::High, AaMode::Automatic, Resampling::Standard));
        let changed = ExportPrefs {
            tab: ExportTab::Gif,
            video_file: Container::QuickTime,
            image_file: ImageFormat::Tga,
            gif_bit_depth: 5,
            resampling: Resampling::NearestWithSharpVectors,
            psd: PsdOptions { mode: PsdMode::VideoTimeline, groups: true, ..PsdOptions::default() },
            ..d
        };
        assert_eq!(ExportPrefs::from_json(&changed.to_json()), changed);
        let odd = ExportPrefs::from_json(&json!({"gifBitDepth": 99, "tab": "x", "aaQuality": 12}));
        assert_eq!((odd.gif_bit_depth, odd.tab, odd.aa_quality), (16, ExportTab::Video, AaQuality::High));
    }

    #[test]
    fn bit_rates_follow_the_size() {
        assert_eq!(bit_rate(1920, 1080, 24), 9_953_280);
        assert_eq!(bit_rate(100, 100, 1), 1_000_000);
    }
}

#[cfg(test)]
mod made_checks {
    use super::*;
    use std::io::Write;

    fn scratch(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("tc-made-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        let _ = std::fs::remove_file(&p);
        p
    }

    #[test]
    fn a_movie_the_encoder_gave_no_pictures_is_an_error_and_leaves_no_file() {
        let p = scratch("empty.mp4");
        let movie = MovieWriter::new(BufWriter::new(File::create(&p).unwrap()), Container::Mp4, 16, 16, 24).unwrap();
        let mut out = Output::Movie(Some(movie));
        let made = settle(&p, false, end_output(&mut out));
        assert!(matches!(made, Err(ExportError::Video { .. })), "{made:?}");
        assert!(!p.exists(), "the empty movie is taken away");
    }

    #[test]
    fn an_empty_file_is_an_error_and_is_taken_away() {
        let p = scratch("empty.png");
        File::create(&p).unwrap();
        assert!(matches!(settle(&p, false, Ok(())), Err(ExportError::Write { .. })));
        assert!(!p.exists());
        // none at all is no export either
        assert!(check_made(&p).is_err());
        // one with bytes stays
        std::fs::write(&p, b"picture").unwrap();
        assert_eq!(settle(&p, false, Ok(())), Ok(()));
        assert!(p.exists());
        take_away(&p, false);
    }

    #[test]
    fn a_folder_of_empty_files_is_an_error_and_one_with_a_picture_is_made() {
        let dir = scratch("sequence");
        std::fs::create_dir_all(dir.join("drawing")).unwrap();
        File::create(dir.join("1.png")).unwrap();
        File::create(dir.join("drawing").join("2.png")).unwrap();
        assert!(settle(&dir, true, Ok(())).is_err());
        assert!(!dir.exists(), "the empty folder is taken away");
        std::fs::create_dir_all(dir.join("drawing")).unwrap();
        std::fs::write(dir.join("drawing").join("2.png"), b"picture").unwrap();
        assert_eq!(settle(&dir, true, Ok(())), Ok(()));
        take_away(&dir, true);
    }

    #[test]
    fn a_failed_step_takes_what_was_written_away() {
        let p = scratch("half.gif");
        std::fs::write(&p, b"GIF89a").unwrap();
        let failed = Err(ExportError::Write { reason: "No space left on device".into() });
        assert!(settle(&p, false, failed).is_err());
        assert!(!p.exists());
    }

    /// A disk that is full as the writer's buffered tail goes out.
    struct Full;
    impl Write for Full {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("No space left on device"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_writer_failing_at_its_end_is_an_error_not_lost_as_it_goes() {
        let mut out = BufWriter::new(Full);
        out.write_all(b"the movie's index").unwrap();
        assert!(ended(out).is_err());
    }

    #[test]
    fn a_copy_into_the_users_place_is_checked_whole() {
        assert_eq!(check_copied(10, 10), Ok(()));
        assert!(check_copied(10, 4).is_err());
        assert!(check_copied(0, 0).is_err(), "an empty copy is no save");
    }

    fn movie(steps: u32) -> ExportJobInfo {
        ExportJobInfo {
            kind: ExportJobKind::Video,
            steps,
            audio: true,
            width: 1920,
            height: 1080,
            fps: 24,
            bit_rate: 9_953_280,
        }
    }

    #[test]
    fn an_export_that_wont_fit_is_told_before_it_starts() {
        // 199 frames of a 1080p movie: about 10 MB
        let mb = estimated_bytes(&movie(199)) >> 20;
        assert!((9..=11).contains(&mb), "{mb} MB");
        let told = space_short(&movie(199), 20 << 20).expect("20 MB free is short of it and the margin");
        assert!(told.contains("only 20 MB is free"), "{told}");
        assert_eq!(space_short(&movie(199), 1 << 30), None);
        // 500 4K pictures in 1 GB
        let pictures = ExportJobInfo {
            kind: ExportJobKind::Files,
            steps: 500,
            audio: false,
            width: 3840,
            height: 2160,
            fps: 24,
            bit_rate: 0,
        };
        assert!(space_short(&pictures, 1 << 30).is_some());
    }

    #[test]
    fn a_failure_with_little_space_free_says_how_much() {
        let e = ExportError::Write { reason: "No space left on device".into() };
        let told = failure_text(&e, Some(400 << 20));
        assert!(told.starts_with("The export couldn't be written") && told.contains("Only 400 MB is free"), "{told}");
        assert_eq!(failure_text(&e, Some(10 << 30)), e.to_string());
        assert_eq!(failure_text(&e, None), e.to_string());
        assert_eq!(failure_text(&ExportError::Cancelled, Some(0)), ExportError::Cancelled.to_string());
    }
}
