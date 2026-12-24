//! Clips' thumbnails kept from one save to the next. A save draws the thumbnail of each clip that
//! changed since the file was read, on the processor; one the file read had none of (a clip made
//! since, or taken in from another project) counts as changed until the project is opened again.
//! Drawn again at every save, a pack of a hundred and sixty clips taken into the Library held each
//! save of a phone for over two minutes, and leaving the project with it. So each save hands the
//! next the thumbnails it wrote, each with what it was drawn from, and the next writes one again
//! while that is all the same; and an import hands the first save the thumbnails its file came
//! with.

use std::collections::HashMap;
use std::sync::Arc;

use super::ids::{FileIds, Kind};
use crate::project::{Clip, Id, Project};
use crate::raster::Raster;
use crate::symbol::SharedClip;

/// A clip's thumbnail (the file's PNG), and what it was drawn from: the clip on its canvas, and
/// every symbol clip it shows (and those show, in turn) on theirs.
#[derive(Clone, Debug)]
pub struct SavedThumbnail {
    from: Vec<(SharedClip, (u32, u32))>,
    png: Arc<Vec<u8>>,
}

impl SavedThumbnail {
    /// `png`, clip `clip`'s thumbnail on a canvas of `size` as `p` holds it now (`shared`: the
    /// clip as `p` shares it, a symbol's; a scene's is copied).
    fn new(
        p: &Project,
        clip: &Clip,
        shared: Option<&SharedClip>,
        size: (u32, u32),
        png: Arc<Vec<u8>>,
    ) -> SavedThumbnail {
        let own = shared.cloned().unwrap_or_else(|| SharedClip::from(clip.clone()));
        let mut from = vec![(own, size)];
        from.extend(shown_in(p, clip).map(|s| (s.clip.clone(), (s.width, s.height))));
        SavedThumbnail { from, png }
    }

    /// Whether clip `clip` on a canvas of `size` shows in `p` now as it did when this was drawn:
    /// itself and every symbol clip it shows the same, on canvases of the same sizes.
    fn shows(&self, p: &Project, clip: &Clip, shared: Option<&SharedClip>, size: (u32, u32)) -> bool {
        let Some(((own, own_size), rest)) = self.from.split_first() else { return false };
        if *own_size != size || !same(clip, shared, own) {
            return false;
        }
        let mut rest = rest.iter();
        shown_in(p, clip).all(|s| {
            rest.next()
                .is_some_and(|(was, was_size)| (s.width, s.height) == *was_size && same(&s.clip, Some(&s.clip), was))
        }) && rest.next().is_none()
    }

    /// The PNG's bytes.
    pub fn png(&self) -> &Arc<Vec<u8>> {
        &self.png
    }
}

#[cfg(test)]
thread_local! {
    /// Thumbnails drawn by saves on this thread (see [`drawn_here`]).
    static DRAWN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// A save drew a clip's thumbnail on this thread (counted for the tests).
fn drew_one() {
    #[cfg(test)]
    DRAWN.with(|n| n.set(n.get() + 1));
}

/// How many thumbnails saves have drawn on this thread.
#[cfg(test)]
pub(crate) fn drawn_here() -> u64 {
    DRAWN.with(std::cell::Cell::get)
}

/// Whether clip `now` (`shared`: as its project shares it) is clip `was`: the same one shared, else
/// alike, its pictures told apart by their stamps first (a picture changed since isn't unpacked
/// to be compared: see [`Raster::stamp`]).
fn same(now: &Clip, shared: Option<&SharedClip>, was: &SharedClip) -> bool {
    if shared.is_some_and(|s| s.shares(was)) {
        return true;
    }
    stamps(now).eq(stamps(was)) && *now == **was
}

/// The symbol clips `clip` of `p` shows, and those they show, in turn (each once).
fn shown_in<'p>(p: &'p Project, clip: &Clip) -> impl Iterator<Item = &'p crate::symbol::Symbol> {
    p.symbols_in(clip).into_iter().filter_map(|id| p.symbol(id))
}

/// The stamps of `clip`'s layers' pictures, in order.
fn stamps(clip: &Clip) -> impl Iterator<Item = u64> + '_ {
    clip.layers.iter().flat_map(|r| &r.drawings).flat_map(|d| &d.layers).map(|l| l.pixels.stamp())
}

/// Whether `clip` holds a picture `backed` takes.
fn holds(clip: &Clip, backed: &dyn Fn(&Raster) -> bool) -> bool {
    clip.layers.iter().flat_map(|r| &r.drawings).flat_map(|d| &d.layers).any(|l| backed(&l.pixels))
}

/// Clips' thumbnails by their clips' UUIDs (see [`SavedThumbnail`]).
#[derive(Clone, Debug, Default)]
pub struct Thumbnails {
    by_clip: HashMap<String, Arc<SavedThumbnail>>,
    /// How many of them the save that made them drew (the rest it took from the save before).
    drawn: usize,
}

impl Thumbnails {
    /// How many it holds.
    pub fn len(&self) -> usize {
        self.by_clip.len()
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.by_clip.is_empty()
    }

    /// How many of them the save that made them drew.
    pub fn drawn(&self) -> usize {
        self.drawn
    }

    /// Those of `other` too (in place of any of its own for the same clips).
    pub fn extend(&mut self, other: Thumbnails) {
        self.by_clip.extend(other.by_clip);
    }

    /// The thumbnail of clip `uuid` (`clip` of `p`, on a canvas of `size`; `shared` as for
    /// [`SavedThumbnail::new`]) while it shows as it did when the thumbnail was drawn.
    pub(super) fn current(
        &self,
        uuid: &str,
        p: &Project,
        clip: &Clip,
        shared: Option<&SharedClip>,
        size: (u32, u32),
    ) -> Option<&Arc<SavedThumbnail>> {
        self.by_clip.get(uuid).filter(|t| t.shows(p, clip, shared, size))
    }

    /// The clips they were drawn from that hold a picture `backed` takes (as drawn, before the
    /// save backed it) taken from `p` instead: the project the save wrote, which shows each of
    /// them the same (it drew or found every thumbnail it hands on from it), its pictures backed.
    pub(super) fn rebase(&mut self, p: &Project, backed: &dyn Fn(&Raster) -> bool) {
        for t in self.by_clip.values_mut() {
            if !t.from.iter().any(|(c, _)| holds(c, backed)) {
                continue;
            }
            for (c, _) in &mut Arc::make_mut(t).from {
                if !holds(c, backed) {
                    continue;
                }
                let now = match p.symbol(c.id) {
                    Some(s) => Some(s.clip.clone()),
                    None => p.scenes.iter().find(|s| s.id == c.id).map(|s| SharedClip::from(s.clone())),
                };
                if let Some(now) = now {
                    *c = now;
                }
            }
        }
    }

    /// `t` kept as clip `uuid`'s.
    pub(super) fn keep(&mut self, uuid: &str, t: Arc<SavedThumbnail>) {
        self.by_clip.insert(uuid.to_owned(), t);
    }

    /// `png`, just drawn by a save, kept as the thumbnail of clip `uuid` (as for
    /// [`SavedThumbnail::new`]) and counted.
    pub(super) fn drew(
        &mut self,
        uuid: &str,
        p: &Project,
        clip: &Clip,
        shared: Option<&SharedClip>,
        size: (u32, u32),
        png: Vec<u8>,
    ) -> Arc<SavedThumbnail> {
        drew_one();
        self.drawn += 1;
        self.made(uuid, p, clip, shared, size, Arc::new(png))
    }

    /// `png` kept as the thumbnail of clip `uuid` (as for [`SavedThumbnail::new`]).
    fn made(
        &mut self,
        uuid: &str,
        p: &Project,
        clip: &Clip,
        shared: Option<&SharedClip>,
        size: (u32, u32),
        png: Arc<Vec<u8>>,
    ) -> Arc<SavedThumbnail> {
        let t = Arc::new(SavedThumbnail::new(p, clip, shared, size, png));
        self.keep(uuid, Arc::clone(&t));
        t
    }

    /// The thumbnails the file of `src` (a project read, its ids `src`) came with for its clips
    /// now merged into `p` (`ids`: their new ids by their old; see [`Project::merge_mapped`]), each
    /// for its clip as `p` holds it now.
    pub fn merged(src: &FileIds, ids: &HashMap<Id, Id>, p: &Project) -> Thumbnails {
        let mut out = Thumbnails::default();
        let Some(pk) = src.kept().project.as_ref() else { return out };
        let canvas = (p.width, p.height);
        for (old, new) in ids {
            let Some(png) = pk.thumbnails.get(&src.uuid(Kind::Object, *old)) else { continue };
            let (clip, shared, size) = match p.symbol(*new) {
                Some(s) => (&*s.clip, Some(&s.clip), (s.width, s.height)),
                None => match p.scenes.iter().find(|c| c.id == *new) {
                    Some(c) => (c, None, canvas),
                    None => continue,
                },
            };
            out.made(&p.file.uuid(Kind::Object, *new), p, clip, shared, size, Arc::clone(png));
        }
        out
    }
}
