//! Where the sound in a compressed file begins and ends, as the file itself says. An encoder puts
//! silence before the sound (and fills its last block up with more), and a movie's sound may start
//! after its pictures: the file tells how much (an MP3's first frame, a movie's edit list, the
//! note some encoders leave in an M4A). A decoder that hands over everything it decodes, that
//! silence too, puts the sound late by up to a frame or two of the picture.

use std::io::{Read, Seek, SeekFrom};

/// The most of a movie's facts read (its `moov` box), bytes.
const MOST_FACTS: u64 = 64 << 20;
/// How much of an MP3 is looked through for its first frame, bytes (past its ID3 tag).
const MP3_HEAD: u64 = 16 << 10;
/// The longest wait before a movie's sound that is filled with silence, seconds.
const MOST_WAIT: f64 = 600.0;
/// How much more than the sound an MP3's last block may hold, seconds: a length that would take
/// away more is wrong (its count of frames isn't always filled in), and isn't taken.
const MOST_PADDING: f64 = 0.12;
/// How many of a movie's pictures are looked at for the first one shown.
const FIRST: usize = 64;

/// What a file says of where its sound begins and ends.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Edges {
    /// Silence before the sound is to start, seconds (a movie's sound that starts after its
    /// pictures).
    pub wait: f64,
    /// What comes before the sound in what is decoded, seconds.
    pub lead: f64,
    /// How long the sound is from there, seconds, where the file says.
    pub length: Option<f64>,
    /// An MP3's first frame, when it holds these facts in place of sound.
    facts_frame: Option<FactsFrame>,
}

/// An MP3's frame of facts: some decoders decode it too, as silence.
#[derive(Clone, Copy, Debug, PartialEq)]
struct FactsFrame {
    /// How long a frame is, seconds.
    one: f64,
    /// How long the frames after it are together, seconds, where it says.
    rest: Option<f64>,
    /// Whether the decoders that tell the two kinds apart leave it out.
    left_out: bool,
}

/// What to make of a decoded sound, in its frames: `wait` frames of silence, then its frames
/// `from..to`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cut {
    pub wait: usize,
    pub from: usize,
    pub to: usize,
}

impl Edges {
    /// What the sound file or movie `file` says; none when it says nothing.
    pub fn read(file: &mut (impl Read + Seek)) -> Option<Edges> {
        let mut head = Vec::new();
        file.seek(SeekFrom::Start(0)).ok()?;
        file.by_ref().take(12).read_to_end(&mut head).ok()?;
        match head.get(..8)? {
            [_, _, _, _, b'f', b't', b'y', b'p'] => movie(&facts_of_movie(file)?),
            [b'I', b'D', b'3', ..] => {
                let size = head.get(6..10)?.iter().fold(0u64, |n, b| (n << 7) | u64::from(b & 0x7F));
                let foot = if head.get(5)? & 0x10 != 0 { 10 } else { 0 };
                file.seek(SeekFrom::Start(10 + size + foot)).ok()?;
                mp3(&start_of(file)?)
            }
            [0xFF, b, ..] if b & 0xE0 == 0xE0 => {
                file.seek(SeekFrom::Start(0)).ok()?;
                mp3(&start_of(file)?)
            }
            _ => None,
        }
    }

    /// What to make of a sound decoded whole to `frames` frames at `rate`.
    pub fn cut(&self, rate: u32, frames: usize) -> Cut {
        let rate = f64::from(rate.max(1));
        let decoded = frames as f64 / rate;
        let mut lead = self.lead.max(0.0);
        let mut length = self.length;
        if let Some(f) = self.facts_frame {
            let heard = f.rest.map_or(!f.left_out, |rest| decoded > rest + 1e-6);
            if heard {
                lead += f.one;
            }
            length = length.filter(|l| decoded - lead - l <= MOST_PADDING);
        }
        if lead >= decoded {
            return Cut { wait: 0, from: 0, to: frames };
        }
        let at = |s: f64| ((s * rate).round().max(0.0) as usize).min(frames);
        let wait = if self.wait <= MOST_WAIT { (self.wait.max(0.0) * rate).round() as usize } else { 0 };
        Cut { wait, from: at(lead), to: length.map_or(frames, |l| at(lead + l)) }
    }

    /// The same for a decoder that may have gone by the file already, in whole or in part (it starts
    /// a sound that waits where it starts): what is over the length the file says shows which of
    /// the silences are still there.
    pub fn cut_if_longer(&self, rate: u32, frames: usize) -> Cut {
        let rate = f64::from(rate.max(1));
        let whole = Cut { wait: 0, from: 0, to: frames };
        let Some(length) = self.length else { return whole };
        let wait = if self.wait <= MOST_WAIT { self.wait.max(0.0) } else { 0.0 };
        let (lead, over) = (self.lead.max(0.0), frames as f64 / rate - wait - length);
        // what may be left: nothing, the filling after, the silence before, or both; and an MP3's
        // frame of facts with them (each as the time over, and the time to cut from the start)
        let mut left = vec![(0.0, 0.0), (lead, lead)];
        if let Some(f) = self.facts_frame {
            let after = f.rest.map(|r| (r - lead - length).max(0.0));
            // (more filling than any encoder puts there: the length is wrong)
            if after.is_some_and(|a| a > MOST_PADDING) {
                return whole;
            }
            left.extend(after.iter().flat_map(|a| [(*a, 0.0), (lead + a, lead), (lead + a + f.one, lead + f.one)]));
        }
        let near = |a: &&(f64, f64), b: &&(f64, f64)| (a.0 - over).abs().total_cmp(&(b.0 - over).abs());
        // (far more over than that: the length is wrong, not the sound)
        let Some((_, from)) = left.iter().min_by(near).filter(|l| over - l.0 <= MOST_PADDING) else { return whole };
        let at = |s: f64| ((s * rate).round().max(0.0) as usize).min(frames);
        let from = at(*from);
        Cut { wait: 0, from, to: frames.min(from + at(wait + length)) }
    }
}

fn start_of(file: &mut impl Read) -> Option<Vec<u8>> {
    let mut b = Vec::new();
    file.take(MP3_HEAD).read_to_end(&mut b).ok()?;
    Some(b)
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..)?.first_chunk::<4>().map(|v| u32::from_be_bytes(*v))
}

fn be64(b: &[u8], at: usize) -> Option<u64> {
    b.get(at..)?.first_chunk::<8>().map(|v| u64::from_be_bytes(*v))
}

/// The facts in the first frame of an MP3 (`b` from past its ID3 tag on).
fn mp3(b: &[u8]) -> Option<Edges> {
    // its first frame: filled up with zeros before it, by some
    let at = b.windows(4).position(|h| layer_three(h).is_some())?;
    let h = b.get(at..)?;
    let (rate, per, mono) = layer_three(h)?;
    let side = match (per, mono) {
        (1152, false) => 32,
        (1152, true) | (_, false) => 17,
        (_, true) => 9,
    };
    let tag = h.get(4 + side..)?;
    let left_out = match tag.get(..4)? {
        b"Xing" => true,
        b"Info" => false,
        _ => return None,
    };
    let seconds = |n: u32| f64::from(n) / f64::from(rate);
    let flags = be32(tag, 4)?;
    let mut next = 8;
    let frames = (flags & 1 != 0).then(|| be32(tag, next)).flatten();
    for (bit, size) in [(1, 4), (2, 4), (4, 100), (8, 4)] {
        next += if flags & bit != 0 { size } else { 0 };
    }
    let rest = frames.map(|n| seconds(n.saturating_mul(per)));
    let mut edges = Edges { facts_frame: Some(FactsFrame { one: seconds(per), rest, left_out }), ..Edges::default() };
    // the encoder's name, then (21 bytes on) the silence it put before and after, 12 bits each
    let encoder = tag.get(next..next + 24)?;
    if let [first, .., a, b, c] = encoder
        && first.is_ascii_alphanumeric()
    {
        let (before, after) = ((u32::from(*a) << 4) | u32::from(b >> 4), (u32::from(b & 15) << 8) | u32::from(*c));
        edges.lead = seconds(before);
        edges.length = rest.map(|r| r - seconds(before) - seconds(after)).filter(|l| *l > 0.0);
    }
    Some(edges)
}

/// A layer III frame's rate, its length in frames of sound, and whether it is mono, by its header.
fn layer_three(h: &[u8]) -> Option<(u32, u32, bool)> {
    let &[0xFF, b1, b2, b3, ..] = h else { return None };
    if b1 & 0xE0 != 0xE0 || (b1 >> 1) & 3 != 1 || b2 >> 4 == 15 || b2 >> 4 == 0 {
        return None;
    }
    let whole = *[44_100u32, 48_000, 32_000].get(usize::from((b2 >> 2) & 3))?;
    let (rate, per) = match (b1 >> 3) & 3 {
        3 => (whole, 1152),
        2 => (whole / 2, 576),
        0 => (whole / 4, 576),
        _ => return None,
    };
    Some((rate, per, b3 >> 6 == 3))
}

/// The `moov` box of a movie: its facts, without what its box starts with.
fn facts_of_movie(file: &mut (impl Read + Seek)) -> Option<Vec<u8>> {
    let end = file.seek(SeekFrom::End(0)).ok()?;
    let mut at = 0u64;
    while at + 8 <= end {
        file.seek(SeekFrom::Start(at)).ok()?;
        let mut h = Vec::new();
        file.by_ref().take(16).read_to_end(&mut h).ok()?;
        let (size, head) = match be32(&h, 0)? {
            0 => (end - at, 8),
            1 => (be64(&h, 8)?, 16),
            n => (u64::from(n), 8),
        };
        if size < head {
            return None;
        }
        if h.get(4..8) == Some(b"moov") {
            file.seek(SeekFrom::Start(at + head)).ok()?;
            let mut b = Vec::new();
            file.by_ref().take((size - head).min(MOST_FACTS)).read_to_end(&mut b).ok()?;
            return Some(b);
        }
        at = at.checked_add(size)?;
    }
    None
}

/// The boxes in `b`, one after another: their names and what they hold.
fn boxes(b: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut at = 0usize;
    std::iter::from_fn(move || {
        let rest = b.get(at..)?;
        let (size, head) = match be32(rest, 0)? {
            0 => (rest.len(), 8),
            1 => (usize::try_from(be64(rest, 8)?).ok()?, 16),
            n => (n as usize, 8),
        };
        let (name, held) = (rest.get(4..8)?, rest.get(head..size)?);
        at += size;
        Some((name, held))
    })
}

/// The first box in `b` named by `path`, box within box.
fn inside<'a>(b: &'a [u8], path: &[&[u8]]) -> Option<&'a [u8]> {
    path.iter().try_fold(b, |b, name| boxes(b).find(|(n, _)| n == name).map(|(_, held)| held))
}

/// The time scale in a movie's or a track's header box: its units a second.
fn scale(header: &[u8]) -> Option<f64> {
    let at = if *header.first()? == 1 { 20 } else { 12 };
    be32(header, at).filter(|s| *s > 0).map(f64::from)
}

/// A movie's first track of `kind`, its units a second, and what its edits say.
fn track_of<'a>(moov: &'a [u8], kind: &[u8; 4]) -> Option<(&'a [u8], f64, Edges)> {
    let track = boxes(moov)
        .filter(|(n, _)| *n == b"trak")
        .map(|(_, t)| t)
        .find(|t| inside(t, &[b"mdia", b"hdlr"]).and_then(|h| h.get(8..12)) == Some(kind))?;
    let unit = scale(inside(track, &[b"mdia", b"mdhd"])?)?;
    let edges = inside(track, &[b"edts", b"elst"])
        .and_then(|list| edit_list(list, scale(inside(moov, &[b"mvhd"])?)?, unit))
        .unwrap_or_default();
    Some((track, unit, edges))
}

/// When a movie's first pictures show by its edits, seconds. A decoder that doesn't go by them, or
/// only by some, tells other times.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FirstPicture {
    /// The first one stored: before the movie's start (less than 0) where the edits leave it out.
    pub stored: f64,
    /// The first one they leave in.
    pub kept: f64,
    /// How long nothing shows first.
    pub wait: f64,
}

/// The first pictures of the movie `file`; none where it has no edits to go by, or is in fragments
/// (its own facts name no pictures), or isn't of this kind.
pub fn first_picture(file: &mut (impl Read + Seek)) -> Option<FirstPicture> {
    let moov = facts_of_movie(file)?;
    let (track, unit, edits) = track_of(&moov, b"vide")?;
    if edits.lead == 0.0 && edits.wait == 0.0 {
        return None;
    }
    let table = |name: &[u8]| inside(track, &[b"mdia", b"minf", b"stbl", name]);
    // runs of pictures: how many, and what each of them has
    let runs = |list: &[u8]| -> Vec<(u32, u32)> {
        let rows = list.get(8..).unwrap_or_default().as_chunks::<8>().0.iter();
        rows.take(FIRST).filter_map(|r| Some((be32(r, 0)?, be32(r, 4)?))).collect()
    };
    let each = |runs: Vec<(u32, u32)>| {
        runs.into_iter().flat_map(|(n, v)| std::iter::repeat_n(v, (n as usize).min(FIRST))).take(FIRST)
    };
    // (stored in the order they are decoded: the first shown is one of the first few)
    let mut later = table(b"ctts").map(runs).map(each).into_iter().flatten();
    let shown = each(runs(table(b"stts")?)).scan(0i64, |at, long| {
        let shows = *at + i64::from(later.next().unwrap_or(0).cast_signed());
        *at += i64::from(long);
        Some(shows as f64 / unit - edits.lead)
    });
    let shown: Vec<f64> = shown.collect();
    let wait = if edits.wait <= MOST_WAIT { edits.wait } else { 0.0 };
    let stored = shown.iter().copied().min_by(f64::total_cmp)? + wait;
    // (one further on than was looked at starts with the edit, as near as can be told)
    let kept = shown.iter().copied().filter(|s| *s > -1e-6).min_by(f64::total_cmp).unwrap_or(0.0) + wait;
    Some(FirstPicture { stored, kept, wait })
}

/// What a movie's facts say of its first sound track.
fn movie(moov: &[u8]) -> Option<Edges> {
    let (_, unit, edges) = track_of(moov, b"soun")?;
    if edges.lead > 0.0 || edges.wait > 0.0 {
        return Some(edges);
    }
    encoders_note(moov, unit).or((edges != Edges::default()).then_some(edges))
}

/// An edit list: empty stretches first (nothing is to be heard for as long), then which part of
/// the track is.
fn edit_list(list: &[u8], movie_unit: f64, unit: f64) -> Option<Edges> {
    let long = *list.first()? == 1;
    let count = be32(list, 4)? as usize;
    let mut edges = Edges::default();
    let mut begun = false;
    for i in 0..count.min(1 << 12) {
        let (length, start) = if long {
            let at = 8 + i * 20;
            (be64(list, at)? as f64, be64(list, at + 8)? as i64)
        } else {
            let at = 8 + i * 12;
            (f64::from(be32(list, at)?), i64::from(be32(list, at + 4)? as i32))
        };
        let length = length / movie_unit;
        match (start, begun) {
            (..0, false) => edges.wait += length,
            (_, false) => {
                begun = true;
                edges.lead = start as f64 / unit;
                // (none: to the track's end, in a movie written a piece at a time)
                edges.length = (length > 0.0).then_some(length);
            }
            // cut into more pieces: they are left as they follow each other
            (_, true) => edges.length = None,
        }
    }
    begun.then_some(edges)
}

/// The note some encoders leave in an M4A's facts: in hexadecimal a zero, the silence before, the
/// filling after, and how long the sound is, in frames.
fn encoders_note(moov: &[u8], unit: f64) -> Option<Edges> {
    let after = |b: &[u8], what: &[u8]| b.windows(what.len()).position(|w| w == what).map(|i| i + what.len());
    let note = moov.get(after(moov, b"iTunSMPB")?..)?;
    let text = note.get(after(note.get(..64)?, b"data")? + 8..)?;
    let words: Vec<u64> = text
        .get(..64.min(text.len()))?
        .split(|b| *b == b' ')
        .filter(|w| !w.is_empty())
        .map_while(|w| u64::from_str_radix(std::str::from_utf8(w).ok()?, 16).ok())
        .collect();
    let &[_, before, _, frames, ..] = words.as_slice() else { return None };
    let length = (frames > 0).then(|| frames as f64 / unit);
    Some(Edges { lead: before as f64 / unit, length, ..Edges::default() })
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn a_decoder_that_goes_by_the_file_itself_has_only_the_rest_cut() {
        let rate = 44_100;
        let s = |frames: usize| frames as f64 / f64::from(rate);
        // an MP3 of 100 frames: 1105 before the sound, 1000 after it
        let (before, after) = (1105, 1000);
        let sound = 100 * 1152 - before - after;
        let facts = FactsFrame { one: s(1152), rest: Some(s(100 * 1152)), left_out: false };
        let mp3 = Edges { lead: s(before), length: Some(s(sound)), facts_frame: Some(facts), ..Edges::default() };
        for (decoded, from) in [
            (sound, 0),
            (sound + after, 0),
            (sound + before, before),
            (sound + before + after, before),
            (sound + before + after + 1152, before + 1152),
        ] {
            assert_eq!(mp3.cut_if_longer(rate, decoded), Cut { wait: 0, from, to: from + sound }, "{decoded}");
        }
        // a movie's edit gone by already, its late sound starting where it does: left as it is
        let movie = Edges { wait: 0.4, lead: s(2112), length: Some(2.0), ..Edges::default() };
        let whole = 17_640 + 88_200;
        assert_eq!(movie.cut_if_longer(rate, whole), Cut { wait: 0, from: 0, to: whole });
        // and one not gone by
        let note = Edges { lead: s(2112), length: Some(2.0), ..Edges::default() };
        assert_eq!(note.cut_if_longer(rate, 2112 + 88_200 + 500).from, 2112);
        // a length that can't be right (its count of frames was never filled in) isn't gone by
        let wrong = Edges { length: Some(1.0), ..mp3 };
        assert_eq!(wrong.cut_if_longer(rate, 100 * 1152), Cut { wait: 0, from: 0, to: 100 * 1152 });
        // a file that names no length: nothing is known, nothing is cut
        let none = Edges { lead: s(2112), ..Edges::default() };
        assert_eq!(none.cut_if_longer(rate, 5000), Cut { wait: 0, from: 0, to: 5000 });
    }

    /// An MP3's first frame of facts at 44.1 kHz stereo (`kind`, `frames` after it, the encoder's
    /// silence), behind an ID3 tag of 300 bytes.
    fn facts_frame(kind: &[u8; 4], frames: u32, before: u32, after: u32) -> Vec<u8> {
        let mut b = b"ID3\x04\0\0\0\0\x02\x2C".to_vec();
        b.resize(310, 0);
        b.extend([0xFF, 0xFB, 0x90, 0x00]);
        b.resize(b.len() + 32, 0);
        b.extend(kind);
        b.extend(15u32.to_be_bytes());
        b.extend(frames.to_be_bytes());
        b.resize(b.len() + 4 + 100 + 4, 0);
        b.extend(b"LAME3.100");
        b.resize(b.len() + 12, 0);
        b.extend([(before >> 4) as u8, ((before & 15) << 4 | after >> 8) as u8, after as u8]);
        b.resize(b.len() + 400, 0);
        b
    }

    #[test]
    fn an_mp3s_first_frame_says_where_its_sound_starts_and_ends() {
        let read = |b: Vec<u8>| Edges::read(&mut Cursor::new(b));
        // 100 frames of 1152, 576 of silence before and 1000 after
        let e = read(facts_frame(b"Info", 100, 576, 1000)).unwrap();
        // decoded with the frame of facts as sound, and without it
        assert_eq!(e.cut(44_100, 101 * 1152 - 528), Cut { wait: 0, from: 1152 + 576, to: 101 * 1152 - 1000 });
        assert_eq!(e.cut(44_100, 100 * 1152 - 528), Cut { wait: 0, from: 576, to: 100 * 1152 - 1000 });
        // its count of frames wrong: where the sound starts is still taken, its end isn't cut
        let e = read(facts_frame(b"Info", 30, 576, 1000)).unwrap();
        assert_eq!(e.cut(44_100, 101 * 1152), Cut { wait: 0, from: 1728, to: 101 * 1152 });
        // no count: by the kind
        let mut b = facts_frame(b"Xing", 100, 576, 1000);
        b[310 + 4 + 32 + 7] = 14;
        let e = read(b).unwrap();
        assert_eq!(e.cut(44_100, 9999).to, 9999);
        // an MP3 without such a frame, other files and no file say nothing
        let mut b = facts_frame(b"Info", 100, 576, 1000);
        b[310 + 36] = 0;
        assert_eq!(read(b), None);
        for b in [b"RIFF\0\0\0\0WAVEfmt ".to_vec(), vec![0xFF; 40], vec![0xFF, 0xFB, 0x90, 0x00, 1, 2], Vec::new()] {
            assert_eq!(read(b), None);
        }
    }

    fn boxed(name: &[u8; 4], held: &[&[u8]]) -> Vec<u8> {
        let held = held.concat();
        [&(held.len() as u32 + 8).to_be_bytes()[..], name, &held].concat()
    }

    #[test]
    fn a_movies_edit_list_says_when_its_first_picture_shows() {
        // pictures of 20 units (600 a second) in the order 0, 2, 1, 3, their times two late
        let list = |rows: &[[u32; 2]]| {
            let rows: Vec<u8> = rows.concat().into_iter().flat_map(u32::to_be_bytes).collect();
            [&[0; 4], &(rows.len() as u32 / 8).to_be_bytes()[..], &rows].concat()
        };
        let stts = boxed(b"stts", &[&list(&[[4, 20]])]);
        let ctts = boxed(b"ctts", &[&list(&[[1, 40], [1, 60], [1, 20], [1, 40]])]);
        let first = |edits: &[(u32, i32)], tables: &[&[u8]]| {
            first_picture(&mut Cursor::new(movie_of(edits, tables, &[(3000, 1024)], b"")))
        };
        let near = |got: Option<FirstPicture>, stored: f64, kept: f64, wait: f64| {
            let g = got.unwrap();
            let off = [g.stored - stored, g.kept - kept, g.wait - wait];
            assert!(off.iter().all(|d| d.abs() < 1e-9), "{g:?}, not {stored}, {kept}, {wait}");
        };
        // the edit takes the two away; a picture more; and nothing for half a second first
        near(first(&[(3000, 40)], &[&stts, &ctts]), 0.0, 0.0, 0.0);
        near(first(&[(3000, 60)], &[&stts, &ctts]), -20.0 / 600.0, 0.0, 0.0);
        near(first(&[(3000, 50)], &[&stts, &ctts]), -10.0 / 600.0, 10.0 / 600.0, 0.0);
        near(first(&[(500, -1), (2000, 40)], &[&stts, &ctts]), 0.5, 0.5, 0.5);
        near(first(&[(500, -1), (2000, 100)], &[&stts, &ctts]), 0.4, 0.5, 0.5);
        near(first(&[(500, -1), (2000, 0)], &[&stts]), 0.5, 0.5, 0.5);
        // a stretch of nothing that can't be right isn't gone by; and an edit past the pictures seen
        near(first(&[(700_000, -1), (1000, 40)], &[&stts, &ctts]), 0.0, 0.0, 0.0);
        near(first(&[(1000, 6000)], &[&stts]), -10.0, 0.0, 0.0);
        // no edit, or one that changes nothing; and a movie in fragments, which names no pictures
        assert_eq!(first(&[], &[&stts, &ctts]), None);
        assert_eq!(first(&[(3000, 0)], &[&stts]), None);
        assert_eq!(first(&[(3000, 40)], &[&boxed(b"stts", &[&list(&[])])]), None);
        assert_eq!(first(&[(3000, 40)], &[]), None);
        // counts that can't be right take no time
        near(first(&[(3000, 40)], &[&boxed(b"stts", &[&list(&[[u32::MAX, 20]])]), &ctts]), 0.0, 0.0, 0.0);
        assert_eq!(first_picture(&mut Cursor::new(b"not a movie at all".to_vec())), None);
        assert_eq!(first_picture(&mut Cursor::new(Vec::new())), None);
    }

    /// A movie of a sound track at 48 kHz with edits (how long in milliseconds, from where in the
    /// track), a picture track before it, and `note` in its facts.
    fn movie_file(edits: &[(u32, i32)], note: &[u8]) -> Vec<u8> {
        movie_of(&[(256, 2305)], &[], edits, note)
    }

    /// The same, with the edits of its picture track and the tables of its pictures.
    fn movie_of(pictures: &[(u32, i32)], tables: &[&[u8]], sound: &[(u32, i32)], note: &[u8]) -> Vec<u8> {
        let header = |unit: u32| [&[0u8; 12][..], &unit.to_be_bytes(), &[0; 8]].concat();
        let edts = |edits: &[(u32, i32)]| {
            let list: Vec<u8> =
                edits.iter().flat_map(|(l, s)| [l.to_be_bytes(), s.to_be_bytes(), [0, 1, 0, 0]].concat()).collect();
            let list = boxed(b"elst", &[&[0; 4], &(edits.len() as u32).to_be_bytes(), &list]);
            if edits.is_empty() { Vec::new() } else { boxed(b"edts", &[&list]) }
        };
        let track = |kind: &[u8; 4], unit: u32, edits: &[u8], tables: &[&[u8]]| {
            let hdlr = boxed(b"hdlr", &[&[0; 8], kind, &[0; 12]]);
            let minf = boxed(b"minf", &[&boxed(b"stbl", tables)]);
            boxed(b"trak", &[edits, &boxed(b"mdia", &[&boxed(b"mdhd", &[&header(unit)]), &hdlr, &minf])])
        };
        let moov = boxed(
            b"moov",
            &[
                &boxed(b"mvhd", &[&header(1000)]),
                &track(b"vide", 600, &edts(pictures), tables),
                &track(b"soun", 48_000, &edts(sound), &[]),
                note,
            ],
        );
        [boxed(b"ftyp", &[b"isomisom"]), boxed(b"mdat", &[&[7; 1000]]), moov].concat()
    }

    #[test]
    fn a_movies_edit_list_says_when_its_sound_starts() {
        let read = |edits: &[(u32, i32)], note: &[u8]| Edges::read(&mut Cursor::new(movie_file(edits, note)));
        // the encoder's first block passed over, and its filling at the end
        let e = read(&[(3000, 1024)], b"").unwrap();
        assert_eq!(e.cut(48_000, 145_408), Cut { wait: 0, from: 1024, to: 145_024 });
        // half a second of nothing first; as many frames at the rate it was decoded to
        let e = read(&[(500, -1), (2000, 0)], b"").unwrap();
        assert_eq!(e.cut(24_000, 49_152), Cut { wait: 12_000, from: 0, to: 48_000 });
        // in pieces: its start alone
        let e = read(&[(1000, 2048), (1000, 96_000)], b"").unwrap();
        assert_eq!(e.cut(48_000, 145_408), Cut { wait: 0, from: 2048, to: 145_408 });
        // the encoder's note, where no edit says
        let note = [
            &b"....\0\0\0\x14name\0\0\0\0iTunSMPB\0\0\0\x80data\0\0\0\x01\0\0\0\0"[..],
            b" 00000000 00000840 000001CA 000000000000BB80 00000000 00000000",
        ]
        .concat();
        let note = boxed(b"udta", &[&note]);
        for edits in [&[][..], &[(3000, 0)]] {
            assert_eq!(
                read(edits, &note).unwrap().cut(48_000, 52_000),
                Cut { wait: 0, from: 0x840, to: 0x840 + 48_000 }
            );
        }
        assert_eq!(read(&[(3000, 1024)], &note).unwrap().lead, 1024.0 / 48_000.0);
        // a start past all there is: nothing taken away
        assert_eq!(read(&[(3000, 1024)], b"").unwrap().cut(48_000, 1000), Cut { wait: 0, from: 0, to: 1000 });
        // a movie cut off, at every length: no harm
        let whole = movie_file(&[(500, -1), (2000, 0)], &note);
        for n in 0..whole.len() {
            let _ = Edges::read(&mut Cursor::new(whole[..n].to_vec()));
        }
    }
}
