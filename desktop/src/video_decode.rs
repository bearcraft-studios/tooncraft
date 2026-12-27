//! The desktop's movie decoder, as thin as it goes: what a movie is (its size, rate, length and
//! whether it has sound) and the picture showing at a time, through Media Foundation's source
//! reader on Windows, AVFoundation's on Macs (and ffmpeg for what macOS doesn't read) and ffmpeg on
//! Linux; its sound through the sound services. The core decides which pictures are wanted and keeps
//! them.

use std::path::Path;
use std::sync::Mutex;

use tooncraft_core::{SoundSamples, VideoDecoder, VideoFacts, VideoPicture};

/// The decoder the session is given: the movies the core holds open (as many as Settings' Video
/// Decoding Memory Usage allows, the core letting go of the rest), each read forward while the
/// pictures asked for follow each other.
#[derive(Default)]
pub struct Decoder {
    open: Mutex<Vec<system::Reader>>,
}

impl VideoDecoder for Decoder {
    fn probe(&self, path: String) -> Option<VideoFacts> {
        system::probe(Path::new(&path))
    }

    fn picture(&self, path: String, seconds: f64) -> Option<VideoPicture> {
        let mut open = self.open.lock().ok()?;
        if !open.iter().any(|r| r.path == path) {
            open.push(system::Reader::open(&path)?);
        }
        open.iter_mut().find(|r| r.path == path)?.picture(seconds)
    }

    fn sound(&self, path: String) -> Option<SoundSamples> {
        crate::sound::decode(Path::new(&path)).ok()
    }

    fn close(&self, path: String) {
        if let Ok(mut open) = self.open.lock() {
            open.retain(|r| r.path != path);
        }
    }
}

/// The most rows a decoder leaves spare below a picture (its height filled out as its width is).
#[cfg(any(windows, test))]
const SPARE_ROWS: usize = 64;

/// The bytes from one row to the next of a 32-bit picture `w` × `h` lying in one run of `len`
/// bytes, top row first, whose type gives `stride` bytes a row (0: none given). Decoders fill
/// their rows out (to 16, 32 or 64 pixels) and leave spare rows below, so the picture's width
/// alone says too little: the given stride when the run is a whole number of such rows (the
/// picture's and no more than [`SPARE_ROWS`]); else the first of the rows end to end and the
/// filled-out widths the run is just the picture's rows of, then the first it is those and spare
/// rows of; failing all, the given stride or end to end where the run is long enough. None for a
/// run too short.
#[cfg(any(windows, test))]
fn row_pitch(len: usize, w: usize, h: usize, stride: usize) -> Option<usize> {
    let tight = w.checked_mul(4).filter(|t| *t > 0 && h > 0)?;
    let spare = |p: usize| {
        let rows = (p >= tight && len.is_multiple_of(p)).then(|| len / p)?;
        rows.checked_sub(h).filter(|s| *s <= SPARE_ROWS)
    };
    let holds =
        |p: usize| p >= tight && (h - 1).checked_mul(p).and_then(|n| n.checked_add(tight)).is_some_and(|n| n <= len);
    let guesses = [1usize, 16, 32, 64].map(|to| w.div_ceil(to) * to * 4);
    spare(stride)
        .map(|_| stride)
        .or_else(|| guesses.into_iter().find(|p| spare(*p) == Some(0)))
        .or_else(|| guesses.into_iter().find(|p| spare(*p).is_some()))
        .or_else(|| [stride, tight].into_iter().find(|p| holds(*p)))
}

/// A picture `w` × `h` as straight RGBA (opaque) from its rows of 32-bit BGRX (`row` gives each
/// row's bytes, top row first); none where a row is missing or short.
#[cfg(any(windows, target_os = "macos", test))]
fn straight<'a>(w: usize, h: usize, row: impl Fn(usize) -> Option<&'a [u8]>) -> Option<Vec<u8>> {
    if w == 0 || h == 0 {
        return None;
    }
    let mut out = vec![255u8; w * h * 4];
    for (y, dst) in out.chunks_exact_mut(w * 4).enumerate() {
        let line = row(y).filter(|l| l.len() >= w * 4)?;
        for (d, s) in dst.as_chunks_mut::<4>().0.iter_mut().zip(line.as_chunks::<4>().0) {
            *d = [s[2], s[1], s[0], 255];
        }
    }
    Some(out)
}

/// The same of a picture with see-through parts, from rows of 32-bit BGRA, whose colours are
/// `multiplied` with how much they cover or not.
#[cfg(any(target_os = "macos", test))]
fn see_through<'a>(w: usize, h: usize, multiplied: bool, row: impl Fn(usize) -> Option<&'a [u8]>) -> Option<Vec<u8>> {
    let mut out = straight(w, h, &row)?;
    for (y, dst) in out.chunks_exact_mut(w * 4).enumerate() {
        for (d, s) in dst.as_chunks_mut::<4>().0.iter_mut().zip(row(y)?.as_chunks::<4>().0) {
            let a = u32::from(s[3]);
            d[3] = s[3];
            if multiplied && a > 0 {
                for v in &mut d[..3] {
                    *v = ((u32::from(*v) * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
    }
    Some(out)
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod system {
    use std::path::Path;
    use std::sync::OnceLock;

    use tooncraft_core::{VideoFacts, VideoPicture, first_picture};
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::core::{GUID, HSTRING, Interface};

    /// Media Foundation, started once for the run.
    fn started() -> bool {
        static STARTED: OnceLock<bool> = OnceLock::new();
        *STARTED.get_or_init(|| {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            unsafe { MFStartup((MF_SDK_VERSION << 16) | MF_API_VERSION, MFSTARTUP_FULL) }.is_ok()
        })
    }

    const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    /// Media Foundation's time unit: 100 ns.
    const UNITS: f64 = 10_000_000.0;

    /// A movie open for its pictures, as 32-bit BGRX through the reader's own converter.
    pub struct Reader {
        pub path: String,
        reader: IMFSourceReader,
        width: u32,
        height: u32,
        fps: f64,
        /// How much later its pictures' times are than in the movie, seconds: the system goes by the
        /// edits of some movies (those in fragments), by part of others' and mostly by none.
        late: f64,
        /// How long nothing shows first, by its edits (seconds): their first picture stands till then.
        wait: f64,
        /// How long the movie is by the system (100 ns).
        long: i64,
        /// The bytes a row takes in a buffer as its type gives them (0: not given).
        stride: usize,
        /// When the last picture read starts and ends (100 ns), and the picture.
        last: Option<(i64, i64, VideoPicture)>,
    }

    /// A picture of the system's, with when it starts and ends (100 ns).
    type Timed = (i64, i64, IMFSample);

    // the reader is free-threaded; it is only ever used under the decoder's lock
    unsafe impl Send for Reader {}

    fn ratio(v: u64) -> f64 {
        let (n, d) = ((v >> 32) as f64, (v & 0xFFFF_FFFF) as f64);
        if d > 0.0 { n / d } else { 0.0 }
    }

    fn open_reader(path: &str) -> windows::core::Result<IMFSourceReader> {
        let mut attrs: Option<IMFAttributes> = None;
        unsafe { MFCreateAttributes(&mut attrs, 1)? };
        let attrs = attrs.ok_or_else(windows::core::Error::empty)?;
        unsafe { attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)? };
        let reader = unsafe { MFCreateSourceReaderFromURL(&HSTRING::from(path), &attrs)? };
        unsafe {
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(VIDEO, true)?;
            let wanted = MFCreateMediaType()?;
            wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            wanted.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader.SetCurrentMediaType(VIDEO, None, &wanted)?;
        }
        Ok(reader)
    }

    /// How long a movie is (100 ns); 0 where it isn't told.
    fn length_of(reader: &IMFSourceReader) -> i64 {
        unsafe { reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION) }
            .ok()
            .and_then(|v| u64::try_from(&v).ok())
            .map_or(0, |d| i64::try_from(d).unwrap_or(0))
    }

    pub fn probe(path: &Path) -> Option<VideoFacts> {
        if !started() {
            return None;
        }
        let path = path.to_string_lossy();
        let reader = open_reader(&path).ok()?;
        let got = unsafe { reader.GetCurrentMediaType(VIDEO).ok()? };
        let size = unsafe { got.GetUINT64(&MF_MT_FRAME_SIZE).ok()? };
        let fps = unsafe { got.GetUINT64(&MF_MT_FRAME_RATE) }.map(ratio).unwrap_or(30.0);
        let duration = length_of(&reader) as f64 / UNITS;
        let has_sound = unsafe { reader.GetNativeMediaType(AUDIO, 0) }.is_ok();
        Some(VideoFacts { width: (size >> 32) as u32, height: (size & 0xFFFF_FFFF) as u32, fps, duration, has_sound })
    }

    impl Reader {
        pub fn open(path: &str) -> Option<Reader> {
            if !started() {
                return None;
            }
            let reader = open_reader(path).ok()?;
            let got = unsafe { reader.GetCurrentMediaType(VIDEO).ok()? };
            let size = unsafe { got.GetUINT64(&MF_MT_FRAME_SIZE).ok()? };
            let fps = unsafe { got.GetUINT64(&MF_MT_FRAME_RATE) }.map(ratio).unwrap_or(30.0);
            // (the bytes a row of it takes in a buffer, where its type says)
            let stride =
                unsafe { got.GetUINT32(&MF_MT_DEFAULT_STRIDE) }.map_or(0, |v| v.cast_signed().unsigned_abs() as usize);
            let long = length_of(&reader);
            let mut reader = Reader {
                path: path.to_owned(),
                reader,
                late: 0.0,
                wait: 0.0,
                long,
                width: (size >> 32) as u32,
                height: (size & 0xFFFF_FFFF) as u32,
                fps: if fps > 0.0 { fps } else { 30.0 },
                last: None,
                stride,
            };
            // what it tells of the first picture against what the movie's edits say of it
            if let Some(first) = first_picture(Path::new(path))
                && let Some((at, ..)) = reader.next().ok().and_then(|(sample, _)| sample)
            {
                // (a unit on: it leaves off what is less than one)
                // (and where nothing shows first it goes by where the edits start, but not by that wait)
                let shows = if first.wait > 0.0 { first.kept } else { first.stored };
                (reader.late, reader.wait) = ((at + 1) as f64 / UNITS - shows, first.wait);
            }
            Some(reader)
        }

        /// The next picture the system has, with when it starts and ends, and whether that is the end
        /// of the movie.
        fn next(&self) -> windows::core::Result<(Option<Timed>, bool)> {
            let (mut flags, mut ts) = (0u32, 0i64);
            let mut sample: Option<IMFSample> = None;
            unsafe { self.reader.ReadSample(VIDEO, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))? };
            let frame = (UNITS / self.fps) as i64;
            let sample = sample.map(|s| (ts, ts + unsafe { s.GetSampleDuration() }.unwrap_or(frame).max(1), s));
            Ok((sample, flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0))
        }

        /// Goes to the key picture before `at`.
        fn seek(&mut self, at: i64) -> Option<()> {
            let pos = PROPVARIANT::from(at);
            if unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &pos) }.is_err() {
                // a movie it can't seek in (one in fragments with no index): read on from its start
                self.reader = open_reader(&self.path).ok()?;
            }
            self.last = None;
            Some(())
        }

        /// Reads on to the picture showing at `at` (100 ns), else to the last there is.
        fn read_to(&mut self, at: i64) -> Option<VideoPicture> {
            let mut passed = None;
            loop {
                let (sample, ended) = self.next().unwrap_or((None, true));
                if let Some(s) = sample {
                    passed = Some(s);
                }
                if ended || passed.as_ref().is_some_and(|(_, end, _)| *end > at) {
                    break;
                }
            }
            if let Some((start, end, sample)) = passed {
                let p = self.convert(&sample)?;
                self.last = Some((start, end, p));
            }
            self.last.as_ref().map(|l| l.2.clone())
        }

        /// The picture showing `seconds` in: read on from the last one when it is a little ahead,
        /// else from the key picture before it.
        pub fn picture(&mut self, seconds: f64) -> Option<VideoPicture> {
            // (to the nearest unit: the sum of two such times may come out just under a picture's)
            let at = ((seconds.max(self.wait) + self.late).max(0.0) * UNITS).round() as i64;
            if let Some((start, end, p)) = &self.last
                && (*start..*end).contains(&at)
            {
                return Some(p.clone());
            }
            let ahead = self.last.as_ref().is_some_and(|(start, _, _)| *start <= at && at - *start < UNITS as i64);
            if !ahead {
                self.seek(at)?;
            }
            if let Some(p) = self.read_to(at) {
                return Some(p);
            }
            // past the end there is nothing: the last picture stays, found from a little before it
            self.seek((self.long.min(at) - UNITS as i64).max(0))?;
            self.read_to(at)
        }

        /// A sample's picture as straight RGBA (opaque).
        fn convert(&self, sample: &IMFSample) -> Option<VideoPicture> {
            let (w, h) = (self.width as usize, self.height as usize);
            let buffer = unsafe { sample.ConvertToContiguousBuffer().ok()? };
            let pixels = if let Ok(two) = buffer.cast::<IMF2DBuffer>() {
                // the rows where the buffer says they lie: the first one's start and how far on
                // each next one's is
                let (mut row0, mut pitch) = (std::ptr::null_mut(), 0i32);
                unsafe { two.Lock2D(&mut row0, &mut pitch).ok()? };
                let rows = (!row0.is_null()).then(|| {
                    super::straight(w, h, |y| {
                        Some(unsafe { std::slice::from_raw_parts(row0.offset(pitch as isize * y as isize), w * 4) })
                    })
                });
                unsafe { two.Unlock2D().ok()? };
                rows.flatten()
            } else {
                // one run of bytes: its rows as far apart as its length (and its type) say, which
                // is further than the picture is wide where the decoder fills its rows out
                let (mut data, mut len) = (std::ptr::null_mut(), 0u32);
                unsafe { buffer.Lock(&mut data, None, Some(&mut len)).ok()? };
                let rows = (!data.is_null()).then(|| {
                    let data = unsafe { std::slice::from_raw_parts(data, len as usize) };
                    let pitch = super::row_pitch(data.len(), w, h, self.stride)?;
                    super::straight(w, h, |y| data.get(y * pitch..y * pitch + w * 4))
                });
                unsafe { buffer.Unlock().ok()? };
                rows.flatten()
            };
            // (a picture that could not be read shows white)
            let pixels = pixels.unwrap_or_else(|| vec![255u8; w * h * 4]);
            Some(VideoPicture { width: self.width, height: self.height, pixels, layout: Default::default() })
        }
    }
}

/// Linux: ffmpeg reads every movie.
#[cfg(not(any(windows, target_os = "macos")))]
mod system {
    pub use super::piped::{Reader, probe};
}

/// Macs: the system's own decoders, and ffmpeg for the movies they don't take where it is installed.
#[cfg(target_os = "macos")]
mod system {
    use std::path::Path;

    use tooncraft_core::{VideoFacts, VideoPicture};

    use super::{mac, piped};
    use crate::ffmpeg::kind;

    pub fn probe(path: &Path) -> Option<VideoFacts> {
        match mac::probe(path) {
            Ok(facts) => {
                log::info!("a {} movie read by the system: {}", kind(path), super::told(&facts));
                Some(facts)
            }
            Err(e) => {
                log::warn!("a {} movie the system can't read: {e}", kind(path));
                piped::probe(path)
            }
        }
    }

    enum By {
        System(mac::Reader),
        Ffmpeg(piped::Reader),
    }

    pub struct Reader {
        pub path: String,
        by: By,
    }

    impl Reader {
        pub fn open(path: &str) -> Option<Reader> {
            let by = match mac::Reader::open(Path::new(path)) {
                Ok(r) => By::System(r),
                Err(e) => {
                    log::info!("a movie's pictures asked of ffmpeg, the system can't read them: {e}");
                    By::Ffmpeg(piped::Reader::open(path)?)
                }
            };
            Some(Reader { path: path.to_owned(), by })
        }

        pub fn picture(&mut self, seconds: f64) -> Option<VideoPicture> {
            match &mut self.by {
                By::System(r) => r.picture(seconds),
                By::Ffmpeg(r) => r.picture(seconds),
            }
        }
    }
}

/// What a movie is, for the log.
#[cfg(any(not(windows), test))]
fn told(facts: &VideoFacts) -> String {
    let VideoFacts { width, height, fps, duration, has_sound } = facts;
    format!("{width} x {height}, {fps:.3} fps, {duration:.2} s, {}", if *has_sound { "with sound" } else { "silent" })
}

/// Whether the file at `path`, which couldn't be read, is one ffmpeg would read were it installed.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn wants_ffmpeg(_path: &Path) -> bool {
    !crate::ffmpeg::installed()
}

/// Whether the file at `path`, which couldn't be read, is one ffmpeg would read were it installed:
/// here only what macOS doesn't take, a damaged file of a kind it does is itself at fault.
#[cfg(target_os = "macos")]
pub fn wants_ffmpeg(path: &Path) -> bool {
    use std::io::Read;
    if crate::ffmpeg::installed() {
        return false;
    }
    let mut head = Vec::new();
    let read = std::fs::File::open(path).and_then(|f| f.take(400).read_to_end(&mut head));
    read.is_ok() && (not_apples(&head) || mac::lacks_a_decoder(path))
}

/// Whether a file that starts with `head` is of a kind macOS reads nothing of, by its first bytes:
/// Matroska and WebM, AVI, Ogg, Flash, Windows Media and MPEG streams.
#[cfg(any(target_os = "macos", test))]
fn not_apples(head: &[u8]) -> bool {
    let starts = |with: &[u8]| head.starts_with(with);
    starts(&[0x1A, 0x45, 0xDF, 0xA3])
        || (starts(b"RIFF") && head.get(8..11) == Some(b"AVI"))
        || starts(b"OggS")
        || starts(b"FLV")
        || starts(&[0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11])
        || starts(&[0, 0, 1, 0xBA])
        || (starts(b"G") && head.get(188) == Some(&b'G') && head.get(376) == Some(&b'G'))
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub(crate) mod mac;
// (checked on every system, used on Macs)
#[cfg(any(target_os = "macos", test))]
mod colours;
#[cfg(any(target_os = "macos", test))]
mod follow;
#[cfg(any(not(windows), test))]
pub(crate) mod piped;

/// A decoded picture's pixels (RGBA), whichever way its decoder gives it: as planes, too.
#[cfg(test)]
pub fn pixels_of(p: &tooncraft_core::VideoPicture) -> Vec<u8> {
    let r = tooncraft_core::video::raster_of(p).unwrap();
    (0..r.height()).flat_map(|y| (0..r.width()).map(move |x| (x, y))).flat_map(|(x, y)| r.pixel(x, y)).collect()
}

#[cfg(test)]
mod tests {
    use super::{not_apples, row_pitch, see_through, straight};

    /// A picture `w` × `h` as BGRX rows `pitch` bytes apart with `spare` rows below (what lies
    /// past the picture junk), and the RGBA it should come back as.
    fn laid(w: usize, h: usize, pitch: usize, spare: usize) -> (Vec<u8>, Vec<u8>) {
        let mut data = vec![0x55u8; pitch * (h + spare)];
        let mut want = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let (r, g, b) = ((x * 7 + y) as u8, (y * 3 + x / 5) as u8, (x ^ y) as u8);
                data[y * pitch + x * 4..y * pitch + x * 4 + 4].copy_from_slice(&[b, g, r, 0]);
                want.extend([r, g, b, 255]);
            }
        }
        (data, want)
    }

    #[test]
    fn rows_filled_out_past_the_pictures_width_come_back_straight() {
        for (w, h) in [(1080usize, 1080usize), (1366, 768), (720, 720), (641, 361)] {
            for to in [1usize, 16, 32, 64] {
                let pitch = w.div_ceil(to) * to * 4;
                // just the picture's rows: how far apart they lie is read from the run's length
                let (data, want) = laid(w, h, pitch, 0);
                assert_eq!(row_pitch(data.len(), w, h, 0), Some(pitch), "{w} x {h} filled to {to}");
                let got = straight(w, h, |y| data.get(y * pitch..y * pitch + w * 4));
                assert!(got.as_ref() == Some(&want), "{w} x {h} filled to {to}");
                // spare rows below too: the stride the run's type gives says it
                let (data, want) = laid(w, h, pitch, 24);
                assert_eq!(row_pitch(data.len(), w, h, pitch), Some(pitch), "{w} x {h} filled to {to}, spare rows");
                let got = straight(w, h, |y| data.get(y * pitch..y * pitch + w * 4));
                assert!(got.as_ref() == Some(&want), "{w} x {h} filled to {to}, spare rows");
            }
        }
    }

    #[test]
    fn the_rows_distance_is_read_from_the_runs_length() {
        // width and height both filled out to 16
        assert_eq!(row_pitch(1088 * 4 * 1088, 1080, 1080, 0), Some(1088 * 4));
        // only spare rows below a width that needs no filling
        assert_eq!(row_pitch(1920 * 4 * 1088, 1920, 1080, 0), Some(1920 * 4));
        // a few bytes over: end to end
        assert_eq!(row_pitch(1080 * 4 * 1080 + 3, 1080, 1080, 0), Some(1080 * 4));
        // a given stride the run is not whole rows of, yet long enough for
        assert_eq!(row_pitch(1088 * 4 * 1080 - 32, 1080, 1080, 1088 * 4), Some(1088 * 4));
        // too short for the picture, or no picture
        assert_eq!(row_pitch(1080 * 4 * 1079, 1080, 1080, 0), None);
        assert_eq!(row_pitch(64, 0, 4, 0), None);
        assert_eq!(straight(2, 2, |_| Some(&[0u8; 4][..])), None);
    }

    #[test]
    fn see_through_pictures_come_back_straight() {
        // a half-covered red, a clear pixel, a full one, and junk past the row
        let row = |red: u8| [[0, 0, red, 128], [9, 9, 9, 0], [30, 20, 10, 255], [7; 4]].concat();
        let want = [[255, 0, 0, 128], [9, 9, 9, 0], [10, 20, 30, 255]].concat();
        let multiplied = row(128);
        assert_eq!(see_through(3, 2, true, |_| Some(&multiplied[..])), Some([&want[..], &want].concat()));
        let plain = row(255);
        assert_eq!(see_through(3, 1, false, |_| Some(&plain[..])), Some(want));
        assert_eq!(see_through(3, 2, false, |y| (y == 0).then_some(&plain[..])), None);
    }

    #[test]
    fn files_of_kinds_macos_doesnt_read_are_known_by_their_first_bytes() {
        let mut stream = vec![0u8; 400];
        for at in [0, 188, 376] {
            stream[at] = b'G';
        }
        for (what, head) in [
            ("Matroska", &[0x1A, 0x45, 0xDF, 0xA3, 1][..]),
            ("AVI", b"RIFF\x10\0\0\0AVI LIST"),
            ("Ogg", b"OggS\0"),
            ("a transport stream", &stream),
        ] {
            assert!(not_apples(head), "{what}");
        }
        for head in [&b"\0\0\0\x18ftypmp42"[..], b"RIFF\x10\0\0\0WAVEfmt ", b"ID3\x04", b"fLaC", b"GIF89a", b""] {
            assert!(!not_apples(head), "{head:?}");
        }
    }

    /// A movie `w` × `h` of a white block on black (towards the top left) through the system's
    /// encoder, and its first picture back through the system's decoder; none where the system
    /// has no encoder.
    fn there_and_back(w: u32, h: u32) -> Option<tooncraft_core::VideoPicture> {
        let dir = std::env::temp_dir().join(format!("tooncraft-decode-{w}x{h}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("movie.mp4");
        let mut writer = match crate::video::Writer::new(&path, w, h, 60, 4_000_000, None) {
            Ok(writer) => writer,
            Err(e) if e == crate::video::NO_FFMPEG => return None,
            Err(e) => panic!("{w} x {h}: {e}"),
        };
        let (wide, high) = (w as usize, h as usize);
        let mut nv12 = vec![16u8; wide * high];
        for y in high / 8..high / 2 {
            nv12[y * wide + wide / 8..y * wide + wide / 2].fill(235);
        }
        nv12.resize(wide * high + wide * high / 2, 128);
        for _ in 0..6 {
            writer.frame(&nv12).unwrap();
        }
        writer.finish().unwrap();
        #[cfg(target_os = "macos")]
        println!("{}", crate::mac_told::pictures(&path, 0.0));
        let picture = super::system::Reader::open(&path.to_string_lossy()).and_then(|mut r| r.picture(0.0));
        let _ = std::fs::remove_dir_all(&dir);
        Some(picture.unwrap_or_else(|| panic!("{w} x {h}: no picture back")))
    }

    #[test]
    fn a_movie_in_fragments_gives_its_pictures_however_far_in_and_back() {
        // 3 s at 30 fps in fragments with no index, as some recorders and editors write them,
        // through the system's encoder where there is one (none: nothing to check)
        let dir = std::env::temp_dir().join(format!("tooncraft-decode-fragments-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("movie.mp4");
        let made = crate::ffmpeg::command("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=160x90:rate=30:duration=3"])
            .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-movflags", "frag_keyframe+empty_moov"])
            .arg(&path)
            .status()
            .is_ok_and(|s| s.success());
        if !made {
            return;
        }
        let path = path.to_string_lossy().into_owned();
        let mut reader = super::system::Reader::open(&path).unwrap();
        for seconds in [0.0, 1.0, 2.5, 0.5, 2.9, 0.0] {
            let p = reader.picture(seconds);
            assert_eq!(p.map(|p| (p.width, p.height)), Some((160, 90)), "{seconds} s in");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A movie played through ffmpeg, its pictures one after the other: one ffmpeg gives them all, as
    /// one of its own for each would (nothing to check where there is no ffmpeg).
    #[test]
    fn pictures_one_after_the_other_come_from_one_ffmpeg() {
        let dir = std::env::temp_dir().join(format!("tooncraft-decode-on-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("movie.mp4");
        let made = crate::ffmpeg::command("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=160x90:rate=24:duration=3"])
            .args(["-c:v", "libx264", "-g", "72", "-pix_fmt", "yuv420p"])
            .arg(&path)
            .status()
            .is_ok_and(|s| s.success());
        if !made {
            return;
        }
        let path = path.to_string_lossy().into_owned();
        let size = (160, 90);
        let mut on = super::piped::ReadOn::new(&path, size, 24.0);
        for i in 0..40 {
            assert!(on.picture(f64::from(i) / 24.0).is_some(), "{i}");
        }
        assert_eq!(on.started, 1);
        // a few on, back, and past the end: the same pictures as sought
        for i in [45u32, 46, 10, 11, 71] {
            let seconds = f64::from(i) / 24.0;
            assert!(on.picture(seconds) == super::piped::sought(&path, size, seconds), "{i}");
        }
        assert_eq!(on.started, 3);
        assert!(on.picture(4.0).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_movie_no_wider_than_its_decoders_rows_comes_back_straight() {
        for (w, h) in [(1080u32, 1080u32), (1366, 768), (720, 720)] {
            let Some(p) = there_and_back(w, h) else { return };
            assert_eq!((p.width, p.height), (w, h));
            let (w, h) = (w as usize, h as usize);
            let pixels = super::pixels_of(&p);
            let red = |x: usize, y: usize| pixels.get((y * w + x) * 4).copied().unwrap_or(0);
            println!("{w} x {h}: {:?}", p.layout);
            for y in (0..8).map(|i| i * h / 8 + h / 16) {
                println!("  row {y}: {:?}", [1, 3, 5, 7, 9, 11, 13, 15].map(|i| red(i * w / 16, y)));
            }
            // the block's sides stand upright all the way down
            for y in (h / 8 + 4..h / 2 - 4).step_by(8) {
                let (inside, outside) = ([w / 8 + 4, w / 2 - 5], [w / 8 - 5, w / 2 + 4]);
                assert!(inside.iter().all(|x| red(*x, y) > 180), "{w} x {h}: row {y} inside the block");
                assert!(outside.iter().all(|x| red(*x, y) < 80), "{w} x {h}: row {y} beside the block");
            }
            // and nothing of it above or below
            for y in [2, h / 8 - 5, h / 2 + 4, h - 3] {
                assert!(red(w / 4, y) < 80, "{w} x {h}: row {y} past the block");
            }
        }
    }
}
