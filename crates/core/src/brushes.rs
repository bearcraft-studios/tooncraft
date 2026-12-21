//! The brush library: collections of brushes (the stock sets and our brushes from before in the
//! Legacy collection, and the user's changes kept in a folder of brush files), and which brush each
//! brush tool holds.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use tooncraft_engine::brush::textures::{self, TextureKind};
use tooncraft_engine::brush::{BrushMode, BrushSettings, file, pack};
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::paint::{PaintMode, StrokePaint};
use tooncraft_engine::raster::Raster;

use crate::icons::Icon;

mod legacy;

/// A collection: its id, name, icon and brushes in order.
#[derive(Clone, Debug, PartialEq)]
pub struct Collection {
    pub id: String,
    pub name: String,
    pub icon: Icon,
    pub brushes: Vec<BrushSettings>,
}

/// Every collection, in the library's order.
#[derive(Clone, Debug, PartialEq)]
pub struct BrushLibrary {
    pub collections: Vec<Collection>,
}

/// The name of a new brush or collection.
pub const UNNAMED: &str = "Unnamed";

/// A collection the user made or imported shows a paintbrush.
pub const USER_COLLECTION_ICON: Icon = Icon::CollectionBrush;

/// The default brush of each brush tool: the brush, the eraser and the smudge tool (stock brushes).
pub const DEFAULT_BRUSH: &str = crate::stock_brushes::DEFAULT_BRUSH;
pub const DEFAULT_ERASER: &str = crate::stock_brushes::DEFAULT_ERASER;
pub const DEFAULT_SMUDGE: &str = crate::stock_brushes::DEFAULT_SMUDGE;

/// The collection holding our brushes from before the stock sets, after them.
pub const LEGACY_COLLECTION: &str = "tooncraft.brushes.legacy";
pub const LEGACY_NAME: &str = "Legacy";

/// The version of the library's list (`library.json`) written: 2 since the stock sets (a list of
/// version 1, or none, is an earlier version's).
pub const LIBRARY_VERSION: i64 = 2;

/// The library a new user starts with, made once.
static DEFAULTS: LazyLock<BrushLibrary> = LazyLock::new(|| {
    let mut collections = crate::stock::sets();
    collections.push(Collection {
        id: LEGACY_COLLECTION.to_owned(),
        name: LEGACY_NAME.to_owned(),
        icon: Icon::CollectionTexture,
        brushes: legacy::collections().into_iter().flat_map(|c| c.brushes).collect(),
    });
    BrushLibrary { collections }
});

/// The collections our brushes from before shipped in (a library kept by an earlier version still
/// names them).
static LEGACY_GROUPS: LazyLock<Vec<Collection>> = LazyLock::new(legacy::collections);

impl BrushLibrary {
    /// The library a new user starts with: the stock sets in order, then our brushes from before in
    /// the Legacy collection.
    pub fn defaults() -> BrushLibrary {
        DEFAULTS.clone()
    }

    /// Where the brush of `id` is: its collection and place in it.
    pub fn find(&self, id: &str) -> Option<(usize, usize)> {
        self.collections
            .iter()
            .enumerate()
            .find_map(|(c, col)| col.brushes.iter().position(|b| b.id == id).map(|b| (c, b)))
    }

    pub fn get(&self, collection: usize, index: usize) -> Option<&BrushSettings> {
        self.collections.get(collection)?.brushes.get(index)
    }

    pub fn get_mut(&mut self, collection: usize, index: usize) -> Option<&mut BrushSettings> {
        self.collections.get_mut(collection)?.brushes.get_mut(index)
    }

    /// The brush of `id` as it ships (for Reset), if it is one of ours: a stock brush or one of our
    /// brushes from before.
    pub fn factory(id: &str) -> Option<BrushSettings> {
        let (c, b) = DEFAULTS.find(id)?;
        DEFAULTS.get(c, b).cloned()
    }

    /// Whether the collection of `id` is one the app ships (it can't be deleted): a stock set, the
    /// Legacy collection, or one our brushes from before shipped in (kept by a user who changed it).
    pub fn is_shipped_collection(id: &str) -> bool {
        DEFAULTS.collections.iter().chain(LEGACY_GROUPS.iter()).any(|c| c.id == id)
    }

    /// A new brush with the new-brush settings at the top of collection `c`; its place.
    pub fn new_brush(&mut self, c: usize) -> Option<usize> {
        let col = self.collections.get_mut(c)?;
        let mut b = BrushSettings::new_brush();
        b.id = tooncraft_engine::projfile::random_uuid();
        UNNAMED.clone_into(&mut b.name);
        col.brushes.insert(0, b);
        Some(0)
    }

    /// A new empty collection at the top of the library.
    pub fn new_collection(&mut self) -> usize {
        self.collections.insert(
            0,
            Collection {
                id: tooncraft_engine::projfile::random_uuid(),
                name: UNNAMED.to_owned(),
                icon: USER_COLLECTION_ICON,
                brushes: Vec::new(),
            },
        );
        0
    }

    /// A copy of brush `i` of collection `c` (its settings and name, an id of its own) right
    /// after it; its place.
    pub fn duplicate_brush(&mut self, c: usize, i: usize) -> Option<usize> {
        let col = self.collections.get_mut(c)?;
        let mut copy = col.brushes.get(i)?.clone();
        copy.id = tooncraft_engine::projfile::random_uuid();
        col.brushes.insert(i + 1, copy);
        Some(i + 1)
    }

    /// Deletes brush `i` of collection `c`; never one the app ships.
    pub fn delete_brush(&mut self, c: usize, i: usize) -> bool {
        let Some(col) = self.collections.get_mut(c) else { return false };
        if col.brushes.get(i).is_none_or(|b| BrushLibrary::factory(&b.id).is_some()) {
            return false;
        }
        col.brushes.remove(i);
        true
    }

    /// Renames brush `i` of collection `c` (a blank name is refused).
    pub fn rename_brush(&mut self, c: usize, i: usize, name: &str) -> bool {
        let name = name.trim();
        match self.get_mut(c, i) {
            Some(b) if !name.is_empty() && b.name != name => {
                name.clone_into(&mut b.name);
                true
            }
            _ => false,
        }
    }

    /// Puts brush `i` of collection `c` back as it ships; a brush of the user's has nothing to go
    /// back to.
    pub fn reset_brush(&mut self, c: usize, i: usize) -> bool {
        let Some(b) = self.get_mut(c, i) else { return false };
        match BrushLibrary::factory(&b.id) {
            Some(shipped) if shipped != *b => {
                *b = shipped;
                true
            }
            _ => false,
        }
    }

    /// A copy of collection `c` with copies of all its brushes (ids of their own, names kept) at
    /// the top of the library.
    pub fn duplicate_collection(&mut self, c: usize) -> Option<usize> {
        let mut copy = self.collections.get(c)?.clone();
        copy.id = tooncraft_engine::projfile::random_uuid();
        for b in &mut copy.brushes {
            b.id = tooncraft_engine::projfile::random_uuid();
        }
        self.collections.insert(0, copy);
        Some(0)
    }

    /// Deletes collection `c` and its brushes; never one the app ships, nor the last one.
    pub fn delete_collection(&mut self, c: usize) -> bool {
        let shipped = self.collections.get(c).is_none_or(|col| BrushLibrary::is_shipped_collection(&col.id));
        if shipped || self.collections.len() <= 1 {
            return false;
        }
        self.collections.remove(c);
        true
    }

    /// Renames collection `c` (a blank name is refused).
    pub fn rename_collection(&mut self, c: usize, name: &str) -> bool {
        let name = name.trim();
        match self.collections.get_mut(c) {
            Some(col) if !name.is_empty() && col.name != name => {
                name.clone_into(&mut col.name);
                true
            }
            _ => false,
        }
    }

    /// Adds what a brush file held, each brush with an id of its own: a collection as a new one
    /// (named as it was, or `file_stem`) at the top of the library (`at_top`: the common image
    /// editors' brush files) or at its end (brush and collection files), brushes alone at the top
    /// of collection `into`. Where the first brush landed.
    pub fn import(&mut self, held: pack::Pack, file_stem: &str, into: usize, at_top: bool) -> Option<(usize, usize)> {
        let mut brushes = held.brushes;
        if brushes.is_empty() {
            return None;
        }
        for b in &mut brushes {
            b.id = tooncraft_engine::projfile::random_uuid();
        }
        match held.collection {
            Some(name) => {
                let stem = file_stem.trim();
                let name = if !name.trim().is_empty() {
                    name.trim().to_owned()
                } else if !stem.is_empty() {
                    stem.to_owned()
                } else {
                    UNNAMED.to_owned()
                };
                let at = if at_top { 0 } else { self.collections.len() };
                self.collections.insert(
                    at,
                    Collection {
                        id: tooncraft_engine::projfile::random_uuid(),
                        name,
                        icon: USER_COLLECTION_ICON,
                        brushes,
                    },
                );
                Some((at, 0))
            }
            None => {
                let c = into.min(self.collections.len().checked_sub(1)?);
                let col = self.collections.get_mut(c)?;
                for (k, b) in brushes.into_iter().enumerate() {
                    col.brushes.insert(k, b);
                }
                Some((c, 0))
            }
        }
    }

    /// The library as kept in `dir`: `library.json` lists the collections' ids, each collection
    /// is `<id>.tsbrushes` listing its brushes' ids, each brush `<id>.tsbrush`. A brush or
    /// collection that can't be read keeps our default (or is left out); with no list the
    /// defaults stand. A library an earlier version kept is brought up to the stock sets (see
    /// [`BrushLibrary::load_kept`]).
    pub fn load(dir: &Path) -> BrushLibrary {
        BrushLibrary::load_kept(dir).0
    }

    /// The library as kept in `dir` (see [`BrushLibrary::load`]), and whether an earlier version
    /// kept it: then the stock sets join it, after the user's collections, and the collections our
    /// brushes from before shipped in go into the Legacy collection at its end, as a new library
    /// has them. Only those left as they shipped go (under their own name, holding nothing but
    /// brushes that shipped in them); a collection the user renamed or added brushes to stays where
    /// it was. Every brush keeps its id, its changes and its place for the tools holding it. The
    /// caller writes such a library back whole ([`BrushLibrary::save`]).
    pub fn load_kept(dir: &Path) -> (BrushLibrary, bool) {
        let read = |name: String| -> Option<serde_json::Value> {
            let bytes = std::fs::read(dir.join(name)).ok()?;
            serde_json::from_slice(&bytes).ok()
        };
        let Some(list) = read("library.json".into()) else { return (BrushLibrary::defaults(), false) };
        let earlier = list.get("v").and_then(serde_json::Value::as_i64).unwrap_or(1) < LIBRARY_VERSION;
        let ids: Vec<String> = list
            .get("collections")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        // the collections the app ships, by id: the stock sets and Legacy now, and those our brushes
        // from before shipped in
        let known = |id: &str| DEFAULTS.collections.iter().chain(LEGACY_GROUPS.iter()).find(|d| d.id == id);
        let mut collections = Vec::new();
        for id in ids {
            let Some(c) = read(file_name(&id, "tsbrushes")).as_ref().and_then(file::read_collection) else {
                if let Some(d) = known(&id) {
                    collections.push(d.clone());
                }
                continue;
            };
            let shipped = known(&id);
            let brushes = c
                .brushes
                .iter()
                .filter_map(|bid| {
                    read(file_name(bid, "tsbrush")).as_ref().and_then(file::read).or_else(|| BrushLibrary::factory(bid))
                })
                .collect();
            collections.push(Collection {
                id: c.id.clone(),
                name: if c.name.is_empty() { shipped.map(|d| d.name.clone()).unwrap_or_default() } else { c.name },
                icon: shipped.map_or(USER_COLLECTION_ICON, |d| d.icon),
                brushes,
            });
        }
        if collections.is_empty() {
            return (BrushLibrary::defaults(), earlier);
        }
        let mut lib = BrushLibrary { collections };
        if earlier {
            lib.join_stock_sets();
        }
        (lib, earlier)
    }

    /// Brings a library an earlier version kept up to the stock sets (see
    /// [`BrushLibrary::load_kept`]).
    fn join_stock_sets(&mut self) {
        let as_shipped = |c: &Collection| {
            LEGACY_GROUPS.iter().any(|g| {
                g.id == c.id && g.name == c.name && c.brushes.iter().all(|b| g.brushes.iter().any(|s| s.id == b.id))
            })
        };
        let (folded, kept): (Vec<Collection>, Vec<Collection>) =
            std::mem::take(&mut self.collections).into_iter().partition(as_shipped);
        self.collections = kept;
        let mut legacy: Vec<BrushSettings> = folded.into_iter().flat_map(|c| c.brushes).collect();
        // brushes from before that no collection holds any more come back into it, in their order
        for b in LEGACY_GROUPS.iter().flat_map(|g| &g.brushes) {
            if self.find(&b.id).is_none() && !legacy.iter().any(|l| l.id == b.id) {
                legacy.push(b.clone());
            }
        }
        // the stock sets after the user's collections, then Legacy (each only if the library
        // doesn't hold it already)
        for set in &DEFAULTS.collections {
            if self.collections.iter().any(|c| c.id == set.id) {
                continue;
            }
            if set.id == LEGACY_COLLECTION {
                self.collections.push(Collection { brushes: std::mem::take(&mut legacy), ..set.clone() });
            } else {
                let fresh: Vec<BrushSettings> =
                    set.brushes.iter().filter(|b| self.find(&b.id).is_none()).cloned().collect();
                self.collections.push(Collection { brushes: fresh, ..set.clone() });
            }
        }
    }

    /// Keeps the library in `dir` (made if missing), each file written beside and moved over: the
    /// brushes and collections first, the list naming them last (so a library cut short keeps its
    /// last whole list, whose files are all still there), then the files nothing names any more go.
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        for c in &self.collections {
            for b in &c.brushes {
                write_json(dir, &file_name(&b.id, "tsbrush"), &file::write(b))?;
            }
            let entry = file::CollectionFile {
                id: c.id.clone(),
                name: c.name.clone(),
                brushes: c.brushes.iter().map(|b| b.id.clone()).collect(),
            };
            write_json(dir, &file_name(&c.id, "tsbrushes"), &file::write_collection(&entry))?;
        }
        let ids: Vec<&str> = self.collections.iter().map(|c| c.id.as_str()).collect();
        write_json(dir, "library.json", &serde_json::json!({"v": LIBRARY_VERSION, "collections": ids}))?;
        // the files of brushes and collections no longer in the library go (only ours, here)
        let kept: std::collections::HashSet<String> = self
            .collections
            .iter()
            .map(|c| file_name(&c.id, "tsbrushes"))
            .chain(self.collections.iter().flat_map(|c| c.brushes.iter().map(|b| file_name(&b.id, "tsbrush"))))
            .collect();
        for entry in std::fs::read_dir(dir)?.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let ours = name.ends_with(".tsbrush") || name.ends_with(".tsbrushes");
            if ours && !name.starts_with('.') && !kept.contains(&name) && entry.path().is_file() {
                std::fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }
}

/// A file name for an id: its letters, digits, dots, dashes and underscores.
fn file_name(id: &str, ext: &str) -> String {
    let safe: String =
        id.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
    format!("{}.{ext}", if safe.is_empty() { "unnamed" } else { &safe })
}

fn write_json(dir: &Path, name: &str, v: &serde_json::Value) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(v).map_err(std::io::Error::other)?;
    let path: PathBuf = dir.join(name);
    let beside = dir.join(format!(".{name}.new"));
    crate::write_beside(&beside, &path, &bytes)
}

/// A brush's preview: a white stroke across a picture `width` × `height` pixels, thinning at its
/// ends, drawn by the brush itself. Premultiplied RGBA, row by row.
pub fn preview(b: &BrushSettings, width: u32, height: u32) -> Vec<u8> {
    preview_by(b, width, height, None)
}

/// A brush's preview (see [`preview`]), drawn by the brush engine outside the app that made it
/// (`engines`, a plugin's) while that is on.
pub(crate) fn preview_by(
    b: &BrushSettings,
    width: u32,
    height: u32,
    engines: Option<&dyn crate::editor::outside::StrokeEngines>,
) -> Vec<u8> {
    let (w, h) = (width.clamp(1, 2048), height.clamp(1, 2048));
    let mut raster = Raster::new(w, h);
    let size = h as f32 * 0.24;
    let colours =
        tooncraft_engine::brush::stroke::Colours { primary: Rgba::WHITE, secondary: Rgba::from_rgb_hex(0x9D9D9D) };
    let start = crate::editor::outside::EngineStart {
        colour: colours.primary,
        secondary: colours.secondary,
        size,
        start_size: b.size_px(b.default_size),
        strength: 1.0,
        tool: 0,
        pointer: 1,
        seed: 1,
        turn: 0.0,
        canvas: [w as f32, h as f32],
    };
    let engine = engines.and_then(|e| e.stroke(b, &start));
    let mut settings = engine.as_ref().map_or_else(|| b.clone(), |e| e.brush.clone());
    settings.smoothing = 0.0;
    let mut builder = tooncraft_engine::brush::StrokeBuilder::new(&settings, size, colours, 1);
    // (an engine's eraser or smudge shows what it lays, there being nothing under it here)
    let mut paint = StrokePaint::new(&raster, Rgba::WHITE, 1.0, &settings, PaintMode::Paint);
    if let Some(e) = engine {
        paint = paint.with_tips(e.tips, e.second_tips).building(e.build, e.second_build);
        builder = builder.with_engine(e.engine);
    }
    let steps = 48;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let x = w as f32 * (0.07 + 0.86 * t);
        let y = h as f32 * (0.36 - 0.12 * (t * std::f32::consts::TAU).sin());
        // pressure rises and falls along the stroke
        let pressure = (t * std::f32::consts::PI).sin().powf(0.6).max(0.05);
        let dabs = builder.add(tooncraft_engine::brush::Sample::new(x, y, pressure));
        let r = paint.add_dabs(&dabs);
        paint.apply(&mut raster, r);
    }
    let r = paint.add_dabs(&builder.finish());
    paint.apply(&mut raster, r);
    raster.read_rect(raster.bounds())
}

/// Whether the picture of `kind` that `id` names is there to draw with.
fn has_picture(id: &str, kind: TextureKind) -> bool {
    textures::find(id).is_some_and(|t| t.kind == kind)
}

/// What `brush` lays, for a stroke's line in the log: its mode, the shape it stamps (a stock one by
/// its name, an imported one never by its own) or that a hard round stands in for one that is
/// missing, and the engine that made it.
pub(crate) fn tip_words(brush: &BrushSettings) -> String {
    let mut words = match brush.mode {
        BrushMode::VectorShape => "vector shapes".to_owned(),
        BrushMode::VectorStroke => "vector strokes".to_owned(),
        BrushMode::Pixel => match textures::find(&brush.shape).filter(|t| t.kind == TextureKind::Shape) {
            Some(t) if t.id.starts_with("tooncraft.") => format!("the shape “{}”", t.name),
            Some(_) => "an imported shape".to_owned(),
            None => "a hard round, as its shape's picture is missing".to_owned(),
        },
    };
    if brush.mode == BrushMode::Pixel && !has_picture(&brush.grain, TextureKind::Grain) {
        words.push_str(", plain, as its grain's picture is missing");
    }
    if let Some(engine) = crate::plugins::engines::Binding::of(brush) {
        words.push_str(&format!(", made by {}", engine.key));
    }
    words
}

/// Tells the log which brushes of `library` name a picture that isn't there (a hard round or a plain
/// grain stands in for it), the first few by name.
pub(crate) fn tell_missing_pictures(library: &BrushLibrary) {
    let missing: Vec<&str> = library
        .collections
        .iter()
        .flat_map(|c| &c.brushes)
        .filter(|b| b.mode == BrushMode::Pixel)
        .filter(|b| !has_picture(&b.shape, TextureKind::Shape) || !has_picture(&b.grain, TextureKind::Grain))
        .map(|b| b.name.as_str())
        .collect();
    if missing.is_empty() {
        return;
    }
    let named = missing.iter().take(8).map(|n| format!("“{n}”")).collect::<Vec<_>>().join(", ");
    let text = format!("brushes whose picture is missing, a plain one in its place: {} ({named})", missing.len());
    crate::applog::work::told("brushes", true, &text);
}

/// Our collections as an earlier version shipped them (for tests).
#[cfg(test)]
pub(crate) fn earlier_collections() -> Vec<Collection> {
    legacy::collections()
}

/// Keeps `collections` in `dir` as an earlier version kept a library (for tests): its list (version
/// 1), each collection's file and each brush's.
#[cfg(test)]
pub(crate) fn keep_as_earlier(dir: &Path, collections: &[Collection]) {
    std::fs::create_dir_all(dir).unwrap();
    let ids: Vec<&str> = collections.iter().map(|c| c.id.as_str()).collect();
    write_json(dir, "library.json", &serde_json::json!({"v": 1, "collections": ids})).unwrap();
    for c in collections {
        let entry = file::CollectionFile {
            id: c.id.clone(),
            name: c.name.clone(),
            brushes: c.brushes.iter().map(|b| b.id.clone()).collect(),
        };
        write_json(dir, &file_name(&c.id, "tsbrushes"), &file::write_collection(&entry)).unwrap();
        for b in &c.brushes {
            write_json(dir, &file_name(&b.id, "tsbrush"), &file::write(b)).unwrap();
        }
    }
}

#[cfg(test)]
mod tests;
