//! Laying a text layer's string out in lines, and drawing the lines' glyphs.
//!
//! The box's top left is the layer's origin. Lines break at hard breaks, and (with a width set) at
//! the last word that fits, a word too long for a line broken between characters. Each line is a
//! font line high (ascent, descent and gap) and the next starts that times the line spacing lower;
//! the box is the width set, or the widest line's; lines sit left, centred or right in it, whichever
//! way they read.
//!
//! Each paragraph reads the way its first strong letter does (left to right without one), and its
//! characters are put in the order they are seen by the Unicode bidirectional algorithm: runs of
//! one direction, face and script are shaped as one (see [`shape`]: ligatures, the joined forms of
//! connected scripts, marks on their letters, brackets mirrored right to left), and each line's runs
//! are laid side by side in the order they are seen.
//!
//! A character the font lacks is drawn by the face the fallback gives (see
//! [`fonts::fallback_face`]) at the same size, on the same baseline; an emoji by a face with colour
//! glyphs (see [`fonts::colour_face`]), drawn in its own colours (see [`colour`]); the lines keep
//! the font's own height. Characters that only steer others (joiners, variation selectors) take
//! no room.

use std::ops::Range;

use ttf_parser::{Face, GlyphId, OutlineBuilder};
use unicode_bidi::{BidiClass, BidiInfo};

use super::TextAlign;
use super::colour;
use super::fonts::{self, FaceEntry, Font};
use super::shape::{self, RunScript};
use crate::colour::Rgba;
use crate::geom::{Affine, IRect, Vec2};
use crate::raster::Raster;
use crate::vector::path::{FLATNESS, PathPoint, Subpath, flatten_all};
use crate::vector::render::{Lay, lay};
use crate::vector::scan::{FillRule, coverage};
use crate::vector::{Paint, StrokeAlign, VectorShape};

/// The most characters laid out (the rest of a longer string is left out).
pub const MOST_CHARACTERS: usize = 100_000;

/// The smallest font size laid out.
pub const SMALLEST_SIZE: f32 = 0.01;

/// Whether `c` breaks the line wherever it is.
pub fn is_hard_break(c: char) -> bool {
    matches!(c, '\u{A}'..='\u{D}' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// Whether `c` joins the character before it into one (a mark, a variation, a modifier; the
/// points and vowel marks of Hebrew, Arabic, Syriac and Thaana among them).
fn extends(c: char) -> bool {
    matches!(
        u32::from(c),
        0x0300..=0x036F
            | 0x0591..=0x05BD
            | 0x05BF
            | 0x05C1..=0x05C2
            | 0x05C4..=0x05C5
            | 0x05C7
            | 0x0610..=0x061A
            | 0x064B..=0x065F
            | 0x0670
            | 0x06D6..=0x06DC
            | 0x06DF..=0x06E4
            | 0x06E7..=0x06E8
            | 0x06EA..=0x06ED
            | 0x0711
            | 0x0730..=0x074A
            | 0x07A6..=0x07B0
            | 0x08D3..=0x08E1
            | 0x08E3..=0x08FF
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x20D0..=0x20FF
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
            | 0x200C..=0x200D
            | 0x1F3FB..=0x1F3FF
            | 0xE0020..=0xE007F
            | 0xE0100..=0xE01EF
    )
}

fn is_regional(c: char) -> bool {
    matches!(u32::from(c), 0x1F1E6..=0x1F1FF)
}

/// Where each character (as a reader counts them: a letter with its marks, a flag, a line end of
/// two codes) starts in `s`, in bytes.
pub fn characters(s: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut prev: Option<char> = None;
    let mut regional_run = 0;
    for (i, c) in s.char_indices() {
        let joined = match prev {
            None => false,
            Some('\r') => c == '\n',
            Some('\u{200D}') => true,
            Some(p) if is_regional(p) && is_regional(c) => regional_run % 2 == 1,
            Some(_) => extends(c),
        };
        regional_run = if is_regional(c) { regional_run + 1 } else { 0 };
        if !joined {
            out.push(i);
        }
        prev = Some(c);
    }
    out
}

/// The first `trim` (0..1) of `s` by characters: ⌊trim × count⌋ of them (all of it at 1).
pub fn trimmed(s: &str, trim: f32) -> &str {
    if trim >= 1.0 || trim.is_nan() {
        return s;
    }
    let starts = characters(s);
    let keep = (trim.max(0.0) * starts.len() as f32).floor() as usize;
    starts.get(keep).map_or(s, |&end| s.get(..end).unwrap_or(s))
}

/// Whether the line may break after `c` (spaces, hyphens, ideographs).
fn breaks_after(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{3000}' | '-' | '\u{2010}' | '\u{2013}')
        || matches!(u32::from(c), 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF)
}

/// Whether `c` hangs past a line's end (it doesn't count against the width).
fn hangs(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{3000}')
}

/// Whether `c` is drawn as nothing when no face has it: a control, or a character that only
/// steers others (joiners, marks of direction, variation selectors, tags).
pub fn is_invisible(c: char) -> bool {
    c.is_control()
        || matches!(
            u32::from(c),
            0x00AD
                | 0x034F
                | 0x061C
                | 0x115F..=0x1160
                | 0x17B4..=0x17B5
                | 0x180B..=0x180F
                | 0x200B..=0x200F
                | 0x202A..=0x202E
                | 0x2060..=0x206F
                | 0x3164
                | 0xFE00..=0xFE0F
                | 0xFEFF
                | 0xFFA0
                | 0xFFF0..=0xFFF8
                | 0x1BCA0..=0x1BCA3
                | 0x1D173..=0x1D17A
                | 0xE0000..=0xE0FFF
        )
}

/// The place in a layout's faces of a glyph that draws nothing.
pub const NO_FACE: u16 = u16::MAX;

/// A face a layout draws glyphs in: the font's own first, then the fallbacks it took, each with
/// the slant it is drawn with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaidFace {
    pub entry: &'static FaceEntry,
    pub slant: f32,
}

/// One glyph placed on a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub id: u16,
    /// The face it is drawn in: its place in the layout's faces ([`NO_FACE`] for none).
    pub face: u16,
    /// Where its pen stands along its line, from the line's left.
    pub x: f32,
    /// How far on the next one starts (with the kerning and letter spacing).
    pub advance: f32,
    /// Where its characters start and end in the laid-out string, in bytes: the glyphs of one
    /// cluster (a ligature, a letter with its marks) share them.
    pub byte: usize,
    pub end: usize,
    /// Where it is drawn from its pen: across, and up.
    pub dx: f32,
    pub dy: f32,
    /// It reads right to left.
    pub rtl: bool,
}

/// One line of laid-out text.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Its characters' bytes in the laid-out string (a hard break after it left out).
    pub start: usize,
    pub end: usize,
    /// Its glyphs left to right, as they are seen.
    pub glyphs: Vec<Glyph>,
    /// Its width (its glyphs' advances) and where it starts across the box.
    pub width: f32,
    pub x: f32,
    /// Its top and baseline down from the box's top.
    pub top: f32,
    pub baseline: f32,
    /// It ends with a hard break.
    pub hard_break: bool,
    /// Its paragraph reads right to left.
    pub rtl: bool,
}

/// One cluster on a line: glyphs side by side drawing characters `byte..end`, from `x0` to `x1`.
#[derive(Clone, Copy, Debug)]
struct Span {
    byte: usize,
    end: usize,
    x0: f32,
    x1: f32,
    rtl: bool,
}

impl Span {
    /// Where the caret before byte `at` (within it, or its end) stands: its characters' share
    /// of its width from its leading edge (the right one when it reads right to left).
    fn edge(&self, at: usize, starts: &[usize]) -> f32 {
        let first = starts.partition_point(|&s| s < self.byte);
        let n = starts.partition_point(|&s| s < self.end).saturating_sub(first).max(1);
        let k = starts.partition_point(|&s| s < at).saturating_sub(first).min(n);
        let share = if at >= self.end { 1.0 } else { k as f32 / n as f32 };
        if self.rtl { self.x1 - (self.x1 - self.x0) * share } else { self.x0 + (self.x1 - self.x0) * share }
    }
}

impl Line {
    /// Its clusters left to right.
    fn spans(&self) -> Vec<Span> {
        let mut out: Vec<Span> = Vec::new();
        for g in &self.glyphs {
            match out.last_mut() {
                Some(s) if s.byte == g.byte => {
                    s.x0 = s.x0.min(g.x);
                    s.x1 = s.x1.max(g.x + g.advance);
                }
                _ => out.push(Span { byte: g.byte, end: g.end, x0: g.x, x1: g.x + g.advance, rtl: g.rtl }),
            }
        }
        out
    }

    /// Where along it (from its left) the caret before byte `at` stands: at the leading edge of
    /// the character there, else the trailing edge of the one it follows, else the paragraph's
    /// start side.
    fn caret_x(&self, at: usize, starts: &[usize]) -> f32 {
        let spans = self.spans();
        if let Some(s) = spans.iter().find(|s| s.byte <= at && at < s.end) {
            return s.edge(at, starts);
        }
        if let Some(s) = spans.iter().find(|s| s.end == at) {
            return if s.rtl { s.x0 } else { s.x1 };
        }
        if spans.is_empty() || self.rtl { 0.0 } else { self.width }
    }
}

/// What laying a string out gives: its lines and the box round them.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TextLayout {
    pub lines: Vec<Line>,
    /// The box (from the origin): the width set, or the widest line's; the lines' height.
    pub width: f32,
    pub height: f32,
    /// One line's height and the step from one line's top to the next.
    pub line_height: f32,
    pub line_advance: f32,
    /// The widest line.
    pub widest: f32,
    /// The stroke's reach past the outlines on every side (half its width; 0 without one).
    pub pad: f32,
    /// The font size laid out with.
    pub size: f32,
    /// The faces its glyphs are drawn in: the font's own first, then its fallbacks.
    pub faces: Vec<LaidFace>,
    /// Where its characters start in the laid-out string (see [`characters`]).
    pub starts: Vec<usize>,
}

impl TextLayout {
    /// The box round the text and its stroke, out to whole pixels; empty when it has no width.
    pub fn bounds(&self) -> IRect {
        if self.width <= 0.0 || !self.width.is_finite() || !self.height.is_finite() {
            return IRect::EMPTY;
        }
        let whole = |v: f32| v.clamp(-1.0e7, 1.0e7);
        IRect::new(
            whole(-self.pad).floor() as i32,
            whole(-self.pad).floor() as i32,
            whole(self.width + self.pad).ceil() as i32,
            whole(self.height + self.pad).ceil() as i32,
        )
    }

    /// The middle of the box.
    pub fn centre(&self) -> Vec2 {
        Vec2::new(self.width / 2.0, self.height / 2.0)
    }
}

impl TextLayout {
    /// The line a caret at byte `at` of the laid-out string sits on: the line holding it; a line's
    /// end is its own where a hard break follows (or it is the last), else the next line's start.
    pub fn caret_line(&self, at: usize) -> usize {
        let n = self.lines.len();
        for (i, l) in self.lines.iter().enumerate() {
            if at < l.end || (at == l.end && (l.hard_break || i + 1 == n)) {
                return i;
            }
        }
        n.saturating_sub(1)
    }

    /// Where a caret at byte `at` stands in the box: its x, and its line's top and height. It
    /// stands at the leading edge of the character after it (its right edge when that reads right
    /// to left); at a line's end, at the trailing edge of the character before it.
    pub fn caret(&self, at: usize) -> Option<(f32, f32, f32)> {
        let l = self.lines.get(self.caret_line(at))?;
        Some((l.x + l.caret_x(at, &self.starts), l.top, self.line_height))
    }

    /// Whether the character after a caret at byte `at` reads right to left; none at a line's end.
    pub fn rtl_at(&self, at: usize) -> Option<bool> {
        let l = self.lines.get(self.caret_line(at))?;
        l.glyphs.iter().find(|g| g.byte <= at && at < g.end).map(|g| g.rtl)
    }

    /// The caret place (a character's start, or a line's end) nearest box point `p`: the
    /// character under it, before or after it by the half it falls in.
    pub fn index_at(&self, p: Vec2) -> usize {
        let n = self.lines.len();
        let row = if self.line_advance > 1e-3 { (p.y / self.line_advance).floor().max(0.0) as usize } else { 0 };
        let row = row.min(n.saturating_sub(1));
        let Some(l) = self.lines.get(row) else { return 0 };
        let spans = l.spans();
        let (Some(left), Some(right)) = (spans.first(), spans.last()) else { return l.end };
        let x = p.x - l.x;
        let (s, share) = if x < left.x0 {
            (left, 0.0)
        } else if x >= right.x1 {
            (right, 1.0)
        } else {
            match spans.iter().find(|s| s.x0 <= x && x < s.x1) {
                Some(s) => (s, (x - s.x0) / (s.x1 - s.x0)),
                None => (right, 1.0),
            }
        };
        // the share from its leading edge, as a number of its characters
        let lead = if s.rtl { 1.0 - share } else { share };
        let first = self.starts.partition_point(|&p| p < s.byte);
        let count = self.starts.partition_point(|&p| p < s.end).saturating_sub(first).max(1);
        let k = (lead * count as f32).round() as usize;
        let at = if k >= count { s.end } else { self.starts.get(first + k).copied().unwrap_or(s.byte) };
        // a wrapped line's end is the next line's start: not a place on this one
        if at >= l.end && !(l.hard_break || row + 1 == n) {
            let last = self.starts.partition_point(|&p| p < l.end);
            return self.starts.get(last.saturating_sub(1)).copied().filter(|&p| p >= l.start).unwrap_or(l.start);
        }
        at
    }

    /// The rectangles (`[x0, y0, x1, y1]` in the box) behind the characters from byte `a` to byte
    /// `b`: on each line, one for each stretch of them side by side.
    pub fn selection(&self, a: usize, b: usize) -> Vec<[f32; 4]> {
        let (a, b) = (a.min(b), a.max(b));
        let mut out = Vec::new();
        if a == b {
            return out;
        }
        for l in self.lines.iter().filter(|l| l.start < b && a < l.end.max(l.start + 1)) {
            let mut parts: Vec<(f32, f32)> = Vec::new();
            for s in l.spans() {
                let (from, to) = (a.max(s.byte), b.min(s.end));
                if from >= to {
                    continue;
                }
                let (e0, e1) = (s.edge(from, &self.starts), s.edge(to, &self.starts));
                parts.push((e0.min(e1), e0.max(e1)));
            }
            parts.sort_by(|p, q| p.0.total_cmp(&q.0));
            let mut merged: Vec<(f32, f32)> = Vec::new();
            for (x0, x1) in parts {
                match merged.last_mut() {
                    Some(m) if x0 <= m.1 + 1e-3 => m.1 = m.1.max(x1),
                    _ => merged.push((x0, x1)),
                }
            }
            for (x0, x1) in merged.into_iter().filter(|(x0, x1)| x1 > x0) {
                out.push([l.x + x0, l.top, l.x + x1, l.top + self.line_height]);
            }
        }
        out
    }
}

/// What a string is laid out with (the values at the frame shown).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setting {
    pub size: f32,
    /// In ems; under a thousandth of one counts as none.
    pub letter_spacing: f32,
    pub line_spacing: f32,
    /// The box's width when lines wrap to it; none: only hard breaks end lines.
    pub wrap: Option<f32>,
    pub align: TextAlign,
    /// The stroke's width (none at 0).
    pub stroke: f32,
}

/// One character of a paragraph as shaped, in reading order: what it adds to its line's width.
struct Piece {
    c: char,
    byte: usize,
    /// Its cluster's own advances and the letter spacing (on a cluster's first character; 0 on the
    /// others).
    advance: f32,
    /// The kerning toward the next cluster.
    kern: f32,
    /// A character (as counted by [`characters`]) and a cluster start here: a line may break
    /// before it.
    starts: bool,
}

/// The faces a layout draws in, parsed, as they are taken: the font's own first.
struct Faces<'f> {
    laid: Vec<LaidFace>,
    parsed: Vec<Face<'f>>,
    /// The font's own face as the shaper reads it and what shaping it needs, when its file is only
    /// lent for the layout (not kept by its entry).
    lent: Option<(harfrust::FontRef<'f>, harfrust::ShaperData)>,
}

impl Faces<'static> {
    fn new(font: &Font) -> Option<Faces<'static>> {
        let face = font.face.face()?;
        Some(Faces { laid: vec![LaidFace { entry: font.face, slant: font.slant }], parsed: vec![face], lent: None })
    }
}

impl<'f> Faces<'f> {
    /// The font's own face read from `bytes`, its file lent (its entry doesn't keep it).
    fn lent(font: &Font, bytes: &'f [u8]) -> Option<Faces<'f>> {
        let face = Face::parse(bytes, font.face.index).ok()?;
        let shaper = harfrust::FontRef::from_index(bytes, font.face.index).ok()?;
        let data = harfrust::ShaperData::new(&shaper);
        Some(Faces {
            laid: vec![LaidFace { entry: font.face, slant: font.slant }],
            parsed: vec![face],
            lent: Some((shaper, data)),
        })
    }

    /// Shapes characters `run` of `text` (paragraph `para`) in face `i` (see [`shape::shape`]).
    fn shape(
        &self,
        i: u16,
        text: &str,
        at: (&Range<usize>, &Range<usize>),
        rtl: bool,
        script: RunScript,
        spaced: bool,
    ) -> Vec<shape::Shaped> {
        if let (0, Some((font, data))) = (i, &self.lent) {
            return shape::shape_with((font, data), text, at, rtl, script, spaced);
        }
        match self.laid.get(usize::from(i)) {
            Some(laid) => shape::shape(laid.entry, text, at, rtl, script, spaced),
            None => Vec::new(),
        }
    }

    /// The place of face `entry` among them, taken in now if it isn't (none if it can't be read).
    fn place(&mut self, entry: &'static FaceEntry, slant: f32) -> Option<u16> {
        if let Some(i) = self.laid.iter().position(|l| std::ptr::eq(l.entry, entry)) {
            return u16::try_from(i).ok();
        }
        let i = u16::try_from(self.laid.len()).ok().filter(|&i| i < NO_FACE)?;
        self.parsed.push(entry.face()?);
        self.laid.push(LaidFace { entry, slant });
        Some(i)
    }

    fn get(&self, i: u16) -> Option<&Face<'f>> {
        self.parsed.get(usize::from(i))
    }

    /// Whether face `i` has a glyph for `c`.
    fn has(&self, i: u16, c: char) -> bool {
        self.get(i).and_then(|f| f.glyph_index(c)).is_some_and(|g| g.0 != 0)
    }
}

/// The face that draws character `c` (after characters drawn in face `prev`): the font's own;
/// else the fallback face the characters before it took, where it has it (a run the font lacks
/// stays in one face); else the fallback's; else the font's own (a tab, which takes a space's
/// room, or the font's missing glyph), or none for another invisible character.
fn face_for(c: char, prev: Option<u16>, font: &Font, faces: &mut Faces<'_>) -> u16 {
    if faces.has(0, c) {
        return 0;
    }
    if let Some(p) = prev.filter(|&p| p != 0 && p != NO_FACE)
        && faces.has(p, c)
    {
        return p;
    }
    if let Some(entry) = fonts::fallback_face(c, font.weight, font.italic) {
        let slant = if font.italic && !entry.italic { fonts::STAND_IN_SLANT } else { 0.0 };
        if let Some(i) = faces.place(entry, slant)
            && faces.has(i, c)
        {
            return i;
        }
    }
    if c != '\t' && is_invisible(c) {
        return NO_FACE;
    }
    0
}

/// The face with colour glyphs that draws emoji `c`: the font itself if it is one and has it,
/// else the colour fallback.
fn emoji_face(c: char, faces: &mut Faces<'_>) -> Option<u16> {
    if faces.laid.first().is_some_and(|l| l.entry.colour) && faces.has(0, c) {
        return Some(0);
    }
    let i = faces.place(fonts::colour_face(c)?, 0.0)?;
    faces.has(i, c).then_some(i)
}

/// One character of a paragraph: its face, its level by the bidirectional algorithm, its script.
struct Char {
    c: char,
    byte: usize,
    face: u16,
    level: u8,
    script: RunScript,
}

/// The characters of `para` of `text` with their faces: each reader's character in one face (an
/// emoji's in a face with colour glyphs where one has it), a character it lacks in its own; with
/// their levels from `bidi` and their scripts (the shared ones taking their neighbours').
fn characters_of(
    text: &str,
    para: &Range<usize>,
    (font, faces): (&Font, &mut Faces<'_>),
    starts: &[usize],
    levels: &[unicode_bidi::Level],
) -> Vec<Char> {
    let chars: Vec<(usize, char)> = text.get(para.clone()).unwrap_or_default().char_indices().collect();
    let mut out: Vec<Char> = Vec::with_capacity(chars.len());
    let mut prev: Option<u16> = None;
    let mut i = 0;
    while i < chars.len() {
        // one reader's character: up to the next start
        let mut j = i + 1;
        while let Some(&(b, _)) = chars.get(j) {
            if starts.binary_search(&(para.start + b)).is_ok() {
                break;
            }
            j += 1;
        }
        let group: Vec<char> = chars.get(i..j).unwrap_or_default().iter().map(|&(_, c)| c).collect();
        let Some(&base) = group.first() else { break };
        let emoji = if shape::wants_emoji(&group) { emoji_face(base, faces) } else { None };
        let mut face = emoji.unwrap_or_else(|| face_for(base, prev, font, faces));
        if face == NO_FACE {
            face = prev.unwrap_or(0);
        }
        for (k, &(b, c)) in chars.get(i..j).unwrap_or_default().iter().enumerate() {
            let own = if k == 0 || faces.has(face, c) || is_invisible(c) {
                face
            } else {
                match face_for(c, Some(face), font, faces) {
                    NO_FACE => face,
                    f => f,
                }
            };
            let byte = para.start + b;
            let level = levels.get(byte).map_or(0, |l| l.number());
            out.push(Char { c, byte, face: own, level, script: shape::script_of(c) });
        }
        prev = Some(face);
        i = j;
    }
    // shared characters (digits, spaces, marks) take the script before them, else the one after
    let mut last = None;
    for ch in &mut out {
        if shape::is_real(ch.script) {
            last = Some(ch.script);
        } else if let Some(s) = last {
            ch.script = s;
        }
    }
    let mut next = None;
    for ch in out.iter_mut().rev() {
        if shape::is_real(ch.script) {
            next = Some(ch.script);
        } else if let Some(s) = next {
            ch.script = s;
        }
    }
    out
}

/// A glyph of a run as shaped, in pixels.
#[derive(Clone, Copy, Debug)]
struct RunGlyph {
    id: u16,
    byte: usize,
    end: usize,
    /// Its own advance, and the kerning on it (left to right runs; in the advance right to left).
    own: f32,
    kern: f32,
    dx: f32,
    dy: f32,
    /// It is its cluster's rightmost glyph, and the cluster takes room (it takes the spacing).
    spaced: bool,
}

/// Characters of one face, level and script shaped as one, their glyphs left to right.
struct Run {
    from: usize,
    to: usize,
    face: u16,
    rtl: bool,
    glyphs: Vec<RunGlyph>,
}

/// Shapes the characters `chars` (of `text`, paragraph `para`) in runs of one face, level and
/// script, at `size`.
fn shape_runs(text: &str, para: &Range<usize>, chars: &[Char], faces: &Faces<'_>, size: f32, spaced: bool) -> Vec<Run> {
    let mut runs = Vec::new();
    let mut i = 0;
    while let Some(first) = chars.get(i) {
        let mut j = i + 1;
        while chars.get(j).is_some_and(|c| c.face == first.face && c.level == first.level && c.script == first.script) {
            j += 1;
        }
        let to = chars.get(j).map_or(para.end, |c| c.byte);
        let rtl = first.level % 2 == 1;
        let mut run = Run { from: first.byte, to, face: first.face, rtl, glyphs: Vec::new() };
        if let Some(face) = faces.get(first.face) {
            let scale = size / f32::from(face.units_per_em().max(1));
            let shaped = faces.shape(first.face, text, (para, &(run.from..run.to)), rtl, first.script, spaced);
            let mut clusters: Vec<usize> = shaped.iter().map(|g| g.cluster).collect();
            clusters.sort_unstable();
            clusters.dedup();
            let end_of = |c: usize| {
                let k = clusters.partition_point(|&x| x <= c);
                clusters.get(k).copied().unwrap_or(to)
            };
            let mut room: std::collections::HashMap<usize, i64> = std::collections::HashMap::new();
            for g in &shaped {
                *room.entry(g.cluster).or_default() += i64::from(g.advance);
            }
            for (k, g) in shaped.iter().enumerate() {
                let (own, kern) = if g.advance == 0 {
                    (0, 0)
                } else if rtl {
                    (g.advance, 0)
                } else {
                    let own = face.glyph_hor_advance(GlyphId(g.id)).map_or(0, i32::from);
                    (own, g.advance - own)
                };
                let rightmost = shaped.get(k + 1).is_none_or(|n| n.cluster != g.cluster);
                run.glyphs.push(RunGlyph {
                    id: g.id,
                    byte: g.cluster,
                    end: end_of(g.cluster),
                    own: own as f32 * scale,
                    kern: kern as f32 * scale,
                    dx: g.dx as f32 * scale,
                    dy: g.dy as f32 * scale,
                    spaced: rightmost && room.get(&g.cluster).is_some_and(|&r| r != 0),
                });
            }
        }
        runs.push(run);
        i = j;
    }
    runs
}

/// What each character of `chars` adds to its line's width (`tracking`: the letter spacing),
/// from the runs it was shaped in, and whether a line may break before it (`starts`: where the
/// reader's characters start).
fn pieces(chars: &[Char], runs: &[Run], tracking: f32, starts: &[usize]) -> Vec<Piece> {
    let mut out: Vec<Piece> =
        chars.iter().map(|c| Piece { c: c.c, byte: c.byte, advance: 0.0, kern: 0.0, starts: false }).collect();
    for run in runs {
        // each cluster's glyphs in reading order: their advances on its first character
        let mut sums: Vec<(usize, f32, f32, bool)> = Vec::new();
        for g in &run.glyphs {
            // a cluster's glyphs come together
            match sums.last_mut().filter(|s| s.0 == g.byte) {
                Some(s) => {
                    s.1 += g.own;
                    s.2 += g.kern;
                    s.3 |= g.spaced;
                }
                None => sums.push((g.byte, g.own, g.kern, g.spaced)),
            }
        }
        for (byte, own, kern, spaced) in sums {
            let Ok(k) = out.binary_search_by_key(&byte, |p| p.byte) else { continue };
            if let Some(p) = out.get_mut(k) {
                p.advance = if spaced { own + tracking } else { own };
                p.kern = kern;
                p.starts = true;
            }
        }
    }
    for p in &mut out {
        p.starts = p.starts && starts.binary_search(&p.byte).is_ok();
    }
    out
}

/// Where the lines of a paragraph of `glyphs` end (indices past each line's last glyph): at the
/// last break that fits `wrap` (spaces at a line's end hanging past it), else between the last
/// characters that fit, one at least.
fn breaks(glyphs: &[Piece], wrap: f32) -> Vec<usize> {
    let n = glyphs.len();
    let mut ends = Vec::new();
    let mut start = 0;
    while start < n {
        let mut width = 0.0;
        // the width without the spaces hanging at its end, for each place it could end
        let mut fit_word = None;
        let mut fit_char = None;
        let mut hanging = 0.0;
        for i in start..n {
            let Some(g) = glyphs.get(i) else { break };
            width += g.advance;
            hanging = if hangs(g.c) { hanging + g.advance } else { 0.0 };
            let shown = width - hanging;
            let next_starts = glyphs.get(i + 1).is_none_or(|n| n.starts);
            if shown > wrap && !hangs(g.c) {
                break;
            }
            if next_starts {
                fit_char = Some(i + 1);
                let word_end = breaks_after(g.c) && !glyphs.get(i + 1).is_some_and(|n| hangs(n.c));
                if word_end || i + 1 == n {
                    fit_word = Some(i + 1);
                }
            }
            width += g.kern;
        }
        let end = fit_word
            .or(fit_char)
            .unwrap_or_else(|| {
                // not even one character fits: it goes alone
                (start + 1..=n).find(|&j| glyphs.get(j).is_none_or(|g| g.starts)).unwrap_or(n)
            })
            .max(start + 1);
        ends.push(end);
        start = end;
    }
    ends
}

/// The runs of one line in the order they are seen, each a range of its bytes and whether it reads
/// right to left: the levels of `bidi` with the line's trailing spaces (and those before a tab)
/// set back to the paragraph's (`base`), runs of higher levels turned round from the highest down.
fn seen_runs(bidi: &BidiInfo, text: &str, line: &Range<usize>, base: u8) -> Vec<(Range<usize>, bool)> {
    let mut chars: Vec<(usize, u8)> = Vec::new();
    for (i, _) in text.get(line.clone()).unwrap_or_default().char_indices() {
        let b = line.start + i;
        chars.push((b, bidi.levels.get(b).map_or(base, |l| l.number())));
    }
    // spaces at the end of the line, or before a tab, read the paragraph's way
    let class = |b: usize| bidi.original_classes.get(b).copied().unwrap_or(BidiClass::L);
    let blank = |c: BidiClass| {
        use BidiClass::*;
        matches!(c, WS | FSI | LRI | RLI | PDI | BN | LRE | RLE | LRO | RLO | PDF)
    };
    let mut trailing = true;
    for (b, level) in chars.iter_mut().rev() {
        let c = class(*b);
        if c == BidiClass::S || c == BidiClass::B {
            *level = base;
            trailing = true;
        } else if trailing && blank(c) {
            *level = base;
        } else {
            trailing = false;
        }
    }
    // runs of one level, turned round from the highest level down to the lowest odd one
    let mut runs: Vec<(Range<usize>, u8)> = Vec::new();
    for (k, &(b, level)) in chars.iter().enumerate() {
        let end = chars.get(k + 1).map_or(line.end, |&(n, _)| n);
        match runs.last_mut() {
            Some((r, l)) if *l == level => r.end = end,
            _ => runs.push((b..end, level)),
        }
    }
    let highest = runs.iter().map(|r| r.1).max().unwrap_or(0);
    let lowest_odd = runs.iter().map(|r| r.1).filter(|l| l % 2 == 1).min().unwrap_or(highest + 1);
    let mut level = highest;
    while level >= lowest_odd && level > 0 {
        let mut k = 0;
        while k < runs.len() {
            if runs.get(k).is_some_and(|r| r.1 >= level) {
                let mut e = k;
                while runs.get(e).is_some_and(|r| r.1 >= level) {
                    e += 1;
                }
                if let Some(seq) = runs.get_mut(k..e) {
                    seq.reverse();
                }
                k = e;
            } else {
                k += 1;
            }
        }
        level -= 1;
    }
    runs.into_iter().map(|(r, l)| (r, l % 2 == 1)).collect()
}

/// Lays `text` out with `font` and `setting`.
pub fn lay_out(text: &str, font: &Font, setting: &Setting) -> TextLayout {
    lay_out_in(text, font, setting, Faces::new(font))
}

/// Lays `text` out with `font` and `setting`, drawn in `faces` (the font's own first; none: its
/// file can't be read).
fn lay_out_in(text: &str, font: &Font, setting: &Setting, mut faces: Option<Faces<'_>>) -> TextLayout {
    let size = if setting.size.is_finite() { setting.size.clamp(SMALLEST_SIZE, 1.0e5) } else { 100.0 };
    let tracking = if setting.letter_spacing.abs() >= 0.001 { setting.letter_spacing * size } else { 0.0 };
    let tracking = if tracking.is_finite() { tracking } else { 0.0 };
    let line_height = font.line_height() * size;
    let spacing = if setting.line_spacing.is_finite() { setting.line_spacing } else { 1.0 };
    let line_advance = line_height * spacing;
    let wrap = setting.wrap.filter(|w| w.is_finite()).map(|w| w.max(0.0));
    let text = match text.char_indices().nth(MOST_CHARACTERS) {
        Some((cut, _)) => text.get(..cut).unwrap_or(text),
        None => text,
    };
    let starts = characters(text);
    let bidi = BidiInfo::new(text, None);
    // paragraphs: the runs between hard breaks (a CR LF one break), each but the last ending in one
    let mut paragraphs: Vec<(usize, usize, bool)> = Vec::new();
    let mut from = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if is_hard_break(c) {
            paragraphs.push((from, i, true));
            let mut next = i + c.len_utf8();
            if c == '\r' && chars.peek().is_some_and(|&(_, n)| n == '\n') {
                chars.next();
                next += 1;
            }
            from = next;
        }
    }
    paragraphs.push((from, text.len(), false));
    let mut lines = Vec::new();
    for (start, end, hard) in paragraphs {
        let para = start..end;
        // the paragraph's way: its first strong letter's (as the algorithm's paragraph holding it)
        let base = bidi
            .paragraphs
            .iter()
            .find(|p| p.range.start <= start && start < p.range.end.max(p.range.start + 1))
            .map_or(0, |p| p.level.number());
        let (pieces, runs) = match faces.as_mut() {
            Some(faces) => {
                let chars = characters_of(text, &para, (font, faces), &starts, &bidi.levels);
                let runs = shape_runs(text, &para, &chars, faces, size, tracking != 0.0);
                (pieces(&chars, &runs, tracking, &starts), runs)
            }
            None => (Vec::new(), Vec::new()),
        };
        let mixed = base % 2 == 1 || runs.iter().any(|r| r.rtl);
        let ends = match wrap {
            Some(w) if !pieces.is_empty() => breaks(&pieces, w),
            _ => vec![pieces.len()],
        };
        let mut first = 0;
        let last = ends.len().saturating_sub(1);
        for (k, &stop) in ends.iter().enumerate() {
            let line_start = pieces.get(first).map_or(start, |p| p.byte);
            let line_end = pieces.get(stop).map_or(end, |p| p.byte);
            let range = line_start..line_end;
            // the line's runs as seen, each run's glyphs within them
            let seen: Vec<(Range<usize>, bool)> = if mixed && !range.is_empty() {
                seen_runs(&bidi, text, &range, base)
            } else {
                vec![(range.clone(), false)]
            };
            let mut placed: Vec<(RunGlyph, u16, bool)> = Vec::new();
            for (r, rtl) in &seen {
                let mut over: Vec<&Run> = runs.iter().filter(|run| run.from < r.end && r.start < run.to).collect();
                if *rtl {
                    over.reverse();
                }
                for run in over {
                    let mut glyphs: Vec<RunGlyph> =
                        run.glyphs.iter().filter(|g| r.contains(&g.byte)).copied().collect();
                    if run.rtl != *rtl {
                        glyphs.reverse();
                    }
                    placed.extend(glyphs.into_iter().map(|g| (g, run.face, *rtl)));
                }
            }
            // the kerning toward a character on the next line doesn't count
            let last_cluster = placed.iter().map(|(g, _, _)| g.byte).max();
            let mut x = 0.0;
            let glyphs: Vec<Glyph> = placed
                .iter()
                .map(|&(g, face, rtl)| {
                    let own = if g.spaced { g.own + tracking } else { g.own };
                    let advance = own + if Some(g.byte) != last_cluster { g.kern } else { 0.0 };
                    let glyph = Glyph { id: g.id, face, x, advance, byte: g.byte, end: g.end, dx: g.dx, dy: g.dy, rtl };
                    x += advance;
                    glyph
                })
                .collect();
            lines.push(Line {
                start: line_start,
                end: line_end,
                glyphs,
                width: x,
                x: 0.0,
                top: 0.0,
                baseline: 0.0,
                hard_break: hard && k == last,
                rtl: base % 2 == 1,
            });
            first = stop;
        }
    }
    let widest = lines.iter().map(|l| l.width).fold(0.0f32, f32::max);
    let width = wrap.unwrap_or(widest);
    let f = setting.align.factor();
    let ascent = font.ascent * size;
    let n = lines.len();
    for (i, l) in lines.iter_mut().enumerate() {
        let c = if (tracking > 0.0 && l.hard_break) || tracking < 0.0 { tracking } else { 0.0 };
        l.x = (width - l.width + c) * f;
        l.top = i as f32 * line_advance;
        l.baseline = ascent + l.top;
    }
    // the last line, empty, for a caret after a final hard break: at the alignment's edge
    if let Some(l) = lines.last_mut().filter(|l| l.glyphs.is_empty() && !l.hard_break) {
        l.x = width * f;
    }
    let height = n.saturating_sub(1) as f32 * line_advance + line_height;
    let pad = if setting.stroke > 0.0 && setting.stroke.is_finite() { setting.stroke / 2.0 } else { 0.0 };
    let faces = faces.map(|f| f.laid).unwrap_or_default();
    TextLayout { lines, width, height, line_height, line_advance, widest, pad, size, faces, starts }
}

/// Collects a glyph's outline as closed subpaths, placed at `origin` (its baseline's start),
/// `scale` pixels a font unit, slanted by `slant` (y down).
struct Outline {
    origin: Vec2,
    scale: f32,
    slant: f32,
    subpaths: Vec<Subpath>,
    run: Vec<PathPoint>,
    at: Vec2,
}

impl Outline {
    fn place(&self, x: f32, y: f32) -> Vec2 {
        Vec2::new(self.origin.x + (x + self.slant * y) * self.scale, self.origin.y - y * self.scale)
    }

    fn close_run(&mut self) {
        let mut points = std::mem::take(&mut self.run);
        if points.len() > 1 {
            // a run ending where it began: the end's handle goes to the start
            if let (Some(first), Some(last)) = (points.first().copied(), points.last().copied())
                && first.at.distance(last.at) < 1e-4
            {
                points.pop();
                if let Some(f) = points.first_mut() {
                    f.inward = last.inward;
                }
            }
        }
        if points.len() >= 2 {
            self.subpaths.push(Subpath { points, closed: true });
        }
    }
}

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close_run();
        self.at = self.place(x, y);
        self.run.push(PathPoint { at: self.at, inward: None, outward: None });
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.at = self.place(x, y);
        self.run.push(PathPoint { at: self.at, inward: None, outward: None });
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        // a quadratic curve as the cubic drawing the same
        let (q, end) = (self.place(x1, y1), self.place(x, y));
        let c1 = self.at + (q - self.at) * (2.0 / 3.0);
        let c2 = end + (q - end) * (2.0 / 3.0);
        if let Some(p) = self.run.last_mut() {
            p.outward = Some(c1);
        }
        self.run.push(PathPoint { at: end, inward: Some(c2), outward: None });
        self.at = end;
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (c1, c2, end) = (self.place(x1, y1), self.place(x2, y2), self.place(x, y));
        if let Some(p) = self.run.last_mut() {
            p.outward = Some(c1);
        }
        self.run.push(PathPoint { at: end, inward: Some(c2), outward: None });
        self.at = end;
    }

    fn close(&mut self) {
        self.close_run();
    }
}

/// A glyph's outline placed in the box: its pen at `origin` on the baseline, `scale` pixels a font
/// unit, slanted by `slant`; none for a glyph without one.
fn glyph_outline(face: &Face, id: u16, origin: Vec2, scale: f32, slant: f32) -> Option<Vec<Subpath>> {
    let mut o = Outline { origin, scale, slant, subpaths: Vec::new(), run: Vec::new(), at: origin };
    face.outline_glyph(GlyphId(id), &mut o)?;
    o.close_run();
    (!o.subpaths.is_empty()).then_some(o.subpaths)
}

/// Where glyph `g` of `line` is drawn from: its pen moved by its offsets, on the baseline.
fn glyph_origin(line: &Line, g: &Glyph) -> Vec2 {
    Vec2::new(line.x + g.x + g.dx, line.baseline - g.dy)
}

/// Each glyph's outline of a laid-out text, placed in the box, in order (in the face it was laid
/// out in).
pub fn outlines(layout: &TextLayout) -> Vec<Vec<Subpath>> {
    let parsed: Vec<Option<Face<'static>>> = layout.faces.iter().map(|f| f.entry.face()).collect();
    let mut out = Vec::new();
    for line in &layout.lines {
        for g in &line.glyphs {
            let at = usize::from(g.face);
            let (Some(Some(face)), Some(laid)) = (parsed.get(at), layout.faces.get(at)) else { continue };
            let scale = layout.size / f32::from(face.units_per_em().max(1));
            out.extend(glyph_outline(face, g.id, glyph_origin(line, g), scale, laid.slant));
        }
    }
    out
}

/// Whether a colour shows (its alpha above nothing in eight bits).
pub fn shows(c: Rgba) -> bool {
    (c.a.clamp(0.0, 1.0) * 255.0).round() > 0.0
}

/// Draws a laid-out text into `target`: each glyph filled with `fill` (none when it is clear) and
/// then stroked with `stroke` along its outline, `layout.pad` × 2 wide, centred on it. A glyph in
/// colours of its own (an emoji) is drawn in them at the fill's opacity, without a stroke. Drawn
/// whole, past the target's canvas too: a box wider or taller than the page, or a stroke out of its
/// box, shows wherever the layer's transform puts it. The target's reach grows to hold the text
/// within its caps (see [`Raster::reach_over`]).
pub fn draw(target: &mut Raster, layout: &TextLayout, fill: Rgba, stroke: Rgba) {
    if layout.lines.iter().all(|l| l.glyphs.is_empty()) {
        return;
    }
    // (glyphs may stick out of their box: a slant, a tall accent)
    let out = layout.size.max(0.0).ceil() as i32;
    let b = layout.bounds();
    target.reach_over(IRect::new(b.x0 - out, b.y0 - out, b.x1 + out, b.y1 + out));
    let clip = target.reach();
    draw_in(target, layout, (fill, stroke), Affine::IDENTITY, &parsed_faces(layout), clip);
}

/// The layout's faces parsed, in its order.
fn parsed_faces(layout: &TextLayout) -> Vec<Option<Face<'static>>> {
    layout.faces.iter().map(|f| f.entry.face()).collect()
}

/// As [`draw`], the text moved, turned or scaled by `m` on its way into `target` (its stroke's
/// width scaled with it), within the target's canvas.
pub fn draw_mapped(target: &mut Raster, layout: &TextLayout, colours: (Rgba, Rgba), m: Affine) {
    let clip = target.bounds();
    draw_in(target, layout, colours, m, &parsed_faces(layout), clip);
}

/// As [`draw_mapped`], the layout's faces given parsed (in its order), within `clip`.
fn draw_in(
    target: &mut Raster,
    layout: &TextLayout,
    (fill, stroke): (Rgba, Rgba),
    m: Affine,
    parsed: &[Option<Face<'_>>],
    clip: IRect,
) {
    let width = layout.pad * 2.0 * m.scale_factor();
    let stroked = width > 0.0 && shows(stroke);
    let identity = m == Affine::IDENTITY;
    for line in &layout.lines {
        for g in &line.glyphs {
            let at = usize::from(g.face);
            let (Some(Some(face)), Some(laid)) = (parsed.get(at), layout.faces.get(at)) else { continue };
            let scale = layout.size / f32::from(face.units_per_em().max(1));
            let origin = glyph_origin(line, g);
            if laid.entry.colour && colour::colour_kind(face, GlyphId(g.id)).is_some() {
                if shows(fill) {
                    let place = Affine { a: scale, b: 0.0, c: laid.slant * scale, d: -scale, e: origin.x, f: origin.y };
                    let ppem = layout.size * m.scale_factor();
                    colour::draw(target, face, GlyphId(g.id), (place.then(m), ppem), fill, clip);
                }
                continue;
            }
            let Some(subpaths) = glyph_outline(face, g.id, origin, scale, laid.slant) else { continue };
            let subpaths: Vec<Subpath> =
                if identity { subpaths } else { subpaths.iter().map(|p| p.mapped(m)).collect() };
            if shows(fill) {
                let cov = coverage(&flatten_all(&subpaths, FLATNESS), FillRule::NonZero, clip);
                lay(target, &cov, fill, Lay::Over);
            }
            if stroked {
                let shape = VectorShape {
                    subpaths,
                    stroke: Paint::Colour(stroke),
                    stroke_width: width,
                    align: StrokeAlign::Center,
                    ..VectorShape::default()
                };
                let cov = coverage(&shape.stroke_outlines(), FillRule::NonZero, clip);
                lay(target, &cov, stroke, Lay::Over);
            }
        }
    }
}

/// A name drawn in white on one line in face `entry` at `size` pixels, laid out as a text layer
/// lays its lines out (shaped, in the order the bidirectional algorithm gives, the characters it
/// lacks in the faces the fallback gives; as a list shows each typeface's name in its own): the
/// picture (premultiplied RGBA, row by row) as wide as the line and as tall as the face's ascent
/// and descent. Reads the face's file without keeping it.
pub fn draw_name(entry: &'static FaceEntry, text: &str, size: f32) -> Option<(u32, u32, Vec<u8>)> {
    let size = if size.is_finite() { size.clamp(1.0, 512.0) } else { return None };
    entry.with_bytes(|bytes| name_picture(entry, bytes, text, size)).flatten()
}

fn name_picture(entry: &'static FaceEntry, bytes: &[u8], text: &str, size: f32) -> Option<(u32, u32, Vec<u8>)> {
    let face = Face::parse(bytes, entry.index).ok()?;
    let em = f32::from(face.units_per_em().max(1));
    let (ascent, descent) = (f32::from(face.ascender()) / em, -f32::from(face.descender()) / em);
    let (ascent, descent) = if ascent + descent > 0.5 { (ascent, descent) } else { (0.8, 0.2) };
    let font = Font {
        face: entry,
        weight: entry.weight,
        italic: entry.italic,
        slant: 0.0,
        ascent,
        descent,
        leading: 0.0,
        system: None,
        stand_in: false,
    };
    // one line: the name's first 200 characters, a break in it a space
    let name: String = text.chars().take(200).map(|c| if is_hard_break(c) { ' ' } else { c }).collect();
    let setting =
        Setting { size, letter_spacing: 0.0, line_spacing: 1.0, wrap: None, align: TextAlign::Left, stroke: 0.0 };
    let laid = lay_out_in(&name, &font, &setting, Some(Faces::lent(&font, bytes)?));
    let width = laid.widest.ceil().clamp(1.0, 4096.0) as u32;
    let height = ((ascent + descent) * size).ceil().clamp(1.0, 2048.0) as u32;
    let mut r = Raster::new(width, height);
    let parsed: Vec<Option<Face<'_>>> =
        laid.faces.iter().enumerate().map(|(i, f)| if i == 0 { Some(face.clone()) } else { f.entry.face() }).collect();
    let clip = r.bounds();
    draw_in(&mut r, &laid, (Rgba::WHITE, Rgba::TRANSPARENT), Affine::IDENTITY, &parsed, clip);
    Some((width, height, r.read_rect(IRect::from_size(width, height))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::fonts::resolve;

    fn setting(size: f32) -> Setting {
        Setting { size, letter_spacing: 0.0, line_spacing: 1.0, wrap: None, align: TextAlign::Left, stroke: 0.0 }
    }

    fn line_texts<'a>(text: &'a str, l: &TextLayout) -> Vec<&'a str> {
        l.lines.iter().map(|line| text.get(line.start..line.end).unwrap()).collect()
    }

    #[test]
    fn characters_are_counted_as_a_reader_counts_them() {
        assert_eq!(characters("abc").len(), 3);
        // an e with a mark, a flag of two codes, CR LF, a family joined by ZWJs
        assert_eq!(characters("e\u{301}x").len(), 2);
        assert_eq!(characters("\u{1F1E9}\u{1F1EA}\u{1F1EB}\u{1F1F7}").len(), 2);
        assert_eq!(characters("a\r\nb").len(), 3);
        assert_eq!(characters("\u{1F468}\u{200D}\u{1F469}").len(), 1);
        assert_eq!(characters("").len(), 0);
    }

    #[test]
    fn a_trim_keeps_the_first_part_of_the_characters() {
        assert_eq!(trimmed("Hello", 1.0), "Hello");
        assert_eq!(trimmed("Hello", 0.5), "He");
        assert_eq!(trimmed("Hello", 0.0), "");
        assert_eq!(trimmed("Hello", 0.99), "Hell");
        // marks stay with their letter; the line's end counts as one
        assert_eq!(trimmed("e\u{301}e\u{301}", 0.5), "e\u{301}");
        assert_eq!(trimmed("ab\ncd", 0.6), "ab\n");
    }

    #[test]
    fn one_line_is_a_font_line_high_and_as_wide_as_its_glyphs() {
        let font = resolve("System Font Regular").unwrap();
        let l = lay_out("HHHH", &font, &setting(100.0));
        assert_eq!(l.lines.len(), 1);
        assert!((l.height - 119.33).abs() < 0.01, "{}", l.height);
        assert!((l.lines[0].baseline - font.ascent * 100.0).abs() < 1e-3);
        assert!(l.width > 200.0 && l.width < 400.0, "{}", l.width);
        assert_eq!(l.width, l.lines[0].width);
        assert_eq!(l.bounds(), IRect::new(0, 0, l.width.ceil() as i32, 120));
        // the stroke grows the box on every side by half its width
        let stroked = lay_out("HHHH", &font, &Setting { stroke: 10.0, ..setting(100.0) });
        assert_eq!(stroked.bounds(), IRect::new(-5, -5, (l.width + 5.0).ceil() as i32, 125));
        // an empty text: one line, no width
        let empty = lay_out("", &font, &setting(100.0));
        assert_eq!((empty.lines.len(), empty.width), (1, 0.0));
        assert!((empty.height - 119.33).abs() < 0.01);
        assert!(empty.bounds().is_empty());
    }

    #[test]
    fn hard_breaks_end_lines_and_spacing_steps_them_down() {
        let font = resolve("Inter-Regular").unwrap();
        let text = "One\nTwo\r\nThree\n";
        let l = lay_out(text, &font, &Setting { line_spacing: 1.5, ..setting(50.0) });
        assert_eq!(line_texts(text, &l), ["One", "Two", "Three", ""]);
        assert_eq!(l.lines.iter().map(|l| l.hard_break).collect::<Vec<_>>(), [true, true, true, false]);
        let h = font.line_height() * 50.0;
        assert!((l.line_height - h).abs() < 1e-4);
        assert!((l.lines[2].top - 2.0 * 1.5 * h).abs() < 1e-3);
        // the last line keeps its own height: three steps and one line
        assert!((l.height - (3.0 * 1.5 * h + h)).abs() < 1e-3);
        // at no spacing the lines lie over each other
        let flat = lay_out(text, &font, &Setting { line_spacing: 0.0, ..setting(50.0) });
        assert!((flat.height - h).abs() < 1e-4);
    }

    #[test]
    fn lines_wrap_at_words_and_long_words_between_characters() {
        let font = resolve("Inter-Regular").unwrap();
        let one = lay_out("Sunny", &font, &setting(40.0)).width;
        let text = "Sunny side up";
        let l = lay_out(text, &font, &Setting { wrap: Some(one * 1.4), ..setting(40.0) });
        assert_eq!(line_texts(text, &l), ["Sunny ", "side up"]);
        assert_eq!(l.width, one * 1.4, "the box is the width set");
        assert!(!l.lines[0].hard_break);
        // a word wider than the box breaks between its letters
        let narrow = lay_out("Sunny", &font, &Setting { wrap: Some(one * 0.6), ..setting(40.0) });
        assert!(narrow.lines.len() >= 2);
        assert_eq!(narrow.lines.iter().map(|l| l.end - l.start).sum::<usize>(), 5);
        // a box narrower than one letter still takes one a line
        let tiny = lay_out("abc", &font, &Setting { wrap: Some(1.0), ..setting(40.0) });
        assert_eq!(tiny.lines.len(), 3);
        // without a width set, only hard breaks end lines
        assert_eq!(lay_out(text, &font, &setting(40.0)).lines.len(), 1);
    }

    #[test]
    fn lines_sit_left_centred_or_right_in_the_box() {
        let font = resolve("Inter-Regular").unwrap();
        let text = "Wide line\nab";
        let left = lay_out(text, &font, &setting(30.0));
        let (wide, short) = (left.lines[0].width, left.lines[1].width);
        assert_eq!(left.width, wide);
        assert_eq!(left.lines[1].x, 0.0);
        let centre = lay_out(text, &font, &Setting { align: TextAlign::Center, ..setting(30.0) });
        assert!((centre.lines[1].x - (wide - short) / 2.0).abs() < 1e-3);
        let right = lay_out(text, &font, &Setting { align: TextAlign::Right, ..setting(30.0) });
        assert!((right.lines[1].x - (wide - short)).abs() < 1e-3);
        // the caret's empty last line sits at the alignment's edge
        let after = lay_out("ab\n", &font, &Setting { align: TextAlign::Right, ..setting(30.0) });
        assert_eq!(after.lines[1].x, after.width);
    }

    #[test]
    fn letter_spacing_goes_after_each_glyph_and_kerning_between_pairs() {
        let font = resolve("Inter-Regular").unwrap();
        let plain = lay_out("AV", &font, &setting(100.0));
        let spaced = lay_out("AV", &font, &Setting { letter_spacing: 0.5, ..setting(100.0) });
        assert!((spaced.width - plain.width - 100.0).abs() < 1e-3, "50 px after each of two");
        // under a thousandth of an em counts as none
        let tiny = lay_out("AV", &font, &Setting { letter_spacing: 0.0005, ..setting(100.0) });
        assert_eq!(tiny.width, plain.width);
        // A and V pull together: narrower than the two apart
        let a = lay_out("A", &font, &setting(100.0)).width;
        let v = lay_out("V", &font, &setting(100.0)).width;
        assert!(plain.width < a + v - 1.0, "{} vs {}", plain.width, a + v);
        // centred, a spaced line ending in a hard break counts its last spacing out
        let text = "AV\nA";
        let c = lay_out(text, &font, &Setting { letter_spacing: 0.5, align: TextAlign::Center, ..setting(100.0) });
        let expect = (c.width - c.lines[0].width + 50.0) * 0.5;
        assert!((c.lines[0].x - expect).abs() < 1e-3);
    }

    #[test]
    fn glyphs_are_filled_and_stroked_where_they_are_laid() {
        let font = resolve("Inter-Bold").unwrap();
        let l = lay_out("I", &font, &setting(100.0));
        let mut r = Raster::new(120, 140);
        draw(&mut r, &l, Rgba::BLACK, Rgba::TRANSPARENT);
        // the stem's middle is ink; above the cap height and right of the glyph are not
        let (x, y) = ((l.width / 2.0) as u32, (l.lines[0].baseline - 30.0) as u32);
        assert_eq!(r.pixel(x, y), [0, 0, 0, 255]);
        assert_eq!(r.pixel(x, 2), [0, 0, 0, 0]);
        assert_eq!(r.pixel(110, y), [0, 0, 0, 0]);
        // a clear fill with a stroke: hollow, the outline drawn
        let stroked = lay_out("I", &font, &Setting { stroke: 6.0, ..setting(100.0) });
        let mut hollow = Raster::new(120, 140);
        draw(&mut hollow, &stroked, Rgba::TRANSPARENT, Rgba::new(1.0, 0.0, 0.0, 1.0));
        assert_eq!(hollow.pixel(x, y), [0, 0, 0, 0]);
        let edge = (0..120).find(|&px| hollow.pixel(px, y)[0] > 200).unwrap();
        assert!(edge > 0 && (edge as f32) < l.width / 2.0);
        // an italic stand-in leans: its stem's top sits further right than its foot
        let italic = resolve("System Font Bold Italic").unwrap();
        let li = lay_out("I", &italic, &setting(100.0));
        let mut ri = Raster::new(160, 140);
        draw(&mut ri, &li, Rgba::BLACK, Rgba::TRANSPARENT);
        let ink_left = |y: u32| (0..160).find(|&px| ri.pixel(px, y)[3] > 128).unwrap();
        let base = li.lines[0].baseline as u32;
        assert!(ink_left(base - 60) > ink_left(base - 5) + 5);
    }

    #[test]
    fn counters_stay_open_by_the_non_zero_rule() {
        let font = resolve("Inter-Bold").unwrap();
        let l = lay_out("O", &font, &setting(100.0));
        let mut r = Raster::new(120, 140);
        draw(&mut r, &l, Rgba::BLACK, Rgba::TRANSPARENT);
        let (cx, cy) = ((l.width / 2.0) as u32, (l.lines[0].baseline - 36.0) as u32);
        assert_eq!(r.pixel(cx, cy)[3], 0, "the O's middle is clear");
        let ring = (0..cx).any(|x| r.pixel(x, cy)[3] == 255);
        assert!(ring);
    }

    #[test]
    fn carets_stand_on_their_lines_and_taps_find_the_nearest_place() {
        let font = resolve("Inter-Regular").unwrap();
        let text = "ab cd\nef";
        let l = lay_out(text, &font, &setting(40.0));
        // a line's end before a hard break is its own; the end of all on the last line
        assert_eq!((l.caret_line(0), l.caret_line(5), l.caret_line(6), l.caret_line(8)), (0, 0, 1, 1));
        let (x0, top0, h) = l.caret(0).unwrap();
        assert_eq!((x0, top0), (0.0, 0.0));
        assert!((h - l.line_height).abs() < 1e-4);
        let (x5, _, _) = l.caret(5).unwrap();
        assert!((x5 - l.lines[0].width).abs() < 1e-4);
        let (_, top8, _) = l.caret(8).unwrap();
        assert!((top8 - l.line_advance).abs() < 1e-4);
        // a tap at a place finds it back; past a line's end, its end; below everything, the last line
        let (x3, _, _) = l.caret(3).unwrap();
        assert_eq!(l.index_at(Vec2::new(x3 + 1.0, 10.0)), 3);
        assert_eq!(l.index_at(Vec2::new(999.0, 10.0)), 5);
        assert_eq!(l.index_at(Vec2::new(-5.0, 999.0)), 6);
        // a wrapped line's end is the next line's start
        let one = lay_out("ab", &font, &setting(40.0)).width;
        let w = lay_out("ab cd", &font, &Setting { wrap: Some(one * 1.5), ..setting(40.0) });
        assert_eq!(w.lines.len(), 2);
        assert_eq!(w.caret_line(w.lines[0].end), 1);
        assert_ne!(w.index_at(Vec2::new(999.0, 5.0)), w.lines[0].end);
    }

    #[test]
    fn a_selection_is_one_rectangle_a_line() {
        let font = resolve("Inter-Regular").unwrap();
        let text = "ab cd\nef";
        let l = lay_out(text, &font, &setting(40.0));
        assert!(l.selection(2, 2).is_empty());
        let one = l.selection(1, 4);
        assert_eq!(one.len(), 1);
        let (x1, _, _) = l.caret(1).unwrap();
        let (x4, _, _) = l.caret(4).unwrap();
        assert_eq!(one[0], [x1, 0.0, x4, l.line_height]);
        // across the break: the rest of the first line and the start of the second
        let two = l.selection(4, 7);
        assert_eq!(two.len(), 2);
        assert_eq!(two[1][1], l.line_advance);
        assert_eq!(l.selection(7, 4), two, "either way round");
    }
}

#[cfg(test)]
mod bidi_tests;

#[cfg(test)]
mod name_tests {
    use super::*;
    use crate::text::fonts::{BUILT_IN, built_in, register_file, renamed_copy};

    /// The ink in a name picture: its alpha, summed.
    fn ink(px: &[u8]) -> u64 {
        px.as_chunks::<4>().0.iter().map(|p| u64::from(p[3])).sum()
    }

    #[test]
    fn a_name_is_drawn_in_its_own_face_on_one_line() {
        let (regular, bold) = (&built_in()[0], &built_in()[3]);
        let (w, h, px) = draw_name(regular, "Typeface", 20.0).unwrap();
        assert_eq!(px.len(), (w * h * 4) as usize);
        // as tall as the face's ascent and descent at 20 px, as wide as its advances
        let face = regular.with_face(|f| (f.ascender(), f.descender(), f.units_per_em())).unwrap();
        let tall = (f32::from(face.0) - f32::from(face.1)) * 20.0 / f32::from(face.2);
        assert_eq!(h, tall.ceil() as u32);
        assert!((60..120).contains(&w), "{w}");
        // white, premultiplied: every channel its alpha
        assert!(px.as_chunks::<4>().0.iter().all(|p| p[0] == p[3] && p[1] == p[3] && p[2] == p[3]));
        // the bold face draws more ink and wider
        let (wb, _, pb) = draw_name(bold, "Typeface", 20.0).unwrap();
        assert!(ink(&pb) > ink(&px) * 11 / 10 && wb > w);
        // twice the size, twice as tall
        let (_, h2, _) = draw_name(regular, "Typeface", 40.0).unwrap();
        assert!(h2.abs_diff(2 * h) <= 1);
        assert!(draw_name(regular, "x", f32::NAN).is_none());
    }

    #[test]
    fn a_name_in_a_registered_face_leaves_its_file_unread() {
        let dir = std::env::temp_dir().join(format!("tooncraft-names-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("TcName.ttf");
        std::fs::write(&path, renamed_copy(BUILT_IN[3], "Tc Name", "Bold", "TcName-Bold").unwrap()).unwrap();
        let entry = register_file(&path)[0];
        let (_, _, px) = draw_name(entry, "Tc Name", 20.0).unwrap();
        let (_, _, same) = draw_name(&built_in()[3], "Tc Name", 20.0).unwrap();
        assert_eq!(px, same, "drawn by the face it names");
        assert!(!entry.is_loaded());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod fallback_tests {
    use super::*;
    use crate::text::fonts::{BUILT_IN, built_in, register_file, remapped_copy, resolve};

    fn setting(size: f32) -> Setting {
        Setting { size, letter_spacing: 0.0, line_spacing: 1.0, wrap: None, align: TextAlign::Left, stroke: 0.0 }
    }

    /// A face of our own holding only `map` (codes drawn by the glyphs of characters of built-in
    /// face `src`), registered from a file under the system's temporary folder.
    fn register(name: &str, src: &[u8], map: &[(u32, char)]) -> &'static FaceEntry {
        let dir = std::env::temp_dir().join(format!("tooncraft-fallback-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{name}.ttf"));
        std::fs::write(&path, remapped_copy(src, map, (name, "Regular", &format!("{name}-Regular"))).unwrap()).unwrap();
        register_file(&path)[0]
    }

    /// The missing-glyph boxes a layout draws: glyphs that are the font's own missing glyph.
    fn boxes(l: &TextLayout) -> usize {
        l.lines.iter().flat_map(|l| &l.glyphs).filter(|g| g.id == 0 && g.face != NO_FACE).count()
    }

    fn render(l: &TextLayout, w: u32, h: u32) -> Raster {
        let mut r = Raster::new(w, h);
        draw(&mut r, l, Rgba::BLACK, Rgba::TRANSPARENT);
        r
    }

    #[test]
    fn letters_a_font_lacks_are_drawn_in_the_interface_font_with_no_boxes() {
        // a font of Greek letters alone (no Latin, no space), as a Hebrew-only font is
        let greek: Vec<(u32, char)> = ('Α'..='Ω').filter(|c| *c != '\u{03A2}').map(|c| (u32::from(c), c)).collect();
        let entry = register("TcGreekOnly", BUILT_IN[0], &greek);
        let font = resolve("TcGreekOnly-Regular").unwrap();
        assert!(!font.stand_in && std::ptr::eq(font.face, entry));
        assert!(!entry.covers('H'));
        let text = "Hi ΑΩ";
        let l = lay_out(text, &font, &setting(100.0));
        assert_eq!(boxes(&l), 0);
        let faces: Vec<u16> = l.lines[0].glyphs.iter().map(|g| g.face).collect();
        assert_eq!(faces, [1, 1, 1, 0, 0], "H, i and the space from the fallback, the Greek from the font");
        assert_eq!(l.faces.len(), 2);
        assert!(std::ptr::eq(l.faces[0].entry, entry) && std::ptr::eq(l.faces[1].entry, &built_in()[0]));
        // the Latin drawn just as Inter draws it: the same pixels
        let inter = resolve("Inter-Regular").unwrap();
        let ours = render(&lay_out("Hi", &font, &setting(100.0)), 200, 140);
        let theirs = render(&lay_out("Hi", &inter, &setting(100.0)), 200, 140);
        assert!(!ours.is_clear());
        assert_eq!(ours, theirs);
        // before, each of those letters was the font's missing glyph: a box with ink of its own
        let face = entry.face().unwrap();
        assert!(face.glyph_index('H').is_none());
        assert!(face.glyph_hor_advance(GlyphId(0)).unwrap_or(0) > 0);
        // its own width: the fallback's advances at the same size
        let w = lay_out("Hi", &inter, &setting(100.0)).width;
        assert!((lay_out("Hi", &font, &setting(100.0)).width - w).abs() < 1e-3);
        // a bold font's fallback is bold, an italic one's slanted
        let bold = Font { weight: 700, ..font };
        let lb = lay_out("H", &bold, &setting(100.0));
        assert!(std::ptr::eq(lb.faces[1].entry, &built_in()[3]));
        let italic = Font { italic: true, ..font };
        let li = lay_out("H", &italic, &setting(100.0));
        assert!((li.faces[1].slant - fonts::STAND_IN_SLANT).abs() < 1e-6);
    }

    #[test]
    fn a_script_a_font_lacks_comes_from_a_face_that_has_it_and_stays_in_it() {
        // Hebrew letters and a point in a face of their own (drawn by Inter's capitals here)
        let hebrew = [(0x05D0, 'A'), (0x05D1, 'B'), (0x05D2, 'C'), (0x05B4, 'D'), (0x0030, 'E')];
        let entry = register("TcHebrewOnly", BUILT_IN[1], &hebrew);
        let inter = resolve("Inter-Regular").unwrap();
        let text = "a\u{05D0}\u{05B4}\u{05D1}0\u{05D2}";
        let l = lay_out(text, &inter, &setting(80.0));
        assert_eq!(boxes(&l), 0);
        // each character's face (the Hebrew is seen right to left): the digit is the font's own;
        // the point stays with its letter
        let mut faces: Vec<(usize, u16)> = l.lines[0].glyphs.iter().map(|g| (g.byte, g.face)).collect();
        faces.sort_unstable();
        faces.dedup();
        let faces: Vec<u16> = faces.into_iter().map(|(_, f)| f).collect();
        assert_eq!(faces, [0, 1, 1, 0, 1], "a, the letter with its point, the next, 0, the last");
        assert!(std::ptr::eq(l.faces[1].entry, entry));
        // the point is a mark: on its letter, taking no room
        let point: Vec<&Glyph> = l.lines[0].glyphs.iter().filter(|g| g.byte == 1).collect();
        assert_eq!(point.len(), 2);
        assert!(point.iter().any(|g| g.advance == 0.0));
        // drawn: ink for every glyph, none of it a box
        let r = render(&l, 600, 120);
        assert!(r.painted_bounds().width() > 250, "{:?}", r.painted_bounds());
    }

    #[test]
    fn joiners_and_selectors_take_no_room_and_tabs_are_spaces() {
        let inter = resolve("Inter-Regular").unwrap();
        let plain = lay_out("HH", &inter, &setting(50.0));
        let joined = lay_out("H\u{200D}H\u{FE0F}\u{200B}", &inter, &setting(50.0));
        assert_eq!(boxes(&joined), 0);
        assert!((joined.width - plain.width).abs() < 1e-3, "{} vs {}", joined.width, plain.width);
        // (a face may have a glyph of its own for one, as wide as nothing)
        let advances: Vec<f32> = joined.lines[0].glyphs.iter().map(|g| g.advance).collect();
        assert!(advances.len() == 5 && [1, 3, 4].iter().all(|&i| advances[i] == 0.0), "{advances:?}");
        assert_eq!(render(&joined, 120, 70), render(&plain, 120, 70));
        // letter spacing isn't added after what takes no room
        let spaced = lay_out("H\u{200D}H", &inter, &Setting { letter_spacing: 0.5, ..setting(50.0) });
        let spaced_plain = lay_out("HH", &inter, &Setting { letter_spacing: 0.5, ..setting(50.0) });
        assert!((spaced.width - spaced_plain.width).abs() < 1e-3);
        // a tab is as wide as a space, not a box
        let tab = lay_out("a\tb", &inter, &setting(50.0));
        let space = lay_out("a b", &inter, &setting(50.0));
        assert_eq!(boxes(&tab), 0);
        assert!((tab.width - space.width).abs() < 1e-3);
        // a character no face has keeps the font's missing glyph
        let none = lay_out("\u{10FFFD}", &inter, &setting(50.0));
        assert_eq!(boxes(&none), 1);
    }
}
