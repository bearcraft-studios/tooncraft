//! What a Mac says of a movie's colours and turn, as the core takes it. Kept apart from the
//! system's own calls, so that it is checked on every system.

use tooncraft_core::{PictureLayout, PicturePlanes, VideoColours, VideoPicture};

/// Which standard a movie's brightness and colour follow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Matrix {
    Bt601,
    Bt709,
    /// One the core doesn't know (BT.2020, that of HDR movies): the system converts it.
    Other,
}

impl Matrix {
    /// The one a movie names in the system's words; where it names none, HD's from HD's size on and
    /// the older one below, as players take it.
    pub fn named(name: Option<&str>, (w, h): (u32, u32)) -> Matrix {
        match name {
            Some("ITU_R_709_2") => Matrix::Bt709,
            Some("ITU_R_601_4") => Matrix::Bt601,
            Some(_) => Matrix::Other,
            // (a movie filmed upright is as wide as one filmed sideways is high)
            None if w.max(h) >= 1280 || w.min(h) > 576 => Matrix::Bt709,
            None => Matrix::Bt601,
        }
    }

    /// The core's name for it, in the whole range or the video one.
    pub fn colours(self, full: bool) -> VideoColours {
        match (self, full) {
            (Matrix::Bt601, false) => VideoColours::Bt601,
            (Matrix::Bt601, true) => VideoColours::Bt601Full,
            (_, false) => VideoColours::Bt709,
            (_, true) => VideoColours::Bt709Full,
        }
    }
}

/// Whether pictures coded as `code` (four letters) have colour at half their size each way, as the
/// planes the core reads do: H.264, HEVC and MPEG-4. ProRes, JPEG and the like have more.
pub fn half_colour(code: u32) -> bool {
    [*b"avc1", *b"avc3", *b"hvc1", *b"hev1", *b"mp4v"].contains(&code.to_be_bytes())
}

/// The quarter turns clockwise a track's transform makes, by the first column of its matrix.
pub fn turns_of(a: f64, b: f64) -> u32 {
    ((b.atan2(a).to_degrees() / 90.0).round() as i32).rem_euclid(4).unsigned_abs()
}

/// A picture of the size `w` × `h` from its planes, brightness and then blue's and red's difference
/// mixed, each with the bytes from one of its rows to the next; none where one is short.
pub fn planes(
    (w, h): (usize, usize),
    (luma, luma_row): (&[u8], usize),
    (chroma, chroma_row): (&[u8], usize),
    turns: u32,
    colours: VideoColours,
) -> Option<VideoPicture> {
    let (luma, chroma) = (luma.get(..luma_row.checked_mul(h)?)?, chroma.get(..chroma_row.checked_mul(h.div_ceil(2))?)?);
    if w == 0 || h == 0 || luma_row < w || chroma_row < w.div_ceil(2) * 2 {
        return None;
    }
    let number = |v: usize| u32::try_from(v).ok();
    let planes = PicturePlanes {
        luma_row: number(luma_row)?,
        blue_at: number(luma.len())?,
        red_at: number(luma.len() + 1)?,
        chroma_row: number(chroma_row)?,
        chroma_step: 2,
        turns,
        colours,
    };
    let pixels = [luma, chroma].concat();
    Some(VideoPicture { width: number(w)?, height: number(h)?, pixels, layout: PictureLayout::Planes { planes } })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_movies_colours_are_those_it_names_or_its_sizes() {
        let hd = (1920, 1080);
        assert_eq!(Matrix::named(Some("ITU_R_601_4"), hd), Matrix::Bt601);
        assert_eq!(Matrix::named(Some("ITU_R_709_2"), (320, 240)), Matrix::Bt709);
        assert_eq!(Matrix::named(Some("ITU_R_2020"), hd), Matrix::Other);
        for (size, is) in [
            (hd, Matrix::Bt709),
            ((1080, 1920), Matrix::Bt709),
            ((1280, 720), Matrix::Bt709),
            ((720, 576), Matrix::Bt601),
            ((576, 720), Matrix::Bt601),
            ((640, 480), Matrix::Bt601),
        ] {
            assert_eq!(Matrix::named(None, size), is, "{size:?}");
        }
        assert_eq!(Matrix::Bt601.colours(true), VideoColours::Bt601Full);
        assert_eq!(Matrix::Bt709.colours(false), VideoColours::Bt709);
        assert!(half_colour(u32::from_be_bytes(*b"avc1")) && !half_colour(u32::from_be_bytes(*b"ap4h")));
    }

    #[test]
    fn a_tracks_transform_is_read_as_quarter_turns() {
        // upright, a phone held upright (its top to the right as filmed), upside down, the other way
        for (a, b, turns) in [(1.0, 0.0, 0), (0.0, 1.0, 1), (-1.0, 0.0, 2), (0.0, -1.0, 3)] {
            assert_eq!(turns_of(a, b), turns);
        }
        // one that also scales, or says nothing
        assert_eq!(turns_of(1e-9, 2.0), 1);
        assert_eq!(turns_of(0.0, 0.0), 0);
        assert_eq!(turns_of(f64::NAN, 1.0), 0);
    }

    #[test]
    fn planes_with_filled_out_rows_come_out_in_their_colours_and_upright() {
        // 6 × 4 in rows of 16 bytes: the left half red, the right half grey, in the video range of
        // BT.709; what fills the rows out is junk
        let (w, h, row) = (6usize, 4usize, 16usize);
        let mut luma = vec![0x99u8; row * h];
        let mut chroma = vec![0x99u8; row * h / 2];
        for y in 0..h {
            for x in 0..w {
                luma[y * row + x] = if x < 2 { 63 } else { 126 };
            }
        }
        for y in 0..h / 2 {
            for x in 0..w / 2 {
                let (blue, red) = if x < 1 { (102, 240) } else { (128, 128) };
                chroma[y * row + x * 2] = blue;
                chroma[y * row + x * 2 + 1] = red;
            }
        }
        let shown = |turns| {
            let p = planes((w, h), (&luma, row), (&chroma, row), turns, VideoColours::Bt709).unwrap();
            tooncraft_core::video::raster_of(&p).unwrap()
        };
        let near = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2);
        let (red, grey) = ([255, 0, 0, 255], [128, 128, 128, 255]);
        let p = shown(0);
        assert_eq!((p.width(), p.height()), (6, 4));
        assert!(near(p.pixel(0, 0), red) && near(p.pixel(1, 3), red), "{:?}", p.pixel(0, 0));
        assert!(near(p.pixel(2, 0), grey) && near(p.pixel(5, 3), grey), "{:?}", p.pixel(5, 3));
        // turned clockwise the left is the top
        let p = shown(1);
        assert_eq!((p.width(), p.height()), (4, 6));
        assert!(near(p.pixel(3, 0), red) && near(p.pixel(0, 1), red) && near(p.pixel(0, 5), grey));
        // short of a row, or rows narrower than the picture
        assert!(planes((w, h), (&luma[1..], row), (&chroma, row), 0, VideoColours::Bt709).is_none());
        assert!(planes((w, h), (&luma, row), (&chroma[1..], row), 0, VideoColours::Bt709).is_none());
        assert!(planes((w, h), (&luma, 5), (&chroma, row), 0, VideoColours::Bt709).is_none());
    }
}
