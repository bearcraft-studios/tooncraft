use super::*;

fn gate() -> Gate {
    Gate { enabled: true, interval: 20, alert_up: false, busy: false }
}

/// Ticks the reminder once a minute from `from` (minutes after the start) to `to`; the minute the
/// card came up, if it did.
fn run(r: &mut Reminder, from: u32, to: u32, g: Gate) -> Option<u32> {
    let mut shown = None;
    for m in from..=to {
        if r.tick(f64::from(m) * TICK_SECONDS, Some(1), g) && r.card && shown.is_none() {
            shown = Some(m);
        }
    }
    shown
}

#[test]
fn the_card_comes_after_the_interval_and_later_starts_the_count_again() {
    let mut r = Reminder::default();
    assert!(!r.open(0, 0.0, Some(1), gate()));
    assert_eq!(r.due(0.0, Some(1)), Some(60.0));
    assert_eq!(r.due(15.0, Some(1)), Some(45.0));
    // 19 minutes: no card; the 20th brings it
    assert_eq!(run(&mut r, 1, 19, gate()), None);
    assert_eq!((r.minutes, r.card), (19, false));
    assert_eq!(run(&mut r, 20, 20, gate()), Some(20));
    // it stays while it shows, the count going on
    assert_eq!(run(&mut r, 21, 25, gate()), None);
    assert_eq!((r.minutes, r.card), (25, true));
    // Later: gone, and the next one after another 20 minutes
    r.reset();
    assert_eq!((r.minutes, r.card), (0, false));
    assert_eq!(run(&mut r, 26, 44, gate()), None);
    assert_eq!(run(&mut r, 45, 45, gate()), Some(45));
    // a lower interval brings it at the next minute
    r.reset();
    run(&mut r, 46, 50, gate());
    assert!(!r.card);
    assert_eq!(run(&mut r, 51, 51, Gate { interval: 3, ..gate() }), Some(51));
}

#[test]
fn reminders_off_still_count_and_alerts_put_the_card_off_to_a_later_minute() {
    let mut r = Reminder::default();
    r.open(0, 0.0, Some(1), gate());
    let off = Gate { enabled: false, ..gate() };
    assert_eq!(run(&mut r, 1, 30, off), None);
    assert_eq!((r.minutes, r.card), (30, false));
    // turned on: the next minute shows it
    assert_eq!(run(&mut r, 31, 31, gate()), Some(31));
    // an alert up: not until a minute with none
    r.reset();
    r.minutes = 19;
    let alert = Gate { alert_up: true, ..gate() };
    assert_eq!(run(&mut r, 32, 40, alert), None);
    assert_eq!(r.due(40.0 * TICK_SECONDS, Some(1)), Some(60.0));
    assert_eq!(run(&mut r, 41, 41, gate()), Some(41));
}

#[test]
fn a_busy_screen_puts_the_card_off_two_seconds_at_a_time() {
    let mut r = Reminder::default();
    r.open(19, 0.0, Some(1), gate());
    let busy = Gate { busy: true, ..gate() };
    // the 20th minute comes while a finger is down: looked at again 2 s later, and again
    assert!(!r.tick(60.0, Some(1), busy));
    assert_eq!((r.minutes, r.card), (20, false));
    assert_eq!(r.due(60.0, Some(1)), Some(2.0));
    assert!(!r.tick(61.0, Some(1), gate()), "not before its time");
    assert!(!r.tick(62.0, Some(1), busy));
    assert_eq!(r.due(62.0, Some(1)), Some(2.0));
    // free at 64 s: it shows, and the minutes keep their own clock
    assert!(r.tick(64.0, Some(1), gate()));
    assert!(r.card);
    assert_eq!(r.due(64.0, Some(1)), Some(56.0));
    assert_eq!(r.minutes, 20);
}

#[test]
fn opening_with_the_count_due_shows_it_at_once_and_a_new_clip_starts_a_new_clock() {
    let mut r = Reminder::default();
    assert!(r.open(25, 1000.0, Some(1), gate()));
    assert!(r.card);
    // another clip opened: the card goes and comes back, its clock starting there (the part
    // minute lost)
    assert_eq!(r.due(1030.0, Some(2)), Some(0.0));
    r.tick(1030.0, Some(2), gate());
    assert!(r.card);
    assert_eq!(r.due(1030.0, Some(2)), Some(60.0));
    assert!(!r.tick(1080.0, Some(2), gate()));
    assert_eq!(r.minutes, 25);
    r.tick(1090.0, Some(2), gate());
    assert_eq!(r.minutes, 26);
    // time away counts one minute only, however long
    r.tick(1090.0 + 3600.0, Some(2), gate());
    assert_eq!(r.minutes, 27);
    // the editor closed: no clock, no card
    r.close();
    assert_eq!((r.due(5000.0, Some(2)), r.card), (None, false));
    assert!(!r.tick(9000.0, Some(2), gate()));
    // a count under the interval at open: no card
    assert!(!r.open(5, 0.0, Some(1), gate()));
}

#[test]
fn the_card_sits_under_the_top_bar_or_the_breadcrumb_as_measured() {
    let c = backup_card_layout(0.0, false, false);
    assert_eq!(c.card, Bounds { x: 60.0, y: 60.0, width: 260.0, height: 160.0 });
    // the iPad's portrait screen with its 30 inset: y 90 to 250, as captured
    let c = backup_card_layout(30.0, false, false);
    assert_eq!((c.card.y, c.card.bottom()), (90.0, 250.0));
    // under the breadcrumb (60 down, 38 tall)
    assert_eq!(backup_card_layout(0.0, true, false).card.y, 108.0);
    assert_eq!(c.title, Bounds { x: 80.0, y: 104.0, width: 220.0, height: 25.0 });
    assert_eq!(c.message, Bounds { x: 80.0, y: 133.0, width: 220.0, height: 60.0 });
    // the buttons: 40 tall, 10 from the bottom and sides, split 34 / 66 with no gap
    assert_eq!((c.later.x, c.later.y, c.later.height), (70.0, 200.0, 40.0));
    assert!((c.later.width - 81.6).abs() < 1e-4);
    assert!((c.backup.x - 151.6).abs() < 1e-4 && (c.backup.width - 158.4).abs() < 1e-4);
    assert!((c.backup.right() - 310.0).abs() < 1e-4);
    assert_eq!((c.radius, c.button_radius), (14.0, 8.0));
    // colours: the foreground at 90 / 50 / 80 % over the card (#DADADC, #8B8B8B, #C6C6C6 measured)
    assert_eq!((c.fill, c.title_colour, c.message_colour, c.later_colour), (0x282828, 0xDADADA, 0x8B8B8B, 0xC6C6C6));
    // the button: the accent at 30 % over the card (#3F5559 measured over the blur): within 3 a channel
    for (shift, want) in [(16, 0x3F), (8, 0x55), (0, 0x59)] {
        let got = (c.backup_fill >> shift) & 0xFF;
        assert!(got.abs_diff(want) <= 3, "{got:x} vs {want:x}");
    }
    assert_eq!((c.title_size, c.message_size, c.later_size, c.backup_size), (17.5, 11.75, 17.5, 16.5));
    // the light theme: dark text on a light card
    let l = backup_card_layout(0.0, false, true);
    assert!(l.title_colour < 0x404040 && l.fill > 0xD0D0D0);
    assert_eq!(backup_card_layout(f32::NAN, false, false).card.y, 60.0);
}

/// A folder of its own, gone when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("tooncraft-backup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut n: Vec<String> =
        std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    n.sort();
    n
}

#[test]
fn backups_are_numbered_the_newest_kept_and_a_long_term_copy_made_daily() {
    let dir = Scratch::new("files");
    let file = dir.0.join("Walk.tsproj");
    std::fs::write(&file, b"one").unwrap();
    let folder = folder_for(&dir.0.join("Backup"), "Walk", "3B1D6E52-9F4A");
    assert_eq!(folder, dir.0.join("Backup").join("Walk (3B1D6E52-9F4A)"));
    let day = 86_400;
    // a project made just now: numbered copies, no long-term one
    let now = crate::unix_now();
    write(&file, &folder, 2, now, Some(now - 60)).unwrap();
    assert_eq!(names(&folder), ["Backup 1.tsproj"]);
    std::fs::write(&file, b"two").unwrap();
    write(&file, &folder, 2, now, Some(now - 60)).unwrap();
    std::fs::write(&file, b"three").unwrap();
    let third = write(&file, &folder, 2, now, Some(now - 60)).unwrap();
    // keep 2: after three backups, 2 and 3
    assert_eq!(names(&folder), ["Backup 2.tsproj", "Backup 3.tsproj"]);
    assert_eq!(std::fs::read(third).unwrap(), b"three");
    // a project a day old: the long-term copy is made, not counted among those kept
    write(&file, &folder, 2, now, Some(now - day)).unwrap();
    assert_eq!(names(&folder), ["Backup 3.tsproj", "Backup 4.tsproj", "Backup LT.tsproj"]);
    // it isn't written again within the day …
    std::fs::write(&file, b"five").unwrap();
    write(&file, &folder, 2, now + day - 120, None).unwrap();
    assert_eq!(std::fs::read(folder.join("Backup LT.tsproj")).unwrap(), b"three");
    // … but is a day after it was
    write(&file, &folder, 2, now + day + 60, None).unwrap();
    assert_eq!(std::fs::read(folder.join("Backup LT.tsproj")).unwrap(), b"five");
    assert_eq!(names(&folder), ["Backup 5.tsproj", "Backup 6.tsproj", "Backup LT.tsproj"]);
    // keep 1, with numbers that skip
    write(&file, &folder, 1, now, None).unwrap();
    assert_eq!(names(&folder), ["Backup 7.tsproj", "Backup LT.tsproj"]);
    assert_eq!((number_of("Backup 12.tsproj", "tsproj"), number_of("Backup x.tsproj", "tsproj")), (Some(12), None));
}

#[test]
fn the_session_keeps_the_count_in_the_file_and_backup_now_starts_it_again() {
    let dir = Scratch::new("session");
    let settings = dir.0.join("settings");
    let path = dir.0.join("Walk.tsproj");
    let s = crate::Session::with_canvas(32, 32, 12);
    s.set_settings_folder(settings.to_string_lossy().into_owned());
    s.save_project(path.to_string_lossy().into_owned()).unwrap();
    s.open_project(path.to_string_lossy().into_owned()).unwrap();
    assert_eq!(s.minutes_since_backup(), 0);
    assert!(s.backup_card(0.0).is_none());
    assert!(s.backup_due().is_some_and(|d| d > 59.0 && d <= 60.0));
    // 25 minutes counted, saved with a change, read back: the card at once
    s.with(|st| st.backup.minutes = 25);
    s.edit(|e| e.set_magnetic(false));
    assert!(s.save().unwrap());
    let read = tooncraft_engine::projfile::read(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(read.state.minutes_open, 25);
    let again = crate::Session::new();
    again.set_settings_folder(settings.to_string_lossy().into_owned());
    again.open_project(path.to_string_lossy().into_owned()).unwrap();
    assert_eq!(again.minutes_since_backup(), 25);
    let card = again.backup_card(30.0).unwrap();
    assert_eq!((card.card.y, card.title_text.as_str()), (90.0, TITLE));
    // the count alone saves nothing
    again.with(|st| st.backup.minutes = 26);
    assert!(!again.save().unwrap());
    // Backup now: the card goes, the count is 0, the copy is in the project's folder of backups
    let notice = again.backup_project();
    assert_eq!((notice.title.as_str(), notice.done, notice.seconds), (BACKED_UP, true, 1.0));
    assert_eq!(again.minutes_since_backup(), 0);
    assert!(again.backup_card(0.0).is_none());
    let id = again.with(|st| st.editor.project.file.project.clone());
    let name = again.project_name();
    let folder = folder_for(&dir.0.join("Backup"), &name, &id);
    assert_eq!(names(&folder), ["Backup 1.tsproj"]);
    // Later: gone, the count 0
    again.with(|st| {
        st.backup.minutes = 30;
        st.backup.card = true;
    });
    again.backup_later();
    assert_eq!((again.minutes_since_backup(), again.backup_card(0.0)), (0, None));
    // closed: no clock
    again.close_project().unwrap();
    assert_eq!(again.backup_due(), None);
}

/// Later puts the count back to 0 in the project's file too, at the next save, though nothing
/// else changed: opened again (Projects and back, the app started again), the project read the
/// count from before Later and showed the card straight away.
#[test]
fn later_keeps_its_zero_in_the_file_so_the_card_stays_away_after_a_reopen() {
    let dir = Scratch::new("later");
    let settings = dir.0.join("settings");
    let path = dir.0.join("Walk.tsproj");
    let at = path.to_string_lossy().into_owned();
    let s = crate::Session::with_canvas(32, 32, 12);
    s.set_settings_folder(settings.to_string_lossy().into_owned());
    s.save_project(at.clone()).unwrap();
    s.open_project(at.clone()).unwrap();
    // 25 minutes counted and saved with a change; opened again: the card
    s.with(|st| st.backup.minutes = 25);
    s.edit(|e| e.set_magnetic(false));
    assert!(s.save().unwrap());
    s.open_project(at.clone()).unwrap();
    assert!(s.backup_card(0.0).is_some());
    // Later, then the next save (nothing else changed) writes the 0
    s.backup_later();
    assert!(s.backup_card(0.0).is_none());
    assert!(s.save().unwrap());
    let read = tooncraft_engine::projfile::read(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(read.state.minutes_open, 0);
    // opened again: no card, the count 0
    s.open_project(at.clone()).unwrap();
    assert_eq!((s.minutes_since_backup(), s.backup_card(0.0)), (0, None));
    // the count alone still saves nothing
    s.with(|st| st.backup.minutes = 3);
    assert!(!s.save().unwrap());
    // Backup now from a count saved with a change: the project's file holds 0 after it too
    s.with(|st| st.backup.minutes = 40);
    s.edit(|e| e.set_magnetic(true));
    assert!(s.save().unwrap());
    let _ = s.backup_project();
    let read = tooncraft_engine::projfile::read(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(read.state.minutes_open, 0);
}
