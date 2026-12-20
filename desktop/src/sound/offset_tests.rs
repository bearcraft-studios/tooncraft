//! Sound files of every kind the system decodes, heard where their sound is: a track of clicks at
//! known times (made by us, in `test-sounds/`) decoded, taken in, and played at each rate an output
//! may have; how far what is heard is from where the clicks are, in milliseconds. And its cell's
//! waveform against the same.

use tooncraft_core::Session;

use super::*;

/// When the clicks are, seconds into the track: uneven, so that no other shift of them fits.
const CLICKS: [f64; 8] = [0.2, 0.53, 0.91, 1.24, 1.7, 2.05, 2.5, 2.81];
/// How long a click is and how long the track, seconds.
const CLICK: f64 = 0.004;
const TRACK: f64 = 3.0;

/// The files, the seconds their sound starts after the file does, and how far off the sound may be
/// heard, in milliseconds. (The one that doesn't tell of its encoder's silence is heard after it.)
const FILES: [(&str, f64, f64); 9] = [
    ("cbr-44100.mp3", 0.0, 0.1),
    ("cbr-22050.mp3", 0.0, 0.1),
    ("vbr-48000.mp3", 0.0, 0.1),
    ("vbr-untold-44100.mp3", 0.0, 14.0),
    ("aac-24000.m4a", 0.0, 0.1),
    ("aac-44100.m4a", 0.0, 0.1),
    ("aac-48000.m4a", 0.0, 0.1),
    ("lossless-48000.flac", 0.0, 0.1),
    // a movie whose sound starts 0.4 s after its pictures
    ("late-44100.mp4", 0.4, 1.0),
];

/// A click `t` seconds after it starts.
fn click(t: f64) -> f64 {
    use std::f64::consts::PI;
    if (0.0..CLICK).contains(&t) { (PI * t / CLICK).sin().powi(2) * (2.0 * PI * 2000.0 * t).sin() } else { 0.0 }
}

/// How far (milliseconds) the clicks in `heard`, one channel at `rate`, are after where they
/// should be, within half a second: where they fit best.
fn off(heard: &[f32], rate: u32, starts: f64) -> f64 {
    let rate = f64::from(rate);
    let long = (CLICK * rate) as usize;
    let at = |c: f64| ((c + starts) * rate).round() as i64;
    let shapes: Vec<(i64, Vec<f64>)> = CLICKS
        .iter()
        .map(|c| (at(*c), (0..=long).map(|i| click((at(*c) + i as i64) as f64 / rate - c - starts)).collect()))
        .collect();
    let most = (rate * 0.5) as i64;
    let fits = |shift: i64| -> f64 {
        let one = |(from, shape): &(i64, Vec<f64>)| -> f64 {
            let Ok(from) = usize::try_from(from + shift) else { return 0.0 };
            let Some(run) = heard.get(from..from + shape.len()) else { return 0.0 };
            run.iter().zip(shape).map(|(h, s)| f64::from(*h) * s).sum()
        };
        shapes.iter().map(one).sum()
    };
    let best = (-most..=most).map(|s| (fits(s), s)).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
    best.1 as f64 * 1000.0 / rate
}

/// What an output at `rate` plays of `s`'s scene from its start.
fn played(s: &Session, rate: u32) -> Vec<f32> {
    let out = s.sound_out();
    out.set_output(rate, 0.0);
    s.play_pause();
    assert!(s.is_playing());
    let stereo: Vec<f32> = (0..30).flat_map(|_| out.render_f32(rate / 10)).collect();
    s.play_pause();
    stereo.iter().step_by(2).copied().collect()
}

/// The decoded sound of a test file, none where this system has nothing to decode it with.
fn read(name: &str) -> Option<SoundSamples> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-sounds").join(name);
    match decode(&path) {
        Ok(s) => Some(s),
        Err(e) if cfg!(not(windows)) && e == crate::video::NO_FFMPEG => None,
        Err(e) => panic!("{name}: {e}"),
    }
}

#[test]
fn every_kind_of_sound_file_is_heard_where_its_sound_is() {
    let mut wrong = Vec::new();
    for (name, starts, most) in FILES {
        let Some(samples) = read(name) else { return };
        let (rate, channels) = (samples.rate, samples.channels);
        let seconds = samples.samples.len() as f64 / 2.0 / f64::from(channels) / f64::from(rate);
        let s = Session::new();
        assert!(s.import_sound(name.to_owned(), Vec::new(), Some(samples)));
        let offs = [44_100, 48_000, 96_000].map(|r| off(&played(&s, r), r, starts));
        let line = format!(
            "{name:22} {rate} Hz {channels} ch {seconds:.3} s: heard {:+.2}, {:+.2}, {:+.2} ms off on an output at 44.1, \
             48, 96 kHz",
            offs[0], offs[1], offs[2]
        );
        println!("{line}");
        // (the one that tells nothing keeps its encoder's filling too)
        let long = most < 10.0 && (seconds - TRACK).abs() > 0.03;
        if long || offs.iter().any(|o| o.abs() > most) {
            wrong.push(line);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
