//! The palettes the colour picker lists, app-wide: our own to start with (Basic, Skin, Greys),
//! the current one (its slots show under the Classic, Wheel and Values pages), and those the user
//! adds, renames, fills, imports and deletes. They are kept in a palette folder as palette files
//! and a library file naming them in order, with the recent colours in a palette file of their
//! own and the picker's last page; each file is written beside, then moved over the old one.

use std::path::Path;

use serde_json::Value;
use tooncraft_engine::palette::{self, LibraryFile, Palette, Swatch};
use tooncraft_engine::projfile;

use crate::colours::ColourTab;

/// The ids of our own palettes, and the recent colours' palette (never listed).
const BASIC: &str = "tooncraft.palette.basic";
const SKIN: &str = "tooncraft.palette.skin";
const GREYS: &str = "tooncraft.palette.greys";
const DEFAULT_IDS: [&str; 3] = [BASIC, SKIN, GREYS];
pub const RECENT_ID: &str = "tooncraft.palette.recent";
const RECENT_NAME: &str = "Recent";
/// The name a new palette takes.
const NEW_NAME: &str = "New Palette";

/// Our default palettes' colours (our own choice, made from simple rules: ten hues strong, light
/// and dark; skin tones light to deep; neutral, warm and cool greys).
const BASIC_COLOURS: [u32; 30] = [
    0xEB1313, 0xEB6213, 0xEBAA13, 0xEBE313, 0x6DEB13, 0x13EB6D, 0x13E3EB, 0x1377EB, 0x4913EB, 0xEB13EB, //
    0xFF9E9E, 0xFFC29E, 0xFFE29E, 0xFFFC9E, 0xC6FF9E, 0x9EFFC6, 0x9EFCFF, 0x9ECBFF, 0xB69EFF, 0xFF9EFF, //
    0x850707, 0x853507, 0x855F07, 0x858007, 0x3B8507, 0x07853B, 0x078085, 0x074185, 0x260785, 0x850785,
];
const SKIN_COLOURS: [u32; 30] = [
    0xFFEEE0, 0xFDE8DA, 0xFBE3D3, 0xF9DDCC, 0xF7D7C6, 0xF5D2BF, 0xF3CCB9, 0xF1C5B2, 0xEFBFAC, 0xEDB9A6, //
    0xE6BC9C, 0xDFB293, 0xD8A98A, 0xD1A082, 0xCA9679, 0xC48D71, 0xBD846A, 0xB67C62, 0xAF735B, 0xA86B54, //
    0x996D50, 0x8E6348, 0x835940, 0x795039, 0x6E4732, 0x633E2C, 0x583526, 0x4E2D20, 0x43261A, 0x381F15,
];
const GREY_COLOURS: [u32; 30] = [
    0xFFFFFF, 0xE3E3E3, 0xC6C6C6, 0xAAAAAA, 0x8E8E8E, 0x717171, 0x555555, 0x393939, 0x1C1C1C, 0x000000, //
    0xF5E9D7, 0xDDD2C2, 0xC5BBAD, 0xADA498, 0x948D83, 0x7C766D, 0x645F58, 0x4C4843, 0x34322E, 0x1C1B19, //
    0xD3E1F5, 0xBECBDD, 0xA9B5C5, 0x949EAD, 0x808894, 0x6B727C, 0x565C64, 0x42464C, 0x2D3034, 0x181A1C,
];

/// Our palettes as the app starts with them.
pub fn default_palettes() -> Vec<Palette> {
    vec![
        Palette::with_colours(BASIC, "Basic", &BASIC_COLOURS),
        Palette::with_colours(SKIN, "Skin", &SKIN_COLOURS),
        Palette::with_colours(GREYS, "Greys", &GREY_COLOURS),
    ]
}

/// What a palette's menu offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum PaletteAction {
    SetAsCurrent,
    Rename,
    Share,
    Import,
    Delete,
}

impl PaletteAction {
    pub fn label(self) -> &'static str {
        match self {
            PaletteAction::SetAsCurrent => "Set as Current",
            PaletteAction::Rename => "Rename",
            PaletteAction::Share => "Share",
            PaletteAction::Import => "Import",
            PaletteAction::Delete => "Delete",
        }
    }

    pub fn icon(self) -> crate::icons::Icon {
        use crate::icons::Icon;
        match self {
            PaletteAction::SetAsCurrent => Icon::ActionSelect,
            PaletteAction::Rename => Icon::ActionRename,
            PaletteAction::Share => Icon::ActionShare,
            PaletteAction::Import => Icon::ActionImport,
            PaletteAction::Delete => Icon::Trash,
        }
    }
}

#[uniffi::export]
pub fn palette_action_label(action: PaletteAction) -> String {
    action.label().to_owned()
}

#[uniffi::export]
pub fn palette_action_icon(action: PaletteAction) -> crate::icons::Icon {
    action.icon()
}

/// Why a palette file couldn't be taken in.
#[derive(Debug, PartialEq, Eq, uniffi::Error)]
pub enum PaletteError {
    /// Not a palette file.
    NotAPalette { reason: String },
}

impl std::fmt::Display for PaletteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PaletteError::NotAPalette { reason } => write!(f, "not a palette: {reason}"),
        }
    }
}

/// The palettes listed, which is current, and the library file's keys this app doesn't know.
#[derive(Clone, Debug, PartialEq)]
pub struct PaletteLibrary {
    pub palettes: Vec<Palette>,
    current: usize,
    extra: serde_json::Map<String, Value>,
}

impl Default for PaletteLibrary {
    fn default() -> Self {
        PaletteLibrary { palettes: default_palettes(), current: 0, extra: serde_json::Map::new() }
    }
}

impl PaletteLibrary {
    pub fn current_index(&self) -> usize {
        self.current.min(self.palettes.len().saturating_sub(1))
    }

    pub fn current(&self) -> Option<&Palette> {
        self.palettes.get(self.current_index())
    }

    pub fn get_mut(&mut self, i: usize) -> Option<&mut Palette> {
        self.palettes.get_mut(i)
    }

    /// Makes palette `i` the current one.
    pub fn select(&mut self, i: usize) -> bool {
        if i >= self.palettes.len() || i == self.current_index() {
            return false;
        }
        self.current = i;
        true
    }

    /// Whether palette `i` can be deleted: any but ours.
    pub fn can_delete(&self, i: usize) -> bool {
        self.palettes.get(i).is_some_and(|p| !DEFAULT_IDS.contains(&p.id.as_str()))
    }

    /// The menu of palette `i`: Set as Current unless it is current, Rename, Share, Import, and
    /// Delete for any palette but ours.
    pub fn actions(&self, i: usize) -> Vec<PaletteAction> {
        use PaletteAction as A;
        if i >= self.palettes.len() {
            return Vec::new();
        }
        let mut out = Vec::new();
        if i != self.current_index() {
            out.push(A::SetAsCurrent);
        }
        out.extend([A::Rename, A::Share, A::Import]);
        if self.can_delete(i) {
            out.push(A::Delete);
        }
        out
    }

    /// Adds an empty palette at the top and makes it current; returns its place (the first).
    pub fn add(&mut self) -> usize {
        self.palettes.insert(0, Palette::new(projfile::random_uuid(), NEW_NAME));
        self.current = 0;
        0
    }

    /// Renames palette `i` to `name` as typed.
    pub fn rename(&mut self, i: usize, name: &str) -> bool {
        match self.palettes.get_mut(i) {
            Some(p) if p.name != name => {
                p.name = name.to_owned();
                true
            }
            _ => false,
        }
    }

    /// Deletes palette `i` (never one of ours); the first palette becomes current if it was the
    /// current one, and a new palette takes the place of the last one. Returns the deleted
    /// palette.
    pub fn delete(&mut self, i: usize) -> Option<Palette> {
        if !self.can_delete(i) {
            return None;
        }
        let mut i = i;
        if self.palettes.len() == 1 {
            self.add();
            i += 1;
        }
        let current = self.current_index();
        let gone = self.palettes.remove(i);
        self.current = match current.cmp(&i) {
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => current - 1,
            std::cmp::Ordering::Less => current,
        };
        Some(gone)
    }

    /// Takes in a palette file's `bytes` as a new palette at the top, made current; it keeps the
    /// file's id unless a palette here has it already (then it gets one of its own). Returns its
    /// place (the first).
    pub fn import(&mut self, bytes: &[u8]) -> Result<usize, PaletteError> {
        let v: Value = serde_json::from_slice(bytes)
            .map_err(|e| PaletteError::NotAPalette { reason: format!("not JSON: {e}") })?;
        let mut p =
            palette::read(&v).ok_or_else(|| PaletteError::NotAPalette { reason: "no colours list".to_owned() })?;
        let taken = |id: &str| id.trim().is_empty() || id == RECENT_ID || self.palettes.iter().any(|q| q.id == id);
        if taken(&p.id) {
            p.id = projfile::random_uuid();
        }
        self.palettes.insert(0, p);
        self.current = 0;
        Ok(0)
    }

    /// Moves the colour in slot `from` of palette `i` to slot `to` (a drag): the colours from
    /// there on move along into the next empty slot.
    pub fn move_slot(&mut self, i: usize, from: usize, to: usize) -> bool {
        self.palettes.get_mut(i).is_some_and(|p| p.move_slot(from, to))
    }

    fn library_file(&self) -> LibraryFile {
        LibraryFile {
            palettes: self.palettes.iter().map(|p| p.id.clone()).collect(),
            current: self.current().map(|p| p.id.clone()),
            extra: self.extra.clone(),
        }
    }
}

/// What the delete alert asks about palette `name`.
pub fn delete_message(name: &str) -> String {
    format!("Are you sure you want to delete the palette \u{201C}{name}\u{201D}? This can't be undone.")
}

/// A file name for an id: its letters, digits, dots, dashes and underscores.
fn file_name(id: &str) -> String {
    let safe: String =
        id.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
    format!("{}.palette", if safe.is_empty() { "unnamed" } else { &safe })
}

/// A palette's file name for sharing: its name, the characters a file name can't hold made `_`.
pub fn share_file_name(name: &str) -> String {
    let safe: String =
        name.trim().chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
    format!("{}.palette", if safe.is_empty() { "Palette" } else { &safe })
}

/// What the palette folder holds, as read.
pub struct Kept {
    pub library: PaletteLibrary,
    /// The recent colours (or gradients' stops), newest first (none when nothing was kept yet).
    pub recent: Option<Vec<Swatch>>,
    pub tab: Option<ColourTab>,
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Reads the palette folder `dir`: our palettes when nothing is kept there yet; the palettes there
/// are files of when the library file can't be read; palettes the library names but whose files are
/// gone are skipped, and ours are always there (as they were, at the end, when missing).
pub fn load(dir: &Path) -> Kept {
    let recent = read_json(&dir.join(file_name(RECENT_ID))).as_ref().and_then(palette::read).map(|p| p.swatches());
    let tab = read_json(&dir.join(PICKER_FILE))
        .and_then(|v| v.get("tab").and_then(Value::as_str).and_then(ColourTab::from_key));
    let list = read_json(&dir.join(LIBRARY_FILE)).as_ref().and_then(palette::read_library);
    // the library file lost: every palette there is a file of
    let there = if list.is_none() { files_there(dir) } else { Vec::new() };
    if list.is_none() && there.is_empty() {
        return Kept { library: PaletteLibrary::default(), recent, tab };
    }
    let lib = list.unwrap_or_else(|| {
        log::warn!("the palettes' list can't be read: made again from the {} palettes there", there.len());
        palette::LibraryFile { palettes: there, ..palette::LibraryFile::default() }
    });
    let defaults = default_palettes();
    let palettes: Vec<Palette> = lib
        .palettes
        .iter()
        .filter(|id| id.as_str() != RECENT_ID)
        .filter_map(|id| {
            let read = read_json(&dir.join(file_name(id))).as_ref().and_then(palette::read).map(|mut p| {
                // the file's id may differ from its name in the library: the library's wins
                p.id = id.clone();
                p
            });
            read.or_else(|| defaults.iter().find(|d| &d.id == id).cloned())
        })
        .collect();
    // ours are always there: any missing go at the end
    let mut palettes = palettes;
    for d in defaults {
        if !palettes.iter().any(|p| p.id == d.id) {
            palettes.push(d);
        }
    }
    let current = lib.current.and_then(|c| palettes.iter().position(|p| p.id == c)).unwrap_or(0);
    Kept { library: PaletteLibrary { palettes, current, extra: lib.extra }, recent, tab }
}

pub(crate) const LIBRARY_FILE: &str = "paletteLibrary.json";
const PICKER_FILE: &str = "picker.json";

fn write_json(dir: &Path, name: &str, v: &Value) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let bytes = serde_json::to_vec_pretty(v).map_err(std::io::Error::other)?;
    crate::write_whole(&dir.join(name), &bytes)
}

/// The palettes there are files of in `dir` (the recent colours aside), by id, in order.
fn files_there(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".palette").map(str::to_owned))
        .filter(|id| !id.starts_with('.') && id != RECENT_ID)
        .collect();
    out.sort();
    out
}

/// Writes the library file. A palette it named that `lib` doesn't know but whose file is there (one
/// deleted has its file taken away first) is another window's, or couldn't be read: it stays named.
pub fn save_library(dir: &Path, lib: &PaletteLibrary) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    crate::held::shared(dir, || {
        let mut file = lib.library_file();
        let there = read_json(&dir.join(LIBRARY_FILE)).as_ref().and_then(palette::read_library);
        let named = there.map_or_else(|| files_there(dir), |l| l.palettes);
        let known: std::collections::HashSet<String> = lib.palettes.iter().map(|p| file_name(&p.id)).collect();
        // (new palettes go in at the top)
        let another = |id: &String| !known.contains(&file_name(id)) && dir.join(file_name(id)).is_file();
        file.palettes.splice(0..0, named.into_iter().filter(another));
        write_json(dir, LIBRARY_FILE, &palette::write_library(&file))
    })
}

/// Writes palette `p`'s file.
pub fn save_palette(dir: &Path, p: &Palette) -> std::io::Result<()> {
    write_json(dir, &file_name(&p.id), &palette::write(p))
}

/// Removes palette `id`'s file (gone already is fine).
pub fn remove_palette(dir: &Path, id: &str) -> std::io::Result<()> {
    match std::fs::remove_file(dir.join(file_name(id))) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Writes the recent colours and gradients (newest first) as a palette file.
pub fn save_recent(dir: &Path, colours: &[Swatch]) -> std::io::Result<()> {
    let mut p = Palette::new(RECENT_ID, RECENT_NAME);
    p.slots = colours.iter().take(p.capacity).map(|c| Some(c.clone())).collect();
    save_palette(dir, &p)
}

/// Writes the picker's last page.
pub fn save_tab(dir: &Path, tab: ColourTab) -> std::io::Result<()> {
    write_json(dir, PICKER_FILE, &serde_json::json!({"v": 1, "tab": tab.key()}))
}

/// Everything the palette folder keeps, written at once (the first time a folder is used).
pub fn save_all(dir: &Path, lib: &PaletteLibrary) -> std::io::Result<()> {
    for p in &lib.palettes {
        save_palette(dir, p)?;
    }
    save_library(dir, lib)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tooncraft_engine::colour::Rgba;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("tooncraft-palettes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn names(lib: &PaletteLibrary) -> Vec<&str> {
        lib.palettes.iter().map(|p| p.name.as_str()).collect()
    }

    #[test]
    fn our_palettes_are_full_distinct_and_named_plainly() {
        let p = default_palettes();
        let names: Vec<&str> = p.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Basic", "Skin", "Greys"]);
        for pal in &p {
            let mut c: Vec<u32> = pal.slot_colours().into_iter().flatten().collect();
            assert_eq!(c.len(), 30, "{}", pal.name);
            c.sort_unstable();
            c.dedup();
            assert_eq!(c.len(), 30, "{}", pal.name);
        }
    }

    #[test]
    fn palettes_are_added_at_the_top_renamed_set_as_current_and_deleted() {
        use PaletteAction as A;
        let mut lib = PaletteLibrary::default();
        assert_eq!(lib.current().map(|p| p.name.as_str()), Some("Basic"));
        // ours: no Delete
        assert_eq!(lib.actions(0), [A::Rename, A::Share, A::Import]);
        assert_eq!(lib.actions(1), [A::SetAsCurrent, A::Rename, A::Share, A::Import]);
        assert!(lib.actions(9).is_empty());
        assert!(lib.delete(0).is_none());
        // a new palette: at the top, empty, current
        assert_eq!(lib.add(), 0);
        assert_eq!(names(&lib), ["New Palette", "Basic", "Skin", "Greys"]);
        assert_eq!(lib.current_index(), 0);
        assert!(lib.palettes[0].slot_colours().iter().all(Option::is_none));
        assert_eq!(lib.actions(0), [A::Rename, A::Share, A::Import, A::Delete]);
        lib.add();
        assert_eq!(names(&lib)[..2], ["New Palette", "New Palette"]);
        assert_ne!(lib.palettes[0].id, lib.palettes[1].id);
        // renamed as typed
        assert!(lib.rename(0, "Sky"));
        assert!(!lib.rename(0, "Sky"));
        assert!(lib.rename(1, " Sea"));
        assert_eq!(names(&lib)[..2], ["Sky", " Sea"]);
        assert!(lib.select(3));
        assert!(!lib.select(3));
        // deleting one above the current keeps the same palette current
        lib.delete(0);
        assert_eq!(lib.current().map(|p| p.name.as_str()), Some("Skin"));
        // deleting the current one makes the first current
        lib.select(0);
        lib.delete(0);
        assert_eq!(names(&lib), ["Basic", "Skin", "Greys"]);
        assert_eq!(lib.current_index(), 0);
    }

    #[test]
    fn deleting_the_only_palette_leaves_a_new_one() {
        let mut lib = PaletteLibrary::default();
        lib.add();
        lib.palettes.retain(|p| p.name == "New Palette");
        lib.rename(0, "Only");
        assert!(lib.delete(0).is_some());
        assert_eq!(names(&lib), ["New Palette"]);
        assert_eq!(lib.current_index(), 0);
    }

    #[test]
    fn a_palette_file_is_imported_at_the_top_as_the_current_palette() {
        let mut lib = PaletteLibrary::default();
        let bytes = br##"{"v":1,"id":"theirs","name":"Theirs","capacity":30,"colors":[{"hex":"#112233"}]}"##;
        assert_eq!(lib.import(bytes).unwrap(), 0);
        assert_eq!(lib.current_index(), 0);
        let p = &lib.palettes[0];
        assert_eq!(
            (p.id.as_str(), p.name.as_str(), p.colour(0).map(Rgba::rgb_hex)),
            ("theirs", "Theirs", Some(0x112233))
        );
        // the same file again: an id of its own
        lib.import(bytes).unwrap();
        assert_ne!(lib.palettes[0].id, "theirs");
        let ours = br##"{"id":"tooncraft.palette.basic","name":"Basic","colors":[]}"##;
        lib.import(ours).unwrap();
        assert_ne!(lib.palettes[0].id, BASIC);
        assert!(lib.can_delete(0));
        assert!(matches!(lib.import(b"not json"), Err(PaletteError::NotAPalette { .. })));
        assert!(lib.import(b"{\"name\":\"x\"}").is_err());
        assert_eq!(share_file_name("A/B: c"), "A_B_ c.palette");
        assert_eq!(share_file_name("  "), "Palette.palette");
        assert!(delete_message("Sky").contains("\u{201C}Sky\u{201D}"));
    }

    /// Two windows keep their palettes in the same folder: one made in each is there, one deleted
    /// is gone. A list that can't be read is made again from the palettes there.
    #[test]
    fn a_palette_made_in_another_window_stays_and_a_lost_list_is_made_again() {
        let dir = temp_dir("windows");
        save_all(&dir, &PaletteLibrary::default()).unwrap();
        let (mut one, mut other) = (load(&dir).library, load(&dir).library);
        let add = |lib: &mut PaletteLibrary, name: &str| {
            let i = lib.add();
            lib.rename(i, name);
            save_palette(&dir, &lib.palettes[i]).unwrap();
            save_library(&dir, lib).unwrap();
            i
        };
        add(&mut one, "One");
        let i = add(&mut other, "Other");
        assert_eq!(names(&load(&dir).library)[..2], ["One", "Other"]);
        let gone = other.delete(i).unwrap();
        remove_palette(&dir, &gone.id).unwrap();
        save_library(&dir, &other).unwrap();
        assert_eq!(names(&load(&dir).library)[..2], ["One", "Basic"]);
        std::fs::write(dir.join(LIBRARY_FILE), b"{cut").unwrap();
        assert!(names(&load(&dir).library).contains(&"One"));
        // (this window never knew of it)
        save_library(&dir, &other).unwrap();
        assert!(names(&load(&dir).library).contains(&"One"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_folder_keeps_palettes_the_current_one_recent_colours_and_the_page() {
        let dir = temp_dir("keep");
        let kept = load(&dir);
        assert_eq!(kept.library, PaletteLibrary::default());
        assert!(kept.recent.is_none() && kept.tab.is_none());
        let mut lib = kept.library;
        let i = lib.add();
        lib.get_mut(i).unwrap().set(2, Rgba::from_rgb_hex(0xABCDEF));
        lib.rename(i, "Mine");
        save_all(&dir, &lib).unwrap();
        save_recent(&dir, &[Swatch::new(Rgba::from_rgb_hex(0x010203)), Swatch::new(Rgba::WHITE)]).unwrap();
        save_tab(&dir, ColourTab::Values).unwrap();
        assert!(dir.join(LIBRARY_FILE).exists());
        let again = load(&dir);
        assert_eq!(names(&again.library), ["Mine", "Basic", "Skin", "Greys"]);
        assert_eq!(again.library.current().map(|p| p.name.as_str()), Some("Mine"));
        assert_eq!(again.library.current().and_then(|p| p.colour(2)).map(Rgba::rgb_hex), Some(0xABCDEF));
        assert_eq!(again.recent.unwrap().iter().map(|c| c.rgb_hex()).collect::<Vec<_>>(), [0x010203, 0xFFFFFF]);
        assert_eq!(again.tab, Some(ColourTab::Values));
        // a palette whose file is gone is skipped; ours always come back
        let id = lib.palettes[i].id.clone();
        remove_palette(&dir, &id).unwrap();
        remove_palette(&dir, SKIN).unwrap();
        assert_eq!(names(&load(&dir).library), ["Basic", "Skin", "Greys"]);
        // a library without ours gets them at the end
        std::fs::write(dir.join(LIBRARY_FILE), br#"{"v":1,"currentPalette":"x","palettes":["x"]}"#).unwrap();
        save_palette(&dir, &Palette::new("x", "X")).unwrap();
        let again = load(&dir);
        assert_eq!(names(&again.library), ["X", "Basic", "Skin", "Greys"]);
        // a damaged library: the palettes there are files of, ours at the end where one's is gone; with
        // no palette there, ours
        std::fs::write(dir.join(LIBRARY_FILE), b"{{").unwrap();
        assert_eq!(names(&load(&dir).library), ["Basic", "Greys", "X", "Skin"]);
        for id in [BASIC, GREYS, "x"] {
            remove_palette(&dir, id).unwrap();
        }
        assert_eq!(load(&dir).library, PaletteLibrary::default());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
