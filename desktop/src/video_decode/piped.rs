//! Movies through ffmpeg, where the system has no decoder of its own for them (Linux, and on Macs the
//! kinds macOS doesn't read).

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use tooncraft_core::{VideoFacts, VideoPicture};

use crate::ffmpeg::{command, kind, said};

/// The bytes of a picture `size`, straight RGBA.
fn bytes_of((w, h): (u32, u32)) -> usize {
    w as usize * h as usize * 4
}

/// The picture showing `seconds` into the movie at `path`, by an ffmpeg of its own.
pub fn sought(path: &str, size: (u32, u32), seconds: f64) -> Option<Vec<u8>> {
    let out = command("ffmpeg")
        .args(["-v", "error", "-ss", &format!("{:.6}", seconds.max(0.0)), "-i", path])
        .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
        .output()
        .ok()?;
    (out.status.success() && out.stdout.len() == bytes_of(size)).then_some(out.stdout)
}

/// An ffmpeg giving a movie's pictures one after the other from a time on, stopped once dropped.
/// (One started for each picture, going back to the key picture before it, took longer than the
/// picture shows.)
pub struct ReadOn {
    path: String,
    size: (u32, u32),
    fps: f64,
    running: Option<Running>,
    /// How many were started.
    pub started: u32,
}

struct Running {
    child: Child,
    /// The time its first picture shows, and how many were read.
    from: f64,
    read: u64,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The most pictures read past to come to a later one.
const PAST_MOST: u64 = 24;

impl ReadOn {
    pub fn new(path: &str, size: (u32, u32), fps: f64) -> ReadOn {
        let fps = if fps.is_finite() && fps > 0.0 { fps } else { 30.0 };
        ReadOn { path: path.to_owned(), size, fps, running: None, started: 0 }
    }

    fn start(&mut self, seconds: f64) -> Option<()> {
        // (at an even rate whatever the movie's times: its pictures are counted from here on)
        let child = command("ffmpeg")
            .args(["-v", "error", "-ss", &format!("{seconds:.6}"), "-i", &self.path])
            .args(["-an", "-sn", "-vf", &format!("fps={:.6}:start_time=0:round=near", self.fps)])
            .args(["-f", "rawvideo", "-pix_fmt", "rgba", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        self.started += 1;
        self.running = Some(Running { child, from: seconds, read: 0 });
        Some(())
    }

    /// The picture showing `seconds` in; none past the last, or where ffmpeg gives none.
    pub fn picture(&mut self, seconds: f64) -> Option<Vec<u8>> {
        let seconds = seconds.max(0.0);
        // which of the pictures of the one running it is, counted from its first
        let nth = |r: &Running| {
            let n = ((seconds - r.from) * self.fps).round();
            (n >= r.read as f64 && n < (r.read + PAST_MOST) as f64).then_some(n as u64)
        };
        let nth = match self.running.as_ref().and_then(nth) {
            Some(n) => n,
            None => {
                self.running = None;
                self.start(seconds)?;
                0
            }
        };
        let got = self.running.as_mut().and_then(|r| {
            let out = r.child.stdout.as_mut()?;
            let mut picture = vec![0u8; bytes_of(self.size)];
            while r.read <= nth {
                out.read_exact(&mut picture).ok()?;
                r.read += 1;
            }
            Some(picture)
        });
        if got.is_none() {
            self.running = None;
        }
        got
    }
}

/// What the program `cmd` wrote; none, and why in the log, where it couldn't read `file` or isn't
/// there.
fn text(cmd: &mut Command, file: &Path) -> Option<String> {
    let out = match cmd.arg(file).stdin(Stdio::null()).output() {
        Ok(out) => out,
        Err(e) => {
            log::warn!("a {} file needs ffmpeg, which couldn't be started: {:?}", kind(file), e.kind());
            return None;
        }
    };
    if !out.status.success() {
        log::warn!("a {} file ffmpeg can't read: {}", kind(file), said(&out.stderr, &file.to_string_lossy()));
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn rate(s: &str) -> f64 {
    match s.split_once('/') {
        Some((n, d)) => n.trim().parse::<f64>().unwrap_or(0.0) / d.trim().parse::<f64>().unwrap_or(1.0).max(1e-9),
        None => s.trim().parse().unwrap_or(0.0),
    }
}

/// What ffprobe's lines on a movie's pictures say, its size upright (as ffmpeg hands the pictures
/// over); none without a size.
fn facts_in(lines: &str, has_sound: bool) -> Option<VideoFacts> {
    let get = |key: &str| lines.lines().find_map(|l| l.strip_prefix(key)).unwrap_or_default().trim();
    let (width, height) = (get("width=").parse().ok()?, get("height=").parse().ok()?);
    // (older versions tell the turn as a note, "TAG:rotate")
    let turn = [get("rotation="), get("TAG:rotate=")].iter().find_map(|t| t.parse::<f64>().ok()).unwrap_or(0.0);
    let sideways = (turn / 90.0).round().rem_euclid(2.0) == 1.0;
    let (width, height) = if sideways { (height, width) } else { (width, height) };
    let duration = get("duration=").parse().unwrap_or(0.0);
    Some(VideoFacts { width, height, fps: rate(get("r_frame_rate=")), duration, has_sound })
}

pub fn probe(path: &Path) -> Option<VideoFacts> {
    let asked = "stream=width,height,r_frame_rate:stream_side_data=rotation:stream_tags=rotate:format=duration";
    let video = text(
        command("ffprobe")
            .args(["-v", "error", "-select_streams", "v:0", "-show_entries", asked])
            .args(["-of", "default=noprint_wrappers=1"]),
        path,
    )?;
    let sound = text(
        command("ffprobe").args([
            "-v",
            "error",
            "-select_streams",
            "a",
            "-show_entries",
            "stream=index",
            "-of",
            "csv=p=0",
        ]),
        path,
    )
    .unwrap_or_default();
    let facts = facts_in(&video, !sound.trim().is_empty());
    match &facts {
        Some(f) => log::info!("a {} movie read by ffmpeg: {}", kind(path), super::told(f)),
        None => log::warn!("a {} file has no pictures ffmpeg reads", kind(path)),
    }
    facts
}

pub struct Reader {
    #[cfg_attr(any(target_os = "macos", windows), allow(dead_code))]
    pub path: String,
    facts: VideoFacts,
    on: ReadOn,
}

impl Reader {
    pub fn open(path: &str) -> Option<Reader> {
        let facts = probe(Path::new(path))?;
        let on = ReadOn::new(path, (facts.width, facts.height), facts.fps);
        Some(Reader { path: path.to_owned(), facts, on })
    }

    /// The picture showing `seconds` in: read on from the last one when it is a little ahead,
    /// else (or where that gives none) sought.
    pub fn picture(&mut self, seconds: f64) -> Option<VideoPicture> {
        let (width, height) = (self.facts.width, self.facts.height);
        let pixels = self.on.picture(seconds).or_else(|| sought(&self.path, (width, height), seconds))?;
        Some(VideoPicture { width, height, pixels, layout: Default::default() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_movies_facts_are_read_from_what_ffprobe_writes() {
        let plain = "width=1920\nheight=1080\nr_frame_rate=30000/1001\nduration=12.5\n";
        let f = facts_in(plain, true).unwrap();
        assert_eq!((f.width, f.height, f.duration, f.has_sound), (1920, 1080, 12.5, true));
        assert!((f.fps - 29.97).abs() < 0.001);
        // filmed with the phone upright: as wide as it is shown, by either way it is told
        for turn in ["rotation=-90", "rotation=90", "TAG:rotate=270", "TAG:rotate=90"] {
            let f = facts_in(&format!("{plain}{turn}\n"), false).unwrap();
            assert_eq!((f.width, f.height), (1080, 1920), "{turn}");
        }
        let f = facts_in(&format!("{plain}rotation=180\n"), false).unwrap();
        assert_eq!((f.width, f.height), (1920, 1080));
        // sound alone: no size
        assert_eq!(facts_in("duration=3.0\n", true), None);
    }

    #[test]
    fn a_movie_filmed_sideways_comes_upright_through_ffmpeg() {
        // (nothing to check where there is no ffmpeg)
        let dir = std::env::temp_dir().join(format!("tooncraft-piped-turned-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (flat, turned) = (dir.join("flat.mp4"), dir.join("turned.mp4"));
        // its left half white, its right black
        let half = "color=black:size=160x90:rate=24:duration=1,drawbox=x=0:y=0:w=80:h=90:color=white:t=fill";
        let made = command("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", half, "-c:v", "libx264", "-pix_fmt", "yuv420p"])
            .arg(&flat)
            .status()
            .is_ok_and(|s| s.success());
        // (a quarter turn clockwise: the left is the top)
        let made = made
            && command("ffmpeg")
                .args(["-v", "error", "-y", "-display_rotation:v:0", "-90", "-i"])
                .arg(&flat)
                .args(["-c", "copy"])
                .arg(&turned)
                .status()
                .is_ok_and(|s| s.success());
        if made {
            let facts = probe(&turned).unwrap();
            assert_eq!((facts.width, facts.height, facts.has_sound), (90, 160, false));
            let p = Reader::open(&turned.to_string_lossy()).unwrap().picture(0.5).unwrap();
            let at = |x: usize, y: usize| p.pixels[(y * 90 + x) * 4];
            for x in [2, 45, 87] {
                assert!(at(x, 10) > 200 && at(x, 70) > 200, "white above at {x}");
                assert!(at(x, 90) < 50 && at(x, 150) < 50, "black below at {x}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_that_isnt_a_movie_gives_nothing() {
        let file = std::env::temp_dir().join(format!("tooncraft-piped-none-{}.mp4", std::process::id()));
        std::fs::write(&file, b"not a movie").unwrap();
        assert_eq!(probe(&file), None);
        assert!(Reader::open(&file.to_string_lossy()).is_none());
        let _ = std::fs::remove_file(&file);
    }
}
