//! What the interfaces ask of the brush library, the brush editor, the textures sheet and the
//! scratch pad, and the sizes they draw them at.

use std::path::PathBuf;

use tooncraft_engine::brush::BrushMode;
use tooncraft_engine::brush::{pack, textures};

use crate::brush_editor::{ChoiceGroup, Control, EditorCard, EditorTab, TextureKind};
use crate::brushes::BrushLibrary;
use crate::icons::Icon;
use crate::{Phase, Session, State, Thumbnail};

/// A collection as the library's left column lists it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CollectionView {
    pub name: String,
    pub icon: Icon,
}

/// A brush as the library's right column lists it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BrushView {
    pub name: String,
    /// Changes whenever the brush does (its preview is drawn again).
    pub version: u64,
    /// A vector brush shows a badge.
    pub vector_shape: bool,
    pub vector_stroke: bool,
}

/// The brush library popover for the tool in hand.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BrushLibraryView {
    pub collections: Vec<CollectionView>,
    /// The collection shown, and its brushes.
    pub shown: u32,
    pub brushes: Vec<BrushView>,
    /// The tool's brush, when it is in the shown collection.
    pub selected: Option<u32>,
}

/// The brush editor, while it is open.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BrushEditorView {
    pub tabs: Vec<EditorTab>,
    pub tab: EditorTab,
    /// With the dual brush on, whether the second brush is shown.
    pub dual: Option<bool>,
    pub name: String,
    /// The list a picker row opened, with its groups and the chosen item.
    pub picker: Option<Control>,
    pub picker_groups: Vec<ChoiceGroup>,
    pub picker_chosen: Option<u32>,
    /// The textures sheet, when open.
    pub textures: Option<TextureKind>,
    /// Changes whenever the scratch pad's picture does.
    pub scratch_version: u64,
}

/// The rows of the library's "+" menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LibraryAdd {
    NewBrush,
    NewCollection,
    Import,
}

/// What a brush's menu offers (a long press on it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum BrushAction {
    Edit,
    Rename,
    Share,
    Duplicate,
    Reset,
    Delete,
}

/// What a collection's menu offers (a long press on it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum CollectionAction {
    Rename,
    Share,
    Duplicate,
    Delete,
}

/// A file to share: its name and contents.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SharedFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// An alert asking before something can't be undone: its title, message and the button that
/// goes ahead.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Confirm {
    pub title: String,
    pub message: String,
    pub confirm: String,
}

/// Why a brush file couldn't be taken in (its message what the interfaces say).
#[derive(Debug, PartialEq, Eq, uniffi::Error)]
#[uniffi(flat_error)]
pub enum BrushImportError {
    /// No brush could be read from it.
    NoBrushes,
    /// A brush file of an old kind that can't be read.
    OldFormat,
    /// A picture a plugin's brush engine reads QR codes of brushes in, none of which it could read.
    NoCodes,
}

impl std::fmt::Display for BrushImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BrushImportError::NoBrushes => write!(f, "no brushes could be read from it"),
            BrushImportError::OldFormat => write!(f, "it is a brush file of an old kind that can't be read"),
            BrushImportError::NoCodes => write!(f, "no brush QR codes could be read in this picture"),
        }
    }
}

/// The folder of the brush folder holding imported pictures, and its list of them.
const TEXTURES: &str = "Textures";
const TEXTURE_LIST: &str = "textures.json";

/// The words of the alert before the textures sheet's Delete.
pub const DELETE_TEXTURES_TITLE: &str = "Delete the Selected Textures?";
pub const DELETE_TEXTURES_MESSAGE: &str =
    "They will be removed from the library for good. Brushes using them will draw with a plain one.";

/// Takes pictures `ids` out of the brush folder `dir`: their files and their lines in its list.
fn drop_textures(dir: &std::path::Path, ids: &[String]) -> std::io::Result<()> {
    crate::held::shared(dir, || drop_textures_held(dir, ids))
}

fn drop_textures_held(dir: &std::path::Path, ids: &[String]) -> std::io::Result<()> {
    let folder = dir.join(TEXTURES);
    let list_path = folder.join(TEXTURE_LIST);
    let Some(list) = std::fs::read(&list_path)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v.get("textures").and_then(|t| t.as_array()).cloned())
    else {
        return Ok(());
    };
    let (gone, kept): (Vec<serde_json::Value>, Vec<serde_json::Value>) = list
        .into_iter()
        .partition(|e| e.get("id").and_then(|v| v.as_str()).is_some_and(|id| ids.iter().any(|i| i == id)));
    let bytes =
        serde_json::to_vec_pretty(&serde_json::json!({"v": 1, "textures": kept})).map_err(std::io::Error::other)?;
    crate::write_whole(&list_path, &bytes)?;
    for e in gone {
        // only a plain file name in the folder
        let file = e.get("file").and_then(|v| v.as_str());
        if let Some(file) = file.filter(|f| !f.contains(['/', '\\']) && !f.starts_with('.')) {
            let _ = std::fs::remove_file(folder.join(file));
        }
    }
    Ok(())
}

/// Takes in the pictures kept in the brush folder `dir` (before its brushes, which name them),
/// each at the size it was kept.
fn load_textures(dir: &std::path::Path) {
    let folder = dir.join(TEXTURES);
    let Some(list) = std::fs::read(folder.join(TEXTURE_LIST))
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v.get("textures").and_then(|t| t.as_array()).cloned())
    else {
        return;
    };
    for t in list {
        let (Some(id), Some(file)) = (t.get("id").and_then(|v| v.as_str()), t.get("file").and_then(|v| v.as_str()))
        else {
            continue;
        };
        let name = t.get("name").and_then(|v| v.as_str()).unwrap_or_default();
        let kind = if t.get("kind").and_then(|v| v.as_str()) == Some("grain") {
            textures::TextureKind::Grain
        } else {
            textures::TextureKind::Shape
        };
        let Some((w, h, grey)) = std::fs::read(folder.join(file)).ok().and_then(|b| pack::grey_picture(&b)) else {
            log::warn!("an imported picture can't be read: {file}");
            continue;
        };
        textures::import_picture(id, name, kind, w, h, grey);
    }
}

/// Takes in the pictures a file carried (those we don't have yet: one already there under the
/// same id is kept as it is) and keeps them in the brush folder `dir`, each a grey picture file
/// at its own size, and the list of them.
fn take_in_textures(dir: Option<&std::path::Path>, pictures: &[pack::PackTexture]) {
    let new: Vec<&pack::PackTexture> = pictures.iter().filter(|t| textures::find(&t.id).is_none()).collect();
    for t in &new {
        textures::import_picture(&t.id, &t.name, t.kind, t.width, t.height, t.grey.clone());
    }
    if let Some(dir) = dir
        && !new.is_empty()
        && let Err(e) = keep_textures(dir, &new)
    {
        log::warn!("keeping imported pictures in {}: {e}", dir.display());
    }
}

fn keep_textures(dir: &std::path::Path, pictures: &[&pack::PackTexture]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    crate::held::shared(dir, || keep_textures_held(dir, pictures))
}

fn keep_textures_held(dir: &std::path::Path, pictures: &[&pack::PackTexture]) -> std::io::Result<()> {
    let folder = dir.join(TEXTURES);
    std::fs::create_dir_all(&folder)?;
    let list_path = folder.join(TEXTURE_LIST);
    let mut list: Vec<serde_json::Value> = std::fs::read(&list_path)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v.get("textures").and_then(|t| t.as_array()).cloned())
        .unwrap_or_default();
    for t in pictures {
        let file: String =
            t.id.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
        let file = format!("{file}.png");
        let (w, h) = (u32::try_from(t.width).unwrap_or(0), u32::try_from(t.height).unwrap_or(0));
        let png = tooncraft_engine::projfile::png::encode_grey(w, h, &t.grey)
            .ok_or_else(|| std::io::Error::other("a picture couldn't be packed"))?;
        crate::write_whole(&folder.join(&file), &png)?;
        list.retain(|e| e.get("id").and_then(|v| v.as_str()) != Some(t.id.as_str()));
        let kind = if t.kind == textures::TextureKind::Grain { "grain" } else { "shape" };
        list.push(serde_json::json!({"id": t.id, "name": t.name, "kind": kind, "file": file}));
    }
    let bytes =
        serde_json::to_vec_pretty(&serde_json::json!({"v": 1, "textures": list})).map_err(std::io::Error::other)?;
    crate::write_whole(&list_path, &bytes)
}

#[uniffi::export]
pub fn library_add_actions() -> Vec<LibraryAdd> {
    vec![LibraryAdd::NewBrush, LibraryAdd::NewCollection, LibraryAdd::Import]
}

#[uniffi::export]
pub fn library_add_label(action: LibraryAdd) -> String {
    match action {
        LibraryAdd::NewBrush => "New Brush",
        LibraryAdd::NewCollection => "New Collection",
        LibraryAdd::Import => "Import",
    }
    .to_owned()
}

#[uniffi::export]
pub fn library_add_icon(action: LibraryAdd) -> Icon {
    match action {
        LibraryAdd::NewBrush => Icon::Brush,
        LibraryAdd::NewCollection => Icon::ActionGroup,
        LibraryAdd::Import => Icon::ActionImport,
    }
}

#[uniffi::export]
pub fn brush_action_label(action: BrushAction) -> String {
    match action {
        BrushAction::Edit => "Edit",
        BrushAction::Rename => "Rename",
        BrushAction::Share => "Share",
        BrushAction::Duplicate => "Duplicate",
        BrushAction::Reset => "Reset",
        BrushAction::Delete => "Delete",
    }
    .to_owned()
}

#[uniffi::export]
pub fn brush_action_icon(action: BrushAction) -> Icon {
    match action {
        BrushAction::Edit => Icon::TabGeneral,
        BrushAction::Rename => Icon::ActionRename,
        BrushAction::Share => Icon::ActionShare,
        BrushAction::Duplicate => Icon::ActionDuplicate,
        BrushAction::Reset => Icon::Undo,
        BrushAction::Delete => Icon::Trash,
    }
}

#[uniffi::export]
pub fn collection_action_label(action: CollectionAction) -> String {
    match action {
        CollectionAction::Rename => "Rename",
        CollectionAction::Share => "Share",
        CollectionAction::Duplicate => "Duplicate",
        CollectionAction::Delete => "Delete",
    }
    .to_owned()
}

#[uniffi::export]
pub fn collection_action_icon(action: CollectionAction) -> Icon {
    match action {
        CollectionAction::Rename => Icon::ActionRename,
        CollectionAction::Share => Icon::ActionShare,
        CollectionAction::Duplicate => Icon::ActionDuplicate,
        CollectionAction::Delete => Icon::Trash,
    }
}

/// A file name from a brush's or collection's name, with `ext`.
fn share_name(name: &str, fallback: &str, ext: &str) -> String {
    let safe: String =
        name.trim().chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
    format!("{}.{ext}", if safe.is_empty() { fallback } else { &safe })
}

/// A shape or grain picture the textures sheet lists.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TextureInfo {
    pub id: String,
    pub name: String,
}

/// What the textures sheet's "+" took in: how many pictures, and a line for each file it couldn't.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TextureImport {
    pub taken: u32,
    pub failed: Vec<String>,
}

/// The textures sheet's "+" menu: Import from Photos, Import from Files (pictures alone).
#[uniffi::export]
pub fn texture_add_menu() -> Vec<crate::clips_api::ClipAddItem> {
    vec![crate::clips_api::ClipAddItem::ImportPhotos, crate::clips_api::ClipAddItem::ImportFiles]
}

/// The pictures' endings the sheet's pickers offer.
#[uniffi::export]
pub fn texture_import_endings() -> Vec<String> {
    crate::library_import::PICTURE_ENDINGS.iter().map(|s| (*s).to_owned()).collect()
}

/// A picture file read for the textures sheet: its first frame made grey (see
/// [`textures::picture_grey`]); why not, when it can't be.
fn texture_of(bytes: &[u8]) -> Result<(usize, usize, Vec<u8>), String> {
    let format = image::guess_format(bytes).map_err(|_| "it isn't a picture".to_owned())?;
    let reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let (w, h) = reader.into_dimensions().map_err(|e| e.to_string())?;
    if w > 16_384 || h > 16_384 {
        return Err(format!("it is too large ({w} x {h})"));
    }
    let picture = image::load_from_memory_with_format(bytes, format).map_err(|e| e.to_string())?;
    let colour = picture.color();
    let kind = match (colour.has_color(), colour.has_alpha()) {
        (true, true) => textures::PictureKind::ColourAlpha,
        (true, false) => textures::PictureKind::Colour,
        (false, true) => textures::PictureKind::GreyAlpha,
        (false, false) => textures::PictureKind::Grey,
    };
    let rgba = picture.to_rgba8();
    let (w, h) = rgba.dimensions();
    textures::picture_grey(w as usize, h as usize, rgba.as_raw(), kind).ok_or_else(|| "it holds no picture".to_owned())
}

/// The library popover's, the editor's and the textures sheet's sizes (interface units, from
/// the screen's top below any status bar).
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct BrushSizes {
    // the library popover
    pub library_width: f32,
    /// Below the top bar, and above the screen's bottom.
    pub library_top_gap: f32,
    pub library_bottom_gap: f32,
    pub library_header: f32,
    pub library_title_x: f32,
    pub library_title_size: f32,
    pub library_add_x: f32,
    /// The arrow toward the tool: how far it reaches out and half its height.
    pub library_arrow_depth: f32,
    pub library_arrow_half: f32,
    pub collection_width: f32,
    pub collection_row: f32,
    pub collection_icon_x: f32,
    pub collection_name_x: f32,
    pub collection_name_size: f32,
    pub brush_cell_x: f32,
    pub brush_cell_width: f32,
    pub brush_cell_height: f32,
    pub brush_name_x: f32,
    pub brush_name_y: f32,
    pub brush_name_size: f32,
    pub edit_button_height: f32,
    pub edit_button_inset: f32,
    pub edit_button_size: f32,
    // the editor
    pub editor_header: f32,
    pub editor_title_x: f32,
    pub editor_title_size: f32,
    pub editor_button_width: f32,
    pub editor_button_height: f32,
    pub editor_button_y: f32,
    pub done_x: f32,
    pub cancel_x: f32,
    pub clear_x: f32,
    pub editor_button_size: f32,
    pub tab_rail: f32,
    pub tab_row: f32,
    pub tab_chip_x: f32,
    pub tab_chip_width: f32,
    pub tab_label_size: f32,
    pub content_top: f32,
    pub options_x: f32,
    pub options_width: f32,
    pub card_x: f32,
    pub card_width: f32,
    pub card_inset: f32,
    pub card_radius: f32,
    pub card_gap: f32,
    pub card_pad: f32,
    pub card_title: f32,
    pub label_size: f32,
    pub value_size: f32,
    pub choice_size: f32,
    pub title_size: f32,
    pub texture_preview: f32,
    pub pad_x: f32,
    /// The pad's own size and strength sliders and colour disc in the header.
    pub pad_size_x: f32,
    pub pad_strength_x: f32,
    pub pad_slider_width: f32,
    pub pad_colour_x: f32,
    pub picker_row: f32,
    pub picker_label_size: f32,
    pub picker_back_size: f32,
    /// A pushed list's item: its name this far in from the list's left; an item with a picture
    /// has it first in a square as tall as a row (`picker_icon_box`), the icon's 50-unit box
    /// drawn `picker_icon` wide in its middle (its glyph, the box's middle 30 units, about the
    /// 30-point picture the row leaves for it), and its name `picker_icon_gap` after the square.
    pub picker_inset: f32,
    pub picker_icon_box: f32,
    pub picker_icon: f32,
    pub picker_icon_gap: f32,
    // the textures sheet
    pub sheet_top: f32,
    pub sheet_radius: f32,
    pub sheet_title_size: f32,
    pub sheet_segments_x: f32,
    pub sheet_segments_width: f32,
    pub sheet_search_y: f32,
    pub sheet_grid_y: f32,
    pub sheet_cell_x: f32,
    pub sheet_cell_pitch: f32,
    pub sheet_row_pitch: f32,
    pub sheet_preview: f32,
    pub sheet_name_size: f32,
    /// Select mode: the check circle's middle above a preview's bottom, a selected preview's
    /// border, and the bar along the sheet's bottom (Delete at its right end).
    pub sheet_check_above: f32,
    pub sheet_selected_border: f32,
    pub sheet_bar: f32,
    // the library's menus ("+" and the long presses)
    pub menu_width: f32,
    pub menu_row: f32,
    pub menu_pad: f32,
    pub menu_icon: f32,
    pub menu_icon_x: f32,
    pub menu_label_x: f32,
    pub menu_label_size: f32,
    pub menu_arrow: f32,
}

pub const SIZES: BrushSizes = BrushSizes {
    library_width: 405.0,
    library_top_gap: 9.5,
    library_bottom_gap: 50.5,
    library_header: 50.0,
    library_title_x: 15.5,
    library_title_size: 20.5,
    library_add_x: 355.0,
    library_arrow_depth: 12.5,
    library_arrow_half: 12.0,
    collection_width: 149.0,
    collection_row: 40.0,
    collection_icon_x: 9.0,
    collection_name_x: 50.0,
    collection_name_size: 14.0,
    brush_cell_x: 150.0,
    brush_cell_width: 250.0,
    brush_cell_height: 80.0,
    brush_name_x: 9.0,
    brush_name_y: 67.0,
    brush_name_size: 13.0,
    edit_button_height: 50.0,
    edit_button_inset: 7.0,
    edit_button_size: 20.0,
    editor_header: 50.0,
    editor_title_x: 14.0,
    editor_title_size: 18.0,
    editor_button_width: 101.0,
    editor_button_height: 32.0,
    editor_button_y: 9.0,
    done_x: 78.0,
    cancel_x: 190.5,
    clear_x: 303.0,
    editor_button_size: 16.0,
    tab_rail: 66.0,
    tab_row: 50.0,
    tab_chip_x: 5.0,
    tab_chip_width: 56.0,
    tab_label_size: 11.5,
    content_top: 14.5,
    options_x: 66.0,
    options_width: 350.0,
    card_x: 73.0,
    card_width: 335.5,
    card_inset: 11.0,
    card_radius: 8.5,
    card_gap: crate::brush_editor::CARD_GAP,
    card_pad: crate::brush_editor::CARD_PAD,
    card_title: crate::brush_editor::CARD_TITLE,
    label_size: 14.0,
    value_size: 14.0,
    choice_size: 16.5,
    title_size: 15.5,
    texture_preview: 304.0,
    pad_x: 416.0,
    pad_size_x: 461.0,
    pad_strength_x: 571.0,
    pad_slider_width: 104.0,
    pad_colour_x: 704.0,
    picker_row: 43.0,
    picker_label_size: 16.0,
    picker_back_size: 17.0,
    picker_inset: 16.0,
    picker_icon_box: 44.0,
    picker_icon: 44.0,
    picker_icon_gap: 6.0,
    sheet_top: 54.0,
    sheet_radius: 9.5,
    sheet_title_size: 33.0,
    sheet_segments_x: 200.5,
    sheet_segments_width: 343.0,
    sheet_search_y: 102.0,
    sheet_grid_y: 172.5,
    sheet_cell_x: 41.5,
    sheet_cell_pitch: 257.0,
    sheet_row_pitch: 240.0,
    sheet_preview: 147.0,
    sheet_name_size: 20.0,
    sheet_check_above: 11.0,
    sheet_selected_border: 4.0,
    sheet_bar: 50.0,
    menu_width: 220.0,
    menu_row: 38.0,
    menu_pad: 8.0,
    menu_icon: 44.0,
    menu_icon_x: 27.0,
    menu_label_x: 53.0,
    menu_label_size: 16.5,
    menu_arrow: 12.0,
};

#[uniffi::export]
pub fn brush_sizes() -> BrushSizes {
    SIZES
}

/// At this width and over, the brush editor lists its tabs in a sidebar (an icon and its label on
/// each row, the title on one line), the rest of the page moved right past it; below it, a rail
/// of icons over small labels (the measured portrait page).
pub const EDITOR_WIDE_FROM: f32 = 1000.0;
/// The sidebar: its width, each chip's left and width, each row's icon middle and label left, the
/// labels' size; the title's size (bold, one line) and middle. Measured on the landscape page:
/// the sidebar 227 wide, its chips 5 to 214.5, icons' middles 26.75 and labels from 50, capitals
/// 12 high (17), the title's 16.5 high (23.5) on a middle of 32.
pub const EDITOR_SIDEBAR: f32 = 227.0;
pub const EDITOR_SIDEBAR_CHIP_X: f32 = 5.0;
pub const EDITOR_SIDEBAR_CHIP_W: f32 = 209.5;
pub const EDITOR_SIDEBAR_ICON_X: f32 = 27.0;
pub const EDITOR_SIDEBAR_LABEL_X: f32 = 50.0;
pub const EDITOR_SIDEBAR_LABEL: f32 = 17.0;
pub const EDITOR_WIDE_TITLE: f32 = 23.5;
pub const EDITOR_WIDE_TITLE_Y: f32 = 32.0;
/// The pad's sliders and colour disc keep their distance from the screen's right edge, as
/// measured on the 744-wide page (and 1133-wide: the strength slider 172.5 from it).
pub const EDITOR_MEASURED_WIDTH: f32 = 744.0;
/// Below this width the pad has no room beside the settings: the header goes across the top, the
/// pad's sliders and colour disc on a strip of their own under it, the pad under them across the
/// screen, and the settings (the rail and its cards, as wide as is left) fill the lower half.
pub const EDITOR_NARROW_BELOW: f32 = 736.0;
/// The narrow page's strip with the pad's sliders: its height, and its sliders' left.
pub const EDITOR_NARROW_STRIP: f32 = 50.0;
pub const EDITOR_NARROW_SIDE: f32 = 14.0;
/// The narrow page's pad is this tall at the least, taking from the settings' half on a short
/// screen, while the settings keep this much.
pub const EDITOR_LEAST_PAD: f32 = 160.0;
pub const EDITOR_LEAST_SETTINGS: f32 = 200.0;

/// The brush editor laid out for a screen `width` × `height`: the rail or the sidebar, the title,
/// the header's buttons, the pad with its sliders and colour disc (from the right edge), and the
/// settings: beside the pad, or (on a narrow screen) under it.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct BrushEditorLayout {
    pub wide: bool,
    /// The settings under the pad (below [`EDITOR_NARROW_BELOW`]).
    pub narrow: bool,
    pub tab_rail: f32,
    pub tab_chip_x: f32,
    pub tab_chip_width: f32,
    /// A tab's icon middle and (on the sidebar) label left, and the labels' size.
    pub tab_icon_x: f32,
    pub tab_label_x: f32,
    pub tab_label_size: f32,
    pub title_size: f32,
    pub title_one_line: bool,
    pub title_y: f32,
    /// The header's buttons.
    pub done_x: f32,
    pub cancel_x: f32,
    pub clear_x: f32,
    pub button_width: f32,
    /// The pad's sliders and colour disc: their middle, their lefts and the sliders' width.
    pub sliders_y: f32,
    pub pad_size_x: f32,
    pub pad_strength_x: f32,
    pub pad_slider_width: f32,
    pub pad_colour_x: f32,
    pub pad_x: f32,
    pub pad_y: f32,
    pub pad_width: f32,
    pub pad_height: f32,
    /// The top of the rail's and the cards' columns (both reach the screen's bottom), and of a
    /// pushed list with its back button.
    pub settings_top: f32,
    pub picker_top: f32,
    pub options_x: f32,
    pub options_width: f32,
    pub card_x: f32,
    pub card_width: f32,
}

#[uniffi::export]
pub fn brush_editor_layout(width: f32, height: f32) -> BrushEditorLayout {
    let width = if width.is_finite() { width } else { EDITOR_MEASURED_WIDTH };
    let height = if height.is_finite() { height } else { crate::interface_size::DESIGN_LONG };
    let wide = width >= EDITOR_WIDE_FROM;
    let right = width - EDITOR_MEASURED_WIDTH;
    let z = SIZES;
    let mut l = BrushEditorLayout {
        wide,
        narrow: false,
        tab_rail: z.tab_rail,
        tab_chip_x: z.tab_chip_x,
        tab_chip_width: z.tab_chip_width,
        tab_icon_x: z.tab_rail / 2.0,
        tab_label_x: 0.0,
        tab_label_size: z.tab_label_size,
        title_size: z.editor_title_size,
        title_one_line: false,
        title_y: z.editor_header / 2.0,
        done_x: z.done_x,
        cancel_x: z.cancel_x,
        clear_x: z.clear_x,
        button_width: z.editor_button_width,
        sliders_y: z.editor_header / 2.0,
        pad_size_x: z.pad_size_x + right,
        pad_strength_x: z.pad_strength_x + right,
        pad_slider_width: z.pad_slider_width,
        pad_colour_x: z.pad_colour_x + right,
        pad_x: z.pad_x,
        pad_y: z.editor_header,
        pad_width: (width - z.pad_x).max(0.0),
        pad_height: (height - z.editor_header).max(0.0),
        settings_top: z.editor_header,
        picker_top: 0.0,
        options_x: z.options_x,
        options_width: z.options_width,
        card_x: z.card_x,
        card_width: z.card_width,
    };
    if wide {
        l.tab_rail = EDITOR_SIDEBAR;
        l.tab_chip_x = EDITOR_SIDEBAR_CHIP_X;
        l.tab_chip_width = EDITOR_SIDEBAR_CHIP_W;
        l.tab_icon_x = EDITOR_SIDEBAR_ICON_X;
        l.tab_label_x = EDITOR_SIDEBAR_LABEL_X;
        l.tab_label_size = EDITOR_SIDEBAR_LABEL;
        l.title_size = EDITOR_WIDE_TITLE;
        l.title_one_line = true;
        l.title_y = EDITOR_WIDE_TITLE_Y;
        // the cards from the sidebar's edge (measured), all the page past it moved as far
        let shift = EDITOR_SIDEBAR - z.card_x;
        for x in [&mut l.done_x, &mut l.cancel_x, &mut l.clear_x, &mut l.pad_x, &mut l.options_x, &mut l.card_x] {
            *x += shift;
        }
        l.pad_width = (width - l.pad_x).max(0.0);
    } else if width < EDITOR_NARROW_BELOW {
        l.narrow = true;
        // the buttons as measured where they fit, else as wide as the room lets them
        let gap = z.cancel_x - z.done_x - z.editor_button_width;
        let room = (width - z.done_x - EDITOR_NARROW_SIDE - 2.0 * gap) / 3.0;
        l.button_width = room.clamp(1.0, z.editor_button_width);
        l.cancel_x = l.done_x + l.button_width + gap;
        l.clear_x = l.cancel_x + l.button_width + gap;
        // the sliders on their strip: the gaps between them and the disc as measured, each as wide
        // as the room lets it, at the most the editor's own bar's
        l.sliders_y = z.editor_header + EDITOR_NARROW_STRIP / 2.0;
        let between = z.pad_strength_x - z.pad_size_x - z.pad_slider_width;
        let disc = z.pad_colour_x - z.pad_strength_x - z.pad_slider_width;
        l.pad_slider_width =
            ((l.pad_colour_x - disc - between - EDITOR_NARROW_SIDE) / 2.0).clamp(1.0, crate::chrome::SLIDER_WIDE);
        l.pad_strength_x = l.pad_colour_x - disc - l.pad_slider_width;
        l.pad_size_x = l.pad_strength_x - between - l.pad_slider_width;
        l.pad_x = 0.0;
        l.pad_y = z.editor_header + EDITOR_NARROW_STRIP;
        l.pad_width = width.max(0.0);
        let half = (height / 2.0).round();
        l.settings_top = half.max((l.pad_y + EDITOR_LEAST_PAD).min(height - EDITOR_LEAST_SETTINGS)).max(l.pad_y);
        l.pad_height = l.settings_top - l.pad_y;
        l.picker_top = l.settings_top;
        l.options_width = (width - l.options_x).max(1.0);
        l.card_width = (width - l.card_x - (z.pad_x - z.card_x - z.card_width)).max(1.0);
    }
    l
}

/// The rail's rows: the tabs, and with the dual brush on (`dual`) its two brushes under its tab.
fn rail_rows(tabs: usize, dual: bool) -> u32 {
    tabs as u32 + if dual { 2 } else { 0 }
}

/// How tall the brush editor's rail (or sidebar) of `tabs` tabs is, its two brushes' rows with the
/// dual brush on (`dual`) counted: past the room under [`BrushEditorLayout::settings_top`] and
/// `content_top` it scrolls.
#[uniffi::export]
pub fn brush_editor_rail_height(tabs: u32, dual: bool) -> f32 {
    rail_rows(tabs as usize, dual) as f32 * SIZES.tab_row
}

/// The rail's scroll that shows the chosen tab whole, `visible` of it shown, moving from `scroll`
/// as little as it can: with the dual brush's tab chosen and it on, its two brushes too.
#[uniffi::export]
pub fn brush_editor_rail_reveal(
    tabs: Vec<crate::EditorTab>,
    tab: crate::EditorTab,
    dual: bool,
    visible: f32,
    scroll: f32,
) -> f32 {
    use crate::EditorTab::DualBrush;
    let count = rail_rows(tabs.len(), dual);
    let place = |t| tabs.iter().position(|x| *x == t).unwrap_or(0);
    let below = dual && place(tab) > place(DualBrush);
    let row = place(tab) as u32 + if below { 2 } else { 0 };
    let scroll =
        if dual && tab == DualBrush { column_reveal(count, SIZES.tab_row, visible, scroll, row + 2) } else { scroll };
    column_reveal(count, SIZES.tab_row, visible, scroll, row)
}

/// The textures sheet's grid: how many pictures a row holds and how far apart they are.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct TextureGrid {
    pub columns: u32,
    pub pitch: f32,
}

/// The least a texture's picture keeps from the next one.
pub const TEXTURE_LEAST_GAP: f32 = 14.0;

/// The textures sheet's grid on a sheet `width` across: three a row as measured where they fit,
/// else three nearer each other, else two, else one, none past the sheet's right side.
#[uniffi::export]
pub fn texture_grid(width: f32) -> TextureGrid {
    let z = SIZES;
    let width = if width.is_finite() { width } else { EDITOR_MEASURED_WIDTH };
    let room = width - 2.0 * z.sheet_cell_x - z.sheet_preview;
    for columns in [3u32, 2] {
        let pitch = (room / (columns - 1) as f32).min(z.sheet_cell_pitch);
        if pitch >= z.sheet_preview + TEXTURE_LEAST_GAP {
            return TextureGrid { columns, pitch };
        }
    }
    TextureGrid { columns: 1, pitch: z.sheet_cell_pitch }
}

/// The library's brush column scrolled to `wanted` (points from its top: a drag, the wheel, a
/// glide), kept within its `count` cells shown `visible` points tall.
#[uniffi::export]
pub fn brush_list_scroll(count: u32, visible: f32, wanted: f32) -> f32 {
    column_scroll(count, SIZES.brush_cell_height, visible, wanted)
}

/// The brush column's scroll that shows cell `index` whole, moving from `scroll` as little as it
/// can (a column opened on the brush the tool holds, far down a long collection).
#[uniffi::export]
pub fn brush_list_reveal(count: u32, visible: f32, scroll: f32, index: u32) -> f32 {
    column_reveal(count, SIZES.brush_cell_height, visible, scroll, index)
}

/// As [`brush_list_scroll`], the library's collections column (as tall as the brush column beside
/// it: both end above Edit Brush).
#[uniffi::export]
pub fn collection_list_scroll(count: u32, visible: f32, wanted: f32) -> f32 {
    column_scroll(count, SIZES.collection_row, visible, wanted)
}

/// As [`brush_list_reveal`], the collections column showing row `index` whole (the collection
/// shown as the library opens, one just made at its top or taken in at its end).
#[uniffi::export]
pub fn collection_list_reveal(count: u32, visible: f32, scroll: f32, index: u32) -> f32 {
    column_reveal(count, SIZES.collection_row, visible, scroll, index)
}

/// A column of `count` rows `row` tall, `visible` of it shown, scrolled to `wanted` as far as it goes.
fn column_scroll(count: u32, row: f32, visible: f32, wanted: f32) -> f32 {
    let most = (count as f32 * row - visible.max(0.0)).max(0.0);
    if wanted.is_finite() { wanted.clamp(0.0, most) } else { 0.0 }
}

/// Such a column's scroll that shows row `index` whole, moving from `scroll` as little as it can.
fn column_reveal(count: u32, row: f32, visible: f32, scroll: f32, index: u32) -> f32 {
    let (top, bottom) = (index as f32 * row, (index as f32 + 1.0) * row);
    let at = if !scroll.is_finite() || top < scroll {
        top
    } else if bottom > scroll + visible {
        bottom - visible
    } else {
        scroll
    };
    column_scroll(count, row, visible, at)
}

/// A brush's version: a hash of its file, so a changed brush draws its preview again.
pub(crate) fn version(b: &tooncraft_engine::brush::BrushSettings) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    tooncraft_engine::brush::file::write(b).to_string().hash(&mut h);
    h.finish()
}

/// Keeps the library and the brushes held in the brush folder, if there is one and they changed.
pub(crate) fn keep_library(st: &mut State) {
    if !st.editor.take_library_changed() {
        return;
    }
    let Some(dir) = st.brush_dir.clone() else { return };
    match st.editor.library().keep(&dir, &st.brushes_kept) {
        Ok(there) => {
            st.brushes_kept = st.editor.library().clone();
            // the brush engines' data no brush names any more let go of (another window's brushes
            // counted, and none while some can't be read)
            if let (Some(plugins), Some(there)) = (&st.plugins, there) {
                plugins.engines.forget_unused(&dir, &there);
            }
        }
        Err(e) => log::warn!("keeping the brushes in {}: {e}", dir.display()),
    }
    let held = serde_json::json!({"v": 1, "held": st.editor.held_brushes()});
    if let Err(e) = crate::write_whole(&dir.join("held.json"), held.to_string().as_bytes()) {
        log::warn!("keeping the brushes held: {e}");
    }
}

/// The brushes of a brush file made for another painting app (`.abr`, `.brush`, `.brushset`,
/// `.kpp`, `.bundle`, `.gbr`, `.gih`, `.vbr`, `.sut`) named `file_name`, as a collection named
/// after its set (else the file); their pictures taken in with the brushes.
fn import_other(bytes: &[u8], file_name: &str) -> Result<pack::Pack, BrushImportError> {
    use tooncraft_engine::brush::imports;
    let mut ids = tooncraft_engine::projfile::random_uuid;
    let made = imports::read(bytes, file_name, &brush_picture, &mut ids).map_err(|e| match e {
        imports::ImportError::OldFormat => BrushImportError::OldFormat,
        imports::ImportError::NoBrushes => BrushImportError::NoBrushes,
    })?;
    if !made.missing.is_empty() {
        log::info!("a brush file named pictures it doesn't hold: {}", made.missing.join(", "));
    }
    Ok(pack::Pack { collection: Some(made.collection), brushes: made.brushes, textures: made.textures })
}

/// The brushes brush engines made of a file (`made`, each with its engine's key) joined with those
/// the app read of it (`held`): each joins the first brush of its name not joined yet, keeping the
/// app's settings (so it draws as the app read it while its engine is off), or comes in on a new
/// brush of its name; either keeps its engine's key and its data's digest.
fn join_made(mut held: pack::Pack, made: Vec<(String, craft_plugin_host::brushes::Made)>) -> pack::Pack {
    use crate::plugins::engines::{BRUSH_KEY, Binding};
    let mut joined = vec![false; held.brushes.len()];
    for (key, m) in made {
        let binding = Binding { key, data: crate::plugins::engines::data_digest(&m.data) };
        let value = binding.to_json(m.data.len());
        let at = held
            .brushes
            .iter()
            .zip(&joined)
            .position(|(b, j)| !*j && b.name.trim().eq_ignore_ascii_case(m.name.trim()));
        match at {
            Some(at) => {
                if let (Some(b), Some(j)) = (held.brushes.get_mut(at), joined.get_mut(at)) {
                    b.extra.insert(BRUSH_KEY.to_owned(), value);
                    *j = true;
                }
            }
            None => {
                let mut b = tooncraft_engine::brush::BrushSettings::new_brush();
                b.id = tooncraft_engine::projfile::random_uuid();
                b.name = m.name.clone();
                b.extra.insert(BRUSH_KEY.to_owned(), value);
                held.brushes.push(b);
                joined.push(true);
            }
        }
    }
    held
}

/// The widest or tallest picture a brush file's shape or grain may be (larger ones are refused
/// before they are decoded).
const MOST_BRUSH_PICTURE: u32 = 8192;

/// A picture a brush file holds (PNG, JPEG or another kind the importer reads), as straight RGBA;
/// none if it can't be read or is too large.
fn brush_picture(bytes: &[u8]) -> Option<tooncraft_engine::brush::imports::Picture> {
    let format = image::guess_format(bytes).ok()?;
    let reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let (w, h) = reader.into_dimensions().ok()?;
    if w == 0 || h == 0 || w > MOST_BRUSH_PICTURE || h > MOST_BRUSH_PICTURE {
        return None;
    }
    let rgba = image::load_from_memory_with_format(bytes, format).ok()?.to_rgba8();
    let (width, height) = (rgba.width() as usize, rgba.height() as usize);
    Some(tooncraft_engine::brush::imports::Picture { width, height, rgba: rgba.into_raw() })
}

/// The shape and grain pictures a user needs first: those of the brushes the tools hold, and of the
/// collection the brush tool's library opens on, each once.
fn first_pictures(e: &crate::editor::Editor) -> Vec<String> {
    let lib = e.library();
    let held = e.held_brushes();
    let shown = e.shown_collection_of(0);
    let brushes = held
        .iter()
        .filter_map(|id| lib.find(id).and_then(|(c, i)| lib.get(c, i)))
        .chain(lib.collections.get(shown).into_iter().flat_map(|c| &c.brushes));
    let mut ids: Vec<String> = Vec::new();
    for b in brushes {
        for b in std::iter::once(b).chain(b.dual.as_deref()) {
            for id in [&b.shape, &b.grain] {
                if !ids.contains(id) {
                    ids.push(id.clone());
                }
            }
        }
    }
    ids
}

/// Draws `pictures` (shape and grain ids) on a thread of their own, so the first stroke and the
/// library's first previews don't wait for them (each is drawn once, the first time it is wanted:
/// a large grain takes a few tenths of a second).
fn draw_ahead(pictures: Vec<String>) -> Option<std::thread::JoinHandle<()>> {
    let spawned = std::thread::Builder::new().name("brush pictures".into()).spawn(move || {
        for id in &pictures {
            if let Some(t) = textures::find(id) {
                let _ = t.pixels().len();
            }
        }
    });
    match spawned {
        Ok(handle) => Some(handle),
        Err(e) => {
            log::warn!("drawing the brushes' pictures ahead: {e}");
            None
        }
    }
}

fn thumbnail(width: u32, height: u32, pixels: Vec<u8>) -> Thumbnail {
    Thumbnail { width, height, pixels }
}

/// `brush` drawn across a `width` × `height` picture (see [`Session::brush_preview`]): one a
/// plugin's engine made is drawn by it while it is on.
pub(crate) fn preview_picture(
    brush: &tooncraft_engine::brush::BrushSettings,
    plugins: Option<&crate::plugins::Plugins>,
    width: u32,
    height: u32,
) -> Thumbnail {
    let (w, h) = (width.clamp(1, 2048), height.clamp(1, 2048));
    let engines = plugins.map(|p| &*p.engines as &dyn crate::editor::outside::StrokeEngines);
    thumbnail(w, h, crate::brushes::preview_by(brush, w, h, engines))
}

#[uniffi::export]
impl Session {
    /// Reads the brush library kept in `path` (a folder, made when first kept) and keeps it
    /// there from now on.
    pub fn set_brush_folder(&self, path: String) {
        let dir = PathBuf::from(path);
        load_textures(&dir);
        let (library, earlier) = BrushLibrary::load_kept(&dir);
        // a library an earlier version kept is written back whole at once, brought up to the stock
        // sets (its brushes and the tools' choices kept)
        if earlier && let Err(e) = crate::held::shared(&dir, || library.save(&dir)) {
            log::warn!("keeping the brushes brought up to the stock sets in {}: {e}", dir.display());
        }
        crate::brushes::tell_missing_pictures(&library);
        let held: Vec<String> = std::fs::read(dir.join("held.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .and_then(|v| v.get("held").and_then(|h| h.as_array()).cloned())
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        let pictures = self.with(|st| {
            st.brushes_kept = library.clone();
            st.editor.set_library(library, &held);
            // the brush engines' data is kept beside the library
            if let Some(plugins) = &st.plugins {
                plugins.engines.set_library(Some(dir.clone()));
            }
            st.brush_dir = Some(dir);
            first_pictures(&st.editor)
        });
        draw_ahead(pictures);
    }

    /// The library popover opens (a second tap on a brush tool): it shows the tool's own
    /// collection (each brush tool keeps the one last shown in it).
    pub fn open_brush_library(&self) {
        self.edit(|e| e.open_library());
    }

    pub fn brush_library(&self) -> BrushLibraryView {
        self.edit(|e| {
            let lib = e.library();
            let shown = e.shown_collection();
            let place = e.brush_place();
            BrushLibraryView {
                collections: lib
                    .collections
                    .iter()
                    .map(|c| CollectionView { name: c.name.clone(), icon: c.icon })
                    .collect(),
                shown: shown as u32,
                brushes: lib.collections.get(shown).map_or_else(Vec::new, |c| {
                    c.brushes
                        .iter()
                        .map(|b| BrushView {
                            name: b.name.clone(),
                            version: version(b),
                            vector_shape: b.mode == BrushMode::VectorShape,
                            vector_stroke: b.mode == BrushMode::VectorStroke,
                        })
                        .collect()
                }),
                selected: place.filter(|(c, _)| *c == shown).map(|(_, b)| b as u32),
            }
        })
    }

    /// Collection `index` shown, the tool's from now on (kept between runs); true when it was
    /// already: a second tap on it opens its menu.
    pub fn show_brush_collection(&self, index: u32) -> bool {
        self.with(|st| {
            let again = st.editor.shown_collection() == index as usize;
            st.editor.show_collection(index as usize);
            crate::settings_api::keep_settings(st);
            again
        })
    }

    /// The tool takes brush `index` of the shown collection; true when it already held it: a
    /// second tap on the chosen brush opens its menu.
    pub fn pick_brush(&self, index: u32) -> bool {
        self.with(|st| {
            let again = st.editor.brush_place() == Some((st.editor.shown_collection(), index as usize));
            st.editor.pick_brush(index as usize);
            keep_library(st);
            crate::settings_api::keep_settings(st);
            again
        })
    }

    /// Brush `index` of collection `collection` drawn across a `width` × `height` picture.
    pub fn brush_preview(&self, collection: u32, index: u32, width: u32, height: u32) -> Option<Thumbnail> {
        let (brush, plugins) =
            self.with(|st| (st.editor.library().get(collection as usize, index as usize).cloned(), st.plugins.clone()));
        Some(preview_picture(&brush?, plugins.as_deref(), width, height))
    }

    // ---- the library's menus ----

    /// New Brush: the new-brush settings at the top of the shown collection, taken by the tool.
    pub fn new_brush(&self) {
        self.with(|st| {
            st.editor.new_brush();
            keep_library(st);
        });
    }

    /// New Collection: an empty one at the top, shown (its name is renamed in place at once).
    /// Its place.
    pub fn new_collection(&self) -> u32 {
        self.with(|st| {
            let c = st.editor.new_collection();
            keep_library(st);
            u32::try_from(c).unwrap_or(0)
        })
    }

    /// Import: a brush file (`.tsbrush`) or collection file (`.tsbrushes`) named `file_name`, its
    /// brushes taken in with ids of their own as a collection at the end of the library, the
    /// pictures it carries taken in beside them; or the common image editors' brush file, its
    /// brushes a collection at the top. What there is to tell of it, if anything: what a plugin's
    /// brush engine says of the file (a picture a brush names that the file doesn't hold).
    pub fn import_brushes(&self, bytes: Vec<u8>, file_name: String) -> Result<Option<String>, BrushImportError> {
        // a brush file a plugin's brush engine reads goes to it first (`docs/plugins.md`)
        let plugins = self.with(|st| st.plugins.clone());
        if plugins.is_some_and(|p| p.hand_brush_file(&bytes, &file_name)) {
            crate::applog::work::told("import", false, "a brush file handed to a plugin's brush engine");
            return Ok(None);
        }
        let started = std::time::Instant::now();
        let what = format!("a {} brush file ({} KB)", crate::applog::work::kind_of(&file_name), bytes.len() / 1024);
        let done = self.import_brushes_from(bytes, &file_name);
        let ms = started.elapsed().as_millis();
        match &done {
            Ok(said) => {
                let told = said.as_ref().map(|s| format!("; said: {}", s.replace('\n', " "))).unwrap_or_default();
                crate::applog::work::told("import", false, &format!("{what} taken in in {ms} ms{told}"));
            }
            Err(e) => {
                crate::applog::work::told("import", true, &format!("{what} couldn't be taken in ({ms} ms): {e:?}"))
            }
        }
        done
    }
}

impl Session {
    /// The studio of the engine that made brush `place` of the library (none: the current brush)
    /// opened in place of the brush editor, the brush taken by the tool first: whether it was (the
    /// engine is on and has a studio).
    fn open_engine_studio(&self, place: Option<(usize, usize)>) -> bool {
        let (binding, plugins) = self.with(|st| {
            let brush = match place {
                Some((c, i)) => st.editor.library().get(c, i),
                None => Some(st.editor.brush()),
            };
            (brush.and_then(crate::plugins::engines::Binding::of), st.plugins.clone())
        });
        let (Some(binding), Some(plugins)) = (binding, plugins) else { return false };
        let Some(studio) = plugins.engines.studio_of(&binding.key) else { return false };
        if let Some((c, i)) = place {
            self.with(|st| {
                st.editor.show_collection(c);
                st.editor.pick_brush(i);
                keep_library(st);
            });
        }
        plugins.run_action(studio)
    }

    /// [`Session::import_brushes`]'s work.
    fn import_brushes_from(&self, bytes: Vec<u8>, file_name: &str) -> Result<Option<String>, BrushImportError> {
        let done = import_brushes_into(&self.shared, bytes, file_name);
        // (the interface drawn again)
        self.with(|_| {});
        done
    }
}

/// A brush file `bytes` named `file_name` taken into the library of the session `shared` (see
/// [`Session::import_brushes`]): by the app's import and by plugins (`brushes.import`). What the
/// plugins' brush engines say of it, if anything.
pub(crate) fn import_brushes_into(
    shared: &crate::Shared,
    bytes: Vec<u8>,
    file_name: &str,
) -> Result<Option<String>, BrushImportError> {
    let stem =
        std::path::Path::new(&file_name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    // our own files, else another app's (told by what they hold first), else whatever of ours
    // can be found in it
    let ours = matches!(tooncraft_engine::brush::imports::ending(file_name).as_str(), "tsbrush" | "tsbrushes");
    let theirs = !ours && tooncraft_engine::brush::imports::is_brush_file(&bytes, file_name);
    // the brush engines of the plugins on that read such files make their brushes of it too
    let plugins = shared.state.lock().plugins.clone();
    // a picture an engine on reads brushes' QR codes in (any picture kind it takes)
    let ending = tooncraft_engine::brush::imports::ending(file_name);
    let picture = matches!(ending.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp")
        && plugins.as_ref().is_some_and(|p| p.brush_endings().contains(&ending));
    let crate::plugins::engines::Imported { made, said } = if ours {
        Default::default()
    } else {
        plugins.map(|p| p.engines.import(file_name, &bytes)).unwrap_or_default()
    };
    let (held, at_top) = match (!theirs).then(|| pack::read(&bytes)).flatten() {
        Some(held) => (held, false),
        None => match import_other(&bytes, file_name) {
            Ok(held) => (held, true),
            // read by an engine alone
            Err(_) if !made.is_empty() => {
                (pack::Pack { collection: Some(stem.clone()), brushes: Vec::new(), textures: Vec::new() }, true)
            }
            Err(BrushImportError::NoBrushes) if picture => return Err(BrushImportError::NoCodes),
            Err(e) => return Err(e),
        },
    };
    let held = join_made(held, made);
    let dir = shared.state.lock().brush_dir.clone();
    take_in_textures(dir.as_deref(), &held.textures);
    let mut st = shared.state.lock();
    let done = st.editor.import_brushes(held, &stem, at_top);
    keep_library(&mut st);
    drop(st);
    shared.wake.notify_all();
    if done { Ok((!said.is_empty()).then(|| said.join("\n\n"))) } else { Err(BrushImportError::NoBrushes) }
}

#[uniffi::export]
impl Session {
    /// The plugin action that is the current brush's studio, if a plugin's brush engine that is on
    /// made it and has one: the interfaces run it (`Plugins::run_action`) in place of opening the
    /// brush editor. None: the brush editor as ever.
    pub fn brush_studio_action(&self) -> Option<String> {
        let (binding, plugins) =
            self.with(|st| (crate::plugins::engines::Binding::of(st.editor.brush()), st.plugins.clone()));
        plugins?.engines.studio_of(&binding?.key)
    }

    /// The menu of brush `index` of collection `collection`: Delete only for brushes of the
    /// user's own.
    pub fn brush_actions(&self, collection: u32, index: u32) -> Vec<BrushAction> {
        self.edit(|e| {
            let Some(b) = e.library().get(collection as usize, index as usize) else { return Vec::new() };
            let mut out = vec![
                BrushAction::Edit,
                BrushAction::Rename,
                BrushAction::Share,
                BrushAction::Duplicate,
                BrushAction::Reset,
            ];
            if BrushLibrary::factory(&b.id).is_none() {
                out.push(BrushAction::Delete);
            }
            out
        })
    }

    /// Runs a brush menu's action (Rename asks the interface for the name, Share for where the
    /// file goes; Reset and Delete come after the interface's alert). Edit opens the editor.
    pub fn brush_action(&self, collection: u32, index: u32, action: BrushAction) -> bool {
        let (c, i) = (collection as usize, index as usize);
        // Edit on a brush a plugin's engine made opens that engine's studio, if it has one
        if action == BrushAction::Edit && self.open_engine_studio(Some((c, i))) {
            return true;
        }
        self.with(|st| {
            let done = match action {
                BrushAction::Edit => st.editor.edit_library_brush(c, i),
                BrushAction::Duplicate => st.editor.duplicate_library_brush(c, i),
                BrushAction::Reset => st.editor.reset_library_brush(c, i),
                BrushAction::Delete => st.editor.delete_library_brush(c, i),
                BrushAction::Rename | BrushAction::Share => false,
            };
            keep_library(st);
            done
        })
    }

    pub fn rename_brush(&self, collection: u32, index: u32, name: String) {
        self.with(|st| {
            st.editor.rename_library_brush(collection as usize, index as usize, &name);
            keep_library(st);
        });
    }

    /// The menu of collection `collection`: Delete only for collections of the user's own (and
    /// not the last).
    pub fn collection_actions(&self, collection: u32) -> Vec<CollectionAction> {
        self.edit(|e| {
            let lib = e.library();
            let Some(c) = lib.collections.get(collection as usize) else { return Vec::new() };
            let mut out = vec![CollectionAction::Rename, CollectionAction::Share, CollectionAction::Duplicate];
            if !BrushLibrary::is_shipped_collection(&c.id) && lib.collections.len() > 1 {
                out.push(CollectionAction::Delete);
            }
            out
        })
    }

    /// Runs a collection menu's action (Rename and Share as for brushes; Delete after the alert).
    pub fn collection_action(&self, collection: u32, action: CollectionAction) -> bool {
        let c = collection as usize;
        self.with(|st| {
            let done = match action {
                CollectionAction::Duplicate => st.editor.duplicate_collection(c),
                CollectionAction::Delete => st.editor.delete_collection(c),
                CollectionAction::Rename | CollectionAction::Share => false,
            };
            keep_library(st);
            done
        })
    }

    pub fn rename_collection(&self, collection: u32, name: String) {
        self.with(|st| {
            st.editor.rename_collection(collection as usize, &name);
            keep_library(st);
        });
    }

    /// Brush `index` of collection `collection` as a file to share, and its name.
    pub fn brush_file(&self, collection: u32, index: u32) -> Option<SharedFile> {
        let (b, c) = self.edit(|e| {
            let c = e.library().collections.get(collection as usize)?;
            Some((c.brushes.get(index as usize)?.clone(), (c.id.clone(), c.name.clone())))
        })?;
        Some(SharedFile {
            name: share_name(&b.name, "Brush", "tsbrush"),
            bytes: pack::write_brush(&b, (&c.0, &c.1), crate::unix_now()),
        })
    }

    /// Collection `collection` as a file to share (with its brushes), and its name.
    pub fn collection_file(&self, collection: u32) -> Option<SharedFile> {
        let c = self.edit(|e| e.library().collections.get(collection as usize).cloned())?;
        Some(SharedFile {
            name: share_name(&c.name, "unnamed_collection", "tsbrushes"),
            bytes: pack::write_collection(&c.id, &c.name, &c.brushes, crate::unix_now()),
        })
    }

    /// The alert before Delete or Reset of brush `index` of `collection`, or Delete of the
    /// collection itself (`index` None); None for an action that needs none.
    pub fn library_confirm(&self, collection: u32, index: Option<u32>, reset: bool) -> Option<Confirm> {
        self.edit(|e| {
            let lib = e.library();
            let c = lib.collections.get(collection as usize)?;
            match index {
                Some(i) => {
                    let b = c.brushes.get(i as usize)?;
                    Some(if reset {
                        Confirm {
                            title: "Reset this brush?".into(),
                            message: format!(
                                "\u{201C}{}\u{201D} goes back to its settings as it came. You can't undo this.",
                                b.name
                            ),
                            confirm: "Reset".into(),
                        }
                    } else {
                        Confirm {
                            title: format!("Delete \u{201C}{}\u{201D}?", b.name),
                            message: "The brush will be gone for good. You can't undo this.".into(),
                            confirm: "Delete".into(),
                        }
                    })
                }
                None => Some(Confirm {
                    title: format!("Delete \u{201C}{}\u{201D}?", c.name),
                    message: "The collection and its brushes will be gone for good. You can't undo this.".into(),
                    confirm: "Delete".into(),
                }),
            }
        })
    }

    // ---- the brush editor ----

    /// Opens the brush editor on the tool's brush.
    pub fn open_brush_editor(&self) -> bool {
        // a brush a plugin's engine made opens that engine's studio, if it has one
        if self.open_engine_studio(None) {
            return true;
        }
        self.edit(|e| e.open_brush_editor())
    }

    pub fn brush_editor(&self) -> Option<BrushEditorView> {
        self.edit(|e| {
            let edit = e.brush_edit()?;
            let (picker_groups, picker_chosen) = edit.picker.map(|c| edit.choices(c)).unwrap_or_default();
            Some(BrushEditorView {
                tabs: edit.tabs(),
                tab: edit.tab,
                dual: edit.working.dual.is_some().then_some(edit.secondary),
                name: edit.working.name.clone(),
                picker: edit.picker,
                picker_groups,
                picker_chosen,
                textures: edit.textures,
                scratch_version: edit.scratch_version,
            })
        })
    }

    /// The cards of the tab shown.
    pub fn brush_editor_cards(&self) -> Vec<EditorCard> {
        self.edit(|e| e.brush_edit().map(|edit| edit.cards()).unwrap_or_default())
    }

    /// The brush editor shows tab `tab`; it opens on it next time too (kept between runs).
    pub fn select_editor_tab(&self, tab: EditorTab) {
        self.with(|st| {
            st.editor.select_brush_editor_tab(tab);
            crate::settings_api::keep_settings(st);
        });
    }

    /// Shows the second brush's settings (or the first's), with the dual brush on.
    pub fn select_dual_brush(&self, secondary: bool) {
        self.edit(|e| e.edit_brush(|b| b.select_dual(secondary)));
    }

    /// A slider row moved to `position` (0..1 along its track).
    pub fn set_editor_slider(&self, control: Control, position: f32) {
        self.edit(|e| e.edit_brush(|b| b.set_slider(control, position)));
    }

    /// A number typed into a slider's value on the editor's cards (in the units it shows): true
    /// when the text held one.
    pub fn type_editor_slider(&self, control: Control, text: String) -> bool {
        self.edit(|e| {
            let mut taken = false;
            e.edit_brush(|b| taken = b.type_slider(control, &text));
            taken
        })
    }

    pub fn set_editor_toggle(&self, control: Control, on: bool) {
        self.edit(|e| e.edit_brush(|b| b.set_toggle(control, on)));
    }

    pub fn set_editor_segment(&self, control: Control, index: u32) {
        self.edit(|e| e.edit_brush(|b| b.set_segment(control, index)));
    }

    /// A picker row was tapped: its list opens in place of the cards (or closes, for None).
    pub fn open_editor_picker(&self, control: Option<Control>) {
        self.edit(|e| e.edit_brush(|b| b.picker = control));
    }

    /// Item `index` (counted across the groups) of the open list was picked; the list closes.
    pub fn choose_in_editor_picker(&self, index: u32) {
        self.edit(|e| {
            e.edit_brush(|b| {
                if let Some(c) = b.picker.take() {
                    b.choose(c, index);
                }
            });
        });
    }

    pub fn rename_edited_brush(&self, name: String) {
        self.edit(|e| e.edit_brush(|b| b.rename(&name)));
    }

    /// Reset: the brush as it ships.
    pub fn reset_edited_brush(&self) {
        self.edit(|e| e.edit_brush(|b| b.reset()));
    }

    /// The edited brush's file (Share hands it to the system's share sheet).
    pub fn edited_brush_file(&self) -> Option<Vec<u8>> {
        self.edit(|e| {
            let b = e.brush_edit()?;
            // in the collection it is kept in
            let lib = e.library();
            let c = lib.find(&b.working.id).and_then(|(c, _)| lib.collections.get(c));
            let (id, name) = c.map_or_else(
                || (tooncraft_engine::projfile::random_uuid(), String::new()),
                |c| (c.id.clone(), c.name.clone()),
            );
            Some(pack::write_brush(&b.working, (&id, &name), crate::unix_now()))
        })
    }

    /// Done (`keep`) puts the edited brush in the library; Cancel drops the changes.
    pub fn close_brush_editor(&self, keep: bool) {
        self.with(|st| {
            st.editor.close_brush_editor(keep);
            keep_library(st);
        });
    }

    // ---- the textures sheet ----

    /// Opens the textures sheet on `kind` (or closes it, for None); a new tab (or the sheet
    /// closing) clears select mode's selection.
    pub fn open_textures(&self, kind: Option<TextureKind>) {
        self.edit(|e| {
            e.edit_brush(|b| {
                if b.textures != kind {
                    b.texture_selected.clear();
                }
                if kind.is_none() {
                    b.texture_selecting = false;
                    b.texture_search.clear();
                }
                b.textures = kind;
            });
        });
    }

    /// The pictures of `kind`, as the sheet lists them: ours, then those taken in, oldest first;
    /// with a search, those whose names hold it (whatever the case).
    pub fn textures(&self, kind: TextureKind) -> Vec<TextureInfo> {
        let search = self.texture_search().to_lowercase();
        textures::of_kind(kind.engine())
            .filter(|t| search.is_empty() || t.name.to_lowercase().contains(&search))
            .map(|t| TextureInfo { id: t.id.to_owned(), name: t.name.to_owned() })
            .collect()
    }

    /// The sheet's search field typed into.
    pub fn set_texture_search(&self, text: String) {
        self.edit(|e| e.edit_brush(|b| b.texture_search = text));
    }

    /// What the sheet's search field holds.
    pub fn texture_search(&self) -> String {
        self.edit(|e| e.brush_edit().map(|b| b.texture_search.clone()).unwrap_or_default())
    }

    /// The pictures the sheet's "+" › Import from Photos or Import from Files picked, taken in as
    /// pictures of `kind` (the tab shown), each with a new id and named after its file: made grey
    /// (see [`textures::picture_grey`]), kept in the brush folder and listed after the others.
    /// None is picked for the brush. How many came in, and a line for each that couldn't.
    pub fn import_textures(&self, kind: TextureKind, files: Vec<crate::library_import::ImportFile>) -> TextureImport {
        let mut out = TextureImport { taken: 0, failed: Vec::new() };
        let mut made = Vec::new();
        for f in files {
            match texture_of(&f.bytes) {
                Ok((width, height, grey)) => {
                    let id = tooncraft_engine::projfile::random_uuid();
                    let name = std::path::Path::new(&f.name)
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    if textures::import_picture(&id, &name, kind.engine(), width, height, grey.clone()).is_some() {
                        made.push(pack::PackTexture { id, name, kind: kind.engine(), width, height, grey });
                        out.taken += 1;
                    } else {
                        out.failed.push(format!("{}: it holds no picture", f.name));
                    }
                }
                Err(why) => out.failed.push(format!("{}: {why}", f.name)),
            }
        }
        if !made.is_empty() {
            self.with(|st| {
                if let Some(dir) = st.brush_dir.clone()
                    && let Err(e) = keep_textures(&dir, &made.iter().collect::<Vec<_>>())
                {
                    log::warn!("keeping imported pictures in {}: {e}", dir.display());
                }
                st.editor.changed();
            });
        }
        out
    }

    /// Picture `id` drawn `side` × `side`: white where it paints, clear elsewhere (a grain fills
    /// the square; a shape keeps its proportions).
    pub fn texture_picture(&self, id: String, side: u32) -> Option<Thumbnail> {
        let t = textures::find(&id)?;
        let n = side.clamp(1, 1024);
        let mut px = Vec::with_capacity((n * n * 4) as usize);
        for y in 0..n {
            for x in 0..n {
                let (u, v) = ((x as f32 + 0.5) / n as f32, (y as f32 + 0.5) / n as f32);
                let a = (t.sample(u, v).clamp(0.0, 1.0) * 255.0).round() as u8;
                px.extend_from_slice(&[a, a, a, a]);
            }
        }
        Some(thumbnail(n, n, px))
    }

    /// The sheet's Select (on) or Done (off): select mode, nothing selected either way.
    pub fn set_textures_selecting(&self, on: bool) {
        self.edit(|e| {
            e.edit_brush(|b| {
                b.texture_selecting = on;
                b.texture_selected.clear();
            });
        });
    }

    /// The sheet is in select mode (its Select reads Done, taps select, the bar shows).
    pub fn textures_selecting(&self) -> bool {
        self.edit(|e| e.brush_edit().is_some_and(|b| b.texture_selecting))
    }

    /// In select mode, a tap on picture `id`: selected, or not any more.
    pub fn toggle_texture(&self, id: String) {
        self.edit(|e| {
            e.edit_brush(|b| {
                if !b.texture_selecting {
                    return;
                }
                if let Some(i) = b.texture_selected.iter().position(|s| *s == id) {
                    b.texture_selected.remove(i);
                } else {
                    b.texture_selected.push(id);
                }
            });
        });
    }

    /// The pictures selected, in the order tapped.
    pub fn selected_textures(&self) -> Vec<String> {
        self.edit(|e| e.brush_edit().map(|b| b.texture_selected.clone()).unwrap_or_default())
    }

    /// The bar's Delete can be tapped: something is selected and all of it was imported (our own
    /// pictures can't be deleted; one among the selection greys the button).
    pub fn can_delete_textures(&self) -> bool {
        let selected = self.selected_textures();
        !selected.is_empty() && selected.iter().all(|id| textures::is_imported(id))
    }

    /// The bar's Delete: the selection taken (select mode ends) for the alert that asks first.
    pub fn take_texture_selection(&self) -> Vec<String> {
        let selected = if self.can_delete_textures() { self.selected_textures() } else { Vec::new() };
        self.set_textures_selecting(false);
        selected
    }

    /// The alert before Delete: its title, message and the button that deletes.
    pub fn delete_textures_confirm(&self) -> Confirm {
        Confirm {
            title: DELETE_TEXTURES_TITLE.to_owned(),
            message: DELETE_TEXTURES_MESSAGE.to_owned(),
            confirm: "Delete".to_owned(),
        }
    }

    /// The alert's Delete: imported pictures `ids` go for good (from the sheet, the brush folder
    /// and the library's brushes, which draw with the round shape or the plain grain in their
    /// place); the sheet stays open. How many went.
    pub fn delete_textures(&self, ids: Vec<String>) -> u32 {
        let ids: Vec<String> = ids.into_iter().filter(|id| textures::is_imported(id)).collect();
        if ids.is_empty() {
            return 0;
        }
        let gone = ids.iter().filter(|id| textures::forget(id)).count();
        self.with(|st| {
            if let Some(dir) = st.brush_dir.clone()
                && let Err(e) = drop_textures(&dir, &ids)
            {
                log::warn!("deleting pictures from {}: {e}", dir.display());
            }
            st.editor.retarget_textures(&ids);
            keep_library(st);
        });
        u32::try_from(gone).unwrap_or(u32::MAX)
    }

    /// Picture `id` was picked for the brush's shape or grain; the sheet closes.
    pub fn pick_texture(&self, kind: TextureKind, id: String) {
        self.edit(|e| {
            e.edit_brush(|b| {
                b.set_texture(kind, &id);
                b.textures = None;
            });
        });
    }

    // ---- the scratch pad ----

    /// The pad is `width` × `height` pixels.
    pub fn scratch_resize(&self, width: u32, height: u32) {
        self.edit(|e| e.edit_brush(|b| b.scratch_resize(width, height)));
    }

    /// A pointer on the pad at (`x`, `y`) pad pixels.
    pub fn scratch_pointer(&self, phase: Phase, x: f32, y: f32, pressure: f32) {
        self.edit(|e| e.scratch_stroke(phase, x, y, pressure));
    }

    /// Clear: the pad empties.
    pub fn clear_scratch(&self) {
        self.edit(|e| e.edit_brush(|b| b.scratch_clear()));
    }

    /// The pad's picture: premultiplied RGBA.
    pub fn scratch_picture(&self) -> Option<Thumbnail> {
        self.edit(|e| {
            let r = e.brush_edit()?.scratch();
            Some(thumbnail(r.width(), r.height(), r.read_rect(r.bounds())))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The landscape page (1133 wide) as measured: the sidebar 227 wide (chips 5 to 214.5), the
    /// cards from 227 (were 73 past the rail), Done from 232.5, the pad from 570; the pad's size
    /// and strength sliders and colour disc kept as far from the right edge as on the portrait
    /// page (the strength slider 172.5 from it, measured). Portrait (744) keeps the rail.
    #[test]
    fn the_brush_editor_lists_its_tabs_in_a_sidebar_on_a_wide_screen() {
        let l = brush_editor_layout(1133.0, 744.0);
        assert!(l.wide && l.title_one_line);
        assert_eq!((l.tab_rail, l.tab_chip_x, l.tab_chip_x + l.tab_chip_width), (227.0, 5.0, 214.5));
        assert_eq!((l.tab_icon_x, l.tab_label_x, l.tab_label_size), (27.0, 50.0, 17.0));
        assert_eq!((l.card_x, l.done_x, l.pad_x), (227.0, 232.0, 570.0));
        assert_eq!(1133.0 - l.pad_strength_x, 173.0);
        assert_eq!(1133.0 - l.pad_colour_x, 744.0 - SIZES.pad_colour_x);
        let p = brush_editor_layout(744.0, 1133.0);
        assert!(!p.wide && !p.title_one_line);
        assert_eq!((p.tab_rail, p.card_x, p.pad_size_x), (SIZES.tab_rail, SIZES.card_x, SIZES.pad_size_x));
        assert!(!brush_editor_layout(999.0, 700.0).wide);
        assert_eq!(brush_editor_layout(f32::NAN, f32::NAN), p);
    }

    /// The page's parts as (name, left, top, right, bottom).
    fn editor_parts(l: &BrushEditorLayout, w: f32, h: f32) -> Vec<(&'static str, [f32; 4])> {
        let z = SIZES;
        let button = |x: f32| [x, z.editor_button_y, x + l.button_width, z.editor_button_y + z.editor_button_height];
        let strip = |x: f32, wide: f32| [x, l.sliders_y - 15.0, x + wide, l.sliders_y + 15.0];
        vec![
            ("Done", button(l.done_x)),
            ("Cancel", button(l.cancel_x)),
            ("Clear", button(l.clear_x)),
            ("size", strip(l.pad_size_x, l.pad_slider_width)),
            ("strength", strip(l.pad_strength_x, l.pad_slider_width)),
            ("colour", strip(l.pad_colour_x, 30.0)),
            ("pad", [l.pad_x, l.pad_y, l.pad_x + l.pad_width, l.pad_y + l.pad_height]),
            ("rail", [0.0, l.settings_top, l.tab_rail, h]),
            ("cards", [l.card_x, l.settings_top, l.card_x + l.card_width, h]),
            ("screen", [0.0, 0.0, w, h]),
        ]
    }

    /// On every phone, upright or on its side, at the automatic interface size and the largest it
    /// takes, and in the desktop's least window: no two of the brush editor's parts over one
    /// another, each on the screen, and a pad to draw on. (An upright phone had the pad's sliders
    /// over Cancel and Clear, and 84 units of pad.)
    #[test]
    fn the_brush_editors_parts_never_overlap_and_the_pad_can_be_drawn_on_at_any_phones_size() {
        use crate::interface_size::{DeviceKind, interface_scale_for};
        let phones = [(360.0, 800.0), (360.0, 640.0), (412.0, 915.0), (385.0, 830.0), (320.0, 568.0)];
        let mut screens = vec![(640.0, 480.0), (735.9, 1000.0), (736.0, 1000.0), (700.0, 500.0)];
        for (a, b) in phones {
            for (w, h) in [(a, b), (b, a)] {
                for size in [None, Some(200)] {
                    let s = interface_scale_for(w, h, 1.0, DeviceKind::Phone, size);
                    screens.push((s.width, s.height));
                }
            }
        }
        for (w, h) in screens {
            let l = brush_editor_layout(w, h);
            let parts = editor_parts(&l, w, h);
            for (i, (a, r)) in parts.iter().enumerate() {
                assert!(r[0] >= 0.0 && r[1] >= 0.0 && r[2] <= w + 1e-3 && r[3] <= h + 1e-3, "{w} × {h}: {a} {r:?}");
                for (b, q) in parts.iter().skip(i + 1).filter(|p| p.0 != "screen") {
                    let apart =
                        r[2] <= q[0] + 1e-3 || q[2] <= r[0] + 1e-3 || r[3] <= q[1] + 1e-3 || q[3] <= r[1] + 1e-3;
                    assert!(apart, "{w} × {h}: {a} {r:?} over {b} {q:?}");
                }
            }
            assert!(l.pad_width >= 300.0 && l.pad_height >= 160.0, "{w} × {h}: {l:?}");
            assert!(l.pad_slider_width >= SIZES.pad_slider_width && l.button_width >= 80.0, "{w} × {h}: {l:?}");
            assert_eq!(l.narrow, w < EDITOR_NARROW_BELOW);
        }
        // the tester's kind of phone (360 dp across): the pad right across, over the lower half
        let l = brush_editor_layout(500.0, 1111.0);
        assert_eq!((l.pad_x, l.pad_y, l.pad_width, l.pad_height), (0.0, 100.0, 500.0, 456.0));
        assert_eq!((l.settings_top, l.picker_top, l.card_width), (556.0, 556.0, 419.5));
        assert_eq!((l.pad_size_x, l.pad_strength_x, l.pad_slider_width, l.pad_colour_x), (14.0, 225.5, 205.5, 460.0));
        // a small part of a split screen still has every button on it
        let l = brush_editor_layout(305.0, 800.0);
        assert!(l.clear_x + l.button_width <= 305.0 && l.pad_size_x >= 0.0, "{l:?}");
    }

    /// From 736 on, the page is as it was before the narrow one came: the measured places.
    #[test]
    fn the_brush_editor_from_736_wide_keeps_the_measured_places() {
        let z = SIZES;
        for w in [736.0, 744.0, 889.0, 999.0, 1000.0, 1111.0, 1133.0, 1440.0] {
            let (l, h) = (brush_editor_layout(w, 700.0), 700.0);
            let shift = if w >= 1000.0 { 227.0 - 73.0 } else { 0.0 };
            assert_eq!((l.done_x, l.cancel_x, l.clear_x), (78.0 + shift, 190.5 + shift, 303.0 + shift));
            assert_eq!((l.button_width, l.sliders_y, l.pad_slider_width), (101.0, 25.0, 104.0));
            assert_eq!((l.pad_size_x, l.pad_strength_x, l.pad_colour_x), (w - 283.0, w - 173.0, w - 40.0));
            assert_eq!((l.pad_x, l.pad_y), (416.0 + shift, 50.0));
            assert_eq!((l.pad_width, l.pad_height), (w - 416.0 - shift, h - 50.0));
            assert_eq!((l.settings_top, l.picker_top), (50.0, 0.0));
            assert_eq!((l.options_x, l.options_width), (66.0 + shift, 350.0));
            assert_eq!((l.card_x, l.card_width), (z.card_x + shift, 335.5));
        }
    }

    #[test]
    fn the_brush_editors_rail_scrolls_to_its_chosen_tab_where_it_is_taller_than_its_room() {
        use crate::EditorTab;
        let all = EditorTab::ALL.to_vec();
        let shown = |tab, dual, visible, from| brush_editor_rail_reveal(all.clone(), tab, dual, visible, from);
        assert_eq!((brush_editor_rail_height(11, false), brush_editor_rail_height(11, true)), (550.0, 650.0));
        // it all fits: never scrolled
        assert_eq!(shown(EditorTab::General, true, 650.0, 0.0), 0.0);
        // a phone on its side: the last tab brought in sight, the first brought back
        assert_eq!(shown(EditorTab::General, false, 435.5, 0.0), 114.5);
        assert_eq!(shown(EditorTab::Stroke, false, 435.5, 114.5), 0.0);
        assert_eq!(shown(EditorTab::Grain, false, 435.5, 60.0), 60.0);
        // the dual brush on: its two brushes with its tab, the tabs after it two rows lower
        assert_eq!(shown(EditorTab::DualBrush, true, 200.0, 0.0), 300.0);
        assert_eq!(shown(EditorTab::General, true, 200.0, 0.0), 450.0);
    }

    #[test]
    fn the_textures_sheets_pictures_all_lie_on_the_sheet_however_narrow() {
        assert_eq!(texture_grid(744.0), TextureGrid { columns: 3, pitch: 257.0 });
        assert_eq!(texture_grid(1440.0), TextureGrid { columns: 3, pitch: 257.0 });
        assert_eq!(texture_grid(500.0), TextureGrid { columns: 2, pitch: 257.0 });
        for w in 190..1440 {
            let g = texture_grid(w as f32);
            let right = SIZES.sheet_cell_x + (g.columns - 1) as f32 * g.pitch + SIZES.sheet_preview;
            assert!(right <= w as f32 && g.pitch >= SIZES.sheet_preview + TEXTURE_LEAST_GAP, "{w}: {g:?}");
        }
    }
    use crate::Tool;

    /// A brush file of the image editors' kind (version 6.2) holding one raw 3 × 2 tip.
    fn abr_file() -> Vec<u8> {
        let mut e = vec![2u8, b'$', b'7'];
        e.extend(std::iter::repeat_n(0u8, 264));
        for v in [0u32, 0, 2, 3] {
            e.extend_from_slice(&v.to_be_bytes());
        }
        e.extend_from_slice(&8u16.to_be_bytes());
        e.push(0);
        e.extend_from_slice(&[255, 128, 0, 255, 128, 0]);
        let mut samp = (e.len() as u32).to_be_bytes().to_vec();
        samp.extend_from_slice(&e);
        while !samp.len().is_multiple_of(4) {
            samp.push(0);
        }
        let mut f = 6u16.to_be_bytes().to_vec();
        f.extend_from_slice(&2u16.to_be_bytes());
        f.extend_from_slice(b"8BIMsamp");
        f.extend_from_slice(&(samp.len() as u32).to_be_bytes());
        f.extend_from_slice(&samp);
        f
    }

    #[test]
    fn an_imported_collection_deleted_leaves_its_pictures_which_the_textures_sheet_deletes() {
        let dir = std::env::temp_dir().join(format!("tooncraft-texdel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Session::new();
        s.set_brush_folder(dir.to_string_lossy().into_owned());
        let listed =
            |s: &Session| -> Vec<String> { s.textures(TextureKind::Shape).into_iter().map(|t| t.id).collect() };
        // a collection imported, then deleted: its picture stays in the sheet and the folder
        s.import_brushes(abr_file(), "Gone Tips.abr".into()).unwrap();
        let first = s.edit(|e| e.library().get(0, 0).map(|b| b.shape.clone())).unwrap();
        assert!(s.collection_actions(0).contains(&CollectionAction::Delete));
        assert!(s.collection_action(0, CollectionAction::Delete));
        assert!(listed(&s).contains(&first));
        let file_of = |id: &str| -> std::path::PathBuf {
            let name: String =
                id.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
            dir.join(TEXTURES).join(format!("{name}.png"))
        };
        assert!(file_of(&first).is_file());
        // another, kept: its brush draws with its own picture
        s.import_brushes(abr_file(), "Kept Tips.abr".into()).unwrap();
        let second = s.edit(|e| e.library().get(0, 0).map(|b| b.shape.clone())).unwrap();
        assert!(s.brush_action(0, 0, BrushAction::Edit));
        s.open_textures(Some(TextureKind::Shape));
        // taps pick until Select; then they select (our own pictures too, which grey Delete)
        s.toggle_texture(first.clone());
        assert!(s.selected_textures().is_empty());
        s.set_textures_selecting(true);
        assert!(s.textures_selecting() && !s.can_delete_textures());
        s.toggle_texture(first.clone());
        s.toggle_texture(tooncraft_engine::brush::ROUND_SHAPE.to_owned());
        assert!(!s.can_delete_textures());
        s.toggle_texture(tooncraft_engine::brush::ROUND_SHAPE.to_owned());
        s.toggle_texture(second.clone());
        assert!(s.can_delete_textures());
        // Delete: select mode ends, the alert asks, its Delete removes both
        let ids = s.take_texture_selection();
        assert_eq!(ids, [first.clone(), second.clone()]);
        assert!(!s.textures_selecting() && s.selected_textures().is_empty());
        assert_eq!(s.delete_textures_confirm().confirm, "Delete");
        assert_eq!(s.delete_textures(ids), 2);
        let now = listed(&s);
        let list = std::fs::read_to_string(dir.join(TEXTURES).join(TEXTURE_LIST)).unwrap();
        let files = (file_of(&first).exists(), file_of(&second).exists());
        // the brush that drew with one draws with the round shape, kept so in its file
        let shape = s.edit(|e| e.library().get(0, 0).map(|b| b.shape.clone())).unwrap();
        let working = s.edit(|e| e.brush_edit().map(|b| b.working.shape.clone())).unwrap();
        let kept = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tsbrush"))
            .any(|e| std::fs::read_to_string(e.path()).unwrap().contains(&second));
        // our own can't be deleted
        assert_eq!(s.delete_textures(vec![tooncraft_engine::brush::ROUND_SHAPE.to_owned()]), 0);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!now.contains(&first) && !now.contains(&second));
        assert!(now.contains(&tooncraft_engine::brush::ROUND_SHAPE.to_owned()));
        assert!(!list.contains(&first) && !list.contains(&second));
        assert_eq!(files, (false, false));
        assert_eq!(
            (shape.as_str(), working.as_str()),
            (tooncraft_engine::brush::ROUND_SHAPE, tooncraft_engine::brush::ROUND_SHAPE)
        );
        assert!(!kept);
    }

    #[test]
    fn brush_files_of_the_image_editors_kind_import_as_a_collection_with_their_tips() {
        let dir = std::env::temp_dir().join(format!("tooncraft-abr-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Session::new();
        s.set_brush_folder(dir.to_string_lossy().into_owned());
        s.import_brushes(abr_file(), "Inky Tips.abr".into()).unwrap();
        s.open_brush_library();
        let lib = s.brush_library();
        assert_eq!(lib.collections[0].name, "Inky Tips");
        s.show_brush_collection(0);
        let lib = s.brush_library();
        assert_eq!(lib.brushes.len(), 1);
        assert_eq!(lib.brushes[0].name, "Brush 1");
        let shape = s.edit(|e| e.library().get(0, 0).map(|b| b.shape.clone())).unwrap();
        let t = textures::find(&shape).unwrap();
        assert_eq!((t.kind, t.side()), (textures::TextureKind::Shape, 3));
        // the tip's top row, under a clear row (made square)
        assert_eq!(&t.pixels()[3..6], &[255, 128, 0]);
        assert!(dir.join(TEXTURES).join(TEXTURE_LIST).is_file());
        // the picture is kept: another run reads it back from the folder
        let listed = std::fs::read_to_string(dir.join(TEXTURES).join(TEXTURE_LIST)).unwrap();
        assert!(listed.contains(&shape));
        // an old kind is refused with its own reason, anything else as holding no brushes
        let mut old = 1u16.to_be_bytes().to_vec();
        old.extend(std::iter::repeat_n(0u8, 40));
        assert_eq!(s.import_brushes(old, "old.abr".into()), Err(BrushImportError::OldFormat));
        assert_eq!(
            s.import_brushes(b"nothing here at all, really".to_vec(), "x.abr".into()),
            Err(BrushImportError::NoBrushes)
        );
        // a picture, with no plugin's engine on to read codes in it: no brushes
        assert_eq!(s.import_brushes(b"\x89PNG\r\n\x1a\n".to_vec(), "x.png".into()), Err(BrushImportError::NoBrushes));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A `.brush` (or, with `folder`, a set's brush) of our own making: a soft disc picture as its
    /// shape, spaced 0.1, a pencil's size.
    fn other_brush(zip: &mut tooncraft_engine::projfile::ZipWriter, folder: &str, name: &str) {
        use tooncraft_engine::brush::imports::keyed::{Value, write};
        let archive = write::archive(&[
            ("name", Value::String(name.to_owned())),
            ("plotSpacing", Value::Real(0.1)),
            ("maxSize", Value::Real(0.1)),
            ("dynamicsPressureSize", Value::Real(0.5)),
        ]);
        zip.file(&format!("{folder}Brush.archive"), &archive);
        let grey: Vec<u8> = (0..32 * 32)
            .map(|i| {
                let (x, y) = ((i % 32) as f32 - 15.5, (i / 32) as f32 - 15.5);
                if x * x + y * y < 140.0 { 255 } else { 0 }
            })
            .collect();
        zip.file(&format!("{folder}Shape.png"), &tooncraft_engine::projfile::png::encode_grey(32, 32, &grey).unwrap());
    }

    #[test]
    fn other_apps_brush_files_import_as_a_collection_named_after_their_set() {
        use tooncraft_engine::projfile::ZipWriter;
        let dir = std::env::temp_dir().join(format!("tooncraft-other-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Session::new();
        s.set_brush_folder(dir.to_string_lossy().into_owned());
        let before = s.brush_library().collections.len();
        // a single brush: a collection named after the file, at the top
        let mut zip = ZipWriter::new(0);
        other_brush(&mut zip, "", "Fine Liner");
        s.import_brushes(zip.finish(), "Liners.brush".into()).unwrap();
        // a set: named as its list says, its brushes in its order
        let mut zip = ZipWriter::new(0);
        let list = "<plist><dict><key>name</key><string>Night Inks</string>\
                    <key>brushes</key><array><string>b</string><string>a</string></array></dict></plist>";
        zip.file("brushset.plist", list.as_bytes());
        other_brush(&mut zip, "a/", "Second");
        other_brush(&mut zip, "b/", "First");
        s.import_brushes(zip.finish(), "whatever.brushset".into()).unwrap();
        s.open_brush_library();
        let lib = s.brush_library();
        assert_eq!(lib.collections.len(), before + 2);
        assert_eq!((lib.collections[0].name.as_str(), lib.collections[1].name.as_str()), ("Night Inks", "Liners"));
        s.show_brush_collection(0);
        let names: Vec<String> = s.brush_library().brushes.iter().map(|b| b.name.clone()).collect();
        assert_eq!(names, ["First", "Second"]);
        // the brush draws with its own picture, taken in and kept in the folder
        let b = s.edit(|e| e.library().get(0, 0).cloned()).unwrap();
        let t = textures::find(&b.shape).unwrap();
        assert_eq!((t.kind, t.source().0), (textures::TextureKind::Shape, 32));
        assert!(std::fs::read_to_string(dir.join(TEXTURES).join(TEXTURE_LIST)).unwrap().contains(&b.shape));
        // pressure takes it down to the least size at the size it starts at
        let start = b.size_px(b.default_size);
        assert_eq!(b.max_size, 26.0);
        assert!((b.size_pressure - 0.5 * (1.0 - b.min_size / start)).abs() < 1e-4, "{}", b.size_pressure);
        assert!(s.brush_preview(0, 0, 120, 40).is_some());
        // a file that isn't one is refused as holding no brushes
        assert_eq!(s.import_brushes(b"no".to_vec(), "x.brushset".into()), Err(BrushImportError::NoBrushes));
        assert!(crate::library_import::brush_import_endings().contains(&"kpp".to_owned()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_library_follows_the_tool_and_picks_brushes() {
        let s = Session::new();
        s.open_brush_library();
        let lib = s.brush_library();
        assert_eq!(lib.collections.len(), 9);
        assert_eq!(lib.collections[lib.shown as usize].name, "Paint");
        assert_eq!(lib.selected, Some(1));
        assert_eq!(lib.brushes[1].name, "Tapered Round");
        // the eraser holds its own brush
        s.tap_tool(Tool::Eraser);
        s.open_brush_library();
        assert_eq!(s.brush_library().selected, Some(0));
        s.show_brush_collection(1);
        assert_eq!(s.brush_library().selected, None);
        s.pick_brush(0);
        let tools = s.tool_state();
        // the steady ink's range and default size
        let ink = BrushLibrary::defaults().collections[1].brushes[0].clone();
        assert_eq!(ink.name, "Steady Ink");
        assert_eq!(tools.size_px, ink.size_px(ink.default_size));
        s.tap_tool(Tool::Brush);
        s.open_brush_library();
        assert_eq!(s.brush_library().selected, Some(1));
        assert!(s.brush_preview(2, 1, 250, 80).is_some_and(|t| t.pixels.len() == 250 * 80 * 4));
        assert!(s.brush_preview(9, 1, 250, 80).is_none());
    }

    #[test]
    fn done_keeps_the_edits_and_cancel_drops_them() {
        let s = Session::new();
        assert!(s.brush_editor().is_none());
        assert!(s.open_brush_editor());
        let view = s.brush_editor().unwrap();
        assert_eq!((view.tabs.len(), view.tab, view.dual), (11, EditorTab::Stroke, None));
        let spacing = Control::Number { index: 0 };
        let shown = s.brush_editor_cards()[1].rows[0].kind.clone();
        s.set_editor_slider(spacing, 0.25);
        s.close_brush_editor(false);
        s.open_brush_editor();
        // the tapered round's spacing (about 10 %) as it was
        assert_eq!(s.brush_editor_cards()[1].rows[0].kind, shown);
        assert!(
            matches!(&shown, crate::brush_editor::RowKind::Slider { position, text } if (position - 0.05).abs() < 0.0015 && text == "10%"),
            "{shown:?}"
        );
        s.set_editor_slider(spacing, 0.25);
        s.open_editor_picker(Some(Control::BlendMode));
        let view = s.brush_editor().unwrap();
        assert_eq!((view.picker_groups.len(), view.picker_chosen), (6, Some(0)));
        s.choose_in_editor_picker(1);
        assert!(s.brush_editor().unwrap().picker.is_none());
        s.close_brush_editor(true);
        s.open_brush_editor();
        let cards = s.brush_editor_cards();
        assert_eq!(cards[1].rows[0].kind, crate::brush_editor::RowKind::Slider { position: 0.25, text: "50%".into() });
        assert_eq!(cards[3].rows[0].kind, crate::brush_editor::RowKind::Choice { value: "Darken".into() });
        s.close_brush_editor(false);
    }

    #[test]
    fn textures_are_listed_drawn_and_picked() {
        let s = Session::new();
        let shapes = s.textures(TextureKind::Shape);
        // ours first; tests running beside this one may have taken pictures in after them
        let ours = textures::all().iter().filter(|t| t.kind == TextureKind::Shape.engine()).count();
        assert_eq!(ours, 29);
        assert!(shapes.len() >= ours);
        assert_eq!(s.textures(TextureKind::Grain)[0].name, "Plain");
        let pic = s.texture_picture(shapes[0].id.clone(), 32).unwrap();
        assert_eq!(pic.pixels.len(), 32 * 32 * 4);
        assert!(s.texture_picture("nope".into(), 32).is_none());
        s.open_brush_editor();
        s.open_textures(Some(TextureKind::Shape));
        assert_eq!(s.brush_editor().unwrap().textures, Some(TextureKind::Shape));
        s.pick_texture(TextureKind::Shape, shapes[3].id.clone());
        assert_eq!(s.brush_editor().unwrap().textures, None);
        s.select_editor_tab(EditorTab::Shape);
        assert_eq!(
            s.brush_editor_cards()[0].rows[0].kind,
            crate::brush_editor::RowKind::Texture { id: shapes[3].id.clone() }
        );
    }

    #[test]
    fn the_textures_sheets_plus_takes_pictures_in_as_the_tab_shown_and_its_search_finds_them() {
        let dir = std::env::temp_dir().join(format!("tooncraft-texadd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Session::new();
        s.set_brush_folder(dir.to_string_lossy().into_owned());
        s.open_brush_editor();
        s.open_textures(Some(TextureKind::Grain));
        assert_eq!(
            texture_add_menu(),
            [crate::clips_api::ClipAddItem::ImportPhotos, crate::clips_api::ClipAddItem::ImportFiles]
        );
        // a 3 × 2 PNG with transparency (its opaque pixels paint), a JPEG-less junk file
        let mut png = Vec::new();
        let img = image::RgbaImage::from_raw(3, 2, [[255, 0, 0, 255], [0, 0, 0, 0], [9, 9, 9, 128]].repeat(2).concat())
            .unwrap();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let files = vec![
            crate::library_import::ImportFile { name: "Rough Paper Zq.png".into(), bytes: png },
            crate::library_import::ImportFile { name: "notes.txt".into(), bytes: b"hello".to_vec() },
        ];
        let before = s.textures(TextureKind::Grain).len();
        let report = s.import_textures(TextureKind::Grain, files);
        assert_eq!(report.taken, 1);
        assert_eq!(report.failed.len(), 1);
        assert!(report.failed[0].starts_with("notes.txt"));
        let grains = s.textures(TextureKind::Grain);
        assert_eq!(grains.len(), before + 1);
        let added = grains.iter().find(|t| t.name == "Rough Paper Zq").unwrap().clone();
        assert!(!s.textures(TextureKind::Shape).iter().any(|t| t.id == added.id));
        let (w, h, grey) = textures::find(&added.id).unwrap().source();
        assert_eq!((w, h), (3, 2));
        assert_eq!(&grey[..3], &[255, 0, 128]);
        // kept in the brush folder's list
        let list = std::fs::read_to_string(dir.join(TEXTURES).join(TEXTURE_LIST)).unwrap();
        assert!(list.contains(&added.id) && list.contains("\"grain\""));
        // the search finds it whatever the case, across the tabs; closing the sheet clears it
        s.set_texture_search("paper zQ".into());
        assert_eq!(
            s.textures(TextureKind::Grain).into_iter().map(|t| t.id).collect::<Vec<_>>(),
            std::slice::from_ref(&added.id)
        );
        s.open_textures(Some(TextureKind::Shape));
        assert_eq!(s.texture_search(), "paper zQ");
        assert!(s.textures(TextureKind::Shape).is_empty());
        s.open_textures(None);
        assert_eq!(s.texture_search(), "");
        let _ = textures::forget(&added.id);
        let _ = std::fs::remove_dir_all(&dir);
        s.close_brush_editor(false);
    }

    #[test]
    fn the_scratch_pad_draws_with_the_edited_brush() {
        let s = Session::new();
        s.scratch_pointer(Phase::Down, 1.0, 1.0, 1.0);
        assert!(s.scratch_picture().is_none());
        s.open_brush_editor();
        s.scratch_resize(300, 200);
        let v = s.brush_editor().unwrap().scratch_version;
        s.scratch_pointer(Phase::Down, 20.0, 100.0, 1.0);
        s.scratch_pointer(Phase::Move, 150.0, 100.0, 1.0);
        s.scratch_pointer(Phase::Up, 280.0, 100.0, 1.0);
        assert!(s.brush_editor().unwrap().scratch_version > v);
        let pic = s.scratch_picture().unwrap();
        let at = |x: usize, y: usize| pic.pixels[(y * 300 + x) * 4 + 3];
        assert_eq!(at(150, 100), 255);
        // white on the dark theme's pad; black on the light one's
        let rgb = |pic: &Thumbnail| pic.pixels[(100 * 300 + 150) * 4..][..3].to_vec();
        assert_eq!(rgb(&pic), [255, 255, 255]);
        s.clear_scratch();
        assert!(s.scratch_picture().unwrap().pixels.iter().all(|p| *p == 0));
        s.settings_segment(crate::SettingsControl::Pref { pref: crate::Pref::Theme }, 1);
        s.scratch_pointer(Phase::Down, 20.0, 100.0, 1.0);
        s.scratch_pointer(Phase::Up, 280.0, 100.0, 1.0);
        let pic = s.scratch_picture().unwrap();
        assert_eq!((rgb(&pic), pic.pixels[(100 * 300 + 150) * 4 + 3]), (vec![0, 0, 0], 255));
    }

    #[test]
    fn the_plus_menu_makes_brushes_and_collections_and_imports_files() {
        let s = Session::new();
        s.open_brush_library();
        let shown = s.brush_library().shown;
        let n = s.brush_library().brushes.len();
        s.new_brush();
        let lib = s.brush_library();
        assert_eq!((lib.brushes.len(), lib.selected, lib.brushes[0].name.as_str()), (n + 1, Some(0), "Unnamed"));
        assert_eq!(s.new_collection(), 0);
        let lib = s.brush_library();
        assert_eq!((lib.shown, lib.collections[0].name.as_str(), lib.brushes.len()), (0, "Unnamed", 0));
        s.rename_collection(0, "Mine".into());
        // a brush shared from a collection comes in as that collection holding it alone, at the
        // end of the library, shown (as the app takes one in)
        let file = s.brush_file(shown + 1, 0).unwrap();
        assert!(file.name.ends_with(".tsbrush"));
        let from = s.brush_library().collections[shown as usize + 1].name.clone();
        s.import_brushes(file.bytes, file.name).unwrap();
        let lib = s.brush_library();
        let last = lib.collections.len() - 1;
        assert_eq!((lib.shown as usize, lib.collections[last].name.clone(), lib.brushes.len()), (last, from, 1));
        // a collection shared comes in as a collection of its own, at the end too
        let set = s.collection_file(1).unwrap();
        assert_eq!(set.name, "Sketch.tsbrushes");
        s.import_brushes(set.bytes, set.name).unwrap();
        let lib = s.brush_library();
        let last = lib.collections.len() - 1;
        assert_eq!((lib.shown as usize, lib.collections[last].name.as_str()), (last, "Sketch"));
        assert_eq!(lib.brushes.len(), 8);
        assert_eq!(s.import_brushes(b"not a brush".to_vec(), "x.tsbrush".into()), Err(BrushImportError::NoBrushes));
    }

    #[test]
    fn a_brush_files_pictures_come_in_with_it_and_are_kept_at_their_own_size() {
        let dir = std::env::temp_dir().join(format!("tooncraft-brush-pictures-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Session::new();
        s.set_brush_folder(dir.to_string_lossy().into_owned());
        s.open_brush_library();
        // a file shaped as the app shares one, carrying a 6 × 2 shape no one has yet and our round
        let id = format!("test.core.blot.{}", std::process::id());
        let blot: Vec<u8> = (0..12).map(|k| if k % 6 < 3 { 255 } else { 40 }).collect();
        let mut b = tooncraft_engine::brush::BrushSettings::new_brush();
        b.id = "B1".into();
        b.name = "Blotter".into();
        b.shape.clone_from(&id);
        let lib = serde_json::json!({"v": 1, "collections": [], "textures": [
            {"v": 1, "id": id, "name": "", "ty": 0, "rs": {"w": 6, "h": 2}},
            {"v": 1, "id": tooncraft_engine::brush::ROUND_SHAPE, "name": "Round", "ty": 0, "rs": {"w": 256, "h": 256}}]});
        let data = serde_json::json!({"v": 1, "id": "C1", "name": "Blots", "brushes": ["B1"]});
        let mut zip = tooncraft_engine::projfile::ZipWriter::new(0);
        zip.file("C1/lib", lib.to_string().as_bytes());
        zip.file("C1/data", data.to_string().as_bytes());
        zip.file("C1/Brushes/B1", tooncraft_engine::brush::file::write(&b).to_string().as_bytes());
        let png = tooncraft_engine::projfile::png::encode_grey(6, 2, &blot).unwrap();
        zip.file(&format!("C1/Textures/{id}"), &png);
        let other = tooncraft_engine::projfile::png::encode_grey(1, 1, &[7]).unwrap();
        zip.file(&format!("C1/Textures/{}", tooncraft_engine::brush::ROUND_SHAPE), &other);
        s.import_brushes(zip.finish(), "Blots.tsbrush".into()).unwrap();
        // the picture taken in as it came; our own round, already here, left as it is
        let t = textures::find(&id).unwrap();
        assert_eq!(t.source(), (6, 2, blot.as_slice()));
        assert_eq!(textures::find(tooncraft_engine::brush::ROUND_SHAPE).unwrap().source().0, 256);
        let lib = s.brush_library();
        let last = lib.collections.len() - 1;
        assert_eq!((lib.shown as usize, lib.collections[last].name.as_str()), (last, "Blots"));
        let shape = s.edit(|e| e.library().get(last, 0).map(|b| b.shape.clone())).unwrap();
        assert_eq!(shape, id);
        // kept in the brush folder at its own size, listed
        let listed = std::fs::read_to_string(dir.join(TEXTURES).join(TEXTURE_LIST)).unwrap();
        assert!(listed.contains(&id) && !listed.contains(tooncraft_engine::brush::ROUND_SHAPE));
        let file: String =
            id.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
        let kept = std::fs::read(dir.join(TEXTURES).join(format!("{file}.png"))).unwrap();
        assert_eq!(pack::grey_picture(&kept).unwrap(), (6, 2, blot.clone()));
        // shared again, it goes out as it came in
        let out = s.brush_file(last as u32, 0).unwrap();
        let back = pack::read(&out.bytes).unwrap();
        let mine = back.textures.iter().find(|p| p.id == id).unwrap();
        assert_eq!((mine.width, mine.height, &mine.grey), (6, 2, &blot));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_second_tap_on_the_chosen_brush_or_the_shown_collection_opens_its_menu() {
        // as the app: the first tap picks (shows), the second on the same opens the menu
        let s = Session::new();
        s.open_brush_library();
        let shown = s.brush_library().shown;
        let chosen = s.brush_library().selected.unwrap();
        let other = if chosen == 0 { 1 } else { 0 };
        assert!(!s.pick_brush(other));
        assert!(s.pick_brush(other));
        assert!(s.show_brush_collection(shown));
        let next = (shown + 1) % s.brush_library().collections.len() as u32;
        assert!(!s.show_brush_collection(next));
        assert!(s.show_brush_collection(next));
        // a brush of another collection than the tool's, tapped once, is picked, not opened
        assert!(!s.pick_brush(0));
    }

    #[test]
    fn the_long_press_menus_hold_what_each_brush_and_collection_allows() {
        let s = Session::new();
        s.open_brush_library();
        let painting = s.brush_library().shown;
        assert_eq!(s.brush_actions(painting, 0).last(), Some(&BrushAction::Reset));
        assert_eq!(s.collection_actions(painting).len(), 3);
        assert!(s.brush_action(painting, 0, BrushAction::Duplicate));
        assert_eq!(s.brush_actions(painting, 1).last(), Some(&BrushAction::Delete));
        s.rename_brush(painting, 1, "Copy of mine".into());
        assert_eq!(s.brush_library().brushes[1].name, "Copy of mine");
        assert!(s.library_confirm(painting, Some(1), false).unwrap().title.contains("Copy of mine"));
        assert!(s.brush_action(painting, 1, BrushAction::Delete));
        // the copy of a collection comes at the top and the one shown stays shown
        assert!(s.collection_action(painting, CollectionAction::Duplicate));
        let lib = s.brush_library();
        assert_eq!((lib.shown, lib.collections[0].name.as_str()), (painting + 1, "Paint"));
        assert_eq!(s.collection_actions(0).last(), Some(&CollectionAction::Delete));
        assert!(s.collection_action(0, CollectionAction::Delete));
        assert_eq!(s.brush_library().shown, painting);
        // Edit takes the brush up and opens the editor on it
        assert!(s.brush_action(0, 2, BrushAction::Edit));
        assert_eq!(s.brush_editor().unwrap().name, "HB Pencil");
    }

    #[test]
    fn the_brush_folder_keeps_the_library_and_what_each_tool_holds() {
        let dir = std::env::temp_dir().join(format!("tooncraft-brush-folder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Session::new();
        s.set_brush_folder(dir.to_string_lossy().into_owned());
        s.open_brush_library();
        s.show_brush_collection(0);
        s.pick_brush(2);
        s.open_brush_editor();
        s.rename_edited_brush("My Crayon".into());
        s.close_brush_editor(true);
        let again = Session::new();
        again.set_brush_folder(dir.to_string_lossy().into_owned());
        again.open_brush_library();
        let lib = again.brush_library();
        assert_eq!((lib.shown, lib.selected), (0, Some(2)));
        assert_eq!(lib.brushes[2].name, "My Crayon");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_brush_tool_keeps_its_own_collection_between_openings_and_runs() {
        use crate::editor::Tool;
        let dir = std::env::temp_dir().join(format!("tooncraft-tool-collections-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let open = |s: &Session| {
            s.set_settings_folder(dir.join("settings").to_string_lossy().into_owned());
            s.set_brush_folder(dir.join("brushes").to_string_lossy().into_owned());
        };
        let s = Session::new();
        open(&s);
        let count = s.brush_library().collections.len() as u32;
        // the first time, each tool's library opens on its own brush's collection
        s.tap_tool(Tool::Brush);
        s.open_brush_library();
        let brush_held = s.brush_library().shown;
        s.tap_tool(Tool::Eraser);
        s.open_brush_library();
        let eraser_held = s.brush_library().shown;
        // a collection shown without a brush picked stays the tool's, the held brush unchanged
        let mut others = (0..count).filter(|c| *c != brush_held && *c != eraser_held);
        let (brushes, erasers) = (others.next().unwrap(), others.next().unwrap());
        s.tap_tool(Tool::Brush);
        s.open_brush_library();
        s.show_brush_collection(brushes);
        let held = s.with(|st| st.editor.held_brushes());
        s.tap_tool(Tool::Eraser);
        s.open_brush_library();
        assert_eq!(s.brush_library().shown, eraser_held);
        s.show_brush_collection(erasers);
        assert_eq!(s.brush_library().selected, None);
        s.tap_tool(Tool::Brush);
        s.open_brush_library();
        assert_eq!((s.brush_library().shown, s.brush_library().selected), (brushes, None));
        s.tap_tool(Tool::Eraser);
        s.open_brush_library();
        assert_eq!(s.brush_library().shown, erasers);
        assert_eq!(s.with(|st| st.editor.held_brushes()), held);
        // the smudge tool still opens on its own brush's
        s.tap_tool(Tool::Smudge);
        s.open_brush_library();
        let smudge_held = s.brush_library().shown;
        assert_eq!(Some(smudge_held), s.with(|st| st.editor.brush_place().map(|(c, _)| c as u32)));
        // kept between runs
        let _ = s.save();
        let again = Session::new();
        open(&again);
        for (tool, shown) in [(Tool::Brush, brushes), (Tool::Eraser, erasers), (Tool::Smudge, smudge_held)] {
            again.tap_tool(tool);
            again.open_brush_library();
            assert_eq!(again.brush_library().shown, shown, "{tool:?}");
        }
        // a collection a tool showed, deleted: it shows the one after
        again.tap_tool(Tool::Eraser);
        let made = again.new_collection();
        assert_eq!(again.brush_library().shown, made);
        again.tap_tool(Tool::Brush);
        again.open_brush_library();
        assert_eq!(again.brush_library().shown, brushes + 1);
        again.tap_tool(Tool::Eraser);
        assert!(again.collection_action(made, CollectionAction::Delete));
        again.open_brush_library();
        assert_eq!(again.brush_library().shown, made);
        again.tap_tool(Tool::Brush);
        again.open_brush_library();
        assert_eq!(again.brush_library().shown, brushes);
        drop(again);
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_pictures_wanted_first_are_drawn_ahead_on_a_thread_of_their_own() {
        // a tool holding Oil Paint: its collection (Paint) opens first, with its weaves and gauze
        let s = Session::new();
        s.open_brush_library();
        let paint = s.brush_library().shown;
        s.pick_brush(3);
        assert_eq!(s.brush_library().brushes[3].name, "Oil Paint");
        let pictures = s.with(|st| first_pictures(&st.editor));
        for id in [textures::SWIRL, textures::BASKET_WEAVE, textures::FINE_WEAVE, textures::GAUZE, textures::PEBBLE] {
            assert!(pictures.iter().any(|p| p == id), "{id}: {pictures:?}");
        }
        assert!(pictures.len() < 16, "each once: {pictures:?}");
        let started = std::time::Instant::now();
        draw_ahead(pictures.clone()).unwrap().join().unwrap();
        let ahead = started.elapsed();
        // then each is there at once (the library's previews and the first stroke wait for none)
        let started = std::time::Instant::now();
        for id in &pictures {
            assert!(!textures::find(id).unwrap().pixels().is_empty());
        }
        let after = started.elapsed();
        println!("the Paint collection's pictures drawn ahead in {ahead:?}, then taken in {after:?}");
        assert!(after.as_secs_f64() < 0.005, "{after:?}");
        assert!(s.brush_preview(paint, 3, 250, 80).is_some());
    }

    #[test]
    fn a_long_collections_brush_column_scrolls_within_it_and_opens_on_the_brush_held() {
        // 22 cells of 80 in a column 879 tall: 881 to scroll
        assert_eq!(brush_list_scroll(22, 879.0, 5000.0), 881.0);
        assert_eq!(brush_list_scroll(22, 879.0, -40.0), 0.0);
        assert_eq!(brush_list_scroll(22, 879.0, f32::NAN), 0.0);
        assert_eq!(brush_list_scroll(8, 879.0, 100.0), 0.0, "a short collection doesn't scroll");
        // the brush held far down is shown whole at the column's foot; one above at its top; one in
        // view leaves it
        assert_eq!(brush_list_reveal(22, 879.0, 0.0, 15), 16.0 * 80.0 - 879.0);
        assert_eq!(brush_list_reveal(22, 879.0, 401.0, 3), 240.0);
        assert_eq!(brush_list_reveal(22, 879.0, 401.0, 8), 401.0);
        assert_eq!(brush_list_reveal(22, 879.0, 0.0, 99), 881.0);
        // the Legacy collection is that long: a tool holding its last brush opens the library on it
        let s = Session::new();
        s.open_brush_library();
        let legacy = s.brush_library().collections.len() as u32 - 1;
        s.show_brush_collection(legacy);
        assert_eq!(s.brush_library().brushes.len(), 22);
        s.pick_brush(21);
        s.open_brush_library();
        let lib = s.brush_library();
        assert_eq!((lib.shown, lib.selected), (legacy, Some(21)));
        assert_eq!(brush_list_reveal(22, 879.0, 0.0, 21), 881.0);
    }

    #[test]
    fn many_collections_scroll_within_their_column_and_the_one_shown_is_in_sight() {
        // 30 rows of 40 in a column 739 tall: 461 to scroll
        assert_eq!(collection_list_scroll(30, 739.0, 5000.0), 461.0);
        assert_eq!(collection_list_scroll(30, 739.0, -40.0), 0.0);
        assert_eq!(collection_list_scroll(30, 739.0, f32::NAN), 0.0);
        assert_eq!(collection_list_scroll(9, 739.0, 100.0), 0.0, "a few collections don't scroll");
        assert_eq!(collection_list_scroll(3, -5.0, 500.0), 120.0, "no room for the column");
        // the last whole at the column's foot, one above at its top, one in view as it is
        assert_eq!(collection_list_reveal(30, 739.0, 0.0, 29), 461.0);
        assert_eq!(collection_list_reveal(30, 739.0, 461.0, 2), 80.0);
        assert_eq!(collection_list_reveal(30, 739.0, 100.0, 10), 100.0);
        assert_eq!(collection_list_reveal(30, 739.0, f32::NAN, 10), 400.0);
        // one made while the column is scrolled to its end is the one shown, at its top: in sight
        let s = Session::new();
        s.show_brush_collection(s.brush_library().collections.len() as u32 - 1);
        let made = s.new_collection();
        let lib = s.brush_library();
        assert_eq!((made, lib.shown), (0, 0));
        assert_eq!(collection_list_reveal(lib.collections.len() as u32, 200.0, 5000.0, lib.shown), 0.0);
    }

    #[test]
    fn a_brush_folder_kept_before_the_stock_sets_is_written_back_whole_and_the_tools_keep_their_brushes() {
        let dir = std::env::temp_dir().join(format!("tooncraft-brush-folder-earlier-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // an earlier version's library: a brush of the user's added to Inking, the Pencil changed;
        // the brush tool holding the Marker, the eraser the Hard Round, the smudge tool the user's
        let mut before = crate::brushes::earlier_collections();
        let mut mine = tooncraft_engine::brush::BrushSettings::new_brush();
        mine.id = "3c8d5e2a-1b4f-4e6d-9a7c-2f1e0d9c8b7a".into();
        mine.name = "Mine".into();
        before[1].brushes.insert(0, mine.clone());
        before[0].brushes[0].spacing = 0.27;
        crate::brushes::keep_as_earlier(&dir, &before);
        let held =
            serde_json::json!({"v": 1, "held": ["tooncraft.brush.marker", "tooncraft.brush.hard_round", mine.id]});
        std::fs::write(dir.join("held.json"), held.to_string()).unwrap();

        let s = Session::new();
        s.set_brush_folder(dir.to_string_lossy().into_owned());
        // written back at once as the stock sets' library
        let list: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("library.json")).unwrap()).unwrap();
        assert_eq!(list["v"], serde_json::json!(crate::brushes::LIBRARY_VERSION));
        assert!(!dir.join("tooncraft.brushes.sketching.tsbrushes").exists());
        let names =
            |s: &Session| -> Vec<String> { s.brush_library().collections.iter().map(|c| c.name.clone()).collect() };
        assert_eq!(names(&s).first().map(String::as_str), Some("Inking"));
        assert_eq!(names(&s).last().map(String::as_str), Some("Legacy"));
        assert_eq!(names(&s).len(), 10);
        // each tool still holds its brush, in the collection it is in now
        let shown = |s: &Session, tool: Tool| {
            s.tap_tool(tool);
            s.open_brush_library();
            let lib = s.brush_library();
            let name = lib.selected.and_then(|i| lib.brushes.get(i as usize)).map(|b| b.name.clone());
            (lib.collections[lib.shown as usize].name.clone(), name)
        };
        for s in [&s, &{
            let again = Session::new();
            again.set_brush_folder(dir.to_string_lossy().into_owned());
            again
        }] {
            assert_eq!(shown(s, Tool::Brush), ("Inking".into(), Some("Marker".into())));
            assert_eq!(shown(s, Tool::Eraser), ("Legacy".into(), Some("Hard Round".into())));
            assert_eq!(shown(s, Tool::Smudge), ("Inking".into(), Some("Mine".into())));
            // the changed Pencil kept its change, in Legacy
            let lib = s.brush_library();
            let legacy = lib.collections.len() as u32 - 1;
            s.show_brush_collection(legacy);
            assert_eq!(s.brush_library().brushes[0].name, "Pencil");
            assert!(s.brush_file(legacy, 0).is_some());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
