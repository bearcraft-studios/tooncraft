//! The lines that tell the way from the pen to the screen (see `applog::stroke_lag`,
//! `applog::on_screen` and `applog::touch_ring`) are the same in every build people run: looked
//! for in the sources and the builds' settings, as no test can build a release itself.

/// Every build people run logs the same lines (releases, nightlies and debug builds alike, on
/// Android, Windows, macOS and Linux): nothing of the lines of the way from the pen to the screen
/// is behind a debug build's switch, in the core or in the apps' code reaching it; the core the
/// Android app carries is built for release in its debug builds too, and the desktop's releases
/// with no lines of the log left out; the logs take these lines in at their level (the core's on Android,
/// the desktop's own); the Android release's shrinking keeps the bindings the Kotlin side reaches
/// the core through (its input with each event's age, the crash's and the thread's watch); and the
/// ages the Android app hands over are measured from the system's own times of its events.
#[test]
fn every_build_logs_the_same_lines() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |path: &str| {
        std::fs::read_to_string(root.join(path)).unwrap_or_else(|e| panic!("{path}: {e}")).replace("\r\n", "\n")
    };
    for path in [
        "crates/core/src/applog.rs",
        "crates/core/src/applog/stroke_lag.rs",
        "crates/core/src/applog/on_screen.rs",
        "crates/core/src/applog/touch_ring.rs",
        "crates/core/src/applog/input.rs",
        "crates/core/src/applog/notes.rs",
        "crates/core/src/applog/runs.rs",
        "crates/core/src/window.rs",
        "crates/core/src/render.rs",
        "crates/core/src/touch.rs",
        "crates/core/src/lib.rs",
    ] {
        let code = read(path);
        for gate in ["debug_assertions", "cfg(debug", "feature = \"debug", "log_enabled!"] {
            assert!(!code.contains(gate), "{path} has {gate}");
        }
    }
    // the lines, at the log's level
    let lines = read("crates/core/src/applog/stroke_lag.rs");
    assert!(lines.contains("samples queued at the lift, all laid"));
    assert!(lines.contains("\"event to app {}\"") && lines.contains("\"{} to screen {}\""));
    assert!(
        read("crates/core/src/applog/input.rs").contains("StrokeEnd::Lifted => note_with(log::Level::Info, STROKE")
    );
    assert!(read("crates/core/src/applog/touch_ring.rs").contains("log::info!(target: \"touches\""));
    let applog = read("crates/core/src/applog.rs");
    assert!(applog.contains("log::set_max_level(log::LevelFilter::Info)") && applog.contains("<= log::Level::Info"));
    assert!(
        read("crates/core/src/lib.rs").contains("fn log_level() -> log::LevelFilter {\n    log::LevelFilter::Info")
    );
    let desktop_log = read("desktop/src/logfile.rs");
    assert!(desktop_log.contains("default_filter_or(\"info\")"));
    // (the desktop's build said in the log's head, its one look at the switch)
    assert_eq!(desktop_log.matches("debug_assertions").count(), 1);
    assert!(desktop_log.contains("if cfg!(debug_assertions) { \"debug\" } else { \"release\" }"));
    // each frame's showing worked out on Android whatever the build
    let render = read("crates/core/src/render.rs");
    assert!(render.contains("let refreshes = crate::window::Refreshes::start();"));
    assert!(render.contains("shared.frame_shown(&gathered, started.elapsed(), shows);"));
    // the Android app's core built for release in every variant; the release workflow's and the
    // desktop packages' builds with no flags of their own
    let gradle = read("android/app/build.gradle.kts");
    assert!(gradle.contains("\"build\", \"--release\", \"-p\", \"tooncraft-core\""), "the Android app's core");
    let release = read(".github/workflows/release.yml");
    assert!(release.contains(":app:assembleRelease"));
    assert!(!release.contains("debug-assertions") && !release.contains("RUSTFLAGS"), "release.yml's flags");
    for path in ["packaging/windows/package.ps1", "packaging/linux/package.sh", "packaging/macos/package.sh"] {
        let script = read(path);
        assert!(script.contains("cargo build --release --locked -p tooncraft-desktop"), "{path}");
        assert!(!script.contains("debug-assertions"), "{path}");
    }
    let workspace = read("Cargo.toml");
    assert!(!workspace.contains("debug-assertions"), "the workspace's profiles");
    // and no crate among them has the log's lines left out as it is built (the `log` crate's
    // `release_max_level_...`: what this very build lets through, run with --release too)
    let lets_through = log::STATIC_MAX_LEVEL;
    assert!(lets_through >= log::LevelFilter::Info, "{lets_through}");
    for path in ["Cargo.toml", "crates/core/Cargo.toml", "desktop/Cargo.toml"] {
        assert!(!read(path).contains("max_level_"), "{path}");
    }
    // the Android release's shrinking keeps the bindings (and JNA, which finds them)
    let rules = read("android/app/proguard-rules.pro");
    assert!(rules.contains("-keep class io.github.artcraftandroid.tooncraft.core.** { *; }"), "{rules}");
    assert!(rules.contains("-keep class com.sun.jna.** { *; }"), "{rules}");
    assert!(
        gradle.contains(
            "proguardFiles(getDefaultProguardFile(\"proguard-android-optimize.txt\"), \"proguard-rules.pro\")"
        )
    );
    // nothing on the Android app's side that reaches the core's lines is for debug builds alone
    let kotlin = "android/app/src/main/java/io/github/artcraftandroid/tooncraft";
    for file in ["canvas/CanvasSurfaceView.kt", "MainThreadWatch.kt", "RunLog.kt", "MainActivity.kt"] {
        assert!(!read(&format!("{kotlin}/{file}")).contains("BuildConfig.DEBUG"), "{file}");
    }
    // each sample's age is the system's own time of it, against its clock now (nanoseconds from
    // Android 14, milliseconds before), handed over with the sample
    let canvas = read(&format!("{kotlin}/canvas/CanvasSurfaceView.kt"));
    for said in [
        "val at = if (own) e.eventTimeNanos else e.getHistoricalEventTimeNanos(h)",
        "val at = if (own) e.eventTime else e.getHistoricalEventTime(h)",
        "System.nanoTime() else SystemClock.uptimeMillis()",
        "vm.session.pointerNow(id, phase, kind, x, y, pressure, radius, tilt, orientation, ago + more)",
        "vm.session.pointerMoves(id.toULong(), pointer, samples)",
    ] {
        assert!(canvas.contains(said), "CanvasSurfaceView.kt: {said}");
    }
}
