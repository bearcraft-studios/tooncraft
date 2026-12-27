//! MP4 and QuickTime movies around H.264 video (or, in a QuickTime movie, ProRes 4444 with its
//! alpha), with an AAC sound track when there is sound: written from the access units the encoders
//! hand out (the pictures in decoding order, each with its presentation time; the sound's in order,
//! 1024 frames each), and read back for their samples (to rewrap a movie a system's writer made).
//!
//! The video is tagged with BT.709 primaries and matrix and the sRGB transfer, in the video range.
//! H.264 units come in the byte-stream form (start codes) or already length-prefixed; parameter
//! sets go in the sample description, delimiters are left out. A ProRes picture is a sample as it
//! is, every one a key frame. The sound's description carries the encoder's own setup (its
//! AudioSpecificConfig).

use std::io::{self, Seek, SeekFrom, Write};

/// A movie's container.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Container {
    #[default]
    Mp4,
    QuickTime,
}

impl Container {
    pub fn extension(self) -> &'static str {
        match self {
            Container::Mp4 => "mp4",
            Container::QuickTime => "mov",
        }
    }

    pub fn mime(self) -> &'static str {
        match self {
            Container::Mp4 => "video/mp4",
            Container::QuickTime => "video/quicktime",
        }
    }
}

/// A movie's video codec.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum VideoCodec {
    #[default]
    H264,
    /// ProRes 4444 with alpha (`ap4h`), QuickTime movies only.
    ProRes4444,
}

/// The colour tags: BT.709 primaries, the sRGB transfer, the BT.709 matrix.
const PRIMARIES: u16 = 1;
const TRANSFER: u16 = 13;
const MATRIX: u16 = 1;

struct Sample {
    offset: u64,
    size: u32,
    /// Presentation time, in the media's ticks.
    pts: i64,
    key: bool,
}

/// NAL units of length-prefixed data (four-byte lengths).
pub fn prefixed_units(data: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while let Some(len) = data.get(at..at + 4).and_then(|b| b.try_into().ok()).map(u32::from_be_bytes) {
        let Some(unit) = data.get(at + 4..at + 4 + len as usize) else { break };
        out.push(unit);
        at += 4 + len as usize;
    }
    out
}

/// NAL units of a byte stream: between start codes.
pub fn units(data: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut start: Option<usize> = None;
    while i + 3 <= data.len() {
        if data.get(i..i + 3) == Some(&[0, 0, 1]) {
            if let Some(s) = start {
                // a four-byte code's leading zero belongs to it
                let mut end = i;
                while end > s && data.get(end - 1) == Some(&0) {
                    end -= 1;
                }
                if let Some(u) = data.get(s..end) {
                    out.push(u);
                }
            }
            i += 3;
            start = Some(i);
        } else {
            i += 1;
        }
    }
    if let Some(u) = start.and_then(|s| data.get(s..)) {
        out.push(u);
    }
    out.retain(|u| !u.is_empty());
    out
}

fn unit_type(u: &[u8]) -> u8 {
    u.first().map_or(0, |b| b & 0x1F)
}

/// Frames of sound in each AAC access unit.
pub const AAC_FRAMES: u32 = 1024;

/// A movie's AAC sound track, as written or read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioTrack {
    /// Frames a second, and channels.
    pub rate: u32,
    pub channels: u16,
    /// The encoder's setup (AudioSpecificConfig).
    pub config: Vec<u8>,
    /// The access units, in order (as read; empty while writing).
    pub samples: Vec<Vec<u8>>,
    /// How many frames of silence the encoder put before the sound, as the movie's edit says.
    pub lead: u32,
}

/// Writes a movie of one video track, and an AAC one beside it when given.
pub struct MovieWriter<W: Write + Seek> {
    out: W,
    container: Container,
    codec: VideoCodec,
    width: u32,
    height: u32,
    /// Ticks a second, and a frame's ticks.
    timescale: u32,
    frame: u32,
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
    samples: Vec<Sample>,
    /// The sound track's settings and its access units' places (offset, size).
    audio: Option<AudioTrack>,
    audio_samples: Vec<(u64, u32)>,
    /// Where the space before the media data's box starts, and the data itself.
    mdat_at: u64,
    pos: u64,
}

fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 8);
    out.extend_from_slice(&((body.len() + 8) as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out
}

fn full(kind: &[u8; 4], version: u8, flags: u32, body: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(body.len() + 4);
    b.push(version);
    b.extend_from_slice(&flags.to_be_bytes()[1..]);
    b.extend_from_slice(body);
    boxed(kind, &b)
}

fn be16(v: u16) -> [u8; 2] {
    v.to_be_bytes()
}

fn be32(v: u32) -> [u8; 4] {
    v.to_be_bytes()
}

/// A media handler box.
fn handler(qt: bool, kind: &[u8; 4], sub: &[u8; 4], name: &str) -> Vec<u8> {
    let mut h = Vec::new();
    h.extend_from_slice(if qt { kind } else { &[0; 4] });
    h.extend_from_slice(sub);
    h.extend_from_slice(&[0; 12]);
    if qt {
        h.push(name.len() as u8);
        h.extend_from_slice(name.as_bytes());
    } else {
        h.extend_from_slice(name.as_bytes());
        h.push(0);
    }
    full(b"hdlr", 0, 0, &h)
}

/// The data's place: in this file.
fn data_info(qt: bool) -> Vec<u8> {
    let entry = if qt { full(b"alis", 0, 1, &[]) } else { full(b"url ", 0, 1, &[]) };
    let mut d = be32(1).to_vec();
    d.extend_from_slice(&entry);
    boxed(b"dinf", &full(b"dref", 0, 0, &d))
}

/// A descriptor of an elementary stream descriptor: its tag, its length in four bytes (seven bits
/// each), its body.
fn descriptor(tag: u8, body: &[u8]) -> Vec<u8> {
    let n = body.len().min(0x0FFF_FFFF) as u32;
    let seven = |shift: u32| ((n >> shift) & 0x7F) as u8;
    let mut d = vec![tag, 0x80 | seven(21), 0x80 | seven(14), 0x80 | seven(7), seven(0)];
    d.extend_from_slice(body);
    d
}

/// An AAC stream's descriptor: the decoder's settings (MPEG-4 audio, its buffer and bit rates)
/// round the encoder's setup.
fn es_descriptor(config: &[u8], buffer: u32, most: u32, average: u32) -> Vec<u8> {
    let mut dc = vec![0x40, 0x15];
    dc.extend_from_slice(&buffer.min(0xFF_FFFF).to_be_bytes()[1..]);
    dc.extend_from_slice(&be32(most));
    dc.extend_from_slice(&be32(average));
    dc.extend_from_slice(&descriptor(0x05, config));
    let mut es = vec![0, 0, 0];
    es.extend_from_slice(&descriptor(0x04, &dc));
    es.extend_from_slice(&descriptor(0x06, &[0x02]));
    descriptor(0x03, &es)
}

/// The encoder's setup inside the descriptors `data` (an elementary stream descriptor's, its
/// version and flags left out): into the stream's and the decoder's, to the setup.
fn config_in(data: &[u8], depth: u8) -> Option<Vec<u8>> {
    let mut at = 0usize;
    while let Some(&tag) = data.get(at) {
        let mut len = 0usize;
        let mut i = at + 1;
        for _ in 0..4 {
            let b = *data.get(i)?;
            len = (len << 7) | usize::from(b & 0x7F);
            i += 1;
            if b & 0x80 == 0 {
                break;
            }
        }
        let body = data.get(i..i + len)?;
        match tag {
            0x05 => return Some(body.to_vec()),
            // the stream's own: its id and flags (and what the flags add) before what it holds
            0x03 if depth < 4 => {
                let flags = *body.get(2)?;
                let mut skip = 3;
                if flags & 0x80 != 0 {
                    skip += 2;
                }
                if flags & 0x40 != 0 {
                    skip += 1 + usize::from(*body.get(skip)?);
                }
                if flags & 0x20 != 0 {
                    skip += 2;
                }
                if let Some(c) = config_in(body.get(skip..)?, depth + 1) {
                    return Some(c);
                }
            }
            // the decoder's: its type, stream kind, buffer and rates before the setup
            0x04 if depth < 4 => {
                if let Some(c) = config_in(body.get(13..)?, depth + 1) {
                    return Some(c);
                }
            }
            _ => {}
        }
        at = i + len;
    }
    None
}

/// What says that a sound track's edit is all the silence there is to leave out (the QuickTime file
/// format's "encoder delay" pages): all `units` decode from the one before them on. A sound without
/// it is taken for one that says nothing of its encoder's silence, and Apple's players leave out
/// 2112 frames more than the edit does.
fn rolls(units: u32) -> Vec<u8> {
    let mut kind = b"roll".to_vec();
    for v in [2u32, 1] {
        kind.extend_from_slice(&be32(v)); // two bytes a kind, one kind
    }
    kind.extend_from_slice(&be16((-1i16).cast_unsigned()));
    let mut of = b"roll".to_vec();
    for v in [1, units, 1] {
        of.extend_from_slice(&be32(v)); // one run: every unit is of the first kind
    }
    [full(b"sgpd", 1, 0, &kind), full(b"sbgp", 0, 0, &of)].concat()
}

/// The identity matrix boxes carry.
fn matrix() -> Vec<u8> {
    [0x0001_0000u32, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000].iter().flat_map(|v| v.to_be_bytes()).collect()
}

impl<W: Write + Seek> MovieWriter<W> {
    /// Starts an H.264 movie of `width` × `height` frames, `fps` a second.
    pub fn new(out: W, container: Container, width: u32, height: u32, fps: u32) -> io::Result<MovieWriter<W>> {
        MovieWriter::with_codec(out, container, VideoCodec::H264, width, height, fps)
    }

    /// Starts a movie of `codec`, `width` × `height` frames, `fps` a second.
    pub fn with_codec(
        mut out: W,
        container: Container,
        codec: VideoCodec,
        width: u32,
        height: u32,
        fps: u32,
    ) -> io::Result<MovieWriter<W>> {
        let fps = fps.clamp(1, 1000);
        let ftyp = match container {
            Container::Mp4 => {
                let mut b = b"isom".to_vec();
                b.extend_from_slice(&be32(0x200));
                b.extend_from_slice(b"isomiso2avc1mp41");
                boxed(b"ftyp", &b)
            }
            Container::QuickTime => {
                let mut b = b"qt  ".to_vec();
                b.extend_from_slice(&be32(0x200));
                b.extend_from_slice(b"qt  ");
                boxed(b"ftyp", &b)
            }
        };
        out.write_all(&ftyp)?;
        let mdat_at = ftyp.len() as u64;
        // room for a 64-bit size should the data grow past 4 GB, then the data's box
        let spare: &[u8; 4] = if container == Container::QuickTime { b"wide" } else { b"free" };
        out.write_all(&be32(8))?;
        out.write_all(spare)?;
        out.write_all(&be32(0))?;
        out.write_all(b"mdat")?;
        Ok(MovieWriter {
            out,
            container,
            codec,
            width,
            height,
            timescale: fps * 1000,
            frame: 1000,
            sps: None,
            pps: None,
            samples: Vec::new(),
            audio: None,
            audio_samples: Vec::new(),
            mdat_at,
            pos: mdat_at + 16,
        })
    }

    /// Gives the movie an AAC sound track of `channels` (one or two) at `rate` frames a second;
    /// `config` is the encoder's setup (it may come later, through [`MovieWriter::audio_config`]).
    pub fn audio(&mut self, rate: u32, channels: u16, config: &[u8]) {
        let (rate, channels) = (rate.clamp(1, 0xFFFF), channels.clamp(1, 2));
        self.audio = Some(AudioTrack { rate, channels, config: config.to_vec(), samples: Vec::new(), lead: 0 });
    }

    /// The sound encoder's setup, once it gives it.
    pub fn audio_config(&mut self, config: &[u8]) {
        if let Some(a) = &mut self.audio {
            a.config = config.to_vec();
        }
    }

    /// How many frames of silence the encoder put before the sound: players leave them out.
    pub fn audio_lead(&mut self, frames: u32) {
        if let Some(a) = &mut self.audio {
            a.lead = frames;
        }
    }

    /// Adds the sound's next access unit (1024 frames); nothing without a sound track.
    pub fn audio_sample(&mut self, data: &[u8]) -> io::Result<()> {
        if self.audio.is_none() || data.is_empty() {
            return Ok(());
        }
        self.out.write_all(data)?;
        self.audio_samples.push((self.pos, data.len() as u32));
        self.pos += data.len() as u64;
        Ok(())
    }

    /// Takes the parameter sets out of `data`, a byte stream.
    pub fn config(&mut self, data: &[u8]) {
        self.config_units(&units(data));
    }

    /// Takes the parameter sets out of `units`.
    pub fn config_units(&mut self, units: &[&[u8]]) {
        for &u in units {
            match unit_type(u) {
                7 if self.sps.is_none() => self.sps = Some(u.to_vec()),
                8 if self.pps.is_none() => self.pps = Some(u.to_vec()),
                _ => {}
            }
        }
    }

    /// Adds an access unit (a byte stream) shown at `pts_us` microseconds; `key` when it can be
    /// started from (an IDR picture in it says so too).
    pub fn sample(&mut self, data: &[u8], pts_us: i64, key: bool) -> io::Result<()> {
        self.sample_units(&units(data), pts_us, key)
    }

    /// Adds an access unit of length-prefixed units, as [`MovieWriter::sample`].
    pub fn sample_prefixed(&mut self, data: &[u8], pts_us: i64, key: bool) -> io::Result<()> {
        self.sample_units(&prefixed_units(data), pts_us, key)
    }

    /// Adds a whole picture (a ProRes frame) shown at `pts_us` microseconds, a key frame.
    pub fn frame(&mut self, data: &[u8], pts_us: i64) -> io::Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        self.out.write_all(data)?;
        let pts = (pts_us as f64 * f64::from(self.timescale) / 1e6).round() as i64;
        self.samples.push(Sample { offset: self.pos, size: data.len() as u32, pts, key: true });
        self.pos += data.len() as u64;
        Ok(())
    }

    fn sample_units(&mut self, units: &[&[u8]], pts_us: i64, key: bool) -> io::Result<()> {
        let mut body = Vec::new();
        let mut idr = false;
        for &u in units {
            match unit_type(u) {
                7 => {
                    if self.sps.is_none() {
                        self.sps = Some(u.to_vec());
                    }
                }
                8 => {
                    if self.pps.is_none() {
                        self.pps = Some(u.to_vec());
                    }
                }
                9 => {}
                t => {
                    idr |= t == 5;
                    body.extend_from_slice(&be32(u.len() as u32));
                    body.extend_from_slice(u);
                }
            }
        }
        if body.is_empty() {
            return Ok(());
        }
        self.out.write_all(&body)?;
        let pts = (pts_us as f64 * f64::from(self.timescale) / 1e6).round() as i64;
        self.samples.push(Sample { offset: self.pos, size: body.len() as u32, pts, key: key || idr });
        self.pos += body.len() as u64;
        Ok(())
    }

    /// The video samples written so far (a movie with none has no pictures).
    pub fn frames(&self) -> usize {
        self.samples.len()
    }

    /// Writes the movie's index; the output back.
    pub fn finish(mut self) -> io::Result<W> {
        let data = self.pos - self.mdat_at - 8;
        if let Ok(small) = u32::try_from(data) {
            self.out.seek(SeekFrom::Start(self.mdat_at + 8))?;
            self.out.write_all(&be32(small))?;
        } else {
            self.out.seek(SeekFrom::Start(self.mdat_at))?;
            self.out.write_all(&be32(1))?;
            self.out.write_all(b"mdat")?;
            self.out.write_all(&(data + 8).to_be_bytes())?;
        }
        self.out.seek(SeekFrom::Start(self.pos))?;
        let moov = self.moov();
        self.out.write_all(&moov)?;
        self.out.flush()?;
        Ok(self.out)
    }

    /// Decoding times: the presentation times in order, moved back if needed so no frame is
    /// shown before it is decoded; and how far back (the edit's start).
    fn times(&self) -> (Vec<i64>, Vec<i64>, i64) {
        let pts: Vec<i64> = self.samples.iter().map(|s| s.pts).collect();
        let mut sorted = pts.clone();
        sorted.sort_unstable();
        let shift = pts.iter().zip(&sorted).map(|(p, d)| p - d).min().unwrap_or(0).min(0);
        let dts: Vec<i64> = sorted.iter().map(|d| d + shift).collect();
        let offsets = pts.iter().zip(&dts).map(|(p, d)| p - d).collect();
        let first = pts.iter().min().copied().unwrap_or(0);
        let edit = first - dts.first().copied().unwrap_or(0);
        (dts, offsets, edit)
    }

    fn moov(&self) -> Vec<u8> {
        let qt = self.container == Container::QuickTime;
        let (dts, offsets, edit) = self.times();
        let n = self.samples.len();
        let end = dts.last().map_or(0, |d| d + i64::from(self.frame));
        let first_pts = self.samples.iter().map(|s| s.pts).min().unwrap_or(0);
        let last_pts = self.samples.iter().map(|s| s.pts).max().unwrap_or(0);
        let media_duration = (end - dts.first().copied().unwrap_or(0)).max(0) as u64;
        let shown = if n == 0 { 0 } else { (last_pts + i64::from(self.frame) - first_pts).max(0) as u64 };
        let movie_ms = |ticks: u64| (ticks * 1000 / u64::from(self.timescale.max(1))) as u32;

        let mut tkhd = Vec::new();
        tkhd.extend_from_slice(&[0; 8]);
        tkhd.extend_from_slice(&be32(1));
        tkhd.extend_from_slice(&[0; 4]);
        tkhd.extend_from_slice(&be32(movie_ms(shown)));
        tkhd.extend_from_slice(&[0; 8]);
        tkhd.extend_from_slice(&[0; 4]); // layer, alternate group
        tkhd.extend_from_slice(&[0; 4]); // volume, reserved
        tkhd.extend_from_slice(&matrix());
        tkhd.extend_from_slice(&be32(self.width << 16));
        tkhd.extend_from_slice(&be32(self.height << 16));
        let tkhd = full(b"tkhd", 0, 3, &tkhd);

        // an edit starting where the first frame shows, when decoding starts earlier
        let edts = if edit != 0 {
            let mut e = Vec::new();
            e.extend_from_slice(&be32(1));
            e.extend_from_slice(&be32(movie_ms(shown)));
            e.extend_from_slice(&be32(edit as u32));
            e.extend_from_slice(&be32(0x0001_0000));
            boxed(b"edts", &full(b"elst", 0, 0, &e))
        } else {
            Vec::new()
        };

        let mut mdhd = Vec::new();
        mdhd.extend_from_slice(&[0; 8]);
        mdhd.extend_from_slice(&be32(self.timescale));
        mdhd.extend_from_slice(&be32(media_duration.min(u64::from(u32::MAX)) as u32));
        mdhd.extend_from_slice(&be16(0x55C4)); // undetermined language
        mdhd.extend_from_slice(&[0; 2]);
        let mdhd = full(b"mdhd", 0, 0, &mdhd);

        let hdlr = handler(qt, b"mhlr", b"vide", "VideoHandler");

        let vmhd = full(b"vmhd", 0, 1, &[0; 8]);
        let dinf = data_info(qt);

        let stbl = {
            let mut b = self.stsd();
            // times between decodings: runs of equal steps
            let mut runs: Vec<(u32, u32)> = Vec::new();
            for i in 0..n {
                let next = dts.get(i + 1).copied().unwrap_or(end);
                let step = (next - dts.get(i).copied().unwrap_or(0)).max(0) as u32;
                match runs.last_mut() {
                    Some((count, s)) if *s == step => *count += 1,
                    _ => runs.push((1, step)),
                }
            }
            let mut stts = be32(runs.len() as u32).to_vec();
            for (count, step) in &runs {
                stts.extend_from_slice(&be32(*count));
                stts.extend_from_slice(&be32(*step));
            }
            b.extend_from_slice(&full(b"stts", 0, 0, &stts));
            if offsets.iter().any(|o| *o != 0) {
                let mut runs: Vec<(u32, u32)> = Vec::new();
                for o in &offsets {
                    let o = (*o).max(0) as u32;
                    match runs.last_mut() {
                        Some((count, v)) if *v == o => *count += 1,
                        _ => runs.push((1, o)),
                    }
                }
                let mut ctts = be32(runs.len() as u32).to_vec();
                for (count, v) in &runs {
                    ctts.extend_from_slice(&be32(*count));
                    ctts.extend_from_slice(&be32(*v));
                }
                b.extend_from_slice(&full(b"ctts", 0, 0, &ctts));
            }
            if !self.samples.iter().all(|s| s.key) {
                let keys: Vec<u32> =
                    self.samples.iter().enumerate().filter(|(_, s)| s.key).map(|(i, _)| i as u32 + 1).collect();
                let mut stss = be32(keys.len() as u32).to_vec();
                for k in keys {
                    stss.extend_from_slice(&be32(k));
                }
                b.extend_from_slice(&full(b"stss", 0, 0, &stss));
            }
            // a chunk per sample
            let mut stsc = be32(1).to_vec();
            stsc.extend_from_slice(&be32(1));
            stsc.extend_from_slice(&be32(1));
            stsc.extend_from_slice(&be32(1));
            b.extend_from_slice(&full(b"stsc", 0, 0, &stsc));
            let mut stsz = be32(0).to_vec();
            stsz.extend_from_slice(&be32(n as u32));
            for s in &self.samples {
                stsz.extend_from_slice(&be32(s.size));
            }
            b.extend_from_slice(&full(b"stsz", 0, 0, &stsz));
            let big = self.samples.iter().any(|s| s.offset > u64::from(u32::MAX));
            let mut co = be32(n as u32).to_vec();
            for s in &self.samples {
                if big {
                    co.extend_from_slice(&s.offset.to_be_bytes());
                } else {
                    co.extend_from_slice(&be32(s.offset as u32));
                }
            }
            b.extend_from_slice(&full(if big { b"co64" } else { b"stco" }, 0, 0, &co));
            boxed(b"stbl", &b)
        };

        let mut minf = vmhd;
        if qt {
            minf.extend_from_slice(&handler(qt, b"dhlr", b"alis", "DataHandler"));
        }
        minf.extend_from_slice(&dinf);
        minf.extend_from_slice(&stbl);
        let minf = boxed(b"minf", &minf);
        let mut mdia = mdhd;
        mdia.extend_from_slice(&hdlr);
        mdia.extend_from_slice(&minf);
        let mdia = boxed(b"mdia", &mdia);
        let mut trak = tkhd;
        trak.extend_from_slice(&edts);
        trak.extend_from_slice(&mdia);
        let trak = boxed(b"trak", &trak);
        let sound = self.audio_trak();
        let video_ms = movie_ms(shown);
        let total_ms = sound.as_ref().map_or(video_ms, |(_, ms)| video_ms.max(*ms));

        let mut mvhd = Vec::new();
        mvhd.extend_from_slice(&[0; 8]);
        mvhd.extend_from_slice(&be32(1000));
        mvhd.extend_from_slice(&be32(total_ms));
        mvhd.extend_from_slice(&be32(0x0001_0000));
        mvhd.extend_from_slice(&be16(0x0100));
        mvhd.extend_from_slice(&[0; 10]);
        mvhd.extend_from_slice(&matrix());
        mvhd.extend_from_slice(&[0; 24]);
        mvhd.extend_from_slice(&be32(if sound.is_some() { 3 } else { 2 }));
        let mut moov = full(b"mvhd", 0, 0, &mvhd);
        moov.extend_from_slice(&trak);
        if let Some((t, _)) = sound {
            moov.extend_from_slice(&t);
        }
        boxed(b"moov", &moov)
    }

    /// The sound's track (its number 2) and how long it lasts (ms); none without sound or samples.
    fn audio_trak(&self) -> Option<(Vec<u8>, u32)> {
        let a = self.audio.as_ref().filter(|_| !self.audio_samples.is_empty())?;
        let qt = self.container == Container::QuickTime;
        let n = self.audio_samples.len();
        let duration = n as u64 * u64::from(AAC_FRAMES);
        // (the silence its encoder put first isn't heard: an edit starts after it)
        let lead = u64::from(a.lead).min(duration.saturating_sub(1));
        let ms = ((duration - lead) * 1000 / u64::from(a.rate.max(1))) as u32;

        let mut tkhd = Vec::new();
        tkhd.extend_from_slice(&[0; 8]);
        tkhd.extend_from_slice(&be32(2));
        tkhd.extend_from_slice(&[0; 4]);
        tkhd.extend_from_slice(&be32(ms));
        tkhd.extend_from_slice(&[0; 8]);
        tkhd.extend_from_slice(&be16(0)); // layer
        tkhd.extend_from_slice(&be16(1)); // alternate group: the sound's
        tkhd.extend_from_slice(&be16(0x0100)); // full volume
        tkhd.extend_from_slice(&[0; 2]);
        tkhd.extend_from_slice(&matrix());
        tkhd.extend_from_slice(&[0; 8]); // no width or height
        let tkhd = full(b"tkhd", 0, 3, &tkhd);

        let mut mdhd = Vec::new();
        mdhd.extend_from_slice(&[0; 8]);
        mdhd.extend_from_slice(&be32(a.rate));
        mdhd.extend_from_slice(&be32(duration.min(u64::from(u32::MAX)) as u32));
        mdhd.extend_from_slice(&be16(0x55C4));
        mdhd.extend_from_slice(&[0; 2]);
        let mdhd = full(b"mdhd", 0, 0, &mdhd);

        let mut stbl = self.audio_stsd(a);
        let mut stts = be32(1).to_vec();
        stts.extend_from_slice(&be32(n as u32));
        stts.extend_from_slice(&be32(AAC_FRAMES));
        stbl.extend_from_slice(&full(b"stts", 0, 0, &stts));
        let mut stsc = be32(1).to_vec();
        for v in [1u32, 1, 1] {
            stsc.extend_from_slice(&be32(v));
        }
        stbl.extend_from_slice(&full(b"stsc", 0, 0, &stsc));
        let mut stsz = be32(0).to_vec();
        stsz.extend_from_slice(&be32(n as u32));
        for (_, size) in &self.audio_samples {
            stsz.extend_from_slice(&be32(*size));
        }
        stbl.extend_from_slice(&full(b"stsz", 0, 0, &stsz));
        let big = self.audio_samples.iter().any(|(at, _)| *at > u64::from(u32::MAX));
        let mut co = be32(n as u32).to_vec();
        for (at, _) in &self.audio_samples {
            if big {
                co.extend_from_slice(&at.to_be_bytes());
            } else {
                co.extend_from_slice(&be32(*at as u32));
            }
        }
        stbl.extend_from_slice(&full(if big { b"co64" } else { b"stco" }, 0, 0, &co));
        if lead > 0 {
            stbl.extend_from_slice(&rolls(n as u32));
        }
        let stbl = boxed(b"stbl", &stbl);

        let mut minf = full(b"smhd", 0, 0, &[0; 4]);
        if qt {
            minf.extend_from_slice(&handler(qt, b"dhlr", b"alis", "DataHandler"));
        }
        minf.extend_from_slice(&data_info(qt));
        minf.extend_from_slice(&stbl);
        let mut mdia = mdhd;
        mdia.extend_from_slice(&handler(qt, b"mhlr", b"soun", "SoundHandler"));
        mdia.extend_from_slice(&boxed(b"minf", &minf));
        let mut trak = tkhd;
        if lead > 0 {
            let edit = [1, ms, lead as u32, 0x0001_0000].map(be32).concat();
            trak.extend_from_slice(&boxed(b"edts", &full(b"elst", 0, 0, &edit)));
        }
        trak.extend_from_slice(&boxed(b"mdia", &mdia));
        Some((boxed(b"trak", &trak), ms))
    }

    /// The sound's description: an `mp4a` entry with its elementary stream descriptor (in a
    /// QuickTime movie a version 1 entry, the descriptor inside its `wave` box).
    fn audio_stsd(&self, a: &AudioTrack) -> Vec<u8> {
        let qt = self.container == Container::QuickTime;
        let largest = self.audio_samples.iter().map(|(_, s)| *s).max().unwrap_or(0);
        let total: u64 = self.audio_samples.iter().map(|(_, s)| u64::from(*s)).sum();
        let seconds = (self.audio_samples.len() as f64 * f64::from(AAC_FRAMES) / f64::from(a.rate.max(1))).max(1e-3);
        let average = (total as f64 * 8.0 / seconds).round() as u32;
        let most = (f64::from(largest) * 8.0 * f64::from(a.rate) / f64::from(AAC_FRAMES)).round() as u32;
        let esds = full(b"esds", 0, 0, &es_descriptor(&a.config, largest, most.max(average), average));
        let mut e = vec![0; 6];
        e.extend_from_slice(&be16(1));
        e.extend_from_slice(&be16(if qt { 1 } else { 0 })); // version
        e.extend_from_slice(&[0; 6]); // revision, vendor
        e.extend_from_slice(&be16(a.channels));
        e.extend_from_slice(&be16(16));
        e.extend_from_slice(&be16(if qt { 0xFFFE } else { 0 })); // compression: variable
        e.extend_from_slice(&be16(0));
        e.extend_from_slice(&be32(a.rate << 16));
        if qt {
            e.extend_from_slice(&be32(AAC_FRAMES)); // frames a packet
            e.extend_from_slice(&be32(0));
            e.extend_from_slice(&be32(0));
            e.extend_from_slice(&be32(2));
            let mut wave = boxed(b"frma", b"mp4a");
            wave.extend_from_slice(&boxed(b"mp4a", &[0; 4]));
            wave.extend_from_slice(&esds);
            wave.extend_from_slice(&[0, 0, 0, 8, 0, 0, 0, 0]);
            e.extend_from_slice(&boxed(b"wave", &wave));
        } else {
            e.extend_from_slice(&esds);
        }
        let mut stsd = be32(1).to_vec();
        stsd.extend_from_slice(&boxed(b"mp4a", &e));
        full(b"stsd", 0, 0, &stsd)
    }

    /// The colour tags' box.
    fn colr(&self) -> Vec<u8> {
        let qt = self.container == Container::QuickTime;
        let mut colr = if qt { b"nclc".to_vec() } else { b"nclx".to_vec() };
        colr.extend_from_slice(&be16(PRIMARIES));
        colr.extend_from_slice(&be16(TRANSFER));
        colr.extend_from_slice(&be16(MATRIX));
        if !qt {
            colr.push(0); // the video range
        }
        boxed(b"colr", &colr)
    }

    /// A visual sample entry's fields up to its extensions: the size, 72 dpi, one frame a sample,
    /// the compressor's `name`, the `depth`.
    fn visual_entry(&self, name: &[u8], depth: u16) -> Vec<u8> {
        let mut e = vec![0; 6];
        e.extend_from_slice(&be16(1));
        e.extend_from_slice(&[0; 16]);
        e.extend_from_slice(&be16(self.width.min(0xFFFF) as u16));
        e.extend_from_slice(&be16(self.height.min(0xFFFF) as u16));
        e.extend_from_slice(&be32(0x0048_0000));
        e.extend_from_slice(&be32(0x0048_0000));
        e.extend_from_slice(&be32(0));
        e.extend_from_slice(&be16(1));
        let name = name.get(..name.len().min(31)).unwrap_or(&[]);
        let mut field = [0u8; 32];
        if let Some(slot) = field.get_mut(..1 + name.len()) {
            slot.copy_from_slice(&[&[name.len() as u8][..], name].concat());
        }
        e.extend_from_slice(&field);
        e.extend_from_slice(&be16(depth));
        e.extend_from_slice(&0xFFFFu16.to_be_bytes());
        e
    }

    /// The sample description: an `avc1` entry with its parameter sets and colour tags, or an
    /// `ap4h` entry of 32 bits (with alpha), its colour tags and progressive fields.
    fn stsd(&self) -> Vec<u8> {
        if self.codec == VideoCodec::ProRes4444 {
            let mut e = self.visual_entry(b"", 0x20);
            e.extend_from_slice(&self.colr());
            e.extend_from_slice(&boxed(b"fiel", &[1, 0]));
            e.extend_from_slice(&boxed(b"pasp", &[0, 0, 0, 1, 0, 0, 0, 1]));
            let mut stsd = be32(1).to_vec();
            stsd.extend_from_slice(&boxed(b"ap4h", &e));
            return full(b"stsd", 0, 0, &stsd);
        }
        let sps = self.sps.clone().unwrap_or_default();
        let pps = self.pps.clone().unwrap_or_default();
        let mut avcc = vec![1, sps.get(1).copied().unwrap_or(66), sps.get(2).copied().unwrap_or(0)];
        avcc.push(sps.get(3).copied().unwrap_or(30));
        avcc.push(0xFF); // four-byte lengths
        avcc.push(0xE1);
        avcc.extend_from_slice(&be16(sps.len() as u16));
        avcc.extend_from_slice(&sps);
        avcc.push(1);
        avcc.extend_from_slice(&be16(pps.len() as u16));
        avcc.extend_from_slice(&pps);
        let mut e = self.visual_entry(b"H.264", 0x18);
        e.extend_from_slice(&boxed(b"avcC", &avcc));
        e.extend_from_slice(&self.colr());
        e.extend_from_slice(&boxed(b"pasp", &[0, 0, 0, 1, 0, 0, 0, 1]));
        let mut stsd = be32(1).to_vec();
        stsd.extend_from_slice(&boxed(b"avc1", &e));
        full(b"stsd", 0, 0, &stsd)
    }
}

/// A movie's H.264 track as read: its size, parameter sets and samples in decoding order (each
/// length-prefixed, with its presentation time in microseconds and whether it is a key frame).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub width: u32,
    pub height: u32,
    pub sps: Vec<u8>,
    pub pps: Vec<u8>,
    pub samples: Vec<(Vec<u8>, i64, bool)>,
}

/// The boxes in `data`: (kind, body).
fn children(data: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while let Some(head) = data.get(at..at + 8) {
        let (Some(size), Some(kind)) = (u32_at(head, 0), head.get(4..8).and_then(|k| <[u8; 4]>::try_from(k).ok()))
        else {
            break;
        };
        let size = u64::from(size);
        let (start, len) = match size {
            1 => {
                let Some(big) = data.get(at + 8..at + 16).and_then(|b| b.try_into().ok()).map(u64::from_be_bytes)
                else {
                    break;
                };
                (at + 16, big.saturating_sub(16))
            }
            0 => (at + 8, (data.len() - at - 8) as u64),
            s => (at + 8, s.saturating_sub(8)),
        };
        let Some(body) = bytes_at(data, start as u64, len) else { break };
        out.push((kind, body));
        at = start + body.len();
    }
    out
}

/// The `len` bytes of `data` from `at`: none where they run past its end. A place or length past
/// what a pointer holds is past it too (cut to 32 bits, a place 4 GB on was one near the start).
fn bytes_at(data: &[u8], at: u64, len: u64) -> Option<&[u8]> {
    let from = usize::try_from(at).ok()?;
    data.get(from..from.checked_add(usize::try_from(len).ok()?)?)
}

fn child<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    children(data).into_iter().find(|(k, _)| k == kind).map(|(_, b)| b)
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).and_then(|s| s.try_into().ok()).map(u32::from_be_bytes)
}

/// The entries of a full box's table after its version, flags and count: `width` bytes each.
fn table(body: &[u8], skip: usize, width: usize) -> Vec<&[u8]> {
    let Some(count) = u32_at(body, 4 + skip) else { return Vec::new() };
    let start = 8 + skip;
    (0..count as usize).map_while(|i| body.get(start + i * width..start + (i + 1) * width)).collect()
}

/// Reads the first AAC track of the movie in `file`: its rate, channels, setup and access units.
pub fn read_audio_track(file: &[u8]) -> Option<AudioTrack> {
    let moov = child(file, b"moov")?;
    for (kind, trak) in children(moov) {
        if &kind != b"trak" {
            continue;
        }
        let Some(mdia) = child(trak, b"mdia") else { continue };
        let Some(stbl) = child(mdia, b"minf").and_then(|m| child(m, b"stbl")) else { continue };
        let entry = child(stbl, b"stsd").and_then(|s| s.get(8..)).and_then(|e| children(e).into_iter().next());
        let Some((k, mp4a)) = entry else { continue };
        if &k != b"mp4a" {
            continue;
        }
        let version = u16::from_be_bytes([*mp4a.get(8)?, *mp4a.get(9)?]);
        let channels = u16::from_be_bytes([*mp4a.get(16)?, *mp4a.get(17)?]);
        let entry_rate = u32_at(mp4a, 24)? >> 16;
        let rate = child(mdia, b"mdhd").and_then(|m| u32_at(m, 12)).filter(|r| *r > 0).unwrap_or(entry_rate);
        let skip = match version {
            1 => 44,
            2 => 64,
            _ => 28,
        };
        let rest = mp4a.get(skip..)?;
        let esds = child(rest, b"esds").or_else(|| child(rest, b"wave").and_then(|w| child(w, b"esds")))?;
        let config = config_in(esds.get(4..)?, 0)?;
        let stsz = child(stbl, b"stsz")?;
        let fixed = u32_at(stsz, 4)?;
        let count = u32_at(stsz, 8)? as usize;
        let sizes: Vec<u32> =
            if fixed != 0 { vec![fixed; count] } else { (0..count).filter_map(|i| u32_at(stsz, 12 + i * 4)).collect() };
        let offsets: Vec<u64> = if let Some(co) = child(stbl, b"stco") {
            table(co, 0, 4).iter().filter_map(|b| u32_at(b, 0)).map(u64::from).collect()
        } else {
            table(child(stbl, b"co64")?, 0, 8)
                .iter()
                .filter_map(|b| <[u8; 8]>::try_from(*b).ok().map(u64::from_be_bytes))
                .collect()
        };
        let stsc: Vec<(u32, u32)> =
            table(child(stbl, b"stsc")?, 0, 12).iter().filter_map(|b| Some((u32_at(b, 0)?, u32_at(b, 4)?))).collect();
        let mut samples = Vec::with_capacity(count);
        for (c, &offset) in offsets.iter().enumerate() {
            let chunk = c as u32 + 1;
            let per = stsc.iter().rev().find(|(first, _)| *first <= chunk).map_or(1, |(_, n)| *n);
            let mut at = offset;
            for _ in 0..per {
                let Some(&size) = sizes.get(samples.len()) else { break };
                samples.push(bytes_at(file, at, u64::from(size))?.to_vec());
                at = at.saturating_add(u64::from(size));
            }
        }
        return Some(AudioTrack { rate, channels, config, samples, lead: lead_of(trak) });
    }
    None
}

/// Where in its media a track starts to be heard: its first edit that isn't an empty stretch.
fn lead_of(trak: &[u8]) -> u32 {
    let Some(list) = child(trak, b"edts").and_then(|e| child(e, b"elst")) else { return 0 };
    // (the times are 64-bit in a list of version 1)
    let (width, at) = if list.first() == Some(&1) { (20, 12) } else { (12, 4) };
    let long = width == 20;
    table(list, 0, width)
        .iter()
        .filter_map(|e| if long && u32_at(e, 8)? != 0 { None } else { u32_at(e, at) })
        .find(|t| *t < 1 << 31)
        .unwrap_or(0)
}

/// A movie's first video track as read: its sample entry's kind, size and depth, and its samples
/// in decoding order (each with its presentation time in microseconds and whether it is a key frame).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VideoTrack {
    pub kind: [u8; 4],
    pub width: u32,
    pub height: u32,
    pub depth: u16,
    pub samples: Vec<(Vec<u8>, i64, bool)>,
}

/// The samples of track `trak` (its sample table `stbl`, its media's `timescale`) in `file`: each
/// with its presentation time in microseconds and whether it is a key frame.
fn samples_of(file: &[u8], trak: &[u8], stbl: &[u8], timescale: u32) -> Option<Vec<(Vec<u8>, i64, bool)>> {
    let stsz = child(stbl, b"stsz")?;
    let fixed = u32_at(stsz, 4)?;
    let count = u32_at(stsz, 8)? as usize;
    let sizes: Vec<u32> =
        if fixed != 0 { vec![fixed; count] } else { (0..count).filter_map(|i| u32_at(stsz, 12 + i * 4)).collect() };
    let offsets: Vec<u64> = if let Some(co) = child(stbl, b"stco") {
        table(co, 0, 4).iter().filter_map(|b| u32_at(b, 0)).map(u64::from).collect()
    } else {
        table(child(stbl, b"co64")?, 0, 8)
            .iter()
            .filter_map(|b| <[u8; 8]>::try_from(*b).ok().map(u64::from_be_bytes))
            .collect()
    };
    let stsc: Vec<(u32, u32)> =
        table(child(stbl, b"stsc")?, 0, 12).iter().filter_map(|b| Some((u32_at(b, 0)?, u32_at(b, 4)?))).collect();
    let steps: Vec<(u32, u32)> =
        table(child(stbl, b"stts")?, 0, 8).iter().filter_map(|b| Some((u32_at(b, 0)?, u32_at(b, 4)?))).collect();
    let shifts: Vec<(u32, i32)> = child(stbl, b"ctts")
        .map(|c| table(c, 0, 8).iter().filter_map(|b| Some((u32_at(b, 0)?, u32_at(b, 4)? as i32))).collect())
        .unwrap_or_default();
    let keys: Option<Vec<u32>> =
        child(stbl, b"stss").map(|s| table(s, 0, 4).iter().filter_map(|b| u32_at(b, 0)).collect());
    // each sample's place: through the chunks, as many as each run of chunks holds
    let mut places = Vec::with_capacity(count);
    for (c, &offset) in offsets.iter().enumerate() {
        let chunk = c as u32 + 1;
        let per = stsc.iter().rev().find(|(first, _)| *first <= chunk).map_or(1, |(_, n)| *n);
        let mut at = offset;
        for _ in 0..per {
            let Some(&size) = sizes.get(places.len()) else { break };
            places.push((at, size));
            at = at.saturating_add(u64::from(size));
        }
    }
    let mut dts = Vec::with_capacity(count);
    let mut t = 0i64;
    for (n, step) in &steps {
        for _ in 0..*n {
            dts.push(t);
            t += i64::from(*step);
        }
    }
    let mut shift = Vec::with_capacity(count);
    for (n, s) in &shifts {
        shift.extend(std::iter::repeat_n(i64::from(*s), *n as usize));
    }
    // an edit starting later in the media shows from there
    let start = child(trak, b"edts")
        .and_then(|e| child(e, b"elst"))
        .and_then(|l| table(l, 0, 12).first().and_then(|b| u32_at(b, 4)))
        .map_or(0, |t| i64::from(t as i32).max(0));
    let mut samples = Vec::with_capacity(count);
    for (i, (at, size)) in places.iter().enumerate() {
        let data = bytes_at(file, *at, u64::from(*size))?.to_vec();
        let pts = dts.get(i).copied().unwrap_or(0) + shift.get(i).copied().unwrap_or(0) - start;
        let us = (pts as f64 * 1e6 / f64::from(timescale)).round() as i64;
        let key = keys.as_ref().is_none_or(|k| k.contains(&(i as u32 + 1)));
        samples.push((data, us, key));
    }
    Some(samples)
}

/// A video track as found: the track, its sample table, its media's timescale, and its sample
/// entry's kind and body.
struct Found<'a> {
    trak: &'a [u8],
    stbl: &'a [u8],
    timescale: u32,
    kind: [u8; 4],
    entry: &'a [u8],
}

/// The video tracks of the movie in `file`, in order.
fn video_tracks(file: &[u8]) -> Vec<Found<'_>> {
    let Some(moov) = child(file, b"moov") else { return Vec::new() };
    let mut out = Vec::new();
    for (kind, trak) in children(moov) {
        if &kind != b"trak" {
            continue;
        }
        let Some(mdia) = child(trak, b"mdia") else { continue };
        let Some(timescale) = child(mdia, b"mdhd").and_then(|m| u32_at(m, 12)) else { continue };
        if child(mdia, b"hdlr").and_then(|h| h.get(8..12)) != Some(b"vide") {
            continue;
        }
        let Some(stbl) = child(mdia, b"minf").and_then(|m| child(m, b"stbl")) else { continue };
        let entry = child(stbl, b"stsd").and_then(|s| s.get(8..)).and_then(|e| children(e).into_iter().next());
        if let Some((kind, entry)) = entry {
            out.push(Found { trak, stbl, timescale: timescale.max(1), kind, entry });
        }
    }
    out
}

/// Reads the first video track of the movie in `file`, whatever its codec.
pub fn read_video(file: &[u8]) -> Option<VideoTrack> {
    let Found { trak, stbl, timescale, kind, entry } = video_tracks(file).into_iter().next()?;
    let width = u32::from(u16::from_be_bytes([*entry.get(24)?, *entry.get(25)?]));
    let height = u32::from(u16::from_be_bytes([*entry.get(26)?, *entry.get(27)?]));
    let depth = u16::from_be_bytes([*entry.get(74)?, *entry.get(75)?]);
    let samples = samples_of(file, trak, stbl, timescale)?;
    Some(VideoTrack { kind, width, height, depth, samples })
}

/// How long a movie lasts and how many pictures a second it shows, as its own boxes say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timing {
    /// Seconds.
    pub seconds: f64,
    /// Its pictures counted over its first video track's length (none where they can't be).
    pub fps: Option<f64>,
}

/// A movie or media header's timescale and length (`mvhd`, `mdhd`: version 1 holds 64-bit times).
fn scale_and_length(header: &[u8]) -> Option<(u32, u64)> {
    match header.first()? {
        1 => {
            let len = header.get(24..32)?.try_into().ok().map(u64::from_be_bytes)?;
            Some((u32_at(header, 20)?, len))
        }
        _ => Some((u32_at(header, 12)?, u64::from(u32_at(header, 16)?))),
    }
}

/// The pictures of track `id` in the movie's fragments (`moof` boxes after its `moov`) and the
/// ticks they last, each sample's own length or the track's default (its fragment header's, else
/// `default`, its `trex`'s).
fn fragments(file: &[u8], id: u32, default: u32) -> (u64, u64) {
    let (mut count, mut ticks) = (0u64, 0u64);
    for (kind, moof) in children(file) {
        if &kind != b"moof" {
            continue;
        }
        for (kind, traf) in children(moof) {
            if &kind != b"traf" {
                continue;
            }
            let Some(tfhd) = child(traf, b"tfhd") else { continue };
            if u32_at(tfhd, 4) != Some(id) {
                continue;
            }
            let flags = u32_at(tfhd, 0).unwrap_or(0) & 0x00FF_FFFF;
            // after the track's id: a base offset (8 bytes), a description's index (4), then the
            // default length
            let at = 8 + if flags & 1 != 0 { 8 } else { 0 } + if flags & 2 != 0 { 4 } else { 0 };
            let step = if flags & 8 != 0 { u32_at(tfhd, at).unwrap_or(default) } else { default };
            for (kind, trun) in children(traf) {
                if &kind != b"trun" {
                    continue;
                }
                let flags = u32_at(trun, 0).unwrap_or(0) & 0x00FF_FFFF;
                let Some(n) = u32_at(trun, 4) else { continue };
                let first = 8 + if flags & 1 != 0 { 4 } else { 0 } + if flags & 4 != 0 { 4 } else { 0 };
                // each sample's fields: its length, size, flags and time offset, as the flags say
                let width = 4 * (flags & 0xF00).count_ones() as usize;
                if flags & 0x100 != 0 && width > 0 {
                    for i in 0..n as usize {
                        let Some(d) = u32_at(trun, first + i * width) else { break };
                        count += 1;
                        ticks = ticks.saturating_add(u64::from(d));
                    }
                } else {
                    count = count.saturating_add(u64::from(n));
                    ticks = ticks.saturating_add(u64::from(n) * u64::from(step));
                }
            }
        }
    }
    (count, ticks)
}

/// How long the movie in `file` lasts and its pictures' rate, as its boxes say: its first video
/// track as shown (its edits applied), else its media's length or its sample times added up; for
/// a movie in fragments, its fragments' samples added up; else the length the fragments' header or
/// the movie's header names. The rate: its pictures counted over their times. None where it isn't
/// an MP4 or QuickTime movie, or names no length.
pub fn read_timing(file: &[u8]) -> Option<Timing> {
    let moov = child(file, b"moov")?;
    let (movie_scale, movie_length) = child(moov, b"mvhd").and_then(scale_and_length).unwrap_or((0, 0));
    let mvex = child(moov, b"mvex");
    for (kind, trak) in children(moov) {
        if &kind != b"trak" {
            continue;
        }
        let Some(mdia) = child(trak, b"mdia") else { continue };
        if child(mdia, b"hdlr").and_then(|h| h.get(8..12)) != Some(b"vide") {
            continue;
        }
        let Some((scale, length)) = child(mdia, b"mdhd").and_then(scale_and_length).filter(|(s, _)| *s > 0) else {
            continue;
        };
        // the track's id, and its length as shown in the movie's ticks (version 1: 64-bit times)
        let tkhd = child(trak, b"tkhd");
        let long = tkhd.and_then(|t| t.first()) == Some(&1);
        let id = tkhd.and_then(|t| if long { u32_at(t, 20) } else { u32_at(t, 12) });
        let shown = tkhd
            .and_then(|t| {
                if long { t.get(28..36)?.try_into().ok().map(u64::from_be_bytes) } else { u32_at(t, 20).map(u64::from) }
            })
            .unwrap_or(0);
        let steps = child(mdia, b"minf").and_then(|m| child(m, b"stbl")).and_then(|s| child(s, b"stts"));
        let (mut count, mut ticks) = (0u64, 0u64);
        for b in steps.map(|s| table(s, 0, 8)).unwrap_or_default() {
            let (n, d) = (u64::from(u32_at(b, 0).unwrap_or(0)), u64::from(u32_at(b, 4).unwrap_or(0)));
            count = count.saturating_add(n);
            ticks = ticks.saturating_add(n * d);
        }
        let scale = f64::from(scale);
        let seconds = if count > 0 {
            if shown > 0 && movie_scale > 0 {
                shown as f64 / f64::from(movie_scale)
            } else if length > 0 {
                length as f64 / scale
            } else {
                ticks as f64 / scale
            }
        } else {
            // a movie in fragments: its samples are in them (its headers may name no length, or
            // only some of it)
            let Some(id) = id else { continue };
            let default = mvex
                .map(children)
                .unwrap_or_default()
                .into_iter()
                .find(|(k, t)| k == b"trex" && u32_at(t, 4) == Some(id))
                .and_then(|(_, t)| u32_at(t, 12))
                .unwrap_or(0);
            (count, ticks) = fragments(file, id, default);
            ticks.max(length) as f64 / scale
        };
        if seconds <= 0.0 {
            continue;
        }
        let fps = (count > 0 && ticks > 0).then(|| count as f64 / (ticks as f64 / scale));
        return Some(Timing { seconds, fps });
    }
    // no video track naming its length: what the fragments' header or the movie's names
    let fragmented = mvex.and_then(|m| child(m, b"mehd")).and_then(|h| match h.first()? {
        1 => h.get(4..12)?.try_into().ok().map(u64::from_be_bytes),
        _ => u32_at(h, 4).map(u64::from),
    });
    let length = fragmented.filter(|l| *l > 0).unwrap_or(movie_length);
    (movie_scale > 0 && length > 0).then(|| Timing { seconds: length as f64 / f64::from(movie_scale), fps: None })
}

/// Whether the movie in `file` has a sound track.
pub fn has_sound_track(file: &[u8]) -> bool {
    let Some(moov) = child(file, b"moov") else { return false };
    children(moov).into_iter().filter(|(k, _)| k == b"trak").any(|(_, trak)| {
        child(trak, b"mdia").and_then(|m| child(m, b"hdlr")).and_then(|h| h.get(8..12)) == Some(b"soun")
    })
}

/// An MP4 movie of `frames` H.264 pictures (stand-ins: a key picture, then others) at `fps`, 320 ×
/// 240, for tests.
#[cfg(test)]
pub(crate) fn plain_movie(frames: u32, fps: u32) -> Vec<u8> {
    let annexb =
        |units: &[&[u8]]| -> Vec<u8> { units.iter().flat_map(|u| [&[0u8, 0, 0, 1][..], u].concat()).collect() };
    let mut w = MovieWriter::new(io::Cursor::new(Vec::new()), Container::Mp4, 320, 240, fps).unwrap();
    w.config(&annexb(&[&[0x67, 0x64, 0x00, 0x28, 0xAC, 0xD9], &[0x68, 0xEB, 0xE3, 0xCB]]));
    for f in 0..frames {
        let t = if f == 0 { 0x65 } else { 0x41 };
        w.sample(&annexb(&[&[t, f as u8, 0xAA]]), i64::from(f) * 1_000_000 / i64::from(fps), false).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// Reads the first H.264 track of the movie in `file`.
pub fn read_track(file: &[u8]) -> Option<Track> {
    for Found { trak, stbl, timescale, kind, entry: avc1 } in video_tracks(file) {
        if &kind != b"avc1" {
            continue;
        }
        let width = u32::from(u16::from_be_bytes([*avc1.get(24)?, *avc1.get(25)?]));
        let height = u32::from(u16::from_be_bytes([*avc1.get(26)?, *avc1.get(27)?]));
        let avcc = child(avc1.get(78..)?, b"avcC")?;
        let sps_len = usize::from(u16::from_be_bytes([*avcc.get(6)?, *avcc.get(7)?]));
        let sps = avcc.get(8..8 + sps_len)?.to_vec();
        let pps_at = 8 + sps_len + 1;
        let pps_len = usize::from(u16::from_be_bytes([*avcc.get(pps_at)?, *avcc.get(pps_at + 1)?]));
        let pps = avcc.get(pps_at + 2..pps_at + 2 + pps_len)?.to_vec();
        let samples = samples_of(file, trak, stbl, timescale)?;
        return Some(Track { width, height, sps, pps, samples });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const SPS: [u8; 6] = [0x67, 0x64, 0x00, 0x28, 0xAC, 0xD9];
    const PPS: [u8; 4] = [0x68, 0xEB, 0xE3, 0xCB];

    fn stream(units: &[&[u8]]) -> Vec<u8> {
        units.iter().flat_map(|u| [&[0u8, 0, 0, 1][..], u].concat()).collect()
    }

    #[test]
    fn byte_streams_and_prefixed_data_split_into_units() {
        let s = stream(&[&SPS, &PPS, &[0x65, 1, 2, 0, 0]]);
        let u = units(&s);
        assert_eq!(u.len(), 3);
        assert_eq!(u[0], &SPS);
        // a trailing zero before a three-byte code is the code's
        let s = [&[0, 0, 1, 0x09, 0xF0, 0][..], &[0, 0, 1, 0x41, 7]].concat();
        assert_eq!(units(&s), vec![&[0x09, 0xF0][..], &[0x41, 7]]);
        let prefixed = [&[0, 0, 0, 2, 0x41, 9][..], &[0, 0, 0, 1, 0x01]].concat();
        assert_eq!(prefixed_units(&prefixed), vec![&[0x41, 9][..], &[0x01]]);
        // a length of 256 or more starts like a start code: still lengths
        let long = [&[0, 0, 1, 2][..], &[0x41; 258]].concat();
        assert_eq!(prefixed_units(&long).len(), 1);
    }

    fn movie(container: Container, order: &[(i64, bool)]) -> Vec<u8> {
        let mut w = MovieWriter::new(Cursor::new(Vec::new()), container, 320, 240, 24).unwrap();
        w.config(&stream(&[&SPS, &PPS]));
        for (i, &(frame, key)) in order.iter().enumerate() {
            let t = if key { 0x65 } else { 0x41 };
            let au = stream(&[&[0x09, 0xF0], &[t, i as u8, 0xAA, 0xBB]]);
            w.sample(&au, frame * 1_000_000 / 24, false).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn a_movie_reads_back_its_samples_and_times() {
        for container in [Container::Mp4, Container::QuickTime] {
            let file = movie(container, &[(0, true), (1, false), (2, false), (3, true)]);
            let brand: &[u8] = if container == Container::Mp4 { b"isom" } else { b"qt  " };
            assert_eq!(&file[8..12], brand);
            let track = read_track(&file).unwrap();
            assert_eq!((track.width, track.height), (320, 240));
            assert_eq!((track.sps.as_slice(), track.pps.as_slice()), (&SPS[..], &PPS[..]));
            assert_eq!(track.samples.len(), 4);
            let times: Vec<i64> = track.samples.iter().map(|s| s.1).collect();
            assert_eq!(times, vec![0, 41_667, 83_333, 125_000]);
            let keys: Vec<bool> = track.samples.iter().map(|s| s.2).collect();
            assert_eq!(keys, vec![true, false, false, true]);
            // delimiters left out, the units length-prefixed
            assert_eq!(track.samples[1].0, vec![0, 0, 0, 4, 0x41, 1, 0xAA, 0xBB]);
            assert!(child(child(&file, b"moov").unwrap(), b"trak").is_some());
            let mdat = children(&file).into_iter().find(|(k, _)| k == b"mdat").unwrap().1;
            assert_eq!(mdat.len(), 4 * 8);
        }
    }

    #[test]
    fn reordered_frames_get_composition_offsets_and_an_edit() {
        // decoding order I0 P3 B1 B2: shown in order after a frame's delay
        let file = movie(Container::Mp4, &[(0, true), (3, false), (1, false), (2, false)]);
        let track = read_track(&file).unwrap();
        let times: Vec<i64> = track.samples.iter().map(|s| s.1).collect();
        assert_eq!(times, vec![0, 125_000, 41_667, 83_333]);
        let trak = child(child(&file, b"moov").unwrap(), b"trak").unwrap();
        assert!(child(trak, b"edts").is_some());
    }

    /// A movie of `frames` pictures at 24 a second and `units` AAC access units at 48 kHz stereo,
    /// the two laid between each other as encoders hand them out.
    fn movie_with_sound(container: Container, frames: i64, units: usize) -> Vec<u8> {
        let mut w = MovieWriter::new(Cursor::new(Vec::new()), container, 320, 240, 24).unwrap();
        w.config(&stream(&[&SPS, &PPS]));
        w.audio(48_000, 2, &[]);
        w.audio_config(&[0x11, 0x90]);
        let mut sent = 0;
        for f in 0..frames {
            let t = if f == 0 { 0x65 } else { 0x41 };
            w.sample(&stream(&[&[t, f as u8, 0xAA]]), f * 1_000_000 / 24, false).unwrap();
            // the sound's units up to this picture's time: 46.875 a second
            while sent < units && (sent as i64) * 1024 * 24 <= (f + 1) * 48_000 {
                w.audio_sample(&[0x21, sent as u8, 0x5A, 0x5A, 0x5A]).unwrap();
                sent += 1;
            }
        }
        while sent < units {
            w.audio_sample(&[0x21, sent as u8, 0x5A, 0x5A, 0x5A]).unwrap();
            sent += 1;
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn a_sound_track_reads_back_its_units_and_lasts_as_long_as_they_do() {
        for container in [Container::Mp4, Container::QuickTime] {
            // 2 s of pictures, 94 units of sound: 94 × 1024 / 48000 = 2.005 s
            let file = movie_with_sound(container, 48, 94);
            let a = read_audio_track(&file).unwrap();
            assert_eq!((a.rate, a.channels), (48_000, 2));
            assert_eq!(a.config, vec![0x11, 0x90]);
            assert_eq!(a.samples.len(), 94);
            assert_eq!(a.samples[93], vec![0x21, 93, 0x5A, 0x5A, 0x5A]);
            // the pictures are untouched by the sound between them
            let v = read_track(&file).unwrap();
            assert_eq!(v.samples.len(), 48);
            assert_eq!(v.samples[47].0, vec![0, 0, 0, 3, 0x41, 47, 0xAA]);
            let moov = child(&file, b"moov").unwrap();
            let traks: Vec<_> = children(moov).into_iter().filter(|(k, _)| k == b"trak").collect();
            assert_eq!(traks.len(), 2);
            // the movie lasts as long as its longer track: 2005 ms
            let mvhd = child(moov, b"mvhd").unwrap();
            assert_eq!(u32_at(mvhd, 16), Some(2005));
            assert_eq!(u32_at(mvhd, 96), Some(3));
            let mdia = child(traks[1].1, b"mdia").unwrap();
            let mdhd = child(mdia, b"mdhd").unwrap();
            assert_eq!((u32_at(mdhd, 12), u32_at(mdhd, 16)), (Some(48_000), Some(94 * 1024)));
            let hdlr = child(mdia, b"hdlr").unwrap();
            assert_eq!(&hdlr[8..12], b"soun");
        }
        // a QuickTime movie keeps the descriptor in the entry's `wave` box
        let qt = movie_with_sound(Container::QuickTime, 2, 3);
        assert!(qt.windows(4).any(|w| w == b"wave"));
        assert!(qt.windows(4).any(|w| w == b"frma"));
        let mp4 = movie_with_sound(Container::Mp4, 2, 3);
        assert!(!mp4.windows(4).any(|w| w == b"wave"));
        // the setup sits in the decoder's descriptor: tag 5, length 2
        let at = mp4.windows(5).position(|w| w == [0x05, 0x80, 0x80, 0x80, 0x02]).unwrap();
        assert_eq!(&mp4[at + 5..at + 7], &[0x11, 0x90]);
    }

    #[test]
    fn the_silence_an_encoder_puts_before_the_sound_is_left_out_by_an_edit() {
        for container in [Container::Mp4, Container::QuickTime] {
            let mut w = MovieWriter::new(Cursor::new(Vec::new()), container, 320, 240, 24).unwrap();
            w.config(&stream(&[&SPS, &PPS]));
            w.audio(44_100, 2, &[0x12, 0x10]);
            w.audio_lead(2112);
            w.sample(&stream(&[&[0x65, 1, 0xAA]]), 0, true).unwrap();
            for i in 0..45u8 {
                w.audio_sample(&[0x21, i]).unwrap();
            }
            let file = w.finish().unwrap().into_inner();
            let a = read_audio_track(&file).unwrap();
            assert_eq!((a.lead, a.samples.len()), (2112, 45));
            // as those who play the sound read it: from there on, for what is left
            let edges = crate::audio::edges::Edges::read(&mut Cursor::new(&file)).unwrap();
            assert!((edges.lead - 2112.0 / 44_100.0).abs() < 1e-9, "{edges:?}");
            assert!((edges.length.unwrap() - (45.0 * 1024.0 - 2112.0) / 44_100.0).abs() < 1e-3, "{edges:?}");
            // and told apart from a sound that says nothing of it, where 2112 frames more go: every
            // unit decodes from the one before it on
            let moov = child(&file, b"moov").unwrap();
            let sound = children(moov).into_iter().filter(|(k, _)| k == b"trak").nth(1).unwrap().1;
            let stbl = [b"mdia", b"minf", b"stbl"].iter().fold(sound, |b, k| child(b, k).unwrap());
            let kinds = [&[1, 0, 0, 0][..], b"roll", &[0, 0, 0, 2, 0, 0, 0, 1, 0xFF, 0xFF]].concat();
            assert_eq!(child(stbl, b"sgpd"), Some(&kinds[..]));
            let runs = [&[0; 4][..], b"roll", &[0, 0, 0, 1, 0, 0, 0, 45, 0, 0, 0, 1]].concat();
            assert_eq!(child(stbl, b"sbgp"), Some(&runs[..]));
        }
        // without any there is no edit, and nothing said of one
        let without = movie_with_sound(Container::Mp4, 48, 94);
        assert_eq!(read_audio_track(&without).unwrap().lead, 0);
        assert!(!without.windows(4).any(|w| w == b"sgpd" || w == b"sbgp"));
    }

    #[test]
    fn an_edit_of_64_bit_times_or_an_empty_first_stretch_is_read() {
        let edit = |version: u8, entries: &[u8], n: u32| {
            boxed(b"edts", &full(b"elst", version, 0, &[&be32(n)[..], entries].concat()))
        };
        let long = [&900u64.to_be_bytes()[..], &1024u64.to_be_bytes(), &be32(0x0001_0000)].concat();
        assert_eq!(lead_of(&edit(1, &long, 1)), 1024);
        let empty = [400, u32::MAX, 0x0001_0000, 900, 2112, 0x0001_0000].map(be32).concat();
        assert_eq!(lead_of(&edit(0, &empty, 2)), 2112);
        assert_eq!(lead_of(b""), 0);
    }

    #[test]
    fn a_movie_without_sound_units_has_one_track() {
        let mut w = MovieWriter::new(Cursor::new(Vec::new()), Container::Mp4, 320, 240, 24).unwrap();
        w.config(&stream(&[&SPS, &PPS]));
        w.audio(44_100, 1, &[0x12, 0x08]);
        w.sample(&stream(&[&[0x65, 1]]), 0, true).unwrap();
        let file = w.finish().unwrap().into_inner();
        assert!(read_audio_track(&file).is_none());
        let moov = child(&file, b"moov").unwrap();
        assert_eq!(children(moov).iter().filter(|(k, _)| k == b"trak").count(), 1);
        // a sound unit without a sound track is left out
        let mut w = MovieWriter::new(Cursor::new(Vec::new()), Container::Mp4, 320, 240, 24).unwrap();
        w.audio_sample(&[1, 2, 3]).unwrap();
        assert!(w.audio_samples.is_empty());
    }

    /// A premultiplied picture with a soft clear edge on the left and a clear square.
    fn see_through(w: u32, h: u32, k: u32) -> Vec<u8> {
        (0..w * h)
            .flat_map(|i| {
                let (x, y) = (i % w, i / w);
                let a = if x < 16 {
                    (x * 17) as u8
                } else if (20..30).contains(&x) && (4..14).contains(&y) {
                    0
                } else {
                    255
                };
                let c = |v: u32| (v * u32::from(a) / 255) as u8;
                [c(x * 255 / w), c(y * 255 / h), c((k * 80) % 256), a]
            })
            .collect()
    }

    fn prores_movie(frames: u32) -> (Vec<Vec<u8>>, Vec<u8>) {
        let mut w =
            MovieWriter::with_codec(Cursor::new(Vec::new()), Container::QuickTime, VideoCodec::ProRes4444, 64, 32, 24)
                .unwrap();
        let pictures: Vec<Vec<u8>> = (0..frames).map(|k| see_through(64, 32, k)).collect();
        for (i, px) in pictures.iter().enumerate() {
            w.frame(&super::super::prores::encode(px, 64, 32), i as i64 * 1_000_000 / 24).unwrap();
        }
        (pictures, w.finish().unwrap().into_inner())
    }

    #[test]
    fn a_prores_movie_holds_whole_key_frames_its_description_saying_alpha() {
        let (pictures, file) = prores_movie(3);
        let v = read_video(&file).unwrap();
        assert_eq!(&v.kind, b"ap4h");
        assert_eq!((v.width, v.height, v.depth), (64, 32, 32));
        let times: Vec<i64> = v.samples.iter().map(|s| s.1).collect();
        assert_eq!(times, vec![0, 41_667, 83_333]);
        assert!(v.samples.iter().all(|s| s.2 && &s.0[4..8] == b"icpf"));
        assert!(!file.windows(4).any(|w| w == b"stss"));
        assert!(read_track(&file).is_none(), "no H.264 track");
        let at = file.windows(4).position(|w| w == b"colr").unwrap();
        assert_eq!(&file[at + 4..at + 14], &[b'n', b'c', b'l', b'c', 0, 1, 0, 13, 0, 1]);
        let at = file.windows(4).position(|w| w == b"fiel").unwrap();
        assert_eq!(&file[at + 4..at + 6], &[1, 0]);
        assert_eq!(&file[8..12], b"qt  ");
        // the first frame decodes with its alpha as it was
        let first = super::super::prores::decode(&v.samples[0].0).unwrap();
        let alphas = |px: &[u8]| px.as_chunks::<4>().0.iter().map(|p| p[3]).collect::<Vec<_>>();
        assert_eq!(alphas(&first.rgba), alphas(&pictures[0]));
    }

    /// The first frame of `movie` as ffmpeg decodes it (RGBA as written), when ffmpeg is installed.
    fn ffmpeg_first_frame(movie: &[u8]) -> Option<Vec<u8>> {
        let dir = std::env::temp_dir().join(format!("tooncraft-prores-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("movie.mov");
        std::fs::write(&path, movie).unwrap();
        let out = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(&path)
            .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
            .output();
        let _ = std::fs::remove_dir_all(&dir);
        let out = out.ok()?;
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        Some(out.stdout)
    }

    #[test]
    fn ffmpeg_reads_our_prores_movies_as_we_do() {
        let (pictures, file) = prores_movie(2);
        // nothing to check where ffmpeg isn't installed
        let Some(theirs) = ffmpeg_first_frame(&file) else { return };
        let ours = super::super::prores::decode(&read_video(&file).unwrap().samples[0].0).unwrap().rgba;
        assert_eq!(theirs.len(), ours.len());
        for (i, (a, b)) in theirs.as_chunks::<4>().0.iter().zip(ours.as_chunks::<4>().0).enumerate() {
            // ffmpeg decodes to 12 bits and converts on its own: a level apart at most
            assert!(a.iter().zip(b).all(|(x, y)| x.abs_diff(*y) <= 1), "pixel {i}: ffmpeg {a:?}, ours {b:?}");
            let p = &pictures[0][i * 4..i * 4 + 4];
            assert!(a[3].abs_diff(p[3]) <= 1, "pixel {i}: alpha {} for {}", a[3], p[3]);
        }
    }

    #[test]
    fn the_colour_tags_and_parameter_sets_are_in_the_description() {
        let file = movie(Container::Mp4, &[(0, true)]);
        let at = file.windows(4).position(|w| w == b"colr").unwrap();
        assert_eq!(&file[at + 4..at + 15], &[b'n', b'c', b'l', b'x', 0, 1, 0, 13, 0, 1, 0]);
        let at = file.windows(4).position(|w| w == b"avcC").unwrap();
        assert_eq!(&file[at + 4..at + 8], &[1, 0x64, 0x00, 0x28]);
        let qt = movie(Container::QuickTime, &[(0, true)]);
        assert!(qt.windows(4).any(|w| w == b"nclc"));
        assert!(qt.windows(4).any(|w| w == b"mhlr"));
    }

    #[test]
    fn places_past_the_file_are_none_on_any_build() {
        let data: Vec<u8> = (0..16).collect();
        assert_eq!(bytes_at(&data, 4, 4), Some(&data[4..8]));
        assert_eq!(bytes_at(&data, 16, 0), Some(&data[16..]));
        assert_eq!(bytes_at(&data, 12, 8), None);
        // 4 GB on, or 4 GB long: cut to 32 bits they were 4, a place and a length inside the file
        assert_eq!(bytes_at(&data, (1 << 32) + 4, 4), None);
        assert_eq!(bytes_at(&data, 4, (1 << 32) + 4), None);
        assert_eq!(bytes_at(&data, u64::MAX, 2), None);
        assert_eq!(bytes_at(&data, 2, u64::MAX), None);
    }

    #[test]
    fn a_box_longer_than_the_file_ends_the_boxes_on_any_build() {
        let moov = boxed(b"moov", &[1, 2, 3]);
        let two = [boxed(b"free", &[0; 4]), moov.clone()].concat();
        let kinds: Vec<[u8; 4]> = children(&two).iter().map(|(k, _)| *k).collect();
        assert_eq!(kinds, [*b"free", *b"moov"]);
        // a 64-bit size of 4 GB and 32 bytes, and the most there is: cut to 32 bits the first was
        // a 32-byte box, and the box after it was read as well
        for big in [(1u64 << 32) + 32, u64::MAX] {
            let file = [&1u32.to_be_bytes()[..], b"free", &big.to_be_bytes(), &[0; 16], &moov[..]].concat();
            assert!(children(&file).is_empty(), "{big}");
        }
    }

    /// How a fragment gives its samples' lengths: each its own, the track's default (`trex`), or
    /// the fragment header's.
    #[derive(Clone, Copy)]
    enum Step {
        Own(u32),
        Track,
        Header(u32),
    }

    /// A movie in fragments as some recorders and editors write it: a `moov` whose headers name no
    /// length and whose sample table is empty (`trex` giving each sample `default` ticks of
    /// `scale`; `mehd` the fragments' length, in thousandths), then a fragment of `n` samples for
    /// each of `runs`.
    fn fragmented(scale: u32, default: u32, runs: &[(u32, Step)], mehd: Option<u32>) -> Vec<u8> {
        let mvhd = full(b"mvhd", 0, 0, &[&[0; 8][..], &be32(1000), &be32(0), &[0; 80]].concat());
        let tkhd = full(b"tkhd", 0, 3, &[&[0; 8][..], &be32(1), &[0; 68]].concat());
        let mdhd = full(b"mdhd", 0, 0, &[&[0; 8][..], &be32(scale), &be32(0), &[0; 4]].concat());
        let hdlr = full(b"hdlr", 0, 0, &[&[0; 4][..], b"vide", &[0; 13]].concat());
        let stbl = boxed(b"stbl", &full(b"stts", 0, 0, &be32(0)));
        let minf = boxed(b"minf", &stbl);
        let trak = boxed(b"trak", &[tkhd, boxed(b"mdia", &[mdhd, hdlr, minf].concat())].concat());
        let trex = full(b"trex", 0, 0, &[be32(1), be32(1), be32(default), be32(0), be32(0)].concat());
        let mehd = mehd.map(|l| full(b"mehd", 0, 0, &be32(l))).unwrap_or_default();
        let moov = boxed(b"moov", &[mvhd, trak, boxed(b"mvex", &[mehd, trex].concat())].concat());
        let mut file = [boxed(b"ftyp", b"isom\0\0\x02\0isomiso5"), moov].concat();
        for (i, &(n, step)) in runs.iter().enumerate() {
            // (the fragment's data offset given, then each sample's size, and its length when its own)
            let (tfhd_flags, header) = match step {
                Step::Header(d) => (0x02_0008, be32(d).to_vec()),
                _ => (0x02_0000, Vec::new()),
            };
            let tfhd = full(b"tfhd", 0, tfhd_flags, &[&be32(1)[..], &header].concat());
            let own = matches!(step, Step::Own(_));
            let mut run = be32(n).to_vec();
            run.extend_from_slice(&be32(0));
            for _ in 0..n {
                if let Step::Own(d) = step {
                    run.extend_from_slice(&be32(d));
                }
                run.extend_from_slice(&be32(4));
            }
            let trun = full(b"trun", 0, if own { 0x301 } else { 0x201 }, &run);
            let traf = boxed(b"traf", &[tfhd, trun].concat());
            let moof = boxed(b"moof", &[full(b"mfhd", 0, 0, &be32(i as u32 + 1)), traf].concat());
            file.extend_from_slice(&moof);
            file.extend_from_slice(&boxed(b"mdat", &vec![0; n as usize * 4]));
        }
        file
    }

    #[test]
    fn a_movies_length_and_rate_are_read_from_its_own_boxes() {
        // a whole movie: its video track's media length and its pictures over it (a sound track
        // running on a little longer doesn't count)
        for container in [Container::Mp4, Container::QuickTime] {
            let t = read_timing(&movie_with_sound(container, 48, 94)).unwrap();
            assert!((t.seconds - 2.0).abs() < 1e-9, "{t:?}");
            assert!((t.fps.unwrap() - 24.0).abs() < 1e-9, "{t:?}");
        }
        let t = read_timing(&plain_movie(75, 30)).unwrap();
        assert!((t.seconds - 2.5).abs() < 1e-9 && (t.fps.unwrap() - 30.0).abs() < 1e-9, "{t:?}");
        // a movie in fragments, its headers naming no length: its fragments' samples, each its
        // own length, the track's default or the fragment header's (75 of 1001 / 30000 s)
        let runs = [(30, Step::Own(1001)), (30, Step::Track), (15, Step::Header(1001))];
        let t = read_timing(&fragmented(30_000, 1001, &runs, None)).unwrap();
        assert!((t.seconds - 2.5025).abs() < 1e-9, "{t:?}");
        assert!((t.fps.unwrap() - 30_000.0 / 1001.0).abs() < 1e-9, "{t:?}");
        // no samples, but the length the fragments' header names (in the movie's thousandths)
        let t = read_timing(&fragmented(30_000, 1001, &[], Some(4_000))).unwrap();
        assert_eq!(t, Timing { seconds: 4.0, fps: None });
        // a version 1 header's 64-bit times
        let v1 = full(b"mdhd", 1, 0, &[&[0; 16][..], &be32(600), &1200u64.to_be_bytes(), &[0; 4]].concat());
        assert_eq!(scale_and_length(&v1[8..]), Some((600, 1200)));
        // naming no length at all, or no movie: none
        assert_eq!(read_timing(&fragmented(30_000, 1001, &[], None)), None);
        assert_eq!(read_timing(b"movie bytes"), None);
        assert_eq!(read_timing(&[]), None);
    }

    #[test]
    fn a_movie_cut_anywhere_reads_no_length_or_a_shorter_one_never_crashing() {
        let runs = [(30, Step::Own(1001)), (30, Step::Track), (15, Step::Header(1001))];
        for file in [plain_movie(48, 24), fragmented(30_000, 1001, &runs, Some(9_000))] {
            let whole = read_timing(&file).unwrap().seconds;
            for n in 0..file.len() {
                if let Some(t) = read_timing(&file[..n]) {
                    assert!(t.seconds > 0.0 && t.seconds <= 9.0 && t.seconds.is_finite(), "{n}: {t:?}");
                    assert!(t.fps.is_none_or(|f| f.is_finite() && f > 0.0), "{n}: {t:?}");
                }
            }
            assert!(whole > 0.0);
        }
    }
}
