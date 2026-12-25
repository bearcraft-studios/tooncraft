//! The panels' small pictures (the layers' thumbnails, the brush library's previews) as textures,
//! made by the core away from this thread: a row lacking its picture, or showing an older one, asks
//! for it and shows what it had (or its empty place) meanwhile.

use std::collections::HashMap;

use egui::{ColorImage, TextureHandle, TextureOptions, Ui};
use tooncraft_core::Session;
use tooncraft_core::pictures::{PanelPictures, PictureKey};

/// How many are kept at most, the least recently shown let go first.
const KEPT: usize = 300;

/// A picture kept: the version and size it was made at, and when it was last shown.
struct Kept {
    version: u64,
    size: [u32; 2],
    texture: TextureHandle,
    shown: u64,
}

/// The pictures kept, each by its layer's id, or by its brush's version (so that brushes moved about
/// the library keep theirs).
#[derive(Default)]
pub struct PanelThumbs {
    kept: HashMap<u64, Kept>,
    /// Those the rows drawn since the last [`PanelThumbs::ask`] lack, top first.
    wanted: Vec<(PictureKey, u64)>,
    /// Counts the pictures looked up.
    clock: u64,
}

/// The size `key`'s picture is asked for at.
fn size(key: &PictureKey) -> [u32; 2] {
    match *key {
        PictureKey::Layer { width, height, .. }
        | PictureKey::BoundLayer { width, height, .. }
        | PictureKey::Brush { width, height, .. }
        | PictureKey::Clip { width, height, .. }
        | PictureKey::Marker { width, height, .. } => [width, height],
        PictureKey::Drawing { .. } | PictureKey::Group { .. } => [0, 0],
    }
}

impl PanelThumbs {
    /// What there is of picture `key` for layer `id` (a brush: its version): the one made at
    /// `version`, or an older one; it is wanted when it isn't that one.
    pub fn picture(&mut self, id: u64, key: PictureKey, version: u64) -> Option<TextureHandle> {
        self.clock += 1;
        let clock = self.clock;
        let had = self.kept.get_mut(&id);
        if had.as_ref().is_none_or(|k| k.version != version || k.size != size(&key)) {
            self.wanted.push((key, version));
        }
        had.map(|k| {
            k.shown = clock;
            k.texture.clone()
        })
    }

    /// Keeps the pictures the core made for `panel` since last time (before its rows are drawn).
    pub fn take(&mut self, ui: &Ui, session: &Session, panel: PanelPictures) {
        for m in session.take_panel_pictures(panel) {
            let id = match m.key {
                PictureKey::Layer { layer, .. } | PictureKey::BoundLayer { layer, .. } => layer,
                _ => m.version,
            };
            let Some(t) = m.picture else { continue };
            let image = ColorImage::from_rgba_premultiplied([t.width as usize, t.height as usize], &t.pixels);
            let texture = ui.ctx().load_texture(format!("{panel:?} {id}"), image, TextureOptions::LINEAR);
            self.clock += 1;
            self.kept.insert(id, Kept { version: m.version, size: size(&m.key), texture, shown: self.clock });
        }
        if self.kept.len() > KEPT {
            // the least recently shown quarter goes
            let mut shown: Vec<u64> = self.kept.values().map(|k| k.shown).collect();
            shown.sort_unstable();
            let cut = shown.get(self.kept.len() - KEPT + KEPT / 4).copied().unwrap_or(0);
            self.kept.retain(|_, k| k.shown > cut);
        }
    }

    /// Asks for the pictures `panel`'s rows lacked as they were drawn, the last row's first, as the
    /// latest asked for is made first; draws again while any are coming.
    pub fn ask(&mut self, ui: &Ui, session: &Session, panel: PanelPictures) {
        for (key, version) in self.wanted.drain(..).rev() {
            session.want_picture(key, version);
        }
        if session.panel_pictures_pending(panel) {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
        }
    }

    /// Lets every picture go (the screen's scale changed).
    pub fn clear(&mut self) {
        self.kept.clear();
    }

    /// How many are kept.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.kept.len()
    }
}
