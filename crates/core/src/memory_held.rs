//! What the app holds of the device's memory, as far as it counts it: told in the log each time
//! the system says it is short of memory, before and after what is let go of, so a log sent
//! after the system ended the app shows what the app took and where.

use crate::Session;

/// What the app holds, bytes (none where it isn't counted or the system doesn't say).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemoryHeld {
    /// The heap, as the app's allocator counts it.
    pub heap: Option<u64>,
    /// The process's resident memory as the system counts it, and the parts of it that are the
    /// app's own (the heap among them) and files'.
    pub resident: Option<u64>,
    pub resident_own: Option<u64>,
    pub resident_files: Option<u64>,
    /// Every picture tile the heap holds, whatever holds it.
    pub tiles: u64,
    /// The project's pictures as its file packed them, and those of them unpacked.
    pub packed: u64,
    pub unpacked: u64,
    /// The pictures the undo history holds beyond the project, and those it moved to files.
    pub undo: u64,
    pub undo_files: u64,
    /// The effects' pictures kept for frames out of sight.
    pub effects: u64,
    /// The symbols' frames kept.
    pub symbol_frames: u64,
    /// The videos' decoded pictures kept.
    pub video: u64,
    /// The project's sound files, and their decoded samples.
    pub sound_files: u64,
    pub sound_samples: u64,
    /// The pictures the last save packed, kept for the next.
    pub save_packs: u64,
    /// The brushes' drawn sizes kept.
    pub brushes: u64,
}

/// `VmRSS`, `RssAnon` and `RssFile` of the process (bytes), where the system tells them.
fn resident() -> (Option<u64>, Option<u64>, Option<u64>) {
    let Ok(status) = std::fs::read_to_string("/proc/self/status") else { return (None, None, None) };
    let field = |name: &str| {
        let line = status.lines().find(|l| l.starts_with(name))?;
        line.split_whitespace().nth(1)?.parse::<u64>().ok().map(|kb| kb * 1024)
    };
    (field("VmRSS:"), field("RssAnon:"), field("RssFile:"))
}

impl MemoryHeld {
    /// As the log says it: `the heap 812 MB (1034 MB resident: 930 MB its own, 96 MB files); of
    /// it the pictures' tiles 402 MB (311 MB unpacked of 58 MB packed), undo 96 MB (0 MB in
    /// files), effects 0 MB, symbol frames 0 MB, video 0 MB, sounds 21 MB and 21 MB decoded, the
    /// last save's pictures 12 MB, brushes 3 MB`.
    pub fn line(&self) -> String {
        let mb = |b: u64| b >> 20;
        let mut line = match self.heap {
            Some(h) => format!("the heap {} MB", mb(h)),
            None => "the heap not counted".to_owned(),
        };
        if let Some(r) = self.resident {
            line.push_str(&format!(
                " ({} MB resident: {} MB its own, {} MB files)",
                mb(r),
                mb(self.resident_own.unwrap_or(0)),
                mb(self.resident_files.unwrap_or(0))
            ));
        }
        line.push_str(&format!(
            "; of it the pictures' tiles {} MB ({} MB unpacked of {} MB packed), undo {} MB ({} MB in files), effects \
             {} MB, symbol frames {} MB, video {} MB, sounds {} MB and {} MB decoded, the last save's pictures {} MB, \
             brushes {} MB",
            mb(self.tiles),
            mb(self.unpacked),
            mb(self.packed),
            mb(self.undo),
            mb(self.undo_files),
            mb(self.effects),
            mb(self.symbol_frames),
            mb(self.video),
            mb(self.sound_files),
            mb(self.sound_samples),
            mb(self.save_packs),
            mb(self.brushes)
        ));
        line
    }
}

impl Session {
    /// What the app holds now (to measure, and for the log).
    pub fn memory_held(&self) -> MemoryHeld {
        let (resident, resident_own, resident_files) = resident();
        let save_packs = self.shared.saving.try_lock().and_then(|s| s.as_ref().map(|last| last.packs.bytes() as u64));
        let mut held = self.with(|st| {
            let (sound_files, sound_samples) = st.editor.sound_bytes();
            MemoryHeld {
                undo: st.editor.undo_bytes(),
                effects: st.editor.effects_kept_bytes(),
                symbol_frames: st.editor.symbol_frames_memory().once,
                video: st.media.deck.kept_bytes() as u64,
                sound_files,
                sound_samples,
                ..MemoryHeld::default()
            }
        });
        held.heap = tooncraft_engine::memory::heap();
        held.resident = resident;
        held.resident_own = resident_own;
        held.resident_files = resident_files;
        held.tiles = tooncraft_engine::memory::tile_blocks() * tooncraft_engine::raster::TILE_BYTES as u64;
        held.packed = tooncraft_engine::unpack::packed_bytes();
        held.unpacked = tooncraft_engine::unpack::held_bytes();
        held.undo_files = tooncraft_engine::raster::stored_bytes();
        held.save_packs = save_packs.unwrap_or(0);
        held.brushes = tooncraft_engine::brush::atlas::kept_bytes() as u64;
        held
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_says_each_part_in_megabytes() {
        let held = MemoryHeld {
            heap: Some(812 << 20),
            resident: Some(1034 << 20),
            resident_own: Some(930 << 20),
            resident_files: Some(96 << 20),
            tiles: 402 << 20,
            packed: 58 << 20,
            unpacked: 311 << 20,
            undo: 96 << 20,
            sound_files: 21 << 20,
            sound_samples: 21 << 20,
            save_packs: 12 << 20,
            brushes: 3 << 20,
            ..MemoryHeld::default()
        };
        assert_eq!(
            held.line(),
            "the heap 812 MB (1034 MB resident: 930 MB its own, 96 MB files); of it the pictures' tiles 402 MB (311 MB \
             unpacked of 58 MB packed), undo 96 MB (0 MB in files), effects 0 MB, symbol frames 0 MB, video 0 MB, \
             sounds 21 MB and 21 MB decoded, the last save's pictures 12 MB, brushes 3 MB"
        );
        // where nothing is counted and the system doesn't say
        assert!(MemoryHeld::default().line().starts_with("the heap not counted; of it the pictures' tiles 0 MB"));
    }
}
