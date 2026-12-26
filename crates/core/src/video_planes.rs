//! Pictures as a movie's decoder has them: one plane of brightness and two of colour at half the
//! size each way. The system's decoders hand them over a run of rows at a time, which costs an
//! interface little to copy and nothing to work out; here they become a layer's picture (straight
//! RGBA, turned upright). Which of the four usual ways from brightness and colour to red, green and
//! blue a system uses for a movie is found from a picture it converted itself.

use crate::video::{PictureLayout, VideoPicture};

/// How a movie's brightness and colour become red, green and blue: the standard its numbers follow
/// and whether they use the whole range (0 to 255) or the narrower one of television.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum VideoColours {
    Bt601,
    Bt709,
    Bt601Full,
    Bt709Full,
}

/// Where the planes of a picture lie in its bytes. The picture's size (see [`VideoPicture`]) is the
/// one before it is turned.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PicturePlanes {
    /// The bytes from one row of brightness to the next (the plane starts the bytes).
    pub luma_row: u32,
    /// Where the planes of blue's and red's difference start, the bytes from one of their rows to
    /// the next, and from one value to the next (2 where the two lie mixed).
    pub blue_at: u32,
    pub red_at: u32,
    pub chroma_row: u32,
    pub chroma_step: u32,
    /// The quarter turns clockwise that set it upright.
    pub turns: u32,
    pub colours: VideoColours,
}

/// What [`video_colours_shown`] found: the way the system converts, and whether the picture told
/// them apart (one without colour looks the same by two of them).
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ColoursFound {
    pub colours: VideoColours,
    pub sure: bool,
}

const EVERY: [VideoColours; 4] =
    [VideoColours::Bt601, VideoColours::Bt709, VideoColours::Bt601Full, VideoColours::Bt709Full];

/// The furthest (mean of the differences of red, green and blue) a picture converted here may be
/// from the system's to count as the same, and how much nearer one way must be than the next to be
/// told apart.
const SAME_WITHIN: f64 = 6.0;
const APART: f64 = 0.4;

/// The steps of the fixed point the conversion is worked out in.
const ONE: f64 = 65536.0;

/// The conversion's factors, in 65536ths.
#[derive(Clone, Copy, Debug)]
struct Factors {
    black: i32,
    luma: i32,
    red_red: i32,
    green_blue: i32,
    green_red: i32,
    blue_blue: i32,
}

impl VideoColours {
    fn factors(self) -> Factors {
        // (red's and blue's share of brightness)
        let (kr, kb) = match self {
            VideoColours::Bt601 | VideoColours::Bt601Full => (0.299, 0.114),
            VideoColours::Bt709 | VideoColours::Bt709Full => (0.2126, 0.0722),
        };
        let full = matches!(self, VideoColours::Bt601Full | VideoColours::Bt709Full);
        let (black, luma, chroma) = if full { (0, 1.0, 1.0) } else { (16, 255.0 / 219.0, 255.0 / 224.0) };
        let kg = 1.0 - kr - kb;
        let fixed = |v: f64| (v * ONE).round() as i32;
        Factors {
            black,
            luma: fixed(luma),
            red_red: fixed(2.0 * (1.0 - kr) * chroma),
            green_blue: fixed(-2.0 * (1.0 - kb) * kb / kg * chroma),
            green_red: fixed(-2.0 * (1.0 - kr) * kr / kg * chroma),
            blue_blue: fixed(2.0 * (1.0 - kb) * chroma),
        }
    }
}

/// What a pair of colour values adds to red, green and blue.
fn tint(f: &Factors, blue: u8, red: u8) -> [i32; 3] {
    let (u, v) = (i32::from(blue) - 128, i32::from(red) - 128);
    [f.red_red * v, f.green_blue * u + f.green_red * v, f.blue_blue * u]
}

fn pixel(f: &Factors, luma: u8, tint: [i32; 3]) -> [u8; 4] {
    let y = (i32::from(luma) - f.black) * f.luma + 32768;
    let [r, g, b] = tint.map(|t| ((y + t) >> 16).clamp(0, 255) as u8);
    [r, g, b, 255]
}

/// A row of a picture: its brightness, and the colour values from the pair its first pixel shares.
fn row_of<'a>(p: &'a VideoPicture, at: &PicturePlanes, y: usize) -> Option<(&'a [u8], &'a [u8], &'a [u8])> {
    let w = p.width as usize;
    let run = |from: usize, len: usize| p.pixels.get(from..from.checked_add(len)?);
    let luma = run(y.checked_mul(at.luma_row as usize)?, w)?;
    let half = (y / 2).checked_mul(at.chroma_row as usize)?;
    let len = (w.div_ceil(2) - 1).checked_mul(at.chroma_step as usize)? + 1;
    let blue = run(half.checked_add(at.blue_at as usize)?, len)?;
    let red = run(half.checked_add(at.red_at as usize)?, len)?;
    Some((luma, blue, red))
}

/// The planes of a picture that has them, where they can be a picture's.
fn planes_of(p: &VideoPicture) -> Option<PicturePlanes> {
    let PictureLayout::Planes { planes } = &p.layout else { return None };
    (p.width > 0 && p.height > 0 && planes.chroma_step > 0).then_some(*planes)
}

/// The size of a picture of planes once upright.
fn upright_size(p: &VideoPicture, at: &PicturePlanes) -> (u32, u32) {
    if at.turns % 2 == 1 { (p.height, p.width) } else { (p.width, p.height) }
}

/// A picture of planes as straight RGBA (opaque) set upright, with its size; none where a row of it
/// is missing.
pub(crate) fn upright(p: &VideoPicture) -> Option<(u32, u32, Vec<u8>)> {
    let at = planes_of(p)?;
    let f = at.colours.factors();
    let (w, h) = (p.width as usize, p.height as usize);
    // (every row there before room is made for the whole)
    row_of(p, &at, h - 1)?;
    let mut out = vec![255u8; w.checked_mul(h)?.checked_mul(4)?];
    let step = at.chroma_step as usize;
    for (y, dst) in out.chunks_exact_mut(w * 4).enumerate() {
        let (luma, blue, red) = row_of(p, &at, y)?;
        let pairs = blue.iter().step_by(step).zip(red.iter().step_by(step));
        for ((two, (u, v)), dst) in luma.chunks(2).zip(pairs).zip(dst.chunks_mut(8)) {
            let t = tint(&f, *u, *v);
            for (l, px) in two.iter().zip(dst.as_chunks_mut::<4>().0) {
                *px = pixel(&f, *l, t);
            }
        }
    }
    let (uw, uh) = upright_size(p, &at);
    let out = match at.turns % 4 {
        0 => out,
        turns => turned(&out, w, h, turns),
    };
    Some((uw, uh, out))
}

/// A picture `w` × `h` of four bytes a pixel set upright by `turns` quarter turns clockwise, for an
/// interface whose decoder hands pixels over as they were filmed; its size with it.
pub fn turned_upright(pixels: Vec<u8>, w: u32, h: u32, turns: u32) -> (u32, u32, Vec<u8>) {
    match turns % 4 {
        0 => (w, h, pixels),
        n => {
            let out = turned(&pixels, w as usize, h as usize, n);
            if n % 2 == 1 { (h, w, out) } else { (w, h, out) }
        }
    }
}

/// Where pixel (`x`, `y`) of a picture `w` × `h` set upright by `turns` quarter turns lies in it.
fn before_turning(x: usize, y: usize, w: usize, h: usize, turns: u32) -> (usize, usize) {
    match turns % 4 {
        1 => (y, h - 1 - x),
        2 => (w - 1 - x, h - 1 - y),
        3 => (w - 1 - y, x),
        _ => (x, y),
    }
}

/// Picture `px` (`w` × `h`) turned by `turns` quarter turns clockwise, worked out in squares small
/// enough to stay at hand.
fn turned(px: &[u8], w: usize, h: usize, turns: u32) -> Vec<u8> {
    const SQUARE: usize = 32;
    let (src, _) = px.as_chunks::<4>();
    let (dw, dh) = if turns % 2 == 1 { (h, w) } else { (w, h) };
    let mut out = vec![255u8; px.len()];
    let (dst, _) = out.as_chunks_mut::<4>();
    for top in (0..dh).step_by(SQUARE) {
        for left in (0..dw).step_by(SQUARE) {
            for y in top..(top + SQUARE).min(dh) {
                let right = (left + SQUARE).min(dw);
                let Some(row) = dst.get_mut(y * dw + left..y * dw + right) else { continue };
                for (x, d) in (left..right).zip(row) {
                    let (sx, sy) = before_turning(x, y, w, h, turns);
                    if let Some(s) = src.get(sy * w + sx) {
                        *d = *s;
                    }
                }
            }
        }
    }
    out
}

/// Which way the system turns a movie's brightness and colour into red, green and blue: that of the
/// four that makes `decoded` (planes) the picture `shown` the system made of it (straight RGBA,
/// upright); where the picture has too little colour to tell two apart, `named` (the way the movie
/// says) if it is one of them. None where they aren't the same picture by any way: its size, its
/// turn or its colours are the system's own.
#[uniffi::export]
pub fn video_colours_shown(
    decoded: VideoPicture,
    shown: VideoPicture,
    named: Option<VideoColours>,
) -> Option<ColoursFound> {
    const ACROSS: usize = 97;
    let at = planes_of(&decoded)?;
    let (w, h) = (decoded.width as usize, decoded.height as usize);
    let (uw, uh) = upright_size(&decoded, &at);
    if (shown.width, shown.height) != (uw, uh) || shown.layout != PictureLayout::Rgba {
        return None;
    }
    let (uw, uh) = (uw as usize, uh as usize);
    let (pixels, _) = shown.pixels.as_chunks::<4>();
    let ways = EVERY.map(|c| (c, c.factors()));
    let mut sums = [0u64; 4];
    let mut count = 0u64;
    for y in (0..uh).step_by((uh / ACROSS).max(1)) {
        for x in (0..uw).step_by((uw / ACROSS).max(1)) {
            let theirs = pixels.get(y * uw + x)?;
            let (sx, sy) = before_turning(x, y, w, h, at.turns);
            let (luma, blue, red) = row_of(&decoded, &at, sy)?;
            let pair = sx / 2 * at.chroma_step as usize;
            let (l, u, v) = (*luma.get(sx)?, *blue.get(pair)?, *red.get(pair)?);
            for (sum, (_, f)) in sums.iter_mut().zip(&ways) {
                let ours = pixel(f, l, tint(f, u, v));
                *sum += ours.iter().zip(theirs).take(3).map(|(a, b)| u64::from(a.abs_diff(*b))).sum::<u64>();
            }
            count += 3;
        }
    }
    let mut found: Vec<(f64, VideoColours)> =
        sums.iter().zip(EVERY).map(|(s, c)| (*s as f64 / count.max(1) as f64, c)).collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (best, colours) = *found.first()?;
    if best > SAME_WITHIN {
        return None;
    }
    let near: Vec<VideoColours> = found.iter().filter(|(d, _)| *d < best + APART).map(|(_, c)| *c).collect();
    Some(ColoursFound { colours: named.filter(|n| near.contains(n)).unwrap_or(colours), sure: near.len() == 1 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::raster_of;

    /// Red, green and blue as brightness and colour by `c`, as an encoder writes them.
    fn encoded(c: VideoColours, [r, g, b]: [f64; 3]) -> [u8; 3] {
        let (kr, kb) =
            if matches!(c, VideoColours::Bt601 | VideoColours::Bt601Full) { (0.299, 0.114) } else { (0.2126, 0.0722) };
        let y = kr * r + (1.0 - kr - kb) * g + kb * b;
        let (u, v) = ((b - y) / (2.0 * (1.0 - kb)), (r - y) / (2.0 * (1.0 - kr)));
        let full = matches!(c, VideoColours::Bt601Full | VideoColours::Bt709Full);
        let (black, ly, lc) = if full { (0.0, 1.0, 1.0) } else { (16.0, 219.0 / 255.0, 224.0 / 255.0) };
        [black + y * ly, 128.0 + u * lc, 128.0 + v * lc].map(|v| v.round().clamp(0.0, 255.0) as u8)
    }

    /// The colour of the 2 × 2 block pixel (x, y) lies in.
    fn painted(x: usize, y: usize) -> [f64; 3] {
        let (bx, by) = (x / 2, y / 2);
        [40.0 + (bx * 23 % 180) as f64, 40.0 + (by * 31 % 180) as f64, 40.0 + ((bx + by) * 17 % 180) as f64]
    }

    /// A picture `w` × `h` of [`painted`] (or of its greys) as planes with rows filled out, the
    /// colour planes apart or mixed.
    fn planes(w: usize, h: usize, c: VideoColours, mixed: bool, turns: u32, grey: bool) -> VideoPicture {
        let colour = |x: usize, y: usize| {
            let p = painted(x, y);
            encoded(c, if grey { [p[0]; 3] } else { p })
        };
        let (row, cw, ch) = (w + 10, w.div_ceil(2), h.div_ceil(2));
        let mut pixels = vec![0x77u8; row * h];
        for y in 0..h {
            for x in 0..w {
                pixels[y * row + x] = colour(x, y)[0];
            }
        }
        let (step, chroma_row) = if mixed { (2, cw * 2 + 6) } else { (1, cw + 3) };
        let blue_at = pixels.len();
        let red_at = if mixed { blue_at + 1 } else { blue_at + chroma_row * ch };
        pixels.resize(if mixed { blue_at + chroma_row * ch } else { red_at + chroma_row * ch }, 0x77);
        for y in 0..ch {
            for x in 0..cw {
                let [_, u, v] = colour(x * 2, y * 2);
                pixels[blue_at + y * chroma_row + x * step] = u;
                pixels[red_at + y * chroma_row + x * step] = v;
            }
        }
        let planes = PicturePlanes {
            luma_row: row as u32,
            blue_at: blue_at as u32,
            red_at: red_at as u32,
            chroma_row: chroma_row as u32,
            chroma_step: step as u32,
            turns,
            colours: c,
        };
        VideoPicture { width: w as u32, height: h as u32, pixels, layout: PictureLayout::Planes { planes } }
    }

    fn near(a: [u8; 4], b: [f64; 3]) -> bool {
        a.iter().zip(b).take(3).all(|(a, b)| (f64::from(*a) - b).abs() <= 3.0)
    }

    #[test]
    fn a_decoders_picture_comes_out_in_its_own_colours_however_its_planes_lie() {
        for c in EVERY {
            for mixed in [false, true] {
                for (w, h) in [(64usize, 48usize), (131, 77), (1, 1)] {
                    let r = raster_of(&planes(w, h, c, mixed, 0, false)).unwrap();
                    assert_eq!((r.width(), r.height()), (w as u32, h as u32));
                    for (x, y) in [(0, 0), (w - 1, h - 1), (w / 2, h / 3), (w / 3, h - 1)] {
                        let got = r.pixel(x as u32, y as u32);
                        assert!(near(got, painted(x, y)) && got[3] == 255, "{c:?} {w} x {h} at {x}, {y}: {got:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_picture_filmed_sideways_is_set_upright() {
        let (w, h) = (70usize, 40usize);
        for turns in 0..4 {
            let r = raster_of(&planes(w, h, VideoColours::Bt709, true, turns, false)).unwrap();
            let (uw, uh) = if turns % 2 == 1 { (h, w) } else { (w, h) };
            assert_eq!((r.width() as usize, r.height() as usize), (uw, uh));
            // the top left corner goes to the top right, the bottom right, the bottom left
            let to = [(0, 0), (uw - 1, 0), (uw - 1, uh - 1), (0, uh - 1)][turns as usize];
            assert!(near(r.pixel(to.0 as u32, to.1 as u32), painted(0, 0)), "{turns} turns");
            // and the pixel ten to the right of it follows the turn
            let on = [(10, 0), (uw - 1, 10), (uw - 11, uh - 1), (0, uh - 11)][turns as usize];
            assert!(near(r.pixel(on.0 as u32, on.1 as u32), painted(10, 0)), "{turns} turns");
        }
    }

    #[test]
    fn pixels_filmed_sideways_are_set_upright() {
        // 3 × 2, each pixel its number: turned clockwise the left column becomes the top row
        let px: Vec<u8> = (0..6u8).flat_map(|n| [n; 4]).collect();
        let numbers = |turns| {
            let (w, h, out) = turned_upright(px.clone(), 3, 2, turns);
            (w, h, out.chunks(4).map(|c| c[0]).collect::<Vec<_>>())
        };
        assert_eq!(numbers(0), (3, 2, vec![0, 1, 2, 3, 4, 5]));
        assert_eq!(numbers(1), (2, 3, vec![3, 0, 4, 1, 5, 2]));
        assert_eq!(numbers(2), (3, 2, vec![5, 4, 3, 2, 1, 0]));
        assert_eq!(numbers(3), (2, 3, vec![2, 5, 1, 4, 0, 3]));
    }

    #[test]
    fn a_picture_short_of_a_row_or_named_wrong_is_none() {
        let whole = planes(64, 48, VideoColours::Bt601, false, 0, false);
        assert!(raster_of(&whole).is_some());
        let mut short = whole.clone();
        short.pixels.truncate(short.pixels.len() - 8);
        assert!(raster_of(&short).is_none());
        let change = |f: &dyn Fn(&mut PicturePlanes)| {
            let mut p = whole.clone();
            if let PictureLayout::Planes { planes } = &mut p.layout {
                f(planes);
            }
            raster_of(&p).is_none()
        };
        assert!(change(&|p| p.chroma_step = 0));
        assert!(change(&|p| p.chroma_row = u32::MAX));
        assert!(change(&|p| p.luma_row = u32::MAX));
    }

    /// A picture as the system hands it over converted.
    fn converted(p: &VideoPicture) -> VideoPicture {
        let (width, height, pixels) = upright(p).unwrap();
        VideoPicture { width, height, pixels, layout: PictureLayout::Rgba }
    }

    #[test]
    fn the_systems_own_way_with_colours_is_told_from_a_picture_it_made() {
        for theirs in EVERY {
            for turns in [0, 1] {
                // the movie says one thing, the system does another: what the system does counts
                let shown = converted(&planes(200, 120, theirs, true, turns, false));
                for named in [None, Some(VideoColours::Bt601), Some(VideoColours::Bt709Full)] {
                    let decoded = planes(200, 120, theirs, true, turns, false);
                    let found = video_colours_shown(decoded, shown.clone(), named).unwrap();
                    assert_eq!(found, ColoursFound { colours: theirs, sure: true });
                }
            }
        }
    }

    #[test]
    fn a_picture_without_colour_leaves_it_to_what_the_movie_says() {
        let grey = planes(200, 120, VideoColours::Bt709, false, 0, true);
        let shown = converted(&grey);
        for named in [VideoColours::Bt601, VideoColours::Bt709] {
            let found = video_colours_shown(grey.clone(), shown.clone(), Some(named)).unwrap();
            assert_eq!(found, ColoursFound { colours: named, sure: false });
        }
        // but never against what it does show: greys tell the ranges apart
        let found = video_colours_shown(grey, shown, Some(VideoColours::Bt601Full)).unwrap();
        assert!(matches!(found.colours, VideoColours::Bt601 | VideoColours::Bt709) && !found.sure);
    }

    #[test]
    fn another_picture_than_the_systems_is_not_taken_for_it() {
        let ours = planes(200, 120, VideoColours::Bt601, false, 0, false);
        // turned the other way, another size, other colours
        let sideways = planes(200, 120, VideoColours::Bt601, false, 1, false);
        assert!(video_colours_shown(ours.clone(), converted(&sideways), None).is_none());
        let mut other = converted(&ours);
        for px in &mut other.pixels {
            *px = 255 - *px;
        }
        assert!(video_colours_shown(ours.clone(), other, None).is_none());
        assert!(video_colours_shown(ours.clone(), ours, None).is_none());
    }

    /// How long a 1080p picture takes to come out of its planes. A measurement, run by hand.
    #[test]
    #[ignore = "a measurement, run by hand"]
    fn a_full_hd_picture_out_of_its_planes() {
        let mut p = planes(1920, 1080, VideoColours::Bt709, true, 0, false);
        for turns in [0, 1] {
            if let PictureLayout::Planes { planes } = &mut p.layout {
                planes.turns = turns;
            }
            let started = std::time::Instant::now();
            for _ in 0..20 {
                assert!(raster_of(&p).is_some());
            }
            println!("{turns} turns: {:.2} ms a picture", started.elapsed().as_secs_f64() * 50.0);
        }
    }
}
