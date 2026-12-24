//! The brush library in its folder: `library.json` lists the collections' ids, each collection is
//! `<id>.tsbrushes` listing its brushes' ids, each brush `<id>.tsbrush`.
//!
//! Two windows of the app may keep their brushes in the same folder: each writes what changed in
//! it alone, into what the folder holds by then, never its whole library over the other's. And
//! what can't be read is never taken for gone: its files stay, and are found again.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde_json::Value;
use tooncraft_engine::brush::{BrushSettings, file};

use super::{
    BrushLibrary, Collection, DEFAULTS, LEGACY_COLLECTION, LEGACY_GROUPS, LIBRARY_VERSION, UNNAMED,
    USER_COLLECTION_ICON, file_name, write_json,
};

const LIST: &str = "library.json";
const BRUSH: &str = "tsbrush";
const COLLECTION: &str = "tsbrushes";

/// A file of the folder, as found.
enum Found {
    Missing,
    /// There, but it can't be read now, or not as what it should be.
    Unreadable,
    Json(Value),
}

fn look(path: &Path) -> Found {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_or(Found::Unreadable, Found::Json),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Found::Missing,
        Err(_) => Found::Unreadable,
    }
}

/// The names of the files in `dir` ending in `ext`, without it, in order.
fn stems(dir: &Path, ext: &str) -> Vec<String> {
    let ending = format!(".{ext}");
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_string_lossy().strip_suffix(&ending).map(str::to_owned))
        .filter(|n| !n.starts_with('.'))
        .collect();
    out.sort();
    out
}

/// The brushes of `library` by their ids.
fn by_id(library: &BrushLibrary) -> HashMap<&str, &BrushSettings> {
    library.collections.iter().flat_map(|c| &c.brushes).map(|b| (b.id.as_str(), b)).collect()
}

/// What the brush folder holds.
pub(super) struct Folder {
    pub(super) library: BrushLibrary,
    /// An earlier version kept it (see [`BrushLibrary::load_kept`]).
    pub(super) earlier: bool,
    /// The brushes of the library that have no file there (ours, as they ship).
    missing: HashSet<String>,
    /// Brushes a collection names (its id, theirs) whose files are there but can't be read.
    unread: Vec<(String, String)>,
    /// The collections of an earlier version, by id, whose brushes Legacy holds from here on.
    folded: Vec<String>,
}

impl Folder {
    pub(super) fn read(dir: &Path) -> Folder {
        let (ids, earlier) = match look(&dir.join(LIST)) {
            Found::Json(list) => {
                let earlier = list.get("v").and_then(Value::as_i64).unwrap_or(1) < LIBRARY_VERSION;
                let ids = list.get("collections").and_then(Value::as_array);
                (ids.into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).collect(), earlier)
            }
            // the list lost: every collection there is a file of
            Found::Missing | Found::Unreadable => found_collections(dir),
        };
        let mut out = Folder {
            library: BrushLibrary { collections: Vec::new() },
            earlier,
            missing: HashSet::new(),
            unread: Vec::new(),
            folded: Vec::new(),
        };
        // the collections the app ships, by id: the stock sets and Legacy now, and those our brushes
        // from before shipped in
        let known = |id: &str| DEFAULTS.collections.iter().chain(LEGACY_GROUPS.iter()).find(|d| d.id == id);
        let mut named: HashSet<String> = HashSet::new();
        // the first collection whose own file is lost: brushes no other names come back in it
        let mut lost: Option<usize> = None;
        for id in ids {
            let shipped = known(&id);
            let kept = match look(&dir.join(file_name(&id, COLLECTION))) {
                Found::Json(v) => file::read_collection(&v),
                _ => None,
            };
            if kept.is_none() {
                log::warn!("a brush collection's file can't be read: made again from the brushes there");
                lost.get_or_insert(out.library.collections.len());
            }
            let c = kept.unwrap_or_else(|| file::CollectionFile {
                id: id.clone(),
                name: shipped.map_or(UNNAMED, |d| d.name.as_str()).to_owned(),
                brushes: shipped.map(|d| d.brushes.iter().map(|b| b.id.clone()).collect()).unwrap_or_default(),
            });
            let mut brushes = Vec::with_capacity(c.brushes.len());
            for bid in c.brushes {
                named.insert(file_name(&bid, BRUSH));
                let found = look(&dir.join(file_name(&bid, BRUSH)));
                let gone = matches!(found, Found::Missing);
                let read = if let Found::Json(v) = &found { file::read(v) } else { None };
                match read.or_else(|| BrushLibrary::factory(&bid)) {
                    Some(b) => {
                        if gone {
                            out.missing.insert(b.id.clone());
                        }
                        brushes.push(b);
                    }
                    None if !gone => out.unread.push((c.id.clone(), bid)),
                    None => {}
                }
            }
            out.library.collections.push(Collection {
                id: c.id,
                name: if c.name.is_empty() { shipped.map(|d| d.name.clone()).unwrap_or_default() } else { c.name },
                icon: shipped.map_or(USER_COLLECTION_ICON, |d| d.icon),
                brushes,
            });
        }
        if let Some(c) = lost.and_then(|at| out.library.collections.get_mut(at)) {
            let unnamed = stems(dir, BRUSH).into_iter().map(|s| format!("{s}.{BRUSH}")).filter(|n| !named.contains(n));
            // (ours come back where they ship)
            let back = unnamed
                .filter_map(|n| match look(&dir.join(n)) {
                    Found::Json(v) => file::read(&v),
                    _ => None,
                })
                .filter(|b| BrushLibrary::factory(&b.id).is_none());
            c.brushes.splice(0..0, back);
            // one of the user's nothing was found for is gone
            if c.brushes.is_empty() && known(&c.id).is_none() {
                let gone = c.id.clone();
                out.library.collections.retain(|c| c.id != gone);
            }
        }
        if out.library.collections.is_empty() {
            let library = BrushLibrary::defaults();
            let missing = by_id(&library)
                .into_keys()
                .filter(|id| !dir.join(file_name(id, BRUSH)).exists())
                .map(str::to_owned)
                .collect();
            return Folder { library, earlier, missing, unread: out.unread, folded: Vec::new() };
        }
        if out.earlier {
            let before: Vec<String> = out.library.collections.iter().map(|c| c.id.clone()).collect();
            out.library.join_stock_sets();
            let stays = |id: &String| out.library.collections.iter().any(|c| c.id == *id);
            out.folded = before.into_iter().filter(|id| !stays(id)).collect();
            // (what couldn't be read of them is named with them)
            for (of, _) in out.unread.iter_mut().filter(|(of, _)| out.folded.contains(of)) {
                LEGACY_COLLECTION.clone_into(of);
            }
            let files: HashSet<String> = stems(dir, BRUSH).into_iter().collect();
            let has = |id: &str| file_name(id, BRUSH).strip_suffix(".tsbrush").is_some_and(|s| files.contains(s));
            out.missing = by_id(&out.library).into_keys().filter(|id| !has(id)).map(str::to_owned).collect();
        }
        out
    }

    /// Writes `now` into the folder this was read from, each file beside and moved over: the brushes
    /// that differ and the collections first, the list naming them last (so a library cut short
    /// keeps its last whole list, whose files are all still there). Then the files of what `since`
    /// or the folder held and `now` doesn't go, and those of the collections folded into Legacy (a
    /// list lost later would bring them back beside it); no other file does.
    pub(super) fn put(&self, dir: &Path, now: &BrushLibrary, since: &BrushLibrary) -> std::io::Result<()> {
        let there = by_id(&self.library);
        for c in &now.collections {
            for b in &c.brushes {
                if self.missing.contains(&b.id) || there.get(b.id.as_str()) != Some(&b) {
                    write_json(dir, &file_name(&b.id, BRUSH), &file::write(b))?;
                }
            }
            // (those that couldn't be read stay named: they may be another time)
            let unread = self.unread.iter().filter(|(of, _)| *of == c.id).map(|(_, id)| id.clone());
            let entry = file::CollectionFile {
                id: c.id.clone(),
                name: c.name.clone(),
                brushes: c.brushes.iter().map(|b| b.id.clone()).chain(unread).collect(),
            };
            write_json(dir, &file_name(&c.id, COLLECTION), &file::write_collection(&entry))?;
        }
        let ids: Vec<&str> = now.collections.iter().map(|c| c.id.as_str()).collect();
        write_json(dir, LIST, &serde_json::json!({"v": LIBRARY_VERSION, "collections": ids}))?;
        let files = |l: &BrushLibrary| -> HashSet<String> {
            let collections = l.collections.iter().map(|c| file_name(&c.id, COLLECTION));
            collections.chain(by_id(l).into_keys().map(|id| file_name(id, BRUSH))).collect()
        };
        let kept = files(now);
        let mut held = files(since);
        held.extend(files(&self.library));
        held.extend(self.folded.iter().map(|id| file_name(id, COLLECTION)));
        for name in held.difference(&kept) {
            match std::fs::remove_file(dir.join(name)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        Ok(())
    }
}

/// The collections there are files of in `dir`, when the list naming them is lost: the user's, then
/// ours in their order; and whether an earlier version kept them (none of the stock sets among
/// them). None in a folder never used.
fn found_collections(dir: &Path) -> (Vec<String>, bool) {
    let mut ids: Vec<String> = stems(dir, COLLECTION)
        .into_iter()
        .map(|stem| match look(&dir.join(format!("{stem}.{COLLECTION}"))) {
            Found::Json(v) => file::read_collection(&v).map_or(stem, |c| c.id),
            _ => stem,
        })
        .collect();
    if ids.is_empty() {
        return (ids, false);
    }
    log::warn!("the brush library's list can't be read: made again from the {} collections there", ids.len());
    let ours = |id: &str| DEFAULTS.collections.iter().position(|d| d.id == id);
    let earlier = !ids.iter().any(|id| ours(id).is_some());
    ids.sort_by_key(|id| ours(id).map_or(0, |i| i + 1));
    if !earlier {
        ids.retain(|id| ours(id).is_none());
        ids.extend(DEFAULTS.collections.iter().map(|d| d.id.clone()));
    }
    (ids, earlier)
}

/// What changed in this window from `since` to `ours`, made to what the folder holds now (`there`):
/// brushes and collections made here go in, those deleted here go, names and settings changed here
/// are taken; all else is as the other windows left it. What one window deleted and another changed
/// stays, as changed.
fn merged(since: &BrushLibrary, ours: &BrushLibrary, there: &BrushLibrary) -> BrushLibrary {
    if there == since {
        return ours.clone();
    }
    let mut out = there.clone();
    let (was, is) = (by_id(since), by_id(ours));
    let collection = |l: &BrushLibrary, id: &str| l.collections.iter().position(|c| c.id == id);
    for c in &mut out.collections {
        c.brushes.retain(|b| is.contains_key(b.id.as_str()) || was.get(b.id.as_str()) != Some(&b));
    }
    out.collections
        .retain(|c| !c.brushes.is_empty() || collection(since, &c.id).is_none() || collection(ours, &c.id).is_some());
    for (place, c) in ours.collections.iter().enumerate() {
        let before = collection(since, &c.id).and_then(|i| since.collections.get(i));
        let renamed = before.is_none_or(|b| b.name != c.name);
        let changed = |b: &BrushSettings| was.get(b.id.as_str()) != Some(&b);
        let at = match collection(&out, &c.id) {
            Some(at) => at,
            // deleted by another window, nothing changed in it here
            None if !renamed && !c.brushes.iter().any(changed) => continue,
            None => {
                let at = place.min(out.collections.len());
                out.collections.insert(at, Collection { brushes: Vec::new(), ..c.clone() });
                at
            }
        };
        let held: HashSet<String> = by_id(&out).into_keys().map(str::to_owned).collect();
        for (i, b) in c.brushes.iter().enumerate().filter(|(_, b)| changed(b)) {
            if held.contains(&b.id) {
                if let Some(theirs) = out.find(&b.id).and_then(|(c, i)| out.get_mut(c, i)) {
                    theirs.clone_from(b);
                }
            } else if let Some(into) = out.collections.get_mut(at) {
                into.brushes.insert(i.min(into.brushes.len()), b.clone());
            }
        }
        if renamed && let Some(into) = out.collections.get_mut(at) {
            into.name.clone_from(&c.name);
        }
    }
    if out.collections.is_empty() { ours.clone() } else { out }
}

impl BrushLibrary {
    /// Keeps in `dir` (made if missing) what changed here since `since`, the library as this window
    /// last read or kept it there: put into what the folder holds now, which another window may have
    /// added to meanwhile. What the folder holds then (none while some of it can't be read).
    pub fn keep(&self, dir: &Path, since: &BrushLibrary) -> std::io::Result<Option<BrushLibrary>> {
        std::fs::create_dir_all(dir)?;
        crate::held::shared(dir, || {
            let there = Folder::read(dir);
            let now = merged(since, self, &there.library);
            there.put(dir, &now, since)?;
            Ok(there.unread.is_empty().then_some(now))
        })
    }
}
