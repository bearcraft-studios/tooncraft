//! Sound: the sound files a project holds, decoded to samples, and what is heard of them.
//!
//! A project keeps each sound file as it was taken in (its bytes, named by the kind of file), with
//! a few facts about it: its name, its channels, its sample rate and its length. Sound rows of the
//! timeline place pieces of those sounds along the frames, each at its own volume; what is heard at
//! any moment is those pieces added together ([`mix`]). The timeline draws each piece as a
//! waveform from a summary of the sound's loudness ([`peaks`]).
//!
//! Every sound is kept as a 16-bit WAV file at 44.1 kHz (with the channels it came with): sounds
//! taken in are turned into one (the system decodes MP3, AAC and FLAC; WAV and AIFF are read here),
//! recordings are made as one. Samples are kept as 16-bit numbers, one or two channels interleaved:
//! a 16-bit WAV file's are read where the file holds them ([`Samples`]), so that a sound takes the
//! memory of its file once, not again beside it.
//!
//! A piece's volume is in decibels: 0 leaves it as it is, −30 and below is silence, +10 the
//! loudest; it may be keyed. Its offset is in frames: at scene frame `f` a piece on frames
//! `s..=e` with offset `o` plays its sound from `(f − s + o) / fps` seconds in.

use std::sync::Arc;

pub mod aiff;
pub mod edges;
pub mod mix;
pub mod peaks;
pub mod wav;

#[cfg(test)]
mod tests;

/// The kinds of sound file a project keeps, by the extension their file has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum SoundType {
    #[default]
    Wav,
    Mp3,
    M4a,
    Flac,
    Aiff,
}

impl SoundType {
    pub const ALL: [SoundType; 5] = [SoundType::Wav, SoundType::Mp3, SoundType::M4a, SoundType::Flac, SoundType::Aiff];

    /// The extension, as the project file names the kind.
    pub fn extension(self) -> &'static str {
        match self {
            SoundType::Wav => "wav",
            SoundType::Mp3 => "mp3",
            SoundType::M4a => "m4a",
            SoundType::Flac => "flac",
            SoundType::Aiff => "aiff",
        }
    }

    /// The kind an extension names (any case; `aif` and `wave` too).
    pub fn from_extension(ext: &str) -> Option<SoundType> {
        match ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
            "wav" | "wave" => Some(SoundType::Wav),
            "mp3" => Some(SoundType::Mp3),
            "m4a" | "aac" | "mp4" => Some(SoundType::M4a),
            "flac" => Some(SoundType::Flac),
            "aiff" | "aif" | "aifc" => Some(SoundType::Aiff),
            _ => None,
        }
    }

    /// The kind the bytes of a file show it is, by their first bytes.
    pub fn sniff(bytes: &[u8]) -> Option<SoundType> {
        let head = bytes.get(..12)?;
        match head {
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'A', b'V', b'E'] => Some(SoundType::Wav),
            [b'F', b'O', b'R', b'M', _, _, _, _, b'A', b'I', b'F', _] => Some(SoundType::Aiff),
            [b'f', b'L', b'a', b'C', ..] => Some(SoundType::Flac),
            [_, _, _, _, b'f', b't', b'y', b'p', ..] => Some(SoundType::M4a),
            [b'I', b'D', b'3', ..] | [0xFF, 0xE0..=0xFF, ..] => Some(SoundType::Mp3),
            _ => None,
        }
    }

    /// Whether the engine reads this kind itself (the others are decoded by the system).
    pub fn read_here(self) -> bool {
        matches!(self, SoundType::Wav | SoundType::Aiff)
    }
}

/// The most channels kept: more are folded into two.
pub const MOST_CHANNELS: u16 = 2;

/// Decoded sound: 16-bit samples, `channels` interleaved, `rate` frames a second.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Pcm {
    pub rate: u32,
    pub channels: u16,
    pub samples: Samples,
}

/// A sound's 16-bit samples, read as a slice: held on their own, or read where a 16-bit WAV file's
/// bytes hold them (shared with the file, never copied: a ten-minute stereo sound is 106 MB once
/// rather than twice).
#[derive(Clone)]
pub struct Samples(Held);

#[derive(Clone)]
enum Held {
    Own(Vec<i16>),
    /// `len` samples from byte `at` of a file, little-endian, as the machine reads them (checked
    /// when made: the bytes lie on a sample's boundary in memory).
    InFile {
        bytes: Arc<Vec<u8>>,
        at: usize,
        len: usize,
    },
}

impl Samples {
    /// The `len` samples from byte `at` of `bytes` (16-bit, little-endian), read in place; none
    /// where the bytes don't hold them, or can't be read as samples where they lie (a machine
    /// reading numbers the other way round, or bytes off a sample's boundary in memory).
    pub fn in_file(bytes: &Arc<Vec<u8>>, at: usize, len: usize) -> Option<Samples> {
        let end = len.checked_mul(2).and_then(|n| n.checked_add(at))?;
        let part = bytes.get(at..end)?;
        if !cfg!(target_endian = "little") || bytemuck::try_cast_slice::<u8, i16>(part).is_err() {
            return None;
        }
        Some(Samples(Held::InFile { bytes: Arc::clone(bytes), at, len }))
    }

    /// Whether they are read in place from a file's bytes (taking no memory of their own).
    pub fn is_in_file(&self) -> bool {
        matches!(self.0, Held::InFile { .. })
    }

    /// The bytes they take beside the file they came from.
    pub fn own_bytes(&self) -> usize {
        match &self.0 {
            Held::Own(v) => v.len() * 2,
            Held::InFile { .. } => 0,
        }
    }
}

impl std::ops::Deref for Samples {
    type Target = [i16];

    fn deref(&self) -> &[i16] {
        match &self.0 {
            Held::Own(v) => v,
            Held::InFile { bytes, at, len } => {
                let part = bytes.get(*at..at.saturating_add(len.saturating_mul(2))).unwrap_or_default();
                bytemuck::try_cast_slice(part).unwrap_or_default()
            }
        }
    }
}

impl From<Vec<i16>> for Samples {
    fn from(v: Vec<i16>) -> Samples {
        Samples(Held::Own(v))
    }
}

impl Default for Samples {
    fn default() -> Samples {
        Samples(Held::Own(Vec::new()))
    }
}

impl PartialEq for Samples {
    fn eq(&self, other: &Samples) -> bool {
        **self == **other
    }
}

impl PartialEq<Vec<i16>> for Samples {
    fn eq(&self, other: &Vec<i16>) -> bool {
        **self == *other.as_slice()
    }
}

impl std::fmt::Debug for Samples {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&**self, f)
    }
}

/// A frame of more than two channels (−1..1) folded into two 16-bit samples: the even channels'
/// mean on the left, the odd ones' on the right.
pub(crate) fn folded(frame: &[f32]) -> [i16; 2] {
    let n = frame.len().max(1);
    let (left, right) = (n.div_ceil(2) as f32, (n / 2).max(1) as f32);
    let l: f32 = frame.iter().step_by(2).sum();
    let r: f32 = frame.iter().skip(1).step_by(2).sum();
    [to_i16(l / left), to_i16(r / right)]
}

/// A sample in −1..1 as a 16-bit number (1 is the largest, 32767).
pub fn to_i16(v: f32) -> i16 {
    if v.is_nan() {
        return 0;
    }
    (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16
}

/// A 16-bit sample in −1..1 (a 16-bit file's numbers come back exactly through [`to_i16`]).
pub fn from_i16(v: i16) -> f32 {
    f32::from(v) / 32768.0
}

impl Pcm {
    /// Samples at `rate` of `channels` (one or two) interleaved; a rate of 0 is taken as 1 and
    /// channels outside 1..=2 as one.
    pub fn new(rate: u32, channels: u16, samples: Vec<i16>) -> Pcm {
        let channels = if (1..=MOST_CHANNELS).contains(&channels) { channels } else { 1 };
        let mut samples = samples;
        samples.truncate(samples.len() - samples.len() % usize::from(channels));
        Pcm { rate: rate.max(1), channels, samples: samples.into() }
    }

    /// Samples in −1..1 of any number of channels interleaved; more than two folded into two
    /// (the even channels' mean on the left, the odd ones' on the right).
    pub fn from_f32(rate: u32, channels: u16, samples: &[f32]) -> Pcm {
        let n = usize::from(channels.max(1));
        if n <= usize::from(MOST_CHANNELS) {
            return Pcm::new(rate, channels.max(1), samples.iter().map(|v| to_i16(*v)).collect());
        }
        let mut out = Vec::with_capacity(samples.len() / n * 2);
        for frame in samples.chunks_exact(n) {
            out.extend(folded(frame));
        }
        Pcm::new(rate, 2, out)
    }

    /// The number of frames (a sample of each channel).
    pub fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels.max(1))
    }

    /// How long it lasts, seconds.
    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / f64::from(self.rate.max(1))
    }

    /// Frame `i` as left and right (a single channel heard on both); silence past the end.
    pub fn frame(&self, i: usize) -> (f32, f32) {
        let c = usize::from(self.channels.max(1));
        let samples: &[i16] = &self.samples;
        let at = |k: usize| samples.get(i * c + k).map_or(0.0, |v| from_i16(*v));
        if c == 1 {
            let v = at(0);
            (v, v)
        } else {
            (at(0), at(1))
        }
    }

    /// Left and right at `t` seconds in, read between frames (straight between the two either
    /// side); silence before the start and from the end on.
    pub fn stereo_at(&self, t: f64) -> (f32, f32) {
        if !t.is_finite() || t < 0.0 {
            return (0.0, 0.0);
        }
        let x = t * f64::from(self.rate.max(1));
        let i = x.floor();
        if i >= self.frames() as f64 {
            return (0.0, 0.0);
        }
        let i = i as usize;
        let f = (x - i as f64) as f32;
        let (a, b) = (self.frame(i), self.frame(i + 1));
        (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f)
    }

    /// The sound at another rate (read between its samples).
    pub fn resampled(&self, rate: u32) -> Pcm {
        let rate = rate.max(1);
        if rate == self.rate {
            return self.clone();
        }
        let frames = (self.frames() as f64 * f64::from(rate) / f64::from(self.rate.max(1))).round() as usize;
        let mut out = Vec::with_capacity(frames * usize::from(self.channels.max(1)));
        for n in 0..frames {
            let (l, r) = self.stereo_at(n as f64 / f64::from(rate));
            if self.channels == 1 {
                out.push(to_i16(l));
            } else {
                out.push(to_i16(l));
                out.push(to_i16(r));
            }
        }
        Pcm::new(rate, self.channels, out)
    }

    /// Frames `from..from + len` (clipped to what there is) as a sound of their own.
    pub fn slice(&self, from: usize, len: usize) -> Pcm {
        let c = usize::from(self.channels.max(1));
        let start = from.min(self.frames()) * c;
        let end = from.saturating_add(len).min(self.frames()) * c;
        Pcm {
            rate: self.rate,
            channels: self.channels,
            samples: self.samples.get(start..end).unwrap_or_default().to_vec().into(),
        }
    }
}

/// The volume's channel among a sound layer's keys.
pub const VOLUME: &str = "v";

/// The rate sounds are kept and played at.
pub const RATE: u32 = 44_100;

/// The Volume slider's ends (decibels): at the low end and below, silence ("Muted").
pub const MUTED: f32 = -30.0;
pub const LOUDEST: f32 = 10.0;
/// The quietest a volume is kept at.
pub const QUIETEST: f32 = -60.0;

/// A piece of sound on a sound row: the sound, how many frames into it the piece starts, its
/// volume (decibels).
#[derive(Clone, Debug, PartialEq)]
pub struct AudioUse {
    pub sound: crate::project::Id,
    pub offset: u32,
    /// Its volume where it has no keys (keys under [`VOLUME`] in the layer's keyframes, at frames
    /// from the drawing's first).
    pub volume: f32,
}

impl AudioUse {
    pub fn new(sound: crate::project::Id) -> AudioUse {
        AudioUse { sound, offset: 0, volume: 0.0 }
    }
}

/// A sound file the project holds, as it was taken in, with what is known of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    pub id: crate::project::Id,
    pub name: String,
    pub kind: SoundType,
    pub channels: u16,
    /// Frames a second, and how long it lasts (seconds), as its facts say.
    pub rate: u32,
    pub duration: f64,
    /// The file.
    pub bytes: Arc<Vec<u8>>,
    /// Its samples once decoded (at once for the kinds read here; the others once the system
    /// hands them in), and their loudness summary.
    pub pcm: Option<Arc<Pcm>>,
    pub peaks: Option<Arc<peaks::Peaks>>,
    /// A video's own sound (read from its movie, never kept as a sound file of its own): the video.
    pub video: Option<crate::project::Id>,
}

impl Sound {
    /// A sound of `kind` from its file's bytes, decoded here when it can be.
    pub fn new(id: crate::project::Id, name: &str, kind: SoundType, bytes: Vec<u8>) -> Sound {
        let mut s = Sound {
            id,
            name: name.to_owned(),
            kind,
            channels: 2,
            rate: 44_100,
            duration: 0.0,
            bytes: Arc::new(bytes),
            pcm: None,
            peaks: None,
            video: None,
        };
        if kind.read_here()
            && let Some(pcm) = decode_kept(&s.bytes)
        {
            s.set_pcm(pcm);
        }
        s
    }

    /// Its decoded samples: its facts and summary from them.
    pub fn set_pcm(&mut self, pcm: Pcm) {
        self.channels = pcm.channels;
        self.rate = pcm.rate;
        self.duration = pcm.seconds();
        self.peaks = Some(Arc::new(peaks::Peaks::of(&pcm)));
        self.pcm = Some(Arc::new(pcm));
    }
}

/// As [`decode`], for a file kept: a 16-bit WAV file's samples (every sound kept is one) read in
/// place from its bytes, shared with them rather than copied.
pub fn decode_kept(bytes: &Arc<Vec<u8>>) -> Option<Pcm> {
    wav::in_place(bytes).or_else(|| decode(bytes))
}

/// Reads a sound file of a kind the engine reads itself (WAV, AIFF), by what its bytes show.
pub fn decode(bytes: &[u8]) -> Option<Pcm> {
    match SoundType::sniff(bytes)? {
        SoundType::Wav => wav::decode(bytes),
        SoundType::Aiff => aiff::decode(bytes),
        _ => None,
    }
}

/// The gain a volume (decibels) turns a piece's samples by: none at 0, silence from just above
/// [`MUTED`] down.
pub fn gain(db: f32) -> f32 {
    if !db.is_finite() || db == 0.0 {
        1.0
    } else if db <= MUTED + 1e-4 {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}
