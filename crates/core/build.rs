//! The app's version, the one number a release is tagged with (tooncraft.version in
//! android/gradle.properties: the Android app's version name, the desktop app's and its packages'),
//! given to the core's code as TOONCRAFT_VERSION, so the Help card and the log say the version
//! the app was released as. The crates' own version in Cargo.toml isn't the app's.
//!
//! And `$OUT_DIR/app_api.rs`: the generated part of plugins' app API (see `build_app_api.rs`).

use std::path::{Path, PathBuf};

#[path = "build_app_api.rs"]
mod app_api;

fn main() {
    // (the folder it runs for, not the one it was compiled in: a build cache may hand it on from another
    // checkout, gone since, and the version was then the crates' own)
    let crate_dir = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from).unwrap_or_default();
    let properties = crate_dir.join("../../android/gradle.properties");
    println!("cargo:rerun-if-changed={}", properties.display());
    // a nightly's version (<version>-nightly.<date>.<n>), which the release workflow and the
    // Android build give as TOONCRAFT_APP_VERSION, else gradle.properties'
    println!("cargo:rerun-if-env-changed=TOONCRAFT_APP_VERSION");
    let version = std::env::var("TOONCRAFT_APP_VERSION")
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .or_else(|| {
            std::fs::read_to_string(&properties)
                .ok()
                .and_then(|text| {
                    text.lines().find_map(|l| l.trim().strip_prefix("tooncraft.version=").map(str::to_owned))
                })
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        })
        .unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").unwrap_or_default());
    println!("cargo:rustc-env=TOONCRAFT_VERSION={version}");
    // the methods plugins may call, read from the source: made again as it changes
    println!("cargo:rerun-if-changed=src");
    if let Some(out) = std::env::var_os("OUT_DIR") {
        app_api::write(Path::new("src"), &PathBuf::from(out).join("app_api.rs"));
    }
}
