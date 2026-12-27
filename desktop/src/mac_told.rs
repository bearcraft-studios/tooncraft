//! What a Mac's own frameworks make of a movie, printed by the tests that make one: nobody here has
//! a Mac at hand, so a test that fails there has to say all that tells why.
#![allow(unsafe_code)]

use std::fmt::Write;
use std::path::Path;

use objc2::rc::{Retained, autoreleasepool};
use objc2_av_foundation::{
    AVAssetReader, AVAssetReaderTrackOutput, AVAssetTrack, AVMediaTypeAudio, AVMediaTypeVideo, AVURLAsset,
};
use objc2_core_media::{CMSampleBuffer, CMTime, CMTimeRange, kCMTimePositiveInfinity};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRow,
    CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetDataSize, CVPixelBufferGetHeight,
    CVPixelBufferGetHeightOfPlane, CVPixelBufferGetPixelFormatType, CVPixelBufferGetPlaneCount, CVPixelBufferGetWidth,
    CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    kCVImageBufferAlphaChannelModeKey, kCVImageBufferYCbCrMatrixKey, kCVPixelBufferPixelFormatTypeKey,
    kCVPixelFormatType_32BGRA, kCVPixelFormatType_64ARGB, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
    kCVPixelFormatType_4444AYpCbCr16,
};
use objc2_foundation::NSNumber;

use crate::mac_media::{Settings, bridged, format_of, name, open, said, samples_wanted, settings, track};
use crate::video_decode::mac::{Reader, attached};

fn time(t: CMTime) -> String {
    let (value, scale) = (t.value, t.timescale);
    // SAFETY: a time of its own
    format!("{value}/{scale} ({:.5} s)", unsafe { t.seconds() })
}

fn four(code: u32) -> String {
    let letters = code.to_be_bytes();
    if letters.iter().all(u8::is_ascii_graphic) { letters.map(char::from).iter().collect() } else { code.to_string() }
}

/// The boxes with a movie's facts: their names and sizes, and what those with times in them hold.
fn boxes(b: &[u8], deep: usize, out: &mut String) {
    let mut at = 0;
    while at + 8 <= b.len() {
        let size = u32::from_be_bytes(b[at..at + 4].try_into().unwrap()) as usize;
        let (kind, end) = (&b[at + 4..at + 8], if size < 8 { b.len() } else { (at + size).min(b.len()) });
        let body = &b[(at + 8).min(end)..end];
        write!(out, "\n{:deep$}{} {size}", "", String::from_utf8_lossy(kind)).unwrap();
        match kind {
            b"moov" | b"trak" | b"edts" | b"mdia" | b"minf" | b"stbl" => boxes(body, deep + 2, out),
            b"elst" | b"sgpd" | b"sbgp" | b"mvhd" | b"tkhd" | b"mdhd" | b"stts" | b"ctts" | b"stsd" => {
                let hex: String = body.iter().take(200).map(|v| format!("{v:02x}")).collect();
                write!(out, " {hex}").unwrap();
            }
            _ => {}
        }
        at = end;
    }
}

/// What the file says, and what the system says of its track.
unsafe fn facts(path: &Path, asset: &AVURLAsset, track: &AVAssetTrack, out: &mut String) {
    let bytes = std::fs::read(path).unwrap_or_default();
    boxes(&bytes, 0, out);
    let edges = tooncraft_engine::audio::edges::Edges::read(&mut std::io::Cursor::new(&bytes));
    write!(out, "\nour edges {edges:?}, first picture {:?}", tooncraft_core::first_picture(path)).unwrap();
    // SAFETY: the track is the asset's; all of this is only read
    unsafe {
        let (range, turn, size) = (track.timeRange(), track.preferredTransform(), track.naturalSize());
        write!(
            out,
            "\nasset {}, track from {} for {}, {} units a second, {} fps, least {}\nsize {} x {}, turn {} {} {} {} {} {}",
            time(asset.duration()),
            time(range.start),
            time(range.duration),
            track.naturalTimeScale(),
            track.nominalFrameRate(),
            time(track.minFrameDuration()),
            size.width,
            size.height,
            turn.a,
            turn.b,
            turn.c,
            turn.d,
            turn.tx,
            turn.ty
        )
        .unwrap();
        for s in track.segments().iter() {
            let map = s.timeMapping();
            write!(
                out,
                "\nedit (empty {}): {} for {} shown from {} for {}",
                s.isEmpty(),
                time(map.source.start),
                time(map.source.duration),
                time(map.target.start),
                time(map.target.duration)
            )
            .unwrap();
        }
        if let Some(format) = format_of(track) {
            write!(out, "\nsamples {}: {:?}", four(format.media_sub_type()), *format).unwrap();
        }
    }
}

type Reading = (Retained<AVAssetReader>, Retained<AVAssetReaderTrackOutput>);

/// Reads `track` from `from` on, as the app does.
unsafe fn reading(asset: &AVURLAsset, track: &AVAssetTrack, wanted: &Settings, from: f64) -> Result<Reading, String> {
    // SAFETY: the output is of the asset's own track, in a form the system knows
    unsafe {
        let reader = AVAssetReader::assetReaderWithAsset_error(asset).map_err(|e| said(Some(e), ""))?;
        let output = AVAssetReaderTrackOutput::assetReaderTrackOutputWithTrack_outputSettings(track, Some(wanted));
        output.setAlwaysCopiesSampleData(false);
        if !reader.canAddOutput(&output) {
            return Err("not in this form".into());
        }
        reader.addOutput(&output);
        if from > 0.0 {
            reader.setTimeRange(CMTimeRange::new(CMTime::with_seconds(from, 90_000), kCMTimePositiveInfinity));
        }
        if !reader.startReading() {
            return Err(said(reader.error(), "the reader didn't start"));
        }
        Ok((reader, output))
    }
}

/// A sample's own time and length, and those left of it by what is to be cut off it.
unsafe fn times(s: &CMSampleBuffer) -> String {
    // SAFETY: the sample is whole
    unsafe {
        format!(
            "at {} for {}, put out at {} for {}",
            time(s.presentation_time_stamp()),
            time(s.duration()),
            time(s.output_presentation_time_stamp()),
            time(s.output_duration())
        )
    }
}

/// A picture's form, and where `map` is set how bright (and how opaque) it is at 8 × 8 places.
unsafe fn picture(b: &CVPixelBuffer, map: bool) -> String {
    let (w, h, planes) = (CVPixelBufferGetWidth(b), CVPixelBufferGetHeight(b), CVPixelBufferGetPlaneCount(b));
    let format = CVPixelBufferGetPixelFormatType(b);
    // (the bytes a pixel, that of its brightness or green, that of its opacity)
    #[allow(non_upper_case_globals)]
    let (each, bright, opaque) = match format {
        kCVPixelFormatType_32BGRA => (4, 1, Some(3)),
        kCVPixelFormatType_64ARGB => (8, 4, Some(0)),
        kCVPixelFormatType_4444AYpCbCr16 => (8, 3, Some(1)),
        _ => (1, 0, None),
    };
    // SAFETY: the picture is locked while it is read, each place within its rows
    unsafe {
        CVPixelBufferLockBaseAddress(b, CVPixelBufferLockFlags::ReadOnly);
        let (base, row) = if planes > 0 {
            (CVPixelBufferGetBaseAddressOfPlane(b, 0), CVPixelBufferGetBytesPerRowOfPlane(b, 0))
        } else {
            (CVPixelBufferGetBaseAddress(b), CVPixelBufferGetBytesPerRow(b))
        };
        let base = base.cast::<u8>();
        let more: Vec<(usize, usize)> = (0..planes)
            .map(|n| (CVPixelBufferGetBytesPerRowOfPlane(b, n), CVPixelBufferGetHeightOfPlane(b, n)))
            .collect();
        let (matrix, alpha) =
            (attached(b, kCVImageBufferYCbCrMatrixKey), attached(b, kCVImageBufferAlphaChannelModeKey));
        let mut out = format!(
            "{} {w} x {h}, {row} bytes a row, planes {more:?}, {} bytes, matrix {matrix:?}, alpha {alpha:?}",
            four(format),
            CVPixelBufferGetDataSize(b)
        );
        let at = |x: usize, y: usize, n: usize| *base.add(y * row + x * each + n);
        if base.is_null() || (w * each > row && row > 0) {
            out.push_str(", no rows to read");
        } else if w > 20 && h > 20 {
            write!(out, ", at 20, 20: {}", at(20, 20, bright)).unwrap();
            let places = (0..8).filter(|_| map).map(|i| i * h / 8 + h / 16);
            for y in places {
                let across =
                    |n: usize| (0..8).map(|i| format!("{:4}", at(i * w / 8 + w / 16, y, n))).collect::<String>();
                write!(out, "\n    row {y:4}:{}", across(bright)).unwrap();
                if let Some(n) = opaque {
                    write!(out, "   opaque{}", across(n)).unwrap();
                }
            }
        }
        CVPixelBufferUnlockBaseAddress(b, CVPixelBufferLockFlags::ReadOnly);
        out
    }
}

/// The movie at `path` and its pictures from `from` seconds on, in each form it may be asked for.
pub fn pictures(path: &Path, from: f64) -> String {
    let mut out = format!("---- {} from {from} s", path.display());
    let done = autoreleasepool(|_| -> Result<(), String> {
        let asset = open(path)?;
        // SAFETY: the system's own names; the track is the asset's, each sample is looked at while held
        unsafe {
            let track = track(&asset, name(AVMediaTypeVideo)?)?.ok_or("no pictures")?;
            facts(path, &asset, &track, &mut out);
            let taken = Reader::open(path).map(|r| r.takes_it_for());
            write!(out, "\nthe app takes it for {taken:?}").unwrap();
            // (the forms of more than eight bits only for the pictures that have them: asked for one a
            // decoder can't give, the system may stop the program)
            let prores = format_of(&track).is_some_and(|f| four(f.media_sub_type()).starts_with("ap4"));
            let forms = if prores {
                [kCVPixelFormatType_32BGRA, kCVPixelFormatType_64ARGB, kCVPixelFormatType_4444AYpCbCr16]
            } else {
                [kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, kCVPixelFormatType_32BGRA, 0]
            };
            for form in forms.into_iter().filter(|f| *f != 0) {
                let number = NSNumber::new_u32(form);
                let wanted = settings(&[(bridged(kCVPixelBufferPixelFormatTypeKey), number.as_ref())]);
                let (reader, output) = match reading(&asset, &track, &wanted, from) {
                    Ok(reading) => reading,
                    Err(e) => {
                        write!(out, "\nasked for {}: {e}", four(form)).unwrap();
                        continue;
                    }
                };
                write!(out, "\nasked for {}:", four(form)).unwrap();
                let first = form == forms[0];
                // (every picture once, only the first ones in the other forms)
                for n in 0..if first { 40 } else { 2 } {
                    let Some(s) = output.copyNextSampleBuffer() else { break };
                    let shown = s.image_buffer().map_or("no picture".to_owned(), |b| picture(&b, n < 2));
                    write!(out, "\n  {n}: {}: {shown}", times(&s)).unwrap();
                }
                write!(out, "\n  then {:?} {}", reader.status(), said(reader.error(), "no error")).unwrap();
                reader.cancelReading();
            }
        }
        Ok(())
    });
    if let Err(e) = done {
        write!(out, "\nnot read: {e}").unwrap();
    }
    out
}

/// The movie at `path` and its sound: each piece's times and frames, and the first loud frame in it.
pub fn sound(path: &Path) -> String {
    let mut out = format!("---- the sound of {}", path.display());
    let done = autoreleasepool(|_| -> Result<(), String> {
        let asset = open(path)?;
        // SAFETY: as above; a piece's bytes are copied to a run as long as it says they are
        unsafe {
            let track = track(&asset, name(AVMediaTypeAudio)?)?.ok_or("no sound")?;
            facts(path, &asset, &track, &mut out);
            let (reader, output) = reading(&asset, &track, &samples_wanted(None)?, 0.0)?;
            let (mut n, mut all, mut heard) = (0, 0, false);
            while let Some(s) = output.copyNextSampleBuffer() {
                let mut bytes = vec![0u8; s.data_buffer().map_or(0, |b| b.data_length())];
                if let (Some(b), false) = (s.data_buffer(), bytes.is_empty()) {
                    b.copy_data_bytes(0, bytes.len(), std::ptr::NonNull::from(bytes.as_mut_slice()).cast());
                }
                let frames = usize::try_from(s.num_samples()).unwrap_or(0).max(1);
                let each = (bytes.len() / frames).max(2);
                let loud =
                    bytes.chunks_exact(each).position(|f| i16::from_le_bytes([f[0], f[1]]).unsigned_abs() > 4000);
                if n < 4 || (loud.is_some() && !heard) {
                    let (long, before) = (bytes.len(), all);
                    let at = times(&s);
                    write!(
                        out,
                        "\n  {n}: {at}: {frames} frames, {long} bytes, {before} frames before, loud from {loud:?}"
                    )
                    .unwrap();
                }
                heard |= loud.is_some();
                (n, all) = (n + 1, all + frames);
            }
            let end = said(reader.error(), "no error");
            write!(out, "\n  {n} pieces, {all} frames, then {:?} {end}", reader.status()).unwrap();
        }
        Ok(())
    });
    if let Err(e) = done {
        write!(out, "\nnot read: {e}").unwrap();
    }
    out
}
