//! Movies made with a Mac's own encoders (AVFoundation's asset writer): H.264 and AAC in an MP4.

use std::path::Path;
use std::ptr::{NonNull, null, null_mut};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_av_foundation::{
    AVAssetWriter, AVAssetWriterInput, AVAssetWriterInputPixelBufferAdaptor, AVAssetWriterStatus, AVFileTypeMPEG4,
    AVMediaTypeAudio, AVMediaTypeVideo, AVVideoAllowFrameReorderingKey, AVVideoAverageBitRateKey, AVVideoCodecKey,
    AVVideoCodecTypeH264, AVVideoColorPrimaries_ITU_R_709_2, AVVideoColorPrimariesKey, AVVideoColorPropertiesKey,
    AVVideoCompressionPropertiesKey, AVVideoExpectedSourceFrameRateKey, AVVideoHeightKey,
    AVVideoProfileLevelH264HighAutoLevel, AVVideoProfileLevelKey, AVVideoTransferFunction_ITU_R_709_2,
    AVVideoTransferFunctionKey, AVVideoWidthKey, AVVideoYCbCrMatrix_ITU_R_709_2, AVVideoYCbCrMatrixKey,
};
use objc2_core_audio_types::{
    AudioStreamBasicDescription, kAudioFormatFlagIsPacked, kAudioFormatFlagIsSignedInteger, kAudioFormatLinearPCM,
};
use objc2_core_foundation::CFRetained;
use objc2_core_media::{
    CMAudioFormatDescriptionCreate, CMAudioSampleBufferCreateReadyWithPacketDescriptions, CMBlockBuffer,
    CMFormatDescription, CMSampleBuffer, CMTime, kCMBlockBufferAssureMemoryNowFlag,
};
use objc2_core_video::{
    CVAttachmentMode, CVPixelBuffer, CVPixelBufferCreate, CVPixelBufferGetBaseAddressOfPlane,
    CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetHeightOfPlane, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferPool, CVPixelBufferUnlockBaseAddress,
    kCVImageBufferColorPrimaries_ITU_R_709_2, kCVImageBufferColorPrimariesKey,
    kCVImageBufferTransferFunction_ITU_R_709_2, kCVImageBufferTransferFunctionKey,
    kCVImageBufferYCbCrMatrix_ITU_R_709_2, kCVImageBufferYCbCrMatrixKey, kCVPixelBufferHeightKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
    kCVReturnSuccess,
};
use objc2_foundation::{NSNumber, NSString, NSURL};

use super::SOUND_RATE;
use crate::mac_media::{Settings, aac, bridged, name, said, settings};

/// How long an encoder may take to want more, or to finish the file.
const WAIT: Duration = Duration::from_secs(30);

/// The sound's place in the movie: its samples (stereo) and how many frames are written.
struct Sound {
    input: Retained<AVAssetWriterInput>,
    format: CFRetained<CMFormatDescription>,
    samples: Vec<i16>,
    written: usize,
    done: bool,
}

impl Sound {
    /// A track for `samples` in `writer`: AAC at 128 kb/s.
    fn new(writer: &AVAssetWriter, samples: Vec<i16>) -> Result<Sound, String> {
        let settings = aac(SOUND_RATE, 128_000)?;
        // SAFETY: the system's own constant names; the settings are looked at by the writer before the
        // input is made (which throws on ones it can't take); the description is made from facts that
        // live through the call, and owned from then on
        unsafe {
            let audio = name(AVMediaTypeAudio)?;
            if !writer.canApplyOutputSettings_forMediaType(Some(&settings), audio) {
                return Err("the system's encoder doesn't take this sound".into());
            }
            let input = AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings(audio, Some(&settings));
            input.setExpectsMediaDataInRealTime(false);
            if !writer.canAddInput(&input) {
                return Err(said(writer.error(), "the writer takes no such sound"));
            }
            writer.addInput(&input);
            let mut facts = AudioStreamBasicDescription {
                mSampleRate: f64::from(SOUND_RATE),
                mFormatID: kAudioFormatLinearPCM,
                mFormatFlags: kAudioFormatFlagIsSignedInteger | kAudioFormatFlagIsPacked,
                mBytesPerPacket: 4,
                mFramesPerPacket: 1,
                mBytesPerFrame: 4,
                mChannelsPerFrame: 2,
                mBitsPerChannel: 16,
                mReserved: 0,
            };
            let mut made = null();
            let (facts, into) = (NonNull::from(&mut facts), NonNull::from(&mut made));
            let done = CMAudioFormatDescriptionCreate(None, facts, 0, null(), 0, null(), None, into);
            let made = NonNull::new(made.cast_mut()).filter(|_| done == 0).ok_or("the sound can't be described")?;
            Ok(Sound { input, format: CFRetained::from_raw(made), samples, written: 0, done: false })
        }
    }

    /// Writes the next piece, up to a tenth of a second and up to stereo frame `until`, if the
    /// encoder wants one: whether it did. Its end is told as soon as there is no more, so that the
    /// pictures after it aren't kept waiting for it.
    fn step(&mut self, writer: &AVAssetWriter, until: usize) -> Result<bool, String> {
        let all = self.samples.len() / 2;
        // SAFETY: the input is one of the started writer's; the block is as long as the bytes copied
        // to it, and block and sample are owned from the moment they are made
        unsafe {
            if self.done || self.written >= until.min(all) || !self.input.isReadyForMoreMediaData() {
                self.end();
                return Ok(false);
            }
            let n = (until.min(all) - self.written).min(SOUND_RATE as usize / 10);
            let part = self.samples.get(self.written * 2..(self.written + n) * 2).unwrap_or_default();
            let mut bytes: Vec<u8> = part.iter().flat_map(|s| s.to_le_bytes()).collect();
            let mut block: *mut CMBlockBuffer = null_mut();
            let made = CMBlockBuffer::create_with_memory_block(
                None,
                null_mut(),
                bytes.len(),
                None,
                null(),
                0,
                bytes.len(),
                kCMBlockBufferAssureMemoryNowFlag,
                NonNull::from(&mut block),
            );
            let block = NonNull::new(block).filter(|_| made == 0).ok_or("no memory for a piece of sound")?;
            let block = CFRetained::from_raw(block);
            let from = NonNull::from(bytes.as_mut_slice()).cast();
            if CMBlockBuffer::replace_data_bytes(from, &block, 0, bytes.len()) != 0 {
                return Err("a piece of sound couldn't be copied".into());
            }
            let mut sample: *mut CMSampleBuffer = null_mut();
            let at = CMTime::new(i64::try_from(self.written).unwrap_or(i64::MAX), SOUND_RATE.cast_signed());
            let made = CMAudioSampleBufferCreateReadyWithPacketDescriptions(
                None,
                &block,
                &self.format,
                n.cast_signed(),
                at,
                null(),
                NonNull::from(&mut sample),
            );
            let sample = NonNull::new(sample).filter(|_| made == 0).ok_or("a piece of sound couldn't be made")?;
            let sample = CFRetained::from_raw(sample);
            if !self.input.appendSampleBuffer(&sample) {
                return Err(said(writer.error(), "a piece of sound wasn't written"));
            }
            self.written += n;
        }
        self.end();
        Ok(true)
    }

    /// Tells the encoder that the sound is over, once it is.
    fn end(&mut self) {
        if !self.done && self.written >= self.samples.len() / 2 {
            self.done = true;
            // SAFETY: every piece's append has returned
            unsafe { self.input.markAsFinished() };
        }
    }

    /// All that is left of it, as fast as the encoder takes it.
    fn rest(&mut self, writer: &AVAssetWriter) -> Result<(), String> {
        let mut since = Instant::now();
        while !self.done {
            if autoreleasepool(|_| self.step(writer, usize::MAX))? {
                since = Instant::now();
            } else if !self.done {
                still(writer, since)?;
            }
        }
        Ok(())
    }
}

/// Waits a moment for an encoder that wants nothing yet; an error once `writer` has stopped, or
/// where that goes on `since` too long.
fn still(writer: &AVAssetWriter, since: Instant) -> Result<(), String> {
    // SAFETY: the writer is the caller's own
    unsafe {
        if writer.status() != AVAssetWriterStatus::Writing {
            return Err(said(writer.error(), "the writer stopped"));
        }
    }
    if since.elapsed() > WAIT {
        return Err("the encoder stopped taking the movie".into());
    }
    std::thread::sleep(Duration::from_millis(1));
    Ok(())
}

/// A writer into an MP4 at `out` (where nothing may be yet), its tracks still to be added.
fn into_mp4(out: &Path) -> Result<Retained<AVAssetWriter>, String> {
    let url = NSURL::from_file_path(out).ok_or("the movie has no place to go")?;
    // SAFETY: the system's own constant name
    unsafe {
        AVAssetWriter::assetWriterWithURL_fileType_error(&url, name(AVFileTypeMPEG4)?).map_err(|e| said(Some(e), ""))
    }
}

/// Starts `writer`, its tracks added, at the movie's beginning.
fn start(writer: &AVAssetWriter) -> Result<(), String> {
    // SAFETY: the writer is the caller's own and not started yet
    unsafe {
        if !writer.startWriting() {
            return Err(said(writer.error(), "the writer didn't start"));
        }
        writer.startSessionAtSourceTime(CMTime::new(0, 1));
    }
    Ok(())
}

/// Finishes the file, every track's end told.
fn finish(writer: &AVAssetWriter) -> Result<(), String> {
    let (done, finished) = mpsc::channel();
    let handler = RcBlock::new(move || {
        let _ = done.send(());
    });
    // SAFETY: every append has returned; the handler only says that it is done
    unsafe { writer.finishWritingWithCompletionHandler(&handler) };
    finished.recv_timeout(WAIT * 10).map_err(|_| "the movie wasn't finished in time")?;
    // SAFETY: the writer is the caller's own
    unsafe {
        if writer.status() != AVAssetWriterStatus::Completed {
            return Err(said(writer.error(), "the movie wasn't finished"));
        }
    }
    Ok(())
}

/// The sound alone (stereo samples) into an MP4 at `out`.
pub fn sound_alone(out: &Path, samples: Vec<i16>) -> Result<(), String> {
    autoreleasepool(|_| {
        let writer = into_mp4(out)?;
        let mut sound = Sound::new(&writer, samples)?;
        start(&writer)?;
        sound.rest(&writer)?;
        finish(&writer)
    })
}

pub struct Writer {
    writer: Retained<AVAssetWriter>,
    input: Retained<AVAssetWriterInput>,
    adaptor: Retained<AVAssetWriterInputPixelBufferAdaptor>,
    width: usize,
    height: usize,
    fps: i32,
    written: i64,
    sound: Option<Sound>,
    finished: bool,
}

/// The pictures' settings: H.264 at `bit_rate`, the High profile, each picture after the one shown
/// before it, in BT.709.
fn pictures(width: u32, height: u32, fps: u32, bit_rate: u32) -> Result<Settings, String> {
    let [w, h, fps, bits] = [width, height, fps, bit_rate].map(NSNumber::new_u32);
    let no = NSNumber::new_bool(false);
    // SAFETY: the system's own constant names, there for as long as the app runs
    unsafe {
        let compression = settings(&[
            (name(AVVideoAverageBitRateKey)?, bits.as_ref()),
            (name(AVVideoExpectedSourceFrameRateKey)?, fps.as_ref()),
            (name(AVVideoAllowFrameReorderingKey)?, no.as_ref()),
            (name(AVVideoProfileLevelKey)?, name(AVVideoProfileLevelH264HighAutoLevel)?.as_ref()),
        ]);
        // (as the frames' own pictures say: told apart, the system would convert them)
        let colours = settings(&[
            (name(AVVideoColorPrimariesKey)?, name(AVVideoColorPrimaries_ITU_R_709_2)?.as_ref()),
            (name(AVVideoTransferFunctionKey)?, name(AVVideoTransferFunction_ITU_R_709_2)?.as_ref()),
            (name(AVVideoYCbCrMatrixKey)?, name(AVVideoYCbCrMatrix_ITU_R_709_2)?.as_ref()),
        ]);
        Ok(settings(&[
            (name(AVVideoCodecKey)?, name(AVVideoCodecTypeH264)?.as_ref()),
            (name(AVVideoWidthKey)?, w.as_ref()),
            (name(AVVideoHeightKey)?, h.as_ref()),
            (name(AVVideoCompressionPropertiesKey)?, compression.as_ref()),
            (name(AVVideoColorPropertiesKey)?, colours.as_ref()),
        ]))
    }
}

impl Writer {
    pub fn new(
        out: &Path,
        width: u32,
        height: u32,
        fps: u32,
        bit_rate: u32,
        sound: Option<Vec<i16>>,
    ) -> Result<Writer, String> {
        autoreleasepool(|_| {
            let rate = i32::try_from(fps.max(1)).map_err(|e| e.to_string())?;
            let writer = into_mp4(out)?;
            let wanted = pictures(width, height, fps.max(1), bit_rate)?;
            let numbers = [kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, width, height].map(NSNumber::new_u32);
            // SAFETY: the system's own constant names; the settings are looked at by the writer before
            // the input is made (which throws on ones it can't take)
            let (input, adaptor) = unsafe {
                let video = name(AVMediaTypeVideo)?;
                if !writer.canApplyOutputSettings_forMediaType(Some(&wanted), video) {
                    return Err("the system's encoder doesn't take a movie of this size".into());
                }
                let input = AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings(video, Some(&wanted));
                input.setExpectsMediaDataInRealTime(false);
                let keys = [kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey, kCVPixelBufferHeightKey];
                let pairs: Vec<(&NSString, &AnyObject)> =
                    keys.map(bridged).into_iter().zip(numbers.iter().map(|n| n.as_ref())).collect();
                let adaptor = AVAssetWriterInputPixelBufferAdaptor::assetWriterInputPixelBufferAdaptorWithAssetWriterInput_sourcePixelBufferAttributes(
                    &input,
                    Some(&settings(&pairs)),
                );
                if !writer.canAddInput(&input) {
                    return Err(said(writer.error(), "the writer takes no such movie"));
                }
                writer.addInput(&input);
                (input, adaptor)
            };
            let sound = sound.map(|samples| Sound::new(&writer, samples)).transpose()?;
            start(&writer)?;
            let (width, height) = (width as usize, height as usize);
            Ok(Writer { writer, input, adaptor, width, height, fps: rate, written: 0, sound, finished: false })
        })
    }

    /// A picture for the next frame: one of the encoder's, else a new one.
    fn buffer(&self) -> Result<CFRetained<CVPixelBuffer>, String> {
        let mut made: *mut CVPixelBuffer = null_mut();
        let into = NonNull::from(&mut made);
        let format = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
        // SAFETY: `made` is where the picture made goes, owned from then on
        unsafe {
            let done = match self.adaptor.pixelBufferPool() {
                Some(pool) => CVPixelBufferPool::create_pixel_buffer(None, &pool, into),
                None => CVPixelBufferCreate(None, self.width, self.height, format, None, into),
            };
            let made = NonNull::new(made).filter(|_| done == kCVReturnSuccess).ok_or("no memory for a frame")?;
            Ok(CFRetained::from_raw(made))
        }
    }

    /// `nv12` laid into a picture of the encoder's, and what its colours are said with it.
    fn laid(&self, nv12: &[u8]) -> Result<CFRetained<CVPixelBuffer>, String> {
        let buffer = self.buffer()?;
        let (luma, chroma) = nv12.split_at_checked(self.width * self.height).ok_or("a frame is short")?;
        // SAFETY: the picture is locked while its rows are written, each within its row's bytes and the
        // plane's rows; what is said with it are the system's own constants
        unsafe {
            if CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags::empty()) != kCVReturnSuccess {
                return Err("a frame can't be written".into());
            }
            for (n, plane) in [luma, chroma].into_iter().enumerate() {
                let base = CVPixelBufferGetBaseAddressOfPlane(&buffer, n).cast::<u8>();
                let row = CVPixelBufferGetBytesPerRowOfPlane(&buffer, n);
                let rows = CVPixelBufferGetHeightOfPlane(&buffer, n);
                if !base.is_null() {
                    for (y, line) in plane.chunks(self.width).take(rows).enumerate() {
                        std::ptr::copy_nonoverlapping(line.as_ptr(), base.add(y * row), line.len().min(row));
                    }
                }
            }
            CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags::empty());
            for (key, value) in [
                (kCVImageBufferColorPrimariesKey, kCVImageBufferColorPrimaries_ITU_R_709_2),
                (kCVImageBufferTransferFunctionKey, kCVImageBufferTransferFunction_ITU_R_709_2),
                (kCVImageBufferYCbCrMatrixKey, kCVImageBufferYCbCrMatrix_ITU_R_709_2),
            ] {
                buffer.set_attachment(key, value, CVAttachmentMode::ShouldPropagate);
            }
        }
        Ok(buffer)
    }

    /// The next frame: NV12, the writer's size.
    pub fn frame(&mut self, nv12: &[u8]) -> Result<(), String> {
        autoreleasepool(|_| {
            let mut since = Instant::now();
            // SAFETY: the input is the started writer's
            while !unsafe { self.input.isReadyForMoreMediaData() } {
                // (it may be waiting for the sound to catch up, further on than this frame)
                let sent = match &mut self.sound {
                    Some(sound) => sound.step(&self.writer, usize::MAX)?,
                    None => false,
                };
                if sent {
                    since = Instant::now();
                } else {
                    still(&self.writer, since)?;
                }
            }
            let buffer = self.laid(nv12)?;
            // SAFETY: the picture is whole and the input wants one
            unsafe {
                let at = CMTime::new(self.written, self.fps);
                if !self.adaptor.appendPixelBuffer_withPresentationTime(&buffer, at) {
                    return Err(said(self.writer.error(), "a frame wasn't written"));
                }
            }
            self.written += 1;
            // the sound alongside, up to this frame's end, as far as it is wanted now
            let until = self.written.unsigned_abs() * u64::from(SOUND_RATE) / u64::from(self.fps.unsigned_abs());
            let until = usize::try_from(until).unwrap_or(usize::MAX);
            if let Some(sound) = &mut self.sound {
                while sound.step(&self.writer, until)? {}
            }
            Ok(())
        })
    }

    pub fn finish(mut self) -> Result<(), String> {
        autoreleasepool(|_| {
            // SAFETY: every frame's append has returned
            unsafe { self.input.markAsFinished() };
            if let Some(sound) = &mut self.sound {
                sound.rest(&self.writer)?;
            }
            finish(&self.writer)?;
            self.finished = true;
            Ok(())
        })
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        // SAFETY: the writer is this one's own; one that failed already takes this as nothing
        unsafe {
            if !self.finished && self.writer.status() == AVAssetWriterStatus::Writing {
                self.writer.cancelWriting();
            }
        }
    }
}
