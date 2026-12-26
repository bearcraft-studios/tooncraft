//! The Export sheet as the interfaces draw it: its tabs, each a column of cards of rows (their
//! heights and controls as measured, each with its value as shown and whether it can be used),
//! the pushed lists, the preview, the page's places; what each control changes; and the jobs.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use tooncraft_engine::export::frames::{self, Range};
use tooncraft_engine::export::image::ImageFormat;
use tooncraft_engine::export::movie::Container;
use tooncraft_engine::folders::FolderItem;
use tooncraft_engine::project::{Id, Project};
use tooncraft_engine::projfile::{EditState, ProjectExport};
use tooncraft_engine::subset::Subset;

use crate::export::{
    self, AaMode, AaQuality, AlphaCodecs, Codec, ExportError, ExportJob, ExportJobInfo, ExportPrefs, ExportProgress,
    ExportResult, ExportSheet, ExportTab, JobSettings, PsdMode, RANGES, RESAMPLINGS,
};
use crate::icons::Icon;
use crate::{Session, State, Thumbnail};

/// A row's height by its control.
pub const ROW: f32 = 47.0;
pub const SLIDER_ROW: f32 = 63.0;
pub const SEGMENTS_ROW: f32 = 80.0;
pub const BUTTON_ROW: f32 = 50.0;
/// Above a titled card's first row (its title's middle `TITLE_Y` down), above an untitled one's,
/// below the last row, and between cards.
pub const TITLED_TOP: f32 = 33.5;
pub const TITLE_Y: f32 = 18.75;
pub const UNTITLED_TOP: f32 = 3.5;
pub const CARD_BOTTOM: f32 = 4.5;
pub const CARD_GAP: f32 = 12.0;
/// A boxed field and a row's segments: their height, and the gap between two side by side.
pub const BOX_HEIGHT: f32 = 32.0;
pub const BOX_GAP: f32 = 10.0;
/// The page: the title bar, the cards' column (left edge, width) and the space above it, the
/// preview card's right margin and the gap to it, the buttons' size and bottom margin.
pub const BAR: f32 = 70.0;
pub const COLUMN_X: f32 = 13.0;
pub const COLUMN_W: f32 = 285.5;
pub const COLUMN_TOP: f32 = 11.0;
pub const PREVIEW_GAP: f32 = 11.5;
pub const RIGHT_MARGIN: f32 = 14.0;
pub const BUTTON_H: f32 = 44.0;
pub const CANCEL_W: f32 = 120.0;
pub const BUTTONS_GAP: f32 = 10.0;
/// The narrowest Export gets beside Cancel at its full width; with less room the two share it.
pub const EXPORT_LEAST_W: f32 = 100.0;
pub const BUTTONS_BOTTOM: f32 = 24.0;
/// Below this width the type is a row of the first card; at it and above, a list of tabs on the
/// left (each `TAB_ROW` tall in a column `TABS_W` wide).
pub const COMPACT_BELOW: f32 = 1000.0;
pub const TABS_W: f32 = 250.0;
pub const TAB_ROW: f32 = 50.0;
/// On the wide layout, a tab with file types (Video, Image, Image Sequence) lists them in a column
/// between the tabs and the cards: `TYPES_X` past the tabs, `TYPES_W` wide, the cards `TYPES_GAP`
/// after it; rows of `TYPE_ROW` from `TYPES_ABOVE` over the cards' top, each chip `TYPE_CHIP_INSET`
/// in from its row's top and bottom (the chosen one in the accent), its label `TYPE_TEXT_X` in and
/// `TYPE_TEXT` large (measured: chips 262 to 337.5 across, 81.5 to 122.5 down, 44 apart).
pub const TYPES_X: f32 = 12.0;
pub const TYPES_W: f32 = 75.5;
pub const TYPES_GAP: f32 = 12.5;
pub const TYPES_ABOVE: f32 = 1.0;
pub const TYPE_ROW: f32 = 44.0;
pub const TYPE_CHIP_INSET: f32 = 1.5;
pub const TYPE_TEXT_X: f32 = 15.0;
pub const TYPE_TEXT: f32 = 18.0;
/// The preview card: the picture's inset (sides, top), the Frame label's and the slider's middles
/// below the picture, and the card's bottom below the slider.
pub const PREVIEW_INSET: f32 = 18.0;
pub const PREVIEW_TOP: f32 = 19.0;
pub const PREVIEW_LABEL: f32 = 24.0;
pub const PREVIEW_SLIDER: f32 = 45.5;
pub const PREVIEW_BOTTOM: f32 = 18.0;
/// A pushed list's rows.
pub const LIST_ROW: f32 = 44.0;

/// What a row changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ExportControl {
    ExportType,
    FileType,
    Name,
    Range,
    FirstFrame,
    LastFrame,
    Frame,
    Width,
    Height,
    KeepAspect,
    Resampling,
    Fps,
    EffectiveFps,
    IncludeTransparency,
    Codec,
    BitDepth,
    Dithering,
    Threshold,
    Quality,
    AaQuality,
    AaMode,
    OnlyDrawings,
    PsdMode,
    EffectsBehaviour,
    RasterizeVectors,
    RasterizeText,
    LayersAsGroups,
    Reset,
    InfoName,
    InfoResolution,
    InfoFps,
    InfoSize,
    InfoScenes,
    InfoClips,
    InfoVideoClips,
    InfoAudioClips,
    IncludeAudio,
}

/// A boxed field of a row: its label inside on the left, its value on the right.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ExportBox {
    pub control: ExportControl,
    pub label: String,
    pub text: String,
}

/// How a row looks, with its value as shown.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum ExportRowKind {
    /// The label, the chosen item and a chevron; a tap pushes the list.
    Choice {
        value: String,
    },
    Toggle {
        on: bool,
    },
    /// The label and value above a track; `title` draws the label as a card's title.
    Slider {
        position: f32,
        text: String,
        title: bool,
    },
    /// Side by side choices; `labelled` puts the label above them (a taller row).
    Segments {
        labels: Vec<String>,
        chosen: u32,
        labelled: bool,
    },
    /// The name, large, typed into.
    Name {
        text: String,
    },
    /// One or two boxed fields, typed into.
    Boxes {
        boxes: Vec<ExportBox>,
    },
    /// A value shown.
    Value {
        text: String,
    },
    /// The label, and on the right a value typed into.
    Field {
        text: String,
    },
    /// A full-width button with the row's label.
    Button,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ExportItem {
    pub control: ExportControl,
    pub label: String,
    pub kind: ExportRowKind,
    pub height: f32,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ExportCard {
    pub title: Option<String>,
    /// Above its first row.
    pub top: f32,
    pub rows: Vec<ExportItem>,
    pub height: f32,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ExportPage {
    pub tab: ExportTab,
    pub cards: Vec<ExportCard>,
    /// The cards and the gaps between them.
    pub height: f32,
    /// Whether the Export button does anything on this tab.
    pub can_export: bool,
}

/// A choice row's pushed list.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ExportChoices {
    pub back: String,
    pub items: Vec<String>,
    /// An icon before each item (the types' list), or none.
    pub icons: Vec<Icon>,
    pub chosen: Option<u32>,
}

/// A tab of the wide layout's list, and the types' list.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ExportTabInfo {
    pub tab: ExportTab,
    pub label: String,
    pub icon: Icon,
}

/// Where the page's parts go in a `width` × `height` window (interface units).
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct ExportLayout {
    pub compact: bool,
    /// The file types' column (the wide layout's, on a tab that has them; else 0 wide), and the
    /// top of its first row.
    pub types_x: f32,
    pub types_w: f32,
    pub types_top: f32,
    /// The cards' column.
    pub column_x: f32,
    pub column_w: f32,
    pub top: f32,
    /// The preview card, and its picture inside.
    pub preview_x: f32,
    pub preview_w: f32,
    pub preview_h: f32,
    pub picture_x: f32,
    pub picture_y: f32,
    pub picture_w: f32,
    pub picture_h: f32,
    /// The Frame label's and slider's middles.
    pub frame_label_y: f32,
    pub frame_slider_y: f32,
    /// Cancel and Export.
    pub buttons_y: f32,
    pub cancel_x: f32,
    pub cancel_w: f32,
    pub export_x: f32,
    pub export_w: f32,
}

/// The preview's frame slider: the frame and how many there are.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct ExportPreviewFrame {
    pub frame: u32,
    pub frames: u32,
}

/// The preview as made so far (see [`Session::export_preview_shown`]): the last picture made,
/// when it isn't the one the interface has (none when it is, or none is made yet); its number;
/// and whether it shows the page as it is now (else the one that does is being drawn).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ExportPreviewShown {
    pub picture: Option<Thumbnail>,
    pub number: u64,
    pub current: bool,
}

/// The tabs, in order, with their icons.
#[uniffi::export]
pub fn export_tabs() -> Vec<ExportTabInfo> {
    ExportTab::ALL.iter().map(|&tab| ExportTabInfo { tab, label: tab.label().into(), icon: tab_icon(tab) }).collect()
}

fn tab_icon(tab: ExportTab) -> Icon {
    match tab {
        ExportTab::Video => Icon::ExportVideo,
        ExportTab::Gif => Icon::ExportGif,
        ExportTab::Image => Icon::ExportImage,
        ExportTab::ImageSequence => Icon::ExportSequence,
        ExportTab::Psd => Icon::ExportPsd,
        ExportTab::Project => Icon::ExportProject,
    }
}

/// The page's places in a window `width` × `height`, the export being `aspect` (width over
/// height) wide, on a tab with `file_types` or not.
#[uniffi::export]
pub fn export_layout(width: f32, height: f32, aspect: f32, file_types: bool) -> ExportLayout {
    let compact = width < COMPACT_BELOW;
    let types = !compact && file_types;
    let column_x = match () {
        _ if compact => COLUMN_X,
        _ if types => TABS_W + TYPES_X + TYPES_W + TYPES_GAP,
        _ => TABS_W + COLUMN_X,
    };
    let preview_x = column_x + COLUMN_W + PREVIEW_GAP;
    let preview_w = (width - RIGHT_MARGIN - preview_x).max(100.0);
    let top = BAR + COLUMN_TOP;
    let buttons_y = height - BUTTONS_BOTTOM - BUTTON_H;
    // the picture fills the card's width, unless that makes it taller than the room above the
    // buttons allows
    let aspect = if aspect.is_finite() && aspect > 0.0 { aspect } else { 16.0 / 9.0 };
    let room_w = preview_w - 2.0 * PREVIEW_INSET;
    let room_h = (buttons_y - top - 20.0 - PREVIEW_TOP - PREVIEW_SLIDER - PREVIEW_BOTTOM).max(40.0);
    let (mut pw, mut ph) = (room_w, room_w / aspect);
    if ph > room_h {
        ph = room_h;
        pw = ph * aspect;
    }
    let picture_x = preview_x + PREVIEW_INSET + (room_w - pw) / 2.0;
    let picture_y = top + PREVIEW_TOP;
    let below = picture_y + ph;
    let buttons = preview_w - BUTTONS_GAP;
    let cancel_w = if buttons - CANCEL_W >= EXPORT_LEAST_W { CANCEL_W } else { buttons / 2.0 };
    ExportLayout {
        compact,
        types_x: TABS_W + TYPES_X,
        types_w: if types { TYPES_W } else { 0.0 },
        types_top: top - TYPES_ABOVE,
        column_x,
        column_w: COLUMN_W,
        top,
        preview_x,
        preview_w,
        preview_h: below + PREVIEW_SLIDER + PREVIEW_BOTTOM - top,
        picture_x,
        picture_y,
        picture_w: pw,
        picture_h: ph,
        frame_label_y: below + PREVIEW_LABEL,
        frame_slider_y: below + PREVIEW_SLIDER,
        buttons_y,
        cancel_x: preview_x,
        cancel_w,
        export_x: preview_x + cancel_w + BUTTONS_GAP,
        export_w: buttons - cancel_w,
    }
}

fn item(control: ExportControl, label: &str, kind: ExportRowKind, enabled: bool) -> ExportItem {
    let height = match &kind {
        ExportRowKind::Slider { .. } => SLIDER_ROW,
        ExportRowKind::Segments { labelled: true, .. } => SEGMENTS_ROW,
        ExportRowKind::Button => BUTTON_ROW,
        _ => ROW,
    };
    ExportItem { control, label: label.to_owned(), kind, height, enabled }
}

fn card(title: Option<&str>, rows: Vec<ExportItem>) -> ExportCard {
    let top = if title.is_some() { TITLED_TOP } else { UNTITLED_TOP };
    let height = top + rows.iter().map(|r| r.height).sum::<f32>() + CARD_BOTTOM;
    ExportCard { title: title.map(str::to_owned), top, rows, height }
}

fn choice(control: ExportControl, label: &str, value: &str, enabled: bool) -> ExportItem {
    item(control, label, ExportRowKind::Choice { value: value.to_owned() }, enabled)
}

fn toggle(control: ExportControl, label: &str, on: bool, enabled: bool) -> ExportItem {
    item(control, label, ExportRowKind::Toggle { on }, enabled)
}

fn percent(v: f32) -> String {
    format!("{}%", (v * 100.0).round() as i64)
}

fn boxed(control: ExportControl, label: &str, value: u32) -> ExportBox {
    ExportBox { control, label: label.to_owned(), text: value.to_string() }
}

/// A rate as shown: whole, or to two places without trailing zeros.
fn rate_text(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{v:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

/// The open export: its settings, and the job under way.
#[derive(Debug, Default)]
pub(crate) struct ExportState {
    pub(crate) sheet: Option<ExportSheet>,
    /// The clip the sheet's Current Clip is: the one it opened on (none: the open clip).
    pub(crate) clip: Option<Id>,
    /// What the Library's Export picked and what that needs, which the Project tab writes as a
    /// project of its own (none: the whole project).
    pub(crate) subset: Option<Subset>,
    pub(crate) job: Option<ExportJob>,
    /// Set when a job is called off while a step runs.
    pub(crate) cancelled: bool,
    /// Stops the job's frames made ahead (a step waiting for one is let go at once).
    pub(crate) stopper: Option<crate::export_frames::Stopper>,
    /// The codecs keeping transparency to be had.
    pub(crate) codecs: AlphaCodecs,
    /// When the job under way started (for the log).
    pub(crate) started: Option<std::time::Instant>,
    /// The page's preview, drawn away from the interface's thread.
    pub(crate) previews: crate::export_preview::Previews,
    /// How many of the last job's frames were smoothed on the GPU, if they were smoothed there
    /// (kept past its end; the device and the textures they were smoothed in go with the job).
    pub(crate) gpu: Option<std::sync::Arc<std::sync::atomic::AtomicU64>>,
}

impl State {
    /// What the page's preview shows now, `width` × `height` (within 2048 a side), and the project
    /// it is drawn from (borrowed while it is the open one).
    fn preview_wanted(&mut self, width: u32, height: u32) -> (crate::export_preview::PreviewKey, Cow<'_, Project>) {
        let (w, h) = (width.clamp(1, 2048), height.clamp(1, 2048));
        let frames = self.export_total();
        let single = self.export_prefs.tab.single_frame(self.export_prefs.psd.mode);
        let sheet = self.sheet_or_open();
        sheet.clamp(frames);
        let n = if single { sheet.frame } else { sheet.preview };
        let range = sheet.range;
        let clip = self.export_clip();
        let revision = self.editor.revision();
        let p = self.export_prefs;
        let (project, scene) = self.export_source(range);
        let spans = export::spans(&project, range, scene);
        let key = crate::export_preview::PreviewKey {
            revision,
            clip,
            scene,
            at: frames::locate(&spans, n),
            width: w,
            height: h,
            resampling: p.resampling,
            aa: p.antialiasing(),
            gif: (p.tab == ExportTab::Gif).then(|| p.gif_options()),
        };
        (key, project)
    }

    /// The export's clip: the one it opened on, else the open one.
    fn export_clip(&self) -> Option<Id> {
        let project = &self.editor.project;
        self.export.clip.filter(|c| project.any_clip(*c).is_some()).or_else(|| self.editor.clip().map(|c| c.id))
    }

    /// Whether the export's clip is a scene (else a symbol clip).
    fn export_clip_is_scene(&self) -> bool {
        self.export_clip().is_none_or(|c| self.editor.project.scenes.iter().any(|s| s.id == c))
    }

    fn export_range(&self) -> Range {
        match &self.export.sheet {
            Some(s) => s.range,
            None if self.export_clip_is_scene() => Range::AllScenes,
            None => Range::CurrentClip,
        }
    }

    /// What `range` takes its frames from: the project and the scene the export's clip is (the
    /// open one for a symbol clip's All Scenes), or a symbol clip's Current Clip as a project of
    /// its own.
    fn export_source(&self, range: Range) -> (Cow<'_, Project>, usize) {
        let project = &self.editor.project;
        let clip = self.export_clip();
        if let Some(i) = clip.and_then(|c| project.scenes.iter().position(|s| s.id == c)) {
            return (Cow::Borrowed(project), i);
        }
        if range == Range::CurrentClip
            && let Some(own) = clip.and_then(|c| project.symbol_as_project(c))
        {
            return (Cow::Owned(own), 0);
        }
        (Cow::Borrowed(project), self.editor.scene_index())
    }

    fn export_total(&self) -> u32 {
        let range = self.export_range();
        let project = &self.editor.project;
        if range == Range::CurrentClip
            && let Some(s) = self.export_clip().and_then(|c| project.symbol(c))
        {
            return s.clip.length().max(1);
        }
        let (project, scene) = self.export_source(range);
        frames::total(&export::spans(&project, range, scene)).max(1)
    }

    /// The size the export takes while none is set: the project's canvas for a symbol clip's All
    /// Scenes, else the clip's own (its camera's picture, else its canvas).
    fn export_own_size(&self) -> (u32, u32) {
        let project = &self.editor.project;
        if self.export_range() == Range::AllScenes && !self.export_clip_is_scene() {
            return (project.width, project.height);
        }
        ProjectExport::default_size(project, self.export_clip())
    }

    fn export_size(&self) -> (u32, u32) {
        let (w, h) = self.editor.export.size.unwrap_or_else(|| self.export_own_size());
        (w.clamp(1, export::MOST_SIDE), h.clamp(1, export::MOST_SIDE))
    }

    /// The name the export takes unless another is typed: the project's from a scene, a symbol
    /// clip's own from inside it.
    fn export_default_name(&self) -> String {
        let project = &self.editor.project;
        match self.export_clip().and_then(|c| project.symbol(c)) {
            Some(s) => s.clip.name.clone(),
            None => project.name.clone(),
        }
    }

    /// The sheet as it opens: on All Scenes from a scene, on the clip alone from a symbol clip, at
    /// the open clip's frame where the range shows it.
    fn fresh_sheet(&self) -> ExportSheet {
        let range = if self.export_clip_is_scene() { Range::AllScenes } else { Range::CurrentClip };
        let (project, scene) = self.export_source(range);
        let open = self.editor.clip().map(|c| c.id);
        let frame = if project.scenes.get(scene).map(|c| c.id) == open { self.editor.frame() } else { 1 };
        let mut sheet = ExportSheet::open(&project, range, scene, frame);
        sheet.name = self.export_default_name();
        sheet
    }

    fn sheet_or_open(&mut self) -> &mut ExportSheet {
        let sheet = match self.export.sheet.take() {
            Some(s) => s,
            None => self.fresh_sheet(),
        };
        self.export.sheet.insert(sheet)
    }

    /// Opens the sheet on clip `clip` (none: the open clip), with the Library's selection
    /// `picked` for the Project tab (none picked, or nothing but empty folders: the whole
    /// project); a size set in another clip gives way to this one's own.
    pub(crate) fn export_open_on(&mut self, clip: Option<Id>, picked: &[FolderItem]) {
        self.export.clip = clip;
        let subset = self.editor.project.subset(picked);
        let any = !(subset.clips.is_empty() && subset.videos.is_empty() && subset.sounds.is_empty());
        self.export.subset = any.then_some(subset);
        let clip = self.export_clip();
        if self.editor.export.clip != clip {
            self.editor.export.size = None;
            self.editor.export.clip = clip;
            self.editor.changed();
        }
        self.export.sheet = Some(self.fresh_sheet());
    }

    pub(crate) fn export_page(&self, compact: bool) -> ExportPage {
        use ExportControl as C;
        let p = &self.export_prefs;
        let tab = p.tab;
        let project = &self.editor.project;
        let fallback;
        let sheet = match &self.export.sheet {
            Some(s) => s,
            None => {
                fallback = self.fresh_sheet();
                &fallback
            }
        };
        let e = &self.editor.export;
        let (w, h) = self.export_size();
        let mut cards = Vec::new();
        let mut top_rows = Vec::new();
        // the wide layout lists the types in tabs and the file types in a column of their own
        if compact {
            top_rows.push(choice(C::ExportType, "Export Type", tab.label(), true));
            match tab {
                ExportTab::Video => {
                    top_rows.push(choice(C::FileType, "File Type", export::container_label(p.video_file), true))
                }
                ExportTab::Image | ExportTab::ImageSequence => {
                    top_rows.push(choice(C::FileType, "File Type", export::image_label(p.image_file), true))
                }
                _ => {}
            }
        }
        if !top_rows.is_empty() {
            cards.push(card(None, top_rows));
        }
        let segments = ExportRowKind::Segments {
            labels: RANGES.iter().map(|(_, l)| (*l).to_owned()).collect(),
            chosen: RANGES.iter().position(|(r, _)| *r == sheet.range).unwrap_or(0) as u32,
            labelled: false,
        };
        // the range's segments, and its frame (`single`) or first and last frames under them unless
        // the export takes the range whole (`frames` off)
        let range_rows = |single: bool, frames: bool| {
            let boxes = if single {
                vec![boxed(C::Frame, "Frame", sheet.frame)]
            } else {
                vec![boxed(C::FirstFrame, "First Frame", sheet.first), boxed(C::LastFrame, "Last Frame", sheet.last)]
            };
            let mut rows = vec![item(C::Range, "", segments.clone(), true)];
            if frames {
                rows.push(item(C::FirstFrame, "", ExportRowKind::Boxes { boxes }, true));
            }
            rows
        };
        let resolution = || {
            card(
                Some("Resolution"),
                vec![
                    item(
                        C::Width,
                        "",
                        ExportRowKind::Boxes {
                            boxes: vec![boxed(C::Width, "Width", w), boxed(C::Height, "Height", h)],
                        },
                        true,
                    ),
                    toggle(C::KeepAspect, "Keep Aspect Ratio", sheet.keep_aspect, true),
                    choice(C::Resampling, "Resampling", export::resampling_label(p.resampling), true),
                ],
            )
        };
        let aa = || {
            vec![
                choice(C::AaQuality, "Anti-Aliasing Quality", p.aa_quality.label(), true),
                choice(C::AaMode, "Anti-Aliasing Mode", p.aa_mode.label(), true),
            ]
        };
        let fps_row = || {
            item(
                C::Fps,
                "FPS",
                ExportRowKind::Slider {
                    position: (sheet.fps.clamp(1, 60) - 1) as f32 / 59.0,
                    text: sheet.fps.to_string(),
                    title: true,
                },
                true,
            )
        };
        let name = card(Some("Name"), vec![item(C::Name, "", ExportRowKind::Name { text: sheet.name.clone() }, true)]);
        let reset = card(None, vec![item(C::Reset, "Reset", ExportRowKind::Button, true)]);
        let jpeg = item(
            C::Quality,
            "Quality",
            ExportRowKind::Slider { position: p.jpeg_quality, text: percent(p.jpeg_quality), title: false },
            p.image_file == ImageFormat::Jpeg,
        );
        match tab {
            ExportTab::Video => {
                let mov = p.video_file == Container::QuickTime;
                cards.push(name);
                cards.push(card(Some("Range"), range_rows(false, true)));
                cards.push(resolution());
                cards.push(card(None, vec![fps_row()]));
                // only while some clip of the range has sound
                let (shown, _) = self.export_source(sheet.range);
                if shown.scenes.iter().any(|c| crate::sound::has_sound(&shown, c)) {
                    cards.push(card(Some("Audio"), vec![toggle(C::IncludeAudio, "Include Audio", e.audio, true)]));
                }
                // only with a codec keeping transparency to be had; the choice only with both
                let can = self.export.codecs;
                if can.card() {
                    let alpha = e.transparency && mov;
                    // the codec always shown under it: H.264, greyed, without transparency; with
                    // it the one keeping it (a choice only when there are two)
                    let shown = match () {
                        _ if !alpha => Codec::H264,
                        _ if can.choice() => Codec::from_raw(e.codec),
                        _ if can.hevc => Codec::Hevc,
                        _ => Codec::ProRes4444,
                    };
                    cards.push(card(
                        Some("Codec"),
                        vec![
                            toggle(C::IncludeTransparency, "Include Transparency", alpha, mov),
                            choice(C::Codec, "Codec", shown.label(), alpha && can.choice()),
                        ],
                    ));
                }
                cards.push(card(Some("Quality"), aa()));
                cards.push(reset);
            }
            ExportTab::Gif => {
                cards.push(name);
                cards.push(card(Some("Range"), range_rows(false, true)));
                cards.push(resolution());
                cards.push(card(
                    None,
                    vec![
                        fps_row(),
                        item(
                            C::EffectiveFps,
                            "Effective FPS",
                            ExportRowKind::Value { text: rate_text(frames::gif_rate(sheet.fps)) },
                            true,
                        ),
                    ],
                ));
                let mut quality = vec![
                    item(
                        C::BitDepth,
                        "Bit Depth",
                        ExportRowKind::Slider {
                            position: (p.gif_bit_depth.clamp(1, 16) - 1) as f32 / 15.0,
                            text: p.gif_bit_depth.to_string(),
                            title: false,
                        },
                        true,
                    ),
                    toggle(C::Dithering, "Dithering", p.dithering, true),
                    item(
                        C::Threshold,
                        "Transparency Threshold",
                        ExportRowKind::Slider {
                            position: p.gif_threshold,
                            text: percent(p.gif_threshold),
                            title: false,
                        },
                        true,
                    ),
                ];
                quality.extend(aa());
                cards.push(card(Some("Quality"), quality));
                cards.push(reset);
            }
            ExportTab::Image | ExportTab::ImageSequence => {
                let single = tab == ExportTab::Image;
                cards.push(name);
                cards.push(card(Some("Range"), range_rows(single, true)));
                cards.push(resolution());
                let mut quality = vec![jpeg];
                quality.extend(aa());
                cards.push(card(Some("Quality"), quality));
                if !single {
                    cards.push(card(
                        None,
                        vec![toggle(C::OnlyDrawings, "Only Export Drawings", p.drawing_sequences, true)],
                    ));
                }
                cards.push(reset);
            }
            ExportTab::Psd => {
                let o = &p.psd;
                cards.push(name);
                cards.push(card(None, vec![choice(C::PsdMode, "Mode", o.mode.label(), true)]));
                // a video timeline takes every frame of the range: no frame boxes
                let frames = o.mode != PsdMode::VideoTimeline;
                cards.push(card(Some("Range"), range_rows(o.mode == PsdMode::SingleFrame, frames)));
                cards.push(card(
                    None,
                    vec![
                        item(
                            C::EffectsBehaviour,
                            "Effects Behaviour",
                            ExportRowKind::Segments {
                                labels: vec!["Rasterize".into(), "Ignore".into()],
                                chosen: u32::from(!o.rasterize_effects),
                                labelled: true,
                            },
                            true,
                        ),
                        toggle(C::RasterizeVectors, "Rasterize Vector Shapes", o.rasterize_vectors, true),
                        toggle(C::RasterizeText, "Rasterize Text", o.rasterize_text, true),
                        toggle(C::LayersAsGroups, "Always Export Animation Layers As Groups", o.groups, true),
                    ],
                ));
                cards.push(card(Some("Quality"), aa()));
                cards.push(reset);
            }
            ExportTab::Project => {
                let value =
                    |control, label: &str, text: String| item(control, label, ExportRowKind::Value { text }, true);
                let fps = project.scenes.get(self.editor.scene_index()).map_or(24, |c| c.fps);
                let part = self.export.subset.as_ref();
                // a part of the project: its name typed (the export's), no size; else the project's
                let mut info = vec![match part {
                    Some(_) => item(C::InfoName, "Name", ExportRowKind::Field { text: sheet.name.clone() }, true),
                    None => value(C::InfoName, "Name", project.name.clone()),
                }];
                info.push(value(C::InfoResolution, "Resolution", format!("{} x {}px", project.width, project.height)));
                info.push(value(C::InfoFps, "Frames Per Second", fps.to_string()));
                if part.is_none() {
                    info.push(value(C::InfoSize, "Size", project_size_text(self.project_size())));
                }
                cards.push(card(Some("Project Info"), info));
                // the counts: a part's (it has no scene), else the project's (its own clips, a video's
                // among them; its sounds but the videos' own)
                let sounds = |ids: &[Id]| {
                    ids.iter().filter(|id| project.sounds.iter().any(|s| s.id == **id && s.video.is_none())).count()
                };
                let (scenes, clips, videos, audio) = match part {
                    Some(part) => (0, part.clips.len(), part.videos.len(), sounds(&part.sounds)),
                    None => {
                        let all: Vec<Id> = project.sounds.iter().map(|s| s.id).collect();
                        (project.scenes.len(), project.symbols.len(), project.videos.len(), sounds(&all))
                    }
                };
                cards.push(card(
                    None,
                    vec![
                        value(C::InfoScenes, "Number of Scenes", scenes.to_string()),
                        value(C::InfoClips, "Number of Animation Clips", clips.to_string()),
                        value(C::InfoVideoClips, "Number of Video Clips", videos.to_string()),
                        value(C::InfoAudioClips, "Number of Audio Clips", audio.to_string()),
                    ],
                ));
            }
        }
        let height = cards.iter().map(|c| c.height).sum::<f32>() + CARD_GAP * cards.len().saturating_sub(1) as f32;
        ExportPage { tab, cards, height, can_export: true }
    }

    /// The project file's size: as saved, else as it would be written.
    fn project_size(&self) -> u64 {
        if let Some(f) = &self.file
            && let Ok(m) = std::fs::metadata(f)
        {
            return m.len();
        }
        tooncraft_engine::projfile::write(&self.editor.project, &self.editor.edit_state(), crate::unix_now())
            .map_or(0, |b| b.len() as u64)
    }

    fn export_choices(&self, control: ExportControl) -> ExportChoices {
        let p = &self.export_prefs;
        let labels = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let (items, chosen, icons) = match control {
            ExportControl::ExportType => (
                ExportTab::ALL.iter().map(|t| t.label().to_owned()).collect(),
                p.tab.index(),
                ExportTab::ALL.iter().map(|t| tab_icon(*t)).collect(),
            ),
            ExportControl::FileType if p.tab == ExportTab::Video => (
                labels(&export::CONTAINERS.map(export::container_label)),
                export::CONTAINERS.iter().position(|c| *c == p.video_file).unwrap_or(0),
                Vec::new(),
            ),
            ExportControl::FileType => (
                labels(&ImageFormat::ALL.map(export::image_label)),
                ImageFormat::ALL.iter().position(|f| *f == p.image_file).unwrap_or(0),
                Vec::new(),
            ),
            ExportControl::Codec => (
                labels(&Codec::ALL.map(Codec::label)),
                usize::from(Codec::from_raw(self.editor.export.codec).raw()),
                Vec::new(),
            ),
            ExportControl::Resampling => (
                labels(&RESAMPLINGS.map(export::resampling_label)),
                RESAMPLINGS.iter().position(|r| *r == p.resampling).unwrap_or(0),
                Vec::new(),
            ),
            ExportControl::AaQuality => (
                labels(&AaQuality::ALL.map(AaQuality::label)),
                AaQuality::ALL.iter().position(|q| *q == p.aa_quality).unwrap_or(0),
                Vec::new(),
            ),
            ExportControl::AaMode => (
                labels(&AaMode::ALL.map(AaMode::label)),
                AaMode::ALL.iter().position(|m| *m == p.aa_mode).unwrap_or(0),
                Vec::new(),
            ),
            ExportControl::PsdMode => (
                labels(&PsdMode::ALL.map(PsdMode::label)),
                PsdMode::ALL.iter().position(|m| *m == p.psd.mode).unwrap_or(0),
                Vec::new(),
            ),
            _ => (Vec::new(), 0, Vec::new()),
        };
        ExportChoices { back: "Properties".into(), chosen: (!items.is_empty()).then_some(chosen as u32), items, icons }
    }

    fn export_choose(&mut self, control: ExportControl, i: usize) {
        let p = &mut self.export_prefs;
        match control {
            ExportControl::ExportType => {
                if let Some(t) = ExportTab::ALL.get(i) {
                    p.tab = *t;
                }
            }
            ExportControl::FileType if p.tab == ExportTab::Video => {
                if let Some(c) = export::CONTAINERS.get(i) {
                    p.video_file = *c;
                }
            }
            ExportControl::FileType => {
                if let Some(f) = ImageFormat::ALL.get(i) {
                    p.image_file = *f;
                }
            }
            ExportControl::Codec => {
                if let Some(c) = Codec::ALL.get(i) {
                    self.editor.export.codec = c.raw();
                    self.editor.changed();
                }
            }
            ExportControl::Resampling => {
                if let Some(r) = RESAMPLINGS.get(i) {
                    p.resampling = *r;
                }
            }
            ExportControl::AaQuality => {
                if let Some(q) = AaQuality::ALL.get(i) {
                    p.aa_quality = *q;
                }
            }
            ExportControl::AaMode => {
                if let Some(m) = AaMode::ALL.get(i) {
                    p.aa_mode = *m;
                }
            }
            ExportControl::PsdMode => {
                if let Some(m) = PsdMode::ALL.get(i) {
                    p.psd.mode = *m;
                }
            }
            _ => {}
        }
        crate::settings_api::keep_settings(self);
    }

    fn export_toggle(&mut self, control: ExportControl, on: bool) {
        match control {
            ExportControl::KeepAspect => {
                self.sheet_or_open().keep_aspect = on;
                if on {
                    let (w, _) = self.export_size();
                    self.set_export_side(true, w);
                }
            }
            ExportControl::IncludeTransparency => {
                self.editor.export.transparency = on;
                if on {
                    let kept = Codec::from_raw(self.editor.export.codec);
                    self.editor.export.codec = export::codec_with_transparency(kept, self.export.codecs).raw();
                }
                self.editor.changed();
            }
            ExportControl::IncludeAudio => {
                self.editor.export.audio = on;
                self.editor.changed();
            }
            ExportControl::Dithering => self.export_prefs.dithering = on,
            ExportControl::OnlyDrawings => self.export_prefs.drawing_sequences = on,
            ExportControl::RasterizeVectors => self.export_prefs.psd.rasterize_vectors = on,
            ExportControl::RasterizeText => self.export_prefs.psd.rasterize_text = on,
            ExportControl::LayersAsGroups => self.export_prefs.psd.groups = on,
            _ => {}
        }
        crate::settings_api::keep_settings(self);
    }

    fn export_slider(&mut self, control: ExportControl, pos: f32) {
        let pos = if pos.is_finite() { pos.clamp(0.0, 1.0) } else { 0.0 };
        match control {
            ExportControl::Fps => self.sheet_or_open().fps = (1.0 + pos * 59.0).round() as u32,
            ExportControl::BitDepth => self.export_prefs.gif_bit_depth = (1.0 + pos * 15.0).round() as u32,
            ExportControl::Threshold => self.export_prefs.gif_threshold = (pos * 100.0).round() / 100.0,
            ExportControl::Quality => self.export_prefs.jpeg_quality = (pos * 100.0).round() / 100.0,
            _ => {}
        }
        crate::settings_api::keep_settings(self);
    }

    fn export_segment(&mut self, control: ExportControl, i: usize) {
        match control {
            ExportControl::Range => {
                if let Some((range, _)) = RANGES.get(i) {
                    let sheet = self.sheet_or_open();
                    if sheet.range != *range {
                        sheet.range = *range;
                        // from a symbol clip each range starts from its own size: the one set goes
                        if !self.export_clip_is_scene() {
                            self.editor.export.size = None;
                            self.editor.changed();
                        }
                        let total = self.export_total();
                        let (project, scene) = self.export_source(*range);
                        let open = self.editor.clip().map(|c| c.id);
                        let shown = project.scenes.get(scene).map(|c| c.id) == open;
                        let frame = if shown { self.editor.frame() } else { 1 };
                        let numbered = export::numbered(&project, *range, scene, frame);
                        let sheet = self.sheet_or_open();
                        sheet.first = 1;
                        sheet.last = total;
                        sheet.frame = numbered;
                        sheet.clamp(total);
                    }
                }
            }
            ExportControl::EffectsBehaviour => {
                self.export_prefs.psd.rasterize_effects = i == 0;
                crate::settings_api::keep_settings(self);
            }
            _ => {}
        }
    }

    /// Sets the export's width (or height), the other side following with Keep Aspect Ratio on.
    fn set_export_side(&mut self, width: bool, v: u32) {
        let v = v.clamp(1, export::MOST_SIDE);
        let own = self.export_own_size();
        let (cw, ch) = (own.0.max(1) as f32, own.1.max(1) as f32);
        let (w, h) = self.export_size();
        let keep = self.export.sheet.as_ref().is_none_or(|s| s.keep_aspect);
        let other = |x: u32, ratio: f32| ((x as f32 * ratio).round() as u32).clamp(1, export::MOST_SIDE);
        let size = match (width, keep) {
            (true, true) => (v, other(v, ch / cw)),
            (false, true) => (other(v, cw / ch), v),
            (true, false) => (v, h),
            (false, false) => (w, v),
        };
        self.editor.export.size = (size != own).then_some(size);
        self.editor.export.clip = self.export_clip();
        self.editor.changed();
    }

    fn export_text(&mut self, control: ExportControl, text: &str) {
        let number = text.trim().parse::<i64>().ok().map(|n| n.clamp(0, i64::from(u32::MAX)) as u32);
        let total = self.export_total();
        match control {
            ExportControl::Name | ExportControl::InfoName => {
                let name = text.trim();
                self.sheet_or_open().name = if name.is_empty() { self.export_default_name() } else { name.to_owned() };
            }
            ExportControl::Width | ExportControl::Height => {
                if let Some(n) = number {
                    self.set_export_side(control == ExportControl::Width, n);
                }
            }
            ExportControl::FirstFrame | ExportControl::LastFrame | ExportControl::Frame => {
                let Some(n) = number else { return };
                let sheet = self.sheet_or_open();
                match control {
                    ExportControl::FirstFrame => sheet.first = n.clamp(1, sheet.last.max(1)),
                    ExportControl::LastFrame => sheet.last = n.clamp(sheet.first.max(1), total),
                    _ => {
                        sheet.frame = n;
                        sheet.preview = n;
                    }
                }
                sheet.clamp(total);
            }
            _ => {}
        }
    }

    /// Reset: the tab's settings back to their defaults (the type stays).
    fn export_reset(&mut self) {
        let tab = self.export_prefs.tab;
        let d = ExportPrefs::default();
        let p = &mut self.export_prefs;
        p.resampling = d.resampling;
        p.aa_quality = d.aa_quality;
        p.aa_mode = d.aa_mode;
        match tab {
            ExportTab::Video => p.video_file = d.video_file,
            ExportTab::Gif => {
                p.gif_bit_depth = d.gif_bit_depth;
                p.gif_threshold = d.gif_threshold;
                p.dithering = d.dithering;
            }
            ExportTab::Image => {
                p.image_file = d.image_file;
                p.jpeg_quality = d.jpeg_quality;
            }
            ExportTab::ImageSequence => {
                p.image_file = d.image_file;
                p.jpeg_quality = d.jpeg_quality;
                p.drawing_sequences = d.drawing_sequences;
            }
            ExportTab::Psd => p.psd = d.psd,
            ExportTab::Project => {}
        }
        if tab == ExportTab::Video {
            self.editor.export.transparency = false;
            self.editor.export.codec = 0;
        }
        self.editor.export.size = None;
        let name = self.export.sheet.as_ref().map(|s| s.name.clone());
        let mut fresh = self.fresh_sheet();
        if let Some(name) = name {
            fresh.name = name;
        }
        self.export.sheet = Some(fresh);
        self.editor.changed();
        crate::settings_api::keep_settings(self);
    }
}

#[uniffi::export]
impl Session {
    /// Opens the Export sheet on the project as it is now.
    pub fn export_open(&self) {
        self.with(|st| {
            // what is in hand (moved pixels, a Liquify session) goes into what is exported
            st.editor.finish_all();
            st.export_open_on(None, &[]);
        });
    }

    /// After the Library's Export closed it: opens the sheet on the clip it asked for, and true
    /// for the interface to show the Export page (false when none was asked for).
    pub fn open_library_export(&self) -> bool {
        self.with(|st| {
            let Some(asked) = st.editor.take_library_export() else { return false };
            st.editor.finish_all();
            st.export_open_on(asked.clip, &asked.picked);
            true
        })
    }

    /// Closes the sheet, calling off a job under way.
    pub fn export_close(&self) {
        self.with(|st| {
            st.export.sheet = None;
            st.export.clip = None;
            st.export.subset = None;
            st.export.previews.forget();
            if let Some(job) = st.export.job.take() {
                job.cancel();
            }
            // a job out on a step is called off as it comes back
            if let Some(stopper) = st.export.stopper.take() {
                stopper.stop();
                st.export.cancelled = true;
            }
        });
    }

    /// The tab's page; `compact` puts the type in the first card.
    pub fn export_page(&self, compact: bool) -> ExportPage {
        self.with(|st| st.export_page(compact))
    }

    pub fn export_tab(&self) -> ExportTab {
        self.with(|st| st.export_prefs.tab)
    }

    pub fn set_export_tab(&self, tab: ExportTab) {
        self.with(|st| {
            st.export_prefs.tab = tab;
            crate::settings_api::keep_settings(st);
        });
    }

    pub fn export_choices(&self, control: ExportControl) -> ExportChoices {
        self.with(|st| st.export_choices(control))
    }

    /// The tab's file types for the wide layout's column (the chosen one lit), or none for a tab
    /// without them (GIF, PSD, Project); a tap on one is `export_choose` with `FileType`.
    pub fn export_file_types(&self) -> Option<ExportChoices> {
        self.with(|st| {
            matches!(st.export_prefs.tab, ExportTab::Video | ExportTab::Image | ExportTab::ImageSequence)
                .then(|| st.export_choices(ExportControl::FileType))
        })
    }

    pub fn export_choose(&self, control: ExportControl, index: u32) {
        self.with(|st| st.export_choose(control, index as usize));
    }

    pub fn export_toggle(&self, control: ExportControl, on: bool) {
        self.with(|st| st.export_toggle(control, on));
    }

    pub fn export_slider(&self, control: ExportControl, position: f32) {
        self.with(|st| st.export_slider(control, position));
    }

    pub fn export_segment(&self, control: ExportControl, index: u32) {
        self.with(|st| st.export_segment(control, index as usize));
    }

    /// A typed value: the name, a frame, a side.
    pub fn export_text(&self, control: ExportControl, text: String) {
        self.with(|st| st.export_text(control, &text));
    }

    pub fn export_reset(&self) {
        self.with(|st| st.export_reset());
    }

    /// The export's width over its height (the preview's shape).
    pub fn export_aspect(&self) -> f32 {
        self.with(|st| {
            let (w, h) = st.export_size();
            w as f32 / h.max(1) as f32
        })
    }

    /// The preview slider's frame (the single frame for one-frame types) and the range's count.
    pub fn export_preview_frame(&self) -> ExportPreviewFrame {
        self.with(|st| {
            let frames = st.export_total();
            let single = st.export_prefs.tab.single_frame(st.export_prefs.psd.mode);
            let sheet = st.sheet_or_open();
            sheet.clamp(frames);
            ExportPreviewFrame { frame: if single { sheet.frame } else { sheet.preview }, frames }
        })
    }

    /// Moves the preview slider (for one-frame types, the frame exported too).
    pub fn set_export_preview_frame(&self, frame: u32) {
        self.with(|st| {
            let frames = st.export_total();
            let single = st.export_prefs.tab.single_frame(st.export_prefs.psd.mode);
            let sheet = st.sheet_or_open();
            sheet.preview = frame.clamp(1, frames);
            if single {
                sheet.frame = sheet.preview;
            }
        });
    }

    /// The preview's frame drawn `width` × `height` pixels, premultiplied RGBA; for a GIF, as the
    /// GIF shows it (its colours cut by the tab's settings). Drawn here and now, which can take
    /// seconds: the interfaces ask for [`Session::export_preview_shown`] instead.
    pub fn export_preview(&self, width: u32, height: u32) -> Thumbnail {
        let job = self.with(|st| {
            let (key, project) = st.preview_wanted(width, height);
            crate::export_preview::PreviewJob { key, project: project.into_owned() }
        });
        crate::export_preview::draw(&job)
    }

    /// The preview as made so far, `width` × `height` pixels, never drawn on the caller's thread
    /// (nor with the session held while drawn): the last picture made unless it is the one
    /// numbered `known` (the one the interface has), and whether it shows the page as it is now.
    /// When it doesn't, the one that does is being drawn: the interface asks again a little later
    /// (and shows what it has meanwhile).
    pub fn export_preview_shown(&self, width: u32, height: u32, known: u64) -> ExportPreviewShown {
        let shown = self.with(|st| {
            let previews = st.export.previews.clone();
            let (key, project) = st.preview_wanted(width, height);
            let job = || Some(crate::export_preview::PreviewJob { key: key.clone(), project: project.into_owned() });
            previews.shown(&key, known, job)
        });
        ExportPreviewShown { picture: shown.picture, number: shown.number, current: shown.current }
    }

    /// Starts exporting into `folder` (an empty folder of the app's own; the result is made
    /// there), with the sheet's settings.
    pub fn export_start(&self, folder: String) -> Result<ExportJobInfo, ExportError> {
        // what is free now where the system says (else what it last said)
        let now = crate::MemoryFacts::read();
        let (sheet, prefs, export, project, scene, codecs, memory) = self.with(|st| {
            if let Some(job) = st.export.job.take() {
                job.cancel();
            }
            if let Some(stopper) = st.export.stopper.take() {
                stopper.stop();
            }
            st.export.cancelled = false;
            let frames = st.export_total();
            let codecs = st.export.codecs;
            let sheet = st.sheet_or_open();
            sheet.clamp(frames);
            let sheet = sheet.clone();
            // the size as shown; a Project export takes the whole project, or the Library's part
            let export = ProjectExport { size: Some(st.export_size()), ..st.editor.export };
            let (project, scene) = if st.export_prefs.tab == ExportTab::Project {
                match &st.export.subset {
                    Some(part) => {
                        let mut cut = st.editor.project.subset_project(part);
                        cut.name = sheet.name.clone();
                        (cut, 0)
                    }
                    None => (st.editor.project.clone(), st.editor.scene_index()),
                }
            } else {
                let (project, scene) = st.export_source(sheet.range);
                (project.into_owned(), scene)
            };
            let memory = (now.available.or(st.memory.available), now.total.or(st.memory.total));
            (sheet, st.export_prefs, export, project, scene, codecs, memory)
        });
        let project_file = if prefs.tab == ExportTab::Project {
            let part = self.with(|st| st.export.subset.is_some());
            let written = if part {
                // a part of the project: no scene, the editor's state fresh, the files of what was
                // left out left out too
                tooncraft_engine::projfile::write_cleaned(&project, &EditState::default(), crate::unix_now())
                    .map(|(bytes, _)| bytes)
            } else {
                let state = self.with(|st| st.editor.edit_state());
                tooncraft_engine::projfile::write(&project, &state, crate::unix_now())
            };
            written.map_err(|e| {
                crate::applog::work::told("export", true, &format!("the project to export couldn't be written: {e}"));
                ExportError::Write { reason: e.to_string() }
            })?
        } else {
            Vec::new()
        };
        let settings = JobSettings {
            project: &project,
            scene,
            sheet: &sheet,
            prefs: &prefs,
            export: &export,
            project_file,
            codecs,
            memory,
            gpu: self.shared.export_gpu.lock().clone(),
        };
        let (job, info) = ExportJob::start(settings, Path::new(&folder))
            .inspect_err(|e| crate::applog::work::told("export", true, &format!("the export couldn't start: {e}")))?;
        let at_once = job.frames_at_once();
        let gpu = job.gpu_smoothing();
        let smoothing = if gpu.is_some() { ", smoothed on the GPU" } else { "" };
        self.with(|st| {
            st.export.gpu = gpu;
            st.export.stopper = job.stopper();
            st.export.job = Some(job);
            st.export.started = Some(std::time::Instant::now());
        });
        crate::applog::work::told(
            "export",
            false,
            &format!(
                "export started from the {:?} tab: {:?}, {}\u{d7}{} at {} fps, {} steps, {at_once} drawn at once{smoothing}{}",
                prefs.tab,
                info.kind,
                info.width,
                info.height,
                info.fps,
                info.steps,
                if info.audio { ", with sound" } else { "" }
            ),
        );
        Ok(info)
    }

    /// Does the next step of a job making its own files; how far it has got.
    pub fn export_step(&self) -> Result<ExportProgress, ExportError> {
        let Some(mut job) = self.with(|st| st.export.job.take()) else { return Err(ExportError::Nothing) };
        let step = job.step();
        let done = self.with(|st| {
            if st.export.cancelled {
                job.cancel();
                return Err(ExportError::Cancelled);
            }
            let progress = step?;
            st.export.job = Some(job);
            Ok(progress)
        });
        self.export_failed("a step", done)
    }

    /// A movie's frame `index` for the encoder: I420 planes, or NV12 with `interleaved`.
    pub fn export_video_frame(&self, index: u32, interleaved: bool) -> Option<Vec<u8>> {
        let mut job = self.with(|st| st.export.job.take())?;
        let frame = job.video_frame(index as usize, interleaved);
        self.with(|st| {
            if st.export.cancelled {
                job.cancel();
            } else {
                st.export.job = Some(job);
            }
        });
        frame
    }

    /// The encoder's parameter sets, as a byte stream.
    pub fn export_video_config(&self, data: Vec<u8>) {
        self.with(|st| {
            if let Some(job) = st.export.job.as_mut() {
                job.video_config(&data);
            }
        });
    }

    /// An encoded picture (a byte stream) the encoder gave out, shown at `pts_us` microseconds.
    pub fn export_video_sample(&self, data: Vec<u8>, pts_us: i64, key: bool) -> Result<ExportProgress, ExportError> {
        let done = self.with(|st| {
            let job = st.export.job.as_mut().ok_or(ExportError::Nothing)?;
            job.video_sample(&data, pts_us, key)?;
            Ok(job.progress())
        });
        self.export_failed("an encoded picture", done)
    }

    /// Takes the pictures of the movie at `path` (the system's writer's) into the export.
    pub fn export_video_rewrap(&self, path: String) -> Result<(), ExportError> {
        let Some(mut job) = self.with(|st| st.export.job.take()) else { return Err(ExportError::Nothing) };
        let done = job.rewrap(&PathBuf::from(path));
        self.with(|st| st.export.job = Some(job));
        self.export_failed("the system's movie taken in", done)
    }

    /// Takes the sound of the movie at `path` (the system's writer's, sound alone) into the export:
    /// for a movie whose pictures are made here.
    pub fn export_audio_rewrap(&self, path: String) -> Result<(), ExportError> {
        let Some(mut job) = self.with(|st| st.export.job.take()) else { return Err(ExportError::Nothing) };
        let done = job.rewrap_sound(&PathBuf::from(path));
        self.with(|st| st.export.job = Some(job));
        self.export_failed("the system's sound taken in", done)
    }

    /// The movie's sound for the system's AAC encoder (none for a movie without sound): 44.1 kHz
    /// stereo, as long as the movie.
    pub fn export_audio(&self) -> Option<crate::sound_api::SoundSamples> {
        self.with(|st| {
            let pcm = st.export.job.as_ref()?.audio()?;
            Some(crate::sound_api::SoundSamples {
                rate: pcm.rate,
                channels: pcm.channels,
                samples: crate::sound_api::bytes_of(&pcm.samples),
            })
        })
    }

    /// The movie's sound as a 16-bit WAV file (for encoders that read files).
    pub fn export_audio_wav(&self) -> Option<Vec<u8>> {
        self.with(|st| st.export.job.as_ref()?.audio().map(tooncraft_engine::audio::wav::encode))
    }

    /// The sound encoder's setup (its AudioSpecificConfig).
    pub fn export_audio_config(&self, data: Vec<u8>) {
        self.with(|st| {
            if let Some(job) = st.export.job.as_mut() {
                job.audio_config(&data);
            }
        });
    }

    /// The sound encoder's next access unit (1024 frames of AAC).
    pub fn export_audio_unit(&self, data: Vec<u8>) -> Result<(), ExportError> {
        let done = self.with(|st| st.export.job.as_mut().ok_or(ExportError::Nothing)?.audio_unit(&data));
        self.export_failed("the encoded sound", done)
    }

    /// Finishes the job; what it made.
    pub fn export_finish(&self) -> Result<ExportResult, ExportError> {
        let job = self.with(|st| {
            st.export.stopper = None;
            st.export.job.take()
        });
        let job = job.ok_or(ExportError::Nothing)?;
        let made = self.export_failed("its end", job.finish());
        if let Ok(made) = &made {
            let took = self.export_took();
            let size = if made.folder {
                "a folder".to_owned()
            } else {
                format!("{} KB", crate::applog::work::size_kb(&made.path))
            };
            let gpu = self.export_gpu_told();
            crate::applog::work::told("export", false, &format!("export made {took}: {}, {size}{gpu}", made.mime));
            let (plugins, name) = self.with(|st| {
                st.export.started = None;
                (st.plugins.clone(), st.editor.project.name.clone())
            });
            // plugins listening told, each handed a copy (made with the session let go of)
            if let Some(plugins) = plugins {
                plugins.exported(&name, std::path::Path::new(&made.path), &made.file_name, &made.mime, made.folder);
            }
        }
        made
    }

    /// Calls the job off; what it wrote goes.
    pub fn export_cancel(&self) {
        self.export_let_go(None);
    }
}

impl Session {
    /// Ends the job because the interface's part of it failed (the system's
    /// encoder), `why` for the log; what it wrote goes. One that failed in here is told already.
    pub fn export_broke_off(&self, why: &str) {
        self.export_let_go(Some(why));
    }

    fn export_let_go(&self, failed: Option<&str>) {
        let took = self.export_took();
        let started = self.with(|st| {
            st.export.cancelled = true;
            if let Some(stopper) = st.export.stopper.take() {
                stopper.stop();
            }
            if let Some(job) = st.export.job.take() {
                job.cancel();
            }
            st.export.started.take().is_some()
        });
        if started {
            let gpu = self.export_gpu_told();
            let line = match failed {
                Some(why) => format!("the export failed {took}{gpu}: {why}"),
                None => format!("export cancelled {took}{gpu}"),
            };
            crate::applog::work::told("export", failed.is_some(), &line);
        }
    }

    /// How many frames the last export smoothed on the GPU (the rest, if any, on the processor).
    pub fn export_smoothed_on_gpu(&self) -> u64 {
        let gpu = self.with(|st| st.export.gpu.clone());
        gpu.map_or(0, |g| g.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// For the log: `, 230 frames smoothed on the GPU` (nothing where none were).
    fn export_gpu_told(&self) -> String {
        match self.export_smoothed_on_gpu() {
            0 => String::new(),
            n => format!(", {n} frames smoothed on the GPU"),
        }
    }

    /// How long the export under way has run, for the log: `after 3.2 s`.
    fn export_took(&self) -> String {
        let started = self.with(|st| st.export.started);
        started.map_or_else(String::new, |t| format!("after {:.1} s", t.elapsed().as_secs_f64()))
    }

    /// The export failed at `at` (its step, the encoder's sample) with `e`: told in the log (a
    /// Cancel is told by itself).
    fn export_failed<T>(&self, at: &str, done: Result<T, ExportError>) -> Result<T, ExportError> {
        if let Err(e) = &done
            && *e != ExportError::Cancelled
        {
            let took = self.export_took();
            let progress = self.with(|st| st.export.job.as_ref().map(|j| j.progress()));
            let progress = progress.map_or_else(String::new, |p| format!(" ({} of {} steps done)", p.done, p.steps));
            crate::applog::work::told("export", true, &format!("the export failed at {at} {took}{progress}: {e}"));
            self.with(|st| st.export.started = None);
        }
        done
    }
}

/// The longest an export waits on the system's encoder doing nothing (taking no frame, giving no
/// picture) before it gives up, seconds: a stuck encoder fails the export, saying so, rather than
/// keep the progress sheet up for good.
pub const EXPORT_STALL_SECONDS: f64 = 20.0;

/// [`EXPORT_STALL_SECONDS`], for the interfaces.
#[uniffi::export]
pub fn export_stall_seconds() -> f64 {
    EXPORT_STALL_SECONDS
}

/// The Project tab's Size: whole megabytes, or below one whole kilobytes.
fn project_size_text(bytes: u64) -> String {
    match bytes >> 20 {
        0 => format!("{} KB", bytes >> 10),
        mb => format!("{mb} MB"),
    }
}

/// What went wrong, in words to show.
#[uniffi::export]
pub fn export_error_text(error: ExportError) -> String {
    error.to_string()
}

/// Packs the folder at `folder` into a zip file at `out` (for sharing a sequence).
#[uniffi::export]
pub fn zip_folder(folder: String, out: String) -> Result<(), ExportError> {
    let out = Path::new(&out);
    let made =
        export::zip_folder(Path::new(&folder), out).map_err(ExportError::from).and_then(|()| export::check_made(out));
    if made.is_err() {
        export::take_away(out, false);
    }
    made
}

/// What to tell before a job that won't fit in the `free` bytes where it writes starts (none when
/// it fits).
#[uniffi::export]
pub fn export_space_short(info: crate::export::ExportJobInfo, free: u64) -> Option<String> {
    export::space_short(&info, free)
}

/// A copy of what was made (`made` bytes) into the user's place checked: `copied` of it there.
#[uniffi::export]
pub fn export_check_copied(made: u64, copied: u64) -> Result<(), ExportError> {
    export::check_copied(made, copied)
}

/// A failed export in words, with the free space (`free` bytes, if known) when it is short.
#[uniffi::export]
pub fn export_failure_text(error: ExportError, free: Option<u64>) -> String {
    export::failure_text(&error, free)
}

/// The sizes the interfaces lay the sheet out by.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct ExportSizes {
    pub bar: f32,
    pub title_y: f32,
    pub card_gap: f32,
    pub box_height: f32,
    pub box_gap: f32,
    pub tabs_w: f32,
    pub tab_row: f32,
    pub list_row: f32,
    /// The file types' column: its rows, each chip's inset, its label's left and size.
    pub type_row: f32,
    pub type_chip_inset: f32,
    pub type_text_x: f32,
    pub type_text: f32,
}

#[uniffi::export]
pub fn export_sizes() -> ExportSizes {
    ExportSizes {
        bar: BAR,
        title_y: TITLE_Y,
        card_gap: CARD_GAP,
        box_height: BOX_HEIGHT,
        box_gap: BOX_GAP,
        tabs_w: TABS_W,
        tab_row: TAB_ROW,
        list_row: LIST_ROW,
        type_row: TYPE_ROW,
        type_chip_inset: TYPE_CHIP_INSET,
        type_text_x: TYPE_TEXT_X,
        type_text: TYPE_TEXT,
    }
}

/// The progress overlay's and the alerts' words and sizes.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ExportOverlay {
    pub title: String,
    pub cancel: String,
    /// The bar's inset each side and thickness; the Cancel button's size, radius and its middle
    /// below the screen's.
    pub bar_inset: f32,
    pub bar_height: f32,
    pub cancel_w: f32,
    pub cancel_h: f32,
    pub cancel_radius: f32,
    pub cancel_below: f32,
    /// The title's middle above the screen's.
    pub title_above: f32,
    /// When a share ends without the file going anywhere.
    pub unsaved_title: String,
    pub unsaved_message: String,
}

#[uniffi::export]
pub fn export_overlay() -> ExportOverlay {
    ExportOverlay {
        title: "Exporting".into(),
        cancel: "Cancel".into(),
        bar_inset: 60.0,
        bar_height: 4.0,
        cancel_w: 205.0,
        cancel_h: 63.0,
        cancel_radius: 28.0,
        cancel_below: 160.0,
        title_above: 100.0,
        unsaved_title: "Not Saved Anywhere".into(),
        unsaved_message: "The export didn't go anywhere. Save it somewhere, or let it go?".into(),
    }
}

/// Where an export can be kept when the share ends without the file going anywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SaveTarget {
    /// The device's pictures and movies (a single picture or movie, where the system has them).
    Gallery,
    /// A folder the user picks.
    Folder,
    /// Let go of.
    Discard,
}

/// One of the unsaved export alert's buttons: what it does, its words, whether it destroys.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SaveChoice {
    pub target: SaveTarget,
    pub label: String,
    pub destructive: bool,
}

/// Whether `result` can go into the device's pictures and movies: one picture or movie (not a
/// sequence's folder, a project or a PSD).
#[uniffi::export]
pub fn export_fits_gallery(result: crate::export::ExportResult) -> bool {
    !result.folder
        && (result.mime.starts_with("image/") || result.mime.starts_with("video/"))
        && !result.mime.contains("photoshop")
}

/// The unsaved export alert's buttons for `result`: the gallery first where there is one
/// (`gallery`) and the export fits it, then a folder, then letting it go.
#[uniffi::export]
pub fn export_save_choices(result: crate::export::ExportResult, gallery: bool) -> Vec<SaveChoice> {
    let mut out = Vec::new();
    if gallery && export_fits_gallery(result.clone()) {
        out.push(SaveChoice { target: SaveTarget::Gallery, label: "Save to Gallery".into(), destructive: false });
    }
    let folder = if out.is_empty() { "Save" } else { "Save to Folder" };
    out.push(SaveChoice { target: SaveTarget::Folder, label: folder.into(), destructive: false });
    out.push(SaveChoice { target: SaveTarget::Discard, label: "Discard".into(), destructive: true });
    out
}

/// The folder in the device's pictures or movies an export saved there goes into (under the
/// system's Pictures or Movies).
#[uniffi::export]
pub fn export_gallery_folder(result: crate::export::ExportResult) -> String {
    let top = if result.mime.starts_with("video/") { "Movies" } else { "Pictures" };
    format!("{top}/ToonCraft")
}

/// A save dialog's file type for an export: what the type is called and its ending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveFileType {
    pub label: String,
    pub ending: String,
}

/// The file type a save dialog offers for an export saved as `file_name` (the name it suggests,
/// a sequence's folder zipped: "Walk.zip"): none for a name without an ending.
pub fn export_save_type(file_name: &str) -> Option<SaveFileType> {
    let ending = std::path::Path::new(file_name).extension()?.to_str()?.to_ascii_lowercase();
    if ending.is_empty() {
        return None;
    }
    let kind = match ending.as_str() {
        "mp4" | "mov" | "webm" | "mkv" | "avi" => "Video",
        "gif" | "png" | "jpg" | "jpeg" | "tif" | "tiff" | "bmp" | "webp" | "psd" => "Image",
        "zip" => "Archive",
        _ => "File",
    };
    Some(SaveFileType { label: format!("{} {kind}", ending.to_ascii_uppercase()), ending })
}

/// Where an export of `ending` is saved when a save dialog gave `chosen`: the path as it is when
/// its name ends so (in any case), else with the ending added, so the file is always of its kind.
/// What was typed stays (a name's own dots, as in "Take 1.5" or "walk.mov", are part of it); dots
/// at its end, which Windows drops, go before the ending.
pub fn export_save_path(chosen: &std::path::Path, ending: &str) -> std::path::PathBuf {
    let ending = ending.trim_start_matches('.');
    let ends_so = chosen.extension().is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case(ending));
    if ending.is_empty() || ends_so || chosen.file_name().is_none() {
        return chosen.to_path_buf();
    }
    let mut path = match chosen.to_str() {
        Some(s) => std::ffi::OsString::from(s.trim_end_matches('.')),
        None => chosen.as_os_str().to_owned(),
    };
    path.push(".");
    path.push(ending);
    std::path::PathBuf::from(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::{ExportJobKind, PSD_MIME, psd_sequence_name};

    #[test]
    fn the_save_dialog_offers_the_exports_type_and_a_name_typed_without_its_ending_gets_it() {
        let t = export_save_type("Walk Cycle.mp4").unwrap();
        assert_eq!(t, SaveFileType { label: "MP4 Video".into(), ending: "mp4".into() });
        assert_eq!(export_save_type("Walk.gif").unwrap().label, "GIF Image");
        assert_eq!(export_save_type("Walk.PNG").unwrap().ending, "png");
        assert_eq!(export_save_type("Walk.zip").unwrap().label, "ZIP Archive");
        assert_eq!(export_save_type("Walk.mov").unwrap().label, "MOV Video");
        assert_eq!(export_save_type("Walk"), None);
        assert_eq!(export_save_type("Walk."), None);
        let saved = |typed: &str, ending: &str| export_save_path(std::path::Path::new(typed), ending);
        let p = std::path::PathBuf::from;
        let dir = std::env::temp_dir();
        // kept as typed when the name ends so, in any case
        assert_eq!(saved("C:/Films/walk.mp4", "mp4"), p("C:/Films/walk.mp4"));
        assert_eq!(saved("C:/Films/walk.MP4", "mp4"), p("C:/Films/walk.MP4"));
        assert_eq!(saved("C:/Films/walk.mp4", ".mp4"), p("C:/Films/walk.mp4"));
        // a name typed without it gets it; one with another ending or its own dots keeps them
        assert_eq!(saved("C:/Films/walk", "mp4"), p("C:/Films/walk.mp4"));
        assert_eq!(saved("C:/Films/walk.mov", "mp4"), p("C:/Films/walk.mov.mp4"));
        assert_eq!(saved("C:/Films/Take 1.5", "gif"), p("C:/Films/Take 1.5.gif"));
        assert_eq!(saved("C:/Films/walk.", "mp4"), p("C:/Films/walk.mp4"));
        assert_eq!(saved("/home/a/frames", "zip"), p("/home/a/frames.zip"));
        // no ending to give: as it came
        assert_eq!(saved("C:/Films/walk", ""), p("C:/Films/walk"));
        // and what the export copies there is written whole under the name with its ending
        let from = dir.join(format!("tooncraft-save-type-{}.mp4", std::process::id()));
        std::fs::write(&from, b"movie").unwrap();
        let typed = dir.join(format!("tooncraft-save-typed-{}", std::process::id()));
        let to = export_save_path(&typed, &export_save_type("Walk.mp4").unwrap().ending);
        assert_eq!(to.extension().unwrap(), "mp4");
        crate::copy_whole(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"movie");
        assert!(!typed.exists());
        let _ = std::fs::remove_file(&from);
        let _ = std::fs::remove_file(&to);
    }

    #[test]
    fn an_unsaved_picture_or_movie_can_go_to_the_gallery_the_rest_to_a_folder() {
        let made = |mime: &str, folder: bool| crate::export::ExportResult {
            path: "/x/a".into(),
            file_name: "a".into(),
            mime: mime.into(),
            folder,
        };
        let targets = |r: &crate::export::ExportResult, g: bool| -> Vec<(SaveTarget, String)> {
            export_save_choices(r.clone(), g).into_iter().map(|c| (c.target, c.label)).collect()
        };
        let movie = made("video/mp4", false);
        assert_eq!(
            targets(&movie, true),
            [
                (SaveTarget::Gallery, "Save to Gallery".to_owned()),
                (SaveTarget::Folder, "Save to Folder".to_owned()),
                (SaveTarget::Discard, "Discard".to_owned())
            ]
        );
        assert_eq!(export_gallery_folder(movie.clone()), "Movies/ToonCraft");
        let gif = made("image/gif", false);
        assert!(export_fits_gallery(gif.clone()));
        assert_eq!(export_gallery_folder(gif), "Pictures/ToonCraft");
        // no gallery (the desktop, older systems), a sequence's folder, a project or a PSD: a folder
        assert_eq!(targets(&movie, false)[0], (SaveTarget::Folder, "Save".to_owned()));
        for r in [made("image/png", true), made("application/octet-stream", false), made(PSD_MIME, false)] {
            assert!(!export_fits_gallery(r.clone()), "{r:?}");
            assert_eq!(targets(&r, true).len(), 2);
        }
        assert!(export_save_choices(movie.clone(), true).last().unwrap().destructive);
    }

    fn session() -> std::sync::Arc<Session> {
        let s = Session::with_canvas(200, 100, 24);
        s.export_open();
        s
    }

    fn row(page: &ExportPage, control: ExportControl) -> Option<&ExportItem> {
        page.cards.iter().flat_map(|c| &c.rows).find(|r| r.control == control)
    }

    #[test]
    fn each_tab_has_its_cards_as_measured() {
        let s = session();
        let page = s.export_page(true);
        let heights: Vec<f32> = page.cards.iter().map(|c| c.height).collect();
        // Type and File Type, Name, Range, Resolution, FPS, Codec (the switch and the codec it
        // makes, greyed), Quality, Reset
        assert_eq!(heights, vec![102.0, 85.0, 132.0, 179.0, 71.0, 132.0, 132.0, 58.0]);
        assert_eq!(page.cards[1].title.as_deref(), Some("Name"));
        // MP4: no transparency, H.264 shown greyed
        assert!(!row(&page, ExportControl::IncludeTransparency).unwrap().enabled);
        let codec = row(&page, ExportControl::Codec).unwrap();
        assert_eq!((&codec.kind, codec.enabled), (&ExportRowKind::Choice { value: "H.264".into() }, false));
        s.export_choose(ExportControl::FileType, 1);
        let page = s.export_page(true);
        assert!(row(&page, ExportControl::IncludeTransparency).unwrap().enabled);
        // the wide layout lists the type and file type beside the cards: no first card
        assert_eq!(s.export_page(false).cards[0].title.as_deref(), Some("Name"));
        let types = s.export_file_types().unwrap();
        assert_eq!((types.items.clone(), types.chosen), (vec!["MP4".to_owned(), "MOV".to_owned()], Some(1)));
        s.set_export_tab(ExportTab::Gif);
        let page = s.export_page(true);
        assert_eq!(page.cards[0].rows.len(), 1);
        let eff = row(&page, ExportControl::EffectiveFps).unwrap();
        assert_eq!(eff.kind, ExportRowKind::Value { text: "25".into() });
        s.set_export_tab(ExportTab::Image);
        let page = s.export_page(true);
        assert!(!row(&page, ExportControl::Quality).unwrap().enabled);
        assert!(matches!(&page.cards[2].rows[1].kind, ExportRowKind::Boxes { boxes } if boxes.len() == 1));
        s.set_export_tab(ExportTab::Project);
        let page = s.export_page(true);
        assert_eq!(page.cards.len(), 3);
        assert_eq!(
            row(&page, ExportControl::InfoResolution).unwrap().kind,
            ExportRowKind::Value { text: "200 x 100px".into() }
        );
        // PSD: every mode exports; the Range card has frame boxes but in Video Timeline, which
        // takes the range whole
        s.set_export_tab(ExportTab::Psd);
        for mode in 0..4 {
            s.export_choose(ExportControl::PsdMode, mode);
            let page = s.export_page(true);
            assert!(page.can_export);
            let range = page.cards.iter().find(|c| c.title.as_deref() == Some("Range")).unwrap();
            let video = PsdMode::ALL.get(mode as usize) == Some(&PsdMode::VideoTimeline);
            assert_eq!(range.rows.len(), if video { 1 } else { 2 }, "mode {mode}");
            assert_eq!(
                row(&page, ExportControl::FirstFrame).is_none() && row(&page, ExportControl::Frame).is_none(),
                video
            );
        }
    }

    fn boxes(page: &ExportPage, control: ExportControl) -> Vec<String> {
        match &row(page, control).unwrap().kind {
            ExportRowKind::Boxes { boxes } => boxes.iter().map(|b| b.text.clone()).collect(),
            _ => Vec::new(),
        }
    }

    fn range_chosen(page: &ExportPage) -> u32 {
        match &row(page, ExportControl::Range).unwrap().kind {
            ExportRowKind::Segments { chosen, .. } => *chosen,
            _ => u32::MAX,
        }
    }

    #[test]
    fn inside_a_symbol_clip_the_export_takes_the_clip_its_size_rate_and_name() {
        let s = Session::with_canvas(200, 100, 24);
        // a second scene, and a symbol clip of 80 × 40 at 12 fps, 6 frames long
        let clip = s.with(|st| {
            let p = &mut st.editor.project;
            let mut scene = p.new_scene("Scene 2", 24);
            scene.layers[0].drawings[0].length = 3;
            p.scenes.push(scene);
            let id = p.new_clip("Rock", (80, 40), 12);
            let mut d = p.new_drawing(1, 6);
            d.layers[0].pixels.paste(0, 0, 80, 40, &[255, 0, 0, 255].repeat(80 * 40));
            p.symbol_mut(id).unwrap().clip.layers[0].drawings.push(d);
            id
        });
        // from a scene: every scene, the project's name and canvas
        s.export_open();
        let page = s.export_page(true);
        assert_eq!(range_chosen(&page), 1);
        assert_eq!(boxes(&page, ExportControl::Width), ["200", "100"]);
        assert_eq!(boxes(&page, ExportControl::FirstFrame), ["1", "4"]);
        // a size set in the scene
        s.export_text(ExportControl::Width, "100".into());
        s.export_close();
        // inside the symbol clip: the clip alone, its own size, rate and name
        assert!(s.with(|st| st.editor.edit_library_clip(clip)));
        s.export_open();
        let page = s.export_page(true);
        assert_eq!(range_chosen(&page), 0);
        assert_eq!(boxes(&page, ExportControl::Width), ["80", "40"]);
        assert_eq!(boxes(&page, ExportControl::FirstFrame), ["1", "6"]);
        assert!(
            matches!(&row(&page, ExportControl::Name).unwrap().kind, ExportRowKind::Name { text } if text == "Rock")
        );
        assert!(
            matches!(&row(&page, ExportControl::Fps).unwrap().kind, ExportRowKind::Slider { text, .. } if text == "12")
        );
        // the preview draws the clip: red all over
        let t = s.export_preview(8, 4);
        assert_eq!(&t.pixels[..4], &[255, 0, 0, 255]);
        // a size set here goes with the clip: kept while it is exported again
        s.export_text(ExportControl::Width, "40".into());
        assert_eq!(boxes(&s.export_page(true), ExportControl::Width), ["40", "20"]);
        assert_eq!(s.with(|st| st.editor.export.clip), Some(clip));
        s.export_close();
        s.export_open();
        assert_eq!(boxes(&s.export_page(true), ExportControl::Width), ["40", "20"]);
        // All Scenes from the clip: the size set goes, the project's canvas and every scene's frames
        s.export_segment(ExportControl::Range, 1);
        let page = s.export_page(true);
        assert_eq!(boxes(&page, ExportControl::Width), ["200", "100"]);
        assert_eq!(boxes(&page, ExportControl::FirstFrame), ["1", "4"]);
        s.export_segment(ExportControl::Range, 0);
        assert_eq!(boxes(&s.export_page(true), ExportControl::Width), ["80", "40"]);
        // an export of the clip: its frames at its size
        let dir = folder("symbol");
        s.set_export_tab(ExportTab::ImageSequence);
        let info = s.export_start(dir.to_string_lossy().into_owned()).unwrap();
        assert_eq!((info.steps, info.width, info.height), (6, 80, 40));
        for _ in 0..info.steps {
            s.export_step().unwrap();
        }
        let r = s.export_finish().unwrap();
        assert_eq!(std::fs::read_dir(&r.path).unwrap().count(), 6);
        assert!(Path::new(&r.path).join("Rock_6.png").exists());
        let _ = std::fs::remove_dir_all(&dir);
        // back in the scene: the size set in the clip gives way to the scene's own
        s.export_close();
        assert!(s.with(|st| st.editor.leave_symbol()));
        s.export_open();
        assert_eq!(boxes(&s.export_page(true), ExportControl::Width), ["200", "100"]);
        assert_eq!(s.with(|st| st.editor.export.clip), s.with(|st| Some(st.editor.project.scenes[0].id)));
    }

    #[test]
    fn the_librarys_export_opens_on_the_clip_checked_or_else_the_open_one() {
        use crate::editor::ClipAction;
        let s = Session::with_canvas(200, 100, 24);
        let (a, b) = s.with(|st| {
            let p = &mut st.editor.project;
            (p.new_clip("Rock", (80, 40), 12), p.new_clip("Tree", (50, 50), 24))
        });
        // nothing asked: nothing opens
        assert!(!s.open_library_export());
        // one clip checked: the page on it alone
        s.open_clip_library();
        s.library_long_press(a);
        assert!(s.library_action(ClipAction::Export));
        assert!(s.open_library_export());
        let page = s.export_page(true);
        assert_eq!(range_chosen(&page), 0);
        assert_eq!(boxes(&page, ExportControl::Width), ["80", "40"]);
        assert!(
            matches!(&row(&page, ExportControl::Name).unwrap().kind, ExportRowKind::Name { text } if text == "Rock")
        );
        assert!(!s.open_library_export());
        s.export_close();
        // two checked: the open scene's, every scene
        s.open_clip_library();
        s.library_long_press(a);
        s.library_long_press(b);
        assert!(s.library_action(ClipAction::Export));
        assert!(s.open_library_export());
        let page = s.export_page(true);
        assert_eq!(range_chosen(&page), 1);
        assert_eq!(boxes(&page, ExportControl::Width), ["200", "100"]);
        // the menu's Export afterwards opens on the open clip again
        s.export_close();
        s.export_open();
        assert_eq!(range_chosen(&s.export_page(true)), 1);
    }

    #[test]
    fn the_gif_tabs_preview_shows_the_frame_with_the_gifs_colours() {
        let s = session();
        s.with(|st| st.editor.project.scenes[0].background = tooncraft_engine::colour::Rgba::new(0.2, 0.5, 0.8, 1.0));
        s.set_export_tab(ExportTab::Video);
        let plain = s.export_preview(40, 20);
        s.set_export_tab(ExportTab::Gif);
        // at 16 bits the paper's colour is cut to 5, 6 and 5 bits; at 4 bits to 1, 2 and 1
        for (pos, depth) in [(1.0, 16), (3.0 / 15.0, 4)] {
            s.export_slider(ExportControl::BitDepth, pos);
            assert_eq!(s.with(|st| st.export_prefs.gif_bit_depth), depth);
            let gif = s.export_preview(40, 20);
            let opts = s.with(|st| st.export_prefs.gif_options());
            assert_eq!(gif.pixels, tooncraft_engine::export::gif::as_shown(&plain.pixels, 40, opts));
            assert!(gif.pixels.chunks(4).all(|p| p[3] == 255));
            if depth == 4 {
                assert_ne!(gif.pixels, plain.pixels);
            }
        }
    }

    #[test]
    fn the_librarys_project_export_writes_what_was_checked_and_what_it_needs() {
        use crate::editor::ClipAction;
        use tooncraft_engine::geom::Vec2;
        let s = Session::with_canvas(200, 100, 12);
        // Rock shows Pebble; Tree stands alone; a sound loose in the Library
        let (rock, tree) = s.with(|st| {
            let p = &mut st.editor.project;
            let (rock, pebble, tree) = (
                p.new_clip("Rock", (80, 40), 12),
                p.new_clip("Pebble", (10, 10), 12),
                p.new_clip("Tree", (50, 50), 12),
            );
            let mut d = p.new_drawing(1, 2);
            d.layers.push(p.new_symbol_layer("Pebble", pebble, Vec2::ZERO));
            p.symbols[0].clip.layers[0].drawings.push(d);
            let hum = p.new_id();
            p.sounds.push(tooncraft_engine::audio::Sound::new(
                hum,
                "Hum",
                tooncraft_engine::audio::SoundType::Wav,
                vec![0; 8],
            ));
            (rock, tree)
        });
        let counts = |page: &ExportPage| -> Vec<String> {
            [
                ExportControl::InfoScenes,
                ExportControl::InfoClips,
                ExportControl::InfoVideoClips,
                ExportControl::InfoAudioClips,
            ]
            .iter()
            .map(|c| match &row(page, *c).unwrap().kind {
                ExportRowKind::Value { text } => text.clone(),
                other => format!("{other:?}"),
            })
            .collect()
        };
        // the whole project: its name shown, its size, its scenes, clips and sounds counted
        s.export_open();
        s.set_export_tab(ExportTab::Project);
        let page = s.export_page(true);
        assert!(matches!(&row(&page, ExportControl::InfoName).unwrap().kind, ExportRowKind::Value { .. }));
        let size = row(&page, ExportControl::InfoSize).unwrap();
        assert!(matches!(&size.kind, ExportRowKind::Value { text } if text.ends_with(" KB")), "{size:?}");
        assert_eq!(counts(&page), ["1", "3", "0", "1"]);
        s.export_close();
        // Rock checked: the part is Rock with Pebble, its name typed, no size, no scene
        s.open_clip_library();
        s.library_long_press(rock);
        assert!(s.library_action(ClipAction::Export));
        assert!(s.open_library_export());
        let page = s.export_page(true);
        assert_eq!(row(&page, ExportControl::InfoName).unwrap().kind, ExportRowKind::Field { text: "Rock".into() });
        assert!(row(&page, ExportControl::InfoSize).is_none());
        assert_eq!(counts(&page), ["0", "2", "0", "0"]);
        s.export_text(ExportControl::InfoName, "Stones".into());
        assert_eq!(
            row(&s.export_page(true), ExportControl::InfoName).unwrap().kind,
            ExportRowKind::Field { text: "Stones".into() }
        );
        let dir = folder("part");
        s.export_start(dir.to_string_lossy().into_owned()).unwrap();
        s.export_step().unwrap();
        let r = s.export_finish().unwrap();
        assert_eq!(r.file_name, "Stones.tsproj");
        let opened = tooncraft_engine::projfile::read(&std::fs::read(&r.path).unwrap()).unwrap();
        let mut names: Vec<String> = opened.project.symbols.iter().map(|s| s.clip.name.clone()).collect();
        names.sort();
        assert_eq!((opened.project.name.as_str(), opened.project.scenes.len()), ("Stones", 0));
        assert_eq!(names, ["Pebble", "Rock"]);
        assert!(opened.project.sounds.is_empty());
        // opened, it gets an empty scene of its own
        let other = Session::with_canvas(64, 64, 24);
        assert!(other.open_project_file(std::fs::read(&r.path).unwrap()).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
        other.with(|st| {
            assert_eq!(st.editor.project.scenes.len(), 1);
            assert_eq!(st.editor.project.scenes[0].name, "Scene 1");
            assert_eq!(st.editor.project.scenes[0].fps, 12);
        });
        s.export_close();
        // the menu's Export: the whole project again; Tree checked with Rock: three clips
        s.export_open();
        s.set_export_tab(ExportTab::Project);
        assert!(row(&s.export_page(true), ExportControl::InfoSize).is_some());
        s.export_close();
        s.open_clip_library();
        s.library_long_press(rock);
        s.library_long_press(tree);
        assert!(s.library_action(ClipAction::Export));
        assert!(s.open_library_export());
        assert_eq!(counts(&s.export_page(true)), ["0", "3", "0", "0"]);
    }

    #[test]
    fn sizes_keep_their_aspect_and_frames_their_range() {
        let s = session();
        s.export_text(ExportControl::Width, "100".into());
        let page = s.export_page(true);
        let ExportRowKind::Boxes { boxes } = &row(&page, ExportControl::Width).unwrap().kind else { panic!() };
        assert_eq!((boxes[0].text.as_str(), boxes[1].text.as_str()), ("100", "50"));
        s.export_toggle(ExportControl::KeepAspect, false);
        s.export_text(ExportControl::Height, "75".into());
        assert_eq!(s.export_aspect(), 100.0 / 75.0);
        // frames stay within the range
        s.export_text(ExportControl::LastFrame, "40".into());
        s.export_text(ExportControl::FirstFrame, "9".into());
        let page = s.export_page(true);
        let ExportRowKind::Boxes { boxes } = &row(&page, ExportControl::FirstFrame).unwrap().kind else { panic!() };
        assert_eq!((boxes[0].text.as_str(), boxes[1].text.as_str()), ("1", "1"));
        s.export_slider(ExportControl::Fps, 1.0);
        assert!(matches!(&row(&s.export_page(true), ExportControl::Fps).unwrap().kind,
            ExportRowKind::Slider { text, .. } if text == "60"));
        // Reset brings the size back to the canvas's
        s.export_reset();
        assert_eq!(s.export_aspect(), 2.0);
    }

    #[test]
    fn choices_list_their_items_and_pick() {
        let s = session();
        let c = s.export_choices(ExportControl::ExportType);
        assert_eq!(c.items, vec!["Video", "GIF", "Image", "Image Sequence", "PSD", "Project"]);
        assert_eq!((c.icons.len(), c.chosen, c.back.as_str()), (6, Some(0), "Properties"));
        s.export_choose(ExportControl::ExportType, 3);
        assert_eq!(s.export_tab(), ExportTab::ImageSequence);
        let f = s.export_choices(ExportControl::FileType);
        assert_eq!(f.items, vec!["PNG", "JPEG", "TIFF", "BMP", "TGA"]);
        assert!(f.icons.is_empty());
        s.export_choose(ExportControl::FileType, 1);
        assert!(row(&s.export_page(true), ExportControl::Quality).unwrap().enabled);
    }

    #[test]
    fn the_layout_places_the_preview_beside_the_cards() {
        let l = export_layout(744.0, 1133.0, 16.0 / 9.0, true);
        assert!(l.compact);
        assert_eq!(l.types_w, 0.0);
        assert_eq!((l.column_x, l.top, l.preview_x, l.preview_w), (13.0, 81.0, 310.0, 420.0));
        assert_eq!((l.picture_x, l.picture_y, l.picture_w, l.picture_h), (328.0, 100.0, 384.0, 216.0));
        assert_eq!((l.frame_label_y, l.frame_slider_y), (340.0, 361.5));
        assert_eq!(l.preview_h, 379.5 - 81.0);
        assert_eq!((l.buttons_y, l.cancel_x, l.export_x, l.export_w), (1065.0, 310.0, 440.0, 290.0));
        assert!(!export_layout(1133.0, 744.0, 1.0, false).compact);
        // wide, a tab with file types: their column 262 to 337.5, the cards from 350, the preview
        // 647.5 to 1118.5 (measured); without: the cards from 263, no column
        let l = export_layout(1133.0, 744.0, 16.0 / 9.0, true);
        assert_eq!((l.types_x, l.types_x + l.types_w, l.column_x), (262.0, 337.5, 350.0));
        assert_eq!((l.types_top + TYPE_CHIP_INSET, l.types_top + TYPE_ROW - TYPE_CHIP_INSET), (81.5, 122.5));
        assert_eq!((l.preview_x, l.preview_x + l.preview_w), (647.0, 1119.0));
        let l = export_layout(1133.0, 744.0, 16.0 / 9.0, false);
        assert_eq!((l.types_w, l.column_x, l.preview_x), (0.0, 263.0, 560.0));
    }

    /// On an upright phone (500 units across) Export was 46 wide beside Cancel's 120: its label ran
    /// out of it on both sides.
    #[test]
    fn cancel_and_export_share_the_room_of_a_narrow_page() {
        let l = export_layout(500.0, 1111.0, 16.0 / 9.0, true);
        assert_eq!((l.cancel_x, l.cancel_w, l.export_x, l.export_w), (310.0, 83.0, 403.0, 83.0));
        for w in [444.0, 480.0, 500.0, 530.0, 572.0, 640.0, 744.0, 999.0] {
            let l = export_layout(w, 900.0, 16.0 / 9.0, true);
            assert!(l.cancel_w.min(l.export_w) >= if w < 500.0 { 45.0 } else { 80.0 }, "{w}: {l:?}");
            assert!(l.cancel_x + l.cancel_w < l.export_x, "{w}: {l:?}");
            assert_eq!(l.export_x + l.export_w, l.preview_x + l.preview_w, "{w}");
        }
        assert_eq!(export_layout(640.0, 900.0, 1.0, true).cancel_w, CANCEL_W);
    }

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tooncraft-export-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn files_jobs_make_their_files_step_by_step() {
        let s = session();
        s.set_export_tab(ExportTab::Gif);
        let dir = folder("gif");
        let info = s.export_start(dir.to_string_lossy().into_owned()).unwrap();
        assert_eq!((info.kind, info.steps, info.width, info.height), (ExportJobKind::Files, 1, 200, 100));
        let p = s.export_step().unwrap();
        assert_eq!((p.done, p.steps), (1, 1));
        let r = s.export_finish().unwrap();
        assert_eq!(r.file_name, "Unnamed.gif");
        let gif = std::fs::read(&r.path).unwrap();
        assert!(gif.starts_with(b"GIF89a") && gif.ends_with(&[0x3B]));
        // a sequence: a folder of numbered pictures
        s.set_export_tab(ExportTab::ImageSequence);
        let info = s.export_start(dir.to_string_lossy().into_owned()).unwrap();
        for _ in 0..info.steps {
            s.export_step().unwrap();
        }
        let r = s.export_finish().unwrap();
        assert!(r.folder);
        assert!(Path::new(&r.path).join("Unnamed_1.png").exists());
        let zip = dir.join("seq.zip");
        zip_folder(r.path.clone(), zip.to_string_lossy().into_owned()).unwrap();
        let bytes = std::fs::read(&zip).unwrap();
        let reader = tooncraft_engine::projfile::zip::ZipReader::new(&bytes).unwrap();
        assert!(reader.names().any(|n| n == "Unnamed/Unnamed_1.png"));
        // the project file
        s.set_export_tab(ExportTab::Project);
        s.export_start(dir.to_string_lossy().into_owned()).unwrap();
        s.export_step().unwrap();
        let r = s.export_finish().unwrap();
        assert!(tooncraft_engine::projfile::read(&std::fs::read(&r.path).unwrap()).is_ok());
        // called off: nothing left behind
        s.set_export_tab(ExportTab::Image);
        let r = s.export_start(dir.to_string_lossy().into_owned());
        assert!(r.is_ok());
        s.export_cancel();
        assert_eq!(s.export_step(), Err(ExportError::Nothing));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_export_that_failed_is_told_with_its_reason_and_only_a_cancel_as_one() {
        use crate::applog::notes::capture::captured;
        let s = session();
        let dir = folder("told");
        s.export_open();
        s.set_export_tab(ExportTab::Image);
        let ended = |end: &dyn Fn()| {
            s.export_start(dir.to_string_lossy().into_owned()).unwrap();
            let lines = captured(end).1;
            assert_eq!(s.export_step(), Err(ExportError::Nothing), "nothing goes on");
            lines
        };
        let lines = ended(&|| s.export_broke_off("no encoder"));
        assert!(lines.len() == 1 && lines[0].contains("export failed after") && lines[0].ends_with(": no encoder"));
        let lines = ended(&|| s.export_cancel());
        assert!(lines.len() == 1 && lines[0].contains("export cancelled"), "{lines:?}");
        // one that failed in here is told once, where it did
        s.export_start(dir.to_string_lossy().into_owned()).unwrap();
        let failed = || {
            let broken: Result<(), _> = Err(ExportError::Video { reason: "full".into() });
            let _ = s.export_failed("a step", broken);
            s.export_broke_off("full");
        };
        let lines = captured(failed).1;
        assert!(lines.len() == 1 && lines[0].contains("failed at a step"), "{lines:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_psd_is_one_frame_layered_and_a_psd_sequence_a_folder_of_them() {
        // a drawing held over two frames
        let s = Session::with_canvas(200, 100, 24);
        s.extend_drawing();
        s.export_open();
        s.set_export_tab(ExportTab::Psd);
        let dir = folder("psd");
        let info = s.export_start(dir.to_string_lossy().into_owned()).unwrap();
        assert_eq!((info.kind, info.steps, info.width, info.height), (ExportJobKind::Files, 1, 200, 100));
        s.export_step().unwrap();
        let r = s.export_finish().unwrap();
        assert_eq!((r.file_name.as_str(), r.mime.as_str(), r.folder), ("Unnamed.psd", PSD_MIME, false));
        let bytes = std::fs::read(&r.path).unwrap();
        // EXPORT_KEEP=<file> keeps the PSD, to check with other programs
        if let Some(keep) = std::env::var_os("EXPORT_KEEP") {
            std::fs::copy(&r.path, keep).unwrap();
        }
        // the canvas's size, RGB; the row's one layer named after it, then the paper
        assert_eq!(&bytes[..4], b"8BPS");
        assert_eq!((&bytes[14..18], &bytes[18..22]), (&100u32.to_be_bytes()[..], &200u32.to_be_bytes()[..]));
        for name in [&b"Layer 1"[..], b"Background"] {
            assert!(bytes.windows(name.len()).any(|w| w == name));
        }
        // a sequence of the two frames: a folder of PSDs numbered with one more digit than the count
        s.export_choose(ExportControl::PsdMode, 3);
        let info = s.export_start(dir.to_string_lossy().into_owned()).unwrap();
        assert_eq!(info.steps, 2);
        for _ in 0..info.steps {
            s.export_step().unwrap();
        }
        let r = s.export_finish().unwrap();
        assert!(r.folder);
        for n in ["Unnamed_01.psd", "Unnamed_02.psd"] {
            assert!(std::fs::read(Path::new(&r.path).join(n)).unwrap().starts_with(b"8BPS"));
        }
        // the frame animation and the video timeline: one file each, with their resources
        for (mode, resource) in [(1, 4000u16), (2, 1075)] {
            s.export_choose(ExportControl::PsdMode, mode);
            let info = s.export_start(dir.to_string_lossy().into_owned()).unwrap();
            assert_eq!(info.steps, 1);
            s.export_step().unwrap();
            let r = s.export_finish().unwrap();
            assert_eq!((r.file_name.as_str(), r.folder), ("Unnamed.psd", false));
            let bytes = std::fs::read(&r.path).unwrap();
            // EXPORT_KEEP_DIR=<folder> keeps them, to check with other programs
            if let Some(keep) = std::env::var_os("EXPORT_KEEP_DIR") {
                std::fs::copy(&r.path, Path::new(&keep).join(format!("mode{mode}.psd"))).unwrap();
            }
            let mut tag = b"8BIM".to_vec();
            tag.extend_from_slice(&resource.to_be_bytes());
            assert!(bytes.windows(6).any(|w| w == tag), "{resource}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn psd_sequences_number_their_files_with_one_more_digit_than_the_count() {
        assert_eq!(psd_sequence_name("Walk", 1, 24), "Walk_001.psd");
        assert_eq!(psd_sequence_name("Walk", 24, 24), "Walk_024.psd");
        assert_eq!(psd_sequence_name("Walk", 3, 9), "Walk_03.psd");
    }

    /// The Codec card's rows and its height, if it shows.
    fn codec_card(s: &Session) -> Option<(Vec<ExportControl>, f32)> {
        let page = s.export_page(true);
        let card = page.cards.iter().find(|c| c.title.as_deref() == Some("Codec"))?;
        Some((card.rows.iter().map(|r| r.control).collect(), card.height))
    }

    #[test]
    fn the_codec_card_follows_the_codecs_to_be_had() {
        use ExportControl::{Codec as Choice, IncludeTransparency as Switch};
        let s = session();
        // ours: ProRes 4444 alone; the Codec row shows all the same (greyed until the switch is on)
        assert_eq!(s.with(|st| st.export.codecs), AlphaCodecs { hevc: false, prores: true });
        assert_eq!(codec_card(&s), Some((vec![Switch, Choice], 132.0)));
        for (hevc, prores, card) in [
            (false, false, None),
            (true, false, Some((vec![Switch, Choice], 132.0))),
            (true, true, Some((vec![Switch, Choice], 132.0))),
        ] {
            s.with(|st| st.export.codecs = AlphaCodecs { hevc, prores });
            assert_eq!(codec_card(&s), card, "HEVC {hevc}, ProRes {prores}");
        }
    }

    #[test]
    fn include_transparency_works_in_a_quicktime_movie_and_turns_to_a_codec_keeping_it() {
        let s = session();
        s.with(|st| st.export.codecs = AlphaCodecs { hevc: true, prores: true });
        let rows = |s: &Session| {
            let page = s.export_page(true);
            let get = |c| row(&page, c).map(|r| (r.kind.clone(), r.enabled)).unwrap();
            (get(ExportControl::IncludeTransparency), get(ExportControl::Codec))
        };
        let toggle = |on| ExportRowKind::Toggle { on };
        let choice = |v: &str| ExportRowKind::Choice { value: v.into() };
        let kept = |s: &Session| s.with(|st| (st.editor.export.transparency, st.editor.export.codec));
        // MP4: the switch off and disabled, the codec H.264 and disabled
        assert_eq!(rows(&s), ((toggle(false), false), (choice("H.264"), false)));
        // MOV: the switch can be used, the codec only once it is on
        s.export_choose(ExportControl::FileType, 1);
        assert_eq!(rows(&s), ((toggle(false), true), (choice("H.264"), false)));
        // on: the kept H.264 becomes HEVC
        s.export_toggle(ExportControl::IncludeTransparency, true);
        assert_eq!(rows(&s), ((toggle(true), true), (choice("HEVC/H.265"), true)));
        assert_eq!(kept(&s), (true, 1));
        s.export_choose(ExportControl::Codec, 2);
        assert_eq!(rows(&s).1, (choice("ProRes 4444"), true));
        // off: H.264 shown, ProRes kept; on again it stays
        s.export_toggle(ExportControl::IncludeTransparency, false);
        assert_eq!(rows(&s), ((toggle(false), true), (choice("H.264"), false)));
        assert_eq!(kept(&s), (false, 2));
        s.export_toggle(ExportControl::IncludeTransparency, true);
        assert_eq!(kept(&s), (true, 2));
        // where ProRes isn't to be had, switching on makes it HEVC
        s.export_toggle(ExportControl::IncludeTransparency, false);
        s.with(|st| st.export.codecs = AlphaCodecs { hevc: true, prores: false });
        s.export_toggle(ExportControl::IncludeTransparency, true);
        assert_eq!(kept(&s), (true, 1));
        // back in an MP4 the switch shows off and can't be used, the project keeping it on (the
        // Codec row H.264, greyed)
        s.export_choose(ExportControl::FileType, 0);
        let page = s.export_page(true);
        let switch = row(&page, ExportControl::IncludeTransparency).unwrap();
        assert_eq!((&switch.kind, switch.enabled), (&toggle(false), false));
        assert!(!row(&page, ExportControl::Codec).unwrap().enabled);
        assert_eq!(kept(&s), (true, 1));
    }

    #[test]
    fn a_quicktime_movie_keeping_transparency_is_prores_made_here_with_its_alpha() {
        let s = session();
        s.with(|st| {
            let clip = &mut st.editor.project.scenes[0];
            clip.background_visible = false;
            clip.layers[0].drawings[0].layers[0].pixels.paste(20, 10, 40, 30, &[255, 0, 0, 255].repeat(1200));
        });
        s.export_choose(ExportControl::FileType, 1);
        s.export_toggle(ExportControl::IncludeTransparency, true);
        // ours keep HEVC as the reference does, and make ProRes 4444 for it
        assert_eq!(s.with(|st| st.editor.export.codec), 1);
        let dir = folder("prores");
        let info = s.export_start(dir.to_string_lossy().into_owned()).unwrap();
        assert_eq!(
            (info.kind, info.steps, info.width, info.height, info.audio),
            (ExportJobKind::Files, 1, 200, 100, false)
        );
        let p = s.export_step().unwrap();
        assert_eq!((p.done, p.steps), (1, 1));
        let r = s.export_finish().unwrap();
        assert_eq!((r.file_name.as_str(), r.mime.as_str()), ("Unnamed.mov", "video/quicktime"));
        let video = tooncraft_engine::export::movie::read_video(&std::fs::read(&r.path).unwrap()).unwrap();
        assert_eq!((&video.kind, video.width, video.height, video.depth), (b"ap4h", 200, 100, 32));
        assert_eq!(video.samples.len(), 1);
        // the first frame decoded back: clear round the drawing, the drawing red and opaque
        let first = tooncraft_engine::export::prores::decode(&video.samples[0].0).unwrap();
        let px = |x: usize, y: usize| &first.rgba[(y * 200 + x) * 4..(y * 200 + x) * 4 + 4];
        assert_eq!(px(5, 5)[3], 0);
        assert_eq!(px(150, 80)[3], 0);
        let red = px(40, 25);
        assert_eq!(red[3], 255);
        assert!(red[0] >= 253 && red[1] <= 2 && red[2] <= 2, "{red:?}");
        // the transparency switched off: H.264 through the system's encoder again
        s.export_toggle(ExportControl::IncludeTransparency, false);
        let info = s.export_start(dir.to_string_lossy().into_owned()).unwrap();
        assert_eq!(info.kind, ExportJobKind::Video);
        s.export_cancel();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_movie_takes_its_frames_back_from_the_encoder() {
        let s = session();
        let dir = folder("movie");
        let info = s.export_start(dir.to_string_lossy().into_owned()).unwrap();
        assert_eq!((info.kind, info.width, info.height, info.fps), (ExportJobKind::Video, 200, 100, 24));
        let yuv = s.export_video_frame(0, false).unwrap();
        assert_eq!(yuv.len(), 200 * 100 * 3 / 2);
        // the paper (white) in the video range
        assert_eq!(yuv[0], 235);
        s.export_video_config(vec![0, 0, 0, 1, 0x67, 0x64, 0, 0x1F, 0, 0, 0, 1, 0x68, 0xEE]);
        let p = s.export_video_sample(vec![0, 0, 0, 1, 0x65, 1, 2, 3], 0, true).unwrap();
        assert_eq!((p.done, p.steps), (1, 1));
        let r = s.export_finish().unwrap();
        assert_eq!((r.file_name.as_str(), r.mime.as_str()), ("Unnamed.mp4", "video/mp4"));
        let track = tooncraft_engine::export::movie::read_track(&std::fs::read(&r.path).unwrap()).unwrap();
        assert_eq!((track.width, track.height, track.samples.len()), (200, 100, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
