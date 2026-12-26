//! Sound files and movies' sound through a Mac's own decoders (AVFoundation's asset reader).

use std::path::Path;
use std::ptr::NonNull;

use objc2::rc::autoreleasepool;
use objc2_av_foundation::{AVAssetReader, AVAssetReaderStatus, AVAssetReaderTrackOutput, AVMediaTypeAudio};
use objc2_core_media::{CMAudioFormatDescriptionGetStreamBasicDescription, CMFormatDescription, CMSampleBuffer};
use tooncraft_core::SoundSamples;

use super::laid::Laid;
use crate::mac_media::{format_of, name, open, said, samples_wanted, track};

/// The sound of the file at `path`, at its own rate and in one or two channels.
pub fn decode(path: &Path) -> Result<SoundSamples, String> {
    let laid = autoreleasepool(|_| read(path))?;
    let whole = laid.whole().ok_or("it has no sound in it")?;
    // (the system goes by a movie's edit itself; what other kinds tell of their encoder's silence it
    // may not)
    Ok(whole.as_the_file_tells_if_longer(path))
}

/// How many frames a second and channels the samples `format` describes have.
fn rate_and_channels(format: &CMFormatDescription) -> Option<(u32, u16)> {
    // SAFETY: what is pointed to belongs to the description, and is copied at once
    let facts = unsafe { CMAudioFormatDescriptionGetStreamBasicDescription(format).as_ref() }?;
    let rate = facts.mSampleRate.round();
    let channels = u16::try_from(facts.mChannelsPerFrame).ok().filter(|c| *c > 0)?;
    (1.0..=1e6).contains(&rate).then_some((rate as u32, channels))
}

fn read(path: &Path) -> Result<Laid, String> {
    let asset = open(path)?;
    // SAFETY: the system's own constant name; the output is of a track of the reader's own asset,
    // and is asked for samples only once the reader has started
    let (reader, output) = unsafe {
        let track = track(&asset, name(AVMediaTypeAudio)?)?.ok_or("it has no sound")?;
        // (more channels than two are mixed down to them)
        let many = format_of(&track).and_then(|f| rate_and_channels(&f)).is_some_and(|(_, c)| c > 2);
        let wanted = samples_wanted(many.then_some(2))?;
        let reader = AVAssetReader::assetReaderWithAsset_error(&asset).map_err(|e| said(Some(e), ""))?;
        let output = AVAssetReaderTrackOutput::assetReaderTrackOutputWithTrack_outputSettings(&track, Some(&wanted));
        output.setAlwaysCopiesSampleData(false);
        if !reader.canAddOutput(&output) {
            return Err("the system has no decoder for its sound".into());
        }
        reader.addOutput(&output);
        if !reader.startReading() {
            return Err(said(reader.error(), "the reader didn't start"));
        }
        (reader, output)
    };
    let mut laid = Laid::default();
    // (each piece's own leavings let go of as it is taken in: a long sound has thousands)
    while autoreleasepool(|_| {
        // SAFETY: the output is its started reader's
        let Some(sample) = (unsafe { output.copyNextSampleBuffer() }) else { return Ok(false) };
        take(&sample, &mut laid).map(|()| true)
    })? {}
    // SAFETY: the reader is this function's own
    unsafe {
        if reader.status() != AVAssetReaderStatus::Completed {
            return Err(said(reader.error(), "reading its sound broke off"));
        }
    }
    Ok(laid)
}

/// A piece of sound put where it is heard.
fn take(sample: &CMSampleBuffer, laid: &mut Laid) -> Result<(), String> {
    // SAFETY: the sample is whole; its bytes are copied to a run as long as it says they are
    unsafe {
        // (samples without any sound only mark something)
        let Some(block) = sample.data_buffer() else { return Ok(()) };
        let format = sample.format_description().ok_or("a piece of its sound says nothing of itself")?;
        let (rate, channels) = rate_and_channels(&format).ok_or("a piece of its sound has no rate")?;
        let mut bytes = vec![0u8; block.data_length()];
        if bytes.is_empty() {
            return Ok(());
        }
        let into = NonNull::from(bytes.as_mut_slice()).cast();
        let done = block.copy_data_bytes(0, bytes.len(), into);
        if done != 0 {
            return Err(format!("a piece of its sound couldn't be copied ({done})"));
        }
        laid.put(sample.presentation_time_stamp().seconds(), rate, channels, &bytes);
    }
    Ok(())
}
