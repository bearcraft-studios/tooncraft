use super::*;
use crate::editor::reorder::LayerList;
use crate::sound::{RecordingStage, SoundSync, meter_colour, meter_lit};
use tooncraft_engine::audio::{from_i16, to_i16};
use tooncraft_engine::playback::Loop;
use tooncraft_engine::project::Project;

fn editor() -> Editor {
    Editor::new(Project::new("P", 64, 48, 24))
}

/// `seconds` of a level `v` at `rate`, one channel.
fn level(rate: u32, v: f32, seconds: f64) -> Pcm {
    Pcm::new(rate, 1, vec![to_i16(v); (f64::from(rate) * seconds).round() as usize])
}

/// Ten seconds at 44.1 kHz whose samples say their own time: t / 10.
fn clock() -> Pcm {
    Pcm::new(44_100, 1, (0..441_000).map(|n| to_i16(n as f32 / 441_000.0)).collect())
}

fn row_names(e: &Editor) -> Vec<String> {
    e.clip().unwrap().layers.iter().map(|r| r.name.clone()).collect()
}

#[test]
fn a_sound_taken_in_is_kept_at_44_1_khz_on_a_new_row_at_the_top() {
    let mut e = editor();
    assert!(e.add_layer());
    // the lower row selected: the sound still goes on top
    e.select_layer(1);
    e.go_to_frame(5);
    // a second at 48 kHz
    assert!(e.import_sound("Clap", &level(48_000, 0.5, 1.0), false));
    assert_eq!(row_names(&e)[0], "Clap");
    assert_eq!(e.selected_layer(), 0);
    let row = &e.clip().unwrap().layers[0];
    assert!(row.sound && !row.muted);
    let d = &row.drawings[0];
    // frames 5 to 28: a second at 24 frames a second
    assert_eq!((d.start, d.length), (5, 24));
    let s = &e.project.sounds[0];
    assert_eq!((s.name.as_str(), s.kind, s.rate, s.channels), ("Clap", SoundType::Wav, 44_100, 1));
    assert_eq!(s.duration, 1.0);
    // its file: a 16-bit WAV at 44.1 kHz of 44 100 frames
    let back = wav::decode(&s.bytes).unwrap();
    assert_eq!((back.rate, back.frames()), (44_100, 44_100));
    assert_eq!(from_i16(back.samples[1000]), 0.5);
    // one undo step
    assert!(e.undo());
    assert!(e.clip().unwrap().layers.iter().all(|r| !r.sound) && e.project.sounds.is_empty());
    // nameless: "Unnamed Audio"; nothing: nothing
    assert!(e.import_sound("  ", &level(44_100, 0.1, 0.1), false));
    assert_eq!(e.project.sounds[0].name, UNNAMED);
    assert!(!e.import_sound("Empty", &Pcm::default(), false));
}

#[test]
fn a_sound_row_goes_above_the_camera_row_as_any_new_top_row() {
    // the camera row is the top row only by being added last: a sound added after it goes over it,
    // the new top row (the camera's place isn't kept for it)
    let mut e = editor();
    assert!(e.add_camera());
    assert_eq!(row_names(&e)[0], "Camera");
    assert!(e.import_sound("Clap", &level(44_100, 0.5, 0.5), false));
    assert_eq!(&row_names(&e)[..2], ["Clap", "Camera"]);
    assert_eq!(e.selected_layer(), 0);
}

#[test]
fn a_piece_runs_the_whole_frames_its_sound_fills() {
    assert_eq!(frames_of(1.0, 24.0), 24);
    assert_eq!(frames_of(1.5, 24.0), 36);
    assert_eq!(frames_of(0.99, 24.0), 23);
    assert_eq!(frames_of(0.01, 24.0), 1);
    assert_eq!(frames_of(35.0, 24.0), 840);
    assert_eq!(frames_of(f64::NAN, 24.0), 1);
}

#[test]
fn split_audio_clip_cuts_the_piece_and_the_second_part_runs_on() {
    let mut e = editor();
    e.go_to_frame(5);
    assert!(e.import_sound("Song", &level(44_100, 0.5, 1.0), false));
    // on its first frame: nothing to cut
    assert!(e.can_split_sound());
    assert!(!e.split_sound());
    e.go_to_frame(10);
    assert!(e.split_sound());
    let row = &e.clip().unwrap().layers[0];
    let spans: Vec<(u32, u32, u32)> =
        row.drawings.iter().map(|d| (d.start, d.length, d.layers[0].audio.as_ref().unwrap().offset)).collect();
    assert_eq!(spans, [(5, 5, 0), (10, 19, 5)]);
    // what is heard at frame 10 is the same either way: 5 frames into the sound
    let pieces = e.sound_pieces();
    assert_eq!((pieces[1].at, pieces[1].from), (9.0 / 24.0, 5.0 / 24.0));
    // not on a picture row
    e.select_layer(1);
    assert!(!e.can_split_sound() && !e.split_sound());
}

/// A sound row's piece takes no Add Drawing or Split Drawing from the drawing menu (as the frames
/// bar's Split Audio Clip does it); Split Drawing asked of one cuts it as Split Audio Clip does,
/// its second part going on into the sound (it played the sound from its start again).
#[test]
fn split_drawing_on_a_sound_row_is_split_audio_clip() {
    use crate::DrawingAction;
    let mut e = editor();
    e.go_to_frame(5);
    assert!(e.import_sound("Song", &level(44_100, 0.5, 1.0), false));
    e.go_to_frame(10);
    let menu: Vec<DrawingAction> = e.drawing_menu().concat();
    assert!(!menu.contains(&DrawingAction::SplitDrawing) && !menu.contains(&DrawingAction::AddDrawing), "{menu:?}");
    assert!(e.split_drawing());
    let row = &e.clip().unwrap().layers[0];
    let spans: Vec<(u32, u32, u32)> =
        row.drawings.iter().map(|d| (d.start, d.length, d.layers[0].audio.as_ref().unwrap().offset)).collect();
    assert_eq!(spans, [(5, 5, 0), (10, 19, 5)]);
}

/// Row `k`'s drawings (or pieces of sound): first frame and length of each.
fn spans(e: &Editor, k: usize) -> Vec<(u32, u32)> {
    e.clip().unwrap().layers[k].drawings.iter().map(|d| (d.start, d.length)).collect()
}

#[test]
fn extend_leaves_sound_rows_alone() {
    let mut e = editor();
    e.go_to_frame(5);
    assert!(e.import_sound("Song", &level(44_100, 0.5, 1.0), false));
    assert_eq!(spans(&e, 0), [(5, 24)]);
    let steps = e.history.len();
    // the sound row selected: nothing on an empty frame before its piece (no drawing goes on it),
    // on the piece or after it
    for frame in [3, 10, 40] {
        e.go_to_frame(frame);
        assert!(!e.extend_drawing(), "frame {frame}");
        assert_eq!(spans(&e, 0), [(5, 24)], "frame {frame}");
    }
    // a picture row selected with the sound row beside it: nothing on either
    e.select_layer(1);
    let song = e.clip().unwrap().layers[0].id;
    e.swipe_entry(LayerList::Rows, song);
    assert!(e.is_secondary(LayerList::Rows, song));
    assert!(!e.extend_drawing());
    assert_eq!((spans(&e, 0), spans(&e, 1)), (vec![(5, 24)], vec![(1, 1)]));
    assert_eq!(e.history.len(), steps, "no step taken");
    // the picture row alone (the sound row swiped off again) extends as before
    e.swipe_entry(LayerList::Rows, song);
    assert!(!e.is_secondary(LayerList::Rows, song));
    assert!(e.extend_drawing());
    assert_eq!(spans(&e, 1), [(1, 40)]);
}

#[test]
fn add_and_duplicate_drawing_put_nothing_on_a_sound_row() {
    let mut e = editor();
    e.go_to_frame(5);
    assert!(e.import_sound("Song", &level(44_100, 0.5, 1.0), false));
    assert_eq!(spans(&e, 0), [(5, 24)]);
    let steps = e.history.len();
    // the sound row selected: Add Drawing (Shift+A), Duplicate Drawing (Shift+D) and the drawing
    // menu's and empty frame's Add and Duplicate do nothing, before its piece, on it and after it
    for frame in [3, 10, 40] {
        e.go_to_frame(frame);
        assert!(!e.add_drawing(), "add, frame {frame}");
        assert!(!e.duplicate_drawing(), "duplicate, frame {frame}");
        assert!(!e.add_drawing_here(false), "add here, frame {frame}");
        assert!(!e.add_drawing_here(true), "duplicate here, frame {frame}");
        assert_eq!(spans(&e, 0), [(5, 24)], "frame {frame}");
    }
    assert_eq!(e.history.len(), steps, "no step taken");
    // a picture row selected with the sound row beside it: the picture row takes the drawing, the
    // sound row keeps its piece alone
    e.select_layer(1);
    e.go_to_frame(3);
    let song = e.clip().unwrap().layers[0].id;
    e.swipe_entry(LayerList::Rows, song);
    assert!(e.is_secondary(LayerList::Rows, song));
    assert!(e.add_drawing());
    assert_eq!(spans(&e, 0), [(5, 24)]);
    assert_eq!(spans(&e, 1).len(), 2);
    e.swipe_entry(LayerList::Rows, song);
    assert!(e.duplicate_drawing());
    assert_eq!(spans(&e, 0), [(5, 24)]);
    assert_eq!(spans(&e, 1).len(), 3);
}

#[test]
fn the_speaker_mutes_sound_rows_only() {
    let mut e = editor();
    assert!(e.import_sound("Song", &level(44_100, 0.5, 1.0), false));
    assert!(e.set_row_muted(0, true));
    assert!(e.clip().unwrap().layers[0].muted);
    assert!(e.sound_pieces().is_empty());
    assert!(!e.set_row_muted(0, true));
    // a picture row has no speaker
    assert!(!e.set_row_muted(1, true));
    assert!(e.undo());
    assert!(!e.clip().unwrap().layers[0].muted);
    assert_eq!(e.sound_pieces().len(), 1);
}

#[test]
fn the_audio_card_sets_the_volume_in_decibels_and_the_offset_in_frames() {
    let mut e = editor();
    assert!(e.import_sound("Song", &level(44_100, 0.5, 1.0), false));
    // the Properties panel calls the piece an audio clip
    assert_eq!(e.property_tabs(), ["Audio Clip", "Animation Layer"]);
    let card = e.sound_card().unwrap();
    assert_eq!((card.volume, card.volume_label.as_str(), card.volume_min, card.volume_max), (0.0, "0 dB", -30.0, 10.0));
    assert_eq!((card.offset, card.offset_max), (0, 24));
    assert!(e.set_sound_volume(-6.0));
    assert_eq!(e.sound_card().unwrap().volume_label, "-6 dB");
    // the gain heard: 10^(−6/20)
    assert!((e.sound_pieces()[0].volume.at(0.0) - 0.501_187).abs() < 1e-5);
    // dragged on: one step; past the ends: held
    assert!(e.set_sound_volume(-30.0));
    assert_eq!(e.sound_card().unwrap().volume_label, "Muted");
    assert_eq!(e.sound_pieces()[0].volume.at(0.0), 0.0);
    assert!(e.set_sound_volume(40.0));
    assert_eq!(e.sound_card().unwrap().volume, 10.0);
    assert!(e.undo());
    assert_eq!(e.sound_card().unwrap().volume, 0.0);
    assert!(e.set_sound_offset(7.8));
    assert_eq!(e.sound_card().unwrap().offset, 7);
    assert_eq!(e.sound_pieces()[0].from, 7.0 / 24.0);
    assert!(e.set_sound_offset(-3.0));
    assert_eq!(e.sound_card().unwrap().offset, 0);
    // a picture row has no card
    e.select_layer(1);
    assert!(e.sound_card().is_none() && !e.set_sound_volume(0.0));
    assert_eq!(volume_label(9.6), "10 dB");
}

#[test]
fn a_cells_waveform_shows_the_sound_as_it_is() {
    let mut e = editor();
    // half a second at half scale, then half a second of a full-scale square
    let mut samples = vec![to_i16(0.25); 22_050];
    samples.extend((0..22_050).map(|n| if n % 2 == 0 { i16::MAX } else { i16::MIN }));
    assert!(e.import_sound("Mix", &Pcm::new(44_100, 1, samples), false));
    let id = e.clip().unwrap().layers[0].drawings[0].id;
    let bars = e.cell_wave(id, 4);
    assert_eq!(bars.len(), 4);
    // a level of 0.25 swings nothing; the square's full swing is held at the whole height
    assert_eq!(bars[0], 0.0);
    assert_eq!(bars[3], 1.0);
    // volume doesn't change it; the offset does
    assert!(e.set_sound_volume(-20.0));
    assert_eq!(e.cell_wave(id, 4)[3], 1.0);
    assert!(e.set_sound_offset(12.0));
    assert_eq!(e.cell_wave(id, 4)[0], 1.0);
    assert!(e.cell_wave(9999, 4).is_empty());
    // a part of the cell: the same bars, and no others worked out
    let whole = e.cell_wave(id, 500);
    for shown in [0..500, 0..0, 120..260, 480..500] {
        assert_eq!(e.cell_wave_in(id, 500, shown.clone()), whole[shown.clone()], "{shown:?}");
    }
    assert_eq!(e.cell_wave_in(id, 500, 490..600), whole[490..]);
    assert!(e.cell_wave_in(id, 500, 700..900).is_empty());
}

/// An editor with the clock sound on frames 1 to 240 and a deck at 44.1 kHz, no latency.
fn playing_setup() -> (Editor, SoundSync) {
    let mut e = editor();
    assert!(e.import_sound("Clock", &clock(), false));
    let mut sync = SoundSync::default();
    sync.out.set_output(44_100, 0.0);
    sync.sync(&mut e, true, 0.0);
    (e, sync)
}

fn said(v: f32) -> f64 {
    f64::from(v) * 10.0
}

#[test]
fn playback_sound_keeps_to_the_frames() {
    let (mut e, mut sync) = playing_setup();
    e.go_to_frame(13);
    sync.sync(&mut e, false, 0.0);
    e.play_pause(0.0);
    sync.sync(&mut e, false, 0.0);
    // frame 13 at 24 a second: half a second in
    let out = sync.out.render(44_100);
    let first = from_i16(i16::from_le_bytes([out[0], out[1]]));
    assert!((said(first) - 0.5).abs() < 0.001, "{}", said(first));
    // a second later (ticked as a display does) the picture is on frame 37 and the sound at its start
    for k in 1..=60 {
        e.tick(f64::from(k) / 60.0 + 1e-6);
        sync.sync(&mut e, false, 0.0);
    }
    assert_eq!(e.frame(), 37);
    let next = sync.out.render(1);
    let next = from_i16(i16::from_le_bytes([next[0], next[1]]));
    assert!((said(next) - 36.0 / 24.0).abs() < 0.001, "{}", said(next));
    // paused: nothing more
    e.play_pause(1.0);
    sync.sync(&mut e, false, 0.0);
    assert!(sync.out.render(8).iter().all(|b| *b == 0));
}

#[test]
fn a_looped_scene_wraps_its_sound_with_the_picture() {
    let (mut e, mut sync) = playing_setup();
    e.looping = Loop { enabled: true, start: Some(1), end: Some(24), ..Loop::default() };
    e.go_to_frame(1);
    sync.sync(&mut e, false, 0.0);
    e.play_pause(0.0);
    sync.sync(&mut e, false, 0.0);
    // a second and a quarter: the loop's first quarter second again
    let out = sync.out.render(55_125);
    let at = 2 * 2 * 55_124;
    let last = from_i16(i16::from_le_bytes([out[at], out[at + 1]]));
    assert!((said(last) - 0.25).abs() < 0.001, "{}", said(last));
}

/// The frame moved while playing (a tap on the timeline): the sound starts again there with it,
/// rather than playing on from where it was; so does turning the loop on while playing.
#[test]
fn a_frame_moved_while_playing_moves_the_sound_with_it() {
    let (mut e, mut sync) = playing_setup();
    e.play_pause(0.0);
    sync.sync(&mut e, false, 0.0);
    let run = e.sound_cue().run;
    for k in 1..=30 {
        let now = f64::from(k) / 60.0 + 1e-6;
        e.tick(now);
        sync.sync(&mut e, false, now);
    }
    assert_eq!((e.frame(), e.sound_cue().run), (13, run));
    e.go_to_frame(100);
    sync.sync(&mut e, false, 0.6);
    assert_eq!(e.sound_cue().run, run + 1);
    let out = sync.out.render(1);
    let first = from_i16(i16::from_le_bytes([out[0], out[1]]));
    assert!((said(first) - 99.0 / 24.0).abs() < 0.001, "{}", said(first));
    // the picture goes on from there
    e.tick(0.6 + 1.0 / 24.0 + 1e-6);
    sync.sync(&mut e, false, 0.6 + 1.0 / 24.0 + 1e-6);
    assert_eq!((e.frame(), e.sound_cue().run), (101, run + 1));
    // the loop turned on while playing: again from the frame shown
    e.looping = Loop { enabled: true, start: Some(90), end: Some(120), ..Loop::default() };
    sync.sync(&mut e, false, 0.7);
    assert_eq!(e.sound_cue().run, run + 2);
}

#[test]
fn scrubbing_plays_one_frame_when_the_setting_is_on() {
    let (mut e, mut sync) = playing_setup();
    e.go_to_frame(49);
    sync.sync(&mut e, true, 0.0);
    // two seconds in, one frame's worth (1837.5 samples) then nothing
    let out = sync.out.render(3000);
    let first = from_i16(i16::from_le_bytes([out[0], out[1]]));
    assert!((said(first) - 2.0).abs() < 0.001);
    assert!(out[4 * 1838..].iter().all(|b| *b == 0));
    // off: nothing
    e.go_to_frame(50);
    sync.sync(&mut e, false, 0.0);
    assert!(sync.out.render(100).iter().all(|b| *b == 0));
}

#[test]
fn recording_goes_into_the_selected_sound_row_when_it_has_room() {
    let mut r = crate::sound::Recorder::new();
    assert_eq!(r.view().stage, RecordingStage::WaitingForPermission);
    assert!(!r.view().button_enabled && !r.start());
    r.permission(true);
    assert!(r.view().button_enabled && r.start());
    // half scale on the left, a quarter on the right: 32 and 16 cells
    let chunk: Vec<i16> = (0..4410).flat_map(|_| [to_i16(0.5), to_i16(-0.25)]).collect();
    r.push(&chunk, 44_100, 2);
    let v = r.view();
    assert_eq!((v.left, v.right, v.name.as_str(), v.name_editable), (32, 16, "Recording\u{2026}", false));
    assert_eq!(r.samples.len(), 8820);
    assert_eq!(r.sound().frames(), 4410);
    // into the selected sound row, after its piece, where nothing is in the way
    let mut e = editor();
    assert!(e.import_sound("Song", &level(44_100, 0.5, 1.0), false));
    e.go_to_frame(30);
    assert!(e.import_sound("Take", &r.sound(), true));
    let row = &e.clip().unwrap().layers[0];
    assert_eq!(row.drawings.iter().map(|d| (d.start, d.length)).collect::<Vec<_>>(), [(1, 24), (30, 2)]);
    // in the way: a new row on top
    e.go_to_frame(10);
    assert!(e.import_sound("Take 2", &r.sound(), true));
    // a single channel heard on both, taken to 44.1 kHz
    let mut mono = crate::sound::Recorder::new();
    mono.permission(true);
    assert!(mono.start());
    mono.push(&vec![to_i16(0.5); 4800], 48_000, 1);
    assert_eq!((mono.view().left, mono.view().right), (32, 32));
    let heard = mono.sound();
    assert_eq!((heard.rate, heard.channels, heard.frames()), (44_100, 2, 4410));
    assert_eq!(row_names(&e)[0], "Take 2");
    // refused permission
    let mut denied = crate::sound::Recorder::new();
    denied.permission(false);
    assert_eq!(denied.view().stage, RecordingStage::Denied);
    assert!(!denied.start());
}

#[test]
fn the_meters_light_their_cells_in_three_colours() {
    assert_eq!((meter_lit(0.0), meter_lit(0.5), meter_lit(1.0), meter_lit(3.0)), (0, 32, 64, 64));
    assert_eq!((meter_colour(0), meter_colour(39), meter_colour(40)), (0x97D58B, 0x97D58B, 0xE9BB72));
    assert_eq!((meter_colour(55), meter_colour(56), meter_colour(63)), (0xE9BB72, 0xF46767, 0xF46767));
}

#[test]
fn undo_keeps_sounds_decoded_since() {
    let mut e = editor();
    assert!(e.import_sound("Song", &level(44_100, 0.5, 1.0), false));
    let id = e.project.sounds[0].id;
    // as a sound from an older file waits for the system
    e.project.sounds[0].pcm = None;
    assert!(e.set_row_muted(0, true));
    assert_eq!(e.sounds_to_decode().len(), 1);
    assert!(e.sound_decoded(id, level(48_000, 0.25, 0.5)));
    assert!(e.sounds_to_decode().is_empty());
    assert!(e.undo());
    assert_eq!(e.project.sounds[0].pcm.as_ref().map(|p| (p.rate, p.frames())), Some((44_100, 22_050)));
}

/// The start grip of a piece of sound trims it: what it plays stays where it was on the timeline,
/// its start cut off (the offset into its sound grows as far), and given back as far as the sound's
/// own first frame, never before. (It slid the whole sound along, its start always played.)
#[test]
fn the_start_grip_trims_a_piece_of_sound_where_it_plays() {
    let mut e = editor();
    e.go_to_frame(5);
    assert!(e.import_sound("Song", &level(44_100, 0.5, 1.0), false));
    let piece = |e: &Editor| {
        let d = &e.clip().unwrap().layers[0].drawings[0];
        (d.start, d.length, d.layers[0].audio.as_ref().unwrap().offset)
    };
    assert_eq!(piece(&e), (5, 24, 0));
    // the start dragged six frames on: the piece starts at frame 11, six frames into its sound
    assert!(e.retime_begin(false));
    e.retime_to(6);
    e.retime_end();
    assert_eq!(piece(&e), (11, 18, 6));
    let pieces = e.sound_pieces();
    assert_eq!((pieces[0].at, pieces[0].from), (10.0 / 24.0, 6.0 / 24.0));
    // its frame 11 plays what frame 11 played before the trim
    assert!((pieces[0].at - pieces[0].from - 4.0 / 24.0).abs() < 1e-9);
    // dragged back ten: it stops at the sound's own first frame
    e.go_to_frame(11);
    assert!(e.retime_begin(false));
    e.retime_to(-10);
    e.retime_end();
    assert_eq!(piece(&e), (5, 24, 0));
    // one undo step each
    assert!(e.undo());
    assert_eq!(piece(&e), (11, 18, 6));
    assert!(e.undo());
    assert_eq!(piece(&e), (5, 24, 0));
}

/// A long sound's waveform lies where the sound is heard: a click a second for a minute, its cell as
/// wide as the timeline first shows it (80 points a frame, 115 200 in all). The bars were worked out
/// for the first 16 384 points alone with the whole sound squeezed into them, so from 9 s on at that
/// size (at 24 frames a second) the waveform ran ahead of the sound, seven times too quick here, and
/// stopped: 6.9 s off at the click at 8 s.
#[test]
fn a_long_sounds_waveform_lies_where_it_is_heard() {
    const POINTS: f64 = 80.0;
    let mut e = editor();
    let samples = (0..60 * 44_100)
        .map(|n| {
            if n % 44_100 >= 400 {
                0
            } else if n % 2 == 0 {
                30_000
            } else {
                -30_000
            }
        })
        .collect();
    assert!(e.import_sound("Clicks", &Pcm::new(44_100, 1, samples), false));
    let d = &e.clip().unwrap().layers[0].drawings[0];
    let (id, columns) = (d.id, d.length as usize * 80);
    assert_eq!(columns, 115_200);
    let pieces = e.sound_pieces();
    let starts = |loud: &[bool], each: f64, from: f64| -> Vec<f64> {
        let begin = |i: &usize| loud[*i] && (*i == 0 || !loud[*i - 1]);
        (0..loud.len()).filter(begin).map(|i| from + i as f64 * each).collect()
    };
    let near = |drawn: &[f64], from: usize| {
        for (k, t) in drawn.iter().enumerate() {
            let second = from + k;
            let heard: Vec<bool> = audio::mix::mix(&pieces, 44_100, 1, second as f64 - 0.5, 44_100)
                .iter()
                .map(|v| v.abs() > 0.1)
                .collect();
            let heard = starts(&heard, 1.0 / 44_100.0, second as f64 - 0.5)[0];
            let ms = (t - heard) * 1000.0;
            assert!(ms.abs() < 7.0, "the click at {second} s is drawn {ms:.0} ms from where it is heard");
        }
    };
    // as drawn from the cell's start: a bar a point
    let point = 1.0 / POINTS / 24.0;
    let drawn = |bars: &[f32], first: usize| {
        starts(&bars.iter().map(|b| *b > 0.1).collect::<Vec<_>>(), point, first as f64 * point)
    };
    let first = drawn(&e.cell_wave(id, columns), 0);
    near(&first, 0);
    assert_eq!(first.len(), 9);
    // and a screen's width anywhere along it: each has the clicks of its second and a bit
    for second in [10, 31, 59] {
        let from = second * 24 * 80 - 500;
        let bars = drawn(&e.cell_wave_in(id, columns, from..from + 1500), from);
        assert_eq!(bars.len(), 1);
        near(&bars, second);
    }
}

/// The output lost while playing and another in its place two seconds later (headphones off, the
/// app back in front): the sound goes on from the frame shown, not from where the lost one stopped.
#[test]
fn another_output_while_playing_takes_the_sound_up_where_the_picture_is() {
    let (mut e, mut sync) = playing_setup();
    e.play_pause(0.0);
    sync.sync(&mut e, false, 0.0);
    // half a second heard, then nothing takes the sound while the picture plays on for two more
    sync.out.render(22_050);
    for k in 1..=150 {
        let t = f64::from(k) / 60.0 + 1e-6;
        e.tick(t);
        sync.sync(&mut e, false, t);
    }
    let shown = f64::from(e.frame() - 1) / 24.0;
    assert!(shown > 2.4, "{shown}");
    sync.out.set_output(44_100, 0.0);
    sync.sync(&mut e, false, 2.5);
    let out = sync.out.render(1);
    let first = from_i16(i16::from_le_bytes([out[0], out[1]]));
    assert!((said(first) - shown).abs() < 0.01, "sound at {} s, picture at {shown} s", said(first));
}

/// The waveform keeps to the timeline's zoom (GitHub #123: it kept one size at every zoom, but for a
/// whole song on the screen): a three-minute song's clicks, a bar a point, drawn within two points
/// of where the ruler has their time, at every frame width from a song in 90 points to the
/// timeline's widest; and as wide as they last, not as wide as a stretch of the summary.
#[test]
fn a_waveform_keeps_to_the_timelines_zoom() {
    const SECONDS: usize = 180;
    const CLICK: usize = 441;
    let mut e = editor();
    let mut samples = vec![0i16; SECONDS * 44_100];
    for (n, s) in samples.iter_mut().enumerate() {
        // a click each 7 s, from 1.003 s on, 10 ms long
        if (n + 7 * 44_100 - 44_232) % (7 * 44_100) < CLICK {
            *s = if n % 2 == 0 { 30_000 } else { -30_000 };
        }
    }
    assert!(e.import_sound("Song", &Pcm::new(44_100, 1, samples), false));
    let d = &e.clip().unwrap().layers[0].drawings[0];
    let (id, length) = (d.id, d.length);
    assert_eq!(length, SECONDS as u32 * 24);
    let mut worst = (0.0f64, 0.0f64);
    for frame in [0.02, 0.5, 3.0, 10.0, 20.0, 40.0, 80.0, 117.3, f64::from(crate::chrome::MAX_FRAME_WIDTH)] {
        let width = frame * f64::from(length);
        let columns = width as usize;
        let click = CLICK as f64 / 44_100.0 * 24.0 * frame;
        for k in 0..25 {
            let at = (44_232 + k * 7 * 44_100) as f64 / 44_100.0 * 24.0 * frame;
            // the part of the cell a phone's screen shows round it
            let first = (at as usize).saturating_sub(200);
            let bars = e.cell_wave_in(id, columns, first..first + 400 + click as usize);
            let near = |i: &usize| ((first + i) as f64 - at).abs() < click + 60.0_f64.min(3.0 * 24.0 * frame);
            let lit: Vec<usize> = (0..bars.len()).filter(|i| bars[*i] > 0.1).filter(near).collect();
            let (Some(a), Some(b)) = (lit.first(), lit.last()) else { panic!("{frame} pt a frame: no click {k}") };
            let off = (first + a) as f64 - at;
            let wide = (b - a + 1) as f64 - click;
            worst = (worst.0.max(off.abs()), worst.1.max(wide.abs()));
            assert!(off.abs() <= 2.0, "{frame} pt a frame: click {k} drawn {off:.1} pt off");
            assert!(wide.abs() <= 3.0, "{frame} pt a frame: click {k} {wide:.1} pt too wide");
        }
    }
    println!("clicks drawn at most {:.1} pt off and {:.1} pt too wide", worst.0, worst.1);
}

/// Cut again and again, wherever, by Split Audio Clip or Split Drawing, with an offset of its own,
/// opened again from its file: a sound's pieces are heard as the whole was, on every frame.
#[test]
fn a_sound_cut_in_pieces_is_heard_as_the_whole_was() {
    let heard = |e: &Editor| -> Vec<f64> {
        let p = e.sound_pieces();
        let at = |f: u32| f64::from(audio::mix::mix(&p, 44_100, 1, f64::from(f - 1) / 24.0 + 0.013, 1)[0]) * 10.0;
        (1..=260).map(at).collect()
    };
    let same = |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.001);
    let mut e = editor();
    e.go_to_frame(9);
    assert!(e.import_sound("Clock", &clock(), false));
    assert!(e.set_sound_offset(12.0));
    let whole = heard(&e);
    assert!((whole[8] - 0.513).abs() < 0.001 && whole[7] == 0.0);
    for (k, frame) in [100, 40, 101, 180].into_iter().enumerate() {
        e.go_to_frame(frame);
        assert!(if k % 2 == 0 { e.split_sound() } else { e.split_drawing() });
        assert!(same(&heard(&e), &whole), "cut at {frame}");
    }
    assert_eq!(e.clip().unwrap().layers[0].drawings.len(), 5);
    let bytes = tooncraft_engine::projfile::write(&e.project, &e.edit_state(), 0).unwrap();
    let read = tooncraft_engine::projfile::read(&bytes).unwrap();
    let mut again = editor();
    again.open(read.project, &read.state);
    assert_eq!(again.clip().unwrap().layers[0].drawings.len(), 5);
    assert!(same(&heard(&again), &whole), "opened again");
    // each piece's waveform is its own part of the sound's
    let row = &again.clip().unwrap().layers[0];
    let whole_wave = again.cell_wave(row.drawings[0].id, row.drawings[0].length as usize * 4);
    assert!(whole_wave.len() == 31 * 4);
}
