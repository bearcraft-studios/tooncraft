//! The plugins that come inside the app: each the packed file of its folder under `plugins/`, kept
//! in `crates/core/bundled-plugins/` (`python tools/pack_plugin.py --bundle` builds and writes
//! them), or a universal plugin (one file for every Craft app, built from the shared plugins'
//! sources) taken in as it is (`python tools/pack_plugin.py --take`, its SHA-256 in `<name>.made`). [`super::Plugins::new`] adds each to the plugin folder the first time the app comes with
//! it, off, and from then on it is like any imported plugin: the same file format, checked, kept and
//! run the same way. The app holds no code for any of them.

/// Each by its name (its folder's under `plugins/`, for those packed here), and its file.
pub(crate) const BUNDLED: &[(&str, &[u8])] = &[
    ("brush-engine", include_bytes!("../../bundled-plugins/brush-engine.craft-plugin")),
    ("colour-tools", include_bytes!("../../bundled-plugins/colour-tools.craft-plugin")),
    ("ibis-brushes", include_bytes!("../../bundled-plugins/ibis-brushes.craft-plugin")),
    ("interface-look", include_bytes!("../../bundled-plugins/interface-look.craft-plugin")),
    ("keyboard-shortcuts", include_bytes!("../../bundled-plugins/keyboard-shortcuts.craft-plugin")),
    ("krita-brushes", include_bytes!("../../bundled-plugins/krita-brushes.craft-plugin")),
    ("smart-bones", include_bytes!("../../bundled-plugins/smart-bones.craft-plugin")),
    ("stamp-brushes", include_bytes!("../../bundled-plugins/stamp-brushes.craft-plugin")),
    ("storage-folder", include_bytes!("../../bundled-plugins/storage-folder.craft-plugin")),
];

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::plugins::package::{read_package, sha256};
    use crate::plugins::{Plugins, host};
    use tooncraft_engine::keyframes::{KeyValue, Keyframes};

    /// What to do when one of these fails.
    const REPACK: &str = "re-pack them: python tools/pack_plugin.py --bundle";

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    /// The files under `folder` as `prefix`-led paths, in name order, as the pack tool walks them.
    fn files_under(folder: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) {
        let mut names: Vec<String> =
            std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        for name in names {
            if name.starts_with('.') || name == "target" || name == "dist" {
                continue;
            }
            let full = folder.join(&name);
            if full.is_dir() {
                files_under(&full, &format!("{prefix}{name}/"), out);
            } else {
                out.push((format!("{prefix}{name}"), full));
            }
        }
    }

    /// The SHA-256 the pack tool records of what plugin `name` is built from.
    fn sources_digest(name: &str) -> String {
        let mut stream = Vec::new();
        for (folder, label) in
            [(root().join("plugins").join(name), "plugin/"), (root().join("sdk/tooncraft-plugin"), "sdk/")]
        {
            let mut files = Vec::new();
            files_under(&folder, "", &mut files);
            for (path, full) in files {
                let data = std::fs::read(full).unwrap();
                let mut lf = Vec::with_capacity(data.len());
                let mut i = 0;
                while i < data.len() {
                    if data[i] == b'\r' && data.get(i + 1) == Some(&b'\n') {
                        i += 1;
                        continue;
                    }
                    lf.push(data[i]);
                    i += 1;
                }
                stream.extend_from_slice(format!("{label}{path}").as_bytes());
                stream.extend_from_slice(&(lf.len() as u64).to_le_bytes());
                stream.extend_from_slice(&lf);
            }
        }
        sha256(&stream)
    }

    #[test]
    fn each_bundled_file_is_its_folder_packed_from_the_sources_as_they_are() {
        let folders: Vec<String> = std::fs::read_dir(root().join("plugins"))
            .unwrap()
            .map(|e| e.unwrap())
            .filter(|e| e.path().join("manifest.json").is_file())
            .map(|e| e.file_name().into_string().unwrap())
            .collect();
        let bundled_dir = root().join("crates/core/bundled-plugins");
        let taken = |name: &str| bundled_dir.join(format!("{name}.made")).is_file();
        let packed_here = BUNDLED.iter().filter(|(name, _)| !taken(name)).count();
        assert_eq!(folders.len(), packed_here, "every plugin folder is bundled: {REPACK}");
        for (name, bytes) in BUNDLED {
            let package = read_package(bytes).unwrap_or_else(|why| panic!("{name}: {why:?}"));
            if taken(name) {
                // a universal plugin, taken in as it is: the file its note records, naming this app
                let made = std::fs::read_to_string(bundled_dir.join(format!("{name}.made"))).unwrap();
                let recorded = made.lines().next().unwrap_or_default().trim();
                assert_eq!(
                    recorded,
                    sha256(bytes),
                    "{name} changed since it was taken in: python tools/pack_plugin.py --take"
                );
                assert!(package.manifest.apps.contains_key("tooncraft"), "{name} names this app");
                assert!(package.manifest.id.starts_with("io.github.artcraftandroid."), "{name}");
                continue;
            }
            assert!(folders.contains(&(*name).to_owned()), "{name}");
            let manifest = std::fs::read_to_string(root().join("plugins").join(name).join("manifest.json")).unwrap();
            assert_eq!(String::from_utf8_lossy(&package.text), manifest.replace("\r\n", "\n"), "{name}: {REPACK}");
            let recorded =
                std::fs::read_to_string(root().join(format!("crates/core/bundled-plugins/{name}.sources"))).unwrap();
            assert_eq!(recorded.trim(), sources_digest(name), "{name}'s sources changed since it was packed: {REPACK}");
            assert!(package.manifest.id.starts_with("io.github.artcraftandroid."), "{name}");
        }
    }

    /// A panic's place names its source file: packed without `pack_plugin.py`'s fixed names, that
    /// is a folder of whoever packed it, their user name with it.
    #[test]
    fn no_bundled_file_names_a_folder_of_the_machine_it_was_packed_on() {
        for (name, bytes) in BUNDLED {
            let package = read_package(bytes).unwrap_or_else(|why| panic!("{name}: {why:?}"));
            for (path, data) in &package.files {
                for home in [r":\Users\", ":/Users/", "/home/", ".rustup", ".cargo"] {
                    let held = data.windows(home.len()).any(|w| w.eq_ignore_ascii_case(home.as_bytes()));
                    assert!(!held, "{name}: {path} holds {home:?}: {REPACK}");
                }
            }
        }
    }

    #[test]
    fn the_bundled_plugins_come_off_and_run_as_imported_ones_do() {
        let dir = crate::plugins::tests::store("bundled");
        let plugins = Plugins::kept_in(Some(dir.clone()), BUNDLED);
        let listed = plugins.plugins();
        assert_eq!(listed.len(), BUNDLED.len());
        // off, from the app, kept as any imported plugin is
        for p in &listed {
            assert!(!p.on && p.bundled && p.problem.is_none(), "{p:?}");
            assert!(dir.join(&p.id).join(&p.version).join("plugin.wasm").is_file());
        }
        assert!(plugins.restricted());
        // each starts as an imported plugin starts, Restricted mode on
        for p in &listed {
            assert_eq!(plugins.set_on(p.id.clone(), true), None, "{}", p.id);
        }
        for p in &listed {
            let ready = crate::plugins::tests::wait_for(Duration::from_secs(20), || {
                plugins
                    .plugins()
                    .iter()
                    .any(|q| q.id == p.id && !q.adds.is_empty() || q.id == p.id && !q.settings.is_empty())
            });
            assert!(ready, "{} put nothing in the app", p.id);
        }
        // each start ends with what it puts in the app all there (a loaded machine starts them slowly)
        let has = |end: &str, adds: &str| {
            plugins.plugins().iter().any(|p| p.id.ends_with(end) && p.adds.iter().any(|a| a == adds))
        };
        for (end, adds) in [
            ("interface-look", "the interface's colours"),
            ("keyboard-shortcuts", "8 keys"),
            ("colour-tools", "3 filters"),
            ("krita-brushes", "a brush engine for .kpp, .bundle, .myb files"),
            ("ibis-brushes", "a brush engine for .png, .jpg, .jpeg, .webp, .gif, .bmp files"),
            ("brush-engine", "a brush engine for .brush, .brushset, .brushlibrary files"),
        ] {
            assert!(crate::plugins::tests::wait_for(Duration::from_secs(20), || has(end, adds)), "{end}: {adds}");
        }
        let cards = plugins.plugins();
        let card = |end: &str| cards.iter().find(|p| p.id.ends_with(end)).unwrap().clone();
        assert_eq!(card("interface-look").settings.len(), 4);
        assert!(card("interface-look").adds.iter().any(|a| a == "the interface's colours"));
        assert!(card("keyboard-shortcuts").adds.iter().any(|a| a == "8 keys"), "{:?}", card("keyboard-shortcuts").adds);
        assert!(card("colour-tools").adds.iter().any(|a| a == "3 filters"), "{:?}", card("colour-tools").adds);
        assert_eq!(plugins.filters().len(), 3);
        // the look the plugin sets by default: its accent
        assert_eq!(plugins.look().accent, Some(0xFF9F0A));
        // removed, one stays removed at the next start; the others stay on
        assert!(plugins.remove("io.github.artcraftandroid.colour-tools".into()));
        plugins.stop_all();
        drop(plugins);
        let again = Plugins::kept_in(Some(dir.clone()), BUNDLED);
        assert_eq!(again.plugins().len(), BUNDLED.len() - 1);
        assert!(again.plugins().iter().all(|p| p.on));
        again.stop_all();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_stamp_brushes_come_into_the_brush_library_once() {
        let dir = crate::plugins::tests::store("stamps");
        let plugins = Plugins::kept_in(Some(dir.clone()), BUNDLED);
        let session = crate::Session::with_canvas(64, 48, 24);
        session.use_plugins(Arc::clone(&plugins));
        let collections = |s: &crate::Session| s.shared.state.lock().editor.library().collections.len();
        let before = collections(&session);
        assert_eq!(plugins.set_on("io.github.artcraftandroid.stamp-brushes".into(), true), None);
        assert!(crate::plugins::tests::wait_for(Duration::from_secs(20), || collections(&session) == before + 1));
        {
            let st = session.shared.state.lock();
            let lib = st.editor.library();
            let added = lib.collections.last().unwrap();
            assert_eq!(added.name, "Stamps");
            assert_eq!(added.brushes.len(), 5);
        }
        // a start after: not again
        plugins.stop_all();
        assert_eq!(plugins.set_on("io.github.artcraftandroid.stamp-brushes".into(), true), None);
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(collections(&session), before + 1);
        plugins.stop_all();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The bundled Smart Bones plugin.
    const SMART_BONES: &str = "io.github.artcraftandroid.smart-bones";

    fn undo_steps(session: &crate::Session) -> usize {
        session.shared.state.lock().editor.undo_steps()
    }

    /// What Smart Bones keeps in the open project under `key`.
    fn smart_kept(session: &crate::Session, key: &str) -> Option<serde_json::Value> {
        session.shared.state.lock().editor.plugin_data(SMART_BONES).and_then(|m| m.get(key).cloned())
    }

    /// Effect `effect`'s keys on layer `layer`.
    fn effect_keys(session: &crate::Session, layer: u64, effect: u64) -> tooncraft_engine::keyframes::Keyframes {
        let st = session.shared.state.lock();
        let (list, _) = st.editor.plugin_effects(layer).unwrap();
        list.iter().find(|e| e.id == effect).unwrap().keyframes.clone()
    }

    /// Effect `effect`'s key on `channel` at `frame` (as its keys count), if it has one there.
    fn key_at(session: &crate::Session, layer: u64, effect: u64, channel: &str, frame: i64) -> Option<f32> {
        let keys = effect_keys(session, layer, effect);
        let key = keys.channel(channel)?.keys.iter().find(|k| k.frame == frame)?.clone();
        match key.value {
            tooncraft_engine::keyframes::KeyValue::Float(v) => Some(v),
            _ => None,
        }
    }

    fn near(v: Option<f32>, want: f32) -> bool {
        v.is_some_and(|v| (v - want).abs() < 1e-3)
    }

    /// The person keys effect `effect`'s `channel` to `value` at `frame`: a step of theirs, then
    /// the plugins told.
    fn person_keys(session: &crate::Session, layer: u64, effect: u64, channel: &str, frame: i64, value: f32) {
        use tooncraft_engine::easing::Easing;
        use tooncraft_engine::keyframes::{FLOAT, KeyValue};
        assert!(session.shared.state.lock().editor.plugin_edit_effects(layer, |list| {
            let e = list.iter_mut().find(|e| e.id == effect).unwrap();
            e.keyframes.channel_mut(channel, FLOAT).unwrap().set(frame, KeyValue::Float(value), &Easing::default());
            true
        }));
        session.timeline();
    }

    /// The row of the panel showing whose label starts `with`.
    fn panel_row(plugins: &Plugins, with: &str) -> Option<u32> {
        use crate::plugins::panel::PanelRow;
        let panel = plugins.panel()?;
        let at = panel.rows().iter().position(|r| match r {
            PanelRow::Button { label } | PanelRow::Switch { label, .. } | PanelRow::Choice { label, .. } => {
                label.starts_with(with)
            }
            _ => false,
        })?;
        Some(at as u32)
    }

    /// The drawing layer of the current drawing with effects, and its Bones and Mesh effects' ids.
    fn rig_and_mesh(state: &mut host::HostState) -> (u64, u64, u64) {
        let layers = crate::plugins::api::call(state, "layers.list", serde_json::Value::Null).unwrap();
        for l in layers.as_array().unwrap() {
            let id = l["id"].as_u64().unwrap();
            let list = crate::plugins::api::call(state, "effects.list", serde_json::json!({ "layer": id })).unwrap();
            let of = |kind: &str| {
                list.as_array().unwrap().iter().find(|e| e["kind"] == kind).map(|e| e["id"].as_u64().unwrap())
            };
            if let (Some(rig), Some(mesh)) = (of("bones"), of("mesh")) {
                return (id, rig, mesh);
            }
        }
        panic!("no rigged layer: {layers}");
    }

    #[test]
    fn smart_bones_bend_a_mesh_as_its_bone_turns_in_the_persons_own_undo_step_and_after_a_reopen() {
        use serde_json::json;
        let dir = crate::plugins::tests::store("smart-bones");
        let plugins = Plugins::kept_in(Some(dir.clone()), BUNDLED);
        let session = crate::Session::with_canvas(64, 48, 24);
        session.use_plugins(Arc::clone(&plugins));
        assert_eq!(plugins.set_on(SMART_BONES.into(), true), None);
        let wait = Duration::from_secs(20);
        // started, and listening for changes
        let started = || {
            plugins.plugins().iter().any(|p| p.id == SMART_BONES && p.adds.iter().any(|a| a.starts_with("listens for")))
        };
        assert!(crate::plugins::tests::wait_for(wait, started));
        let host = plugins.host(SMART_BONES).unwrap();
        let mut state = host::HostState::bare(Arc::clone(&host));
        let (layer, rig, mesh) = crate::plugins::tests::rigged(&session, &mut state);
        let start = i64::from(session.shared.state.lock().editor.plugin_effects(layer).unwrap().1);
        let at = i64::from(session.shared.state.lock().editor.frame()) - start;
        // the person turns the bone a radian and moves a mesh point 10 px right there
        person_keys(&session, layer, rig, "brot,0", at, 1.0);
        person_keys(&session, layer, mesh, "cx,3", at, 50.0);
        // a pose added at that angle on the panel: kept in the project, as a step of its own
        assert!(plugins.run_command(format!("{SMART_BONES}:smart_bones"), String::new()));
        assert!(crate::plugins::tests::wait_for(wait, || panel_row(&plugins, "Add Pose").is_some()));
        let steps = undo_steps(&session);
        assert!(plugins.panel_touched(panel_row(&plugins, "Add Pose").unwrap(), 1.0));
        assert!(crate::plugins::tests::wait_for(wait, || smart_kept(&session, "baked").is_some()));
        assert!(crate::plugins::tests::wait_for(wait, || undo_steps(&session) == steps + 1));
        let bones = smart_kept(&session, "bones").unwrap();
        assert_eq!(bones[0]["layer"], json!({ "$id": layer }), "{bones}");
        let pose = &bones[0]["poses"][0];
        assert!((pose["turn"].as_f64().unwrap() - 1.0).abs() < 1e-4, "{bones}");
        assert_eq!(pose["meshes"][0]["points"], json!([[3, 10.0, 0.0]]), "{bones}");
        assert!(near(key_at(&session, layer, mesh, "cx,3", at), 50.0));
        // the person keys the bone half way back ten frames on: the mesh's keys follow over the
        // frames between, linear as the pose eases in, within the person's own step
        let steps = undo_steps(&session);
        person_keys(&session, layer, rig, "brot,0", at + 10, 0.5);
        assert_eq!(undo_steps(&session), steps + 1);
        assert!(crate::plugins::tests::wait_for(wait, || near(key_at(&session, layer, mesh, "cx,3", at + 10), 45.0)));
        assert!(near(key_at(&session, layer, mesh, "cx,3", at + 5), 47.5));
        assert!(near(key_at(&session, layer, mesh, "cy,3", at + 5), 40.0));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(undo_steps(&session), steps + 1);
        // one undo takes back both, and it isn't written again behind it: redo brings both back
        assert!(session.undo());
        assert_eq!(key_at(&session, layer, rig, "brot,0", at + 10), None);
        assert_eq!(key_at(&session, layer, mesh, "cx,3", at + 10), None);
        session.timeline();
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(key_at(&session, layer, mesh, "cx,3", at + 10), None);
        assert!(session.redo());
        assert!(near(key_at(&session, layer, mesh, "cx,3", at + 10), 45.0));
        // saved and reopened: its objects have new ids, and it still drives the mesh
        // (this test's own message is over: one under way never works on a project opened since)
        state.end_step();
        let bytes = session.project_file().unwrap();
        assert!(session.open_project_file(bytes).is_ok());
        let (layer, rig, mesh) = rig_and_mesh(&mut state);
        let bones = smart_kept(&session, "bones").unwrap();
        assert_eq!((&bones[0]["layer"], &bones[0]["effect"]), (&json!({ "$id": layer }), &json!({ "$id": rig })));
        person_keys(&session, layer, rig, "brot,0", at + 20, 0.0);
        assert!(crate::plugins::tests::wait_for(wait, || near(key_at(&session, layer, mesh, "cx,3", at + 20), 40.0)));
        assert!(near(key_at(&session, layer, mesh, "cx,3", at + 15), 42.5));
        assert!(near(key_at(&session, layer, mesh, "cx,3", at + 10), 45.0));
        // turned off, it changes nothing
        assert_eq!(plugins.set_on(SMART_BONES.into(), false), None);
        assert!(crate::plugins::tests::wait_for(wait, || host.has_ended()));
        let before = effect_keys(&session, layer, mesh);
        person_keys(&session, layer, rig, "brot,0", at + 30, 1.0);
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(effect_keys(&session, layer, mesh), before);
        plugins.stop_all();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A platform that reads the session again only when woken, as the Android interface does
    /// (on its own thread, a moment later): each notice it found then.
    #[derive(Default)]
    struct WokenShell {
        session: std::sync::Mutex<std::sync::Weak<crate::Session>>,
        notices: Arc<std::sync::Mutex<Vec<String>>>,
    }

    impl crate::plugins::PluginPlatform for WokenShell {
        fn wake(&self) {
            let Some(session) = self.session.lock().unwrap().upgrade() else { return };
            let notices = Arc::clone(&self.notices);
            std::thread::spawn(move || {
                if let Some(n) = session.take_notice() {
                    notices.lock().unwrap().push(n.text);
                }
            });
        }

        fn fetch(&self, _: crate::plugins::PluginRequest) -> crate::plugins::PluginResponse {
            crate::plugins::PluginResponse {
                status: 0,
                headers: Vec::new(),
                body: Vec::new(),
                error: Some("no".into()),
            }
        }

        fn pick_file(&self, _: String, _: u64, _: Vec<String>) -> bool {
            false
        }

        fn pick_folder(&self, _: String) -> bool {
            false
        }

        fn pick_plugin_folder(&self, _: String, _: u64) -> bool {
            false
        }
    }

    #[test]
    fn smart_bones_notice_at_rest_reaches_an_interface_that_reads_only_when_woken() {
        let dir = crate::plugins::tests::store("smart-bones-notice");
        let plugins = Plugins::kept_in(Some(dir.clone()), BUNDLED);
        let session = crate::Session::with_canvas(64, 48, 24);
        let shell = Arc::new(WokenShell::default());
        *shell.session.lock().unwrap() = Arc::downgrade(&session);
        plugins.use_platform(Arc::clone(&shell) as Arc<dyn crate::plugins::PluginPlatform>);
        session.use_plugins(Arc::clone(&plugins));
        assert_eq!(plugins.set_on(SMART_BONES.into(), true), None);
        let wait = Duration::from_secs(20);
        let started = || {
            plugins.plugins().iter().any(|p| p.id == SMART_BONES && p.adds.iter().any(|a| a.starts_with("listens for")))
        };
        assert!(crate::plugins::tests::wait_for(wait, started));
        let host = plugins.host(SMART_BONES).unwrap();
        let mut state = host::HostState::bare(Arc::clone(&host));
        let _ = crate::plugins::tests::rigged(&session, &mut state);
        // the bone at rest: Add Pose says to turn it first, and the interface, woken, shows it
        let add = reshown(&plugins, "Add Pose at +0");
        std::thread::sleep(Duration::from_millis(300));
        shell.notices.lock().unwrap().clear();
        assert!(plugins.panel_touched(add, 1.0));
        let said = || shell.notices.lock().unwrap().iter().any(|n| n.starts_with("Turn the bone away from rest"));
        assert!(crate::plugins::tests::wait_for(wait, said), "{:?}", shell.notices.lock().unwrap());
        // once, and no pose made
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(session.take_notice(), None);
        assert_eq!(smart_kept(&session, "bones"), None);
        plugins.stop_all();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The bone the panel's Bone list has picked.
    fn bone_picked(plugins: &Plugins) -> Option<u32> {
        use crate::plugins::panel::PanelRow;
        plugins.panel()?.rows().iter().find_map(|r| match r {
            PanelRow::Choice { label, chosen, .. } if label == "Bone" => Some(*chosen),
            _ => None,
        })
    }

    #[test]
    fn smart_bones_panel_opens_on_the_bone_selected_on_the_rig() {
        use tooncraft_engine::bones::Bone;
        use tooncraft_engine::effects::EffectKind;
        use tooncraft_engine::geom::Vec2;
        let dir = crate::plugins::tests::store("smart-bones-selected");
        let plugins = Plugins::kept_in(Some(dir.clone()), BUNDLED);
        let session = crate::Session::with_canvas(64, 48, 24);
        session.use_plugins(Arc::clone(&plugins));
        assert_eq!(plugins.set_on(SMART_BONES.into(), true), None);
        let wait = Duration::from_secs(20);
        let started = || {
            plugins.plugins().iter().any(|p| p.id == SMART_BONES && p.adds.iter().any(|a| a.starts_with("listens for")))
        };
        assert!(crate::plugins::tests::wait_for(wait, started));
        let host = plugins.host(SMART_BONES).unwrap();
        let mut state = host::HostState::bare(Arc::clone(&host));
        let (layer, rig, _) = crate::plugins::tests::rigged(&session, &mut state);
        // three bones in a chain, the rig picked on the layer's effects and its second bone selected
        assert!(session.shared.state.lock().editor.plugin_edit_effects(layer, |list| {
            let Some(EffectKind::Bones(b)) = list.iter_mut().find(|e| e.id == rig).map(|e| &mut e.kind) else {
                return false;
            };
            let mut b2 = Bone::new("B2", 0, Vec2::new(30.0, 10.0));
            b2.length = 20.0;
            let mut b3 = Bone::new("B3", 1, Vec2::new(50.0, 10.0));
            b3.length = 20.0;
            b.bones.extend([b2, b3]);
            true
        }));
        session.select_effect(Some(rig));
        session.select_hierarchy_bone(1);
        let listed =
            crate::plugins::api::call(&mut state, "bones.list", serde_json::json!({ "layer": layer })).unwrap();
        assert_eq!(listed["selected"], serde_json::json!(1), "{listed}");
        // opened: on B2, not on the first bone (as it once was)
        reshown(&plugins, "Add Pose");
        assert!(
            crate::plugins::tests::wait_for(wait, || bone_picked(&plugins) == Some(1)),
            "{:?}",
            bone_picked(&plugins)
        );
        // B3 picked on the panel holds while the rig keeps B2 selected
        let row = panel_row(&plugins, "Bone").unwrap();
        assert!(plugins.panel_touched(row, 2.0));
        assert!(crate::plugins::tests::wait_for(wait, || bone_picked(&plugins) == Some(2)));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(bone_picked(&plugins), Some(2));
        // the first bone selected on the rig, the panel opened again: on it
        session.select_hierarchy_bone(0);
        reshown(&plugins, "Add Pose");
        assert!(
            crate::plugins::tests::wait_for(wait, || bone_picked(&plugins) == Some(0)),
            "{:?}",
            bone_picked(&plugins)
        );
        // no bone selected (the rig's effect not picked): bones.list says none
        session.select_effect(None);
        let listed =
            crate::plugins::api::call(&mut state, "bones.list", serde_json::json!({ "layer": layer })).unwrap();
        assert_eq!(listed["selected"], serde_json::Value::Null, "{listed}");
        plugins.stop_all();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Layer or row `id`'s own key on `channel` at `frame` (as its keys count), if it has one there.
    fn layer_key(session: &crate::Session, id: u64, channel: &str, frame: i64) -> Option<KeyValue> {
        let st = session.shared.state.lock();
        let k = st.editor.plugin_keys(id)?;
        k.keys.channel(channel)?.keys.iter().find(|k| k.frame == frame).map(|k| k.value.clone())
    }

    fn point(v: Option<KeyValue>) -> Option<(f32, f32)> {
        match v? {
            KeyValue::Point { at, .. } => Some((at.x, at.y)),
            _ => None,
        }
    }

    /// Whether point key `v` is at `(x, y)`, give or take a thousandth.
    fn near_point(v: Option<KeyValue>, (x, y): (f32, f32)) -> bool {
        point(v).is_some_and(|(a, b)| (a - x).abs() < 1e-3 && (b - y).abs() < 1e-3)
    }

    /// The person changes layer `id`'s own keys by `f`: a step of theirs, then the plugins told.
    fn person_keys_layer(session: &crate::Session, id: u64, f: impl FnOnce(&mut Keyframes)) {
        assert!(session.shared.state.lock().editor.plugin_edit_keys(id, |k| {
            f(k);
            true
        }));
        session.timeline();
    }

    /// The panel shown again (as the menu item does).
    fn reshown(plugins: &Plugins, row: &str) -> u32 {
        assert!(plugins.run_command(format!("{SMART_BONES}:smart_bones"), String::new()));
        assert!(crate::plugins::tests::wait_for(Duration::from_secs(20), || panel_row(plugins, row).is_some()));
        panel_row(plugins, row).unwrap()
    }

    #[test]
    fn smart_bones_move_path_points_drive_a_layer_and_the_frame_it_shows_and_a_dial_bends_nothing() {
        use serde_json::json;
        use tooncraft_engine::geom::Vec2;
        use tooncraft_engine::keyframes::{INT, POINT};
        use tooncraft_engine::symbol::SymbolUse;
        use tooncraft_engine::vector::VectorShape;
        use tooncraft_engine::vector::path::{PathPoint, Subpath};
        use tooncraft_engine::vector::path_layer::PathArt;
        let dir = crate::plugins::tests::store("smart-bones-more");
        let plugins = Plugins::kept_in(Some(dir.clone()), BUNDLED);
        let session = crate::Session::with_canvas(64, 48, 24);
        session.use_plugins(Arc::clone(&plugins));
        assert_eq!(plugins.set_on(SMART_BONES.into(), true), None);
        let wait = Duration::from_secs(20);
        let started = || {
            plugins.plugins().iter().any(|p| p.id == SMART_BONES && p.adds.iter().any(|a| a.starts_with("listens for")))
        };
        assert!(crate::plugins::tests::wait_for(wait, started));
        let host = plugins.host(SMART_BONES).unwrap();
        let mut state = host::HostState::bare(Arc::clone(&host));
        let (layer, rig, _) = crate::plugins::tests::rigged(&session, &mut state);
        let mut call = |method: &str, args: serde_json::Value| {
            let r = crate::plugins::api::call(&mut state, method, args).unwrap();
            state.end_step();
            r
        };
        // a path layer and a symbol layer in the rig's drawing
        let path = call("layers.add", json!({}))["id"].as_u64().unwrap();
        let shown = call("layers.add", json!({}))["id"].as_u64().unwrap();
        {
            let e = &mut session.shared.state.lock().editor;
            let points = [(10.0, 10.0), (30.0, 10.0), (50.0, 10.0)].map(|(x, y)| PathPoint::corner(x, y)).to_vec();
            let shape = VectorShape { subpaths: vec![Subpath { points, closed: false }], ..VectorShape::default() };
            assert!(e.plugin_edit_layer(path, |l| {
                l.path = Some(PathArt { shape, ..PathArt::default() });
                l.redraw();
                true
            }));
            assert!(e.plugin_edit_layer(shown, |l| {
                l.symbol = Some(SymbolUse::new(77));
                true
            }));
        }
        // the drawing lasting 40 frames
        let row = call("layers.list", json!({}))[0]["row"].as_u64().unwrap();
        assert!(session.shared.state.lock().editor.plugin_edit_row(row, |r| {
            for d in r.drawings.iter_mut().filter(|d| d.layers.iter().any(|l| l.id == layer)) {
                d.length = d.length.max(40);
            }
            true
        }));
        let start = i64::from(session.shared.state.lock().editor.plugin_effects(layer).unwrap().1);
        let at = i64::from(session.shared.state.lock().editor.frame()) - start;
        let plain = call("layers.keys", json!({ "layer": shown }))["plain"].clone();
        let (px, py) = (plain["x"].as_f64().unwrap() as f32, plain["y"].as_f64().unwrap() as f32);
        let time = plain["ti"].as_i64().unwrap();
        // the rig's bone picked, then the symbol layer selected and driven by it
        call("layers.select", json!({ "id": layer }));
        reshown(&plugins, "Add Pose");
        call("layers.select", json!({ "id": shown }));
        assert!(plugins.panel_touched(reshown(&plugins, "Drive the Selected Layer"), 1.0));
        let driving =
            || smart_kept(&session, "bones").is_some_and(|b| b[0]["drives"][0]["layer"] == json!({ "$id": shown }));
        assert!(crate::plugins::tests::wait_for(wait, driving));
        // the person turns the bone a radian, moves a path point 20 px down, the driven layer 6 px
        // right and shows its clip's third frame there
        person_keys(&session, layer, rig, "brot,0", at, 1.0);
        person_keys_layer(&session, path, |k| {
            let p = KeyValue::Point { at: Vec2::new(30.0, 30.0), inward: Vec2::ZERO, outward: Vec2::ZERO };
            k.channel_mut("cp,0,1", POINT).unwrap().set(at, p, &Default::default());
        });
        person_keys_layer(&session, shown, |k| {
            let p = KeyValue::Point { at: Vec2::new(px + 6.0, py), inward: Vec2::ZERO, outward: Vec2::ZERO };
            k.channel_mut("pos", POINT).unwrap().set(at, p, &Default::default());
            k.channel_mut("ti", INT).unwrap().set(at, KeyValue::Int(time + 2), &Default::default());
        });
        // a pose added there holds each, from where it rests
        call("layers.select", json!({ "id": layer }));
        assert!(plugins.panel_touched(reshown(&plugins, "Add Pose"), 1.0));
        let posed =
            || smart_kept(&session, "bones").is_some_and(|b| b[0]["poses"].as_array().is_some_and(|p| p.len() == 1));
        assert!(crate::plugins::tests::wait_for(wait, posed));
        let bones = smart_kept(&session, "bones").unwrap();
        let pose = &bones[0]["poses"][0];
        assert_eq!(
            pose["paths"],
            json!([{ "layer": { "$id": path }, "points": [[0, 1, [0.0, 20.0, 0.0, 0.0, 0.0, 0.0]]] }]),
            "{bones}"
        );
        assert_eq!(
            pose["layers"],
            json!([{ "layer": { "$id": shown }, "by": { "x": 6.0 }, "time": time + 2 }]),
            "{bones}"
        );
        // the bone keyed half way back ten frames on: the path point and the layer follow half way,
        // the frame shown goes back until the pose is reached
        person_keys(&session, layer, rig, "brot,0", at + 10, 0.5);
        let followed = || near_point(layer_key(&session, path, "cp,0,1", at + 10), (30.0, 20.0));
        assert!(crate::plugins::tests::wait_for(wait, followed), "{:?}", layer_key(&session, path, "cp,0,1", at + 10));
        let x = point(layer_key(&session, shown, "pos", at + 10)).unwrap().0;
        assert!((x - (px + 3.0)).abs() < 1e-3, "{x}");
        assert!((point(layer_key(&session, shown, "pos", at + 5)).unwrap().0 - (px + 4.5)).abs() < 1e-3);
        assert_eq!(layer_key(&session, shown, "ti", at + 10), Some(KeyValue::Int(time)));
        assert_eq!(layer_key(&session, shown, "ti", at), Some(KeyValue::Int(time + 2)));
        // the path's resting point moved: its keys written again from there
        assert!(session.shared.state.lock().editor.plugin_edit_layer(path, |l| {
            l.path.as_mut().unwrap().shape.subpaths[0].points[1] = PathPoint::corner(30.0, 12.0);
            true
        }));
        session.timeline();
        let again = || near_point(layer_key(&session, path, "cp,0,1", at + 10), (30.0, 22.0));
        assert!(crate::plugins::tests::wait_for(wait, again), "{:?}", layer_key(&session, path, "cp,0,1", at + 10));
        // made a dial: it bends nothing (strength 0) and still drives its poses; a bone again after
        let strength = |call: &mut dyn FnMut(&str, serde_json::Value) -> serde_json::Value| {
            let list = call("effects.list", json!({ "layer": layer }));
            let rig = list.as_array().unwrap().iter().find(|e| e["id"] == rig).unwrap().clone();
            rig["settings"]["b"][0].get("st").and_then(serde_json::Value::as_f64)
        };
        assert!(plugins.panel_touched(reshown(&plugins, "Dial"), 1.0));
        let dial = || smart_kept(&session, "bones").is_some_and(|b| b[0]["dial"] == true);
        assert!(crate::plugins::tests::wait_for(wait, dial));
        assert_eq!(strength(&mut call), Some(0.0));
        person_keys(&session, layer, rig, "brot,0", at + 10, 1.0);
        let bent = || near_point(layer_key(&session, path, "cp,0,1", at + 10), (30.0, 32.0));
        assert!(crate::plugins::tests::wait_for(wait, bent), "{:?}", layer_key(&session, path, "cp,0,1", at + 10));
        assert!(plugins.panel_touched(reshown(&plugins, "Dial"), 0.0));
        let bone = || smart_kept(&session, "bones").is_some_and(|b| b[0].get("dial").is_none());
        assert!(crate::plugins::tests::wait_for(wait, bone));
        assert_eq!(strength(&mut call), None);
        plugins.stop_all();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What holds the character's skeleton: a group of the drawing's layers or the row, the hair in a
    /// folder under it; or a group of rows, the hair a layer of one of them (as the tester has it).
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Skeleton {
        LayerGroup,
        Row,
        RowGroup,
    }

    /// The hair of a character (Discord): a layer bound to the head bone of the skeleton `on` holds,
    /// with a mesh a smart bone drives (a bone of its own, or with `own` off the head bone itself). At
    /// each frame, and as the head bone is turned with the bone tool, it shows where the head bone
    /// carries it, its own motion on top; with its own effects hidden, where the head bone carries it
    /// at rest.
    fn hair_follows_the_head(on: Skeleton, own: bool) {
        use tooncraft_engine::bones::{Bone, Bones, NONE};
        use tooncraft_engine::easing::Easing;
        use tooncraft_engine::effects::mesh::Mesh;
        use tooncraft_engine::effects::{self, Effect, EffectKind};
        use tooncraft_engine::geom::{IRect, Vec2};
        use tooncraft_engine::keyframes::FLOAT;
        use tooncraft_engine::projfile::Kind;
        let what = format!("{on:?}, own bones {own}");
        let dir = crate::plugins::tests::store(&format!("smart-bones-hair-{on:?}-{own}"));
        let plugins = Plugins::kept_in(Some(dir.clone()), BUNDLED);
        let session = crate::Session::with_canvas(200, 200, 24);
        session.set_viewport(640.0, 480.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        session.use_plugins(Arc::clone(&plugins));
        assert_eq!(plugins.set_on(SMART_BONES.into(), true), None);
        let wait = Duration::from_secs(20);
        let started = || {
            plugins.plugins().iter().any(|p| p.id == SMART_BONES && p.adds.iter().any(|a| a.starts_with("listens for")))
        };
        assert!(crate::plugins::tests::wait_for(wait, started), "{what}");
        // the head's joint, and the middle of the hair (a block 20 a side) over it
        let (joint, middle) = (Vec2::new(100.0, 120.0), Vec2::new(100.0, 60.0));
        let quarter = std::f32::consts::FRAC_PI_2;
        // the head bone's turn at rest: straight up, or on from the neck's
        let up = -quarter;
        let rest = if own { 0.0 } else { up };
        let (hair, drawn, holder, skeleton, rig, mesh) = {
            let mut st = session.shared.state.lock();
            let e = &mut st.editor;
            let p = &mut e.project;
            let mut folder = p.new_layer_group("body full");
            let mut hair = p.new_drawing_layer("hair");
            hair.pixels.paste(90, 50, 20, 20, &[255; 20 * 20 * 4]);
            let mut bend = Effect::new(p.new_id(), effects::MESH);
            let points = [(80.0, 40.0), (150.0, 40.0), (80.0, 80.0), (150.0, 80.0)].map(|(x, y)| Vec2::new(x, y));
            bend.kind =
                EffectKind::Mesh(Mesh { points: points.to_vec(), indices: vec![0, 1, 2, 1, 3, 2], ..Mesh::default() });
            let mesh = bend.id;
            // its own bone turns about the hair's middle
            let mut bone = Bone::new("Strand", NONE, middle);
            bone.length = 20.0;
            let mut fx = Effect::new(p.new_id(), effects::BONES);
            fx.kind = EffectKind::Bones(Bones { bones: vec![bone], ..Bones::default() });
            let rig = fx.id;
            if own {
                hair.effects.push(fx);
            }
            hair.effects.push(bend);
            // the head bone, bound to the hair alone, at the end of the neck's (unless it is the
            // smart one), and a bone bound to nothing thrown far off
            let mut neck = Bone::new("Neck", NONE, Vec2::new(100.0, 180.0));
            (neck.rotation, neck.length) = (up, 60.0);
            let mut head = if own { Bone::new("Head", 0, Vec2::new(1.0, 0.0)) } else { Bone::new("Head", NONE, joint) };
            (head.rotation, head.length) = (rest, 40.0);
            head.bound_layers = vec![p.file.uuid(Kind::Object, hair.id)];
            let mut arm = Bone::new("Arm", NONE, Vec2::new(100.0, 180.0));
            (arm.rotation, arm.length) = (up, 40.0);
            let bones = if own { vec![neck, head, arm] } else { vec![head, arm] };
            let thrown = format!("bx,{}", bones.len() - 1);
            let mut fx = Effect::new(p.new_id(), effects::BONES);
            fx.kind = EffectKind::Bones(Bones { bones, ..Bones::default() });
            fx.keyframes.channel_mut(&thrown, FLOAT).unwrap().set(0, KeyValue::Float(600.0), &Easing::default());
            let skeleton = fx.id;
            let mut character = p.new_layer_group("Character");
            let mut rows = p.new_row_group("Group");
            let clip = &mut p.scenes[0];
            clip.layers.truncate(1);
            clip.layers[0].drawings.truncate(1);
            let holder = match on {
                Skeleton::LayerGroup => (&mut character.effects, character.id),
                Skeleton::Row => {
                    let row = &mut clip.layers[0];
                    (&mut row.effects, row.id)
                }
                Skeleton::RowGroup => (&mut rows.effects, rows.id),
            };
            holder.0.push(fx);
            let holder = holder.1;
            let (id, drawn) = (hair.id, hair.pixels.clone());
            let drawing = &mut clip.layers[0].drawings[0];
            (drawing.start, drawing.length) = (1, 24);
            drawing.layers = match on {
                Skeleton::LayerGroup => {
                    (folder.depth, hair.depth) = (1, 2);
                    vec![character, folder, hair]
                }
                Skeleton::Row => {
                    hair.depth = 1;
                    vec![folder, hair]
                }
                Skeleton::RowGroup => vec![hair],
            };
            drawing.settle_groups();
            if on == Skeleton::RowGroup {
                clip.layers[0].depth = 1;
                clip.layers.insert(0, rows);
                clip.settle_groups();
            }
            assert!(e.plugin_select_layer(id), "{what}");
            e.pick_tool(crate::Tool::Pointer);
            (id, drawn, holder, skeleton, rig, mesh)
        };
        session.timeline();
        // the bone the hair's motion hangs on, and its angle at rest
        let (of, driver, still) = if own { (hair, rig, 0.0) } else { (holder, skeleton, rest) };
        // turned a radian at frame 11, the hair's mesh moved 24 right there: its pose
        person_keys(&session, of, driver, "brot,0", 0, still);
        person_keys(&session, of, driver, "brot,0", 10, still + 1.0);
        let corners = [80.0, 150.0, 80.0, 150.0];
        for (i, x) in corners.into_iter().enumerate() {
            person_keys(&session, hair, mesh, &format!("cx,{i}"), 10, x + 24.0);
        }
        session.shared.state.lock().editor.go_to_frame(11);
        session.timeline();
        assert!(plugins.panel_touched(reshown(&plugins, "Add Pose"), 1.0), "{what}");
        assert!(crate::plugins::tests::wait_for(wait, || smart_kept(&session, "baked").is_some()), "{what}");
        // back at rest at frame 21: the plugin keys the mesh back with it
        person_keys(&session, of, driver, "brot,0", 20, still);
        assert!(
            crate::plugins::tests::wait_for(wait, || near(key_at(&session, hair, mesh, "cx,0", 20), 80.0)),
            "{what}"
        );
        assert!(near(key_at(&session, hair, mesh, "cx,0", 10), 104.0), "{what}");
        assert!(near(key_at(&session, hair, mesh, "cx,0", 5), 92.0), "{what}");
        if own {
            // the head turns a quarter over the same frames
            person_keys(&session, holder, skeleton, "brot,1", 0, rest);
            person_keys(&session, holder, skeleton, "brot,1", 20, rest + quarter);
        }
        // the middle of the hair as the canvas shows it at `frame` (as drawn, where nothing moves it)
        let shown = |frame: u32| {
            let mut st = session.shared.state.lock();
            let picture = st.editor.layer_shown(hair, frame).unwrap_or(&drawn);
            let page = picture.read_rect(IRect::new(0, 0, 200, 200));
            let (mut at, mut ink) = (Vec2::new(0.0, 0.0), 0.0);
            for (i, px) in page.as_chunks::<4>().0.iter().enumerate() {
                let a = f32::from(px[3]);
                at = at + Vec2::new((i % 200) as f32 + 0.5, (i / 200) as f32 + 0.5) * a;
                ink += a;
            }
            assert!(
                (ink / 255.0 - 400.0).abs() < 25.0,
                "{what}, frame {frame}: {} pixels of the hair's 400",
                ink / 255.0
            );
            at * (1.0 / ink)
        };
        let turned = |v: Vec2, by: f32| Vec2::new(v.x * by.cos() - v.y * by.sin(), v.x * by.sin() + v.y * by.cos());
        for smart in [true, false] {
            if !smart {
                plugins.stop_all();
                // its own bones and mesh hidden, as the eyes on its Effects card do
                assert!(session.shared.state.lock().editor.plugin_edit_effects(hair, |list| {
                    list.iter_mut().for_each(|e| e.visible = false);
                    true
                }));
            }
            for frame in [1, 4, 6, 11, 16, 21] {
                let along = (frame - 1) as f32 / 20.0;
                // how far the driving bone is turned, and so how much of the pose shows
                let pose = 1.0 - (2.0 * along - 1.0).abs();
                let head = if own { quarter * along } else { pose };
                let moved = match (smart, own) {
                    (false, _) => Vec2::new(0.0, 0.0),
                    (true, true) => turned(Vec2::new(24.0 * pose, 0.0), pose),
                    (true, false) => Vec2::new(24.0 * pose, 0.0),
                };
                let want = joint + turned(middle + moved - joint, head);
                let got = shown(frame);
                assert!(
                    got.distance(want) < 0.75,
                    "{what}, smart bones {smart}, frame {frame}: the hair's middle at {got:?}, not {want:?}"
                );
            }
            if on != Skeleton::RowGroup {
                continue;
            }
            // the skeleton's row picked, the head bone turned with the bone tool at frame 11 by a
            // press near its tail: the hair goes along with the finger, and stays there once it lifts
            let pose = if smart { turned(Vec2::new(24.0, 0.0), 1.0) } else { Vec2::new(0.0, 0.0) };
            let finger = |by: f32| joint + turned(Vec2::new(0.0, -36.0), quarter / 2.0 + by);
            let on_screen = |st: &crate::State, at: Vec2| st.editor.view().to_screen().apply(at);
            {
                let mut st = session.shared.state.lock();
                st.editor.go_to_frame(11);
                st.editor.select_layer(0);
                st.editor.select_effect(Some(skeleton));
                st.editor.select_hierarchy_bone(1);
                st.editor.pick_bone_mode(crate::BoneMode::Transform);
                let at = on_screen(&st, finger(0.0));
                assert!(st.editor.stroke_begin(at, 1.0), "{what}");
            }
            for (by, lifted) in [(0.2, false), (0.4, false), (0.6, false), (0.6, true)] {
                {
                    let mut st = session.shared.state.lock();
                    let at = on_screen(&st, finger(by));
                    if lifted {
                        st.editor.stroke_end();
                    } else {
                        st.editor.stroke_to(at, 1.0);
                    }
                }
                let want = joint + turned(middle + pose - joint, quarter / 2.0 + by);
                let got = shown(11);
                assert!(
                    got.distance(want) < 0.75,
                    "{what}, smart bones {smart}, the head turned {by} (lifted {lifted}): {got:?}, not {want:?}"
                );
            }
            assert!(session.undo(), "{what}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hair_driven_by_smart_bones_follows_the_head_bone_it_is_bound_to_with_its_own_motion_on_top() {
        for on in [Skeleton::LayerGroup, Skeleton::Row, Skeleton::RowGroup] {
            hair_follows_the_head(on, true);
        }
        // the head bone itself the smart bone (the row's: the plugin's panel reaches no further out)
        hair_follows_the_head(Skeleton::Row, false);
    }

    /// Smart Bones on, driving a mesh: the rigged layer moved with the transform tool, then the view
    /// moved with two fingers, then the frames played. It hears of the layer's change once, as the
    /// finger lifts (each move of the drag starts again from the layer as the press found it, so
    /// its keys written on the way went at the next move), and of the view's moves and playback's
    /// steps not at all: they change no layer. (Told of every move, it wrote its keys again at
    /// each, holding the session on the way, as the finger moved and the frames played.)
    #[test]
    fn smart_bones_hear_of_a_transform_drag_once_and_of_the_view_and_playback_not_at_all() {
        use crate::touch::{Phase, PointerKind};
        use crate::{PointerSample, Tool};
        let dir = crate::plugins::tests::store("smart-bones-drag");
        let plugins = Plugins::kept_in(Some(dir.clone()), BUNDLED);
        let session = crate::Session::with_canvas(64, 48, 24);
        session.use_plugins(Arc::clone(&plugins));
        session.set_viewport(640.0, 480.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        assert_eq!(plugins.set_on(SMART_BONES.into(), true), None);
        let wait = Duration::from_secs(20);
        let started = || {
            plugins.plugins().iter().any(|p| p.id == SMART_BONES && p.adds.iter().any(|a| a.starts_with("listens for")))
        };
        assert!(crate::plugins::tests::wait_for(wait, started));
        let host = plugins.host(SMART_BONES).unwrap();
        let mut state = host::HostState::bare(Arc::clone(&host));
        let (layer, rig, mesh) = crate::plugins::tests::rigged(&session, &mut state);
        assert!(session.shared.state.lock().editor.plugin_edit_layer(layer, |l| {
            l.pixels.paste(8, 8, 32, 32, &[255; 32 * 32 * 4]);
            true
        }));
        let start = i64::from(session.shared.state.lock().editor.plugin_effects(layer).unwrap().1);
        let at = i64::from(session.shared.state.lock().editor.frame()) - start;
        // a pose driving the mesh, the bone keyed back half way ten frames on: baked
        person_keys(&session, layer, rig, "brot,0", at, 1.0);
        person_keys(&session, layer, mesh, "cx,3", at, 50.0);
        assert!(plugins.panel_touched(reshown(&plugins, "Add Pose"), 1.0));
        assert!(crate::plugins::tests::wait_for(wait, || smart_kept(&session, "baked").is_some()));
        person_keys(&session, layer, rig, "brot,0", at + 10, 0.5);
        assert!(crate::plugins::tests::wait_for(wait, || near(key_at(&session, layer, mesh, "cx,3", at + 10), 45.0)));
        // nothing waiting: what it handles from here on is counted
        let handled = || host.handled.load(std::sync::atomic::Ordering::Relaxed);
        let settled = |what: &str| {
            let mut last = handled();
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(50));
                let now = handled();
                if now == last && host.waiting() == 0 {
                    return now;
                }
                last = now;
            }
            panic!("{what}: Smart Bones kept busy");
        };
        let finger = |id: u64, phase: Phase, x: f32, y: f32| {
            let _ = session.pointer_now(id, phase, PointerKind::Touch, x, y, 1.0, 0.0, 0.0, 0.0, 0.0);
        };
        let moved = |id: u64, x: f32, y: f32| {
            let s = PointerSample { x, y, pressure: 1.0, radius: 0.0, tilt: 0.0, orientation: 0.0, ago: 0.0 };
            session.pointer_moves(id, PointerKind::Touch, vec![s]);
        };
        let _ = session.tap_tool(Tool::Pointer);
        let gizmo = session.transform_gizmo().expect("a box round the rigged layer");
        let (a, c) = (gizmo.corners[0], gizmo.corners[2]);
        let from = (a.x + 0.3 * (c.x - a.x), a.y + 0.3 * (c.y - a.y));
        let steps = undo_steps(&session);
        let before = settled("before the drag");
        // the layer dragged: 20 moves a finger's events apart
        finger(1, Phase::Down, from.0, from.1);
        let mut slowest = Duration::ZERO;
        for i in 1..=20 {
            std::thread::sleep(Duration::from_millis(8));
            let t = Instant::now();
            moved(1, from.0 + 4.0 * i as f32, from.1 + 2.0 * i as f32);
            let _ = session.transform_gizmo();
            slowest = slowest.max(t.elapsed());
        }
        finger(1, Phase::Up, from.0 + 80.0, from.1 + 40.0);
        let _ = session.timeline();
        let dragged = settled("after the drag");
        assert_eq!(undo_steps(&session), steps + 1, "the drag is one step");
        // the view moved by two fingers
        finger(2, Phase::Down, 200.0, 200.0);
        finger(3, Phase::Down, 400.0, 200.0);
        for i in 1..=20 {
            std::thread::sleep(Duration::from_millis(8));
            moved(2, 200.0 + 3.0 * i as f32, 200.0 + 2.0 * i as f32);
            moved(3, 400.0 + 3.0 * i as f32, 200.0 + 2.0 * i as f32);
        }
        finger(2, Phase::Up, 260.0, 240.0);
        finger(3, Phase::Up, 460.0, 240.0);
        let _ = session.timeline();
        let viewed = settled("after the view's move");
        // the frames played through, a display frame's tick at a time
        session.play_pause();
        assert!(session.is_playing());
        let mut ticked = 0;
        for _ in 0..36 {
            std::thread::sleep(Duration::from_millis(16));
            ticked += u32::from(session.tick());
        }
        session.play_pause();
        assert!(ticked > 0, "{ticked} frames played");
        let _ = session.timeline();
        let played = settled("after playing");
        println!(
            "Smart Bones handled {} messages over a drag of 20 moves (slowest move {:.1} ms), {} over the \
             view's 40, {} over {ticked} frames played",
            dragged - before,
            slowest.as_secs_f64() * 1000.0,
            viewed - dragged,
            played - viewed
        );
        // the lift's change, and what it keeps as it writes
        assert!(dragged - before <= 3, "{} messages over the drag", dragged - before);
        // (the first finger's press called off as the second lands: a change of its own)
        assert!(viewed - dragged <= 3, "{} messages over the view's moves: they change no layer", viewed - dragged);
        assert!(played - viewed < u64::from(ticked), "{} messages over {ticked} frames played", played - viewed);
        // still baked where the bone turns
        assert!(near(key_at(&session, layer, mesh, "cx,3", at + 10), 45.0));
        plugins.stop_all();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The current frame drawn as playing does, for every frame `1..=frames`: the time each takes on
    /// average the first time round and once the caches are warm, in milliseconds.
    fn playback_ms(session: &crate::Session, frames: u32) -> (f64, f64) {
        let pass = || {
            let started = Instant::now();
            for f in 1..=frames {
                let e = &mut session.shared.state.lock().editor;
                e.go_to_frame(f);
                let _ = e.render_frame();
            }
            started.elapsed().as_secs_f64() * 1000.0 / f64::from(frames)
        };
        let first = pass();
        (first, pass().min(pass()))
    }

    /// Smart Bones' cost while playing: a 1920 × 1080 scene, a drawing 48 frames long with a painted
    /// layer bent by three bones through a 11 × 11 mesh, a path layer of three runs of eight points
    /// and a layer the bones drive; each bone keyed to turn a radian over the 48 frames. Played with
    /// no smart bones, then with all three driving two poses each (mesh points, path points and the
    /// driven layer's position, rotation and opacity), written into keys; and how long writing them
    /// takes once a bone's key changes.
    #[test]
    #[ignore = "a measure: cargo test --release -p tooncraft-core --lib smart_bones_playback -- --ignored --nocapture"]
    fn smart_bones_playback_frame_time_on_a_1080p_scene() {
        use serde_json::json;
        use tooncraft_engine::bones::{Bone, Bones, NONE};
        use tooncraft_engine::effects::mesh::Mesh;
        use tooncraft_engine::effects::{Effect, EffectKind};
        use tooncraft_engine::geom::Vec2;
        use tooncraft_engine::keyframes::FLOAT;
        use tooncraft_engine::vector::path::{PathPoint, Subpath};
        use tooncraft_engine::vector::path_layer::PathArt;
        use tooncraft_engine::vector::{Paint, VectorShape};
        const FRAMES: u32 = 48;
        let dir = crate::plugins::tests::store("smart-bones-time");
        let plugins = Plugins::kept_in(Some(dir.clone()), BUNDLED);
        let session = crate::Session::with_canvas(1920, 1080, 24);
        session.use_plugins(Arc::clone(&plugins));
        assert_eq!(plugins.set_on(SMART_BONES.into(), true), None);
        let started = || {
            plugins.plugins().iter().any(|p| p.id == SMART_BONES && p.adds.iter().any(|a| a.starts_with("listens for")))
        };
        assert!(crate::plugins::tests::wait_for(Duration::from_secs(20), started));
        let host = plugins.host(SMART_BONES).unwrap();
        let mut state = host::HostState::bare(Arc::clone(&host));
        session.add_drawing();
        let mut call = |method: &str, args: serde_json::Value| {
            let r = crate::plugins::api::call(&mut state, method, args).unwrap();
            state.end_step();
            r
        };
        let painted = call("layers.list", json!({}))[0]["id"].as_u64().unwrap();
        let path = call("layers.add", json!({}))["id"].as_u64().unwrap();
        let driven = call("layers.add", json!({}))["id"].as_u64().unwrap();
        let row = call("layers.list", json!({}))[0]["row"].as_u64().unwrap();
        {
            let e = &mut session.shared.state.lock().editor;
            assert!(e.plugin_edit_row(row, |r| {
                r.drawings.iter_mut().for_each(|d| d.length = FRAMES);
                true
            }));
            // painted: 1200 × 800 of colour, and a 200 × 200 square on the driven layer
            let block = |w: usize, h: usize| [40u8, 90, 200, 255].repeat(w * h);
            assert!(e.plugin_write_pixels(painted, 360, 140, 1200, 800, &block(1200, 800)));
            assert!(e.plugin_write_pixels(driven, 860, 440, 200, 200, &block(200, 200)));
            let mut bones = Vec::new();
            for (i, at) in [Vec2::new(360.0, 540.0), Vec2::new(1.0, 0.0), Vec2::new(1.0, 0.0)].into_iter().enumerate() {
                let mut b = Bone::new(&format!("B{}", i + 1), if i == 0 { NONE } else { i as i64 - 1 }, at);
                b.length = 400.0;
                bones.push(b);
            }
            let n = 11;
            let points: Vec<Vec2> =
                (0..n * n).map(|k| Vec2::new(360.0 + 120.0 * (k % n) as f32, 140.0 + 80.0 * (k / n) as f32)).collect();
            let mut indices = Vec::new();
            for r in 0..n - 1 {
                for c in 0..n - 1 {
                    let a = (r * n + c) as u32;
                    indices.extend([a, a + 1, a + n as u32, a + 1, a + n as u32 + 1, a + n as u32]);
                }
            }
            let mut rig = Effect {
                id: 9101,
                name: "Bones".into(),
                visible: true,
                kind: EffectKind::Bones(Bones { bones, ..Bones::default() }),
                keyframes: Keyframes::default(),
            };
            for i in 0..3 {
                let c = rig.keyframes.channel_mut(&format!("brot,{i}"), FLOAT).unwrap();
                c.set(0, KeyValue::Float(0.0), &Default::default());
                c.set(i64::from(FRAMES) - 1, KeyValue::Float(1.0), &Default::default());
            }
            let mesh = Effect {
                id: 9102,
                name: "Mesh".into(),
                visible: true,
                kind: EffectKind::Mesh(Mesh { points, indices, ..Mesh::default() }),
                keyframes: Keyframes::default(),
            };
            assert!(e.plugin_edit_effects(painted, |list| {
                list.extend([rig, mesh]);
                true
            }));
            let run = |y: f32| Subpath {
                points: (0..8).map(|k| PathPoint::corner(400.0 + 150.0 * k as f32, y)).collect(),
                closed: false,
            };
            let shape = VectorShape {
                subpaths: vec![run(200.0), run(500.0), run(800.0)],
                stroke: Paint::Colour(tooncraft_engine::colour::Rgba::BLACK),
                stroke_width: 6.0,
                ..VectorShape::default()
            };
            assert!(e.plugin_edit_layer(path, |l| {
                l.path = Some(PathArt { shape, ..PathArt::default() });
                l.redraw();
                true
            }));
        }
        let before = playback_ms(&session, FRAMES);
        // three smart bones, two poses each, driving all three kinds of thing
        let id = |v: u64| json!({ "$id": v });
        let pose = |name: &str, turn: f32, by: f32| {
            json!({ "name": name, "turn": turn, "ease": "linear",
                "meshes": [{ "layer": id(painted), "effect": id(9102),
                    "points": (0..121).step_by(3).map(|k| json!([k, by, -by])).collect::<Vec<_>>() }],
                "paths": [{ "layer": id(path), "points": (0..8).map(|p| json!([1, p, [0.0, by, 0.0, 0.0, 0.0, 0.0]])).collect::<Vec<_>>() }],
                "layers": [{ "layer": id(driven), "by": { "x": by, "rot": by / 100.0, "op": -by / 100.0 } }] })
        };
        let smart: Vec<serde_json::Value> = (0..3)
            .map(|i| {
                json!({ "layer": id(painted), "effect": id(9101), "bone": i, "name": format!("B{}", i + 1), "on": true,
                    "poses": [pose("Up", 0.5, 10.0), pose("Raised", 1.0, 25.0)],
                    "drives": [{ "layer": id(driven), "name": "Driven" }] })
            })
            .collect();
        assert!(session.shared.state.lock().editor.set_plugin_data(SMART_BONES, "bones", Some(json!(smart))));
        let written =
            || smart_kept(&session, "baked").is_some_and(|b| b["layers"].as_array().is_some_and(|l| l.len() == 2));
        let t = Instant::now();
        session.timeline();
        assert!(crate::plugins::tests::wait_for(Duration::from_secs(60), written));
        let first = t.elapsed();
        let after = playback_ms(&session, FRAMES);
        // a bone's key changed: written again
        let print = smart_kept(&session, "baked").unwrap()["print"].clone();
        person_keys(&session, painted, 9101, "brot,1", 20, 0.25);
        let t = Instant::now();
        let again = || smart_kept(&session, "baked").is_some_and(|b| b["print"] != print);
        assert!(crate::plugins::tests::wait_for(Duration::from_secs(60), again));
        let rewrite = t.elapsed();
        let keyed = |layer: u64| session.shared.state.lock().editor.plugin_keys(layer).unwrap().keys.channels.len();
        println!(
            "smart bones, 1920 x 1080, {FRAMES} frames: a frame {:.3} ms the first time round, then {:.1} µs, without; \
             {:.3} ms, then {:.1} µs, with 3 smart bones; written in {:.0} ms, again after a key in {:.0} ms; \
             path channels {}, driven channels {}",
            before.0,
            before.1 * 1000.0,
            after.0,
            after.1 * 1000.0,
            first.as_secs_f64() * 1000.0,
            rewrite.as_secs_f64() * 1000.0,
            keyed(path),
            keyed(driven),
        );
        // keyed only: playing them costs about what the bones and mesh cost already
        assert!(after.0 < before.0 * 1.5 + 2.0 && after.1 < before.1 * 1.5 + 2.0, "{before:?} {after:?}");
        plugins.stop_all();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Timed in a process of its own: the host makes one module at a time for the whole process,
    /// so other tests' modules queued in front of these would be counted as their start.
    #[test]
    fn a_bundled_plugin_starts_in_milliseconds() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "plugins::bundled::tests::bundled_plugins_started_alone",
                "--exact",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        println!("{said}");
        assert!(out.status.success(), "{said}{}", String::from_utf8_lossy(&out.stderr));
        assert!(said.contains("1 passed"), "{said}");
    }

    #[test]
    #[ignore = "run by a_bundled_plugin_starts_in_milliseconds"]
    fn bundled_plugins_started_alone() {
        for (name, bytes) in BUNDLED {
            let package = read_package(bytes).unwrap();
            let engine = craft_plugin_host::runtime::preferred();
            let most_first = if engine == craft_plugin_host::runtime::EngineKind::Compiler { 5000.0 } else { 1000.0 };
            // one that opens a door as it starts needs the app's list around it: started there,
            // until its door is open (the copy behind it started too)
            if crate::plugins::card::read(&package.text).is_some_and(|c| !c.engines.is_empty()) {
                let dir = crate::plugins::tests::store(&format!("bundled-start-{name}"));
                let plugins = Plugins::kept_in(Some(dir.clone()), &[(name, bytes)]);
                let id = package.manifest.id.clone();
                let start = || {
                    let started = Instant::now();
                    assert_eq!(plugins.set_on(id.clone(), true), None, "{name}");
                    let open = crate::plugins::tests::wait_for(Duration::from_secs(30), || {
                        !plugins.engines.engines().is_empty()
                    });
                    assert!(open, "{name}'s door");
                    let took = started.elapsed().as_secs_f64() * 1000.0;
                    let host = plugins.host(&id).unwrap();
                    assert_eq!(plugins.set_on(id.clone(), false), None);
                    assert!(crate::plugins::tests::wait_for(Duration::from_secs(10), || host.has_ended()));
                    took
                };
                let (first, again) = (start(), start());
                println!("{name}: started on the {engine:?}, its door open, in {first:.1} ms, again in {again:.1} ms");
                // (two modules readied: its own and the copy behind its door, the tests' load around)
                assert!(first < most_first * 2.0, "{name} took {first} ms to start");
                assert!(again < 3000.0, "{name} took {again} ms to start again");
                plugins.stop_all();
                let _ = std::fs::remove_dir_all(&dir);
                continue;
            }
            let code = &package.files.iter().find(|(p, _)| p == "plugin.wasm").unwrap().1;
            let shared = host::HostShared::new(
                package.manifest.id.clone(),
                package.manifest.name.clone(),
                package.manifest.version.clone(),
                None,
                std::sync::Weak::new(),
                crate::plugins::artwork::ToonApp::new(std::sync::Weak::new()).side(),
            );
            // the first start compiles it (the compiler, where it runs; the interpreter only readies
            // it); a second finds it compiled, as a restart does from the cache beside the plugins
            let start = || {
                let started = Instant::now();
                let running = host::Running::start(code, Arc::clone(&shared));
                assert!(running.is_ok(), "{name}");
                started.elapsed().as_secs_f64() * 1000.0
            };
            let (first, again) = (start(), start());
            println!(
                "{name}: {} KB module on the {engine:?}: checked, readied and started in {first:.1} ms, again in {again:.1} ms",
                code.len() / 1024
            );
            assert!(first < most_first, "{name} took {first} ms to start");
            assert!(again < 1000.0, "{name} took {again} ms to start again");
        }
    }
}
