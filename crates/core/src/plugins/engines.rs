//! Brush engines of plugins' own, behind the `brush_engine` door (`docs/plugins.md`, Brush
//! engines): a version 2 plugin that opens the door and whose manifest lists `brush_engines` reads
//! brush files itself and draws the brushes it makes of them its own way. What every app shares
//! (the records, looks, dabs and calls) is the plugin host's (`craft_plugin_host::brushes`); this is
//! ToonCraft's side, and holds nothing of any one plugin's:
//!
//! - **Import.** A brush file whose ending an engine on accepts goes to it as the app imports it
//!   (on a copy of its code with an import's limits). Each brush it makes joins the brush of its
//!   name the app read of the file, or comes in on a new brush: the brush keeps the engine's key and
//!   a digest of its data in its file (`extra`, [`BRUSH_KEY`]), the data itself beside the library
//!   (`engine-data/<digest>`), so the library's own file stays small. With the plugin off or gone
//!   the brush draws as the app read it. What the engine says of the file beside them (a picture a
//!   brush names that the file doesn't hold) is handed back for the interface to tell.
//! - **Look.** How a brush looks (its tips, how its stamps build up, its blend mode, whether it
//!   erases, its texture, its second stroke) is asked once per brush data and kept: in memory, and
//!   on the disk with the plugin (`<plugins>/<id>/looks/`, gone when the plugin is imported again).
//!   It is fitted onto ToonCraft's own painting: the tips as shape pictures (one picked per stamp),
//!   the texture as a grain read where each stamp lands, the second stroke as the dual brush. One
//!   not had yet is made in the background; meanwhile the brush draws as the app read it.
//! - **Strokes.** A stroke's samples go to the engine as the brush's smoothing settles them, on the
//!   interface's thread through the copy of the plugin's code its doors go through, and the dabs it
//!   answers are laid by the app's own stamp engine, so the sliders, the colour, the tools, undo and
//!   every layer work as with any brush.
//! - **Compiling.** Nothing of a plugin's code is ever compiled on the thread calling in. The copy
//!   behind its doors is compiled on the plugin compiler's thread (from the moment the plugin is
//!   turned on, [`warm`]) while the plugin's own thread waits for it; until its doors are open its
//!   brushes draw as the app read them. A copy for one piece of work (an import, a look) runs on the
//!   interpreter, which answers the same, if the code isn't compiled yet ([`engine_now`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use craft_plugin_host::brushes::{self as door, BrushCalls, Build, Engine, Look, TipKind, flag};
use craft_plugin_host::doors::{self, DoorCopy, DoorData, Limits, OpenDoors, Owner};
use craft_plugin_host::records::{Record, fields};
use craft_plugin_host::runtime::{self, Config, EngineKind, Module};
use craft_plugin_host::stop::Stop;
use serde_json::{Value, json};
use tooncraft_engine::brush::textures::{self, BrushTexture, TextureKind};
use tooncraft_engine::brush::{BlendMode, BrushSettings, Dab, GrainMode, Outside, OutsideEngine, Sample};
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::paint::BuildUp;

use super::{Plugins, words};
use crate::editor::outside::{EngineStart, EngineStroke, StrokeEngines};

/// The doors ToonCraft answers: those its features have.
pub(crate) const ANSWERED: &[&str] = &["brush_engine"];

/// What a brush an engine made keeps in its file: `{"key": "<plugin id>.<engine key>", "data":
/// "<SHA-256 of its data>", "bytes": <its length>}`.
pub(crate) const BRUSH_KEY: &str = "engine";

/// Where the engines' data for the library's brushes is kept, in the library's folder.
const DATA_FOLDER: &str = "engine-data";
/// Where a plugin's looks are kept, in its folder (an import of it lets them go).
const LOOKS_FOLDER: &str = "looks";

/// What the copy behind a plugin's doors may have, and the copy an import or a look is made on.
const DRAWING_LIMITS: Limits =
    Limits { memory: 512 << 20, table: 10_000, start_fuel: 1_000_000, control_fuel: 100_000 };
const MAKING_LIMITS: Limits =
    Limits { memory: 2048 << 20, table: 10_000, start_fuel: 1_000_000, control_fuel: 100_000 };

/// The field of an import's answer that says something of the file to the person (text, for the app
/// to put in its words: [`words::plain`]), and the most of them and characters of each told.
const SAID: u16 = 2;
const MOST_SAYINGS: usize = 4;
const MOST_SAID: usize = 800;
/// What follows them when the engine has a studio.
const TO_THE_STUDIO: &str = "To open a brush's studio, pick the brush, then Edit Brush.";

/// The field of a stroke's start telling how many of the screen's points a pixel of the layer spans
/// (f32), so an engine whose strokes go by speed counts the hand's on the screen.
const BEGIN_SEEN_AT: u16 = 13;

/// The most looks held in memory at once (the least lately used goes).
const LOOKS_HELD: usize = 32;

/// Whose copy a copy of a plugin's code is, and where its package is kept: a copy reads its own
/// package's assets (`assets.read`: the pictures its brushes draw with) and nothing else of the app's.
struct Packaged {
    owner: Owner,
    store: Option<PathBuf>,
    version: String,
}

impl craft_plugin_host::utilities::UtilityData for Packaged {
    fn answer(&mut self) -> &mut Vec<u8> {
        self.owner.answer()
    }
}

impl DoorData for Packaged {
    fn owner(&self) -> &str {
        &self.owner.id
    }

    fn asset(&self, path: &str) -> Option<Vec<u8>> {
        super::package::read_asset(self.store.as_deref()?, &self.owner.id, &self.version, path)
    }
}

/// The copy of a plugin's code its doors go through, its brush engine's calls if it is one, and
/// the brushes it has read (by the app's id for each).
pub(crate) struct Copy {
    copy: DoorCopy<Packaged>,
    calls: Option<BrushCalls>,
    loaded: Vec<u64>,
}

/// A plugin whose doors are open: its engines (keys `<id>.<key>`), its code and its settings as
/// its copies are told them.
#[derive(Clone)]
struct Opened {
    id: String,
    version: String,
    engines: Vec<Engine>,
    code: Arc<[u8]>,
    controls: Vec<f32>,
}

/// A brush's binding to its engine, as its file keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Binding {
    /// `<plugin id>.<engine key>`.
    pub key: String,
    /// The SHA-256 of its data, as hex.
    pub data: String,
}

impl Binding {
    /// The binding `brush` keeps, if an engine made it.
    pub(crate) fn of(brush: &BrushSettings) -> Option<Binding> {
        let v = brush.extra.get(BRUSH_KEY)?;
        let key = v.get("key")?.as_str()?.to_owned();
        let data = v.get("data")?.as_str()?.to_owned();
        (data.len() == 64 && data.bytes().all(|b| b.is_ascii_hexdigit())).then_some(Binding { key, data })
    }

    /// As a brush's file keeps it.
    pub(crate) fn to_json(&self, bytes: usize) -> Value {
        json!({ "key": self.key, "data": self.data, "bytes": bytes })
    }

    /// The plugin whose engine it is.
    pub(crate) fn plugin(&self) -> &str {
        self.key.rsplit_once('.').map_or("", |(id, _)| id)
    }

    /// The app's id for the brush, as the engine is handed it: the digest's first eight bytes.
    fn id(&self) -> u64 {
        u64::from_str_radix(self.data.get(..16).unwrap_or("0"), 16).unwrap_or(0)
    }
}

/// A look as ToonCraft paints it.
pub(crate) struct Fitted {
    pub(crate) look: Look,
    tips: &'static [&'static BrushTexture],
    second_tips: &'static [&'static BrushTexture],
    /// Each picture tip's colour (its pixels' mean, as far as they are opaque): a stamp of it lays
    /// that colour unless it has its own.
    tip_colours: Vec<Option<Rgba>>,
    /// The texture as a grain, how big each of its pixels is on the canvas, and its blend.
    grain: Option<(&'static BrushTexture, f32, BlendMode)>,
}

enum LookState {
    /// Being made in the background.
    Making,
    Ready(Arc<Fitted>),
    /// Its engine refused the data, or its look doesn't hold up.
    Refused,
}

/// The brush engines of the plugins running, as ToonCraft has them.
pub(crate) struct EngineDoors {
    open: OpenDoors<Copy>,
    opened: Mutex<Vec<Opened>>,
    /// Looks by engine key and data digest, the latest used last.
    looks: Mutex<Vec<((String, String), LookState)>>,
    /// The engines' data by digest, as read or kept this run.
    data: Mutex<HashMap<String, Arc<[u8]>>>,
    /// The library's folder, once the app keeps one.
    library: Mutex<Option<PathBuf>>,
    store: Option<PathBuf>,
    plugins: Weak<Plugins>,
    me: Weak<EngineDoors>,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The SHA-256 of `bytes`, as hex.
fn digest(bytes: &[u8]) -> String {
    super::package::sha256(bytes)
}

/// The digest a brush keeps of its engine's data `data`.
pub(crate) fn data_digest(data: &[u8]) -> String {
    digest(data)
}

/// Plugin code `code`'s copy for its doors compiled on the plugin compiler's thread from now (the
/// plugin turned on, its card listing brush engines), while its own thread readies its module: its
/// doors open as soon as it asks.
pub(crate) fn warm(code: &[u8]) {
    runtime::warm(&doors::engine(), Arc::from(code), || {});
}

/// `code` compiled for the copies behind a plugin's doors, waiting on this thread (the plugin's own,
/// never the interface's) while it is compiled on the plugin compiler's thread, with any earlier ask
/// for it ([`warm`]) compiled once: how long it waited.
fn compiled_for_doors(code: &Arc<[u8]>) -> std::time::Duration {
    let engine = doors::engine();
    let started = std::time::Instant::now();
    if !Module::ready(&engine, code) {
        let (told, told_here) = std::sync::mpsc::channel();
        if runtime::warm(&engine, Arc::clone(code), move || {
            let _ = told.send(());
        }) {
            let _ = told_here.recv();
        }
    }
    started.elapsed()
}

/// The engine a copy of `code` for one piece of work (an import, a look) starts on here, nothing
/// compiled on this thread: the doors' compiler once the code is compiled for it (or where it isn't
/// built in), else the interpreter, which gives the same answers, the code compiled aside for the
/// copies after.
pub(crate) fn engine_now(code: &Arc<[u8]>) -> runtime::Engine {
    let engine = doors::engine();
    if Module::ready(&engine, code) {
        return engine;
    }
    runtime::warm(&engine, Arc::clone(code), || {});
    runtime::Engine::new(
        Config::default()
            .consume_fuel(true)
            .set_max_recursion_depth(doors::MOST_CALLS_DEEP)
            .engine(EngineKind::Interpreter),
    )
}

/// What the engines on made of a brush file: each brush with its engine's key, and what they say of
/// the file to the person.
#[derive(Debug, Default)]
pub(crate) struct Imported {
    pub(crate) made: Vec<(String, door::Made)>,
    pub(crate) said: Vec<String>,
}

/// What the record an engine answered an import with says to tell the person, in the app's words.
fn read_said(record: &[u8]) -> Vec<String> {
    fields(record)
        .filter(|(f, _)| *f == SAID)
        .filter_map(|(_, value)| std::str::from_utf8(value).ok())
        .map(|said| words::plain(said).trim().chars().take(MOST_SAID).collect::<String>())
        .filter(|said| !said.is_empty())
        .take(MOST_SAYINGS)
        .collect()
}

/// The engines plugin `id`'s card lists (checked as its manifest was read), keys made
/// `<id>.<key>`, their studios `<id>.<action>`.
pub(crate) fn engines_of(card: &super::card::Card, id: &str) -> Vec<Engine> {
    card.engines
        .iter()
        .map(|e| Engine {
            key: format!("{id}.{}", e.key),
            label: e.label.clone(),
            accepts: e.accepts.clone(),
            studio: e.studio.as_ref().map(|s| format!("{id}.{s}")),
        })
        .collect()
}

impl EngineDoors {
    pub(crate) fn new(store: Option<PathBuf>, plugins: Weak<Plugins>) -> Arc<EngineDoors> {
        Arc::new_cyclic(|me| EngineDoors {
            open: OpenDoors::default(),
            opened: Mutex::new(Vec::new()),
            looks: Mutex::new(Vec::new()),
            data: Mutex::new(HashMap::new()),
            library: Mutex::new(None),
            store,
            plugins,
            me: me.clone(),
        })
    }

    /// The library is kept in `dir`: the engines' data is kept and read beside it.
    pub(crate) fn set_library(&self, dir: Option<PathBuf>) {
        *locked(&self.library) = dir;
    }

    /// Plugin `id`'s doors, at `version`, are `doors` now (none: closed), its code `code`, told
    /// `controls` by their place, its manifest's `engines`. Why not, if they can't be.
    pub(crate) fn open(
        &self,
        id: &str,
        version: &str,
        doors: Vec<&'static str>,
        code: &[u8],
        controls: Vec<f32>,
        engines: Vec<Engine>,
    ) -> Result<(), String> {
        if doors.is_empty() {
            self.close(id);
            return Ok(());
        }
        // (on the plugin's own thread: its brushes draw as the app read them meanwhile)
        let code: Arc<[u8]> = Arc::from(code);
        let waited = compiled_for_doors(&code);
        let copy = DoorCopy::start(&code, self.packaged(id, version), DRAWING_LIMITS, &controls)
            .map_err(|stop| format!("its doors couldn't start: {}", stop.text()))?;
        log::info!(
            "plugin {id}: its doors' copy ready, {} ms of it waiting on its code compiled aside",
            waited.as_millis()
        );
        let mut copy = Copy { copy, calls: None, loaded: Vec::new() };
        if doors.contains(&"brush_engine") {
            copy.calls = BrushCalls::of(&mut copy.copy);
            if copy.calls.is_none() {
                return Err("its code doesn't answer the brush engine door: see the exports it calls".to_owned());
            }
        }
        let engines = if doors.contains(&"brush_engine") { engines } else { Vec::new() };
        self.open.open(id, doors, copy);
        let mut opened = locked(&self.opened);
        opened.retain(|o| o.id != id);
        opened.push(Opened { id: id.to_owned(), version: version.to_owned(), engines, code, controls });
        opened.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(())
    }

    /// Plugin `id`'s doors closed (it stopped, was turned off or removed).
    pub(crate) fn close(&self, id: &str) {
        self.open.close(id);
        locked(&self.opened).retain(|o| o.id != id);
        let prefix = format!("{id}.");
        locked(&self.looks).retain(|((key, _), _)| !key.starts_with(&prefix));
    }

    /// The doors plugin `id` has open.
    pub(crate) fn doors_of(&self, id: &str) -> Vec<&'static str> {
        self.open.of(id)
    }

    /// Setting `index` of plugin `id` is `value` now: its copy told, and copies made from now.
    pub(crate) fn tell(&self, id: &str, index: usize, value: f32) {
        if let Some(o) = locked(&self.opened).iter_mut().find(|o| o.id == id) {
            // (a setting it gave after its doors opened: kept from now as well)
            if o.controls.len() <= index {
                o.controls.resize(index + 1, 0.0);
            }
            if let Some(slot) = o.controls.get_mut(index) {
                *slot = value;
            }
        }
        if let Some((_, copy)) = self.open.all("brush_engine").into_iter().find(|(i, _)| i == id) {
            let told = locked(&copy).copy.tell(index, value);
            if let Err(stop) = told {
                self.stopped(id, stop);
            }
        }
    }

    /// The engines of the plugins with the door open, by plugin.
    pub(crate) fn engines(&self) -> Vec<(String, Vec<Engine>)> {
        locked(&self.opened)
            .iter()
            .filter(|o| !o.engines.is_empty())
            .map(|o| (o.id.clone(), o.engines.clone()))
            .collect()
    }

    /// Engine `key`, its place among its plugin's, and its plugin.
    fn engine(&self, key: &str) -> Option<(Opened, usize)> {
        let opened = locked(&self.opened);
        opened.iter().find_map(|o| o.engines.iter().position(|e| e.key == key).map(|at| (o.clone(), at)))
    }

    /// The studio (an action's key) of engine `key`, if its plugin is on and has one.
    pub(crate) fn studio_of(&self, key: &str) -> Option<String> {
        let (o, at) = self.engine(key)?;
        o.engines.get(at)?.studio.clone()
    }

    /// The copy plugin `id`'s doors go through.
    fn copy_of(&self, id: &str) -> Option<Arc<Mutex<Copy>>> {
        self.open.all("brush_engine").into_iter().find(|(i, _)| i == id).map(|(_, c)| c)
    }

    /// Plugin `id`'s copy stopped (it trapped, ran over, answered nonsense): the plugin is turned off
    /// and its card says why.
    fn stopped(&self, id: &str, stop: Stop) {
        log::warn!("a plugin's brush engine stopped: {id}: {stop:?}");
        self.close(id);
        if let Some(plugins) = self.plugins.upgrade() {
            plugins.door_stopped(id, stop);
        }
    }

    // ---- the engines' data

    /// `data` kept (beside the library, and for this run): its digest.
    pub(crate) fn keep_data(&self, data: &[u8]) -> String {
        let sha = digest(data);
        if let Some(dir) = locked(&self.library).clone() {
            let path = dir.join(DATA_FOLDER).join(&sha);
            if !path.is_file()
                && let Err(e) = super::package::write_whole(&path, data)
            {
                log::warn!("a brush engine's data couldn't be kept: {e}");
            }
        }
        locked(&self.data).insert(sha.clone(), Arc::from(data));
        sha
    }

    /// The data of digest `sha`, if it is kept (and is what its digest says).
    pub(crate) fn data_of(&self, sha: &str) -> Option<Arc<[u8]>> {
        if let Some(data) = locked(&self.data).get(sha) {
            return Some(Arc::clone(data));
        }
        let dir = locked(&self.library).clone()?;
        let bytes = std::fs::read(dir.join(DATA_FOLDER).join(sha)).ok()?;
        if digest(&bytes) != sha {
            return None;
        }
        let data: Arc<[u8]> = Arc::from(bytes);
        locked(&self.data).insert(sha.to_owned(), Arc::clone(&data));
        Some(data)
    }

    /// The data no brush of `library` names any more let go of, beside the library in `dir`.
    pub(crate) fn forget_unused(&self, dir: &Path, library: &crate::brushes::BrushLibrary) {
        let used: std::collections::HashSet<String> =
            library.collections.iter().flat_map(|c| &c.brushes).filter_map(Binding::of).map(|b| b.data).collect();
        let Ok(entries) = std::fs::read_dir(dir.join(DATA_FOLDER)) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.len() == 64 && !used.contains(&name) {
                let _ = std::fs::remove_file(entry.path());
                locked(&self.data).remove(&name);
            }
        }
    }

    /// What a copy of plugin `id`'s code at `version` reaches its package with.
    fn packaged(&self, id: &str, version: &str) -> Packaged {
        Packaged { owner: Owner::new(id), store: self.store.clone(), version: version.to_owned() }
    }

    /// A copy of `o`'s code for one piece of work, on [`engine_now`]'s engine.
    fn copy_now(&self, o: &Opened) -> Result<DoorCopy<Packaged>, Stop> {
        let engine = engine_now(&o.code);
        DoorCopy::start_on(&engine, &o.code, self.packaged(&o.id, &o.version), MAKING_LIMITS, &o.controls)
    }

    // ---- importing

    /// The brushes the engines on make of a brush file named `name` holding `bytes`: each with its
    /// engine's key, its looks made as they come, and what they say of the file. Empty if no engine
    /// on reads it.
    pub(crate) fn import(&self, name: &str, bytes: &[u8]) -> Imported {
        let readers: Vec<(Opened, usize)> = {
            let opened = locked(&self.opened);
            opened
                .iter()
                .flat_map(|o| door::engines_for(&o.engines, name).map(|(at, _)| (o.clone(), at)).collect::<Vec<_>>())
                .collect()
        };
        let mut out = Imported::default();
        for (o, at) in readers {
            let Some(engine) = o.engines.get(at).cloned() else { continue };
            let started = std::time::Instant::now();
            let made = (|| {
                // (on the thread importing: the interpreter's if the code isn't compiled yet)
                let mut copy = self.copy_now(&o)?;
                let calls = BrushCalls::of(&mut copy).ok_or(Stop::Damaged)?;
                let record = door::file_record(name, bytes);
                let answer = calls.import(&mut copy, at, &record, (door::IMPORT_FUEL, door::MOST_IMPORT_TIME))?;
                let made = door::read_made(&answer);
                // each brush's look made on the same copy, while it is here
                for m in &made {
                    let sha = self.keep_data(&m.data);
                    let binding = Binding { key: engine.key.clone(), data: sha };
                    let look = calls.load(&mut copy, at, &door::load_record(binding.id(), &m.data, false))?;
                    self.take_look(&o.id, &binding, look.as_deref());
                }
                Ok::<_, Stop>((made, read_said(&answer)))
            })();
            match made {
                Ok((made, said)) => {
                    log::info!(
                        "{} brushes made of a brush file by {} in {} ms",
                        made.len(),
                        engine.key,
                        started.elapsed().as_millis()
                    );
                    // (where a brush's studio is, for what it says to do there)
                    let studio = engine.studio.is_some() && !said.is_empty() && !made.is_empty();
                    out.made.extend(made.into_iter().map(|m| (engine.key.clone(), m)));
                    out.said.extend(said);
                    out.said.extend(studio.then(|| TO_THE_STUDIO.to_owned()));
                }
                Err(Stop::Cancelled) => {}
                Err(stop) => self.stopped(&o.id, stop),
            }
        }
        out
    }

    // ---- looks

    /// The look answered for `binding` (`answer`; none: refused) kept, on the disk with plugin `id`
    /// and in memory, fitted.
    fn take_look(&self, id: &str, binding: &Binding, answer: Option<&[u8]>) {
        let fitted = answer.and_then(|bytes| {
            if let Some(store) = &self.store {
                let path = store.join(id).join(LOOKS_FOLDER).join(&binding.data);
                if let Err(e) = super::package::write_whole(&path, bytes) {
                    log::warn!("a brush's look couldn't be kept: {e}");
                }
            }
            fit(door::read_look(bytes)?, &binding.data)
        });
        let state = match fitted {
            Some(f) => LookState::Ready(Arc::new(f)),
            None => LookState::Refused,
        };
        self.put_look(binding, state);
    }

    fn put_look(&self, binding: &Binding, state: LookState) {
        let mut looks = locked(&self.looks);
        let key = (binding.key.clone(), binding.data.clone());
        looks.retain(|(k, _)| *k != key);
        looks.push((key, state));
        let over = looks.len().saturating_sub(LOOKS_HELD);
        looks.drain(..over);
    }

    /// The look of `binding`, if it is had: from memory, else from the disk (fitted now); else it is
    /// made in the background and none is answered meanwhile.
    pub(crate) fn look(&self, binding: &Binding) -> Option<Arc<Fitted>> {
        {
            let mut looks = locked(&self.looks);
            let key = (binding.key.clone(), binding.data.clone());
            if let Some(at) = looks.iter().position(|(k, _)| *k == key) {
                // the latest used last
                let item = looks.remove(at);
                let answer = match &item.1 {
                    LookState::Ready(f) => Some(Arc::clone(f)),
                    LookState::Making | LookState::Refused => None,
                };
                looks.push(item);
                return answer;
            }
        }
        let (opened, at) = self.engine(&binding.key)?;
        // kept on the disk from before
        if let Some(store) = &self.store {
            let path = store.join(&opened.id).join(LOOKS_FOLDER).join(&binding.data);
            if let Some(bytes) = super::package::read_capped(&path, door::MOST_LOOK) {
                let fitted = door::read_look(&bytes).and_then(|look| fit(look, &binding.data));
                if let Some(f) = fitted {
                    let f = Arc::new(f);
                    self.put_look(binding, LookState::Ready(Arc::clone(&f)));
                    return Some(f);
                }
            }
        }
        // made in the background, on a copy of its own
        self.put_look(binding, LookState::Making);
        let data = self.data_of(&binding.data);
        let me = self.me.clone();
        let binding = binding.clone();
        let spawned = std::thread::Builder::new().name("brush look".into()).stack_size(8 << 20).spawn(move || {
            let Some(me) = me.upgrade() else { return };
            let Some(data) = data else {
                me.put_look(&binding, LookState::Refused);
                return;
            };
            let made = (|| {
                let mut copy = me.copy_now(&opened)?;
                let calls = BrushCalls::of(&mut copy).ok_or(Stop::Damaged)?;
                calls.load(&mut copy, at, &door::load_record(binding.id(), &data, false))
            })();
            match made {
                Ok(look) => me.take_look(&opened.id, &binding, look.as_deref()),
                Err(stop) => {
                    me.put_look(&binding, LookState::Refused);
                    me.stopped(&opened.id, stop);
                }
            }
            if let Some(plugins) = me.plugins.upgrade() {
                plugins.wake();
            }
        });
        if spawned.is_err() {
            log::warn!("a brush's look couldn't be made: no thread");
        }
        None
    }

    /// Whether `binding`'s look is had or refused (not being made).
    #[cfg(test)]
    pub(crate) fn look_settled(&self, binding: &Binding) -> bool {
        let looks = locked(&self.looks);
        looks.iter().any(|((k, d), s)| *k == binding.key && *d == binding.data && !matches!(s, LookState::Making))
    }

    /// The look of the data `data` for engine `key` made now (on the plugin's thread: a studio
    /// changed the brush), kept.
    pub(crate) fn make_look_now(&self, key: &str, data: &[u8]) {
        let Some((opened, at)) = self.engine(key) else { return };
        let binding = Binding { key: key.to_owned(), data: digest(data) };
        let made = (|| {
            let mut copy = self.copy_now(&opened)?;
            let calls = BrushCalls::of(&mut copy).ok_or(Stop::Damaged)?;
            calls.load(&mut copy, at, &door::load_record(binding.id(), data, false))
        })();
        match made {
            Ok(look) => self.take_look(&opened.id, &binding, look.as_deref()),
            Err(stop) => self.stopped(&opened.id, stop),
        }
    }

    // ---- strokes

    /// A stroke of the brush `binding` names, starting as `start` says, on its plugin's copy: its
    /// number there; none if its engine refuses it or stopped.
    fn begin(&self, binding: &Binding, at: usize, start: &EngineStart) -> Option<(Arc<Mutex<Copy>>, i32)> {
        let id = binding.plugin().to_owned();
        let copy = self.copy_of(&id)?;
        let mut held = locked(&copy);
        let Copy { copy: code, calls, loaded } = &mut *held;
        let calls = calls.as_ref()?;
        let mut begin = door::Begin {
            brush: binding.id(),
            colour: [start.colour.r, start.colour.g, start.colour.b],
            secondary: [start.secondary.r, start.secondary.g, start.secondary.b],
            diameter: start.size,
            start_diameter: start.start_size,
            opacity: start.strength,
            tool: start.tool,
            pointer: start.pointer,
            seed: start.seed,
            turn: start.turn,
            canvas: start.canvas,
            under: None,
        }
        .record();
        if let Some(seen_at) = start.seen_at.filter(|v| v.is_finite() && *v > 0.0) {
            let mut seen = Record::default();
            seen.floats(BEGIN_SEEN_AT, &[seen_at]);
            begin.extend(seen.bytes());
        }
        let load = |code: &mut DoorCopy<Packaged>, loaded: &mut Vec<u64>| -> Result<bool, Stop> {
            let Some(data) = self.data_of(&binding.data) else { return Ok(false) };
            let read = calls.load(code, at, &door::load_record(binding.id(), &data, true))?.is_some();
            if read {
                loaded.retain(|b| *b != binding.id());
                loaded.push(binding.id());
                let over = loaded.len().saturating_sub(64);
                loaded.drain(..over);
            }
            Ok(read)
        };
        let at = std::time::Instant::now();
        let begun = (|| {
            if !loaded.contains(&binding.id()) && !load(code, loaded)? {
                return Ok(None);
            }
            match calls.begin(code, &begin)? {
                Some(number) => Ok(Some(number)),
                // it let go of the brush: read again, once
                None => {
                    if !load(code, loaded)? {
                        return Ok(None);
                    }
                    calls.begin(code, &begin)
                }
            }
        })();
        drop(held);
        crate::applog::frame_costs::plugin_call(&id, || "brush engine: a stroke begun".into(), at, at.elapsed());
        match begun {
            Ok(Some(number)) => Some((copy, number)),
            Ok(None) => None,
            Err(stop) => {
                self.stopped(&id, stop);
                None
            }
        }
    }
}

impl StrokeEngines for EngineDoors {
    fn stroke(&self, brush: &BrushSettings, start: &EngineStart) -> Option<EngineStroke> {
        let binding = Binding::of(brush)?;
        let (_, at) = self.engine(&binding.key)?;
        let fitted = self.look(&binding)?;
        let (copy, number) = self.begin(&binding, at, start)?;
        let look = &fitted.look;
        let drawn = drawn_brush(brush, &fitted);
        let run = Run {
            doors: self.me.clone(),
            plugin: binding.plugin().to_owned(),
            copy,
            number: Some(number),
            fitted: Arc::clone(&fitted),
            smudges: look.smudges,
            first: None,
        };
        Some(EngineStroke {
            brush: drawn,
            tips: fitted.tips,
            second_tips: fitted.second_tips,
            build: build_of(look.build),
            second_build: look.second.as_ref().map_or(BuildUp::Capped, |s| build_of(s.build)),
            smudges: look.smudges,
            erases: look.erases,
            engine: Outside(Arc::new(Mutex::new(run))),
        })
    }
}

/// A stroke an engine is laying.
struct Run {
    doors: Weak<EngineDoors>,
    plugin: String,
    copy: Arc<Mutex<Copy>>,
    /// Its number on the copy; none once it ended or its engine stopped.
    number: Option<i32>,
    fitted: Arc<Fitted>,
    smudges: bool,
    /// Its first sample's time (seconds).
    first: Option<f64>,
}

impl Run {
    fn stopped(&mut self, stop: Stop) {
        self.number = None;
        if let Some(doors) = self.doors.upgrade() {
            doors.stopped(&self.plugin, stop);
        }
    }

    fn dabs(&self, dabs: Vec<door::Dab>) -> Vec<Dab> {
        dabs.iter().filter_map(|d| dab_of(d, &self.fitted, self.smudges)).collect()
    }
}

impl OutsideEngine for Run {
    fn add(&mut self, samples: &[Sample]) -> Vec<Dab> {
        let mut out = Vec::new();
        for some in samples.chunks(door::SAMPLES_A_CALL) {
            let Some(number) = self.number else { break };
            let first = *self.first.get_or_insert(some.first().and_then(|s| s.time).unwrap_or(0.0));
            let handed: Vec<door::Sample> = some
                .iter()
                .map(|s| door::Sample {
                    x: s.x,
                    y: s.y,
                    pressure: s.pressure,
                    tilt: s.tilt * std::f32::consts::FRAC_PI_2,
                    azimuth: if s.orientation.is_finite() && s.orientation.abs() < 100.0 { s.orientation } else { 0.0 },
                    roll: s.roll,
                    time_ms: s.time.map_or(0.0, |t| ((t - first) * 1000.0).max(0.0)),
                })
                .collect();
            let at = std::time::Instant::now();
            let answer = {
                let mut held = locked(&self.copy);
                let Copy { copy, calls, .. } = &mut *held;
                match calls.as_ref() {
                    Some(calls) => calls.add(copy, number, &door::samples_record(&handed)),
                    None => Ok(Vec::new()),
                }
            };
            let said = || "brush engine: a stroke's samples".into();
            crate::applog::frame_costs::plugin_call(&self.plugin, said, at, at.elapsed());
            match answer {
                Ok(dabs) => out.extend(self.dabs(dabs)),
                Err(stop) => self.stopped(stop),
            }
        }
        out
    }

    fn finish(&mut self) -> Vec<Dab> {
        let Some(number) = self.number.take() else { return Vec::new() };
        let at = std::time::Instant::now();
        let answer = {
            let mut held = locked(&self.copy);
            let Copy { copy, calls, .. } = &mut *held;
            match calls.as_ref() {
                Some(calls) => calls.end(copy, number),
                None => Ok(Vec::new()),
            }
        };
        crate::applog::frame_costs::plugin_call(
            &self.plugin,
            || "brush engine: a stroke ended".into(),
            at,
            at.elapsed(),
        );
        match answer {
            Ok(dabs) => self.dabs(dabs),
            Err(stop) => {
                self.stopped(stop);
                Vec::new()
            }
        }
    }
}

impl Drop for Run {
    /// A stroke given up before it ended (cancelled, taken back) ends on its engine too.
    fn drop(&mut self) {
        if self.number.is_some() {
            let _ = self.finish();
        }
    }
}

// ---- fitting a look onto ToonCraft's painting

/// A blend mode's number as looks give it (the host's [`door::blend`] names) as ToonCraft's; none
/// for one it hasn't (behind is the brush's own switch, not a mode).
pub(crate) fn blend_of(number: u32) -> Option<BlendMode> {
    use BlendMode as B;
    use door::blend as n;
    Some(match number {
        n::NORMAL => B::Normal,
        n::MULTIPLY => B::Multiply,
        n::DARKEN => B::Darken,
        n::COLOR_BURN => B::ColorBurn,
        n::LINEAR_BURN => B::LinearBurn,
        n::DARKER_COLOR => B::DarkerColor,
        n::LIGHTEN => B::Lighten,
        n::SCREEN => B::Screen,
        n::COLOR_DODGE => B::ColorDodge,
        n::ADD => B::Add,
        n::LIGHTER_COLOR => B::LighterColor,
        n::OVERLAY => B::Overlay,
        n::SOFT_LIGHT => B::SoftLight,
        n::HARD_LIGHT => B::HardLight,
        n::VIVID_LIGHT => B::VividLight,
        n::LINEAR_LIGHT => B::LinearLight,
        n::PIN_LIGHT => B::PinLight,
        n::HARD_MIX => B::HardMix,
        n::DIFFERENCE => B::Difference,
        n::EXCLUSION => B::Exclusion,
        n::SUBTRACT => B::Subtract,
        n::DIVIDE => B::Divide,
        n::HUE => B::Hue,
        n::SATURATION => B::Saturation,
        n::COLOR => B::Color,
        n::LUMINOSITY => B::Luminosity,
        // (ToonCraft has no shade: the darker of the two is nearest)
        n::SHADE => B::Darken,
        n::HEIGHT => B::Height,
        n::LINEAR_HEIGHT => B::LinearHeight,
        _ => return None,
    })
}

/// How a look's texture combines with a stamp (below 32 a blend mode, combining as a grain does;
/// from 32 the host's [`door::texture`] rules, each taken softly with [`door::texture::SOFT`] added)
/// as ToonCraft's grain blends: the nearest where ToonCraft has no such rule.
pub(crate) fn texture_blend_of(mode: u32) -> BlendMode {
    use BlendMode as B;
    use door::texture as t;
    let rule = if (t::MULTIPLY + t::SOFT..=t::WEIGHED_LINEAR_HEIGHT + t::SOFT).contains(&mode) {
        mode - t::SOFT
    } else {
        mode
    };
    match rule {
        t::MULTIPLY | t::LIGHTNESS | t::GRADIENT => B::Multiply,
        t::SUBTRACT => B::Subtract,
        t::DARKEN => B::Darken,
        t::OVERLAY => B::Overlay,
        t::COLOR_DODGE => B::ColorDodge,
        t::COLOR_BURN => B::ColorBurn,
        t::LINEAR_DODGE => B::Add,
        t::LINEAR_BURN => B::LinearBurn,
        t::HARD_MIX | t::SOFTER_HARD_MIX => B::HardMix,
        t::HEIGHT | t::WEIGHED_HEIGHT => B::Height,
        t::LINEAR_HEIGHT | t::WEIGHED_LINEAR_HEIGHT => B::LinearHeight,
        other => blend_of(other).unwrap_or(B::Multiply),
    }
}

/// How a look's dabs build up, as ToonCraft's painting lays them (over and towards are both laid
/// over what the stroke has, held to each dab's cap: [`dab_of`] sets the cap).
pub(crate) fn build_of(build: Build) -> BuildUp {
    match build {
        Build::Over | Build::Towards => BuildUp::Capped,
        Build::Strongest => BuildUp::Strongest,
        Build::Gradual => BuildUp::Gradual,
    }
}

/// `pixels` (`width` × `height`, a byte each) turned `turn` radians, if it is a whole number of
/// quarter turns (a grain turned otherwise wouldn't repeat): the picture and its size.
fn quarter_turned(width: usize, height: usize, pixels: &[u8], turn: f32) -> (usize, usize, Vec<u8>) {
    let quarters = (turn / std::f32::consts::FRAC_PI_2).round();
    let whole = (turn - quarters * std::f32::consts::FRAC_PI_2).abs() < 1e-3;
    let q = if whole { (quarters as i64).rem_euclid(4) } else { 0 };
    let at = |x: usize, y: usize| pixels.get(y * width + x).copied().unwrap_or(0);
    match q {
        1 => (
            height,
            width,
            (0..width).flat_map(|y| (0..height).map(move |x| (x, y))).map(|(x, y)| at(y, height - 1 - x)).collect(),
        ),
        2 => (
            width,
            height,
            (0..height)
                .flat_map(|y| (0..width).map(move |x| (x, y)))
                .map(|(x, y)| at(width - 1 - x, height - 1 - y))
                .collect(),
        ),
        3 => (
            height,
            width,
            (0..width).flat_map(|y| (0..height).map(move |x| (x, y))).map(|(x, y)| at(width - 1 - y, x)).collect(),
        ),
        _ => (width, height, pixels.to_vec()),
    }
}

/// `tip` (of `kind`) as a shape picture's grey (white paints): a mask's bytes; a picture's alpha.
fn tip_grey(tip: &door::Tip, kind: TipKind) -> Vec<u8> {
    match kind {
        TipKind::Mask => tip.pixels.clone(),
        _ => tip.pixels.as_chunks::<4>().0.iter().map(|&[_, _, _, a]| a).collect(),
    }
}

/// A picture tip's colour: its pixels' mean, weighed by how opaque each is.
fn tip_colour(tip: &door::Tip) -> Option<Rgba> {
    let (mut sum, mut weight) = ([0.0_f64; 3], 0.0_f64);
    for &[r, g, b, a] in tip.pixels.as_chunks::<4>().0 {
        let a = f64::from(a) / 255.0;
        for (s, c) in sum.iter_mut().zip([r, g, b]) {
            *s += f64::from(c) / 255.0 * a;
        }
        weight += a;
    }
    let [r, g, b] = sum;
    (weight > 0.0).then(|| Rgba::new((r / weight) as f32, (g / weight) as f32, (b / weight) as f32, 1.0))
}

/// `tips` taken in as shape pictures named for the look of data `sha` (`part` tells the first
/// stroke's from the second's): the same pictures for the same look, never taken in twice.
fn tip_pictures(tips: &[door::Tip], kind: TipKind, sha: &str, part: &str) -> Option<&'static [&'static BrushTexture]> {
    let short = sha.get(..16).unwrap_or(sha);
    let mut out = Vec::with_capacity(tips.len());
    for (n, tip) in tips.iter().enumerate() {
        let id = format!("tooncraft.engine.{short}.{part}{n}");
        let picture = textures::import_picture(
            &id,
            "Brush engine tip",
            TextureKind::Shape,
            tip.width as usize,
            tip.height as usize,
            tip_grey(tip, kind),
        )?;
        out.push(picture);
    }
    // (a look's pictures live as long as the app, as every picture taken in does)
    Some(Box::leak(out.into_boxed_slice()))
}

/// `look` (of the data whose digest is `sha`) fitted onto ToonCraft's painting; none if its tips
/// can't be taken in.
fn fit(look: Look, sha: &str) -> Option<Fitted> {
    let tips = tip_pictures(&look.tips, look.tip_kind, sha, "tip")?;
    let second_tips = match &look.second {
        Some(second) => tip_pictures(&second.tips, TipKind::Mask, sha, "second")?,
        None => &[],
    };
    let tip_colours =
        look.tips.iter().map(|t| if look.tip_kind == TipKind::Mask { None } else { tip_colour(t) }).collect();
    let grain = look.texture.as_ref().and_then(|t| {
        let short = sha.get(..16).unwrap_or(sha);
        let (w, h, pixels) = quarter_turned(t.tip.width as usize, t.tip.height as usize, &t.tip.pixels, t.turn);
        let picture = textures::import_picture(
            &format!("tooncraft.engine.{short}.texture"),
            "Brush engine texture",
            TextureKind::Grain,
            w,
            h,
            pixels,
        )?;
        Some((picture, t.scale, texture_blend_of(t.mode)))
    });
    Some(Fitted { look, tips, second_tips, tip_colours, grain })
}

/// The brush a stroke of `brush` is painted with as its engine's look `f` says: the app's settings
/// as read, its shape the look's first tip, its grain the texture (read where each stamp lands, at
/// the strength each stamp says), its blend the look's, its second brush the look's second stroke.
fn drawn_brush(brush: &BrushSettings, f: &Fitted) -> BrushSettings {
    let look = &f.look;
    let mut b = brush.clone();
    if let Some(first) = f.tips.first() {
        b.shape = first.id.to_owned();
    }
    b.shape_inverted = false;
    b.shape_flip_x = false;
    b.shape_flip_y = false;
    // its tips read smooth: whether a stamp is hard is its engine's to say, stamp by stamp, by the
    // dab's threshold (see [`dab_of`]), in place of the brush's anti-aliasing switch
    b.anti_aliasing = true;
    b.pixel_perfect = false;
    // what the app's own stamps vary is the engine's to say
    b.wetness = 0.0;
    b.colour_jitter = 0.0;
    b.colour_pressure = 0.0;
    b.hue_jitter = 0.0;
    b.saturation_jitter = 0.0;
    b.brightness_jitter = 0.0;
    // the stroke's opacity from the slider's least to its most, as the look ranges it
    [b.min_opacity, b.max_opacity] = look.opacity;
    match &f.grain {
        Some((picture, scale, blend)) => {
            b.grain = picture.id.to_owned();
            // read by each dab where it lands, at the dab's strength; or fixed to the canvas over
            // the whole stroke at its own
            let fixed = look.texture.as_ref().and_then(|t| t.fixed);
            b.grain_mode = if fixed.is_some() { GrainMode::PerStroke } else { GrainMode::PerStamp };
            b.grain_scale = *scale;
            b.grain_blend_mode = *blend;
            b.grain_inverted = false;
            b.grain_brightness = 0.0;
            b.grain_contrast = 0.0;
            b.grain_depth = fixed.unwrap_or(1.0);
        }
        None => b.grain = tooncraft_engine::brush::PLAIN_GRAIN.to_owned(),
    }
    b.draw_behind = false;
    if let Some(blend) = look.blend {
        if blend == door::blend::BEHIND {
            b.draw_behind = true;
            b.blend_mode = BlendMode::Normal;
        } else if let Some(mode) = blend_of(blend) {
            b.blend_mode = mode;
        }
    }
    if look.erases {
        b.blend_mode = BlendMode::Normal;
    }
    b.dual = look.second.as_ref().and_then(|_| {
        let mut d = BrushSettings::new_brush();
        d.shape = f.second_tips.first()?.id.to_owned();
        d.anti_aliasing = true;
        Some(Box::new(d))
    });
    if let Some(second) = &look.second {
        b.dual_blend_mode = blend_of(second.combine).unwrap_or(BlendMode::Multiply);
    }
    b
}

/// `d` (an engine's dab) as a stamp, painted as `f` says (a lightness or gradient tip lays the
/// stroke's colour, its grey as coverage); none if it lays nothing (it only asks what is under it,
/// or isn't a stamp).
fn dab_of(d: &door::Dab, f: &Fitted, smudges: bool) -> Option<Dab> {
    let (x, y, diameter) = (d.x(), d.y(), d.diameter());
    if !(x.is_finite() && y.is_finite() && diameter.is_finite()) || diameter <= 0.0 || d.asks_under() {
        return None;
    }
    let unit = |v: f32, none: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { none };
    let flags = d.flags();
    let second = flags & flag::FOR_SECOND != 0;
    let build = match (&f.look.second, second) {
        (Some(s), true) => s.build,
        _ => f.look.build,
    };
    let (opacity, flow) = (unit(d.float(5), 1.0), unit(d.float(6), 1.0));
    let (flow, cap) = match build {
        Build::Over | Build::Strongest | Build::Gradual => (opacity * flow, 1.0),
        Build::Towards => (flow, opacity),
    };
    let mut dab = Dab::round(x, y, (diameter * 0.5).min(16_384.0));
    let ratio = d.float(4);
    dab.aspect = if ratio.is_finite() { ratio.clamp(0.05, 1.0) } else { 1.0 };
    let angle = d.float(3);
    dab.angle = if angle.is_finite() { angle } else { 0.0 };
    dab.flow = flow;
    dab.opacity = cap;
    dab.tip = u16::try_from(d.tip()).unwrap_or(u16::MAX);
    dab.flip = [flags & flag::FLIP_ACROSS != 0, flags & flag::FLIP_DOWN != 0];
    dab.second = second;
    let tip_colour = if second {
        None
    } else {
        let n = f.tip_colours.len();
        n.checked_sub(1).and_then(|last| f.tip_colours.get(usize::from(dab.tip).min(last))).copied().flatten()
    };
    dab.colour = if flags & flag::OWN_COLOUR != 0 {
        Some(Rgba::new(unit(d.float(9), 0.0), unit(d.float(10), 0.0), unit(d.float(11), 0.0), 1.0))
    } else {
        tip_colour.filter(|_| f.look.tip_kind == TipKind::Picture)
    };
    dab.grain_movement = 1.0;
    // (a texture fixed to the canvas bites the whole stroke at its own strength instead)
    let per_dab = f.look.texture.as_ref().is_some_and(|t| t.fixed.is_none());
    dab.grain_depth = if f.grain.is_some() && per_dab { unit(d.float(12), 1.0) } else { 0.0 };
    if smudges {
        // what a stamp keeps of the paint it carries: as the app's own smudge at that strength
        dab.wet = 0.8 * cap.max(flow).clamp(0.0, 1.0);
    }
    // its tip made hard, if it says (a threshold of 0 says not): a brush with anti-aliasing off
    let threshold = d.float(16);
    dab.threshold =
        if threshold.is_finite() && threshold > 0.0 { [threshold.min(1.0), unit(d.float(17), 0.0)] } else { [0.0; 2] };
    // laid behind the layer as it was before the stroke, if it says (a dab that moves paint can't)
    dab.behind = flags & flag::BEHIND != 0 && flags & flag::MOVES_PAINT == 0;
    Some(dab)
}

#[cfg(test)]
mod tests;
