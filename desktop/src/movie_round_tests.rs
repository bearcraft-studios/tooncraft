//! Movies made by this system's own encoder and read back by its own decoder: what they are, their
//! pictures in any order, their sound where it belongs, and what is said of files that can't be
//! read. (Where the system has neither, as Linux without ffmpeg, there is nothing to check.)

use std::path::{Path, PathBuf};

use tooncraft_core::{ExportTab, Session, VideoDecoder, VideoPicture};

use crate::video::{NO_FFMPEG, Writer};
use crate::video_decode::Decoder;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tooncraft-round-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// How bright frame `i` of [`steps`] is (0 to 255, as shown), its left half; the right is black.
fn shade(i: usize) -> i32 {
    let luma = 40 + 8 * i as i32;
    (luma - 16) * 255 / 219
}

/// An exported movie of 24 frames at 24 a second, each brighter than the one before on its left
/// half, in the folder `dir`; none where this system makes no movies.
fn steps(dir: &Path, w: usize, h: usize) -> Option<PathBuf> {
    let s = Session::with_canvas(w as u32, h as u32, 24);
    for _ in 0..23 {
        s.extend_drawing();
    }
    s.export_open();
    s.set_export_tab(ExportTab::Video);
    let info = s.export_start(dir.join("work").to_string_lossy().into_owned()).unwrap();
    assert_eq!((info.width as usize, info.height as usize, info.fps, info.steps), (w, h, 24, 24));
    let temp = dir.join("encoded.mp4");
    let mut writer = match Writer::new(&temp, info.width, info.height, 24, 4_000_000, None) {
        Ok(writer) => writer,
        Err(e) if e == NO_FFMPEG => return None,
        Err(e) => panic!("{e}"),
    };
    for i in 0..24 {
        let mut nv12 = vec![16u8; w * h];
        for row in nv12.chunks_mut(w) {
            row[..w / 2].fill(40 + 8 * i as u8);
        }
        nv12.resize(w * h * 3 / 2, 128);
        writer.frame(&nv12).unwrap();
    }
    writer.finish().unwrap();
    s.export_video_rewrap(temp.to_string_lossy().into_owned()).unwrap();
    Some(PathBuf::from(s.export_finish().unwrap().path))
}

/// Whether `p` is frame `i` of [`steps`].
fn shows(p: &VideoPicture, i: usize) -> bool {
    let p = tooncraft_core::video::raster_of(p).unwrap();
    let (w, h) = (p.width(), p.height());
    [(20, 20, shade(i)), (w / 2 - 20, h - 12, shade(i)), (w / 2 + 20, 20, 0), (w - 20, h - 12, 0)].iter().all(
        |(x, y, is)| {
            let got = p.pixel(*x, *y);
            let near = got[..3].iter().all(|v| (i32::from(*v) - is).abs() <= 4);
            if !near {
                println!("frame {i} at {x}, {y}: {got:?}, not {is}");
            }
            near
        },
    )
}

/// The frames of [`steps`], each asked for at the time it starts, as the app does: played through,
/// then back and forth.
fn each_shows_when_asked_for((w, h): (usize, usize), mut picture: impl FnMut(f64) -> Option<VideoPicture>) {
    for i in (0..24).chain([3, 20, 4, 5, 6, 23, 0, 11, 10, 9]) {
        let p = picture(i as f64 / 24.0).unwrap();
        assert_eq!((p.width as usize, p.height as usize), (w, h));
        assert!(shows(&p, i), "frame {i}");
    }
}

#[test]
fn a_movies_facts_and_pictures_come_back_in_any_order() {
    let dir = folder("order");
    let (w, h) = (322usize, 182usize);
    let Some(path) = steps(&dir, w, h) else { return };
    let path = path.to_string_lossy().into_owned();
    let decoder = Decoder::default();
    let facts = decoder.probe(path.clone()).unwrap();
    assert_eq!((facts.width as usize, facts.height as usize, facts.has_sound), (w, h, false));
    assert!((facts.fps - 24.0).abs() < 0.01, "{facts:?}");
    assert!((facts.duration - 1.0).abs() < 0.05, "{facts:?}");
    each_shows_when_asked_for((w, h), |at| decoder.picture(path.clone(), at));
    // the last stays past the end
    #[cfg(any(windows, target_os = "macos"))]
    assert!(decoder.picture(path.clone(), 5.0).is_some_and(|p| shows(&p, 23)));
    // and the same through ffmpeg, where there is one
    #[cfg(any(windows, target_os = "macos"))]
    if crate::ffmpeg::installed() {
        let mut reader = crate::video_decode::piped::Reader::open(&path).unwrap();
        each_shows_when_asked_for((w, h), |at| reader.picture(at));
    }
    decoder.close(path);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A WAV file of 44.1 kHz mono: `quiet` seconds of nothing, then a tone up to `long` seconds.
fn late_tone(quiet: f64, long: f64) -> Vec<u8> {
    let sample = |n: usize| {
        let t = n as f64 / 44_100.0;
        if t < quiet { 0 } else { (((t - quiet) * 2764.6).cos() * 12_000.0) as i16 }
    };
    let data: Vec<u8> = (0..(long * 44_100.0) as usize).flat_map(|n| sample(n).to_le_bytes()).collect();
    let mut wav = [&b"RIFF"[..], &(36 + data.len() as u32).to_le_bytes(), b"WAVEfmt "].concat();
    for v in [16u32, 0x0001_0001, 44_100, 88_200, 0x0010_0002] {
        wav.extend_from_slice(&v.to_le_bytes());
    }
    [wav, b"data".to_vec(), (data.len() as u32).to_le_bytes().to_vec(), data].concat()
}

#[test]
fn an_exported_movies_sound_is_heard_where_it_was_put() {
    let s = Session::with_canvas(96, 64, 12);
    for _ in 0..23 {
        s.extend_drawing();
    }
    assert!(s.import_sound("Tone.wav".into(), late_tone(0.5, 1.5), None));
    s.export_open();
    s.set_export_tab(ExportTab::Video);
    let dir = folder("sound");
    let info = s.export_start(dir.join("work").to_string_lossy().into_owned()).unwrap();
    let samples = s.export_audio().unwrap().samples;
    let samples = samples.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
    let temp = dir.join("encoded.mp4");
    let mut writer = match Writer::new(&temp, info.width, info.height, info.fps, info.bit_rate, Some(samples)) {
        Ok(writer) => writer,
        Err(e) if e == NO_FFMPEG => return,
        Err(e) => panic!("{e}"),
    };
    for i in 0..info.steps {
        writer.frame(&s.export_video_frame(i, true).unwrap()).unwrap();
    }
    writer.finish().unwrap();
    s.export_video_rewrap(temp.to_string_lossy().into_owned()).unwrap();
    let made = s.export_finish().unwrap();
    // EXPORT_KEEP=<file> keeps the movie, to check with other programs
    if let Some(keep) = std::env::var_os("EXPORT_KEEP") {
        std::fs::copy(&made.path, keep).unwrap();
    }
    let decoder = Decoder::default();
    assert!(decoder.probe(made.path.clone()).unwrap().has_sound);
    let heard = decoder.sound(made.path).unwrap();
    let frame = 2 * usize::from(heard.channels);
    let begins = heard.samples.chunks_exact(frame).position(|f| i16::from_le_bytes([f[0], f[1]]).unsigned_abs() > 4000);
    let begins = begins.unwrap() as f64 / f64::from(heard.rate);
    println!("a tone put at 500 ms is heard at {:.1} ms", begins * 1000.0);
    // (Windows' encoder says nothing of the silence it puts first)
    let most = if cfg!(windows) { 0.06 } else { 0.005 };
    assert!((begins - 0.5).abs() < most, "heard at {begins:.4} s");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_file_that_isnt_a_movie_is_none_and_gives_no_sound() {
    let dir = folder("broken");
    for (name, bytes) in [("text.mp4", &b"this is not a movie"[..]), ("cut.mov", b"\0\0\0\x18ftypmp42\0\0\0\0mp42isom")]
    {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        let path = path.to_string_lossy().into_owned();
        let decoder = Decoder::default();
        assert_eq!(decoder.probe(path.clone()), None, "{name}");
        assert!(decoder.picture(path.clone(), 0.0).is_none(), "{name}");
        assert!(decoder.sound(path).is_none(), "{name}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What only a Mac's own frameworks are asked for (never ffmpeg, whether it is installed or not).
#[cfg(target_os = "macos")]
mod mac {
    use tooncraft_core::{ExportControl, ExportJobKind};

    use super::*;

    #[test]
    fn the_system_itself_makes_and_reads_the_movie() {
        let dir = folder("itself");
        let path = steps(&dir, 320, 180).unwrap();
        let facts = crate::video_decode::mac::probe(&path).unwrap();
        assert_eq!((facts.width, facts.height), (320, 180));
        let mut reader = crate::video_decode::mac::Reader::open(&path).unwrap();
        assert!(reader.picture(0.5).is_some());
        // let go of while it still reads, and a movie given up on while it is made
        drop(reader);
        let given_up = Writer::new(&dir.join("given-up.mp4"), 320, 180, 24, 4_000_000, Some(vec![0; 88_200])).unwrap();
        drop(given_up);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_movie_filmed_sideways_is_shown_upright() {
        let dir = folder("sideways");
        let path = steps(&dir, 320, 180).unwrap();
        // the track's own matrix set to a quarter turn clockwise, as a phone held upright writes it
        let mut bytes = std::fs::read(&path).unwrap();
        let at = bytes.windows(4).position(|w| w == b"tkhd").unwrap();
        assert_eq!(bytes[at + 4], 0, "a header of version 1");
        let matrix = [0, 0x0001_0000, 0, 0xFFFF_0000, 0, 0, 180 << 16, 0, 0x4000_0000u32];
        bytes[at + 44..at + 80].copy_from_slice(&matrix.map(u32::to_be_bytes).concat());
        std::fs::write(&path, bytes).unwrap();
        let path = path.to_string_lossy().into_owned();
        let decoder = Decoder::default();
        let facts = decoder.probe(path.clone()).unwrap();
        assert_eq!((facts.width, facts.height), (180, 320));
        let p = tooncraft_core::video::raster_of(&decoder.picture(path, 0.5).unwrap()).unwrap();
        assert_eq!((p.width(), p.height()), (180, 320));
        // the bright left is the top
        assert!(i32::from(p.pixel(90, 20)[0]) - shade(12) < 5 && p.pixel(90, 20)[0] > 100);
        assert!(p.pixel(90, 300)[0] < 5);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_movie_keeping_transparency_is_read_with_it() {
        // a ProRes 4444 movie of an empty canvas: every pixel clear
        let s = Session::with_canvas(96, 64, 12);
        s.export_open();
        s.set_export_tab(ExportTab::Video);
        s.export_choose(ExportControl::FileType, 1);
        s.export_toggle(ExportControl::IncludeTransparency, true);
        let dir = folder("clear");
        let info = s.export_start(dir.join("work").to_string_lossy().into_owned()).unwrap();
        assert_eq!(info.kind, ExportJobKind::Files);
        for _ in 0..info.steps {
            s.export_step().unwrap();
        }
        let made = s.export_finish().unwrap();
        let mut reader = crate::video_decode::mac::Reader::open(Path::new(&made.path)).unwrap();
        let p = reader.picture(0.0).unwrap();
        assert_eq!((p.width, p.height), (info.width, info.height));
        assert!(p.pixels.as_chunks::<4>().0.iter().all(|c| c[3] == 0), "{:?}", &p.pixels[..8]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_damaged_movie_is_at_fault_itself_but_not_one_macos_doesnt_take() {
        let dir = folder("fault");
        let (cut, matroska) = (dir.join("cut.mp4"), dir.join("film.mp4"));
        std::fs::write(&cut, b"\0\0\0\x18ftypmp42\0\0\0\0mp42isom").unwrap();
        std::fs::write(&matroska, [0x1A, 0x45, 0xDF, 0xA3, 0x01, 0, 0, 0]).unwrap();
        assert!(!crate::video_decode::wants_ffmpeg(&cut));
        assert_eq!(crate::video_decode::wants_ffmpeg(&matroska), !crate::ffmpeg::installed());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
