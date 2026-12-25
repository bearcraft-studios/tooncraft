//! Plugins (`docs/plugins.md`): WebAssembly modules people import, or that come with the app, which
//! add to it: commands, menu items, panels, settings, filters, brushes, a brush engine, keys and the
//! interface's colours, and anything the app can do to a project. There is ONE plugin system: the
//! plugins that come with the app are files of the same kind, kept and run exactly as imported ones
//! are; the app holds no code for any one plugin.
//!
//! - The Plugins page lists them, turns each on and off, imports and removes them; what each is set
//!   to and whether it is on are kept in the plugin folder.
//! - Each plugin that is on runs on a thread of its own (`host.rs`), told everything as messages,
//!   calling the API (`api.rs`); what it puts in the app is read from it as the interfaces ask.
//! - **Restricted mode**: while it's on, plugins from outside the app (anything the app didn't come
//!   with, or a file imported over one it did) don't run. It's on as the app is installed.
//! - **Safe mode**: while the app is in the foreground with plugins running, a note in the plugin
//!   folder names them. Found on a start, the app ended there with them running (it crashed or was
//!   killed): until the app asks whether to start with them off, they don't start.
//! - The plugins the app comes with are added to the folder the first time it comes with each, off,
//!   and from then on are like any imported plugin (removed, they stay removed).

mod api;
mod app_api;
mod artwork;
mod bundled;
pub(crate) mod caps;
mod card;
pub(crate) mod commands;
mod documents;
#[cfg(test)]
mod doors_tests;
pub(crate) mod engines;
#[cfg(test)]
mod first_use;
mod folders;
mod host;
mod package;
mod panel;
mod panels;
mod reach;
pub mod registry;
#[cfg(test)]
mod registry_tests;
#[cfg(test)]
mod tests;
mod words;
mod work;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use serde_json::{Value, json};

pub use commands::CommandInfo;
use craft_plugin_host::runtime;
use craft_plugin_host::trust::Shipped;
use host::{HostShared, PluginEvent, Stop};
pub use panel::{PanelBody, PanelRow, PluginPanel};
pub use panels::{DrawnAlign, DrawnOp, DrawnPanel, DrawnPointer, DrawnRect, WebAnswer, WebPanel};

use crate::keys::{KeyCombo, Shortcut};

/// What a plugin's card shows, and what it put in the app.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub author: String,
    pub author_url: Option<String>,
    pub repo: Option<String>,
    /// It came with the app (and is the app's own file of it).
    pub bundled: bool,
    /// Whether it is running.
    pub on: bool,
    /// Why it does nothing, to show on it.
    pub problem: Option<String>,
    /// What it may reach, in a sentence.
    pub access: String,
    /// What it has put in the app while it runs, a phrase each ("3 commands", "a brush engine for
    /// .kpp files").
    pub adds: Vec<String>,
    /// Its settings and its card's rows, while it runs.
    pub settings: Vec<PluginSetting>,
    pub actions: Vec<PluginAction>,
}

/// One of a plugin's settings, shown on its card; `key` is `<plugin id>.<key>`.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum PluginSetting {
    Switch {
        key: String,
        label: String,
        on: bool,
    },
    Slider {
        key: String,
        label: String,
        least: f32,
        most: f32,
        step: f32,
        value: f32,
        unit: String,
    },
    Colour {
        key: String,
        label: String,
        rgb: u32,
    },
    /// A folder outside the app someone picks for it (its manifest's folder control): `chosen`
    /// names the folder picked, if one is.
    Folder {
        key: String,
        label: String,
        chosen: Option<String>,
    },
}

/// `value` stepped from `least` and kept between `least` and `most`.
pub(crate) fn stepped(value: f32, least: f32, most: f32, step: f32) -> f32 {
    if !value.is_finite() {
        return least;
    }
    let s = if step > 0.0 { least + ((value - least) / step).round() * step } else { value };
    s.clamp(least, most)
}

impl PluginSetting {
    pub(crate) fn key(&self) -> &str {
        match self {
            PluginSetting::Switch { key, .. }
            | PluginSetting::Slider { key, .. }
            | PluginSetting::Colour { key, .. }
            | PluginSetting::Folder { key, .. } => key,
        }
    }

    /// Its value as the copy of a plugin's code behind its doors is told it: a switch 1 or 0, a
    /// slider's value, a colour's 0xRRGGBB, a folder 1 if one is picked.
    pub(crate) fn number(&self) -> f32 {
        match self {
            PluginSetting::Switch { on, .. } => f32::from(u8::from(*on)),
            PluginSetting::Slider { value, .. } => *value,
            PluginSetting::Colour { rgb, .. } => *rgb as f32,
            PluginSetting::Folder { chosen, .. } => f32::from(u8::from(chosen.is_some())),
        }
    }

    /// Its value as a plugin is told it.
    pub(crate) fn value(&self) -> Value {
        match self {
            PluginSetting::Switch { on, .. } => json!(on),
            PluginSetting::Slider { value, .. } => json!(value),
            PluginSetting::Colour { rgb, .. } => json!(rgb),
            PluginSetting::Folder { chosen, .. } => json!(chosen),
        }
    }

    /// Set to `value`, if it is one of its kind: whether it took it.
    pub(crate) fn set(&mut self, value: &Value) -> Option<()> {
        match self {
            PluginSetting::Switch { on, .. } => *on = value.as_bool()?,
            PluginSetting::Slider { value: v, least, most, step, .. } => {
                *v = stepped(value.as_f64()? as f32, *least, *most, *step);
            }
            PluginSetting::Colour { rgb, .. } => {
                *rgb = u32::try_from(value.as_u64()?).ok().filter(|&c| c <= 0xFF_FFFF)?
            }
            // picked through the platform's folder picker, not set by a value
            PluginSetting::Folder { .. } => return None,
        }
        Some(())
    }
}

/// Something a plugin does when its row is tapped: `key` is `<plugin id>.<id>`.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PluginAction {
    pub key: String,
    pub label: String,
    pub place: PluginPlace,
}

/// Where a plugin's row is listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PluginPlace {
    /// On its card on the Plugins page.
    Card,
    /// In the editor's menu, under Plugins.
    Menu,
    /// In a timeline row's menu, after the app's own: run with that row selected.
    Row,
    /// In the drawing menu, after the app's own: run on the current drawing.
    Drawing,
    /// In the Layers panel's layer menu, after the app's own: run on the selected layer.
    Layer,
}

impl PluginPlace {
    pub(crate) fn named(name: &str) -> Option<PluginPlace> {
        match name {
            "card" => Some(PluginPlace::Card),
            "menu" => Some(PluginPlace::Menu),
            "row" => Some(PluginPlace::Row),
            "drawing" => Some(PluginPlace::Drawing),
            "layer" => Some(PluginPlace::Layer),
            _ => None,
        }
    }
}

/// A filter a plugin offers, as the menus list it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PluginFilterInfo {
    pub key: String,
    pub label: String,
    /// The plugin's name.
    pub plugin: String,
}

/// The interface's colours as plugins set them (`ui.look`): none, the app's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct PluginLook {
    pub accent: Option<u32>,
    pub surround: Option<u32>,
}

/// A plugin the app comes with that was removed: what the Plugins page lists to restore it by.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct RemovedCore {
    pub id: String,
    pub name: String,
    pub description: String,
}

/// What a plugin file is, for the screen that asks whether to import it. `refused`: it can't be,
/// and why; nothing else is set.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PluginOffer {
    pub name: String,
    /// Its version and author (as it says, not checked), and what it can do.
    pub message: String,
    pub refused: Option<String>,
}

/// What the app asks on a start after it ended in the foreground with plugins running.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SafeModeOffer {
    pub ids: Vec<String>,
    pub names: Vec<String>,
    pub message: String,
}

/// A header of a request or an answer.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PluginHeader {
    pub name: String,
    pub value: String,
}

/// An HTTP request a plugin made.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PluginRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<PluginHeader>,
    pub body: Vec<u8>,
}

/// Its answer: `status` 0 and `error` if it couldn't be made.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PluginResponse {
    pub status: u16,
    pub headers: Vec<PluginHeader>,
    pub body: Vec<u8>,
    pub error: Option<String>,
}

/// The app's way to do what plugins ask that only the platform can: woken to read what a plugin
/// changed, a request made, a file picked. Called from plugins' threads, never the interface's.
#[uniffi::export(with_foreign)]
pub trait PluginPlatform: Send + Sync {
    /// A plugin changed something the interface shows (a panel, a menu item, a notice, a command
    /// for the app to do, the project): the app reads it again on its own thread, soon.
    fn wake(&self);
    /// An HTTP request a plugin made, done whole, waiting for the answer (on a thread of its own).
    fn fetch(&self, request: PluginRequest) -> PluginResponse;
    /// The system's file picker shown for plugin `plugin`'s request `request`, taking files of the
    /// `accept` types (MIME types; none: any); false if this app can't show one. The file comes back
    /// through [`Plugins::file_picked`].
    fn pick_file(&self, plugin: String, request: u64, accept: Vec<String>) -> bool;
    /// The system's folder picker shown for a plugin's folder control `key` (`<plugin id>.<key>`);
    /// false if this app can't show one. The folder comes back through [`Plugins::folder_picked`].
    fn pick_folder(&self, key: String) -> bool;
    /// The system's folder picker shown for plugin `plugin`'s request `request`
    /// (`files.pick_folder`); false if this app can't show one. The folder picked (a document
    /// tree's address on Android, a path on the desktop, as [`folders::FolderAccess`] reaches it), or
    /// none if it was cancelled, comes back through [`Plugins::plugin_folder_picked`], always, once.
    fn pick_plugin_folder(&self, plugin: String, request: u64) -> bool;
}

/// What turning Restricted mode off asks first.
pub const FULL_ACCESS_WARNING: &str = "Plugins can do anything ToonCraft can do, including reading and changing your projects, and use the internet once you let each one. Only turn on plugins from people you trust.";
/// What the import screen says a plugin can do.
const FULL_ACCESS_SENTENCE: &str = "This plugin can do anything ToonCraft can do, including reading and changing your projects and reading and writing its own files, and it can use the internet once you let it. Only turn it on if you trust who made it.";
/// What a card says of a plugin's reach.
const BUNDLED_ACCESS: &str = "Comes with ToonCraft. Full access: it can do anything ToonCraft can do.";
const OUTSIDE_ACCESS: &str = "From outside ToonCraft. Full access: it can do anything ToonCraft can do, including reading and changing your projects, and use the internet once you let it.";
/// What a plugin from outside the app shows on its card while Restricted mode is on.
pub(crate) use craft_plugin_host::trust::RESTRICTED_NOTE;
/// What the import screen adds while Restricted mode is on.
const RESTRICTED_OFFER: &str = " Restricted mode is on: turn it off on the Plugins page to use this plugin.";

/// Files in the plugin folder besides Restricted mode's and safe mode's (the shared host's): those
/// on, and the app's own added.
const ON_FILE: &str = "on.json";
const ADDED_FILE: &str = "added";
/// Where each plugin listening is handed a copy of what was exported, in its own folder.
const EXPORTS: &str = "exports";
/// How long the projects screen waits for the plugins told it opened, at most.
const GALLERY_WAIT: std::time::Duration = std::time::Duration::from_secs(300);

/// One plugin kept, as the list has it.
#[derive(Clone, Debug)]
struct Kept {
    manifest: package::Manifest,
    /// What its manifest carries for its card (actions, brush engines, folder controls).
    card: card::Card,
    on: bool,
    problem: Option<String>,
}

#[derive(Debug, Default)]
struct Listed {
    files: Vec<Kept>,
    /// The ids of the plugins the app came with that it has added (removed, they stay removed).
    added: HashSet<String>,
    /// The plugins from outside the app someone has on, held off while Restricted mode is on.
    restricted_on: HashSet<String>,
    /// `on.json` couldn't be read as the plugins were listed: the plugins turned on or off since (or
    /// taken in new), by id. What the file has of the others stays as it is.
    on_unread: Option<HashSet<String>>,
    /// `added` couldn't be read: which of the app's own were removed isn't known, so none is added
    /// that isn't here, and the file stays as it is.
    added_unread: bool,
}

/// What the plugins were last told of the project, to tell what changed.
#[derive(Debug, Default, Clone, PartialEq)]
struct Watched {
    opens: u64,
    /// Moves on as what the project holds changes (not as the view moves or playback steps).
    revision: u64,
    strokes: u64,
    layers: usize,
    colour: u32,
    tool: Option<crate::editor::Tool>,
    frame: u32,
    started: u64,
    /// A number that tells the open clip's lists of row and layer ids apart.
    layer_print: u64,
    /// The drawing layer painting goes to.
    painted: Option<u64>,
    /// The times the selection was set, and whether there is one.
    selection: (u64, bool),
    /// The brush in hand, by its id.
    brush: String,
    /// The view: its zoom, its turn (radians) and where the canvas's top left corner shows.
    view: [f32; 4],
}

/// The plugins: the list, those running and what they reach.
#[derive(uniffi::Object)]
pub struct Plugins {
    list: Mutex<Listed>,
    /// The folder plugins are kept in, `<id>/<version>/` each. None: none can be.
    store: Option<PathBuf>,
    /// The app's own file of each plugin it comes with, by id: what it holds
    /// ([`craft_plugin_host::digest::content_digest`]). Restricted mode trusts a plugin by this alone.
    shipped: Shipped,
    /// What each plugin the app comes with is called, in their order, with the place of its file in
    /// `core_files`.
    core: Vec<(usize, RemovedCore)>,
    /// The app's own plugin files, to restore one removed from.
    core_files: std::sync::OnceLock<&'static [(&'static str, &'static [u8])]>,
    /// The plugins running.
    hosts: Mutex<Vec<Arc<HostShared>>>,
    /// Those that stopped by themselves since the list was last read, and why.
    stopped: Mutex<Vec<(String, Stop)>>,
    /// The events any plugin running listens for.
    listening: AtomicU64,
    /// ToonCraft's side (the session plugins work on), and its capabilities as each plugin's host
    /// is handed them.
    app: Arc<artwork::ToonApp>,
    side: caps::AppSide,
    /// The app's commands plugins ran that only the interface can do, for its next turn.
    commands_queue: Mutex<Vec<Shortcut>>,
    platform: Mutex<Option<Arc<dyn PluginPlatform>>>,
    /// The plugin whose panel shows, if one does.
    panel: Mutex<Option<Arc<HostShared>>>,
    /// The brush studio (an engine's, [`engines::EngineDoors::studio_of`]) opened last, until its
    /// panel closes: it goes with the brush in hand ([`Plugins::studio_follows`]).
    studio: Mutex<Option<StudioOpen>>,
    /// The doors plugins opened, and the brush engines behind them.
    pub(crate) engines: Arc<engines::EngineDoors>,
    /// The app's way into folders outside it (granted to plugins), if the platform gave one.
    folder_access: Mutex<Option<Arc<dyn folders::FolderAccess>>>,
    /// The projects screen's library, which plugins reach the projects through.
    projects: Mutex<Option<Arc<crate::library::ProjectLibrary>>>,
    /// Plugins brought projects in (or changed them) since the projects screen last looked.
    gallery_changed: Arc<AtomicBool>,
    restricted: AtomicBool,
    safe: Mutex<craft_plugin_host::trust::SafeMode>,
    watched: Mutex<Watched>,
    /// The open clip's row and layer ids as plugins were last told them (for `layer.delete`).
    watched_ids: Mutex<Vec<u64>>,
    /// Moves on with every change the interfaces show (the list, a card, the look).
    generation: AtomicU64,
    /// The look as last gathered, and the generation it was gathered at.
    look_cache: Mutex<(u64, PluginLook)>,
    /// The values held as last gathered, and the generation they were gathered at.
    held_cache: Mutex<(u64, crate::app_values::Held)>,
    /// The plugins stepping in on the app's commands (`commands.wrap`, `commands.replace`).
    dispatcher: craft_plugin_host::dispatch::Dispatcher,
    /// The commands a person ran that a plugin replaced, by their call, until the plugin settles
    /// them: each its name and arguments.
    instead: Mutex<std::collections::HashMap<u64, (String, Value)>>,
    /// How long a plugin replacing a command has, in a test's app.
    #[cfg(test)]
    instead_budget_for_tests: Mutex<Option<std::time::Duration>>,
    me: Weak<Plugins>,
}

impl Drop for Plugins {
    /// Gone (the app closing, or killed): every plugin's thread ends. The note safe mode reads is
    /// left as it is: only going to the background clears it.
    fn drop(&mut self) {
        for host in lock(&self.hosts).drain(..) {
            host.stop();
        }
    }
}

impl std::fmt::Debug for Plugins {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Plugins").field("store", &self.store).finish_non_exhaustive()
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The ids kept in `path`, a line each; an error while it is there and can't be read.
fn read_lines(path: &Path) -> std::io::Result<Vec<String>> {
    let text = craft_plugin_host::kept::read(path, 64 << 10)?.unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    Ok(text.lines().map(str::trim).filter(|l| package::valid_id(l)).map(str::to_owned).collect())
}

fn write_lines(path: &Path, ids: &HashSet<String>) -> bool {
    let mut lines: Vec<&str> = ids.iter().map(String::as_str).collect();
    lines.sort_unstable();
    package::write_whole(path, lines.join("\n").as_bytes())
        .map_err(|e| log::warn!("the plugin folder couldn't be written: {e}"))
        .is_ok()
}

/// The app's own that were added, kept in `store`, unless what is there couldn't be read.
fn keep_added(store: &Path, list: &Listed) {
    if !list.added_unread {
        write_lines(&store.join(ADDED_FILE), &list.added);
    }
}

/// Restricted mode written down in `store`; false if it couldn't be.
fn write_restricted(store: &Path, on: bool) -> bool {
    craft_plugin_host::trust::write_restricted(&package::ToonStorage, store, on)
        .map_err(|e| log::warn!("Restricted mode couldn't be kept: {e}"))
        .is_ok()
}

/// Which plugins are on, as `store` has it: none if it was never written, or is damaged (then it is
/// put aside). An error while it can't be read.
fn read_on(store: &Path) -> std::io::Result<serde_json::Map<String, Value>> {
    craft_plugin_host::kept::to_change(&store.join(ON_FILE), 1 << 20)
}

/// Restricted mode as written down in `store`, none if it never was; an error while it is there and
/// can't be read.
fn restricted_as_written(store: &Path) -> std::io::Result<Option<bool>> {
    craft_plugin_host::kept::read(&store.join(craft_plugin_host::trust::RESTRICTED_FILE), 16)?;
    Ok(craft_plugin_host::trust::read_restricted(store))
}

impl Plugins {
    /// The plugins kept in `store` (none: kept nowhere), the app's own `bundled` added the first time
    /// it comes with each.
    pub(crate) fn kept_in(store: Option<PathBuf>, bundled: &[(&str, &[u8])]) -> Arc<Plugins> {
        // the app's picture decoder for plugins' `decode_image`
        host::give_decoder();
        if let Some(store) = &store
            && let Err(e) = std::fs::create_dir_all(store)
        {
            log::warn!("the plugin folder couldn't be made: {e}");
        }
        // one there that can't be read just now: on for this run, and nothing written over it
        let restricted = store.as_deref().map_or(Ok(None), restricted_as_written);
        let live = store.as_deref().map(craft_plugin_host::trust::read_live).unwrap_or_default();
        // each file the app comes with read once (checked, its module too): what the app's own are,
        // and what is added
        let read: Vec<(&str, Result<package::Package, package::Refusal>)> =
            bundled.iter().map(|(name, bytes)| (*name, package::read_package(bytes))).collect();
        let shipped = Shipped(
            read.iter()
                .filter_map(|(_, p)| p.as_ref().ok().map(|p| (p.manifest.id.clone(), p.manifest.digest.clone())))
                .collect(),
        );
        let core = read
            .iter()
            .enumerate()
            .filter_map(|(at, (_, p))| {
                let m = &p.as_ref().ok()?.manifest;
                let named = RemovedCore { id: m.id.clone(), name: m.name.clone(), description: m.description.clone() };
                Some((at, named))
            })
            .collect();
        let plugins = Arc::new_cyclic(|me| {
            let app = artwork::ToonApp::new(me.clone());
            let side = app.side();
            let engines = engines::EngineDoors::new(store.clone(), me.clone());
            Plugins {
                list: Mutex::new(Listed::default()),
                store,
                shipped,
                core,
                core_files: std::sync::OnceLock::new(),
                hosts: Mutex::new(Vec::new()),
                stopped: Mutex::new(Vec::new()),
                listening: AtomicU64::new(0),
                app,
                side,
                commands_queue: Mutex::new(Vec::new()),
                platform: Mutex::new(None),
                panel: Mutex::new(None),
                studio: Mutex::new(None),
                engines,
                folder_access: Mutex::new(None),
                projects: Mutex::new(None),
                gallery_changed: Arc::new(AtomicBool::new(false)),
                restricted: AtomicBool::new(restricted.as_ref().ok().copied().flatten().unwrap_or(true)),
                safe: Mutex::new(craft_plugin_host::trust::SafeMode::default()),
                watched: Mutex::new(Watched::default()),
                watched_ids: Mutex::new(Vec::new()),
                generation: AtomicU64::new(1),
                look_cache: Mutex::new((0, PluginLook::default())),
                held_cache: Mutex::new((0, crate::app_values::Held::default())),
                dispatcher: craft_plugin_host::dispatch::Dispatcher::default(),
                instead: Mutex::new(std::collections::HashMap::new()),
                #[cfg(test)]
                instead_budget_for_tests: Mutex::new(None),
                me: me.clone(),
            }
        });
        plugins.read_store();
        plugins.add_bundled(read);
        // Restricted mode as the app first comes to it: on, unless plugins from outside the app were
        // kept before (they go on as they were); written down once
        if matches!(restricted, Ok(None)) {
            let on = {
                let list = plugins.listed();
                !list.files.iter().any(|p| plugins.community(&list, &p.manifest.id))
            };
            plugins.restricted.store(on, Ordering::Relaxed);
            if let Some(store) = plugins.store.as_deref() {
                write_restricted(store, on);
            }
        }
        // the plugins running in the foreground when the app last ended, held until it asks
        {
            let list = plugins.listed();
            let on = |id: &str| list.files.iter().any(|p| p.manifest.id == id && p.on);
            *lock(&plugins.safe) = craft_plugin_host::trust::SafeMode::at_start(live, on);
        }
        plugins.start_those_on();
        plugins
    }

    /// The list read from the folder: each plugin that holds up, on as it was kept.
    fn read_store(&self) {
        let Some(store) = self.store.clone() else { return };
        let on = read_on(&store);
        let added = read_lines(&store.join(ADDED_FILE));
        let mut list = self.listed();
        if let Err(e) = &on {
            log::warn!("which plugins are on can't be read just now: {e}");
            list.on_unread = Some(HashSet::new());
        }
        let on = on.unwrap_or_default();
        list.files = package::read_all(&store)
            .into_iter()
            .map(|manifest| {
                let on = on.get(&manifest.id).and_then(Value::as_bool).unwrap_or(false);
                let card = package::read_card(&store, &manifest.id, &manifest.version);
                Kept { manifest, card, on, problem: None }
            })
            .collect();
        if let Err(e) = &added {
            log::warn!("which plugins were added can't be read just now: {e}");
            list.added_unread = true;
        }
        list.added = added.unwrap_or_default().into_iter().collect();
    }

    /// Each plugin the app comes with, added the first time it comes with it: through the door an
    /// import goes by, off, and from then on like any other plugin. One the folder holds older
    /// takes the newer file, as an import of it would, kept on or off as it was, its settings kept;
    /// so does one the folder holds under the same version from another file than the app's (an
    /// earlier build came with other contents under that version, or the copy was changed), which
    /// would otherwise count as from outside the app and be held by Restricted mode.
    /// Written down as added before it is, so one removed since stays removed.
    fn add_bundled(&self, read: Vec<(&str, Result<package::Package, package::Refusal>)>) {
        let Some(store) = self.store.clone() else { return };
        let mut taking = Vec::new();
        {
            let mut list = self.listed();
            for (name, package) in read {
                let package = match package {
                    Ok(p) => p,
                    Err(refusal) => {
                        log::warn!("{name}, which comes with the app, doesn't hold up: {refusal:?}");
                        continue;
                    }
                };
                let id = package.manifest.id.clone();
                let kept = list.files.iter().find(|p| p.manifest.id == id).map(|p| p.manifest.version.clone());
                // (not known: taken as removed, which it may have been)
                let noted = list.added_unread || list.added.contains(&id);
                let take = match &kept {
                    // removed since it was added
                    None => !noted,
                    // taken again if this one is newer, or if it is as new and what is kept isn't
                    // the app's own file of it (never over a newer one imported since)
                    Some(kept) => {
                        let version = &package.manifest.version;
                        package::version_is_older(kept, version)
                            || (!package::version_is_older(version, kept) && self.community(&list, &id))
                    }
                };
                list.added.insert(id.clone());
                if take {
                    taking.push((name, package, kept.is_none()));
                }
            }
            keep_added(&store, &list);
        }
        let mut failed = Vec::new();
        for (name, package, new) in taking {
            let id = package.manifest.id.clone();
            // kept as any imported file is, by the same door
            if let Err(refusal) = self.take_in(package, false) {
                log::warn!("{name}, which comes with the app, couldn't be added: {refusal:?}");
                if new {
                    failed.push(id);
                }
            }
        }
        // to be tried again on the next start
        if !failed.is_empty() {
            let mut list = self.listed();
            for id in failed {
                list.added.remove(&id);
            }
            keep_added(&store, &list);
        }
    }

    /// The list, with whatever stopped by itself since it was last read shown as stopped.
    fn listed(&self) -> MutexGuard<'_, Listed> {
        let mut list = lock(&self.list);
        let stopped = std::mem::take(&mut *lock(&self.stopped));
        if !stopped.is_empty() {
            for (id, stop) in stopped {
                if let Some(p) = list.files.iter_mut().find(|p| p.manifest.id == id) {
                    p.on = false;
                    p.problem = Some(stop.text().to_owned());
                }
            }
            self.keep_on(&mut list);
        }
        list
    }

    /// Which plugins are on, kept in the folder; never over a file that can't be read just now.
    fn keep_on(&self, list: &mut Listed) {
        let Some(store) = self.store.as_deref() else { return };
        // those held by Restricted mode stay on in the file
        let held = |p: &Kept| p.on || list.restricted_on.contains(&p.manifest.id);
        // a file that couldn't be read at the start: read again, what it has of the plugins not
        // turned on or off since stays
        let mut was = serde_json::Map::new();
        if let Some(since) = &mut list.on_unread {
            since.extend(list.files.iter().filter(|p| held(p)).map(|p| p.manifest.id.clone()));
            match read_on(store) {
                Ok(read) => was = read,
                Err(e) => {
                    log::warn!("which plugins are on stays as it was, as it can't be read just now: {e}");
                    return;
                }
            }
        }
        let on: serde_json::Map<String, Value> = list
            .files
            .iter()
            .map(|p| {
                let id = &p.manifest.id;
                let untouched = list.on_unread.as_ref().is_some_and(|since| !since.contains(id));
                let on = held(p) || (untouched && was.get(id).and_then(Value::as_bool) == Some(true));
                (id.clone(), Value::Bool(on))
            })
            .collect();
        if let Err(e) = package::write_whole(&store.join(ON_FILE), Value::Object(on).to_string().as_bytes()) {
            log::warn!("which plugins are on couldn't be kept: {e}");
        }
    }

    /// Whether plugin `id` is from outside the app: kept from any file but the app's own file of it,
    /// known by what the file holds ([`craft_plugin_host::digest::content_digest`]) and nothing else, whatever its id
    /// or where it came from.
    fn community(&self, list: &Listed, id: &str) -> bool {
        let kept = list.files.iter().find(|p| p.manifest.id == id).map(|p| p.manifest.digest.as_str());
        self.shipped.community(id, kept)
    }

    /// Whether `id` is one of the plugins the app comes with, kept or removed.
    pub(crate) fn is_shipped(&self, id: &str) -> bool {
        self.shipped.0.contains_key(id)
    }

    /// The plugin `id` kept here: its author's page and where to support its author, as its manifest
    /// says (each a web address, checked as the manifest was read); none if it isn't here.
    pub(crate) fn links_of(&self, id: &str) -> (Option<String>, Option<String>) {
        let list = self.listed();
        match list.files.iter().find(|p| p.manifest.id == id) {
            Some(p) => (p.manifest.author_url.clone(), p.manifest.funding_url.clone()),
            None => (None, None),
        }
    }

    /// What plugin `id` can do, as the import screen says it; none if it isn't here.
    pub(crate) fn can_do_of(&self, id: &str) -> Option<String> {
        let here = self.listed().files.iter().any(|p| p.manifest.id == id);
        here.then(|| FULL_ACCESS_SENTENCE.to_owned())
    }

    /// The app's own plugin files, given once: what [`Plugins::restore_core`] restores from.
    pub(crate) fn use_core_files(&self, files: &'static [(&'static str, &'static [u8])]) {
        let _ = self.core_files.set(files);
    }

    /// Starts every plugin on that may run now.
    fn start_those_on(&self) {
        let ids: Vec<String> = self.listed().files.iter().filter(|p| p.on).map(|p| p.manifest.id.clone()).collect();
        for id in ids {
            self.start(&id);
        }
        self.bump();
    }

    /// Starts plugin `id` on a thread of its own if it may run: not held by Restricted mode or safe
    /// mode, its files holding up.
    fn start(&self, id: &str) {
        if self.host(id).is_some() {
            return;
        }
        let mut list = self.listed();
        let community = self.community(&list, id);
        let restricted = self.is_restricted();
        let Some(p) = list.files.iter_mut().find(|p| p.manifest.id == id) else { return };
        if restricted && community {
            p.on = false;
            p.problem = Some(RESTRICTED_NOTE.to_owned());
            list.restricted_on.insert(id.to_owned());
            return;
        }
        if self.held_by_safe_mode(id) {
            return;
        }
        let (version, name) = (p.manifest.version.clone(), p.manifest.name.clone());
        let code = self.store.as_deref().and_then(|s| package::read_code(s, id, &version));
        let Some(bytes) = code else {
            p.on = false;
            p.problem = Some(Stop::Damaged.text().to_owned());
            self.keep_on(&mut list);
            return;
        };
        p.problem = None;
        let opens_doors = !p.card.engines.is_empty();
        drop(list);
        // its module is readied on its own thread; the copy behind the brush engine door it opens as
        // it starts is compiled on the plugin compiler's meanwhile (nothing on this thread)
        if opens_doors {
            engines::warm(&bytes);
        }
        // the exports handed to it last time, never taken: gone
        if let Some(store) = &self.store {
            let _ = std::fs::remove_dir_all(store.join(id).join(package::DATA).join(EXPORTS));
        }
        let shared =
            HostShared::new(id.to_owned(), name, version, self.store.clone(), self.me.clone(), self.side.clone());
        lock(&self.hosts).push(Arc::clone(&shared));
        let (me, host) = (self.me.clone(), Arc::clone(&shared));
        let ended = Box::new(move |stop: Option<Stop>| {
            if let Some(plugins) = me.upgrade() {
                plugins.ended(&host, stop);
            }
        });
        if !host::run(shared, bytes, ended) {
            lock(&self.hosts).retain(|h| h.id != id);
            let mut list = self.listed();
            if let Some(p) = list.files.iter_mut().find(|p| p.manifest.id == id) {
                p.on = false;
                p.problem = Some(Stop::Damaged.text().to_owned());
            }
            return;
        }
        self.note_live();
    }

    /// Plugin `host` ended by itself (`stop` says why; none: asked to).
    fn ended(&self, host: &Arc<HostShared>, stop: Option<Stop>) {
        lock(&self.hosts).retain(|h| !Arc::ptr_eq(h, host));
        if self.host(&host.id).is_none() {
            self.engines.close(&host.id);
            // (not a copy started since: the commands that one steps in on, and its jobs, stay)
            self.dispatcher_gone(&host.id);
            work::jobs().cancel_all(&host.id);
        }
        self.release_panel(host);
        if let Some(stop) = stop {
            lock(&self.stopped).push((host.id.clone(), stop));
        }
        self.rehook();
        self.note_live();
        self.bump();
        self.wake();
    }

    /// Plugin `id` stopped, if it runs: it ends after the message it is on.
    fn take_off(&self, id: &str) {
        let host = {
            let mut hosts = lock(&self.hosts);
            let at = hosts.iter().position(|h| h.id == id);
            at.map(|at| hosts.remove(at))
        };
        if let Some(host) = host {
            host.stop();
            self.release_panel(&host);
        }
        self.dispatcher_gone(id);
        self.engines.close(id);
        self.rehook();
        self.note_live();
    }

    /// The copy behind plugin `id`'s doors stopped (`stop` says why): the plugin is turned off, its
    /// card saying why.
    pub(crate) fn door_stopped(&self, id: &str, stop: craft_plugin_host::stop::Stop) {
        let stop = match stop {
            craft_plugin_host::stop::Stop::TooSlow => Stop::TooSlow,
            craft_plugin_host::stop::Stop::Crashed => Stop::Crashed,
            craft_plugin_host::stop::Stop::Memory => Stop::Memory,
            craft_plugin_host::stop::Stop::Nonsense => Stop::Nonsense,
            craft_plugin_host::stop::Stop::Damaged => Stop::Damaged,
            craft_plugin_host::stop::Stop::Cancelled => return,
        };
        lock(&self.stopped).push((id.to_owned(), stop));
        self.take_off(id);
        self.bump();
        self.wake();
    }

    /// Plugin `host`'s doors, `doors` open now (`doors.open`): a copy of its code of its own behind
    /// them, told its settings in their order, its card's brush engines with the `brush_engine`
    /// door; none open, none. Why not, if they can't be.
    pub(crate) fn open_doors(&self, host: &Arc<HostShared>, doors: Vec<&'static str>) -> Result<(), String> {
        let controls: Vec<f32> = host.registry().settings.iter().map(PluginSetting::number).collect();
        if doors.is_empty() {
            self.engines.close(&host.id);
            return Ok(());
        }
        let store = self.store.as_deref().ok_or("there is no plugin folder")?;
        let code = package::read_code(store, &host.id, &host.version).ok_or("its code couldn't be read again")?;
        let card = self.listed().files.iter().find(|p| p.manifest.id == host.id).map(|p| p.card.clone());
        let engines = card.map(|c| engines::engines_of(&c, &host.id)).unwrap_or_default();
        // (on its own thread, which waits while the copy's code is compiled aside)
        self.engines.open(&host.id, &host.version, doors, &code, controls, engines)?;
        // turned off while its copy started (compiling it takes a moment): closed again
        if host.stopping() || self.host(&host.id).is_none_or(|h| !Arc::ptr_eq(&h, host)) {
            self.engines.close(&host.id);
            return Err("it was turned off".to_owned());
        }
        // a setting changed while the copy started: told again, as they are now
        let registry = host.registry();
        for (at, setting) in registry.settings.iter().enumerate() {
            self.engines.tell(&host.id, at, setting.number());
        }
        drop(registry);
        self.bump();
        Ok(())
    }

    /// The plugin running with id `id`.
    pub(crate) fn host(&self, id: &str) -> Option<Arc<HostShared>> {
        lock(&self.hosts).iter().find(|h| h.id == id).cloned()
    }

    fn hosts(&self) -> Vec<Arc<HostShared>> {
        lock(&self.hosts).clone()
    }

    /// The events the plugins running listen for, gathered again.
    pub(crate) fn rehook(&self) {
        let bits = self.hosts().iter().fold(0, |b, h| b | h.events());
        self.listening.store(bits, Ordering::Relaxed);
    }

    /// The interfaces' list and cards are read again.
    pub(crate) fn bump(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    /// The app woken to read what plugins changed.
    pub(crate) fn wake(&self) {
        self.bump();
        let platform = self.platform();
        if let Some(platform) = platform {
            platform.wake();
        }
    }

    pub(crate) fn platform(&self) -> Option<Arc<dyn PluginPlatform>> {
        lock(&self.platform).clone()
    }

    /// A short notice over the canvas, as the app's own.
    pub(crate) fn say(&self, words: &str) {
        self.side.artwork.notice(words);
    }

    /// One of the app's commands only the interface can do, for its next turn.
    pub(crate) fn queue_command(&self, command: Shortcut) {
        let mut queue = lock(&self.commands_queue);
        if queue.len() < 4096 {
            queue.push(command);
        }
    }

    /// The plugin command `name` (`<plugin id>:<name>`) sent to the plugin that registered it, with
    /// `args`; false if no plugin running has it.
    pub(crate) fn run_plugin_command(&self, name: &str, args: Value) -> bool {
        let Some(host) = self.hosts().into_iter().find(|h| h.registry().commands.iter().any(|c| c.name == name)) else {
            return false;
        };
        host.post(json!({ "type": "command", "command": name, "args": args }));
        true
    }

    // ---- Restricted mode and safe mode

    pub(crate) fn is_restricted(&self) -> bool {
        self.restricted.load(Ordering::Relaxed)
    }

    fn held_by_safe_mode(&self, id: &str) -> bool {
        lock(&self.safe).holds(id)
    }

    /// The note of the plugins running in the foreground, written again if it changed: none while
    /// the app is in the background or a question about it waits.
    fn note_live(&self) {
        let Some(store) = self.store.as_deref() else { return };
        let mut running: Vec<String> = self.hosts().iter().map(|h| h.id.clone()).collect();
        running.sort();
        if let Err(e) = lock(&self.safe).note(&package::ToonStorage, store, running) {
            log::warn!("the running plugins couldn't be noted: {e}");
        }
    }

    // ---- panels

    /// `host`'s panel is the one showing: any other closes (its plugin told so).
    pub(crate) fn claim_panel(&self, host: &Arc<HostShared>) {
        let was = lock(&self.panel).replace(Arc::clone(host));
        self.studio_gone(|id| id != host.id);
        if let Some(was) = was.filter(|was| !Arc::ptr_eq(was, host)) {
            let closed = was.registry().close_panel();
            if let Some(closed) = closed {
                was.post(json!({ "type": "panel_closed", "panel": closed }));
            }
        }
        self.bump();
    }

    /// `host`'s panel no longer shows.
    pub(crate) fn release_panel(&self, host: &Arc<HostShared>) {
        let mut slot = lock(&self.panel);
        if slot.as_ref().is_some_and(|h| Arc::ptr_eq(h, host)) {
            *slot = None;
        }
        drop(slot);
        self.studio_gone(|id| id == host.id);
        self.bump();
    }

    // ---- brush studios

    /// The studio opened last is over, if its plugin is one `of` names.
    fn studio_gone(&self, of: impl FnOnce(&str) -> bool) {
        let mut studio = lock(&self.studio);
        if studio.as_ref().is_some_and(|s| of(&s.plugin)) {
            *studio = None;
        }
    }

    /// The brush in hand may be another than the one the studio showing was opened on: the studio
    /// opens again on it if its engine made that too; if another was picked for the tool, it closes,
    /// as what it would change is no longer in hand (a tool taken up for a moment, an eraser, leaves
    /// it). So a studio doesn't show one brush, or that it has none, while another of its draws.
    fn studio_follows(&self, st: &crate::State) {
        let (brush, tool) = (st.editor.brush(), st.editor.tool());
        let (open, its_own) = {
            let mut studio = lock(&self.studio);
            let Some(open) = studio.as_mut() else { return };
            if open.brush.as_ref().is_some_and(|(_, id)| *id == brush.id) {
                return;
            }
            let its = engines::Binding::of(brush).and_then(|b| self.engines.studio_of(&b.key));
            let its_own = its.as_ref() == Some(&open.key);
            if !its_own && open.brush.as_ref().is_some_and(|(t, _)| *t != tool) {
                return;
            }
            open.brush = Some((tool, brush.id.clone()));
            (open.clone(), its_own)
        };
        match self.host(&open.plugin).filter(|_| its_own) {
            Some(host) => host.post(open.command(artwork::context_of(st))),
            None => self.close_panel(),
        }
        self.wake();
    }

    // ---- what the session tells

    /// The session's state as plugins were last told it is `st` (their own changes tell nothing).
    pub(crate) fn seen(&self, st: &crate::State) {
        let mut now = watched_of(st);
        let mut watched = lock(&self.watched);
        // (a press under way keeps its layers' change to tell as it ends)
        if st.editor.stroking() {
            now.revision = watched.revision;
        }
        *watched = now;
        drop(watched);
        *lock(&self.watched_ids) = st.editor.layer_ids();
    }

    /// The session's state `st` looked at after the interface's call: the events of what changed,
    /// to the plugins listening for them.
    pub(crate) fn notice_changes(&self, st: &crate::State) {
        self.studio_follows(st);
        let bits = self.listening.load(Ordering::Relaxed);
        if bits == 0 {
            return;
        }
        let mut now = watched_of(st);
        let mut watched = lock(&self.watched);
        // a press under way (a stroke, the transform tool's drag) changes its layers at every move:
        // told once, as it ends (each move of a drag starts again from the layers as the press found
        // them, and a plugin rewriting its keys at every move held the session as the finger moved)
        if st.editor.stroking() {
            now.revision = watched.revision;
        }
        let before = std::mem::replace(&mut *watched, now.clone());
        drop(watched);
        if before == now {
            return;
        }
        let mut tell: Vec<(PluginEvent, Value)> = Vec::new();
        if now.opens != before.opens {
            let (w, h) = st.editor.canvas_size();
            tell.push((PluginEvent::DocumentOpen, json!({ "width": w, "height": h })));
        } else {
            if now.strokes > before.strokes {
                tell.push((PluginEvent::StrokeEnd, json!({})));
            }
            if now.layers > before.layers {
                tell.push((PluginEvent::LayerAdd, json!({})));
            }
            // rows, layers or their settings (keys and effects among them) changed, also by undo
            if now.revision != before.revision {
                tell.push((PluginEvent::LayerChange, json!({ "revision": now.revision })));
            }
        }
        if now.colour != before.colour {
            tell.push((PluginEvent::ColourChange, json!({ "rgb": now.colour })));
        }
        if now.tool != before.tool {
            let tool = now.tool.map(commands::tool_label).unwrap_or_default();
            tell.push((PluginEvent::ToolChange, json!({ "tool": tool })));
        }
        if now.frame != before.frame {
            tell.push((PluginEvent::FrameChange, json!({ "frame": now.frame })));
        }
        if now.started > before.started {
            let tool = now.tool.map(commands::tool_label).unwrap_or_default();
            tell.push((PluginEvent::StrokeStart, json!({ "tool": tool })));
        }
        if now.layer_print != before.layer_print {
            // (also by undo; told as the layers next change)
            let ids = st.editor.layer_ids();
            let was = std::mem::replace(&mut *lock(&self.watched_ids), ids.clone());
            if now.opens == before.opens && bits & PluginEvent::LayerDelete.bit() != 0 {
                for gone in was.iter().filter(|id| !ids.contains(id)) {
                    tell.push((PluginEvent::LayerDelete, json!({ "id": gone })));
                }
            }
        }
        if now.painted != before.painted
            && let Some(id) = now.painted
        {
            tell.push((PluginEvent::LayerSelect, json!({ "id": id })));
        }
        if now.selection != before.selection {
            tell.push((PluginEvent::SelectionChange, json!({ "empty": !now.selection.1 })));
        }
        if now.brush != before.brush {
            let tool = now.tool.map(commands::tool_label).unwrap_or_default();
            tell.push((PluginEvent::BrushChange, json!({ "name": st.editor.brush().name, "tool": tool })));
        }
        if now.view != before.view {
            let [zoom, turn, x, y] = now.view;
            tell.push((
                PluginEvent::ViewChange,
                json!({ "zoom": zoom, "rotation": turn.to_degrees(), "x": x, "y": y }),
            ));
        }
        let hosts = self.hosts();
        for (event, fields) in tell.into_iter().filter(|(e, _)| bits & e.bit() != 0) {
            for host in &hosts {
                host.post_event(event, &fields);
            }
        }
    }

    /// `event` happened, with `fields` (made only if a plugin listens): each plugin listening told.
    fn tell(&self, event: PluginEvent, fields: impl FnOnce() -> Value) {
        if self.listening.load(Ordering::Relaxed) & event.bit() == 0 {
            return;
        }
        let fields = fields();
        for host in self.hosts() {
            host.post_event(event, &fields);
        }
    }

    /// Project `document` (its own id), called `name`, was saved: plugins listening are told.
    pub(crate) fn saved(&self, document: &str, name: &str) {
        self.tell(PluginEvent::DocumentSave, || json!({ "document": document, "name": name }));
    }

    /// Project `document` was left (closed, saved): plugins listening are told.
    pub(crate) fn closed(&self, document: &str) {
        self.tell(PluginEvent::DocumentClose, || json!({ "document": document }));
    }

    /// Something was exported from project `name`: the file at `path`, named `file_name`, of media
    /// type `mime` (a folder of them with `folder`). Each plugin listening is told, a copy of the
    /// file in its own folder (`exports/…`, `file`) for it to take; `kind` is `video`, `image`,
    /// `images` (a folder of pictures), `audio` or `document`.
    pub(crate) fn exported(&self, name: &str, path: &Path, file_name: &str, mime: &str, folder: bool) {
        if self.listening.load(Ordering::Relaxed) & PluginEvent::ExportDone.bit() == 0 {
            return;
        }
        let kind = match mime.split('/').next().unwrap_or_default() {
            _ if folder => "images",
            "video" => "video",
            "image" => "image",
            "audio" => "audio",
            _ => "document",
        };
        let (stem, extension) = match file_name.rsplit_once('.') {
            Some((stem, ext)) if !folder => (stem.to_owned(), ext.to_ascii_lowercase()),
            _ => (file_name.to_owned(), String::new()),
        };
        static NEXT: AtomicU64 = AtomicU64::new(1);
        for host in self.hosts().into_iter().filter(|h| h.events() & PluginEvent::ExportDone.bit() != 0) {
            let mut fields = json!({
                "kind": kind, "name": name, "file_name": stem, "extension": extension, "mime": mime,
            });
            if let (false, Some(store)) = (folder, self.store.as_deref()) {
                let n = NEXT.fetch_add(1, Ordering::Relaxed);
                let at = format!(
                    "{EXPORTS}/{}-{n}.{}",
                    crate::unix_now_ms(),
                    if extension.is_empty() { "bin" } else { &extension }
                );
                let to = store.join(&host.id).join(package::DATA).join(&at);
                let copied =
                    to.parent().is_some_and(|d| std::fs::create_dir_all(d).is_ok()) && std::fs::copy(path, &to).is_ok();
                if copied && let Some(f) = fields.as_object_mut() {
                    f.insert("file".into(), json!(at));
                }
            }
            host.post_event(PluginEvent::ExportDone, &fields);
        }
    }

    /// Keys pressed that the app's own keys don't use, offered to the plugins' bindings: the
    /// command bound to them run. The app's shortcut it is, for the interface to do its part; none
    /// if a plugin's command ran or no plugin bound them.
    pub(crate) fn key_press(&self, st: &mut crate::State, keys: &KeyCombo, now: f64) -> (bool, Option<Shortcut>) {
        let bound = self.hosts().iter().find_map(|h| {
            let registry = h.registry();
            registry.keys.iter().find(|k| k.keys == *keys).map(|k| k.command.clone())
        });
        let Some(command) = bound else { return (false, None) };
        if command.contains(':') {
            return (self.run_plugin_command(&command, Value::Null), None);
        }
        match commands::resolve(&command, &Value::Null) {
            Ok(commands::AppCommand::Shortcut(s)) => {
                if !commands::interface_only(s) {
                    commands::run(st, commands::AppCommand::Shortcut(s), now);
                }
                (true, Some(s))
            }
            Ok(other) => (commands::run(st, other, now), None),
            Err(_) => (false, None),
        }
    }

    /// A brush file named `file_name` handed to the brush engine of a plugin running that reads its
    /// ending: copied into the plugin's folder (`imported/`) and the plugin told. False if none
    /// reads it (the app takes it in itself).
    pub(crate) fn hand_brush_file(&self, bytes: &[u8], file_name: &str) -> bool {
        let ending =
            Path::new(file_name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if ending.is_empty() {
            return false;
        }
        let found = self.hosts().into_iter().find_map(|h| {
            let engine = h.registry().engines.iter().find(|e| e.accepts.contains(&ending)).map(|e| e.id.clone())?;
            Some((h, engine))
        });
        let (Some((host, engine)), Some(store)) = (found, self.store.as_deref()) else { return false };
        let path = format!("imported/{}", plain_file_name(file_name));
        let to = store.join(&host.id).join(package::DATA).join(&path);
        if package::write_whole(&to, bytes).is_err() {
            return false;
        }
        host.post(json!({ "type": "brush_file", "engine": engine, "name": file_name, "path": path }));
        true
    }

    /// The interface's colours as the plugins running set them: the first that sets each wins
    /// (gathered again only when something changed).
    pub(crate) fn look_now(&self) -> PluginLook {
        let generation = self.generation.load(Ordering::Relaxed);
        let mut cache = lock(&self.look_cache);
        if cache.0 == generation {
            return cache.1;
        }
        let mut look = PluginLook::default();
        for host in self.hosts() {
            let theirs = host.registry().look;
            look.accent = look.accent.or(theirs.accent);
            look.surround = look.surround.or(theirs.surround);
        }
        *cache = (generation, look);
        look
    }

    /// The values of the app's own features the plugins running hold (`app.hold`): when two hold
    /// the same, the first by id counts.
    pub(crate) fn held_now(&self) -> crate::app_values::Held {
        let generation = self.generation.load(Ordering::Relaxed);
        let mut cache = lock(&self.held_cache);
        if cache.0 == generation {
            return cache.1.clone();
        }
        let mut hosts = self.hosts();
        hosts.sort_by(|a, b| a.id.cmp(&b.id));
        let mut held: Vec<(String, i64)> = Vec::new();
        for host in hosts {
            for (key, value) in &host.registry().holds {
                if !held.iter().any(|(k, _)| k == key) {
                    held.push((key.clone(), *value));
                }
            }
        }
        let held = crate::app_values::Held::new(held);
        *cache = (generation, held.clone());
        held
    }

    /// The card of `p`, as it is now.
    fn info(&self, list: &Listed, p: &Kept) -> PluginInfo {
        let m = &p.manifest;
        let community = self.community(list, &m.id);
        let mut info = PluginInfo {
            id: m.id.clone(),
            name: m.name.clone(),
            description: m.description.clone(),
            version: m.version.clone(),
            author: m.author.clone(),
            author_url: m.author_url.clone(),
            repo: m.repo.clone(),
            bundled: !community,
            on: p.on,
            problem: p.problem.clone(),
            access: if community { OUTSIDE_ACCESS } else { BUNDLED_ACCESS }.to_owned(),
            adds: Vec::new(),
            settings: Vec::new(),
            actions: Vec::new(),
        };
        if p.on
            && let Some(host) = self.host(&m.id)
        {
            let r = host.registry();
            info.settings = r.settings.clone();
            info.actions = r.menu_items.iter().map(|i| i.action.clone()).collect();
            let count = |n: usize, one: &str, many: &str| match n {
                0 => None,
                1 => Some(format!("a {one}")),
                n => Some(format!("{n} {many}")),
            };
            info.adds.extend(count(r.commands.len(), "command", "commands"));
            info.adds.extend(count(
                r.menu_items.iter().filter(|i| i.action.place != PluginPlace::Card).count(),
                "menu item",
                "menu items",
            ));
            info.adds.extend(count(r.filters.len(), "filter", "filters"));
            info.adds.extend(count(r.keys.len(), "key", "keys"));
            if !r.holds.is_empty() {
                let keys: Vec<&str> = r.holds.iter().map(|(k, _)| k.as_str()).collect();
                info.adds.push(format!("holds {}", keys.join(", ")));
            }
            for e in &r.engines {
                let endings: Vec<String> = e.accepts.iter().map(|a| format!(".{a}")).collect();
                info.adds.push(format!("a brush engine for {} files", endings.join(", ")));
            }
            // the brush engines behind its door, and its card's actions
            for (_, engines) in self.engines.engines().into_iter().filter(|(id, _)| *id == m.id) {
                for e in engines {
                    let endings: Vec<String> = e.accepts.iter().map(|a| format!(".{a}")).collect();
                    info.adds.push(format!("a brush engine for {} files", endings.join(", ")));
                }
            }
            info.actions.extend(p.card.actions.iter().map(|a| PluginAction {
                key: format!("{}.{}", m.id, a.key),
                label: a.label.clone(),
                place: PluginPlace::Card,
            }));
            if r.look != PluginLook::default() {
                info.adds.push("the interface's colours".to_owned());
            }
            let events = host.events();
            if events != 0 {
                let names: Vec<&str> =
                    PluginEvent::ALL.into_iter().filter(|e| events & e.bit() != 0).map(PluginEvent::name).collect();
                info.adds.push(format!("listens for {}", names.join(", ")));
            }
        } else {
            // off: its settings as it last gave them (or as its manifest does), at the values kept
            info.settings = api::Kept::read(self.store.as_deref(), &m.id).settings_of(&m.id, &m.settings);
        }
        // its card's folders and switches, on or off
        if !p.card.folders.is_empty() {
            let grants = self.store.as_deref().map(|s| folders::grants(s, &m.id)).unwrap_or_default();
            info.settings.extend(p.card.folders.iter().map(|f| PluginSetting::Folder {
                key: format!("{}.{}", m.id, f.key),
                label: f.label.clone(),
                chosen: grants.get(&f.key).map(|g| g.label.clone()),
            }));
        }
        if !p.card.switches.is_empty() {
            let kept = self.kept_settings(&m.id);
            info.settings.extend(p.card.switches.iter().map(|c| PluginSetting::Switch {
                key: format!("{}.{}", m.id, c.key),
                label: c.label.clone(),
                on: kept.get(&c.key).and_then(Value::as_bool).unwrap_or(c.on),
            }));
        }
        // the folders it asked for and was granted, its jobs, then its Network switch, last
        let controls: Vec<String> = p.card.folders.iter().map(|f| f.key.clone()).collect();
        info.settings.extend(self.granted_rows(&m.id, &controls));
        info.settings.extend(work::job_rows(&m.id));
        info.settings.extend(self.network_row(&m.id, &m.network));
        info
    }

    /// Plugin `id`'s settings' values as kept: as it runs, or as kept for it.
    fn kept_settings(&self, id: &str) -> serde_json::Map<String, Value> {
        match self.host(id) {
            Some(host) => {
                let kept = host.kept.lock().map(|mut k| {
                    k.again(self.store.as_deref(), id);
                    k.settings.clone()
                });
                kept.unwrap_or_default()
            }
            None => api::Kept::read(self.store.as_deref(), id).settings,
        }
    }

    /// The values of plugin `id`'s card's controls, by their keys: each folder whether one is
    /// picked, each switch on or off (`settings.get` answers them beside its own settings).
    pub(crate) fn card_values(&self, id: &str) -> serde_json::Map<String, Value> {
        let card = self.listed().files.iter().find(|p| p.manifest.id == id).map(|p| p.card.clone());
        let Some(card) = card else { return serde_json::Map::new() };
        let mut values = serde_json::Map::new();
        if !card.folders.is_empty() {
            let grants = self.folder_grants(id);
            for f in &card.folders {
                values.insert(f.key.clone(), Value::Bool(grants.get(&f.key).is_some()));
            }
        }
        if !card.switches.is_empty() {
            let kept = self.kept_settings(id);
            for c in &card.switches {
                values.insert(c.key.clone(), Value::Bool(kept.get(&c.key).and_then(Value::as_bool).unwrap_or(c.on)));
            }
        }
        values
    }

    /// The projects as plugins reach them, if the app gave its library.
    pub(crate) fn projects(&self) -> Option<documents::Projects> {
        let library = lock(&self.projects).clone()?;
        let session = self.app.session().map(|s| Arc::downgrade(&s));
        Some(documents::Projects { library, session })
    }

    /// The folders granted to plugin `id` (its card's folder controls with a folder picked, by their
    /// keys).
    pub(crate) fn folder_grants(&self, id: &str) -> craft_plugin_host::folders::Grants {
        self.store.as_deref().map(|s| folders::grants(s, id)).unwrap_or_default()
    }

    /// The app's way into folders outside it: the platform's, else (the desktop) plain paths.
    pub(crate) fn folder_access(&self) -> Option<Arc<dyn craft_plugin_host::folders::FolderAccess>> {
        if let Some(access) = lock(&self.folder_access).clone() {
            return Some(Arc::new(folders::Platform(access)));
        }
        if cfg!(target_os = "android") { None } else { Some(Arc::new(craft_plugin_host::folders::PlainFolderAccess)) }
    }

    /// Folder control `key` (`<plugin id>.<key>`) of a plugin kept: its plugin, its short key.
    fn folder_control(&self, key: &str) -> Option<(String, String)> {
        let (id, short) = key.rsplit_once('.')?;
        let list = self.listed();
        let p = list.files.iter().find(|p| p.manifest.id == id)?;
        p.card.folders.iter().any(|f| f.key == short).then(|| (id.to_owned(), short.to_owned()))
    }

    /// The import of `bytes` as `package`: kept, listed, its older copy stopped. The refusal if it
    /// couldn't be.
    /// With `restart`, one that was running starts again as the new file.
    fn take_in(&self, package: package::Package, restart: bool) -> Result<String, package::Refusal> {
        let store = self.store.clone().ok_or(package::Refusal::NotKept)?;
        let id = package.manifest.id.clone();
        {
            let list = self.listed();
            if let Some(here) = list.files.iter().find(|p| p.manifest.id == id)
                && package::version_is_older(&package.manifest.version, &here.manifest.version)
            {
                return Err(package::Refusal::NewerInstalled);
            }
        }
        let was_on = self.listed().files.iter().any(|p| p.manifest.id == id && p.on);
        self.take_off(&id);
        if !package::keep(&store, &package) {
            if was_on && restart {
                self.start(&id);
            }
            return Err(package::Refusal::NotKept);
        }
        let mut list = self.listed();
        let card = card::read(&package.text).unwrap_or_default();
        let kept = Kept { manifest: package.manifest, card, on: was_on, problem: None };
        match list.files.iter_mut().find(|p| p.manifest.id == id) {
            Some(slot) => *slot = kept,
            None => {
                // (new here: off, whatever a file that couldn't be read says of it)
                if let Some(since) = &mut list.on_unread {
                    since.insert(id.clone());
                }
                list.files.push(kept);
                list.files.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
            }
        }
        self.keep_on(&mut list);
        drop(list);
        if was_on && restart {
            self.start(&id);
        }
        self.bump();
        Ok(id)
    }
}

/// The theme Settings picks (`light` or not) with a plugin's `accent` (`ui.look`; none, the theme as
/// it is), for the interfaces to draw with.
#[uniffi::export]
pub fn plugin_theme(light: bool, accent: Option<u32>) -> crate::chrome::Theme {
    let mut theme = *crate::chrome::theme_of(light);
    if let Some(accent) = accent {
        shade_accent(&mut theme, accent & 0xFF_FFFF);
    }
    theme
}

/// `theme` with `accent` as its accent: the accent itself, and its shades over the theme's ground as
/// the dark theme shades its own (63 % for the chosen and second shade, 38 % for the third, the
/// highlight and a selected row).
pub(crate) fn shade_accent(theme: &mut crate::chrome::Theme, accent: u32) {
    let ground = theme.background0;
    let second = crate::chrome::over(accent, 0.63, ground);
    let third = crate::chrome::over(accent, 0.38, ground);
    theme.accent1 = accent;
    theme.accent2 = second;
    theme.accent3 = third;
    theme.chosen = second;
    theme.highlight = third;
    theme.loop_highlight = third;
    theme.row_selected = third;
}

/// A brush studio opened: the action that opens it (its key, its plugin and its name there) and the
/// tool and the brush in hand it was opened on (its id).
#[derive(Clone, Debug)]
struct StudioOpen {
    key: String,
    plugin: String,
    short: String,
    brush: Option<(crate::editor::Tool, String)>,
}

impl StudioOpen {
    /// The message that runs its action, `context` its arguments.
    fn command(&self, context: Value) -> Value {
        json!({ "type": "command", "command": format!("{}:{}", self.plugin, self.short), "args": context })
    }
}

/// What plugins watch of `st`.
fn watched_of(st: &crate::State) -> Watched {
    let e = &st.editor;
    Watched {
        opens: st.opens,
        // (the view's moves and playback's steps change no layer)
        revision: e.heard_revision(),
        strokes: e.strokes_kept(),
        layers: e.layers_count(),
        colour: e.colour().rgb_hex(),
        tool: Some(e.tool()),
        frame: e.frame(),
        started: e.strokes_started(),
        layer_print: e.layer_print(),
        painted: e.painted_layer_id(),
        selection: (e.selection_changes(), e.has_selection()),
        brush: e.brush().id.clone(),
        view: {
            let view = e.view();
            let corner = view.to_screen().apply(tooncraft_engine::geom::Vec2::ZERO);
            [view.zoom(), view.rotation(), corner.x, corner.y]
        },
    }
}

#[uniffi::export]
impl Plugins {
    /// The plugins kept in folder `dir`, with those the app comes with.
    #[uniffi::constructor]
    pub fn new(dir: String) -> Arc<Plugins> {
        let dir = PathBuf::from(dir);
        // the engine plugins run on: the compiler where it is built in (64-bit Android and the
        // desktop) and starts, else the interpreter; the interpreter when asked for
        // (CRAFT_PLUGIN_ENGINE=interpreter)
        let interpreter = std::env::var("CRAFT_PLUGIN_ENGINE").is_ok_and(|e| e.trim() == "interpreter");
        runtime::prefer(if interpreter { runtime::EngineKind::Interpreter } else { runtime::EngineKind::Compiler });
        // plugins' compiled code, kept beside them (made once, not at every start)
        if let Some(parent) = dir.parent() {
            runtime::set_cache_dir(parent.join("plugin-code"));
        }
        let started = std::time::Instant::now();
        let plugins = Plugins::kept_in(Some(dir), bundled::BUNDLED);
        plugins.use_core_files(bundled::BUNDLED);
        // (on the thread starting the app: the files read and checked; nothing compiled here)
        log::info!("plugins ready in {} ms, {} running", started.elapsed().as_millis(), plugins.running_count());
        plugins
    }

    /// The projects screen opened: plugins listening are told (`gallery.open`); once each is done
    /// (five minutes at most), if they brought projects in or changed them, the screen is told to
    /// look again ([`Plugins::take_gallery_changed`], the app woken).
    pub fn gallery_opened(&self) {
        let listening: Vec<Arc<HostShared>> =
            self.hosts().into_iter().filter(|h| h.events() & PluginEvent::GalleryOpen.bit() != 0).collect();
        if listening.is_empty() {
            return;
        }
        let library = lock(&self.projects).clone();
        let looked = |l: &Option<Arc<crate::library::ProjectLibrary>>| {
            l.as_ref().map(|l| l.documents().into_iter().map(|d| (d.document, d.revision)).collect::<Vec<_>>())
        };
        let before = looked(&library);
        for host in &listening {
            host.post_event(PluginEvent::GalleryOpen, &json!({}));
        }
        let (me, changed) = (self.me.clone(), Arc::clone(&self.gallery_changed));
        let waited = std::thread::Builder::new().name("gallery open".into()).spawn(move || {
            let until = std::time::Instant::now() + GALLERY_WAIT;
            while listening.iter().any(|h| !h.idle() && !h.has_ended()) && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            if looked(&library) != before {
                changed.store(true, Ordering::Relaxed);
                if let Some(plugins) = me.upgrade() {
                    plugins.wake();
                }
            }
        });
        if waited.is_err() {
            log::warn!("the plugins' gallery.open couldn't be waited for");
        }
    }

    /// Whether plugins brought projects in or changed them since this was last asked: the projects
    /// screen looks again.
    pub fn take_gallery_changed(&self) -> bool {
        self.gallery_changed.swap(false, Ordering::Relaxed)
    }

    /// The projects screen's library, which plugins reach the projects through (`gallery.list`,
    /// `document.export`, `gallery.import`).
    pub fn use_project_library(&self, library: Arc<crate::library::ProjectLibrary>) {
        *lock(&self.projects) = Some(library);
    }

    /// Every plugin's card, by id.
    pub fn plugins(&self) -> Vec<PluginInfo> {
        let list = self.listed();
        list.files.iter().map(|p| self.info(&list, p)).collect()
    }

    /// The plugins the app comes with that were removed, in the order it comes with them: what the
    /// Plugins page offers to restore.
    pub fn removed_core(&self) -> Vec<RemovedCore> {
        let list = self.listed();
        let gone = |id: &str| list.added.contains(id) && !list.files.iter().any(|p| p.manifest.id == id);
        self.core.iter().filter(|(_, c)| gone(&c.id)).map(|(_, c)| c.clone()).collect()
    }

    /// Restores plugin `id`, which the app comes with and which was removed: the app's own file of
    /// it added again, off, as it first came. What to say if it couldn't be.
    pub fn restore_core(&self, id: String) -> Option<String> {
        let at = self.core.iter().find(|(_, c)| c.id == id).map(|(at, _)| *at);
        match at.and_then(|at| self.core_files.get()?.get(at)) {
            Some((_, bytes)) => self.install(bytes.to_vec()),
            None => Some("This plugin isn't one the app comes with.".to_owned()),
        }
    }

    /// Moves on whenever the list, a card, a panel or the look changes: read them again then.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    /// What plugin file `bytes` is, for the screen asking whether to import it.
    pub fn inspect(&self, bytes: Vec<u8>) -> PluginOffer {
        match package::read_package(&bytes) {
            Ok(package) => {
                let m = &package.manifest;
                let mut message = format!(
                    "Version {} by {} (as the plugin says; not checked). {FULL_ACCESS_SENTENCE}",
                    m.version, m.author
                );
                let outside = !self.shipped.apps_own(&m.id, Some(&m.digest));
                if outside && self.is_restricted() {
                    message.push_str(RESTRICTED_OFFER);
                }
                PluginOffer { name: m.name.clone(), message, refused: None }
            }
            Err(refusal) => PluginOffer {
                name: String::new(),
                message: String::new(),
                refused: Some(package::refusal_text(refusal)),
            },
        }
    }

    /// Imports plugin file `bytes`: kept, on its card (off, or as its older copy was). None when it
    /// went in; why not, if it didn't.
    pub fn install(&self, bytes: Vec<u8>) -> Option<String> {
        let started = std::time::Instant::now();
        let outcome = package::read_package(&bytes).and_then(|package| self.take_in(package, true));
        match outcome {
            Ok(id) => {
                log::info!("a plugin was imported: {id} in {} ms", started.elapsed().as_millis());
                None
            }
            Err(refusal) => {
                log::info!("a plugin file was refused: {refusal:?}");
                Some(package::refusal_text(refusal))
            }
        }
    }

    /// Imports the plugin file at `path` (read if it is a plain file of a size worth reading), as
    /// [`Plugins::install`] does: none when it went in, else why not.
    pub fn install_path(&self, path: String) -> Option<String> {
        match package::read_plugin_file(std::path::Path::new(&path)) {
            Some(bytes) => self.install(bytes),
            None => Some(package::refusal_text(package::Refusal::NotAPlugin)),
        }
    }

    /// What the plugin file at `path` is, as [`Plugins::inspect`] says.
    pub fn inspect_path(&self, path: String) -> PluginOffer {
        match package::read_plugin_file(std::path::Path::new(&path)) {
            Some(bytes) => self.inspect(bytes),
            None => PluginOffer {
                name: String::new(),
                message: String::new(),
                refused: Some(package::refusal_text(package::Refusal::NotAPlugin)),
            },
        }
    }

    /// Removes plugin `id` with all it kept. False if it couldn't be (it stays on the page).
    pub fn remove(&self, id: String) -> bool {
        self.take_off(&id);
        let Some(store) = self.store.clone() else { return false };
        if !package::forget(&store, &id) {
            return false;
        }
        let mut list = self.listed();
        list.files.retain(|p| p.manifest.id != id);
        list.restricted_on.remove(&id);
        self.keep_on(&mut list);
        drop(list);
        self.bump();
        true
    }

    /// Turns plugin `id` on or off, kept for the next start. Why it couldn't go on, if it couldn't.
    pub fn set_on(&self, id: String, on: bool) -> Option<String> {
        crate::applog::work::told("plugin", false, &format!("plugin {id} turned {}", if on { "on" } else { "off" }));
        {
            let mut list = self.listed();
            let Some(p) = list.files.iter_mut().find(|p| p.manifest.id == id) else {
                return Some("This plugin isn't here any more.".to_owned());
            };
            p.on = on;
            p.problem = None;
            if !on {
                list.restricted_on.remove(&id);
            }
            self.keep_on(&mut list);
        }
        if on {
            // asked about: no longer held by safe mode
            if let Some(held) = lock(&self.safe).offer.as_mut() {
                held.retain(|h| *h != id);
            }
            self.start(&id);
        } else {
            self.take_off(&id);
        }
        self.bump();
        let list = self.listed();
        list.files.iter().find(|p| p.manifest.id == id).and_then(|p| p.problem.clone())
    }

    /// A setting on a card set to on or off.
    pub fn set_switch(&self, key: String, on: bool) -> bool {
        // a plugin's Network switch, or one of its jobs
        if reach::network_of_key(&key).is_some() {
            return self.set_network(&key, on).is_some();
        }
        if work::job_of_key(&key).is_some() {
            let there = work::job_switched(&key, on);
            self.bump();
            return there;
        }
        self.set_setting(&key, &Value::Bool(on)).is_some()
    }

    /// A slider on a card set: the value it took.
    pub fn set_slider(&self, key: String, value: f32) -> Option<f32> {
        self.set_setting(&key, &json!(value)).and_then(|v| v.as_f64()).map(|v| v as f32)
    }

    /// A colour on a card set (`0xRRGGBB`).
    pub fn set_colour(&self, key: String, rgb: u32) -> bool {
        self.set_setting(&key, &json!(rgb)).is_some()
    }

    /// The rows the plugins running put in `place`.
    pub fn actions_in(&self, place: PluginPlace) -> Vec<PluginAction> {
        self.hosts()
            .iter()
            .flat_map(|h| {
                h.registry()
                    .menu_items
                    .iter()
                    .filter(|m| m.action.place == place)
                    .map(|m| m.action.clone())
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// A plugin's row `key` tapped: what it runs is run (a plugin's command is told the row, drawing,
    /// layer and frame selected). False if it is no plugin's row.
    pub fn run_action(&self, key: String) -> bool {
        // its card's action: sent to it as a command of its own
        let card_action = key.rsplit_once('.').and_then(|(id, short)| {
            let list = self.listed();
            let p = list.files.iter().find(|p| p.manifest.id == id)?;
            p.card.actions.iter().any(|a| a.key == short).then(|| (id.to_owned(), short.to_owned()))
        });
        if let Some((id, short)) = card_action {
            let Some(host) = self.host(&id) else { return false };
            let is_studio = self
                .engines
                .engines()
                .iter()
                .any(|(_, engines)| engines.iter().any(|e| e.studio.as_ref() == Some(&key)));
            let action = StudioOpen { plugin: id, short, brush: self.app.brush_in_hand(), key };
            host.post(action.command(self.side.artwork.context()));
            if is_studio {
                *lock(&self.studio) = Some(action);
            } else {
                // (another of its panels may show in the studio's place)
                self.studio_gone(|id| id == action.plugin);
            }
            host.mark_dirty();
            self.wake();
            return true;
        }
        let found = self.hosts().into_iter().find_map(|h| {
            let command = h.registry().menu_items.iter().find(|m| m.action.key == key).map(|m| m.command.clone())?;
            Some((h, command))
        });
        let Some((host, command)) = found else { return false };
        let context = self.side.artwork.context();
        let ran = if command.contains(':') {
            self.run_plugin_command(&command, context)
        } else {
            self.run_command(command, String::new())
        };
        host.mark_dirty();
        self.wake();
        ran
    }

    /// The panel a plugin shows, if one does.
    pub fn panel(&self) -> Option<PluginPanel> {
        let host = lock(&self.panel).clone()?;
        let registry = host.registry();
        registry.panel.as_ref().map(|p| p.shows.clone())
    }

    /// Row `row` of the panel showing touched with `value`: shown at once, and its plugin told (a
    /// filter's Apply runs the filter). False if no panel shows or the row takes no touch.
    pub fn panel_touched(&self, row: u32, value: f32) -> bool {
        let Some(host) = lock(&self.panel).clone() else { return false };
        let row = row as usize;
        let told = {
            let mut registry = host.registry();
            let Some(panel) = registry.panel.as_mut() else { return false };
            let Some(value) = panel::touched(&panel.shows, row, value) else { return false };
            panel.shows = panel::with_value(panel.shows.clone(), row, value);
            (panel.id.clone(), panel.keys.get(row).cloned().flatten(), value, panel.filter.clone(), panel.shows.clone())
        };
        let (id, key, value, filter, shows) = told;
        match filter {
            Some(filter) => self.filter_touched(&host, &filter, key.as_deref(), &shows),
            None => host.post(json!({ "type": "panel", "panel": id, "row": row, "key": key, "value": value })),
        }
        self.bump();
        true
    }

    /// The panel showing closed by the person: its plugin told.
    pub fn close_panel(&self) {
        self.studio_gone(|_| true);
        let Some(host) = lock(&self.panel).take() else { return };
        let closed = {
            let mut registry = host.registry();
            // (a filter's panel tells its plugin nothing)
            let rows = registry.panel.take().filter(|p| p.filter.is_none()).map(|p| p.id);
            let drawn = registry.drawn.take().map(|d| d.asked.id);
            let web = registry.web.take().map(|w| w.asked.id);
            rows.or(drawn).or(web)
        };
        if let Some(closed) = closed {
            host.post(json!({ "type": "panel_closed", "panel": closed }));
        }
        self.bump();
    }

    /// The filters the plugins running offer.
    pub fn filters(&self) -> Vec<PluginFilterInfo> {
        let names: Vec<(String, String)> =
            self.listed().files.iter().map(|p| (p.manifest.id.clone(), p.manifest.name.clone())).collect();
        self.hosts()
            .iter()
            .flat_map(|h| {
                let plugin = names.iter().find(|(id, _)| *id == h.id).map(|(_, n)| n.clone()).unwrap_or_default();
                h.registry()
                    .filters
                    .iter()
                    .map(|f| PluginFilterInfo { key: f.key.clone(), label: f.label.clone(), plugin: plugin.clone() })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Filter `key`'s panel shown: its settings, where it goes (the selected layer, or every
    /// layer on the current frame) and Apply. False if no plugin running offers it.
    pub fn open_filter(&self, key: String) -> bool {
        let Some(host) = self.hosts().into_iter().find(|h| h.registry().filters.iter().any(|f| f.key == key)) else {
            return false;
        };
        let shown = {
            let registry = host.registry();
            let Some(filter) = registry.filters.iter().find(|f| f.key == key) else { return false };
            let mut keys = Vec::new();
            let mut rows = Vec::new();
            for s in &filter.settings {
                let short = s.key().rsplit('.').next().map(str::to_owned);
                match s {
                    PluginSetting::Switch { label, on, .. } => {
                        rows.push(PanelRow::Switch { label: label.clone(), on: *on })
                    }
                    PluginSetting::Slider { label, least, most, step, value, unit, .. } => {
                        rows.push(PanelRow::Slider {
                            label: label.clone(),
                            least: *least,
                            most: *most,
                            step: *step,
                            value: *value,
                            unit: unit.clone(),
                        })
                    }
                    PluginSetting::Colour { label, rgb, .. } => {
                        rows.push(PanelRow::Colours { label: label.clone(), colours: vec![*rgb], chosen: Some(0) });
                    }
                    // (a filter's settings are rows of its panel: no folders)
                    PluginSetting::Folder { .. } => continue,
                }
                keys.push(short);
            }
            rows.push(PanelRow::Choice {
                label: "Apply to".to_owned(),
                options: vec!["Selected Layer".to_owned(), "Whole Frame".to_owned()],
                chosen: 0,
            });
            keys.push(Some(FILTER_TARGET.to_owned()));
            rows.push(PanelRow::Button { label: "Apply".to_owned() });
            keys.push(Some(FILTER_APPLY.to_owned()));
            host::ShownPanel {
                id: filter.id.clone(),
                keys,
                shows: PluginPanel::of_rows(filter.label.clone(), rows),
                filter: Some(key),
            }
        };
        host.registry().panel = Some(shown);
        self.studio_gone(|_| true);
        self.claim_panel(&host);
        self.wake();
        true
    }

    /// The app's commands plugins ran that only the interface can do, in order, for it to do as its
    /// own keys do them.
    pub fn take_commands(&self) -> Vec<Shortcut> {
        std::mem::take(&mut *lock(&self.commands_queue))
    }

    /// Every command there is to run: the app's, then those of the plugins running.
    pub fn commands(&self) -> Vec<CommandInfo> {
        let mut listed: Vec<CommandInfo> = self
            .side
            .commands
            .list()
            .into_iter()
            .map(|c| CommandInfo { name: c.name, label: c.label, group: c.group, args: c.args })
            .collect();
        for host in self.hosts() {
            let registry = host.registry();
            listed.extend(registry.commands.iter().map(|c| CommandInfo {
                name: c.name.clone(),
                label: c.label.clone(),
                group: c.group.clone(),
                args: Vec::new(),
            }));
        }
        listed
    }

    /// Runs command `name` with `args` (JSON text; empty for none): a plugin's is sent to it, the
    /// app's done on the session (one only the interface can do queued for it). False if there's no
    /// such command or its arguments make no sense.
    pub fn run_command(&self, name: String, args: String) -> bool {
        let args: Value = if args.trim().is_empty() {
            Value::Null
        } else {
            match serde_json::from_str(&args) {
                Ok(args) => args,
                Err(_) => return false,
            }
        };
        if name.contains(':') {
            return self.run_plugin_command(&name, args);
        }
        match self.side.commands.run(None, &name, &args) {
            Ok(answer) => answer.get("done").and_then(Value::as_bool).unwrap_or(true),
            Err(_) => false,
        }
    }

    /// The interface's colours as plugins set them.
    pub fn look(&self) -> PluginLook {
        self.look_now()
    }

    /// The endings of the brush files the brush engines of the plugins running read: those they
    /// registered, and those behind their brush engine doors.
    pub fn brush_endings(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .hosts()
            .iter()
            .flat_map(|h| h.registry().engines.iter().flat_map(|e| e.accepts.clone()).collect::<Vec<_>>())
            .collect();
        out.extend(self.engines.engines().into_iter().flat_map(|(_, engines)| engines).flat_map(|e| e.accepts));
        out.sort();
        out.dedup();
        out
    }

    /// The app's way to do what plugins ask that only it can (see [`PluginPlatform`]).
    pub fn use_platform(&self, platform: Arc<dyn PluginPlatform>) {
        *lock(&self.platform) = Some(platform);
    }

    /// The file picked for plugin `plugin`'s request `request` (none: cancelled): copied into the
    /// plugin's folder (`picked/`) and the plugin told.
    pub fn file_picked(&self, plugin: String, request: u64, name: String, bytes: Option<Vec<u8>>) {
        let Some(host) = self.host(&plugin) else { return };
        let mut files = Vec::new();
        if let (Some(bytes), Some(store)) = (bytes, self.store.as_deref()) {
            let path = format!("picked/{}", plain_file_name(&name));
            let to = store.join(&plugin).join(package::DATA).join(&path);
            if package::write_whole(&to, &bytes).is_ok() {
                files.push(json!({ "name": name, "path": path }));
            }
        }
        host.post(json!({ "type": "picked", "request": request, "files": files }));
    }

    /// The platform's way into the folders picked for plugins (Android's document trees; the
    /// desktop reaches plain paths without one).
    pub fn use_folder_access(&self, access: Arc<dyn folders::FolderAccess>) {
        *lock(&self.folder_access) = Some(access);
    }

    /// A plugin's folder control `key` tapped: the platform's folder picker shown for it. False if
    /// it is no folder control, or the app can't show a picker.
    pub fn choose_folder(&self, key: String) -> bool {
        if self.folder_control(&key).is_none() && reach::granted_of(&key).is_none() {
            return false;
        }
        self.platform().is_some_and(|p| p.pick_folder(key))
    }

    /// The folder picked for folder control `key`: at `location` (what the platform's access reads:
    /// a document tree's address, a path), called `label` on the card; none: cancelled. Kept for
    /// the plugin alone; a plugin running is told (`{"type": "folder", "key", "label"}`).
    pub fn folder_picked(&self, key: String, location: Option<String>, label: String) -> bool {
        // a folder the plugin asked for, picked again on its card
        if reach::granted_of(&key).is_some() {
            return location.is_some_and(|location| self.regrant_folder(&key, &location, &label));
        }
        let Some((id, short)) = self.folder_control(&key) else { return false };
        let (Some(location), Some(store)) = (location, self.store.as_deref()) else { return false };
        if location.is_empty() || !folders::choose(store, &id, &short, Some((location, label))) {
            return false;
        }
        if let Some(host) = self.host(&id) {
            host.post(json!({ "type": "setting", "key": short, "value": true }));
        }
        self.bump();
        true
    }

    /// The folder picked for folder control `key` taken back: the plugin no longer reaches it.
    pub fn forget_folder(&self, key: String) -> bool {
        if reach::granted_of(&key).is_some() {
            return self.revoke_folder(&key);
        }
        let Some((id, short)) = self.folder_control(&key) else { return false };
        let Some(store) = self.store.as_deref() else { return false };
        let done = folders::choose(store, &id, &short, None);
        if let Some(host) = self.host(&id) {
            host.post(json!({ "type": "setting", "key": short, "value": false }));
        }
        self.bump();
        done
    }

    /// Whether Restricted mode is on: plugins from outside the app don't run.
    pub fn restricted(&self) -> bool {
        self.is_restricted()
    }

    /// Turns Restricted mode on or off, kept for the next start. On, every plugin from outside the
    /// app stops at once (what each had set kept); off, those that were on start again. False if it
    /// couldn't be written down (it is as asked meanwhile).
    pub fn set_restricted(&self, on: bool) -> bool {
        let kept = self.store.as_deref().is_none_or(|store| write_restricted(store, on));
        self.restricted.store(on, Ordering::Relaxed);
        let ids: Vec<String> = {
            let list = self.listed();
            list.files.iter().filter(|p| self.community(&list, &p.manifest.id)).map(|p| p.manifest.id.clone()).collect()
        };
        if on {
            for id in ids {
                let running = self.host(&id).is_some();
                if running {
                    self.take_off(&id);
                }
                let mut list = self.listed();
                let was_on = list.files.iter().any(|p| p.manifest.id == id && p.on);
                if was_on || running {
                    list.restricted_on.insert(id.clone());
                }
                let held = list_holds(&list.restricted_on, &id);
                if let Some(p) = list.files.iter_mut().find(|p| p.manifest.id == id)
                    && (p.on || held)
                {
                    p.on = false;
                    p.problem = Some(RESTRICTED_NOTE.to_owned());
                }
            }
        } else {
            let was_on = std::mem::take(&mut self.listed().restricted_on);
            for id in ids {
                {
                    let mut list = self.listed();
                    let Some(p) = list.files.iter_mut().find(|p| p.manifest.id == id) else { continue };
                    if p.problem.as_deref() == Some(RESTRICTED_NOTE) {
                        p.problem = None;
                    }
                    if was_on.contains(&id) {
                        p.on = true;
                    }
                }
                if was_on.contains(&id) {
                    self.start(&id);
                }
            }
        }
        let mut list = self.listed();
        self.keep_on(&mut list);
        drop(list);
        self.bump();
        kept
    }

    /// What turning Restricted mode off asks first.
    pub fn full_access_warning(&self) -> String {
        FULL_ACCESS_WARNING.to_owned()
    }

    /// What to ask on this start, if the app last ended in the foreground with plugins running:
    /// whether to start with them off. Until it's answered, they don't start.
    pub fn safe_mode_offer(&self) -> Option<SafeModeOffer> {
        let ids = lock(&self.safe).offer.clone()?;
        let names: Vec<String> = {
            let list = self.listed();
            ids.iter()
                .filter_map(|id| list.files.iter().find(|p| p.manifest.id == *id).map(|p| p.manifest.name.clone()))
                .collect()
        };
        let message = craft_plugin_host::trust::safe_mode_question(&package::app(), &names);
        Some(SafeModeOffer { ids, names, message })
    }

    /// The answer to [`Plugins::safe_mode_offer`]: `turn_off` switches those plugins off, else they
    /// start as usual.
    pub fn answer_safe_mode(&self, turn_off: bool) {
        let Some(ids) = lock(&self.safe).offer.take() else { return };
        for id in ids {
            if turn_off {
                let mut list = self.listed();
                if let Some(p) = list.files.iter_mut().find(|p| p.manifest.id == id) {
                    p.on = false;
                }
                self.keep_on(&mut list);
            } else if self.listed().files.iter().any(|p| p.manifest.id == id && p.on) {
                self.start(&id);
            }
        }
        self.note_live();
        self.bump();
    }

    /// The app came to the foreground (`true`), or went to the background or is closing as it
    /// should (`false`): the note safe mode reads is kept, or cleared.
    pub fn set_foreground(&self, foreground: bool) {
        lock(&self.safe).foreground = foreground;
        self.note_live();
    }

    /// Every plugin stopped, as the app closes: each told, and given a moment (half a second at
    /// most, all told) to end, so what it was writing is written.
    pub fn stop_all(&self) {
        let hosts = self.hosts();
        for host in &hosts {
            self.take_off(&host.id);
        }
        let until = std::time::Instant::now() + std::time::Duration::from_millis(500);
        while hosts.iter().any(|h| !h.has_ended()) && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        self.set_foreground(false);
    }

    /// What it would say on a card of a plugin file named as the app's own, for the tests and the
    /// log: how many plugins run.
    pub fn running_count(&self) -> u32 {
        u32::try_from(self.hosts().len()).unwrap_or(u32::MAX)
    }
}

/// The key of a filter panel's target choice, and of its Apply.
const FILTER_TARGET: &str = "target";
const FILTER_APPLY: &str = "apply";

fn list_holds(set: &HashSet<String>, id: &str) -> bool {
    set.contains(id)
}

/// A picked file's name made plain enough to keep.
fn plain_file_name(name: &str) -> String {
    let plain: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '_' }).collect();
    let plain: String = plain.trim_start_matches('.').chars().take(100).collect();
    if package::safe_path(&plain) { plain } else { "picked".to_owned() }
}

impl Plugins {
    /// A setting kept under `key` set to `value`, kept and its plugin told.
    fn set_setting(&self, key: &str, value: &Value) -> Option<Value> {
        let (id, short) = key.rsplit_once('.')?;
        // a switch on its card: kept for it, and told it as it runs
        let card_switch = self
            .listed()
            .files
            .iter()
            .find(|p| p.manifest.id == id)
            .is_some_and(|p| p.card.switches.iter().any(|c| c.key == short));
        if card_switch {
            let on = value.as_bool()?;
            match self.host(id) {
                Some(host) => {
                    if let Ok(mut kept) = host.kept.lock() {
                        kept.settings.insert(short.to_owned(), Value::Bool(on));
                        kept.write(self.store.as_deref(), id);
                    }
                    host.post(json!({ "type": "setting", "key": short, "value": on }));
                }
                None => {
                    let mut kept = api::Kept::read(self.store.as_deref(), id);
                    kept.settings.insert(short.to_owned(), Value::Bool(on));
                    kept.write(self.store.as_deref(), id);
                }
            }
            self.bump();
            return Some(Value::Bool(on));
        }
        let set = match self.host(id) {
            Some(host) => {
                let set = api::set_setting(&host, key, value);
                // the copy behind its doors told too, by the setting's place
                let told = host
                    .registry()
                    .settings
                    .iter()
                    .enumerate()
                    .find(|(_, s)| s.key() == key)
                    .map(|(at, s)| (at, s.number()));
                if let (Some(_), Some((at, number))) = (&set, told) {
                    self.engines.tell(id, at, number);
                }
                set
            }
            // off: kept for it, read as it starts
            None => {
                let given = self.listed().files.iter().find(|p| p.manifest.id == id)?.manifest.settings.clone();
                api::set_kept_setting(self.store.as_deref(), id, &given, key, value)
            }
        };
        self.bump();
        set
    }

    /// A touch on a filter's panel: its Apply sends the filter, with its values and the layers it
    /// goes over, to its plugin.
    fn filter_touched(&self, host: &Arc<HostShared>, filter: &str, key: Option<&str>, shows: &PluginPanel) {
        if key != Some(FILTER_APPLY) {
            return;
        }
        let keys: Vec<Option<String>> = host.registry().panel.as_ref().map(|p| p.keys.clone()).unwrap_or_default();
        let mut values = serde_json::Map::new();
        let mut frame = false;
        for (row, key) in shows.rows().iter().zip(&keys) {
            let Some(key) = key else { continue };
            if key == FILTER_TARGET {
                frame = matches!(row, PanelRow::Choice { chosen: 1, .. });
            } else if key != FILTER_APPLY
                && let Some(v) = panel::row_value(row)
            {
                values.insert(key.clone(), v);
            }
        }
        let layers = self.side.filters.filter_layers(frame);
        let id = filter.rsplit('.').next().unwrap_or_default();
        host.post(json!({ "type": "filter", "filter": id, "values": values, "layers": layers, "frame": frame }));
        // applied, its panel closes
        host.registry().panel = None;
        self.release_panel(host);
    }

    /// The plugins hand over to the session `shared`: what they read and change, and the brush
    /// engines its strokes ask.
    pub(crate) fn take_session(&self, shared: &Arc<crate::Shared>) {
        self.app.take_session(shared);
        let mut st = shared.state.lock();
        self.engines.set_library(st.brush_dir.clone());
        let engines: Arc<dyn crate::editor::outside::StrokeEngines> = self.engines.clone();
        st.editor.set_stroke_engines(Some(engines));
        self.seen(&st);
    }
}
