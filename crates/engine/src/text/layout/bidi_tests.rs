//! Right-to-left and mixed text, shaping and colour glyphs, with faces of our own made from Inter:
//! Hebrew letters drawn by its capitals, Arabic letters with joining rules of their own, emoji in
//! colour layers, a gradient and a picture.

use std::sync::OnceLock;

use super::*;
use crate::text::fonts::{BUILT_IN, register_file, remapped_copy, resolve, with_tables};

fn setting(size: f32) -> Setting {
    Setting { size, letter_spacing: 0.0, line_spacing: 1.0, wrap: None, align: TextAlign::Left, stroke: 0.0 }
}

/// Inter Regular's glyph for `c`.
fn glyph(c: char) -> u16 {
    built_in()[0].face().unwrap().glyph_index(c).unwrap().0
}

fn built_in() -> &'static [FaceEntry] {
    fonts::built_in()
}

fn be16s(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_be_bytes()).collect()
}

/// Registers font file `bytes` as `name` (a file under the system's temporary folder).
fn register(name: &str, bytes: &[u8]) -> &'static FaceEntry {
    let dir = std::env::temp_dir().join(format!("tooncraft-bidi-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.ttf"));
    std::fs::write(&path, bytes).unwrap();
    register_file(&path)[0]
}

/// The Hebrew letters our test face has: kaf to pe, drawn by Inter's k to t.
const HEBREW: [char; 10] = [
    '\u{05DB}', '\u{05DC}', '\u{05DD}', '\u{05DE}', '\u{05DF}', '\u{05E0}', '\u{05E1}', '\u{05E2}', '\u{05E3}',
    '\u{05E4}',
];

/// "TcBidi-Regular": Latin letters, digits, the space and some punctuation as Inter has them, and
/// the Hebrew letters of [`HEBREW`].
fn bidi_font() -> Font {
    static FACE: OnceLock<&'static FaceEntry> = OnceLock::new();
    FACE.get_or_init(|| {
        let mut map: Vec<(u32, char)> =
            ('a'..='z').chain('0'..='9').chain(" ().,!".chars()).map(|c| (u32::from(c), c)).collect();
        map.extend(HEBREW.iter().zip('k'..='t').map(|(&h, c)| (u32::from(h), c)));
        register("TcBidi", &remapped_copy(BUILT_IN[0], &map, ("Tc Bidi", "Regular", "TcBidi-Regular")).unwrap())
    });
    resolve("TcBidi-Regular").unwrap()
}

/// What the glyphs of a one-line layout draw, left to right: each cluster's first character.
fn seen(text: &str, l: &TextLayout) -> String {
    let mut out = String::new();
    let mut last = None;
    for g in &l.lines[0].glyphs {
        if last != Some(g.byte) {
            out.extend(text.get(g.byte..).and_then(|t| t.chars().next()));
        }
        last = Some(g.byte);
    }
    out
}

/// What the bidirectional algorithm itself puts in order for a text of one paragraph.
fn reordered(text: &str) -> String {
    let info = BidiInfo::new(text, None);
    let para = &info.paragraphs[0];
    info.reorder_line(para, 0..text.len()).into_owned()
}

#[test]
fn mixed_lines_are_laid_out_in_the_order_the_algorithm_gives() {
    let font = bidi_font();
    let (alef, bet, gimel, dalet, he) = (HEBREW[0], HEBREW[1], HEBREW[2], HEBREW[3], HEBREW[4]);
    let cases = [
        // a left-to-right paragraph with a Hebrew word
        (format!("abc {alef}{bet}{gimel} def"), false, format!("abc {gimel}{bet}{alef} def")),
        // a right-to-left paragraph (its first strong letter Hebrew) with a Latin word
        (format!("{alef}{bet}{gimel} abc {dalet}{he}"), true, format!("{he}{dalet} abc {gimel}{bet}{alef}")),
        // numbers keep their order inside right-to-left text
        (format!("{alef}{bet} 123 {gimel}{dalet}"), true, format!("{dalet}{gimel} 123 {bet}{alef}")),
        // brackets round Hebrew in Latin text stay with the Latin
        (format!("ab ({alef}{bet}) cd"), false, format!("ab ({bet}{alef}) cd")),
        // no strong letter: left to right
        ("12 (3)".to_owned(), false, "12 (3)".to_owned()),
    ];
    for (text, rtl, expected) in &cases {
        let l = lay_out(text, &font, &setting(40.0));
        assert_eq!(l.lines.len(), 1);
        assert_eq!(l.lines[0].rtl, *rtl, "{text}");
        assert_eq!(&seen(text, &l), expected, "{text}");
        assert_eq!(&seen(text, &l), &reordered(text), "as the algorithm orders {text}");
        // side by side from the left: each glyph where the one before it ends
        let g = &l.lines[0].glyphs;
        assert_eq!(g[0].x, 0.0);
        for w in g.windows(2) {
            assert!((w[1].x - (w[0].x + w[0].advance)).abs() < 1e-4);
        }
        let last = g.last().unwrap();
        assert!((l.lines[0].width - (last.x + last.advance)).abs() < 1e-3);
        // each glyph's direction is its run's
        for gl in g {
            let c = text[gl.byte..].chars().next().unwrap();
            if HEBREW.contains(&c) {
                assert!(gl.rtl, "{c:?} reads right to left");
            } else if c.is_ascii_alphabetic() {
                assert!(!gl.rtl, "{c:?} reads left to right");
            }
        }
    }
    // the Hebrew word's glyphs from the right: its first letter rightmost, at the same places as
    // the word turned round would be drawn in Latin order
    let text = format!("abc {alef}{bet}{gimel}");
    let l = lay_out(&text, &font, &setting(40.0));
    let x_of = |c: char| l.lines[0].glyphs.iter().find(|g| text[g.byte..].starts_with(c)).unwrap().x;
    assert!(x_of(alef) > x_of(bet) && x_of(bet) > x_of(gimel) && x_of(gimel) > x_of('c'));
}

#[test]
fn brackets_are_mirrored_in_right_to_left_runs() {
    let font = bidi_font();
    let (alef, bet, gimel) = (HEBREW[0], HEBREW[1], HEBREW[2]);
    let text = format!("{alef}({bet}){gimel}");
    let l = lay_out(&text, &font, &setting(40.0));
    // seen: gimel, the closing bracket, bet, the opening bracket, alef
    assert_eq!(seen(&text, &l), format!("{gimel}){bet}({alef}"));
    let g = &l.lines[0].glyphs;
    // the closing bracket drawn as an opening one (and the other way round), so they enclose
    assert_eq!((text[g[1].byte..].chars().next(), text[g[3].byte..].chars().next()), (Some(')'), Some('(')));
    assert_eq!((g[1].id, g[3].id), (glyph('('), glyph(')')));
    // left to right, as they are
    let plain = lay_out("a(b)", &font, &setting(40.0));
    assert_eq!((plain.lines[0].glyphs[1].id, plain.lines[0].glyphs[3].id), (glyph('('), glyph(')')));
}

#[test]
fn right_to_left_paragraphs_keep_the_alignment_set() {
    // the alignment is the layer's (Left is left whichever way a paragraph reads)
    let font = bidi_font();
    let text = format!("{}{}\nabcdefgh", HEBREW[0], HEBREW[1]);
    for (align, f) in [(TextAlign::Left, 0.0), (TextAlign::Center, 0.5), (TextAlign::Right, 1.0)] {
        let l = lay_out(&text, &font, &Setting { align, ..setting(40.0) });
        assert!(l.lines[0].rtl && !l.lines[1].rtl);
        assert!((l.lines[0].x - (l.width - l.lines[0].width) * f).abs() < 1e-3, "{align:?}");
    }
    // a right-to-left line's trailing space goes to its left end (it is at the paragraph's end)
    let spaced = format!("{}{} ", HEBREW[0], HEBREW[1]);
    let l = lay_out(&spaced, &font, &setting(40.0));
    assert_eq!(seen(&spaced, &l), format!(" {}{}", HEBREW[1], HEBREW[0]));
}

#[test]
fn carets_and_taps_follow_the_direction_of_each_character() {
    let font = bidi_font();
    let (alef, bet, gimel) = (HEBREW[0], HEBREW[1], HEBREW[2]);
    // "ab " then the Hebrew word (bytes 3, 5, 7), then " cd"
    let text = format!("ab {alef}{bet}{gimel} cd");
    let l = lay_out(&text, &font, &setting(40.0));
    let span = |c: char| {
        let g = l.lines[0].glyphs.iter().find(|g| text[g.byte..].starts_with(c)).unwrap();
        (g.x, g.x + g.advance)
    };
    let x = |at: usize| l.caret(at).unwrap().0;
    // before a Hebrew letter: its right edge; before a Latin one: its left edge
    assert_eq!(x(3), span(alef).1);
    assert_eq!(x(5), span(bet).1);
    assert_eq!(x(7), span(gimel).1);
    assert_eq!(x(9), span(alef).1, "after the word: where it ends on the right");
    assert_eq!(x(0), 0.0);
    assert_eq!(x(text.len()), l.lines[0].width);
    assert_eq!((l.rtl_at(3), l.rtl_at(0), l.rtl_at(text.len())), (Some(true), Some(false), None));
    // a tap just inside a character's leading edge finds it, for every character
    for at in characters(&text) {
        let lead = if l.rtl_at(at) == Some(true) { -0.5 } else { 0.5 };
        assert_eq!(l.index_at(Vec2::new(x(at) + lead, 10.0)), at, "at {at}");
    }
    // the right half of a Hebrew letter is before it, the left half after it
    let (a0, a1) = span(alef);
    assert_eq!(l.index_at(Vec2::new(a1 - 1.0, 10.0)), 3);
    assert_eq!(l.index_at(Vec2::new(a0 + 1.0, 10.0)), 5);
    // the space and the first two Hebrew letters: two stretches, the third letter between them
    let sel = l.selection(2, 7);
    assert_eq!(sel.len(), 2, "{sel:?}");
    assert_eq!((sel[0][0], sel[0][2]), span(' '));
    assert_eq!((sel[1][0], sel[1][2]), (span(bet).0, span(alef).1));
    // all of the Hebrew word: one stretch
    assert_eq!(l.selection(3, 9).len(), 1);
}

#[test]
fn a_right_to_left_paragraph_s_end_is_at_its_left() {
    let font = bidi_font();
    let text = format!("{}{}{}", HEBREW[0], HEBREW[1], HEBREW[2]);
    let l = lay_out(&text, &font, &setting(40.0));
    assert_eq!(l.caret(0).unwrap().0, l.lines[0].width, "the start at the right");
    assert_eq!(l.caret(text.len()).unwrap().0, 0.0, "the end at the left");
    // taps past either end
    assert_eq!(l.index_at(Vec2::new(-10.0, 5.0)), text.len());
    assert_eq!(l.index_at(Vec2::new(999.0, 5.0)), 0);
}

#[test]
fn wrapped_mixed_lines_break_at_words_and_are_seen_in_order() {
    let font = bidi_font();
    let h = |i: usize| HEBREW[i];
    let text = format!("one {}{}{} two {}{} three", h(0), h(1), h(2), h(3), h(4));
    let one_line = lay_out(&text, &font, &setting(30.0));
    let l = lay_out(&text, &font, &Setting { wrap: Some(one_line.width * 0.55), ..setting(30.0) });
    assert!(l.lines.len() >= 2);
    // every character on one line, none lost
    let bytes: usize = l.lines.iter().map(|x| x.end - x.start).sum();
    assert_eq!(bytes, text.len());
    let info = BidiInfo::new(&text, None);
    for line in &l.lines {
        let part = &text[line.start..line.end];
        let mut got = String::new();
        let mut last = None;
        for g in &line.glyphs {
            if last != Some(g.byte) {
                got.extend(text[g.byte..].chars().next());
            }
            last = Some(g.byte);
        }
        // the line as the algorithm orders it (its trailing space at the paragraph's end)
        let expected = info.reorder_line(&info.paragraphs[0], line.start..line.end);
        assert_eq!(got, expected, "{part:?}");
    }
}

/// A feature's tag and its single substitutions (glyph, by glyph).
type Substitutions = (&'static [u8; 4], Vec<(u16, u16)>);

/// A GSUB table of single substitutions, one lookup a feature, for the Arabic script.
fn gsub(features: &[Substitutions]) -> Vec<u8> {
    let n = features.len() as u16;
    // the script list: one script, its default language using every feature
    let mut scripts = be16s(&[1]);
    scripts.extend(b"arab");
    scripts.extend(be16s(&[8, 4, 0, 0, 0xFFFF, n]));
    scripts.extend(be16s(&(0..n).collect::<Vec<_>>()));
    // the feature list: each feature its lookup
    let mut feats = be16s(&[n]);
    let tables_at = 2 + 6 * n;
    for (k, (tag, _)) in features.iter().enumerate() {
        feats.extend(*tag);
        feats.extend(be16s(&[tables_at + 6 * k as u16]));
    }
    for k in 0..n {
        feats.extend(be16s(&[0, 1, k]));
    }
    // the lookup list: single substitutions by glyph lists
    let mut lookups = be16s(&[n]);
    let mut bodies: Vec<Vec<u8>> = Vec::new();
    for (_, pairs) in features {
        let mut pairs = pairs.clone();
        pairs.sort_unstable();
        let count = pairs.len() as u16;
        let mut sub = be16s(&[2, 6 + 2 * count, count]);
        sub.extend(be16s(&pairs.iter().map(|p| p.1).collect::<Vec<_>>()));
        sub.extend(be16s(&[1, count]));
        sub.extend(be16s(&pairs.iter().map(|p| p.0).collect::<Vec<_>>()));
        let mut lookup = be16s(&[1, 0, 1, 8]);
        lookup.extend(sub);
        bodies.push(lookup);
    }
    let mut at = 2 + 2 * n;
    for b in &bodies {
        lookups.extend(be16s(&[at]));
        at += b.len() as u16;
    }
    for b in bodies {
        lookups.extend(b);
    }
    let mut out = be16s(&[1, 0, 10, 10 + scripts.len() as u16, 10 + (scripts.len() + feats.len()) as u16]);
    out.extend(scripts);
    out.extend(feats);
    out.extend(lookups);
    out
}

const BEH: char = '\u{0628}';
const ALEF: char = '\u{0627}';
const LAM: char = '\u{0644}';
const MEEM: char = '\u{0645}';

/// "TcArabic-Regular": beh, alef, lam and meem (drawn by b, a, l and m), with joining forms of
/// their own: initial 1, 4, 7; medial 2, 5, 8; final 3, 6, 9 and A (alef).
fn arabic_font() -> Font {
    static FACE: OnceLock<&'static FaceEntry> = OnceLock::new();
    FACE.get_or_init(|| {
        let map = [(BEH, 'b'), (ALEF, 'a'), (LAM, 'l'), (MEEM, 'm'), (' ', ' ')].map(|(c, g)| (u32::from(c), g));
        let base = remapped_copy(BUILT_IN[0], &map, ("Tc Arabic", "Regular", "TcArabic-Regular")).unwrap();
        let g = glyph;
        let table = gsub(&[
            (b"fina", vec![(g('b'), g('3')), (g('l'), g('6')), (g('m'), g('9')), (g('a'), g('A'))]),
            (b"init", vec![(g('b'), g('1')), (g('l'), g('4')), (g('m'), g('7'))]),
            (b"medi", vec![(g('b'), g('2')), (g('l'), g('5')), (g('m'), g('8'))]),
        ]);
        register("TcArabic", &with_tables(&base, &[(*b"GSUB", table)]).unwrap())
    });
    resolve("TcArabic-Regular").unwrap()
}

#[test]
fn arabic_letters_take_their_joining_forms() {
    let font = arabic_font();
    let ids = |text: &str| -> Vec<u16> {
        lay_out(text, &font, &setting(40.0)).lines[0].glyphs.iter().map(|g| g.id).collect()
    };
    let g = glyph;
    // three letters that join both ways: initial, medial, final (seen right to left)
    assert_eq!(ids(&format!("{BEH}{LAM}{MEEM}")), [g('9'), g('5'), g('1')]);
    // alef joins only to the letter before it
    assert_eq!(ids(&format!("{BEH}{ALEF}")), [g('A'), g('1')]);
    assert_eq!(ids(&format!("{ALEF}{BEH}")), [g('b'), g('a')]);
    assert_eq!(ids(&format!("{LAM}{BEH}{ALEF}")), [g('A'), g('2'), g('4')]);
    // alone, or apart: isolated
    assert_eq!(ids(&BEH.to_string()), [g('b')]);
    assert_eq!(ids(&format!("{BEH} {BEH}")), [g('b'), g(' '), g('b')]);
    // a paragraph of Arabic reads right to left
    assert!(lay_out(&format!("{BEH}{LAM}"), &font, &setting(40.0)).lines[0].rtl);
}

/// A COLR table of version 0: base glyphs (in order) and their layers (glyph, palette entry).
fn colr_v0(bases: &[(u16, Vec<(u16, u16)>)]) -> Vec<u8> {
    let n = bases.len() as u16;
    let layers: u16 = bases.iter().map(|b| b.1.len() as u16).sum();
    let mut out = be16s(&[0, n]);
    out.extend(14u32.to_be_bytes());
    out.extend((14 + 6 * u32::from(n)).to_be_bytes());
    out.extend(be16s(&[layers]));
    let mut first = 0;
    for (g, l) in bases {
        out.extend(be16s(&[*g, first, l.len() as u16]));
        first += l.len() as u16;
    }
    for (_, l) in bases {
        for &(g, p) in l {
            out.extend(be16s(&[g, p]));
        }
    }
    out
}

/// A COLR table of version 1: base glyph `base` painted as glyph `shape` filled with a gradient from
/// palette entry 0 at x `x0` to entry 1 at `x1` (font units).
fn colr_v1(base: u16, shape: u16, x0: i16, x1: i16) -> Vec<u8> {
    let mut out = be16s(&[1, 0]);
    out.extend(0u32.to_be_bytes());
    out.extend(0u32.to_be_bytes());
    out.extend(be16s(&[0]));
    out.extend(34u32.to_be_bytes()); // the base glyph list
    for _ in 0..4 {
        out.extend(0u32.to_be_bytes());
    }
    out.extend(1u32.to_be_bytes());
    out.extend(be16s(&[base]));
    out.extend(10u32.to_be_bytes());
    // a glyph paint, then its gradient, then the gradient's colours
    out.extend([10, 0, 0, 6]);
    out.extend(be16s(&[shape]));
    out.extend([4, 0, 0, 16]);
    for v in [x0, 0, x1, 0, x0, 1000] {
        out.extend(v.to_be_bytes());
    }
    out.push(0);
    out.extend(be16s(&[2, 0, 0, 0x4000, 0x4000, 1, 0x4000]));
    out
}

/// A CPAL table of one palette of `colours` (RGBA).
fn cpal(colours: &[[u8; 4]]) -> Vec<u8> {
    let n = colours.len() as u16;
    let mut out = be16s(&[0, n, 1, n]);
    out.extend(14u32.to_be_bytes());
    out.extend(be16s(&[0]));
    for c in colours {
        out.extend([c[2], c[1], c[0], c[3]]);
    }
    out
}

/// CBLC and CBDT tables holding one picture (a PNG of `size` × `size`, `size` pixels an em) for
/// glyph `g`, its top `size` × 7 / 8 above the baseline.
fn bitmaps(g: u16, size: u8, png: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut data = vec![size, size, 0, (u32::from(size) * 7 / 8) as u8, size];
    data.extend((png.len() as u32).to_be_bytes());
    data.extend(png);
    let mut cbdt = be16s(&[3, 0]);
    cbdt.extend(&data);
    let mut cblc = be16s(&[3, 0]);
    cblc.extend(1u32.to_be_bytes());
    cblc.extend(56u32.to_be_bytes());
    cblc.extend(24u32.to_be_bytes());
    cblc.extend(1u32.to_be_bytes());
    cblc.extend(0u32.to_be_bytes());
    cblc.extend([size, 0, size, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    cblc.extend([0u8; 12]);
    cblc.extend(be16s(&[g, g]));
    cblc.extend([size, size, 32, 1]);
    cblc.extend(be16s(&[g, g]));
    cblc.extend(8u32.to_be_bytes());
    cblc.extend(be16s(&[1, 17]));
    cblc.extend(4u32.to_be_bytes());
    cblc.extend(0u32.to_be_bytes());
    cblc.extend((data.len() as u32).to_be_bytes());
    (cblc, cbdt)
}

const LAYERED: char = '\u{1F600}';
const TEXT_COLOURED: char = '\u{1F601}';
const GRADIENT: char = '\u{1F602}';
const PICTURE: char = '\u{1F603}';
const RED: [u8; 4] = [230, 20, 20, 255];
const BLUE: [u8; 4] = [20, 40, 230, 255];

/// "TcColour-Regular": emoji of our own. One of two layers (an O in red, an o in blue over it), one
/// left to the text's colour (an I), one a red-to-blue gradient across an H, and one a picture
/// (left half green, right half magenta).
fn colour_face() -> &'static FaceEntry {
    static FACE: OnceLock<&'static FaceEntry> = OnceLock::new();
    FACE.get_or_init(|| {
        let map =
            [(LAYERED, 'O'), (TEXT_COLOURED, 'I'), (GRADIENT, 'H'), (PICTURE, 'X')].map(|(c, g)| (u32::from(c), g));
        let base = remapped_copy(BUILT_IN[0], &map, ("Tc Colour", "Regular", "TcColour-Regular")).unwrap();
        let g = glyph;
        let mut bases = vec![(g('O'), vec![(g('O'), 0), (g('o'), 1)]), (g('I'), vec![(g('I'), 0xFFFF)])];
        bases.sort_by_key(|b| b.0);
        let face = built_in()[0].face().unwrap();
        let h = face.glyph_bounding_box(face.glyph_index('H').unwrap()).unwrap();
        // the layers' glyphs and the gradient's both: version 1 with the old records kept
        let mut v1 = colr_v1(g('H'), g('H'), h.x_min, h.x_max);
        let v0 = colr_v0(&bases);
        // put the version 0 records after the version 1 table and point at them
        let at = v1.len() as u32;
        let records = &v0[14..];
        v1[2..4].copy_from_slice(&(bases.len() as u16).to_be_bytes());
        v1[4..8].copy_from_slice(&at.to_be_bytes());
        v1[8..12].copy_from_slice(&(at + 6 * bases.len() as u32).to_be_bytes());
        v1[12..14].copy_from_slice(&v0[12..14]);
        v1.extend(records);
        let mut px = Vec::new();
        for _ in 0..16 {
            for x in 0..16 {
                px.extend(if x < 8 { [0, 200, 0, 255] } else { [220, 0, 220, 255] });
            }
        }
        let png = crate::projfile::png::encode(16, 16, &px).unwrap();
        let (cblc, cbdt) = bitmaps(g('X'), 16, &png);
        let tables = [(*b"COLR", v1), (*b"CPAL", cpal(&[RED, BLUE])), (*b"CBLC", cblc), (*b"CBDT", cbdt)];
        register("TcColour", &with_tables(&base, &tables).unwrap())
    })
}

/// Pixels of a picture whose colour is strong (its channels far apart): not grey, black or white.
fn coloured(r: &Raster) -> usize {
    let (w, h) = (r.width(), r.height());
    let mut n = 0;
    for y in 0..h {
        for x in 0..w {
            let p = r.pixel(x, y);
            let (hi, lo) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
            if p[3] > 128 && hi - lo > 100 {
                n += 1;
            }
        }
    }
    n
}

fn drawn(text: &str, size: f32, fill: Rgba) -> (TextLayout, Raster) {
    let l = lay_out(text, &resolve("Inter-Regular").unwrap(), &setting(size));
    let b = l.bounds();
    let room = (size * 1.5) as i32;
    let mut r = Raster::new((b.x1 + room).max(1) as u32, (b.y1 + room).max(1) as u32);
    draw(&mut r, &l, fill, Rgba::TRANSPARENT);
    (l, r)
}

#[test]
fn emoji_are_drawn_in_their_own_colours_at_every_size() {
    let entry = colour_face();
    assert!(entry.colour);
    let mut counts = Vec::new();
    for size in [12.0, 24.0, 48.0, 100.0, 300.0] {
        let (l, r) = drawn(&LAYERED.to_string(), size, Rgba::BLACK);
        // from the colour face, in its colours
        assert!(std::ptr::eq(l.faces[usize::from(l.lines[0].glyphs[0].face)].entry, entry));
        let n = coloured(&r);
        assert!(n > 0, "{size} px: no coloured pixel");
        counts.push(n);
        // the red ring outside and the blue o inside, not the text's black
        let red = (0..r.height()).flat_map(|y| (0..r.width()).map(move |x| (x, y))).filter(|&(x, y)| {
            let p = r.pixel(x, y);
            p[3] == 255 && p[0] > 200 && p[1] < 60 && p[2] < 60
        });
        assert!(red.count() > 0 || size < 20.0, "{size} px: red");
        let blue = (0..r.height()).flat_map(|y| (0..r.width()).map(move |x| (x, y))).filter(|&(x, y)| {
            let p = r.pixel(x, y);
            p[3] == 255 && p[2] > 200 && p[0] < 60
        });
        assert!(blue.count() > 0 || size < 20.0, "{size} px: blue");
    }
    // the coloured area grows with the size's square
    let ratio = counts[4] as f32 / counts[2] as f32;
    assert!(ratio > 25.0 && ratio < 60.0, "{counts:?}");
    // the text's colour doesn't tint them; its opacity fades them
    let (_, black) = drawn(&LAYERED.to_string(), 100.0, Rgba::BLACK);
    let (_, green) = drawn(&LAYERED.to_string(), 100.0, Rgba::new(0.0, 1.0, 0.0, 1.0));
    assert_eq!(black, green);
    let (_, half) = drawn(&LAYERED.to_string(), 100.0, Rgba::new(0.0, 0.0, 0.0, 0.5));
    let alpha = |r: &Raster| {
        (0..r.height())
            .flat_map(|y| (0..r.width()).map(move |x| (x, y)))
            .map(|(x, y)| u64::from(r.pixel(x, y)[3]))
            .sum::<u64>()
    };
    let k = alpha(&half) as f32 / alpha(&black) as f32;
    assert!((k - 0.5).abs() < 0.02, "{k}");
    // a clear fill draws them not at all
    let (_, clear) = drawn(&LAYERED.to_string(), 100.0, Rgba::TRANSPARENT);
    assert!(clear.is_clear());
}

#[test]
fn a_layer_left_to_the_text_takes_its_colour() {
    colour_face();
    let (_, r) = drawn(&TEXT_COLOURED.to_string(), 100.0, Rgba::new(0.0, 0.8, 0.0, 1.0));
    let b = r.painted_bounds();
    let p = r.pixel(((b.x0 + b.x1) / 2) as u32, ((b.y0 + b.y1) / 2) as u32);
    assert_eq!(p, [0, 204, 0, 255]);
}

#[test]
fn a_gradient_runs_across_its_glyph() {
    colour_face();
    let (_, r) = drawn(&GRADIENT.to_string(), 200.0, Rgba::BLACK);
    let b = r.painted_bounds();
    let y = ((b.y0 + b.y1) / 2) as u32;
    // the H's crossbar row: red at its left stem, blue at its right one, mixed between
    let ink: Vec<u32> = (0..r.width()).filter(|&x| r.pixel(x, y)[3] == 255).collect();
    let (left, right) = (r.pixel(ink[1], y), r.pixel(ink[ink.len() - 2], y));
    assert!(left[0] > 180 && left[2] < 80, "{left:?}");
    assert!(right[2] > 180 && right[0] < 80, "{right:?}");
    // from red to blue across: the red falls and the blue rises along the row
    let reds: Vec<u8> = ink.iter().map(|&x| r.pixel(x, y)[0]).collect();
    assert!(reds.windows(2).all(|w| w[1] <= w[0].saturating_add(2)), "{reds:?}");
}

#[test]
fn a_picture_glyph_is_scaled_and_smoothed_at_every_size() {
    colour_face();
    for size in [8.0, 16.0, 40.0, 120.0] {
        let (l, r) = drawn(&PICTURE.to_string(), size, Rgba::BLACK);
        let b = r.painted_bounds();
        assert!(!b.is_empty(), "{size}");
        // about an em wide and tall
        assert!((b.width() as f32 - size).abs() <= size * 0.15 + 2.0, "{size}: {b:?}");
        let y = ((b.y0 + b.y1) / 2) as u32;
        let (left, right) =
            (r.pixel((b.x0 + b.width() as i32 / 4) as u32, y), r.pixel((b.x1 - b.width() as i32 / 4) as u32, y));
        assert!(left[1] > 150 && left[0] < 60, "{size}: {left:?}");
        assert!(right[0] > 150 && right[2] > 150 && right[1] < 60, "{size}: {right:?}");
        // its bottom on the baseline's side: an eighth of it below the baseline
        let below = b.y1 as f32 - l.lines[0].baseline;
        assert!((below - size / 8.0).abs() <= 2.0, "{size}: {below}");
        if size > 40.0 {
            // smoothed between its pixels where it is scaled up: colours between green and magenta
            let mid = r.pixel(((b.x0 + b.x1) / 2) as u32, y);
            assert!(mid[0] > 30 && mid[1] > 30, "{size}: {mid:?}");
        }
    }
}

#[test]
fn emoji_with_letters_draw_both() {
    colour_face();
    let text = format!("Hi {LAYERED}");
    let (l, r) = drawn(&text, 60.0, Rgba::BLACK);
    let faces: Vec<u16> = l.lines[0].glyphs.iter().map(|g| g.face).collect();
    assert_eq!(faces[..3], [0, 0, 0]);
    assert!(faces[3] > 0);
    assert!(coloured(&r) > 0);
    // the letters in black, as alone
    let (_, alone) = drawn("Hi ", 60.0, Rgba::BLACK);
    for y in 0..alone.height() {
        for x in 0..(l.lines[0].glyphs[2].x as u32).min(alone.width()) {
            assert_eq!(r.pixel(x, y), alone.pixel(x, y));
        }
    }
}

/// FNV-1a of some bytes.
fn fnv(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[test]
fn plain_latin_text_draws_exactly_as_before() {
    // each text in each font and setting, drawn before shaping and bidirectional text came in:
    // the picture's hash and the box's width
    let texts = [
        "Hello World",
        "Sunny side up",
        "The quick brown fox jumps over the lazy dog.",
        "AVATAR Wave Toon",
        "Kerning: AV To Ty Yo Wa LT",
        "Line one\nLine two\r\nThree",
        "It's a 'test', (paren) [brack] {brace}!? done.",
        "naïve café résumé Ærø",
        "office affine flow",
        // the face's contextual forms (a colon between figures, a hyphen between capitals, an
        // arrow) now apply, as the system's text engine applies them: this one differs
        "12:30 A-B 1x2 ->",
    ];
    let fonts = ["System Font Regular", "Inter-Bold", "Helvetica", "System Font Bold Italic"];
    let settings = [
        Setting { size: 40.0, letter_spacing: 0.0, line_spacing: 1.0, wrap: None, align: TextAlign::Left, stroke: 0.0 },
        Setting {
            size: 13.5,
            letter_spacing: 0.15,
            line_spacing: 1.2,
            wrap: None,
            align: TextAlign::Center,
            stroke: 0.0,
        },
        Setting {
            size: 100.0,
            letter_spacing: -0.05,
            line_spacing: 0.8,
            wrap: Some(330.0),
            align: TextAlign::Right,
            stroke: 6.0,
        },
    ];
    let before: [(usize, usize, usize, u64, f32); 120] = [
        (0, 0, 0, 0x584e4414911eb54e, 218.88672),
        (0, 0, 1, 0x96d5baf7c3bcc1d6, 96.14928),
        (0, 0, 2, 0x64f7c1192709a5c6, 330.0),
        (0, 1, 0, 0x93372f11e5b3da11, 226.40625),
        (0, 1, 1, 0x8d12571e2dd8becb, 98.68712),
        (0, 1, 2, 0x3b925b067aab9e1d, 330.0),
        (0, 2, 0, 0xd0a5e33f1551d138, 218.88672),
        (0, 2, 1, 0x6f96f0d85cfe2670, 96.14928),
        (0, 2, 2, 0x37880e92ca72925f, 330.0),
        (0, 3, 0, 0x503eb2d9dda21615, 226.40625),
        (0, 3, 1, 0xe09249340698ad32, 98.68712),
        (0, 3, 2, 0xa5aa448c404e1c9e, 330.0),
        (1, 0, 0, 0xf7b0707ecf8769c4, 267.73438),
        (1, 0, 1, 0x67ef9aab572d29d8, 116.68536),
        (1, 0, 2, 0xa128876c9ec1007f, 330.0),
        (1, 1, 0, 0xc05138466282827b, 275.64453),
        (1, 1, 1, 0xde091b5123bb321f, 119.35504),
        (1, 1, 2, 0x3a833f5fc536e7b6, 330.0),
        (1, 2, 0, 0xeda750a67f6b4a9a, 267.73438),
        (1, 2, 1, 0x5fce1295fed2ca88, 116.68536),
        (1, 2, 2, 0xc42e3d270f47d604, 330.0),
        (1, 3, 0, 0xbeb9977e7ff41468, 275.64453),
        (1, 3, 1, 0x306e82b8bee39cb1, 119.35504),
        (1, 3, 2, 0xbb281b19a48580b6, 330.0),
        (2, 0, 0, 0x203dfed420b8bc06, 861.0742),
        (2, 0, 1, 0x575d9fae7330f0c9, 379.7124),
        (2, 0, 2, 0x12078891bca526ae, 330.0),
        (2, 1, 0, 0xbd562e0c2a3caa01, 884.27734),
        (2, 1, 1, 0x2be2d2afd56d6e17, 387.54343),
        (2, 1, 2, 0xe06cadc799853c84, 330.0),
        (2, 2, 0, 0x6f990baf62e63d11, 861.0742),
        (2, 2, 1, 0x8b99f03d697bb9a2, 379.7124),
        (2, 2, 2, 0xf8cc10693a75b56c, 330.0),
        (2, 3, 0, 0x231f038d22ff062f, 884.27734),
        (2, 3, 1, 0x72fb43c7c3e2e44f, 387.54343),
        (2, 3, 2, 0x408b1d77f3c63a84, 330.0),
        (3, 0, 0, 0x77190e17717cbf4b, 370.76172),
        (3, 0, 1, 0x8e94850b5d06e708, 157.53207),
        (3, 0, 2, 0x98f72da0f2a5e614, 330.0),
        (3, 1, 0, 0x5ca3f2e6e5fee2d8, 384.29688),
        (3, 1, 1, 0x7a07fce73f453640, 162.10019),
        (3, 1, 2, 0xe9291708e90e8ff6, 330.0),
        (3, 2, 0, 0xcf66e3bb79cb8fd4, 370.76172),
        (3, 2, 1, 0x7119ad27aa2cc2d1, 157.53207),
        (3, 2, 2, 0x900cf244704259ba, 330.0),
        (3, 3, 0, 0xf4a62842a90178b6, 384.29688),
        (3, 3, 1, 0x5bb097b4d29397a4, 162.10019),
        (3, 3, 2, 0x8a2ad598a86042ac, 330.0),
        (4, 0, 0, 0x7c9fec442201d87c, 522.2461),
        (4, 0, 1, 0x88f050360b8fff3e, 228.908),
        (4, 0, 2, 0x50caa5b8fa2e1089, 330.0),
        (4, 1, 0, 0xf06619ec275b9de0, 534.16016),
        (4, 1, 1, 0x716c772301a296c7, 232.929),
        (4, 1, 2, 0x6853802a94801a8c, 330.0),
        (4, 2, 0, 0x69fde884416248cf, 522.2461),
        (4, 2, 1, 0xc6f58e0aa953407b, 228.908),
        (4, 2, 2, 0xe1b8c2747eb374b8, 330.0),
        (4, 3, 0, 0x6643148e31678c23, 534.16016),
        (4, 3, 1, 0xe5d6236acb3e2352, 232.929),
        (4, 3, 2, 0x98dd14cd5480af37, 330.0),
        (5, 0, 0, 0x9fe64414aebb7cfb, 161.44531),
        (5, 0, 1, 0x4f8593456bd5e122, 70.6878),
        (5, 0, 2, 0xb553fe4eb8323313, 330.0),
        (5, 1, 0, 0xea4572dbe24d2d06, 165.09766),
        (5, 1, 1, 0x396a59f193f48e62, 71.92046),
        (5, 1, 2, 0x809aa9c5549063b9, 330.0),
        (5, 2, 0, 0xb70ab5fa718c848e, 161.44531),
        (5, 2, 1, 0xa92a677e1a81d57f, 70.6878),
        (5, 2, 2, 0x06861772f870c3ee, 330.0),
        (5, 3, 0, 0xe52e8d9edd7d9c82, 165.09766),
        (5, 3, 1, 0xac11e59e5739d5b2, 71.92046),
        (5, 3, 2, 0x1cd4ec5d88eb557d, 330.0),
        (6, 0, 0, 0x570fd8253622347b, 804.53125),
        (6, 0, 1, 0xecc4aea4ce8e8dd3, 364.67914),
        (6, 0, 2, 0xb4c4560eeb12b9b7, 330.0),
        (6, 1, 0, 0xe6d626a64d836d9b, 835.4883),
        (6, 1, 1, 0xce6c029e444c2fe4, 375.12714),
        (6, 1, 2, 0x33af15e349bd6718, 330.0),
        (6, 2, 0, 0x1caf17729e8cd703, 804.53125),
        (6, 2, 1, 0x367fa1e275963e7b, 364.67914),
        (6, 2, 2, 0x0a78b2a182836e4a, 330.0),
        (6, 3, 0, 0xf3f7a40139410909, 835.4883),
        (6, 3, 1, 0xdac88368971aa82e, 375.12714),
        (6, 3, 2, 0x67a91cc43ec6d890, 330.0),
        (7, 0, 0, 0xa318aa28b42a0bc1, 436.17188),
        (7, 0, 1, 0x891d543be77287b7, 189.73299),
        (7, 0, 2, 0x75011ef8cbee018a, 330.0),
        (7, 1, 0, 0xcb33f94366057ab0, 448.02734),
        (7, 1, 1, 0x49e6fce0a2442cc6, 193.7342),
        (7, 1, 2, 0xdbd9e3c1658bbe91, 330.0),
        (7, 2, 0, 0x47e5e449f67c53f7, 436.17188),
        (7, 2, 1, 0xf471e9649826736e, 189.73299),
        (7, 2, 2, 0x445f4096c59b74e8, 330.0),
        (7, 3, 0, 0x0d38015de5f3045e, 448.02734),
        (7, 3, 1, 0x52ba9f98150c9477, 193.7342),
        (7, 3, 2, 0x7dcfaf5848b58abe, 330.0),
        (8, 0, 0, 0x3a1b89a359ad3e06, 318.02734),
        (8, 0, 1, 0xc8f2dd05faa31d9d, 143.78424),
        (8, 0, 2, 0x3a4ca44df483b6a0, 330.0),
        (8, 1, 0, 0xe6247d47872dc88f, 330.23438),
        (8, 1, 1, 0x77488cfa7aca09d1, 147.90411),
        (8, 1, 2, 0x1d019e3c0fac0381, 330.0),
        (8, 2, 0, 0x6fbf0c5ec2cad8ee, 318.02734),
        (8, 2, 1, 0xf93e60df2bfa643d, 143.78424),
        (8, 2, 2, 0x2f43f07b563635ab, 330.0),
        (8, 3, 0, 0xcd27476d3b4cc613, 330.23438),
        (8, 3, 1, 0x10b3279c491ed2e2, 147.90411),
        (8, 3, 2, 0x183bb8d00ab5fa33, 330.0),
        (9, 0, 0, 0x2bf5a8242618ac7f, 314.0625),
        (9, 0, 1, 0x6f71b725ccc0bd5c, 138.3961),
        (9, 0, 2, 0x200f793a3e701227, 330.0),
        (9, 1, 0, 0xf4fad06c1bf5c90f, 322.20703),
        (9, 1, 1, 0x935243704c955c56, 141.14488),
        (9, 1, 2, 0x5dc6404c779eb531, 330.0),
        (9, 2, 0, 0xe4a804f99e3ba539, 314.0625),
        (9, 2, 1, 0x12a34ab7237065af, 138.3961),
        (9, 2, 2, 0xc0860bd14393ebdf, 330.0),
        (9, 3, 0, 0xa7a60a4d3f8cca37, 322.20703),
        (9, 3, 1, 0xcff86155ea1ca32d, 141.14488),
        (9, 3, 2, 0xbfaf39d98b2d7eb2, 330.0),
    ];
    let mut differ = Vec::new();
    let mut contextual = 0;
    for (t, f, s, hash, width) in before {
        let font = resolve(fonts[f]).unwrap();
        let l = lay_out(texts[t], &font, &settings[s]);
        let b = l.bounds();
        let (w, h) = ((b.x1.max(1) + 8) as u32, (b.y1.max(1) + 8) as u32);
        let mut r = Raster::new(w, h);
        let m = Affine::translate(Vec2::new(4.0 - b.x0 as f32, 4.0 - b.y0 as f32));
        draw_mapped(&mut r, &l, (Rgba::new(0.1, 0.2, 0.9, 1.0), Rgba::new(1.0, 0.5, 0.0, 0.8)), m);
        let got = fnv(&r.read_rect(IRect::from_size(w, h)));
        if t == 9 {
            // glyphs of the face's own in place of what the characters map to
            let face = l.faces[0].entry.face().unwrap();
            let mapped: Vec<u16> = texts[t].chars().map(|c| face.glyph_index(c).map_or(0, |g| g.0)).collect();
            let ids: Vec<u16> = l.lines.iter().flat_map(|x| x.glyphs.iter().map(|g| g.id)).collect();
            contextual += usize::from(ids != mapped && got != hash);
        } else if got != hash || l.width != width {
            differ.push((texts[t], fonts[f], s, l.width, width));
        }
    }
    assert!(differ.is_empty(), "{} of 108 differ: {differ:?}", differ.len());
    assert_eq!(contextual, 12);
}

#[test]
fn a_long_mixed_paragraph_is_laid_out_quickly() {
    let font = bidi_font();
    let h = |i: usize| HEBREW[i % HEBREW.len()];
    let mut text = String::new();
    let mut plain = String::new();
    for k in 0..400 {
        text.push_str(&format!("Sunny {}{}{} side {k} {}{} up, ", h(k), h(k + 1), h(k + 2), h(k + 3), h(k + 4)));
        plain.push_str(&format!("Sunny abc side {k} de up, "));
    }
    let setting = Setting { wrap: Some(900.0), ..setting(30.0) };
    // once to read the faces, then timed
    lay_out(&text, &font, &setting);
    let time = |t: &str| {
        let started = std::time::Instant::now();
        let mut lines = 0;
        for _ in 0..5 {
            lines = lay_out(t, &font, &setting).lines.len();
        }
        (started.elapsed() / 5, lines)
    };
    let (mixed, lines) = time(&text);
    let (latin, _) = time(&plain);
    println!(
        "{} characters ({} lines): mixed {mixed:?}, Latin alone {latin:?} ({} characters)",
        text.chars().count(),
        lines,
        plain.chars().count()
    );
    assert!(lines > 50);
    assert!(mixed.as_millis() < 1500, "{mixed:?}");
}

/// How far apart two name pictures are: their alphas' differences summed (a missing part counts
/// whole).
fn apart(a: &(u32, u32, Vec<u8>), b: &(u32, u32, Vec<u8>)) -> u64 {
    let alpha = |p: &(u32, u32, Vec<u8>), x: u32, y: u32| -> i64 {
        if x >= p.0 || y >= p.1 {
            return 0;
        }
        i64::from(p.2[((y * p.0 + x) * 4 + 3) as usize])
    };
    let (w, h) = (a.0.max(b.0), a.1.max(b.1));
    (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| alpha(a, x, y).abs_diff(alpha(b, x, y))).sum()
}

#[test]
fn typeface_names_are_shaped_and_put_in_order_as_text_layers_are() {
    let hebrew = bidi_font().face;
    let (k, l, m) = (HEBREW[0], HEBREW[1], HEBREW[2]);
    // a Hebrew name reads right to left: drawn as the Latin letters drawing it turned round
    // ("mlk"), not in the order typed ("klm", as names were drawn before)
    let name = draw_name(hebrew, &format!("{k}{l}{m}"), 40.0).unwrap();
    let (seen, typed) = (draw_name(hebrew, "mlk", 40.0).unwrap(), draw_name(hebrew, "klm", 40.0).unwrap());
    let (near, far) = (apart(&name, &seen), apart(&name, &typed));
    println!("Hebrew name: {near} from the letters seen, {far} from the letters typed");
    assert!(near * 20 < far, "{near} vs {far}");
    // a Latin word keeps its own order inside, in either paragraph direction
    let mixed = draw_name(hebrew, &format!("ab {k}{l}{m}"), 40.0).unwrap();
    assert!(
        apart(&mixed, &draw_name(hebrew, "ab mlk", 40.0).unwrap()) * 20
            < apart(&mixed, &draw_name(hebrew, "ab klm", 40.0).unwrap())
    );
    let rtl = draw_name(hebrew, &format!("{k}{l} ab"), 40.0).unwrap();
    assert!(
        apart(&rtl, &draw_name(hebrew, "ab lk", 40.0).unwrap()) * 20
            < apart(&rtl, &draw_name(hebrew, "kl ab", 40.0).unwrap())
    );
    // pixel for pixel as a text layer draws the same text in the same face
    let text = format!("ab {k}{l}{m}");
    let laid = lay_out(&text, &bidi_font(), &setting(40.0));
    let mut r = Raster::new(mixed.0, mixed.1);
    draw(&mut r, &laid, Rgba::WHITE, Rgba::TRANSPARENT);
    assert_eq!(r.read_rect(IRect::from_size(mixed.0, mixed.1)), mixed.2);
    // Arabic letters joined: beh, lam, meem in their initial, medial and final forms (Inter's 1, 5
    // and 9 in our face), seen right to left; before, three separate letters typed left to right
    let arabic = arabic_font().face;
    let joined = draw_name(arabic, &format!("{BEH}{LAM}{MEEM}"), 40.0).unwrap();
    let inter = &built_in()[0];
    let (forms, letters) = (draw_name(inter, "951", 40.0).unwrap(), draw_name(inter, "blm", 40.0).unwrap());
    let (near, far) = (apart(&joined, &forms), apart(&joined, &letters));
    println!("Arabic name: {near} from the joined forms seen, {far} from the letters typed");
    assert!(near * 20 < far, "{near} vs {far}");
    // and still from a face's file only lent while drawn
    let mut map: Vec<(u32, char)> = ('a'..='z').chain(" ".chars()).map(|c| (u32::from(c), c)).collect();
    map.extend(HEBREW.iter().zip('k'..='t').map(|(&h, c)| (u32::from(h), c)));
    let fresh = register(
        "TcBidiName",
        &remapped_copy(BUILT_IN[0], &map, ("Tc Bidi Name", "Regular", "TcBidiName-Regular")).unwrap(),
    );
    let again = draw_name(fresh, &format!("{k}{l}{m}"), 40.0).unwrap();
    assert!(!fresh.is_loaded());
    assert_eq!(again, name, "the same glyphs in the same order");
    // a row's name drawn (its file read and let go, shaped, drawn): how long it takes, the
    // quickest of 20 alike, so time the system gives other work while it runs isn't counted
    let each = (0..20)
        .map(|_| {
            let started = std::time::Instant::now();
            draw_name(fresh, &format!("Tc {k}{l}{m} name"), 20.0).unwrap();
            started.elapsed()
        })
        .min()
        .unwrap_or_default();
    println!("a name from a face's file: {each:?} at best");
    assert!(each.as_millis() < 100, "{each:?}");
}

#[test]
fn letters_and_emoji_past_a_pictures_canvas_are_drawn_whole() {
    colour_face();
    let text = format!("Wide {LAYERED}{GRADIENT}{PICTURE} j\nand {LAYERED}{PICTURE} tall");
    let l = lay_out(&text, &resolve("Inter-Regular").unwrap(), &Setting { stroke: 6.0, ..setting(60.0) });
    let red = Rgba::new(1.0, 0.0, 0.0, 1.0);
    // on a sheet larger than it, 64 pixels in from its corner
    let (w, h) = (l.width as u32 + 128, l.height as u32 + 128);
    let mut sheet = Raster::new(w, h);
    draw_mapped(&mut sheet, &l, (Rgba::BLACK, red), Affine::translate(Vec2::new(64.0, 64.0)));
    // on a picture smaller than one letter
    let mut small = Raster::new(20, 20);
    draw(&mut small, &l, Rgba::BLACK, red);
    let got = small.read_rect_any(IRect::new(-64, -64, w as i32 - 64, h as i32 - 64));
    let unlike = got.iter().zip(sheet.read_rect(sheet.bounds())).filter(|(a, b)| a.abs_diff(*b) > 8).count();
    assert_eq!(unlike, 0, "of {}", got.len());
    // a line longer than any picture may reach is drawn as far as one may
    let l = lay_out(&"mmmmmmmmm ".repeat(60), &resolve("Inter-Regular").unwrap(), &setting(60.0));
    let most = crate::raster::MOST_REACH_SIDE as i32;
    assert!(l.width > most as f32 * 2.0);
    let mut long = Raster::new(1920, 1080);
    draw(&mut long, &l, Rgba::BLACK, Rgba::TRANSPARENT);
    assert!(long.content_bounds().x1 > most - 512, "{:?}", long.content_bounds());
}
