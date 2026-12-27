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
    let _ = std::fs::remove_dir_all(&dir);
}

/// The movie `bytes` (one track, its facts after its pictures) with other edits: how many seconds
/// nothing shows first, and how many frames more than its own edit are left out before the first
/// shown; none at all where not even that is asked for.
#[cfg(any(windows, target_os = "macos"))]
fn with_edits(bytes: &[u8], edits: Option<(f64, u32)>) -> Vec<u8> {
    let at = |b: &[u8], name: &[u8; 4]| b.windows(4).position(|w| w == name).map(|i| i - 4);
    let word = |b: &[u8], i: usize| u32::from_be_bytes(b[i..i + 4].try_into().unwrap());
    let (before, facts) = bytes.split_at(at(bytes, b"moov").unwrap());
    let mut facts = facts.to_vec();
    // (a header's units a second come after its version and two times)
    let unit = |name: &[u8; 4]| word(&facts, at(&facts, name).unwrap() + 20);
    let (movie, track) = (unit(b"mvhd"), unit(b"mdhd"));
    let own = at(&facts, b"elst").map_or(0, |i| word(&facts, i + 20));
    let mut grown = 0i64;
    if let Some(i) = at(&facts, b"edts") {
        let size = word(&facts, i);
        facts.drain(i..i + size as usize);
        grown -= i64::from(size);
    }
    if let Some((nothing, frames)) = edits {
        let mut list = vec![[(nothing * f64::from(movie)).round() as u32, u32::MAX, 0x0001_0000]];
        list.retain(|_| nothing > 0.0);
        list.push([movie * (24 - frames) / 24, own + frames * track / 24, 0x0001_0000]);
        let list: Vec<u8> = list.concat().into_iter().flat_map(u32::to_be_bytes).collect();
        let count = (list.len() as u32 / 12).to_be_bytes();
        let elst = [&(list.len() as u32 + 16).to_be_bytes()[..], b"elst", &[0; 4], &count, &list].concat();
        let edts = [&(elst.len() as u32 + 8).to_be_bytes()[..], b"edts", &elst].concat();
        let after = at(&facts, b"tkhd").unwrap();
        let after = after + word(&facts, after) as usize;
        grown += edts.len() as i64;
        facts.splice(after..after, edts);
    }
    for name in [b"moov", b"trak"] {
        let i = at(&facts, name).unwrap();
        let size = (i64::from(word(&facts, i)) + grown) as u32;
        facts[i..i + 4].copy_from_slice(&size.to_be_bytes());
    }
    [before, &facts].concat()
}

/// Which pictures show when goes by the movie's edits, as its sound does: frames left out at its
/// start aren't shown, and pictures that begin late do so.
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn a_movies_edits_say_which_picture_shows_when() {
    let dir = folder("edits");
    let bytes = std::fs::read(steps(&dir, 320, 180).unwrap()).unwrap();
    let movie = |name: &str, edits: Option<(f64, u32)>| {
        let path = dir.join(name);
        std::fs::write(&path, with_edits(&bytes, edits)).unwrap();
        path.to_string_lossy().into_owned()
    };
    let decoder = Decoder::default();
    let check = |path: &str, i: i32, frame: i32| {
        let p = decoder.picture(path.to_owned(), f64::from(i) / 24.0).unwrap();
        assert!(shows(&p, frame as usize), "{path}: {i} shows frame {frame}");
    };
    let order = || (0..24).chain([3, 20, 4, 5, 23, 0, 11, 10]);
    // two frames more left out
    let cut = movie("cut.mp4", Some((0.0, 2)));
    order().for_each(|i| check(&cut, i, (i + 2).min(23)));
    // nothing for a quarter of a second: the first picture stands till then, the others come later
    let late = movie("late.mp4", Some((0.25, 0)));
    #[cfg(target_os = "macos")]
    for from in [0.0, 0.2] {
        println!("{}", crate::mac_told::pictures(Path::new(&late), from));
    }
    order().for_each(|i| check(&late, i, (i - 6).max(0)));
    let both = movie("both.mp4", Some((0.25, 3)));
    #[cfg(target_os = "macos")]
    println!("{}", crate::mac_told::pictures(Path::new(&both), 0.0));
    // (Windows hands the pictures left out here over as well, all at 0: the first of them stands
    // while nothing shows)
    order().filter(|i| *i > 6 || !cfg!(windows)).for_each(|i| check(&both, i, (i - 6).max(0) + 3));
    // no edits: its pictures at their own times, which may start late
    let none = movie("none.mp4", None);
    #[cfg(target_os = "macos")]
    println!("{}", crate::mac_told::pictures(Path::new(&none), 0.0));
    let first = decoder.picture(none.clone(), 1.0 / 24.0).unwrap();
    let own = (0..3).find(|k| shows(&decoder.picture(none.clone(), f64::from(k + 1) / 24.0).unwrap(), 1)).unwrap();
    assert!(own == 0 || shows(&first, 0));
    order().for_each(|i| check(&none, i, (i - own).max(0)));
    println!("a movie of this system's encoder without its edit shows frame 1 at {}", own + 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The same with movies of another encoder, in the ways it writes them (none made: no ffmpeg here,
/// nothing to check). The system goes by the edits of some of these itself.
#[cfg(windows)]
#[test]
fn another_encoders_movies_show_the_right_picture_too() {
    let dir = folder("x264");
    let source = "color=black:size=320x180:rate=24:duration=1,geq=lum='40+8*N':cb=128:cr=128";
    let input = ["-f", "lavfi", "-i", source];
    let codec = ["-c:v", "libx264", "-crf", "5", "-pix_fmt", "yuv420p", "-color_range", "tv"];
    let sound = ["-f", "lavfi", "-i", "sine=duration=1.25"];
    let (reordered, delayed) = (["-bf", "2"], ["-itsoffset", "0.25"]);
    // (each with how many pictures late it starts)
    let movies = [
        ("reordered", [&input[..], &codec, &reordered].concat(), 0),
        ("in-order", [&input[..], &codec, &["-bf", "0"]].concat(), 0),
        ("no-edit", [&input[..], &codec, &reordered, &["-use_editlist", "0"]].concat(), 2),
        (
            "fragments",
            [&input[..], &codec, &reordered, &["-movflags", "frag_keyframe+empty_moov+delay_moov"]].concat(),
            0,
        ),
        ("late", [&delayed[..], &input, &sound, &codec, &reordered, &["-c:a", "aac"]].concat(), 6),
    ];
    let decoder = Decoder::default();
    for (name, made_by, late) in movies {
        let path = dir.join(format!("{name}.mp4"));
        let made = crate::ffmpeg::command("ffmpeg").args(["-v", "error", "-y"]).args(made_by).arg(&path).status();
        if !made.is_ok_and(|s| s.success()) {
            println!("no movie made: {name}");
            continue;
        }
        let path = path.to_string_lossy().into_owned();
        let shown = |i: i32| {
            let p = decoder.picture(path.clone(), f64::from(i) / 24.0).unwrap();
            let v = i32::from(tooncraft_core::video::raster_of(&p).unwrap().pixel(20, 20)[0]);
            (0..24).min_by_key(|i| (shade(*i) - v).abs()).unwrap() as i32
        };
        let order: Vec<i32> = (0..24).chain([3, 20, 4, 5, 23, 0, 11, 10]).collect();
        let got: Vec<i32> = order.iter().map(|i| shown(*i)).collect();
        assert_eq!(got, order.iter().map(|i| (i - late).max(0)).collect::<Vec<_>>(), "{name}");
        // past its end the last stays, asked for anew too
        assert_eq!((shown(100), shown(2) <= 2, shown(400)), (23, true, 23), "{name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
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
    // (the encoder's own file and the export: what each says, and where the tone is in each)
    #[cfg(target_os = "macos")]
    for path in [temp.as_path(), Path::new(&made.path)] {
        println!("{}", crate::mac_told::sound(path));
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
    let _ = std::fs::remove_dir_all(&dir);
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
    let _ = std::fs::remove_dir_all(&dir);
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
        let _ = std::fs::remove_dir_all(&dir);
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
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_movie_keeping_transparency_is_read_with_it() {
        // a ProRes 4444 movie of an empty canvas without its background: every pixel clear
        let s = Session::with_canvas(96, 64, 12);
        s.set_background_visible(false);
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
        println!("{}", crate::mac_told::pictures(Path::new(&made.path), 0.0));
        let mut reader = crate::video_decode::mac::Reader::open(Path::new(&made.path)).unwrap();
        let p = reader.picture(0.0).unwrap();
        assert_eq!((p.width, p.height), (info.width, info.height));
        assert!(p.pixels.as_chunks::<4>().0.iter().all(|c| c[3] == 0), "{:?}", &p.pixels[..8]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_movies_clear_half_clear_and_full_parts_stay_so() {
        use tooncraft_engine::export::movie::{Container, MovieWriter, VideoCodec};
        // a red band over a half-clear one (its colour multiplied, as exports have it) over nothing
        let (w, h) = (96u32, 96u32);
        let band = |c: [u8; 4]| c.repeat((w * h / 3) as usize);
        let rgba = [band([200, 40, 20, 255]), band([100, 20, 10, 128]), band([0; 4])].concat();
        let out = std::io::Cursor::new(Vec::new());
        let mut movie = MovieWriter::with_codec(out, Container::QuickTime, VideoCodec::ProRes4444, w, h, 24).unwrap();
        for i in 0..3i64 {
            movie.frame(&tooncraft_engine::export::prores::encode(&rgba, w, h), i * 1_000_000 / 24).unwrap();
        }
        let dir = folder("bands");
        let path = dir.join("bands.mov");
        std::fs::write(&path, movie.finish().unwrap().into_inner()).unwrap();
        println!("{}", crate::mac_told::pictures(&path, 0.0));
        let mut reader = crate::video_decode::mac::Reader::open(&path).unwrap();
        println!("{}", reader.takes_it_for());
        let p = reader.picture(0.0).unwrap();
        assert_eq!((p.width, p.height), (w, h));
        let at = |y: u32| <[u8; 4]>::try_from(&p.pixels[((y * w + w / 2) * 4) as usize..][..4]).unwrap();
        let [full, half, clear] = [16, 48, 80].map(at);
        println!("full {full:?}, half clear {half:?}, clear {clear:?}");
        assert!(full[3] == 255 && full.iter().zip([200, 40, 20]).all(|(a, b)| a.abs_diff(b) <= 8), "{full:?}");
        assert!(half[3].abs_diff(128) <= 2, "{half:?}");
        assert_eq!(clear[3], 0, "{clear:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_movie_is_at_fault_itself_but_not_one_macos_doesnt_take() {
        let dir = folder("fault");
        let (cut, matroska) = (dir.join("cut.mp4"), dir.join("film.mp4"));
        std::fs::write(&cut, b"\0\0\0\x18ftypmp42\0\0\0\0mp42isom").unwrap();
        std::fs::write(&matroska, [0x1A, 0x45, 0xDF, 0xA3, 0x01, 0, 0, 0]).unwrap();
        assert!(!crate::video_decode::wants_ffmpeg(&cut));
        assert_eq!(crate::video_decode::wants_ffmpeg(&matroska), !crate::ffmpeg::installed());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
