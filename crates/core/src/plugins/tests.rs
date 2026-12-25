//! The plugin system end to end: files checked and kept, plugins run under their limits,
//! Restricted mode and safe mode, settings kept across starts, and each door, through modules
//! written out here as a plugin would be built.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tooncraft_engine::projfile::ZipWriter;

use super::host::tests::{START_AND_MESSAGE, module};
use super::*;
use crate::Session;

/// A folder of its own for one test.
pub(crate) fn store(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tooncraft-plugins-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

pub(crate) fn manifest(id: &str, version: &str) -> Value {
    json!({
        "id": id, "name": "Test plugin", "version": version, "minAppVersion": "0.0.1", "api": 1,
        "author": "Jane", "description": "A plugin for the tests."
    })
}

/// A plugin file of `manifest`, `code` and `extra` files.
pub(crate) fn package_of(manifest: &Value, code: &[u8], extra: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new(0);
    zip.file("manifest.json", manifest.to_string().as_bytes());
    zip.file("plugin.wasm", code);
    for (name, data) in extra {
        zip.file(name, data);
    }
    zip.finish()
}

/// One thing a scripted plugin does: a call, or pixels written.
pub(crate) enum Do {
    Call(&'static str, Value),
    Pixels(u64, [i32; 4], Vec<u8>),
}

/// A module that does `start` as it starts and `each` for every message, keeping every message it
/// is sent under the storage key `last`.
pub(crate) fn scripted(start: &[Do], each: &[Do]) -> Vec<u8> {
    scripted_with_job(start, each, None)
}

/// [`scripted`], with a background job's export doing `job` (then 0) if there is one.
pub(crate) fn scripted_with_job(start: &[Do], each: &[Do], job: Option<&[Do]>) -> Vec<u8> {
    let mut data = String::new();
    let mut at = 1024_usize;
    let mut place = |bytes: &[u8], data: &mut String| -> (usize, usize) {
        let here = at;
        let escaped: String = bytes.iter().map(|b| format!("\\{b:02x}")).collect();
        data.push_str(&format!("(data (i32.const {here}) \"{escaped}\")\n"));
        at += bytes.len().max(1);
        (here, bytes.len())
    };
    let mut body = |list: &[Do], data: &mut String| -> String {
        let mut out = String::new();
        for d in list {
            match d {
                Do::Call(method, args) => {
                    let (m, ml) = place(method.as_bytes(), data);
                    let (a, al) = place(args.to_string().as_bytes(), data);
                    out.push_str(&format!(
                        "(drop (call $call (i32.const {m}) (i32.const {ml}) (i32.const {a}) (i32.const {al})))\n"
                    ));
                }
                Do::Pixels(layer, [x, y, w, h], pixels) => {
                    let (p, _) = place(pixels, data);
                    out.push_str(&format!(
                        "(drop (call $write (i64.const {layer}) (i32.const {x}) (i32.const {y}) (i32.const {w}) (i32.const {h}) (i32.const {p})))\n"
                    ));
                }
            }
        }
        out
    };
    let starting = body(start, &mut data);
    let every = body(each, &mut data);
    let job = match job {
        Some(job) => format!(
            "(func (export \"tooncraft_job\") (param $at i32) (param $len i32) (result i32)
{}(i32.const 0))",
            body(job, &mut data)
        ),
        None => String::new(),
    };
    let prefix = br#"{"key":"last","value":"#;
    let (p, pl) = place(prefix, &mut data);
    let (m, ml) = place(b"storage.set", &mut data);
    wat::parse_str(format!(
        r#"(module
            (import "tooncraft@1" "call" (func $call (param i32 i32 i32 i32) (result i32)))
            (import "tooncraft@1" "write_pixels" (func $write (param i64 i32 i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 4)
            (global $next (mut i32) (i32.const 131072))
            {data}
            (func (export "tooncraft_alloc") (param $n i32) (result i32)
                (local $at i32)
                (local.set $at (global.get $next))
                (global.set $next (i32.add (global.get $next) (local.get $n)))
                (local.get $at))
            (func (export "tooncraft_start") (result i32)
                {starting}
                (i32.const 0))
            (func (export "tooncraft_message") (param $at i32) (param $len i32) (result i32)
                (local $to i32)
                ;; the message kept: the prefix, the message, a closing brace, past what is allocated
                (local.set $to (i32.const 200000))
                (memory.copy (local.get $to) (i32.const {p}) (i32.const {pl}))
                (memory.copy (i32.add (local.get $to) (i32.const {pl})) (local.get $at) (local.get $len))
                (i32.store8 (i32.add (i32.add (local.get $to) (i32.const {pl})) (local.get $len)) (i32.const 125))
                (drop (call $call (i32.const {m}) (i32.const {ml}) (local.get $to) (i32.add (local.get $len) (i32.const {pl_1}))))
                ;; the allocations of the message let go of
                (global.set $next (i32.const 131072))
                {every}
                (i32.const 0))
            {job})"#,
        pl_1 = pl + 1,
    ))
    .unwrap()
}

/// Waits up to `most` for `ready`.
pub(crate) fn wait_for(most: Duration, mut ready: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + most;
    while Instant::now() < until {
        if ready() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    ready()
}

/// The last message plugin `id` kept, if it kept one.
pub(crate) fn last_message(plugins: &Plugins, id: &str) -> Option<Value> {
    let host = plugins.host(id)?;
    let kept = host.kept.lock().ok()?;
    kept.storage.get("last").cloned()
}

/// Plugins in a folder of their own, with Restricted mode off (as for someone who imported
/// plugins before), none bundled.
pub(crate) fn open(name: &str) -> (Arc<Plugins>, PathBuf) {
    let dir = store(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("restricted"), "off").unwrap();
    (Plugins::kept_in(Some(dir.clone()), &[]), dir)
}

/// `code` imported as plugin `id` and turned on, and a session it works on.
fn running(name: &str, id: &str, code: &[u8]) -> (Arc<Plugins>, Arc<Session>, PathBuf) {
    let (plugins, dir) = open(name);
    assert_eq!(plugins.install(package_of(&manifest(id, "1.0.0"), code, &[])), None);
    let session = Session::with_canvas(64, 48, 24);
    session.use_plugins(Arc::clone(&plugins));
    assert_eq!(plugins.set_on(id.into(), true), None);
    assert!(wait_for(Duration::from_secs(10), || plugins
        .host(id)
        .is_some_and(|h| h.handled.load(std::sync::atomic::Ordering::Relaxed) == 0)));
    (plugins, session, dir)
}

#[test]
fn a_manifest_holds_up_or_is_refused_with_why() {
    use package::{Refusal, read_manifest};
    let good = manifest("jane.grid-tools", "1.2.0");
    let read = read_manifest(good.to_string().as_bytes(), Vec::new()).unwrap();
    assert_eq!((read.id.as_str(), read.version.as_str(), read.api), ("jane.grid-tools", "1.2.0", 1));
    // fields this app doesn't know are passed over
    let mut more = good.clone();
    more["sparkles"] = json!(true);
    more["authorUrl"] = json!("https://example.com");
    more["repo"] = json!("jane/grid-tools");
    assert!(read_manifest(more.to_string().as_bytes(), Vec::new()).is_ok());
    let refused = |change: &dyn Fn(&mut Value)| {
        let mut m = good.clone();
        change(&mut m);
        read_manifest(m.to_string().as_bytes(), Vec::new()).unwrap_err()
    };
    assert_eq!(refused(&|m| m["id"] = json!("Jane.Grid")), Refusal::Described);
    assert_eq!(refused(&|m| m["id"] = json!("tooncraft.mine")), Refusal::Described);
    assert_eq!(refused(&|m| m["version"] = json!("1.2")), Refusal::Described);
    assert_eq!(refused(&|m| m["name"] = json!("")), Refusal::Described);
    assert_eq!(refused(&|m| m["name"] = json!("Grid\u{202E}Tools")), Refusal::Described);
    assert_eq!(refused(&|m| m["description"] = json!("x".repeat(201))), Refusal::Described);
    assert_eq!(refused(&|m| m["authorUrl"] = json!("ftp://example.com")), Refusal::Described);
    assert_eq!(refused(&|m| m["repo"] = json!("not a repo")), Refusal::Described);
    assert_eq!(refused(&|m| m["api"] = json!(0)), Refusal::Described);
    assert_eq!(refused(&|m| m["api"] = json!(2)), Refusal::Newer);
    assert_eq!(refused(&|m| m["minAppVersion"] = json!("99.0.0")), Refusal::Newer);
    assert_eq!(
        refused(&|m| {
            m.as_object_mut().unwrap().remove("author");
        }),
        Refusal::Described
    );
    assert_eq!(read_manifest(b"not json", Vec::new()).unwrap_err(), Refusal::Described);
}

#[test]
fn good_files_go_in_and_bad_ones_are_refused_with_why() {
    let (plugins, dir) = open("import");
    let code = module(START_AND_MESSAGE);
    let good =
        package_of(&manifest("jane.good", "1.0.0"), &code, &[("assets/a.txt", b"hello"), ("README.md", b"# Hi")]);
    let offer = plugins.inspect(good.clone());
    assert_eq!(offer.refused, None);
    assert!(offer.message.contains("Version 1.0.0 by Jane") && offer.message.contains("anything ToonCraft can do"));
    let started = Instant::now();
    assert_eq!(plugins.install(good), None);
    let import_ms = started.elapsed().as_secs_f64() * 1000.0;
    let listed = plugins.plugins();
    assert_eq!(listed.len(), 1);
    assert!(!listed[0].on && !listed[0].bundled && listed[0].access.contains("From outside"));
    assert!(dir.join("jane.good/1.0.0/plugin.wasm").is_file() && dir.join("jane.good/1.0.0/files.json").is_file());
    println!("imported a 2-file plugin in {import_ms:.1} ms");
    let why = |bytes: Vec<u8>| plugins.install(bytes).unwrap_or_default();
    // not a zip, damaged, too big
    assert_eq!(why(b"hello".to_vec()), "This isn't a ToonCraft plugin.");
    assert_eq!(why(vec![0; package::MOST_FILE + 1]), "This plugin is too big to import.");
    // a path out of its folder, a duplicate told apart only by case
    let escape = package_of(&manifest("jane.bad", "1.0.0"), &code, &[("../evil.txt", b"x")]);
    let said = why(escape);
    assert!(said == "This plugin file isn't safe to open." || said == "This isn't a ToonCraft plugin.", "{said}");
    let absolute = package_of(&manifest("jane.bad", "1.0.0"), &code, &[("/evil.txt", b"x")]);
    assert!(!why(absolute).is_empty());
    let hidden = package_of(&manifest("jane.bad", "1.0.0"), &code, &[("assets/.hidden", b"x")]);
    assert_eq!(why(hidden), "This plugin file isn't safe to open.");
    let twice = package_of(&manifest("jane.bad", "1.0.0"), &code, &[("A.txt", b"x"), ("a.txt", b"y")]);
    assert_eq!(why(twice), "This plugin file isn't safe to open.");
    // a bomb: a megabyte of zeros deflated to almost nothing
    let bomb = {
        let zeros = vec![0_u8; 1 << 20];
        let packed = miniz_oxide::deflate::compress_to_vec(&zeros, 10);
        deflated_zip(
            &[
                ("manifest.json", manifest("jane.bomb", "1.0.0").to_string().into_bytes(), false),
                ("plugin.wasm", code.clone(), false),
                ("big.bin", zeros, true),
            ],
            &packed,
        )
    };
    assert_eq!(why(bomb), "This plugin file isn't safe to open.");
    // no code, the app's own list inside it, code that can't run, another app's
    let mut zip = ZipWriter::new(0);
    zip.file("manifest.json", manifest("jane.nocode", "1.0.0").to_string().as_bytes());
    assert_eq!(why(zip.finish()), "This plugin describes itself wrongly.");
    let listed_inside = package_of(&manifest("jane.bad", "1.0.0"), &code, &[("files.json", b"[]")]);
    assert_eq!(why(listed_inside), "This plugin describes itself wrongly.");
    assert_eq!(
        why(package_of(&manifest("jane.bad", "1.0.0"), b"\0asm junk", &[])),
        "This plugin's code can't run in ToonCraft."
    );
    // a module under another app's names, naming no apps: that app's alone
    let theirs = named_module("procraft");
    assert_eq!(
        why(package_of(&manifest("jane.bad", "1.0.0"), &theirs, &[])),
        "This plugin is made for another app, not ToonCraft."
    );
    let mut zip = ZipWriter::new(0);
    zip.file("craft-extension.json", b"{}");
    assert_eq!(why(zip.finish()), "This plugin is made for another app, not ToonCraft.");
    // a manifest asking for a newer app
    let mut newer = manifest("jane.newer", "1.0.0");
    newer["api"] = json!(7);
    assert_eq!(why(package_of(&newer, &code, &[])), "This plugin needs a newer ToonCraft.");
    // an older copy of one imported
    assert_eq!(
        why(package_of(&manifest("jane.good", "0.9.0"), &code, &[])),
        "A newer version of this plugin is already imported."
    );
    // a newer one takes its place, keeping what it kept beside it
    std::fs::create_dir_all(dir.join("jane.good/data")).unwrap();
    std::fs::write(dir.join("jane.good/data/x.txt"), b"kept").unwrap();
    assert_eq!(plugins.install(package_of(&manifest("jane.good", "1.1.0"), &code, &[])), None);
    assert!(!dir.join("jane.good/1.0.0").exists() && dir.join("jane.good/1.1.0").is_dir());
    assert_eq!(std::fs::read(dir.join("jane.good/data/x.txt")).unwrap(), b"kept");
    assert_eq!(plugins.plugins().len(), 1);
    // a kept plugin whose files changed on the disk counts as absent
    std::fs::write(dir.join("jane.good/1.1.0/plugin.wasm"), b"changed").unwrap();
    assert!(Plugins::kept_in(Some(dir.clone()), &[]).plugins().is_empty());
    // removed, it goes with all it kept
    assert!(plugins.remove("jane.good".into()));
    assert!(plugins.plugins().is_empty() && !dir.join("jane.good").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A zip of `entries` (name, bytes, deflated); a deflated entry's bytes are `packed`.
fn deflated_zip(entries: &[(&str, Vec<u8>, bool)], packed: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data, deflated) in entries {
        let local = out.len() as u32;
        let crc = tooncraft_engine::projfile::zip::crc32(data);
        let (method, body): (u16, &[u8]) = if *deflated { (8, packed) } else { (0, data) };
        let head = |h: &mut Vec<u8>, sig: u32| {
            h.extend_from_slice(&sig.to_le_bytes());
            if sig == 0x0201_4B50 {
                h.extend_from_slice(&20u16.to_le_bytes());
            }
            h.extend_from_slice(&20u16.to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes());
            h.extend_from_slice(&method.to_le_bytes());
            h.extend_from_slice(&[0; 4]);
            h.extend_from_slice(&crc.to_le_bytes());
            h.extend_from_slice(&(body.len() as u32).to_le_bytes());
            h.extend_from_slice(&(data.len() as u32).to_le_bytes());
            h.extend_from_slice(&(name.len() as u16).to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes());
        };
        head(&mut out, 0x0403_4B50);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(body);
        head(&mut central, 0x0201_4B50);
        // the comment's length, the disk, the internal and the external attributes
        central.extend_from_slice(&[0; 6]);
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&local.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let at = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&at.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// Plugin `id` stopped by itself, its card saying why.
fn stopped_with(plugins: &Plugins, id: &str, most: Duration) -> Option<String> {
    let stopped = wait_for(most, || plugins.host(id).is_none());
    if !stopped {
        return None;
    }
    plugins.plugins().into_iter().find(|p| p.id == id).and_then(|p| p.problem)
}

#[test]
fn a_runaway_plugin_is_stopped_at_its_steps_and_says_why() {
    let spin = module(
        r#"(func (export "tooncraft_start") (result i32) i32.const 0)
           (func (export "tooncraft_message") (param i32 i32) (result i32) (loop $l (br $l)) i32.const 0)"#,
    );
    let (plugins, _session, dir) = running("runaway", "jane.spin", &spin);
    let started = Instant::now();
    assert!(
        plugins.run_command("jane.spin:none".into(), String::new()) || {
            // (it registered no command: a message of any kind does)
            plugins.host("jane.spin").unwrap().post(json!({ "type": "command", "command": "x" }));
            true
        }
    );
    let why = stopped_with(&plugins, "jane.spin", Duration::from_secs(60));
    let took = started.elapsed();
    assert_eq!(why.as_deref(), Some("Switched off: it took too long."));
    // the interpreter's 4,000,000,000 steps, or 20 s of them, whichever comes first
    assert!(took < host::MOST_MESSAGE_TIME + Duration::from_secs(10), "{took:?}");
    println!(
        "a runaway message was stopped after {:.2} s (the limit: {} steps or {} s)",
        took.as_secs_f64(),
        host::MESSAGE_FUEL,
        host::MOST_MESSAGE_TIME.as_secs()
    );
    // off for good, until turned on again
    assert!(!plugins.plugins()[0].on);
    let kept = Plugins::kept_in(Some(dir.clone()), &[]);
    assert!(!kept.plugins()[0].on && kept.running_count() == 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plugin_that_crashes_asks_too_much_memory_or_makes_no_sense_is_stopped() {
    let (plugins, dir) = open("crashes");
    let crash = module(
        r#"(func (export "tooncraft_start") (result i32) i32.const 0)
           (func (export "tooncraft_message") (param i32 i32) (result i32) unreachable)"#,
    );
    let greedy = wat::parse_str(
        r#"(module (memory (export "memory") 1)
            (func (export "tooncraft_alloc") (param i32) (result i32) i32.const 0)
            (func (export "tooncraft_start") (result i32)
                (drop (memory.grow (i32.const 8200))) i32.const 0)
            (func (export "tooncraft_message") (param i32 i32) (result i32) i32.const 0))"#,
    )
    .unwrap();
    let nonsense = module(
        r#"(func (export "tooncraft_start") (result i32) i32.const 7)
           (func (export "tooncraft_message") (param i32 i32) (result i32) i32.const 0)"#,
    );
    for (id, code) in [("jane.crash", &crash), ("jane.greedy", &greedy), ("jane.nonsense", &nonsense)] {
        assert_eq!(plugins.install(package_of(&manifest(id, "1.0.0"), code, &[])), None);
        assert_eq!(plugins.set_on(id.into(), true), None);
    }
    if let Some(h) = plugins.host("jane.crash") {
        h.post(json!({ "type": "command", "command": "x" }));
    }
    let five = Duration::from_secs(30);
    assert_eq!(stopped_with(&plugins, "jane.crash", five).as_deref(), Some("Switched off: it crashed."));
    assert_eq!(
        stopped_with(&plugins, "jane.greedy", five).as_deref(),
        Some("Switched off: it asked for too much memory.")
    );
    assert_eq!(
        stopped_with(&plugins, "jane.nonsense", five).as_deref(),
        Some("Switched off: it gave an answer that makes no sense.")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The interface's utilities (the shared host's, with the app's picture decoder): a module that
/// starts only if a packed text unpacks and a PNG decodes to its size through them runs.
#[test]
fn a_plugin_unpacks_and_decodes_pictures_through_the_apps_utilities() {
    let (plugins, dir) = open("utilities");
    let packed = miniz_oxide::deflate::compress_to_vec(b"tooncraft!", 6);
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(3, 2, image::Rgba([1, 2, 3, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let escaped = |bytes: &[u8]| bytes.iter().map(|b| format!("\\{b:02x}")).collect::<String>();
    let text = format!(
        r#"(module
        (import "tooncraft@1" "inflate" (func $inflate (param i32 i32 i32) (result i32)))
        (import "tooncraft@1" "decode_image" (func $decode (param i32 i32) (result i64)))
        (import "tooncraft@1" "read_answer" (func $read (param i32) (result i32)))
        (memory (export "memory") 2)
        (data (i32.const 64) "{packed}")
        (data (i32.const 1024) "{png}")
        (func (export "tooncraft_alloc") (param i32) (result i32) (i32.const 16384))
        (func (export "tooncraft_start") (result i32)
            (if (i32.ne (call $inflate (i32.const 64) (i32.const {packed_len}) (i32.const 0)) (i32.const 10))
                (then (return (i32.const 7))))
            (drop (call $read (i32.const 8192)))
            (if (i32.ne (i32.load8_u (i32.const 8201)) (i32.const 33)) (then (return (i32.const 7))))
            (if (i64.ne (call $decode (i32.const 1024) (i32.const {png_len})) (i64.const 0x200000003))
                (then (return (i32.const 7))))
            (i32.const 0))
        (func (export "tooncraft_message") (param i32 i32) (result i32) i32.const 0))"#,
        packed = escaped(&packed),
        packed_len = packed.len(),
        png = escaped(&png),
        png_len = png.len(),
    );
    let code = wat::parse_str(&text).unwrap();
    assert_eq!(plugins.install(package_of(&manifest("jane.utilities", "1.0.0"), &code, &[])), None);
    assert_eq!(plugins.set_on("jane.utilities".into(), true), None);
    assert!(wait_for(Duration::from_secs(10), || plugins.host("jane.utilities").is_some()));
    assert_eq!(stopped_with(&plugins, "jane.utilities", Duration::from_millis(1500)), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn restricted_mode_refuses_plugins_from_outside_and_lets_the_apps_own_run() {
    let dir = store("restricted");
    let code = module(START_AND_MESSAGE);
    let own = package_of(&manifest("jane.own", "1.0.0"), &code, &[]);
    let bundled: Vec<(&str, &[u8])> = vec![("own", own.as_slice())];
    let plugins = Plugins::kept_in(Some(dir.clone()), &bundled);
    // a new install: on; the app's own added, off
    assert!(plugins.restricted());
    let listed = plugins.plugins();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].bundled && !listed[0].on && listed[0].access.starts_with("Comes with ToonCraft"));
    // one from outside imports, but can't go on
    let outside = package_of(&manifest("jane.outside", "1.0.0"), &code, &[]);
    assert!(plugins.inspect(outside.clone()).message.contains("Restricted mode is on"));
    assert_eq!(plugins.install(outside), None);
    assert_eq!(plugins.set_on("jane.outside".into(), true).as_deref(), Some(RESTRICTED_NOTE));
    assert!(plugins.host("jane.outside").is_none());
    // the app's own runs
    assert_eq!(plugins.set_on("jane.own".into(), true), None);
    assert!(wait_for(Duration::from_secs(10), || plugins.host("jane.own").is_some()));
    // off: what was asked for starts; on again: it stops at once, and is held
    assert!(plugins.set_restricted(false));
    assert!(wait_for(Duration::from_secs(10), || plugins.host("jane.outside").is_some()));
    assert!(plugins.set_restricted(true));
    assert!(wait_for(Duration::from_secs(10), || plugins.host("jane.outside").is_none()));
    assert!(plugins.host("jane.own").is_some());
    let card = plugins.plugins().into_iter().find(|p| p.id == "jane.outside").unwrap();
    assert_eq!(card.problem.as_deref(), Some(RESTRICTED_NOTE));
    // a file of someone's own over the app's plugin counts as from outside, until the app's is back
    let changed = package_of(&manifest("jane.own", "1.0.1"), &code, &[("README.md", b"mine")]);
    assert_eq!(plugins.install(changed), None);
    assert!(wait_for(Duration::from_secs(10), || plugins.host("jane.own").is_none()));
    assert!(!plugins.plugins().into_iter().find(|p| p.id == "jane.own").unwrap().bundled);
    // kept across a start
    plugins.stop_all();
    let again = Plugins::kept_in(Some(dir.clone()), &bundled);
    assert!(again.restricted());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn someone_who_had_plugins_before_finds_restricted_mode_off() {
    let dir = store("restricted-before");
    let code = module(START_AND_MESSAGE);
    {
        let plugins = Plugins::kept_in(Some(dir.clone()), &[]);
        assert!(plugins.set_restricted(false));
        assert_eq!(plugins.install(package_of(&manifest("jane.had", "1.0.0"), &code, &[])), None);
    }
    // as an install from before the mode came in: no note of it
    std::fs::remove_file(dir.join("restricted")).unwrap();
    let plugins = Plugins::kept_in(Some(dir.clone()), &[]);
    assert!(!plugins.restricted());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn safe_mode_holds_the_plugins_running_when_the_app_ended_until_it_asks() {
    let (plugins, dir) = open("safe");
    let code = module(START_AND_MESSAGE);
    assert_eq!(plugins.install(package_of(&manifest("jane.safe", "1.0.0"), &code, &[])), None);
    plugins.set_foreground(true);
    assert_eq!(plugins.set_on("jane.safe".into(), true), None);
    assert!(wait_for(Duration::from_secs(10), || plugins.host("jane.safe").is_some()));
    assert_eq!(std::fs::read_to_string(dir.join("live")).unwrap(), "jane.safe");
    // the app killed: the note stays; the next start asks and holds it
    drop(plugins);
    let next = Plugins::kept_in(Some(dir.clone()), &[]);
    let offer = next.safe_mode_offer().unwrap();
    assert_eq!(offer.ids, ["jane.safe"]);
    assert!(offer.message.contains("closed unexpectedly") && offer.message.contains("Test plugin"));
    assert!(next.host("jane.safe").is_none());
    next.answer_safe_mode(true);
    assert!(next.host("jane.safe").is_none() && !next.plugins()[0].on);
    // gone to the background as it should: no note
    next.set_foreground(true);
    assert_eq!(next.set_on("jane.safe".into(), true), None);
    assert!(wait_for(Duration::from_secs(10), || next.host("jane.safe").is_some()));
    next.set_foreground(false);
    assert!(!dir.join("live").exists());
    next.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plugins_own_folder_is_all_its_files_reach() {
    let (plugins, session, dir) = running("files", "jane.files", &module(START_AND_MESSAGE));
    let host = plugins.host("jane.files").unwrap();
    let mut state = host::HostState::bare(host);
    let call = |state: &mut host::HostState, method: &str, args: Value| api::call(state, method, args);
    assert!(call(&mut state, "files.write", json!({ "path": "notes/a.txt", "data": api::base64(b"hi") })).is_ok());
    assert_eq!(call(&mut state, "files.read", json!({ "path": "notes/a.txt" })).unwrap()["data"], api::base64(b"hi"));
    assert!(dir.join("jane.files/data/notes/a.txt").is_file());
    for path in ["../../escape.txt", "/etc/passwd", "notes/../../x", "C:\\x", ".hidden"] {
        let refused = call(&mut state, "files.write", json!({ "path": path, "data": "aGk=" })).unwrap_err();
        assert_eq!(refused.code, "refused", "{path}");
    }
    assert!(!dir.join("escape.txt").exists());
    // storage holds at most a megabyte
    let big = "x".repeat(api::MOST_KEPT);
    assert_eq!(call(&mut state, "storage.set", json!({ "key": "big", "value": big })).unwrap_err().code, "too_big");
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_command_registered_runs_in_its_plugin_and_its_changes_are_one_undo_step() {
    let each = [
        Do::Call("layers.add", json!({ "name": "From the plugin" })),
        Do::Call("rows.add", json!({ "name": "Plugin row" })),
    ];
    let start = [
        Do::Call("commands.register", json!({ "name": "go", "label": "Go" })),
        Do::Call("ui.menu_item", json!({ "id": "go", "label": "Go now", "command": "go", "place": "menu" })),
    ];
    let code = scripted(&start, &each);
    let (plugins, session, dir) = running("command", "jane.cmd", &code);
    session.add_drawing();
    let steps = session.shared.state.lock().editor.undo_steps();
    let rows = session.timeline().rows.len();
    // rows and drawing layers, all told
    let count = |s: &Session| s.shared.state.lock().editor.layers_count();
    let layers = count(&session);
    // the menu item is in the editor's menu and on the card
    assert!(wait_for(Duration::from_secs(5), || plugins.actions_in(PluginPlace::Menu).len() == 1));
    let card = plugins.plugins().into_iter().next().unwrap();
    assert!(
        card.adds.iter().any(|a| a == "a command") && card.adds.iter().any(|a| a == "a menu item"),
        "{:?}",
        card.adds
    );
    assert!(plugins.commands().iter().any(|c| c.name == "jane.cmd:go" && c.label == "Go"));
    let started = Instant::now();
    assert!(plugins.run_action("jane.cmd.go".into()));
    assert!(wait_for(Duration::from_secs(10), || last_message(&plugins, "jane.cmd").is_some()));
    assert!(wait_for(Duration::from_secs(10), || session.timeline().rows.len() == rows + 1));
    println!(
        "a command ran in its plugin and changed the project in {:.1} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    let told = last_message(&plugins, "jane.cmd").unwrap();
    assert_eq!(told["type"], "command");
    assert_eq!(told["command"], "jane.cmd:go");
    assert!(told["args"]["frame"].as_u64().is_some());
    assert!(wait_for(Duration::from_secs(5), || session.shared.state.lock().editor.undo_steps() == steps + 1));
    // a layer and a row (with what a new row comes with)
    assert!(count(&session) >= layers + 2, "{} {layers}", count(&session));
    // one undo takes all of it back
    assert!(session.undo());
    assert_eq!(session.timeline().rows.len(), rows);
    assert_eq!(count(&session), layers);
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plugin_runs_the_apps_commands_by_name_and_hands_the_interface_its_own() {
    let each = [
        Do::Call("commands.run", json!({ "name": "drawing.add" })),
        Do::Call("commands.run", json!({ "name": "frame.go", "args": { "frame": 1 } })),
        Do::Call("commands.run", json!({ "name": "app.export" })),
        Do::Call("commands.run", json!({ "name": "tool.eraser" })),
    ];
    let (plugins, session, dir) = running("app-commands", "jane.app", &scripted(&[], &each));
    let cells = session.timeline().rows[0].cells.len();
    plugins.host("jane.app").unwrap().post(json!({ "type": "command", "command": "jane.app:x" }));
    assert!(
        wait_for(Duration::from_secs(10), || session.shared.state.lock().editor.tool() == crate::editor::Tool::Eraser)
    );
    assert_eq!(session.shared.state.lock().editor.frame(), 1);
    assert_eq!(session.timeline().rows[0].cells.len(), cells + 1);
    assert_eq!(plugins.take_commands(), [Shortcut::Export]);
    assert!(plugins.take_commands().is_empty());
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_panel_shows_and_its_touches_go_to_its_plugin() {
    let start = [Do::Call(
        "ui.show_panel",
        json!({ "id": "grid", "title": "Grid", "rows": [
            { "type": "slider", "key": "size", "label": "Size", "least": 1, "most": 50, "value": 8 },
            { "type": "switch", "key": "dots", "label": "Dots", "on": false },
            { "type": "button", "key": "go", "label": "Go" }
        ] }),
    )];
    let (plugins, session, dir) = running("panel", "jane.panel", &scripted(&start, &[]));
    assert!(wait_for(Duration::from_secs(5), || plugins.panel().is_some()));
    let panel = plugins.panel().unwrap();
    assert_eq!(panel.title, "Grid");
    assert_eq!(panel.rows().len(), 3);
    assert!(plugins.panel_touched(0, 12.6));
    assert!(wait_for(Duration::from_secs(5), || last_message(&plugins, "jane.panel").is_some()));
    let told = last_message(&plugins, "jane.panel").unwrap();
    assert_eq!(told, json!({ "type": "panel", "panel": "grid", "row": 0, "key": "size", "value": 13.0 }));
    assert!(matches!(plugins.panel().unwrap().rows()[0], PanelRow::Slider { value, .. } if value == 13.0));
    plugins.close_panel();
    assert!(plugins.panel().is_none());
    assert!(wait_for(Duration::from_secs(5), || last_message(&plugins, "jane.panel")
        .is_some_and(|m| m["type"] == "panel_closed")));
    drop(session);
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn settings_show_on_the_card_and_are_kept_across_starts() {
    let start = [Do::Call(
        "ui.settings",
        json!({ "rows": [
            { "type": "slider", "key": "spacing", "label": "Spacing", "least": 1, "most": 100, "value": 10 },
            { "type": "switch", "key": "snap", "label": "Snap", "value": true },
            { "type": "colour", "key": "tint", "label": "Tint", "value": 255 }
        ] }),
    )];
    let code = scripted(&start, &[]);
    let (plugins, session, dir) = running("settings", "jane.set", &code);
    assert!(wait_for(Duration::from_secs(5), || plugins.plugins()[0].settings.len() == 3));
    assert_eq!(plugins.set_slider("jane.set.spacing".into(), 42.4), Some(42.0));
    assert!(plugins.set_switch("jane.set.snap".into(), false));
    assert!(plugins.set_colour("jane.set.tint".into(), 0x00FF00));
    assert!(wait_for(Duration::from_secs(5), || last_message(&plugins, "jane.set").is_some_and(|m| m["key"] == "tint")));
    assert!(!plugins.set_switch("jane.set.missing".into(), true));
    // on, and its settings, kept for the next start
    plugins.stop_all();
    drop(session);
    drop(plugins);
    let again = Plugins::kept_in(Some(dir.clone()), &[]);
    assert!(again.plugins()[0].on);
    assert!(wait_for(Duration::from_secs(5), || again.plugins()[0].settings.len() == 3));
    let settings = again.plugins()[0].settings.clone();
    assert!(settings.contains(&PluginSetting::Slider {
        key: "jane.set.spacing".into(),
        label: "Spacing".into(),
        least: 1.0,
        most: 100.0,
        step: 1.0,
        value: 42.0,
        unit: String::new()
    }));
    assert!(settings.contains(&PluginSetting::Switch { key: "jane.set.snap".into(), label: "Snap".into(), on: false }));
    assert!(settings.contains(&PluginSetting::Colour {
        key: "jane.set.tint".into(),
        label: "Tint".into(),
        rgb: 0x00FF00
    }));
    // turned off, it stays off across a start
    assert_eq!(again.set_on("jane.set".into(), false), None);
    drop(again);
    let third = Plugins::kept_in(Some(dir.clone()), &[]);
    assert!(!third.plugins()[0].on && third.running_count() == 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_filter_applied_changes_the_layers_it_goes_over_as_one_undo_step() {
    // the layer is made first, so the module can name it
    let session = Session::with_canvas(64, 48, 24);
    session.add_drawing();
    let layer = session.shared.state.lock().editor.drawing_layers()[0].id;
    let start = [Do::Call(
        "filters.register",
        json!({ "id": "redden", "label": "Redden", "rows": [{ "type": "slider", "key": "amount", "label": "Amount", "least": 0, "most": 100, "value": 50 }] }),
    )];
    let red: Vec<u8> = [255, 0, 0, 255].repeat(4);
    let each = [Do::Pixels(layer, [10, 10, 2, 2], red.clone())];
    let (plugins, dir) = open("filter");
    assert_eq!(plugins.install(package_of(&manifest("jane.filter", "1.0.0"), &scripted(&start, &each), &[])), None);
    session.use_plugins(Arc::clone(&plugins));
    assert_eq!(plugins.set_on("jane.filter".into(), true), None);
    assert!(wait_for(Duration::from_secs(5), || plugins.filters().len() == 1));
    let filter = plugins.filters().remove(0);
    assert_eq!(
        (filter.key.as_str(), filter.label.as_str(), filter.plugin.as_str()),
        ("jane.filter.redden", "Redden", "Test plugin")
    );
    let steps = session.shared.state.lock().editor.undo_steps();
    assert!(plugins.open_filter(filter.key.clone()));
    let panel = plugins.panel().unwrap();
    assert_eq!(panel.title, "Redden");
    // the amount, where it goes, Apply
    assert_eq!(panel.rows().len(), 3);
    assert!(plugins.panel_touched(0, 80.0));
    assert!(plugins.panel_touched(2, 1.0));
    assert!(plugins.panel().is_none());
    assert!(wait_for(Duration::from_secs(10), || last_message(&plugins, "jane.filter")
        .is_some_and(|m| m["type"] == "filter")));
    let told = last_message(&plugins, "jane.filter").unwrap();
    assert_eq!(told["filter"], "redden");
    assert_eq!(told["values"]["amount"], json!(80.0));
    assert_eq!(told["layers"], json!([layer]));
    assert!(wait_for(Duration::from_secs(5), || session.shared.state.lock().editor.undo_steps() == steps + 1));
    let read = session.shared.state.lock().editor.plugin_read_pixels(layer, 10, 10, 2, 2).unwrap();
    assert_eq!(read, red);
    assert!(session.undo());
    assert_eq!(session.shared.state.lock().editor.plugin_read_pixels(layer, 10, 10, 2, 2).unwrap(), vec![0; 16]);
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plugin_is_told_the_events_it_listens_for_and_never_its_own_changes() {
    let start = [Do::Call("events.subscribe", json!({ "events": ["colour.change", "layer.add"] }))];
    let (plugins, session, dir) = running("events", "jane.events", &scripted(&start, &[]));
    assert!(wait_for(Duration::from_secs(5), || plugins.plugins()[0]
        .adds
        .iter()
        .any(|a| a.starts_with("listens for"))));
    session.set_colour(0x123456);
    assert!(wait_for(Duration::from_secs(5), || last_message(&plugins, "jane.events").is_some()));
    assert_eq!(
        last_message(&plugins, "jane.events").unwrap(),
        json!({ "type": "event", "event": "colour.change", "rgb": 0x123456 })
    );
    let host = plugins.host("jane.events").unwrap();
    // (the colour's message counted once it is done)
    assert!(wait_for(Duration::from_secs(5), || host.handled.load(std::sync::atomic::Ordering::Relaxed) == 1));
    let before = host.handled.load(std::sync::atomic::Ordering::Relaxed);
    // its own change sets off nothing
    let mut state = host::HostState::bare(Arc::clone(&host));
    assert!(api::call(&mut state, "rows.add", json!({})).is_ok());
    state.end_step();
    session.timeline();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(host.handled.load(std::sync::atomic::Ordering::Relaxed), before);
    // someone else's does
    session.add_drawing();
    session.timeline();
    assert!(wait_for(Duration::from_secs(5), || last_message(&plugins, "jane.events")
        .is_some_and(|m| m["event"] == "layer.add")));
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn keys_a_plugin_binds_run_its_command_and_the_apps_own_keys_are_refused() {
    let start = [
        Do::Call("commands.register", json!({ "name": "hello", "label": "Hello" })),
        Do::Call("keys.bind", json!({ "key": "k", "alt": true, "command": "hello" })),
        Do::Call("keys.bind", json!({ "key": "j", "alt": true, "command": "frame.next" })),
    ];
    let (plugins, session, dir) = running("keys", "jane.keys", &scripted(&start, &[]));
    assert!(wait_for(Duration::from_secs(5), || plugins.plugins()[0].adds.iter().any(|a| a == "2 keys")));
    assert_eq!(session.key("k".into(), false, false, true), None);
    assert!(wait_for(Duration::from_secs(5), || last_message(&plugins, "jane.keys")
        .is_some_and(|m| m["command"] == "jane.keys:hello")));
    // a key bound to one of the app's commands runs it as its own key would
    session.add_drawing();
    session.add_drawing();
    session.shared.state.lock().editor.go_to_frame(1);
    assert_eq!(session.key("j".into(), false, false, true), Some(Shortcut::NextFrame));
    assert_eq!(session.shared.state.lock().editor.frame(), 2);
    // keys the app's own use are refused
    let host = plugins.host("jane.keys").unwrap();
    let mut state = host::HostState::bare(host);
    let refused =
        api::call(&mut state, "keys.bind", json!({ "key": "z", "ctrl": true, "command": "hello" })).unwrap_err();
    assert_eq!(refused.code, "refused");
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_interfaces_colours_a_plugin_sets_go_with_it() {
    let start = [Do::Call("ui.look", json!({ "accent": 0xFF8800, "surround": 0x202020 }))];
    let (plugins, session, dir) = running("look", "jane.look", &scripted(&start, &[]));
    assert!(wait_for(Duration::from_secs(5), || plugins.look().accent.is_some()));
    assert_eq!(session.plugin_look(), PluginLook { accent: Some(0xFF8800), surround: Some(0x202020) });
    assert_eq!(plugins.set_on("jane.look".into(), false), None);
    assert!(wait_for(Duration::from_secs(5), || plugins.look() == PluginLook::default()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_timer_comes_as_a_message() {
    let start = [Do::Call("timers.after", json!({ "ms": 20 }))];
    let (plugins, _session, dir) = running("timer", "jane.timer", &scripted(&start, &[]));
    assert!(
        wait_for(Duration::from_secs(5), || last_message(&plugins, "jane.timer").is_some_and(|m| m["type"] == "timer"))
    );
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plugin_takes_brushes_into_the_library_through_the_apps_own_import() {
    let (plugins, session, dir) = running("brushes", "jane.brushes", &module(START_AND_MESSAGE));
    let collections = session.shared.state.lock().editor.library().collections.len();
    let host = plugins.host("jane.brushes").unwrap();
    let mut state = host::HostState::bare(host);
    let gbr = gimp_brush("Dot", 4);
    assert!(api::call(&mut state, "brushes.import", json!({ "name": "Dots.gbr", "data": api::base64(&gbr) })).is_ok());
    assert_eq!(session.shared.state.lock().editor.library().collections.len(), collections + 1);
    let refused = api::call(&mut state, "brushes.import", json!({ "name": "x.abr", "data": api::base64(b"nothing") }));
    assert_eq!(refused.unwrap_err().code, "refused");
    // once: by the plugin, and by the copy of it started before the first had noted it
    let copy = |of: &host::HostState| {
        let was = &of.shared;
        host::HostState::bare(host::HostShared::new(
            was.id.clone(),
            was.name.clone(),
            was.version.clone(),
            was.store.clone(),
            was.plugins.clone(),
            was.app.clone(),
        ))
    };
    let mut early = copy(&state);
    // (one that couldn't come in isn't noted)
    let nothing = json!({ "name": "x.abr", "data": api::base64(b"nothing"), "once": "in" });
    assert!(api::call(&mut state, "brushes.import", nothing).is_err());
    let once = json!({ "name": "Dots.gbr", "data": api::base64(&gbr), "once": "in" });
    let imported =
        |state: &mut host::HostState| api::call(state, "brushes.import", once.clone()).unwrap()["imported"] == true;
    assert_eq!([imported(&mut state), imported(&mut state), imported(&mut early)], [true, false, false]);
    let mut late = copy(&state);
    assert!(!imported(&mut late));
    // (what the early copy stores next doesn't lose the note)
    api::call(&mut early, "storage.set", json!({ "key": "other", "value": 2 })).unwrap();
    assert!(!imported(&mut copy(&state)));
    assert_eq!(session.shared.state.lock().editor.library().collections.len(), collections + 2);
    let refused = api::call(&mut state, "brushes.import", json!({ "name": "x.abr", "data": api::base64(b"nothing") }));
    assert_eq!(refused.unwrap_err().code, "refused");
    // a brush engine says the endings it reads
    assert!(
        api::call(&mut state, "brushes.engine", json!({ "id": "pens", "label": "Pens", "accepts": ["pens", ".PEN2"] }))
            .is_ok()
    );
    assert_eq!(plugins.brush_endings(), ["pen2", "pens"]);
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A GIMP brush (`.gbr`, version 2, grey) named `name`, `side` pixels square, a filled disc.
fn gimp_brush(name: &str, side: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let header = 28 + name.len() as u32 + 1;
    for v in [header, 2, side, side, 1] {
        out.extend_from_slice(&v.to_be_bytes());
    }
    out.extend_from_slice(b"GIMP");
    out.extend_from_slice(&25u32.to_be_bytes());
    out.extend_from_slice(name.as_bytes());
    out.push(0);
    for y in 0..side {
        for x in 0..side {
            let (dx, dy) = (x as f32 - side as f32 / 2.0 + 0.5, y as f32 - side as f32 / 2.0 + 0.5);
            out.push(if dx * dx + dy * dy <= (side as f32 / 2.0).powi(2) { 255 } else { 0 });
        }
    }
    out
}

#[test]
fn a_plugin_starts_in_milliseconds_and_answers_a_message_in_less() {
    // each message: one call (document.info); a `spin` command: 50,000,000 turns of a loop
    let code = module(
        r#"(data (i32.const 1024) "document.info")
           (data (i32.const 1100) "spin")
           (func (export "tooncraft_start") (result i32) i32.const 0)
           (func (export "tooncraft_message") (param $at i32) (param $len i32) (result i32)
               (local $n i32)
               (drop (call $call (i32.const 1024) (i32.const 13) (i32.const 0) (i32.const 0)))
               ;; a message 50 or more bytes long spins
               (if (i32.ge_u (local.get $len) (i32.const 50))
                   (then
                       (local.set $n (i32.const 50000000))
                       (loop $l
                           (local.set $n (i32.sub (local.get $n) (i32.const 1)))
                           (br_if $l (local.get $n)))))
               (global.set $next (i32.const 4096))
               i32.const 0)"#,
    );
    let (plugins, _session, dir) = running("speed", "jane.speed", &code);
    let host = plugins.host("jane.speed").unwrap();
    // starting: turning it on, its module checked, readied for the interpreter and its start run
    assert_eq!(plugins.set_on("jane.speed".into(), false), None);
    let started = Instant::now();
    assert_eq!(plugins.set_on("jane.speed".into(), true), None);
    assert!(wait_for(Duration::from_secs(5), || plugins.host("jane.speed").is_some_and(|h| !Arc::ptr_eq(&h, &host))));
    let host = plugins.host("jane.speed").unwrap();
    let rounds = 500_u64;
    let first = Instant::now();
    for _ in 0..rounds {
        host.post(json!({ "type": "command", "command": "x" }));
    }
    assert!(wait_for(Duration::from_secs(20), || host.handled.load(std::sync::atomic::Ordering::Relaxed) >= rounds));
    let took = first.elapsed();
    let each_us = took.as_secs_f64() * 1e6 / rounds as f64;
    let start_ms = (started.elapsed() - took).as_secs_f64() * 1000.0;
    let steps = host.fuel_used.load(std::sync::atomic::Ordering::Relaxed) / rounds;
    // the interpreter's pace: one long message
    let before = host.fuel_used.load(std::sync::atomic::Ordering::Relaxed);
    let spun = Instant::now();
    let message = json!({ "type": "command", "command": "spin-spin-spin-spin-spin" });
    assert!(message.to_string().len() >= 50 && json!({ "type": "command", "command": "x" }).to_string().len() < 50);
    host.post(message);
    assert!(wait_for(Duration::from_secs(25), || host.handled.load(std::sync::atomic::Ordering::Relaxed) > rounds));
    let spin_s = spun.elapsed().as_secs_f64();
    let spin_steps = host.fuel_used.load(std::sync::atomic::Ordering::Relaxed) - before;
    println!(
        "a {} byte plugin started in about {start_ms:.1} ms; a message with one call took {each_us:.0} µs ({steps} steps);          the interpreter ran {:.0} million steps a second ({spin_steps} steps in {spin_s:.2} s): a message's 4,000,000,000          steps last about {:.0} s, within the 20 s it may take",
        code.len(),
        spin_steps as f64 / spin_s / 1e6,
        host::MESSAGE_FUEL as f64 / (spin_steps as f64 / spin_s),
    );
    // generous bounds for a loaded machine: starting and a message well inside a frame or two
    assert!(start_ms < 500.0, "{start_ms} ms to start");
    assert!(each_us < 5_000.0, "{each_us} µs a message");
    assert!(spin_steps >= 100_000_000, "{spin_steps}");
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_brush_file_its_engine_reads_goes_to_the_plugin_first() {
    let start = [Do::Call("brushes.engine", json!({ "id": "pens", "label": "Pen brushes", "accepts": ["pens"] }))];
    let (plugins, session, dir) = running("engine", "jane.engine", &scripted(&start, &[]));
    assert!(wait_for(Duration::from_secs(5), || plugins.brush_endings() == ["pens"]));
    let card = plugins.plugins().remove(0);
    assert!(card.adds.iter().any(|a| a == "a brush engine for .pens files"), "{:?}", card.adds);
    let collections = session.shared.state.lock().editor.library().collections.len();
    assert!(session.import_brushes(b"pen brush data".to_vec(), "Inks.pens".into()).is_ok());
    assert!(wait_for(Duration::from_secs(5), || last_message(&plugins, "jane.engine").is_some()));
    assert_eq!(
        last_message(&plugins, "jane.engine").unwrap(),
        json!({ "type": "brush_file", "engine": "pens", "name": "Inks.pens", "path": "imported/Inks.pens" })
    );
    assert_eq!(std::fs::read(dir.join("jane.engine/data/imported/Inks.pens")).unwrap(), b"pen brush data");
    // the app read nothing of it itself
    assert_eq!(session.shared.state.lock().editor.library().collections.len(), collections);
    // with the plugin off, the app reads such a file itself (and finds no brushes in this one)
    assert_eq!(plugins.set_on("jane.engine".into(), false), None);
    assert!(session.import_brushes(b"pen brush data".to_vec(), "Inks.pens".into()).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plugins_change_waits_for_the_stroke_being_drawn_to_end() {
    let each = [Do::Call("rows.add", json!({ "name": "After the stroke" }))];
    let (plugins, session, dir) = running("pen", "jane.pen", &scripted(&[], &each));
    session.add_drawing();
    let rows = session.timeline().rows.len();
    let strokes = session.shared.state.lock().editor.strokes_kept();
    // the pen down, in the middle of a stroke, as the plugin is told to change the project
    {
        let mut st = session.shared.state.lock();
        st.editor.pick_tool(crate::editor::Tool::Brush);
        assert!(st.editor.stroke_begin(tooncraft_engine::geom::Vec2::new(10.0, 10.0), 0.5));
    }
    plugins.host("jane.pen").unwrap().post(json!({ "type": "command", "command": "x" }));
    std::thread::sleep(Duration::from_millis(300));
    // it waits: the stroke goes on, nothing else changed
    assert_eq!(session.timeline().rows.len(), rows);
    {
        let mut st = session.shared.state.lock();
        assert!(st.editor.stroking());
        st.editor.stroke_to(tooncraft_engine::geom::Vec2::new(40.0, 30.0), 0.5);
        st.editor.stroke_end();
    }
    // the pen lifted: the stroke kept whole, then the plugin's change, each its own step
    assert!(wait_for(Duration::from_secs(5), || session.timeline().rows.len() == rows + 1));
    assert_eq!(session.shared.state.lock().editor.strokes_kept(), strokes + 1);
    assert!(session.undo());
    assert_eq!(session.timeline().rows.len(), rows);
    assert_eq!(session.shared.state.lock().editor.strokes_kept(), strokes + 1);
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_apps_own_plugins_are_known_by_what_their_file_holds() {
    let dir = store("content");
    let code = module(START_AND_MESSAGE);
    let m = manifest("jane.own", "1.0.0");
    let own = package_of(&m, &code, &[("README.md", b"read me")]);
    let bundled: Vec<(&str, &[u8])> = vec![("own", own.as_slice())];
    let plugins = Plugins::kept_in(Some(dir.clone()), &bundled);
    let card = |p: &Plugins| p.plugins().into_iter().find(|c| c.id == "jane.own").unwrap();
    assert!(card(&plugins).bundled);
    // the same files zipped again another way (another order, another date): still the app's own
    let mut zip = ZipWriter::new(1_700_000_000);
    zip.file("README.md", b"read me");
    zip.file("plugin.wasm", &code);
    zip.file("manifest.json", m.to_string().as_bytes());
    let rezipped = zip.finish();
    assert_ne!(rezipped, own);
    assert!(!plugins.inspect(rezipped.clone()).message.contains("Restricted mode is on"));
    assert_eq!(plugins.install(rezipped), None);
    assert!(card(&plugins).bundled);
    assert_eq!(plugins.set_on("jane.own".into(), true), None);
    assert!(wait_for(Duration::from_secs(10), || plugins.host("jane.own").is_some()));
    // one file changed, the same id and version: from elsewhere, held by Restricted mode
    let changed = package_of(&m, &code, &[("README.md", b"mine now")]);
    assert!(plugins.inspect(changed.clone()).message.contains("Restricted mode is on"));
    assert_eq!(plugins.install(changed), None);
    assert!(!card(&plugins).bundled);
    assert!(wait_for(Duration::from_secs(10), || plugins.host("jane.own").is_none()));
    // at the next start the app's own file takes its place (as it takes the place of an earlier
    // build's file under that version, which it can't tell from a changed copy), on as it was set:
    // the change never runs while Restricted mode is on
    plugins.stop_all();
    drop(plugins);
    let again = Plugins::kept_in(Some(dir.clone()), &bundled);
    let shown = card(&again);
    assert!(shown.bundled && shown.on && shown.problem.is_none(), "{shown:?}");
    assert!(wait_for(Duration::from_secs(10), || again.host("jane.own").is_some()));
    // the app's own file imported again is still the app's own
    assert_eq!(again.install(own.clone()), None);
    assert!(card(&again).bundled);
    again.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_newer_copy_the_app_comes_with_takes_the_older_ones_place_as_an_import_would() {
    let dir = store("bundled-newer");
    let code = module(START_AND_MESSAGE);
    let first = package_of(&manifest("jane.own", "1.0.0"), &code, &[]);
    let plugins = Plugins::kept_in(Some(dir.clone()), &[("own", first.as_slice())]);
    assert_eq!(plugins.set_on("jane.own".into(), true), None);
    plugins.stop_all();
    drop(plugins);
    let newer = package_of(&manifest("jane.own", "1.1.0"), &code, &[]);
    let plugins = Plugins::kept_in(Some(dir.clone()), &[("own", newer.as_slice())]);
    let card = plugins.plugins().into_iter().find(|c| c.id == "jane.own").unwrap();
    assert_eq!(card.version, "1.1.0");
    assert!(card.on && card.bundled, "{card:?}");
    assert!(dir.join("jane.own/1.1.0/files.json").is_file() && !dir.join("jane.own/1.0.0").exists());
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A plugin the app comes with, kept from an earlier build's file under the same version (its
/// contents changed between the builds), is the app's own after an update: the app's file takes its
/// place, on as it was with what was set on it, and it runs with Restricted mode on, which still
/// turns off and on again.
#[test]
fn a_plugin_the_app_comes_with_kept_from_an_earlier_builds_file_of_its_version_is_its_own_again() {
    let dir = store("bundled-same-version");
    let code = module(START_AND_MESSAGE);
    let mut m = manifest("jane.own", "1.0.0");
    m["settings"] = json!([{ "type": "slider", "key": "size", "label": "Size", "least": 1, "most": 10, "value": 2 }]);
    let mut then = m.clone();
    then["description"] = json!("A plugin for the tests, as an earlier build had it.");
    let earlier = package_of(&then, &code, &[]);
    let now = package_of(&m, &code, &[]);
    assert_ne!(earlier, now);
    let card = |p: &Plugins| p.plugins().into_iter().find(|c| c.id == "jane.own").unwrap();
    // the earlier build: Restricted mode on, a setting changed, the plugin on and running
    let before = Plugins::kept_in(Some(dir.clone()), &[("own", earlier.as_slice())]);
    assert!(before.restricted());
    assert_eq!(before.set_slider("jane.own.size".into(), 7.0), Some(7.0));
    assert_eq!(before.set_on("jane.own".into(), true), None);
    assert!(wait_for(Duration::from_secs(10), || before.host("jane.own").is_some()));
    before.stop_all();
    drop(before);
    // this build: its own file under the same version
    let after = Plugins::kept_in(Some(dir.clone()), &[("own", now.as_slice())]);
    let shown = card(&after);
    assert!(shown.bundled && shown.problem.is_none(), "held as from outside the app: {shown:?}");
    assert_eq!(shown.description, "A plugin for the tests.", "the app's file in its place");
    assert!(shown.on, "on, as it was");
    let kept = api::Kept::read(Some(&dir), "jane.own").settings;
    assert_eq!(kept.get("size").and_then(Value::as_f64), Some(7.0), "what was set is kept: {kept:?}");
    assert!(wait_for(Duration::from_secs(10), || after.host("jane.own").is_some()), "it runs");
    // Restricted mode turns off, and on again, the plugin running throughout
    assert!(after.restricted());
    assert!(after.set_restricted(false));
    assert!(!after.restricted());
    assert!(after.set_restricted(true));
    assert!(after.restricted() && after.host("jane.own").is_some());
    assert!(card(&after).problem.is_none());
    // a later start of the same build leaves it be
    after.stop_all();
    drop(after);
    let again = Plugins::kept_in(Some(dir.clone()), &[("own", now.as_slice())]);
    let shown = card(&again);
    assert!(shown.bundled && shown.on && shown.problem.is_none(), "{shown:?}");
    assert!(wait_for(Duration::from_secs(10), || again.host("jane.own").is_some()));
    again.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn settings_show_and_are_kept_while_a_plugin_is_off() {
    let (plugins, dir) = open("settings-off");
    let mut m = manifest("jane.off", "1.0.0");
    m["settings"] = json!([
        { "type": "slider", "key": "size", "label": "Size", "least": 1, "most": 10, "value": 2 },
        { "type": "switch", "key": "dots", "label": "Dots" }
    ]);
    let start = [Do::Call(
        "ui.settings",
        json!({ "rows": [{ "type": "slider", "key": "size", "label": "Grid Size", "least": 1, "most": 10, "value": 2 }] }),
    )];
    assert_eq!(plugins.install(package_of(&m, &scripted(&start, &[]), &[])), None);
    let card = |p: &Plugins| p.plugins().into_iter().find(|c| c.id == "jane.off").unwrap();
    // before it first runs: its manifest's
    assert_eq!(card(&plugins).settings.len(), 2);
    // set while it is off: kept, the value it took
    assert_eq!(plugins.set_slider("jane.off.size".into(), 7.4), Some(7.0));
    assert!(plugins.set_switch("jane.off.dots".into(), true));
    assert!(!plugins.set_switch("jane.off.missing".into(), true));
    let dots = PluginSetting::Switch { key: "jane.off.dots".into(), label: "Dots".into(), on: true };
    assert!(card(&plugins).settings.contains(&dots));
    // read as it starts
    assert_eq!(plugins.set_on("jane.off".into(), true), None);
    let given = |p: &Plugins| {
        let settings = card(p).settings;
        settings.len() == 1
            && matches!(&settings[0], PluginSetting::Slider { label, value, .. } if label == "Grid Size" && *value == 7.0)
    };
    assert!(wait_for(Duration::from_secs(10), || given(&plugins)));
    // off again: as it last gave them (once its thread has ended: the list lets go of it at once,
    // while what it was writing may still be on its way to the disk)
    let host = plugins.host("jane.off").unwrap();
    assert_eq!(plugins.set_on("jane.off".into(), false), None);
    assert!(plugins.host("jane.off").is_none());
    assert!(wait_for(Duration::from_secs(10), || host.has_ended()));
    assert!(given(&plugins));
    // a manifest's settings that don't hold up: refused
    let mut bad = manifest("jane.bad", "1.0.0");
    bad["settings"] = json!([{ "type": "dial", "key": "x", "label": "X" }]);
    assert!(plugins.install(package_of(&bad, &module(START_AND_MESSAGE), &[])).is_some());
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plugin_reads_and_sets_how_far_the_canvas_is_turned() {
    let (plugins, session, dir) = running("view", "jane.view", &module(START_AND_MESSAGE));
    let mut state = host::HostState::bare(plugins.host("jane.view").unwrap());
    assert!(api::call(&mut state, "view.set", json!({ "turn": 0.5 })).is_ok());
    let turn = api::call(&mut state, "view.get", Value::Null).unwrap()["turn"].as_f64().unwrap();
    assert!((turn - 0.5).abs() < 1e-4, "{turn}");
    assert!((session.shared.state.lock().editor.view().rotation() - 0.5).abs() < 1e-4);
    assert_eq!(api::call(&mut state, "view.set", json!({ "turn": "far" })).unwrap_err().code, "bad_arguments");
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plugin_holds_the_apps_own_values_while_it_runs() {
    use crate::app_values::{KEEP_FIT, KEEP_TURN, UNDO_HIDDEN};
    let start = [
        Do::Call("app.hold", json!({ "key": "gesture.keep_turn", "value": true })),
        Do::Call("app.hold", json!({ "key": "notices.undo_hidden", "value": true })),
    ];
    let (plugins, session, dir) = running("hold", "jane.hold", &scripted(&start, &[]));
    let held = |s: &Session| {
        s.timeline();
        s.shared.state.lock().editor.held().clone()
    };
    assert!(wait_for(Duration::from_secs(5), || held(&session).on(KEEP_TURN)));
    assert!(held(&session).on(UNDO_HIDDEN) && !held(&session).on(KEEP_FIT));
    let card = plugins.plugins().into_iter().find(|c| c.id == "jane.hold").unwrap();
    assert!(card.adds.iter().any(|a| a == "holds gesture.keep_turn, notices.undo_hidden"), "{:?}", card.adds);
    // listed with what counts
    let mut state = host::HostState::bare(plugins.host("jane.hold").unwrap());
    let values = api::call(&mut state, "app.values", Value::Null).unwrap();
    let turn = values.as_array().unwrap().iter().find(|v| v["key"] == "gesture.keep_turn").unwrap().clone();
    assert_eq!(
        (&turn["held"], &turn["value"], &turn["usual"], &turn["kind"]),
        (&json!(true), &json!(true), &json!(false), &json!("switch"))
    );
    // turned off: the app's usual comes back
    assert_eq!(plugins.set_on("jane.hold".into(), false), None);
    assert!(wait_for(Duration::from_secs(10), || !held(&session).on(KEEP_TURN)));
    assert!(!held(&session).on(UNDO_HIDDEN));
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A module built against the interface under `family`'s names (`craft`, `procraft`, `tooncraft`).
fn named_module(family: &str) -> Vec<u8> {
    wat::parse_str(format!(
        r#"(module (import "{family}@1" "call" (func (param i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (func (export "{family}_alloc") (param i32) (result i32) i32.const 1024)
            (func (export "{family}_start") (result i32) i32.const 0)
            (func (export "{family}_message") (param i32 i32) (result i32) i32.const 0))"#
    ))
    .unwrap()
}

#[test]
fn one_format_for_every_craft_app_runs_here_where_its_apps_say() {
    let (plugins, dir) = open("apps");
    let why = |bytes: Vec<u8>| plugins.install(bytes);
    let with_apps = |id: &str, apps: Value| {
        let mut m = manifest(id, "1.0.0");
        m.as_object_mut().unwrap().remove("minAppVersion");
        m["apps"] = apps;
        m
    };
    // the neutral names and no apps: any app's; this app's own older names: its own
    assert_eq!(why(package_of(&manifest("jane.neutral", "1.0.0"), &named_module("craft"), &[])), None);
    assert_eq!(why(package_of(&manifest("jane.older", "1.0.0"), &named_module("tooncraft"), &[])), None);
    // another app's names, naming this app among its apps: it runs here too
    let both = with_apps("jane.both", json!({ "procraft": "0.0.8", "tooncraft": "0.0.1" }));
    assert_eq!(why(package_of(&both, &named_module("procraft"), &[])), None);
    // naming other apps only, or a newer ToonCraft than this one
    let other = with_apps("jane.other", json!({ "procraft": "0.0.8" }));
    assert_eq!(
        why(package_of(&other, &named_module("craft"), &[])).as_deref(),
        Some("This plugin is made for another app, not ToonCraft.")
    );
    let newer = with_apps("jane.later", json!({ "tooncraft": "99.0.0" }));
    assert_eq!(
        why(package_of(&newer, &named_module("craft"), &[])).as_deref(),
        Some("This plugin needs a newer ToonCraft.")
    );
    // and each runs, linked under its own names
    for id in ["jane.neutral", "jane.older", "jane.both"] {
        assert_eq!(plugins.set_on(id.into(), true), None);
        assert!(wait_for(Duration::from_secs(10), || plugins.host(id).is_some()), "{id}");
    }
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saves_exports_and_the_projects_screen_reach_the_plugins_listening() {
    let events = json!({ "events": ["document.save", "document.close", "export.done", "gallery.open"] });
    let start = [Do::Call("events.subscribe", events)];
    let (plugins, _session, dir) = running("told", "jane.told", &scripted(&start, &[]));
    assert!(wait_for(Duration::from_secs(5), || plugins.plugins()[0]
        .adds
        .iter()
        .any(|a| a == "listens for document.save, export.done, gallery.open, document.close")));
    let last = |event: &str| last_message(&plugins, "jane.told").filter(|m| m["event"] == event);
    plugins.saved("PROJ-1", "Cat");
    assert!(wait_for(Duration::from_secs(5), || last("document.save").is_some()));
    assert_eq!(
        last("document.save").unwrap(),
        json!({ "type": "event", "event": "document.save", "document": "PROJ-1", "name": "Cat" })
    );
    plugins.closed("PROJ-1");
    assert!(wait_for(Duration::from_secs(5), || last("document.close").is_some()));
    assert_eq!(
        last("document.close").unwrap(),
        json!({ "type": "event", "event": "document.close", "document": "PROJ-1" })
    );
    // an export: a copy handed to it in its own folder, under a name of its own
    let made = dir.join("Cat walk.mp4");
    std::fs::write(&made, b"a movie").unwrap();
    plugins.exported("Cat", &made, "Cat walk.mp4", "video/mp4", false);
    assert!(wait_for(Duration::from_secs(5), || last("export.done").is_some()));
    let told = last("export.done").unwrap();
    let file = told["file"].as_str().unwrap().to_owned();
    assert!(file.starts_with("exports/") && file.ends_with(".mp4"), "{file}");
    assert_eq!(
        told,
        json!({ "type": "event", "event": "export.done", "kind": "video", "name": "Cat", "file_name": "Cat walk",
                "extension": "mp4", "mime": "video/mp4", "file": file })
    );
    let copy = dir.join("jane.told").join(package::DATA).join(&file);
    assert_eq!(std::fs::read(&copy).unwrap(), b"a movie");
    // a folder of pictures: told, nothing handed over
    plugins.exported("Cat", &dir, "Cat", "image/png", true);
    assert!(wait_for(Duration::from_secs(5), || last("export.done").is_some_and(|m| m["kind"] == "images")));
    assert!(last("export.done").unwrap().get("file").is_none());
    plugins.gallery_opened();
    assert!(wait_for(Duration::from_secs(5), || last("gallery.open").is_some()));
    // the copies it never took: gone as it starts again
    assert_eq!(plugins.set_on("jane.told".into(), false), None);
    assert_eq!(plugins.set_on("jane.told".into(), true), None);
    assert!(wait_for(Duration::from_secs(10), || plugins.host("jane.told").is_some()));
    assert!(!copy.exists());
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_folder_picked_on_its_card_is_reached_by_its_plugin_alone() {
    let dir = store("folders");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("restricted"), "off").unwrap();
    let outside = store("folders-outside");
    std::fs::create_dir_all(&outside).unwrap();
    let plugins = Plugins::kept_in(Some(dir.clone()), &[]);
    let mut m = manifest("jane.sync", "1.0.0");
    m["controls"] = json!([
        { "key": "folder", "type": "folder", "label": "Folder" },
        { "key": "keep", "type": "feature", "label": "Keep things there" }
    ]);
    let code = scripted(&[], &[]);
    assert_eq!(plugins.install(package_of(&m, &code, &[])), None);
    let card = |p: &Plugins| p.plugins().into_iter().find(|c| c.id == "jane.sync").unwrap();
    let folder = |chosen: Option<&str>| PluginSetting::Folder {
        key: "jane.sync.folder".into(),
        label: "Folder".into(),
        chosen: chosen.map(str::to_owned),
    };
    let keep = |on: bool| PluginSetting::Switch { key: "jane.sync.keep".into(), label: "Keep things there".into(), on };
    // off, before it first ran: its folder control, none picked, and its switch
    assert_eq!(card(&plugins).settings, [folder(None), keep(false)]);
    // a switch set while it is off: kept for it
    assert!(plugins.set_switch("jane.sync.keep".into(), true));
    assert_eq!(card(&plugins).settings, [folder(None), keep(true)]);
    assert_eq!(plugins.set_on("jane.sync".into(), true), None);
    assert!(wait_for(Duration::from_secs(10), || plugins.host("jane.sync").is_some()));
    // picked: on its card, the plugin told
    let location = outside.to_string_lossy().into_owned();
    assert!(plugins.folder_picked("jane.sync.folder".into(), Some(location.clone()), "Sync".into()));
    assert!(!plugins.folder_picked("jane.sync.nothing".into(), Some(location.clone()), "Sync".into()));
    assert!(!plugins.folder_picked("jane.sync.folder".into(), None, String::new()), "cancelled");
    assert_eq!(card(&plugins).settings, [folder(Some("Sync")), keep(true)]);
    assert!(wait_for(Duration::from_secs(5), || last_message(&plugins, "jane.sync")
        == Some(json!({ "type": "setting", "key": "folder", "value": true }))));
    // its card's controls among its settings: the folder picked, the switch as set
    let mut state = host::HostState::bare(plugins.host("jane.sync").unwrap());
    let got = api::call(&mut state, "settings.get", Value::Null).unwrap();
    assert_eq!(got, json!({ "folder": true, "keep": true }));
    assert!(plugins.set_switch("jane.sync.keep".into(), false));
    assert!(wait_for(Duration::from_secs(5), || last_message(&plugins, "jane.sync")
        == Some(json!({ "type": "setting", "key": "keep", "value": false }))));
    assert_eq!(api::call(&mut state, "settings.get", Value::Null).unwrap()["keep"], false);
    // what it notes of the folder: kept, until another is picked there
    let note = json!({ "files": { "a.tsproj": 1 } });
    assert!(api::call(&mut state, "files.set_note", json!({ "folder": "folder", "note": note })).is_ok());
    assert_eq!(api::call(&mut state, "files.note", json!({ "folder": "folder" })).unwrap()["note"], note);
    assert!(plugins.folder_picked("jane.sync.folder".into(), Some(location.clone()), "Sync".into()));
    assert_eq!(api::call(&mut state, "files.note", json!({ "folder": "folder" })).unwrap()["note"], Value::Null);
    // its files, through the methods with a `folder`
    let mut call = |method: &str, args: Value| api::call(&mut state, method, args);
    assert_eq!(call("files.folders", Value::Null).unwrap(), json!([{ "folder": "folder", "label": "Sync" }]));
    let written = call("files.write", json!({ "folder": "folder", "path": "a.txt", "data": api::base64(b"hello") }));
    assert_eq!(written.unwrap()["size"], 5);
    assert_eq!(std::fs::read(outside.join("a.txt")).unwrap(), b"hello");
    let listed = call("files.list", json!({ "folder": "folder" })).unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["name"], "a.txt");
    assert_eq!(
        call("files.read", json!({ "folder": "folder", "path": "a.txt" })).unwrap()["data"],
        api::base64(b"hello")
    );
    assert_eq!(
        call("files.rename", json!({ "folder": "folder", "path": "a.txt", "to": "b.txt" })).unwrap()["name"],
        "b.txt"
    );
    assert!(outside.join("b.txt").is_file() && !outside.join("a.txt").exists());
    // nothing out of it, nor any folder it wasn't given
    assert_eq!(call("files.read", json!({ "folder": "folder", "path": "../x" })).unwrap_err().code, "bad_arguments");
    assert_eq!(call("files.list", json!({ "folder": "other" })).unwrap_err().code, "not_found");
    assert_eq!(call("files.rename", json!({ "path": "b.txt", "to": "c.txt" })).unwrap_err().code, "bad_arguments");
    // its own folder as ever, without one
    assert!(call("files.write", json!({ "path": "mine.txt", "data": api::base64(b"own") })).is_ok());
    assert!(!outside.join("mine.txt").exists());
    // a newer copy imported keeps the folder it was given
    assert_eq!(plugins.install(package_of(&manifest_versioned(&m, "1.0.1"), &code, &[])), None);
    assert_eq!(card(&plugins).settings, [folder(Some("Sync")), keep(false)]);
    // taken back: no longer reached, the plugin told
    assert!(plugins.forget_folder("jane.sync.folder".into()));
    assert_eq!(card(&plugins).settings, [folder(None), keep(false)]);
    assert!(wait_for(Duration::from_secs(5), || last_message(&plugins, "jane.sync")
        == Some(json!({ "type": "setting", "key": "folder", "value": false }))));
    let mut state = host::HostState::bare(plugins.host("jane.sync").unwrap());
    assert_eq!(api::call(&mut state, "files.list", json!({ "folder": "folder" })).unwrap_err().code, "not_found");
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&outside);
}

/// `manifest` at `version`.
fn manifest_versioned(manifest: &Value, version: &str) -> Value {
    let mut m = manifest.clone();
    m["version"] = json!(version);
    m
}

/// A bone (resting straight across, 20 pixels long) and a mesh of four points put on the current
/// drawing layer of a new drawing: the layer's id, the rig's and the mesh's.
pub(crate) fn rigged(session: &Session, state: &mut host::HostState) -> (u64, u64, u64) {
    use tooncraft_engine::bones::{Bone, Bones, NONE};
    use tooncraft_engine::effects::mesh::Mesh;
    use tooncraft_engine::effects::{Effect, EffectKind};
    use tooncraft_engine::geom::Vec2;
    use tooncraft_engine::keyframes::Keyframes;
    session.add_drawing();
    let layers = api::call(state, "layers.list", Value::Null).unwrap();
    let layer = layers.as_array().unwrap().iter().find(|l| l["current"] == true).unwrap()["id"].as_u64().unwrap();
    let mut bone = Bone::new("B1", NONE, Vec2::new(10.0, 10.0));
    bone.length = 20.0;
    let rig = Effect {
        id: 9001,
        name: "Bones".into(),
        visible: true,
        kind: EffectKind::Bones(Bones { bones: vec![bone], ..Bones::default() }),
        keyframes: Keyframes::default(),
    };
    let points = [(0.0, 0.0), (40.0, 0.0), (0.0, 40.0), (40.0, 40.0)].map(|(x, y)| Vec2::new(x, y)).to_vec();
    let mesh = Effect {
        id: 9002,
        name: "Mesh".into(),
        visible: true,
        kind: EffectKind::Mesh(Mesh { points, indices: vec![0, 1, 2, 1, 3, 2], ..Mesh::default() }),
        keyframes: Keyframes::default(),
    };
    assert!(session.shared.state.lock().editor.plugin_edit_effects(layer, |list| {
        list.extend([rig, mesh]);
        true
    }));
    (layer, 9001, 9002)
}

#[test]
fn a_plugin_reads_and_keys_effects_and_bones_and_keeps_its_own_data_in_the_project_as_one_undo_step() {
    use tooncraft_engine::easing::Easing;
    use tooncraft_engine::effects::EffectKind;
    use tooncraft_engine::keyframes::{FLOAT, KeyValue, Keyframes};
    let (plugins, session, dir) = running("effects", "jane.rig", &module(START_AND_MESSAGE));
    let host = plugins.host("jane.rig").unwrap();
    let mut state = host::HostState::bare(Arc::clone(&host));
    let (layer, rig, mesh) = rigged(&session, &mut state);
    // listed with their settings as the file keeps them
    let list = api::call(&mut state, "effects.list", json!({ "layer": layer })).unwrap();
    let kinds: Vec<&str> = list.as_array().unwrap().iter().map(|e| e["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["bones", "mesh"]);
    assert_eq!(list[1]["settings"]["cp"].as_array().unwrap().len(), 4);
    assert_eq!(list[1]["settings"]["i"], json!([0, 1, 2, 1, 3, 2]));
    let start = list[1]["start"].as_i64().unwrap();
    // at rest, the bone isn't turned
    let bones = api::call(&mut state, "bones.list", json!({ "layer": layer })).unwrap();
    assert_eq!(bones["effect"], json!(rig));
    assert!(bones["bones"][0]["turn"].as_f64().unwrap().abs() < 1e-5, "{bones}");
    let steps = session.shared.state.lock().editor.undo_steps();
    // keyed, set and kept in one message: one step
    let here = session.shared.state.lock().editor.frame();
    let local = i64::from(here) - start;
    let keyed = api::call(
        &mut state,
        "effects.key",
        json!({ "layer": layer, "effect": rig, "channel": "brot,0", "frame": local, "value": 1.0 }),
    );
    assert_eq!(keyed.unwrap()["done"], true);
    let bones = api::call(&mut state, "bones.list", json!({ "layer": layer })).unwrap();
    assert!((bones["bones"][0]["turn"].as_f64().unwrap() - 1.0).abs() < 1e-5, "{bones}");
    assert!((bones["bones"][0]["rotation"].as_f64().unwrap() - 1.0).abs() < 1e-5, "{bones}");
    let mut keys = Keyframes::default();
    keys.channel_mut("cx,3", FLOAT).unwrap().set(local, KeyValue::Float(50.0), &Easing::default());
    let set = api::call(
        &mut state,
        "effects.set",
        json!({ "layer": layer, "effect": mesh, "keys": keys.json(), "settings": { "cp": [[0, 0], [40, 0], [0, 40], [44, 40]] } }),
    );
    assert_eq!(set.unwrap()["done"], true);
    let poses = json!([{ "name": "Up", "turn": 1.0 }]);
    assert_eq!(
        api::call(&mut state, "document.set_data", json!({ "key": "poses", "value": poses })).unwrap()["done"],
        true
    );
    assert_eq!(api::call(&mut state, "document.data", json!({ "key": "poses" })).unwrap()["value"], poses);
    assert_eq!(api::call(&mut state, "document.data_keys", Value::Null).unwrap(), json!(["poses"]));
    state.end_step();
    let mesh_now = |s: &Session| {
        let st = s.shared.state.lock();
        let (list, _) = st.editor.plugin_effects(layer).unwrap();
        let e = list.iter().find(|e| e.id == mesh).unwrap();
        let EffectKind::Mesh(m) = &e.kind else { panic!("not a mesh") };
        (m.points[3].x, e.keyframes.float_at("cx,3", local))
    };
    assert_eq!(mesh_now(&session), (44.0, Some(50.0)));
    assert_eq!(session.shared.state.lock().editor.undo_steps(), steps + 1);
    // bad arguments and missing things are told apart
    let bad = api::call(&mut state, "effects.set", json!({ "layer": layer, "effect": mesh, "keys": 4 }));
    assert_eq!(bad.unwrap_err().code, "bad_arguments");
    let missing = api::call(&mut state, "effects.list", json!({ "layer": 77_777 }));
    assert_eq!(missing.unwrap_err().code, "not_found");
    // one undo takes it all back, what it kept too
    assert!(session.undo());
    assert_eq!(mesh_now(&session), (40.0, None));
    assert_eq!(api::call(&mut state, "document.data", json!({ "key": "poses" })).unwrap()["value"], Value::Null);
    let bones = api::call(&mut state, "bones.list", json!({ "layer": layer })).unwrap();
    assert!(bones["bones"][0]["turn"].as_f64().unwrap().abs() < 1e-5, "{bones}");
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_change_that_follows_the_persons_joins_their_step_but_never_one_undone() {
    let (plugins, session, dir) = running("join", "jane.join", &module(START_AND_MESSAGE));
    let host = plugins.host("jane.join").unwrap();
    let mut state = host::HostState::bare(Arc::clone(&host));
    let (layer, rig, _) = rigged(&session, &mut state);
    let steps = session.shared.state.lock().editor.undo_steps();
    // the person's step, then the plugin's change joined to it
    session.shared.state.lock().editor.plugin_edit_effects(layer, |list| {
        list.iter_mut().find(|e| e.id == rig).unwrap().name = "Arm".into();
        true
    });
    assert_eq!(session.shared.state.lock().editor.undo_steps(), steps + 1);
    assert_eq!(api::call(&mut state, "document.join_step", Value::Null).unwrap()["joins"], true);
    api::call(&mut state, "document.set_data", json!({ "key": "baked", "value": "Arm" })).unwrap();
    state.end_step();
    assert_eq!(session.shared.state.lock().editor.undo_steps(), steps + 1);
    let kept = |state: &mut host::HostState| {
        api::call(state, "document.data", json!({ "key": "baked" })).unwrap()["value"].clone()
    };
    assert_eq!(kept(&mut state), json!("Arm"));
    // undone together
    assert!(session.undo());
    assert_eq!(kept(&mut state), Value::Null);
    let names = api::call(&mut state, "effects.list", json!({ "layer": layer })).unwrap();
    assert_eq!(names[0]["name"], "Bones");
    // right after an undo it makes a step of its own, so redo isn't lost into it unseen
    assert_eq!(api::call(&mut state, "document.join_step", Value::Null).unwrap()["joins"], false);
    api::call(&mut state, "document.set_data", json!({ "key": "baked", "value": "again" })).unwrap();
    state.end_step();
    assert_eq!(session.shared.state.lock().editor.undo_steps(), steps + 1);
    assert!(session.undo());
    assert_eq!(kept(&mut state), Value::Null);
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plugin_listening_for_layer_changes_is_told_when_keys_or_effects_change() {
    let start = [Do::Call("events.subscribe", json!({ "events": ["layer.change"] }))];
    let (plugins, session, dir) = running("keyevents", "jane.keys", &scripted(&start, &[]));
    // listening before anything changes
    assert!(wait_for(Duration::from_secs(5), || plugins.plugins()[0]
        .adds
        .iter()
        .any(|a| a.starts_with("listens for"))));
    let host = plugins.host("jane.keys").unwrap();
    let mut state = host::HostState::bare(Arc::clone(&host));
    let (layer, rig, _) = rigged(&session, &mut state);
    session.timeline();
    assert!(wait_for(Duration::from_secs(5), || last_message(&plugins, "jane.keys").is_some()));
    let told = host.handled.load(std::sync::atomic::Ordering::Relaxed);
    // a bone's key changed by the person (not a layer added or a stroke): told
    session.shared.state.lock().editor.plugin_edit_effects(layer, |list| {
        let e = list.iter_mut().find(|e| e.id == rig).unwrap();
        let c = e.keyframes.channel_mut("brot,0", tooncraft_engine::keyframes::FLOAT).unwrap();
        c.set(0, tooncraft_engine::keyframes::KeyValue::Float(0.5), &Default::default());
        true
    });
    session.timeline();
    assert!(wait_for(Duration::from_secs(5), || host.handled.load(std::sync::atomic::Ordering::Relaxed) > told));
    assert_eq!(last_message(&plugins, "jane.keys").unwrap()["event"], "layer.change");
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The current drawing layer of a new drawing made a path layer holding one open run of three
/// points: its id.
pub(crate) fn path_layer(session: &Session, state: &mut host::HostState) -> u64 {
    use tooncraft_engine::vector::VectorShape;
    use tooncraft_engine::vector::path::{PathPoint, Subpath};
    use tooncraft_engine::vector::path_layer::PathArt;
    session.add_drawing();
    let layers = api::call(state, "layers.list", Value::Null).unwrap();
    let layer = layers.as_array().unwrap().iter().find(|l| l["current"] == true).unwrap()["id"].as_u64().unwrap();
    let points = [(10.0, 10.0), (30.0, 10.0), (50.0, 10.0)].map(|(x, y)| PathPoint::corner(x, y)).to_vec();
    let shape = VectorShape { subpaths: vec![Subpath { points, closed: false }], ..VectorShape::default() };
    assert!(session.shared.state.lock().editor.plugin_edit_layer(layer, |l| {
        l.path = Some(PathArt { shape, ..PathArt::default() });
        l.redraw();
        true
    }));
    layer
}

#[test]
fn a_plugin_reads_sets_and_keys_a_layers_own_keys_and_a_path_or_vector_layers_points() {
    use tooncraft_engine::geom::Vec2;
    use tooncraft_engine::vector::path::Subpath;
    use tooncraft_engine::vector::{VectorArt, VectorShape};
    let (plugins, session, dir) = running("layerkeys", "jane.keys", &module(START_AND_MESSAGE));
    let host = plugins.host("jane.keys").unwrap();
    let mut state = host::HostState::bare(Arc::clone(&host));
    let layer = path_layer(&session, &mut state);
    let steps = || session.shared.state.lock().editor.undo_steps();
    // its own keys: none yet, its plain values, what they count from
    let k = api::call(&mut state, "layers.keys", json!({ "layer": layer })).unwrap();
    assert_eq!((k["keys"].clone(), k["kind"].clone()), (json!([]), json!("path")), "{k}");
    assert_eq!((k["plain"]["sX"].as_f64(), k["plain"]["op"].as_f64()), (Some(1.0), Some(1.0)), "{k}");
    assert!(k["plain"].get("ti").is_none(), "only a symbol layer has a Time: {k}");
    let start = k["start"].as_i64().unwrap();
    assert!(k["length"].as_u64().unwrap() >= 1);
    // keyed one message at a time, each its own step
    let before = steps();
    let key = |state: &mut host::HostState, channel: &str, frame: i64, value: Value| {
        let done = api::call(
            state,
            "layers.key",
            json!({ "layer": layer, "channel": channel, "frame": frame, "value": value }),
        );
        state.end_step();
        done
    };
    assert_eq!(key(&mut state, "pos", 0, json!([5.0, 6.0])).unwrap()["done"], true);
    assert_eq!(key(&mut state, "rot", 4, json!(0.5)).unwrap()["done"], true);
    assert_eq!(key(&mut state, "op", 4, json!(0.25)).unwrap()["done"], true);
    assert_eq!(key(&mut state, "cp,0,1", 4, json!([30.0, 30.0, -5.0, 0.0, 5.0, 0.0])).unwrap()["done"], true);
    assert_eq!(steps(), before + 4);
    // a colour isn't keyed here, a point needs two or six numbers
    assert_eq!(key(&mut state, "fc", 0, json!(1.0)).unwrap_err().code, "bad_arguments");
    assert_eq!(key(&mut state, "pos", 0, json!(3.0)).unwrap_err().code, "bad_arguments");
    assert_eq!(steps(), before + 4);
    // the values they give at a frame (from 1): a lone key holds either side of it
    let at = |state: &mut host::HostState, frame: i64| {
        api::call(state, "layers.keys", json!({ "layer": layer, "frame": start + frame })).unwrap()["values"].clone()
    };
    let v = at(&mut state, 2);
    assert!((v["rot"].as_f64().unwrap() - 0.5).abs() < 1e-5, "{v}");
    assert_eq!((v["x"].as_f64(), v["y"].as_f64()), (Some(5.0), Some(6.0)), "{v}");
    assert!((at(&mut state, 4)["op"].as_f64().unwrap() - 0.25).abs() < 1e-5);
    // the path's points: plain, and where its keys put them
    let p = api::call(&mut state, "vector.points", json!({ "layer": layer })).unwrap();
    assert_eq!(p["subpaths"][0]["points"][1], json!([30.0, 10.0, 0.0, 0.0, 0.0, 0.0]), "{p}");
    let p = api::call(&mut state, "vector.points", json!({ "layer": layer, "frame": start + 4 })).unwrap();
    assert_eq!(p["subpaths"][0]["points"][1], json!([30.0, 30.0, -5.0, 0.0, 5.0, 0.0]), "{p}");
    assert_eq!(p["kind"], "path");
    // taken out again
    let gone = api::call(&mut state, "layers.key", json!({ "layer": layer, "channel": "cp,0,1", "frame": 4 }));
    state.end_step();
    assert_eq!(gone.unwrap()["done"], true);
    // its keys back as they were read change nothing; a list in their place replaces them
    let keys = api::call(&mut state, "layers.keys", json!({ "layer": layer })).unwrap()["keys"].clone();
    let set = |state: &mut host::HostState, keys: &Value| {
        let done = api::call(state, "layers.set_keys", json!({ "layer": layer, "keys": keys })).unwrap();
        state.end_step();
        done["done"].clone()
    };
    assert_eq!(set(&mut state, &keys), false);
    assert_eq!(set(&mut state, &json!(["op", { "f": [0], "e": [{ "tp": 0 }], "t": 0, "v": [0.5] }])), true);
    assert!((at(&mut state, 9)["op"].as_f64().unwrap() - 0.5).abs() < 1e-5);
    assert!(at(&mut state, 4)["rot"].as_f64().unwrap().abs() < 1e-6, "the rest went");
    // the path's plain points set: as many as it has, else refused
    let three = json!([[[0.0, 0.0], [1.0, 1.0], [2.0, 2.0, 0.0, 0.0, 1.0, 0.0]]]);
    let r = api::call(&mut state, "vector.set", json!({ "layer": layer, "subpaths": [[[0.0, 0.0]]] }));
    assert_eq!(r.unwrap_err().code, "bad_arguments");
    assert_eq!(
        api::call(&mut state, "vector.set", json!({ "layer": layer, "subpaths": three })).unwrap()["done"],
        true
    );
    state.end_step();
    let p = api::call(&mut state, "vector.points", json!({ "layer": layer })).unwrap();
    assert_eq!(p["subpaths"][0]["points"][2], json!([2.0, 2.0, 0.0, 0.0, 1.0, 0.0]), "{p}");
    // undone a message at a time
    assert!(session.undo());
    let p = api::call(&mut state, "vector.points", json!({ "layer": layer })).unwrap();
    assert_eq!(p["subpaths"][0]["points"][2], json!([50.0, 10.0, 0.0, 0.0, 0.0, 0.0]), "{p}");
    // a vector layer's shapes, in order across them
    assert!(session.shared.state.lock().editor.plugin_edit_layer(layer, |l| {
        l.path = None;
        let shape = |x: f32| VectorShape {
            subpaths: vec![Subpath::polygon(&[Vec2::new(x, 0.0), Vec2::new(x + 4.0, 0.0), Vec2::new(x, 4.0)])],
            ..VectorShape::default()
        };
        l.vector = Some(VectorArt { shapes: vec![shape(0.0), shape(10.0)].into() });
        l.redraw();
        true
    }));
    let p = api::call(&mut state, "vector.points", json!({ "layer": layer })).unwrap();
    assert_eq!(p["kind"], "vector");
    assert_eq!((p["subpaths"][1]["shape"].clone(), p["subpaths"][1]["closed"].clone()), (json!(1), json!(true)));
    assert_eq!(p["subpaths"][1]["points"][0], json!([10.0, 0.0, 0.0, 0.0, 0.0, 0.0]));
    let mut moved: Vec<Value> = p["subpaths"].as_array().unwrap().iter().map(|s| s["points"].clone()).collect();
    moved[1][0] = json!([12.0, 1.0]);
    assert_eq!(
        api::call(&mut state, "vector.set", json!({ "layer": layer, "subpaths": moved })).unwrap()["done"],
        true
    );
    state.end_step();
    let p = api::call(&mut state, "vector.points", json!({ "layer": layer })).unwrap();
    assert_eq!(p["subpaths"][1]["points"][0], json!([12.0, 1.0, 0.0, 0.0, 0.0, 0.0]));
    // a row's own keys: a row has no points
    let row = api::call(&mut state, "layers.list", Value::Null).unwrap()[0]["row"].as_u64().unwrap();
    let k = api::call(&mut state, "layers.keys", json!({ "layer": row, "frame": 1 })).unwrap();
    assert_eq!((k["kind"].clone(), k["start"].clone(), k["length"].clone()), (json!("row"), json!(1), Value::Null));
    let done = api::call(&mut state, "layers.key", json!({ "layer": row, "channel": "x", "frame": 0, "value": 3.0 }));
    state.end_step();
    assert_eq!(done.unwrap()["done"], true);
    let k = api::call(&mut state, "layers.keys", json!({ "layer": row, "frame": 1 })).unwrap();
    assert_eq!(k["values"]["x"].as_f64(), Some(3.0), "{k}");
    assert_eq!(api::call(&mut state, "vector.points", json!({ "layer": row })).unwrap_err().code, "bad_arguments");
    assert_eq!(api::call(&mut state, "layers.keys", json!({ "layer": 999_999 })).unwrap_err().code, "not_found");
    plugins.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Another program (a virus checker, a sync client) has `on.json` and `added` open as the app starts.
#[test]
fn which_plugins_are_on_and_were_added_isnt_written_over_while_it_cant_be_read() {
    let dir = store("unread-on");
    let code = scripted(&[], &[]);
    let file = |id: &str| package_of(&manifest(id, "1.0.0"), &code, &[]);
    let (own, gone) = (file("jane.own"), file("jane.gone"));
    let bundled: [(&str, &[u8]); 2] = [("own", &own), ("gone", &gone)];
    let start = || Plugins::kept_in(Some(dir.clone()), &bundled);
    let ids = |plugins: &Plugins| plugins.plugins().into_iter().map(|p| p.id).collect::<Vec<_>>();
    let kept_on = || serde_json::from_slice::<Value>(&std::fs::read(dir.join("on.json")).unwrap()).unwrap();
    {
        let plugins = start();
        assert_eq!(plugins.set_on("jane.own".into(), true), None);
        assert!(plugins.remove("jane.gone".into()));
    }
    let on = std::fs::read(dir.join("on.json")).unwrap();
    let added = std::fs::read(dir.join("added")).unwrap();
    {
        let Some(on_shut) = crate::unreadable_tests::Shut::at(&dir.join("on.json")) else { return };
        let added_shut = crate::unreadable_tests::Shut::at(&dir.join("added"));
        let plugins = start();
        // what was removed stays removed, and nothing is written over either file
        assert_eq!(ids(&plugins), ["jane.own"]);
        assert!(plugins.host("jane.own").is_none());
        assert!(plugins.set_restricted(false));
        assert_eq!(plugins.install(file("jane.new")), None);
        drop((on_shut, added_shut));
        assert_eq!(std::fs::read(dir.join("on.json")).unwrap(), on);
        assert_eq!(std::fs::read(dir.join("added")).unwrap(), added);
        // readable again: a later change keeps what the file had of the rest
        assert_eq!(plugins.set_on("jane.new".into(), true), None);
        assert_eq!(kept_on(), json!({ "jane.new": true, "jane.own": true }));
        assert_eq!(plugins.set_on("jane.new".into(), false), None);
        assert_eq!(kept_on(), json!({ "jane.new": false, "jane.own": true }));
    }
    let plugins = start();
    assert!(wait_for(Duration::from_secs(10), || plugins.host("jane.own").is_some()), "on as it was");
    assert_eq!(ids(&plugins), ["jane.new", "jane.own"]);
    assert_eq!(std::fs::read(dir.join("added")).unwrap(), added);
    drop(plugins);
    // one removed and imported again while the file can't be read comes back off, as a new one does
    {
        let Some(shut) = crate::unreadable_tests::Shut::at(&dir.join("on.json")) else { return };
        let plugins = start();
        assert!(plugins.remove("jane.own".into()));
        assert_eq!(plugins.install(file("jane.own")), None);
        drop(shut);
        assert_eq!(plugins.set_on("jane.new".into(), true), None);
        assert_eq!(kept_on(), json!({ "jane.new": true, "jane.own": false }));
    }
    // damaged: put aside, not lost
    std::fs::write(dir.join("on.json"), b"{").unwrap();
    let plugins = start();
    assert!(plugins.host("jane.own").is_none());
    assert_eq!(std::fs::read(dir.join("on.json.damaged")).unwrap(), b"{");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn restricted_mode_as_kept_isnt_written_over_while_it_cant_be_read() {
    let dir = store("unread-restricted");
    let start = || Plugins::kept_in(Some(dir.clone()), &[]);
    {
        let plugins = start();
        let outside = package_of(&manifest("jane.outside", "1.0.0"), &scripted(&[], &[]), &[]);
        assert_eq!(plugins.install(outside), None);
        assert!(plugins.set_restricted(true));
    }
    // (with a plugin from outside kept, a start that takes the file for missing writes "off")
    let Some(shut) = crate::unreadable_tests::Shut::at(&dir.join("restricted")) else { return };
    let plugins = start();
    assert!(plugins.restricted(), "on while it isn't known");
    drop(shut);
    assert_eq!(std::fs::read(dir.join("restricted")).unwrap(), b"on");
    let _ = std::fs::remove_dir_all(dir);
}
