//! What reading and making movies and sounds with a Mac's own frameworks (AVFoundation) share: a
//! file opened, its tracks, settings, and what the system says went wrong.
#![allow(unsafe_code)]

use std::path::Path;

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_av_foundation::{AVAssetTrack, AVMediaType, AVURLAsset, AVURLAssetPreferPreciseDurationAndTimingKey};
use objc2_core_foundation::CFString;
use objc2_core_media::CMFormatDescription;
use objc2_foundation::{NSDictionary, NSError, NSNumber, NSString, NSURL, NSUnderlyingErrorKey};

/// Settings by their names, as the system takes them.
pub type Settings = Retained<NSDictionary<NSString, AnyObject>>;

// the names of a sound's settings (AVFAudio's, which AVFoundation hands on)
#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {
    static AVFormatIDKey: Option<&'static NSString>;
    static AVSampleRateKey: Option<&'static NSString>;
    static AVNumberOfChannelsKey: Option<&'static NSString>;
    static AVEncoderBitRateKey: Option<&'static NSString>;
    static AVLinearPCMBitDepthKey: Option<&'static NSString>;
    static AVLinearPCMIsBigEndianKey: Option<&'static NSString>;
    static AVLinearPCMIsFloatKey: Option<&'static NSString>;
    static AVLinearPCMIsNonInterleaved: Option<&'static NSString>;
}

/// One of the system's names (a setting's key, a codec's), which an old system may lack.
pub fn name<T: ?Sized>(known: Option<&'static T>) -> Result<&'static T, String> {
    known.ok_or_else(|| "this macOS lacks a setting for movies".to_owned())
}

/// A Core Foundation string as the Foundation one it is the same as.
pub fn bridged(s: &'static CFString) -> &'static NSString {
    // SAFETY: the two are one type to the system (toll-free bridged)
    unsafe { &*std::ptr::from_ref(s).cast::<NSString>() }
}

/// The settings `pairs` name.
pub fn settings(pairs: &[(&NSString, &AnyObject)]) -> Settings {
    let (keys, values): (Vec<&NSString>, Vec<&AnyObject>) = pairs.iter().copied().unzip();
    NSDictionary::from_slices(&keys, &values)
}

/// Sound as 16-bit samples, the channels of a frame one after the other: at the file's own rate and
/// channels, or in as many as `channels` says.
pub fn samples_wanted(channels: Option<u32>) -> Result<Settings, String> {
    let number = NSNumber::new_u32;
    let (format, bits, off) =
        (number(objc2_core_audio_types::kAudioFormatLinearPCM), number(16), NSNumber::new_bool(false));
    let count = channels.map(number);
    // SAFETY: the system's own constant names, there for as long as the app runs
    let mut pairs: Vec<(&NSString, &AnyObject)> = unsafe {
        vec![
            (name(AVFormatIDKey)?, format.as_ref()),
            (name(AVLinearPCMBitDepthKey)?, bits.as_ref()),
            (name(AVLinearPCMIsBigEndianKey)?, off.as_ref()),
            (name(AVLinearPCMIsFloatKey)?, off.as_ref()),
            (name(AVLinearPCMIsNonInterleaved)?, off.as_ref()),
        ]
    };
    if let Some(n) = &count {
        // SAFETY: as above
        pairs.push((unsafe { name(AVNumberOfChannelsKey)? }, n.as_ref()));
    }
    Ok(settings(&pairs))
}

/// Stereo AAC at `rate` frames and `bits` bits a second, for the encoder.
pub fn aac(rate: u32, bits: u32) -> Result<Settings, String> {
    let format = NSNumber::new_u32(objc2_core_audio_types::kAudioFormatMPEG4AAC);
    let (rate, bits, two) = (NSNumber::new_f64(f64::from(rate)), NSNumber::new_u32(bits), NSNumber::new_u32(2));
    // SAFETY: the system's own constant names, there for as long as the app runs
    let pairs: [(&NSString, &AnyObject); 4] = unsafe {
        [
            (name(AVFormatIDKey)?, format.as_ref()),
            (name(AVSampleRateKey)?, rate.as_ref()),
            (name(AVNumberOfChannelsKey)?, two.as_ref()),
            (name(AVEncoderBitRateKey)?, bits.as_ref()),
        ]
    };
    Ok(settings(&pairs))
}

/// What went wrong in the system's words, with its numbers and those of what lies under it, else
/// `what`. (The reason, not the description: that one names the file.)
pub fn said(error: Option<Retained<NSError>>, what: &str) -> String {
    let Some(e) = error else { return what.to_owned() };
    let reason = e.localizedFailureReason().map(|r| r.to_string()).unwrap_or_else(|| what.to_owned());
    // SAFETY: the system's own constant name
    let key = unsafe { NSUnderlyingErrorKey };
    let under = e.userInfo().objectForKey(key).and_then(|u| u.downcast::<NSError>().ok());
    let under = under.map(|u| format!(", {} {}", u.domain(), u.code())).unwrap_or_default();
    format!("{reason} ({} {}{under})", e.domain(), e.code())
}

/// The movie or sound file at `path`, its times to be told exactly.
pub fn open(path: &Path) -> Result<Retained<AVURLAsset>, String> {
    let url = NSURL::from_file_path(path).ok_or("it has no file's path")?;
    let yes = NSNumber::new_bool(true);
    // SAFETY: the one option takes a truth value
    Ok(unsafe {
        let options = settings(&[(AVURLAssetPreferPreciseDurationAndTimingKey, yes.as_ref())]);
        AVURLAsset::URLAssetWithURL_options(&url, Some(&options))
    })
}

/// The first track of `kind` in `asset`; none where it has none. An error where the system reads no
/// tracks of the file at all.
pub fn track(asset: &AVURLAsset, kind: &AVMediaType) -> Result<Option<Retained<AVAssetTrack>>, String> {
    // SAFETY: waits for the file to be looked through, on whichever thread asks (a file on the
    // computer); the way without waiting is for macOS 12 on
    #[allow(deprecated)]
    let (found, all) = unsafe { (asset.tracksWithMediaType(kind), asset.tracks()) };
    if let Some(track) = found.firstObject() {
        return Ok(Some(track));
    }
    if !all.is_empty() {
        return Ok(None);
    }
    let mut error: Option<Retained<NSError>> = None;
    let tracks = NSString::from_str("tracks");
    // SAFETY: a key it has
    let _: isize = unsafe { msg_send![asset, statusOfValueForKey: &*tracks, error: &mut error] };
    Err(said(error, "the system finds no tracks in it"))
}

/// What the first sort of samples in `track` is.
pub fn format_of(track: &AVAssetTrack) -> Option<Retained<CMFormatDescription>> {
    // SAFETY: a track's descriptions are all of this type, though the array doesn't say so
    unsafe {
        let first = track.formatDescriptions().firstObject()?;
        Some(Retained::cast_unchecked::<CMFormatDescription>(first))
    }
}
