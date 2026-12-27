//! Movies' pictures through a Mac's own decoders (AVFoundation's asset reader): in order from a
//! time on, as the decoder has them (brightness and colour in planes, turned upright by the core),
//! or as pixels the system converts where a movie has other planes or see-through parts.

use std::path::Path;

use objc2::rc::{Retained, autoreleasepool};
use objc2_av_foundation::{
    AVAssetReader, AVAssetReaderStatus, AVAssetReaderTrackOutput, AVAssetTrack,
    AVMediaCharacteristicContainsAlphaChannel, AVMediaTypeAudio, AVMediaTypeVideo, AVURLAsset,
};
use objc2_core_foundation::{CFBoolean, CFNumber, CFRetained, CFString};
use objc2_core_media::{
    CMFormatDescription, CMTime, CMTimeRange, CMVideoFormatDescriptionGetDimensions,
    kCMFormatDescriptionExtension_Depth, kCMFormatDescriptionExtension_FullRangeVideo,
    kCMFormatDescriptionExtension_YCbCrMatrix, kCMTimePositiveInfinity,
};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRow,
    CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetHeight, CVPixelBufferGetHeightOfPlane,
    CVPixelBufferGetPixelFormatType, CVPixelBufferGetPlaneCount, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress, kCVImageBufferAlphaChannelMode_PremultipliedAlpha,
    kCVImageBufferAlphaChannelModeKey, kCVImageBufferYCbCrMatrixKey, kCVPixelBufferPixelFormatTypeKey,
    kCVPixelFormatType_32BGRA, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, kCVReturnSuccess,
};
use objc2_foundation::NSNumber;
use tooncraft_core::{PictureLayout, VideoFacts, VideoPicture, turned_upright};

use super::colours::{Matrix, half_colour, turns_of};
use super::follow::{Follow, ROUNDED, Source};
use crate::mac_media::{bridged, format_of, name, open, said, settings, track};

/// A movie opened for its pictures: its first picture track, and how its pictures are asked for.
struct Movie {
    asset: Retained<AVURLAsset>,
    track: Retained<AVAssetTrack>,
    /// Its size as coded, and the quarter turns clockwise that set it upright.
    size: (u32, u32),
    turns: u32,
    fps: f64,
    matrix: Matrix,
    /// The pixel format its decoder is asked for.
    wanted: u32,
    /// Whether it has see-through parts.
    see_through: bool,
    /// When nothing shows, by its edits: from and to, seconds.
    nothing: Vec<(f64, f64)>,
}

impl Movie {
    fn open(path: &Path) -> Result<Movie, String> {
        let asset = open(path)?;
        // SAFETY: the system's own constant names; the track and what describes it are the asset's
        unsafe {
            let track = track(&asset, name(AVMediaTypeVideo)?)?.ok_or("it has no pictures")?;
            let format = format_of(&track).ok_or("its picture track says nothing of itself")?;
            let coded = format.media_sub_type();
            if !track.isDecodable() {
                return Err(format!("the system has no decoder for its pictures ({})", four(coded)));
            }
            let size = CMVideoFormatDescriptionGetDimensions(&format);
            let side = |v: i32| u32::try_from(v).ok().filter(|v| *v > 0).ok_or("its pictures have no size");
            let size = (side(size.width)?, side(size.height)?);
            let turn = track.preferredTransform();
            let rate = f64::from(track.nominalFrameRate());
            let each = track.minFrameDuration().seconds();
            let fps = if rate > 0.0 { rate } else { 1.0 / each };
            let matrix = Matrix::named(text(&format, kCMFormatDescriptionExtension_YCbCrMatrix).as_deref(), size);
            let deep = format.extension(kCMFormatDescriptionExtension_Depth);
            let deep = deep.and_then(|d| d.downcast::<CFNumber>().ok()).and_then(|n| n.as_i32()) == Some(32);
            let see_through = deep
                || AVMediaCharacteristicContainsAlphaChannel.is_some_and(|alpha| track.hasMediaCharacteristic(alpha));
            let full = format.extension(kCMFormatDescriptionExtension_FullRangeVideo);
            let full = full.and_then(|f| f.downcast::<CFBoolean>().ok()).is_some_and(|f| f.value());
            // brightness and colour as they are where the core knows their way (that of the eight-bit
            // planes every decoder here makes), else pixels converted by the system
            let wanted = if see_through || !half_colour(coded) || matrix == Matrix::Other {
                kCVPixelFormatType_32BGRA
            } else if full {
                kCVPixelFormatType_420YpCbCr8BiPlanarFullRange
            } else {
                kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
            };
            let fps = if fps.is_finite() && fps > 0.0 { fps } else { 30.0 };
            let edits = track.segments();
            let empty = edits.iter().filter(|e| e.isEmpty()).map(|e| e.timeMapping().target);
            let nothing = empty.map(|t| (t.start.seconds(), t.start.seconds() + t.duration.seconds())).collect();
            Ok(Movie { asset, track, size, turns: turns_of(turn.a, turn.b), fps, matrix, wanted, see_through, nothing })
        }
    }

    /// Whether a picture starting `at` stands for an edit with nothing in it (the system makes up a
    /// black one there).
    fn is_nothing(&self, at: f64) -> bool {
        self.nothing.iter().any(|(from, to)| (from - ROUNDED..to - ROUNDED).contains(&at))
    }

    fn facts(&self) -> Result<VideoFacts, String> {
        // SAFETY: the system's own constant name; the asset is this movie's
        let (seconds, sound) =
            unsafe { (self.asset.duration().seconds(), track(&self.asset, name(AVMediaTypeAudio)?)?.is_some()) };
        let (w, h) = self.size;
        let (width, height) = if self.turns % 2 == 1 { (h, w) } else { (w, h) };
        let duration = if seconds.is_finite() { seconds.max(0.0) } else { 0.0 };
        Ok(VideoFacts { width, height, fps: self.fps, duration, has_sound: sound })
    }

    /// A decoded picture for the core.
    fn picture_of(&self, buffer: &CVPixelBuffer) -> Option<VideoPicture> {
        // SAFETY: the buffer's rows are read while it is locked, each plane's within its bytes a row
        // times its rows, which the system says itself
        unsafe {
            if CVPixelBufferLockBaseAddress(buffer, CVPixelBufferLockFlags::ReadOnly) != kCVReturnSuccess {
                return None;
            }
            let picture = self.read(buffer);
            CVPixelBufferUnlockBaseAddress(buffer, CVPixelBufferLockFlags::ReadOnly);
            picture
        }
    }

    /// # Safety
    /// The buffer is locked for reading.
    unsafe fn read(&self, buffer: &CVPixelBuffer) -> Option<VideoPicture> {
        let (w, h) = (CVPixelBufferGetWidth(buffer), CVPixelBufferGetHeight(buffer));
        let format = CVPixelBufferGetPixelFormatType(buffer);
        if CVPixelBufferGetPlaneCount(buffer) == 2 {
            // SAFETY: as the caller says
            let plane = |n: usize| unsafe {
                let base = CVPixelBufferGetBaseAddressOfPlane(buffer, n).cast::<u8>();
                let row = CVPixelBufferGetBytesPerRowOfPlane(buffer, n);
                let len = row * CVPixelBufferGetHeightOfPlane(buffer, n);
                (!base.is_null()).then(|| (std::slice::from_raw_parts(base, len), row))
            };
            let full = format == kCVPixelFormatType_420YpCbCr8BiPlanarFullRange;
            // (what the decoder says of this picture counts before what the file says of all)
            // SAFETY: the system's own constant name
            let own = attached(buffer, unsafe { kCVImageBufferYCbCrMatrixKey });
            let matrix = if own.is_some() { Matrix::named(own.as_deref(), self.size) } else { self.matrix };
            return super::colours::planes((w, h), plane(0)?, plane(1)?, self.turns, matrix.colours(full));
        }
        if format != kCVPixelFormatType_32BGRA {
            return None;
        }
        // SAFETY: as the caller says
        let (bytes, row) = unsafe {
            let base = CVPixelBufferGetBaseAddress(buffer).cast::<u8>();
            if base.is_null() {
                return None;
            }
            let row = CVPixelBufferGetBytesPerRow(buffer);
            (std::slice::from_raw_parts(base, row * h), row)
        };
        let line = |y: usize| bytes.get(y * row..)?.get(..w * 4);
        let pixels = if self.see_through {
            // SAFETY: the system's own constant names
            let (mode, multiplied) =
                unsafe { (kCVImageBufferAlphaChannelModeKey, kCVImageBufferAlphaChannelMode_PremultipliedAlpha) };
            let multiplied = attached(buffer, mode) == Some(multiplied.to_string());
            super::see_through(w, h, multiplied, line)?
        } else {
            super::straight(w, h, line)?
        };
        let (width, height, pixels) =
            turned_upright(pixels, u32::try_from(w).ok()?, u32::try_from(h).ok()?, self.turns);
        Some(VideoPicture { width, height, pixels, layout: PictureLayout::Rgba })
    }
}

/// The text attached to a picture under `key`.
pub fn attached(buffer: &CVPixelBuffer, key: &CFString) -> Option<String> {
    // SAFETY: how it is attached isn't asked for (the call that took this one's place is for macOS
    // 12 on, and an app that names it doesn't start on 11)
    #[allow(deprecated)]
    let value = unsafe { buffer.get_attachment(key, std::ptr::null_mut()) }?;
    value.downcast::<CFString>().ok().map(|s| s.to_string())
}

/// What kind of samples a movie has, by its four letters.
fn four(code: u32) -> String {
    code.to_be_bytes().iter().map(|b| if b.is_ascii_graphic() { char::from(*b) } else { '?' }).collect()
}

/// A text a movie's description has under `key`.
///
/// # Safety
/// `key` is one of the system's names.
unsafe fn text(format: &CMFormatDescription, key: &CFString) -> Option<String> {
    // SAFETY: as the caller says
    let value = unsafe { format.extension(key) }?;
    value.downcast::<CFString>().ok().map(|s| s.to_string())
}

/// The pictures of a movie from a time on: a reader of the system's, which only goes forward.
struct Pictures {
    movie: Movie,
    reading: Option<(Retained<AVAssetReader>, Retained<AVAssetReaderTrackOutput>)>,
}

impl Pictures {
    fn stop(&mut self) {
        if let Some((reader, _)) = self.reading.take() {
            // SAFETY: a reader that was started; one done already takes this as nothing
            unsafe { reader.cancelReading() };
        }
    }

    fn reading_from(
        &self,
        seconds: f64,
    ) -> Result<(Retained<AVAssetReader>, Retained<AVAssetReaderTrackOutput>), String> {
        let wanted = NSNumber::new_u32(self.movie.wanted);
        // SAFETY: the settings name one pixel format the system knows, which is all a track's output
        // needs; the output is of a track of the reader's own asset, and nothing is read before the
        // reader is started
        unsafe {
            let reader = AVAssetReader::assetReaderWithAsset_error(&self.movie.asset).map_err(|e| said(Some(e), ""))?;
            let wanted = settings(&[(bridged(kCVPixelBufferPixelFormatTypeKey), wanted.as_ref())]);
            let output = AVAssetReaderTrackOutput::assetReaderTrackOutputWithTrack_outputSettings(
                &self.movie.track,
                Some(&wanted),
            );
            // (the pictures are only read)
            output.setAlwaysCopiesSampleData(false);
            if !reader.canAddOutput(&output) {
                return Err("its pictures can't be read in this form".into());
            }
            reader.addOutput(&output);
            if seconds > 0.0 {
                reader.setTimeRange(CMTimeRange::new(CMTime::with_seconds(seconds, 90_000), kCMTimePositiveInfinity));
            }
            if !reader.startReading() {
                return Err(said(reader.error(), "the reader didn't start"));
            }
            Ok((reader, output))
        }
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Source for Pictures {
    type Picture = CFRetained<CVPixelBuffer>;

    fn start(&mut self, seconds: f64) -> Option<()> {
        self.stop();
        match self.reading_from(seconds) {
            Ok(reading) => {
                self.reading = Some(reading);
                Some(())
            }
            Err(e) => {
                log::warn!("a movie's pictures couldn't be read from {seconds:.2} s on: {e}");
                None
            }
        }
    }

    fn next(&mut self) -> Result<Option<(f64, Self::Picture)>, ()> {
        let Some((reader, output)) = &self.reading else { return Ok(None) };
        // SAFETY: the output is its started reader's; each sample is let go of once its picture is
        // taken from it
        unsafe {
            while let Some(sample) = output.copyNextSampleBuffer() {
                // (samples without a picture only mark something, and one where nothing shows is none
                // of the movie's: the picture before it stays, or the first stands till it starts)
                let at = sample.presentation_time_stamp().seconds();
                if let Some(picture) = sample.image_buffer().filter(|_| at.is_finite() && !self.movie.is_nothing(at)) {
                    return Ok(Some((at, picture)));
                }
            }
            if reader.status() == AVAssetReaderStatus::Failed {
                log::warn!("reading a movie's pictures broke off: {}", said(reader.error(), "no reason given"));
                return Err(());
            }
        }
        Ok(None)
    }
}

/// What the movie at `path` is, as the system reads it.
pub fn probe(path: &Path) -> Result<VideoFacts, String> {
    autoreleasepool(|_| Movie::open(path)?.facts())
}

/// Whether the system reads the tracks of the file at `path` but has no decoder for its pictures
/// or its sound.
pub fn lacks_a_decoder(path: &Path) -> bool {
    autoreleasepool(|_| {
        let Ok(asset) = open(path) else { return false };
        // SAFETY: the system's own constant names; the tracks are the asset's
        unsafe {
            [AVMediaTypeVideo, AVMediaTypeAudio]
                .into_iter()
                .flatten()
                .any(|kind| track(&asset, kind).ok().flatten().is_some_and(|t| !t.isDecodable()))
        }
    })
}

/// A movie open for its pictures.
pub struct Reader(Follow<Pictures>);

// SAFETY: the system's readers may be used from any thread, one at a time: this one is only ever
// used under the decoder's lock
unsafe impl Send for Reader {}

impl Reader {
    pub fn open(path: &Path) -> Result<Reader, String> {
        let movie = autoreleasepool(|_| Movie::open(path))?;
        let fps = movie.fps;
        Ok(Reader(Follow::new(Pictures { movie, reading: None }, fps)))
    }

    /// What it takes the movie for, for a test that fails.
    #[cfg(test)]
    pub fn takes_it_for(&self) -> String {
        let m = &self.0.source().movie;
        let (size, turns, fps, matrix) = (m.size, m.turns, m.fps, m.matrix);
        let (wanted, clear, nothing) = (four(m.wanted), m.see_through, &m.nothing);
        format!(
            "{size:?}, {turns} turns, {fps} fps, {matrix:?}, asked for as {wanted}, see-through {clear}, nothing at {nothing:?}"
        )
    }

    /// The picture showing `seconds` in.
    pub fn picture(&mut self, seconds: f64) -> Option<VideoPicture> {
        autoreleasepool(|_| {
            let buffer = self.0.picture(seconds)?.clone();
            self.0.source().movie.picture_of(&buffer)
        })
    }
}
