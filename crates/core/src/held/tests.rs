//! Projects held against another window: another handle on the same lock stands for the other
//! window (the system treats it as another app's), and one test starts another app for real.

use super::*;

/// The project at `project` open in another window, until this is dropped.
pub(crate) struct OtherWindow {
    _lock: File,
}

pub(crate) fn open_in_another_window(project: &Path) -> OtherWindow {
    let file = File::options().read(true).write(true).create(true).truncate(false).open(lock_of(project)).unwrap();
    file.try_lock().unwrap();
    OtherWindow { _lock: file }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tooncraft-held-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A project held here is held for this app however often it is asked for, its lock beside it
/// until the last hold goes; one another window has open is refused in one line, and taken once
/// that window lets go.
#[test]
fn a_project_is_open_in_one_window_at_a_time() {
    let dir = scratch("one");
    let walk = dir.join("Walk.tsproj");
    let (first, again) = (Hold::take(&walk).unwrap(), Hold::take(&dir.join(".").join("Walk.tsproj")).unwrap());
    assert!(lock_of(&walk).is_file() && free(&walk).is_ok(), "its own");
    drop(first);
    assert!(lock_of(&walk).is_file(), "still open here");
    drop(again);
    assert!(!lock_of(&walk).exists(), "nothing left beside the project");

    let other = open_in_another_window(&walk);
    let refused = Hold::take(&walk).unwrap_err();
    assert!(matches!(refused, FileError::OpenElsewhere { .. }));
    assert_eq!(refused.to_string(), "\u{201c}Walk\u{201d} is open in another window.");
    assert!(free(&walk).is_err() && all_free(&dir).is_err(), "and the folder it is in");
    assert!(Hold::take(&dir.join("Run.tsproj")).is_ok(), "another project is free");
    drop(other);
    // (the file the other window left behind keeps nobody out)
    assert!(all_free(&dir).is_ok() && Hold::take(&walk).is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A window that closes as another asks for its project is waited for.
#[test]
fn a_window_closing_is_waited_for() {
    let dir = scratch("closing");
    let walk = dir.join("Walk.tsproj");
    let other = open_in_another_window(&walk);
    let closing = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        drop(other);
    });
    assert!(Hold::take(&walk).is_ok());
    closing.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A window that only finishes a project's file (it was left there, the app perhaps closed) is asked
/// for the project and waited for, longer than one that has it open; one that has it open never is.
#[test]
fn a_window_that_only_finishes_a_project_is_asked_for_it() {
    let dir = scratch("asked");
    let walk = dir.join("Walk.tsproj");
    for wants in [|p: &Path| Hold::take(p).map(|_| ()), |p: &Path| free(p), |p: &Path| all_free(p.parent().unwrap())] {
        let (other, asked) = (open_in_another_window(&walk), lent_of(&walk));
        std::fs::write(&asked, b"").unwrap();
        let finishing = std::thread::spawn(move || {
            while asked.exists() {
                std::thread::sleep(AGAIN);
            }
            // (the disk waited for)
            std::thread::sleep(ENDING * 2);
            drop(other);
        });
        let got = wants(&walk);
        assert!(got.is_ok(), "{got:?}");
        finishing.join().unwrap();
    }
    let other = open_in_another_window(&walk);
    assert!(Hold::take(&walk).is_err() && free(&walk).is_err());
    drop(other);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Where no lock can be made (here the folder isn't there), a project opens as ever.
#[test]
fn a_project_opens_where_no_lock_can_be_made() {
    let nowhere = scratch("nowhere").join("gone").join("Walk.tsproj");
    assert!(Hold::take(&nowhere).is_ok() && free(&nowhere).is_ok());
}

/// The other app of [`the_system_lets_go_of_a_project_as_its_app_dies`]: holds the project named
/// in the environment until it is ended. Nothing by itself.
#[test]
fn another_app_holding_a_project() {
    let Some(project) = std::env::var_os("TOONCRAFT_TEST_HOLDS") else { return };
    let _hold = Hold::take(Path::new(&project)).unwrap();
    std::fs::write(Path::new(&project).with_extension("ready"), b"").unwrap();
    std::thread::sleep(Duration::from_secs(60));
}

/// Another app has the project open: it is refused here. That app killed (its lock's file left
/// behind), the project is free.
#[test]
fn the_system_lets_go_of_a_project_as_its_app_dies() {
    let dir = scratch("dies");
    let walk = dir.join("Walk.tsproj");
    let mut app = std::process::Command::new(std::env::current_exe().unwrap());
    app.args(["--exact", "held::tests::another_app_holding_a_project"]).env("TOONCRAFT_TEST_HOLDS", &walk);
    app.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut app, 0x0800_0000); // no window
    let mut app = app.spawn().unwrap();
    let until = Instant::now() + Duration::from_secs(30);
    while !walk.with_extension("ready").exists() && Instant::now() < until {
        std::thread::sleep(AGAIN);
    }
    let while_open = Hold::take(&walk).map(|_| ());
    app.kill().unwrap();
    app.wait().unwrap();
    assert!(matches!(while_open, Err(FileError::OpenElsewhere { .. })), "{while_open:?}");
    assert!(lock_of(&walk).is_file(), "killed: nobody took the file away");
    assert!(Hold::take(&walk).is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two windows, one project: the second can't open it, so it saves nothing over it. A window that
/// has it holds it until it leaves it (or the app ends).
#[test]
fn a_second_window_never_saves_over_the_project_the_first_has_open() {
    let dir = scratch("session");
    let library = crate::library::ProjectLibrary::new(dir.join("projects").to_string_lossy().into_owned());
    let config = crate::library::ProjectConfig { name: "Walk".into(), ..crate::library::default_project_config() };
    let path = library.create(config).unwrap();
    let walk = PathBuf::from(&path);
    let whole = std::fs::read(&walk).unwrap();
    let session = crate::Session::new();

    let other = open_in_another_window(&walk);
    assert!(matches!(session.open_project(path.clone()), Err(FileError::OpenElsewhere { .. })));
    assert_eq!(session.project_path(), None);
    assert!(!session.save().unwrap());
    assert_eq!(std::fs::read(&walk).unwrap(), whole);
    drop(other);

    session.open_project(path.clone()).unwrap();
    assert!(lock_of(&walk).is_file());
    session.open_project(path.clone()).unwrap();
    session.close_project().unwrap();
    assert!(!lock_of(&walk).exists(), "left: another window may open it");
    session.open_project(path).unwrap();
    session.app_ends();
    assert!(!lock_of(&walk).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// On Android two windows of the app would be two sessions of one process, which share their
/// holds: the system never makes a second one, its one activity being its task's alone.
#[test]
fn android_has_one_window_of_the_app() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../android/app/src/main/AndroidManifest.xml");
    let manifest = std::fs::read_to_string(manifest).unwrap();
    assert_eq!(manifest.matches("<activity\n").count() + manifest.matches("<activity ").count(), 1);
    assert_eq!(manifest.matches("android:launchMode=\"singleTask\"").count(), 1);
    for more in ["documentLaunchMode", "MULTI_INSTANCE"] {
        assert!(!manifest.contains(more), "{more}");
    }
}
