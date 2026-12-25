//! The API a plugin calls through `tooncraft@1`'s `call(method, args)`, JSON in and JSON out
//! (`docs/plugins.md`, The API). Methods are only ever added: none is taken away or changes what
//! it does, a reply may gain fields but never loses one, and an argument added is optional. An
//! unknown method answers `unknown_method`, so a plugin can tell what a newer app offers.
//!
//! Each method that changes the project begins the message's step ([`HostState::change`]): what
//! one message changes is one step undo takes back.

use std::path::{Path, PathBuf};
use std::sync::{Arc, MutexGuard};
use std::time::Duration;

use serde_json::{Map, Value, json};

use super::caps::ValueKind;
use super::host::{
    BrushEngine, Filter, HostShared, HostState, KeyBinding, MenuItem, OwnCommand, PluginEvent, ShownPanel,
};
use super::package::{self, safe_path, shows_plainly, valid_key};
use super::{PluginAction, PluginPlace, PluginSetting};
use crate::keys::KeyCombo;

/// What went wrong with a call, and what a method answers: the shared host's.
pub(crate) use super::caps::{Answer, ApiError};

/// A reply too big to hand back.
pub(crate) fn too_big() -> ApiError {
    ApiError::new("too_big", "the reply is too big")
}

/// What a plugin stores and its settings' values, kept whole in `storage.json` beside its versions.
#[derive(Debug, Default)]
pub(crate) struct Kept {
    pub settings: Map<String, Value>,
    pub storage: Map<String, Value>,
    /// Its settings' rows as it last gave them (`ui.settings`): its card's while it is off.
    pub rows: Vec<Value>,
    /// Its file is there and couldn't be read yet: nothing is written over it, and what it holds
    /// comes in under what is here once it can be read ([`Kept::again`]).
    pub unread: bool,
}

/// The most bytes of all a plugin stores.
pub(crate) const MOST_KEPT: usize = 1 << 20;
/// The most bytes of a file a plugin reads or writes through the API, and of a request's body.
pub(crate) const MOST_FILE: usize = 32 << 20;
/// The most files a folder of a plugin's lists.
const MOST_LISTED: usize = 10_000;
/// The shortest time a timer waits.
const LEAST_TIMER: Duration = Duration::from_millis(10);
/// The most of each thing a plugin puts in the app.
const MOST_COMMANDS: usize = 256;
const MOST_MENU_ITEMS: usize = 64;
const MOST_SETTINGS: usize = 32;
const MOST_FILTERS: usize = 16;
const MOST_ENGINES: usize = 4;
const MOST_ACCEPTS: usize = 8;
const MOST_KEYS: usize = 256;

fn storage_path(store: &Path, id: &str) -> PathBuf {
    store.join(id).join(package::STORAGE)
}

fn data_folder(store: &Path, id: &str) -> PathBuf {
    store.join(id).join(package::DATA)
}

impl Kept {
    /// What plugin `id` kept in `store`; nothing if there is nothing, or it is damaged (then it is put
    /// aside, `storage.json.damaged`). One that can't be read just now says so ([`Kept::unread`]).
    pub(crate) fn read(store: Option<&Path>, id: &str) -> Kept {
        let Some(store) = store else { return Kept::default() };
        let Ok(value) =
            craft_plugin_host::kept::to_change::<Map<String, Value>>(&storage_path(store, id), MOST_KEPT * 2)
        else {
            log::warn!("a plugin's storage can't be read just now: {id}");
            return Kept { unread: true, ..Kept::default() };
        };
        let part = |name: &str| value.get(name).and_then(Value::as_object).cloned().unwrap_or_default();
        let rows = value.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
        Kept { settings: part("settings"), storage: part("storage"), rows, unread: false }
    }

    /// A file that couldn't be read tried again: what it holds comes in under what was set since.
    /// Whether what plugin `id` keeps in `store` is known now.
    pub(crate) fn again(&mut self, store: Option<&Path>, id: &str) -> bool {
        if self.unread {
            let was = Kept::read(store, id);
            if !was.unread {
                let over = |mut under: Map<String, Value>, set: &mut Map<String, Value>| {
                    under.append(set);
                    under
                };
                self.settings = over(was.settings, &mut self.settings);
                self.storage = over(was.storage, &mut self.storage);
                if self.rows.is_empty() {
                    self.rows = was.rows;
                }
                self.unread = false;
            }
        }
        !self.unread
    }

    fn bytes(&self) -> Vec<u8> {
        let all = json!({ "settings": self.settings, "storage": self.storage, "rows": self.rows });
        serde_json::to_vec(&all).unwrap_or_default()
    }

    /// Plugin `id`'s settings while it is off: as it last gave them, or before it first ran as its
    /// manifest gives them (`given`), at the values kept.
    pub(crate) fn settings_of(&self, id: &str, given: &[Value]) -> Vec<PluginSetting> {
        let rows = if self.rows.is_empty() { given } else { &self.rows };
        read_settings(rows, id, &self.settings).unwrap_or_default()
    }

    /// Kept whole in `store` for `id`; false if it couldn't be (never over a file that can't be read
    /// just now).
    pub(crate) fn write(&mut self, store: Option<&Path>, id: &str) -> bool {
        let Some(store) = store else { return true };
        if !self.again(Some(store), id) {
            return false;
        }
        package::write_whole(&storage_path(store, id), &self.bytes())
            .map_err(|e| log::warn!("a plugin's storage couldn't be kept: {id}: {e}"))
            .is_ok()
    }
}

// ---- arguments

pub(crate) fn arg<'a>(args: &'a Value, name: &str) -> Option<&'a Value> {
    args.get(name).filter(|v| !v.is_null())
}

pub(crate) fn text<'a>(args: &'a Value, name: &str) -> Result<&'a str, ApiError> {
    arg(args, name).and_then(Value::as_str).ok_or_else(|| ApiError::bad(format!("`{name}` must be text")))
}

pub(crate) fn opt_text<'a>(args: &'a Value, name: &str) -> Result<Option<&'a str>, ApiError> {
    arg(args, name).map(|v| v.as_str().ok_or_else(|| ApiError::bad(format!("`{name}` must be text")))).transpose()
}

pub(crate) fn number(args: &Value, name: &str) -> Result<f64, ApiError> {
    opt_number(args, name)?.ok_or_else(|| ApiError::bad(format!("`{name}` must be a number")))
}

pub(crate) fn opt_number(args: &Value, name: &str) -> Result<Option<f64>, ApiError> {
    arg(args, name)
        .map(|v| {
            v.as_f64().filter(|n| n.is_finite()).ok_or_else(|| ApiError::bad(format!("`{name}` must be a number")))
        })
        .transpose()
}

pub(crate) fn whole(args: &Value, name: &str) -> Result<u64, ApiError> {
    arg(args, name).and_then(Value::as_u64).ok_or_else(|| ApiError::bad(format!("`{name}` must be a whole number")))
}

pub(crate) fn opt_whole(args: &Value, name: &str) -> Result<Option<u64>, ApiError> {
    arg(args, name)
        .map(|v| v.as_u64().ok_or_else(|| ApiError::bad(format!("`{name}` must be a whole number"))))
        .transpose()
}

pub(crate) fn flag(args: &Value, name: &str) -> Result<Option<bool>, ApiError> {
    arg(args, name)
        .map(|v| v.as_bool().ok_or_else(|| ApiError::bad(format!("`{name}` must be true or false"))))
        .transpose()
}

/// Words fit to show: some, at most `most` characters, nothing hidden or reordering.
pub(crate) fn plain(words: &str, most: usize) -> bool {
    !words.trim().is_empty() && shows_plainly(words, most)
}

pub(crate) fn labelled(args: &Value, name: &str, most: usize) -> Result<String, ApiError> {
    let words = text(args, name)?;
    plain(words, most).then(|| words.to_owned()).ok_or_else(|| ApiError::bad(format!("`{name}` isn't plain words")))
}

/// A name a plugin gives one of its own (a command, a panel, a filter, an engine): lowercase
/// letters, digits, `-` and `_`, starting with a letter, at most 40.
pub(crate) fn own_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= 40
        && bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

// ---- base64, for files and bodies

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let get = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let n = (get(0) << 16) | (get(1) << 8) | get(2);
        for i in 0..4 {
            if i <= chunk.len() {
                let digit = ALPHABET.get(((n >> (18 - 6 * i)) & 63) as usize).copied().unwrap_or(b'A');
                out.push(char::from(digit));
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub(crate) fn unbase64(text: &str) -> Option<Vec<u8>> {
    let digits: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let digits = digits.strip_suffix(b"==").or_else(|| digits.strip_suffix(b"=")).unwrap_or(&digits);
    let mut out = Vec::with_capacity(digits.len() * 3 / 4);
    let (mut acc, mut bits) = (0_u32, 0_u32);
    for &d in digits {
        let v = ALPHABET.iter().position(|&a| a == d)? as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

// ---- the methods

/// Runs `method` with `args` for the plugin `state` is.
pub(crate) fn call(state: &mut HostState, method: &str, args: Value) -> Answer {
    if method == "brushes.import" && arg(&args, "once").is_some() {
        return import_once(state, args);
    }
    // the methods on the project, answered by the app's side
    let app = state.shared.app.clone();
    let (shared, step) = state.parts();
    if let Some(answer) = app.call(shared, step, method, &args) {
        return answer;
    }
    match method {
        "app.info" => Ok(json!({
            "app": package::APP_ID,
            "id": package::APP_ID,
            "version": package::APP_VERSION,
            "api": [package::API],
            "platform": std::env::consts::OS,
            "documents": "projects",
            "document_extensions": super::documents::extensions(),
        })),
        "app.values" => app_values(state),
        "app.hold" => app_hold(state, &args),
        "app.release" => {
            let key = text(&args, "key")?;
            let released = {
                let mut registry = state.shared.registry();
                let before = registry.holds.len();
                registry.holds.retain(|(k, _)| k != key);
                registry.holds.len() != before
            };
            mark(state);
            Ok(json!({ "released": released }))
        }
        // the generated methods (they may change with the app), and their list
        "app.api" => Ok(super::app_api::listing()),
        _ if method.starts_with("app.canvas.") || method.starts_with("app.plugins.") => {
            app_method(state, method, &args)
        }
        "commands.list" => commands_list(state),
        "commands.run" => commands_run(state, &args),
        "commands.register" => commands_register(state, &args),
        "commands.wrap" | "commands.replace" | "commands.unwrap" | "commands.pass" | "commands.wrapped" => {
            let plugins = state.shared.plugins.upgrade().ok_or_else(|| ApiError::refused("the app is closing"))?;
            plugins.dispatch_call(&state.shared.id, method, &args)
        }
        "ui.menu_item" => ui_menu_item(state, &args),
        "ui.remove_menu_item" => {
            let key = format!("{}.{}", state.shared.id, text(&args, "id")?);
            let removed = {
                let mut registry = state.shared.registry();
                let before = registry.menu_items.len();
                registry.menu_items.retain(|m| m.action.key != key);
                registry.menu_items.len() != before
            };
            mark(state);
            Ok(json!({ "removed": removed }))
        }
        "ui.show_panel" => ui_show_panel(state, &args),
        "ui.draw_panel" => super::panels::ui_draw_panel(state, &args),
        "ui.draw" => super::panels::ui_draw(state, &args),
        "ui.redraw" => super::panels::ui_redraw(state, &args),
        "ui.web_panel" => super::panels::ui_web_panel(state, &args),
        "ui.web_post" => super::panels::ui_web_post(state, &args),
        "ui.close_panel" => {
            state.shared.registry().close_panel();
            if let Some(plugins) = state.shared.plugins.upgrade() {
                plugins.release_panel(&state.shared);
            }
            mark(state);
            Ok(json!({}))
        }
        "ui.notice" => {
            let words = labelled(&args, "text", 200)?;
            if let Some(plugins) = state.shared.plugins.upgrade() {
                plugins.say(&words);
            }
            mark(state);
            Ok(json!({}))
        }
        "ui.settings" => ui_settings(state, &args),
        "ui.look" => ui_look(state, &args),
        "settings.get" => {
            // its card's controls (folders picked or not, switches), then the settings it gave
            let mut values =
                state.shared.plugins.upgrade().map(|p| p.card_values(&state.shared.id)).unwrap_or_default();
            let registry = state.shared.registry();
            for setting in &registry.settings {
                let short = setting.key().rsplit('.').next().unwrap_or_default().to_owned();
                values.insert(short, setting.value());
            }
            Ok(Value::Object(values))
        }
        "events.subscribe" | "events.unsubscribe" => {
            let names =
                arg(&args, "events").and_then(Value::as_array).ok_or_else(|| ApiError::bad("`events` is a list"))?;
            let mut bits = 0;
            for name in names {
                let event = name.as_str().and_then(PluginEvent::named);
                bits |= event.ok_or_else(|| ApiError::bad(format!("no event {name}")))?.bit();
            }
            let now = state.shared.events();
            state.shared.set_events(if method == "events.subscribe" { now | bits } else { now & !bits });
            if let Some(plugins) = state.shared.plugins.upgrade() {
                plugins.rehook();
            }
            Ok(json!({}))
        }
        "doors.open" | "doors.close" => doors_change(state, method, &args),
        "doors.list" => {
            let doors =
                state.shared.plugins.upgrade().map(|p| p.engines.doors_of(&state.shared.id)).unwrap_or_default();
            Ok(json!(doors))
        }
        "files.read" | "files.write" | "files.list" | "files.rename" if arg(&args, "folder").is_some() => {
            folder_call(state, method, &args)
        }
        "files.folders" | "files.copy" | "files.note" | "files.set_note" => folder_call(state, method, &args),
        "gallery.list" | "document.export" | "gallery.import" => documents_call(state, method, &args),
        "files.rename" => {
            Err(ApiError::bad("`folder` names a folder granted to the plugin (its own files aren't renamed)"))
        }
        "storage.get" => {
            let key = text(&args, "key")?;
            Ok(json!({ "value": storage_of(state)?.storage.get(key) }))
        }
        "storage.set" | "storage.delete" => storage_change(state, method, &args),
        "storage.keys" => {
            let keys: Vec<String> = storage_of(state)?.storage.keys().cloned().collect();
            Ok(json!(keys))
        }
        "files.read" => {
            let path = data_path(state, &args)?;
            let bytes = package::read_capped(&path, MOST_FILE).ok_or_else(|| ApiError::not_found("no such file"))?;
            Ok(json!({ "data": base64(&bytes) }))
        }
        "files.write" => {
            let path = data_path(state, &args)?;
            let data = unbase64(text(&args, "data")?).ok_or_else(|| ApiError::bad("`data` is base64"))?;
            if data.len() > MOST_FILE {
                return Err(ApiError::new("too_big", "the file is too big"));
            }
            package::write_whole(&path, &data)
                .map_err(|e| ApiError::refused(format!("it couldn't be written: {e}")))?;
            Ok(json!({}))
        }
        "files.delete" => {
            let path = data_path(state, &args)?;
            let gone = std::fs::remove_file(&path).or_else(|_| std::fs::remove_dir_all(&path)).is_ok();
            Ok(json!({ "deleted": gone }))
        }
        "files.list" => files_list(state, &args),
        "assets.read" => {
            let path = text(&args, "path")?;
            let store = state.shared.store.clone().ok_or_else(|| ApiError::unsupported("no plugin folder"))?;
            let bytes = package::read_asset(&store, &state.shared.id, &state.shared.version, path)
                .ok_or_else(|| ApiError::not_found("no such asset"))?;
            Ok(json!({ "data": base64(&bytes) }))
        }
        "files.pick" => {
            let accept: Vec<String> = arg(&args, "accept")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_owned).collect())
                .unwrap_or_default();
            let platform = state.shared.plugins.upgrade().and_then(|p| p.platform());
            let request = state.shared.number();
            let started = platform.is_some_and(|p| p.pick_file(state.shared.id.clone(), request, accept));
            if !started {
                return Err(ApiError::unsupported("this app can't show a file picker to plugins"));
            }
            Ok(json!({ "request": request }))
        }
        "files.pick_folder" => {
            let plugins = state.shared.plugins.upgrade().ok_or_else(|| ApiError::refused("the app is closing"))?;
            plugins.pick_folder_for(&state.shared)
        }
        "timers.after" | "timers.every" => {
            let ms = number(&args, "ms")?;
            let wait = Duration::from_secs_f64((ms / 1000.0).clamp(0.0, 86_400.0)).max(LEAST_TIMER);
            let every = (method == "timers.every").then_some(wait);
            Ok(json!({ "timer": state.shared.set_timer(wait, every) }))
        }
        "timers.cancel" => Ok(json!({ "cancelled": state.shared.cancel_timer(whole(&args, "timer")?) })),
        "http.request" => http_request(state, &args),
        "jobs.start" | "jobs.cancel" | "jobs.list" => {
            super::work::jobs_call(state, method, &args).map_err(|(code, why)| ApiError::new(code, why))
        }
        "gpu.compute" => super::work::compute(state, &args).map_err(|(code, why)| ApiError::new(code, why)),
        "filters.register" => filters_register(state, &args),
        "filters.unregister" => {
            let key = format!("{}.{}", state.shared.id, text(&args, "id")?);
            let removed = {
                let mut registry = state.shared.registry();
                let before = registry.filters.len();
                registry.filters.retain(|f| f.key != key);
                registry.filters.len() != before
            };
            mark(state);
            Ok(json!({ "removed": removed }))
        }
        "brushes.engine" => brushes_engine(state, &args),
        "keys.bind" => keys_bind(state, &args),
        "keys.unbind" => {
            let keys = combo_of(&args)?;
            let removed = {
                let mut registry = state.shared.registry();
                let before = registry.keys.len();
                registry.keys.retain(|k| k.keys != keys);
                registry.keys.len() != before
            };
            mark(state);
            Ok(json!({ "removed": removed }))
        }
        "keys.list" => {
            let registry = state.shared.registry();
            let listed: Vec<Value> = registry
                .keys
                .iter()
                .map(|k| {
                    json!({ "key": k.keys.key, "ctrl": k.keys.command, "shift": k.keys.shift,
                            "alt": k.keys.alt, "command": k.command, "shows": k.keys.text() })
                })
                .collect();
            Ok(Value::Array(listed))
        }
        _ => Err(ApiError::unknown_method(method)),
    }
}

/// The methods the host answers itself, the project's aside (held to the WIT by a test).
#[cfg(test)]
pub(crate) const HOST_METHODS: &[&str] = &[
    "app.info",
    "app.values",
    "app.hold",
    "app.release",
    "app.api",
    "commands.list",
    "commands.run",
    "commands.register",
    "commands.wrap",
    "commands.replace",
    "commands.unwrap",
    "commands.pass",
    "commands.wrapped",
    "ui.menu_item",
    "ui.remove_menu_item",
    "ui.show_panel",
    "ui.close_panel",
    "ui.draw_panel",
    "ui.draw",
    "ui.redraw",
    "ui.web_panel",
    "ui.web_post",
    "ui.notice",
    "ui.settings",
    "ui.look",
    "settings.get",
    "events.subscribe",
    "events.unsubscribe",
    "doors.open",
    "doors.close",
    "doors.list",
    "files.folders",
    "files.rename",
    "files.copy",
    "files.note",
    "files.set_note",
    "gallery.list",
    "document.export",
    "gallery.import",
    "storage.get",
    "storage.set",
    "storage.delete",
    "storage.keys",
    "files.read",
    "files.write",
    "files.delete",
    "files.list",
    "assets.read",
    "files.pick",
    "files.pick_folder",
    "timers.after",
    "timers.every",
    "timers.cancel",
    "http.request",
    "jobs.start",
    "jobs.cancel",
    "jobs.list",
    "gpu.compute",
    "filters.register",
    "filters.unregister",
    "brushes.engine",
    "keys.bind",
    "keys.unbind",
    "keys.list",
];

/// A door opened (`doors.open { door }`) or closed (`doors.close { door }`): the copy of the plugin's
/// code its doors go through started again on those open, told its settings. A door no app has is
/// `not_found`; one another app has but this one hasn't, `unsupported`. Its time (the copy's code
/// compiled, the first time) isn't counted against the message.
fn doors_change(state: &mut HostState, method: &str, args: &Value) -> Answer {
    let started = std::time::Instant::now();
    let answer = doors_changed(state, method, args);
    state.parts().1.waited += started.elapsed();
    answer
}

fn doors_changed(state: &HostState, method: &str, args: &Value) -> Answer {
    let name = text(args, "door")?;
    let door = craft_plugin_host::doors::may_open(name, super::engines::ANSWERED)
        .map_err(|(code, words)| ApiError::new(code, words))?;
    let plugins = state.shared.plugins.upgrade().ok_or_else(|| ApiError::refused("the app is closing"))?;
    let mut doors = plugins.engines.doors_of(&state.shared.id);
    if method == "doors.open" {
        if doors.contains(&door.name) {
            return Ok(json!({}));
        }
        doors.push(door.name);
    } else {
        if !doors.contains(&door.name) {
            return Ok(json!({}));
        }
        doors.retain(|d| *d != door.name);
    }
    plugins.open_doors(&state.shared, doors).map_err(ApiError::refused)?;
    mark(state);
    Ok(json!({}))
}

/// `method` on a folder granted to the plugin (a folder control on its card, by its key): through
/// the shared host, and the app's way into folders. `files.folders` lists them; `files.copy`
/// copies between them and its own folder; `files.note` / `files.set_note` keep what it notes of
/// one. The time a folder takes isn't counted against the message.
fn folder_call(state: &mut HostState, method: &str, args: &Value) -> Answer {
    let started = std::time::Instant::now();
    let plugins = state.shared.plugins.upgrade().ok_or_else(|| ApiError::refused("the app is closing"))?;
    let store = state.shared.store.clone().ok_or_else(|| ApiError::unsupported("no plugin folder"))?;
    let grants = plugins.folder_grants(&state.shared.id);
    let access = plugins.folder_access();
    let data = data_folder(&store, &state.shared.id);
    let scratch = data.join(".passing");
    let at = craft_plugin_host::folders::FolderCall {
        grants: &grants,
        access: access.as_deref(),
        scratch: &scratch,
        data: Some(&data),
        storage: &package::ToonStorage,
    };
    let answer = craft_plugin_host::folders::call(method, args, &at);
    state.parts().1.waited += started.elapsed();
    answer
}

/// `gallery.list`, `document.export` and `gallery.import`: the projects, through the shared host
/// and the app's library, files coming and going through the plugin's folders. Their time (a
/// project read or written) isn't counted against the message.
fn documents_call(state: &mut HostState, method: &str, args: &Value) -> Answer {
    let started = std::time::Instant::now();
    let plugins = state.shared.plugins.upgrade().ok_or_else(|| ApiError::refused("the app is closing"))?;
    let store = state.shared.store.clone().ok_or_else(|| ApiError::unsupported("no plugin folder"))?;
    let grants = plugins.folder_grants(&state.shared.id);
    let access = plugins.folder_access();
    let data = data_folder(&store, &state.shared.id);
    let scratch = data.join(".passing");
    let at = craft_plugin_host::folders::FolderCall {
        grants: &grants,
        access: access.as_deref(),
        scratch: &scratch,
        data: Some(&data),
        storage: &package::ToonStorage,
    };
    let projects = plugins.projects();
    let access = projects.as_ref().map(|p| p as &dyn craft_plugin_host::documents::DocumentAccess);
    let answer = craft_plugin_host::documents::call(method, args, access, &at);
    state.parts().1.waited += started.elapsed();
    answer
}

/// Something the interface shows changed: it is woken once the message is done.
fn mark(state: &HostState) {
    state.shared.mark_dirty();
}

/// One of the generated methods (`app.canvas.<method>` on the project open, one step of its history
/// with the rest of the message's, or `app.plugins.<method>`): its answer, or why it has none.
fn app_method(state: &mut HostState, method: &str, args: &Value) -> Answer {
    let unknown = || ApiError::unknown_method(method);
    let plugins = state.shared.plugins.upgrade().ok_or_else(|| ApiError::refused("the app is closing"))?;
    if let Some(name) = method.strip_prefix("app.canvas.") {
        let (by, step) = state.parts();
        return plugins.app.call_canvas(by, step, name, args).ok_or_else(unknown)?;
    }
    let name = method.strip_prefix("app.plugins.").filter(|n| super::app_api::has_plugins(n)).ok_or_else(unknown)?;
    let answered = super::app_api::call_plugins(&plugins, name, args).ok_or_else(unknown)?;
    mark(state);
    answered.map_err(ApiError::bad)
}

/// A held value as JSON: a switch's `true` or `false`, a whole number's number.
fn value_json(kind: ValueKind, value: i64) -> Value {
    match kind {
        ValueKind::Switch => Value::Bool(value != 0),
        ValueKind::Whole(..) => json!(value),
    }
}

fn app_values(state: &HostState) -> Answer {
    let counts = state.shared.plugins.upgrade().map(|p| p.held_now()).unwrap_or_default();
    let mine = state.shared.registry().holds.clone();
    let listed = state.shared.app.values.iter().map(|v| {
        let mut out = json!({
            "key": v.key, "words": v.words, "usual": value_json(v.kind, v.usual),
            "held": mine.iter().any(|(k, _)| k == v.key),
        });
        if let Some(out) = out.as_object_mut() {
            match v.kind {
                ValueKind::Switch => {
                    out.insert("kind".into(), json!("switch"));
                }
                ValueKind::Whole(least, most) => {
                    out.insert("kind".into(), json!("whole"));
                    out.insert("least".into(), json!(least));
                    out.insert("most".into(), json!(most));
                }
            }
            if let Some(value) = counts.get(v.key) {
                out.insert("value".into(), value_json(v.kind, value));
            }
        }
        out
    });
    Ok(Value::Array(listed.collect()))
}

fn app_hold(state: &HostState, args: &Value) -> Answer {
    let key = text(args, "key")?;
    let value = state.shared.app.values.iter().find(|v| v.key == key);
    let value = value.ok_or_else(|| ApiError::not_found(format!("this app has no value `{key}`")))?;
    let given = arg(args, "value");
    let held = match value.kind {
        ValueKind::Switch => {
            i64::from(given.and_then(Value::as_bool).ok_or_else(|| ApiError::bad("`value` is true or false"))?)
        }
        ValueKind::Whole(least, most) => given
            .and_then(Value::as_i64)
            .filter(|v| (least..=most).contains(v))
            .ok_or_else(|| ApiError::bad(format!("`value` is a whole number from {least} to {most}")))?,
    };
    {
        let mut registry = state.shared.registry();
        registry.holds.retain(|(k, _)| k != key);
        registry.holds.push((key.to_owned(), held));
    }
    mark(state);
    Ok(json!({}))
}

fn commands_list(state: &HostState) -> Answer {
    let listed: Vec<Value> = match state.shared.plugins.upgrade() {
        Some(plugins) => plugins
            .commands()
            .into_iter()
            .map(|c| json!({ "name": c.name, "label": c.label, "group": c.group, "args": c.args }))
            .collect(),
        None => state
            .shared
            .app
            .commands
            .list()
            .into_iter()
            .map(|c| json!({ "name": c.name, "label": c.label, "group": c.group, "args": c.args }))
            .collect(),
    };
    Ok(Value::Array(listed))
}

fn commands_run(state: &mut HostState, args: &Value) -> Answer {
    let name = text(args, "name")?;
    let given = arg(args, "args").cloned().unwrap_or(Value::Null);
    if name.contains(':') {
        let plugins = state.shared.plugins.upgrade().ok_or_else(|| ApiError::refused("the app is closing"))?;
        return if plugins.run_plugin_command(name, given) {
            Ok(json!({ "queued": true }))
        } else {
            Err(ApiError::not_found(format!("no plugin that's on has the command `{name}`")))
        };
    }
    let app = state.shared.app.clone();
    let (shared, step) = state.parts();
    app.commands.run(Some((shared, step)), name, &given)
}

fn commands_register(state: &HostState, args: &Value) -> Answer {
    let name = text(args, "name")?;
    if !own_name(name) {
        return Err(ApiError::bad("a command's name is lowercase letters, digits, - and _"));
    }
    let label = labelled(args, "label", 60)?;
    let group = match opt_text(args, "group")? {
        Some(group) if plain(group, 40) => group.to_owned(),
        Some(_) => return Err(ApiError::bad("`group` isn't plain words")),
        None => "Plugins".to_owned(),
    };
    let full = format!("{}:{name}", state.shared.id);
    {
        let mut registry = state.shared.registry();
        registry.commands.retain(|c| c.name != full);
        if registry.commands.len() >= MOST_COMMANDS {
            return Err(ApiError::refused("a plugin has at most 256 commands"));
        }
        registry.commands.push(OwnCommand { name: full.clone(), label, group });
    }
    mark(state);
    Ok(json!({ "name": full }))
}

fn ui_menu_item(state: &HostState, args: &Value) -> Answer {
    let id = text(args, "id")?;
    if !valid_key(id) {
        return Err(ApiError::bad("a menu item's id is lowercase letters, digits and _"));
    }
    let label = labelled(args, "label", 40)?;
    let command = text(args, "command")?;
    if command.is_empty() || command.len() > 200 {
        return Err(ApiError::bad("`command` names a command"));
    }
    let place = match opt_text(args, "place")? {
        None => PluginPlace::Card,
        Some(name) => PluginPlace::named(name).ok_or_else(|| ApiError::bad(format!("no place `{name}`")))?,
    };
    let key = format!("{}.{id}", state.shared.id);
    // its own command by its name alone, or anyone's by its whole name
    let command = if command.contains(':') || state.shared.app.commands.has(command) {
        command.to_owned()
    } else {
        format!("{}:{command}", state.shared.id)
    };
    {
        let mut registry = state.shared.registry();
        let item = MenuItem { action: PluginAction { key: key.clone(), label, place }, command };
        match registry.menu_items.iter().position(|m| m.action.key == key) {
            Some(at) => {
                if let Some(was) = registry.menu_items.get_mut(at) {
                    *was = item;
                }
            }
            None if registry.menu_items.len() >= MOST_MENU_ITEMS => {
                return Err(ApiError::refused("a plugin has at most 64 menu items"));
            }
            None => registry.menu_items.push(item),
        }
    }
    mark(state);
    Ok(json!({ "key": key }))
}

/// A panel's rows as described: each row's key, and the rows as the apps draw them.
pub(crate) fn read_rows(rows: &[Value]) -> Result<(Vec<Option<String>>, Vec<super::PanelRow>), ApiError> {
    if rows.len() > super::panel::MOST_ROWS {
        return Err(ApiError::bad("a panel has at most 24 rows"));
    }
    let mut keys = Vec::with_capacity(rows.len());
    let mut shown = Vec::with_capacity(rows.len());
    for row in rows {
        let key = match row.get("key") {
            None | Some(Value::Null) => None,
            Some(Value::String(key)) if own_name(key) => Some(key.clone()),
            Some(_) => return Err(ApiError::bad("a row's key is lowercase letters, digits, - and _")),
        };
        let read =
            super::panel::read_row(row).ok_or_else(|| ApiError::bad(format!("this row doesn't hold up: {row}")))?;
        keys.push(key);
        shown.push(read);
    }
    Ok((keys, shown))
}

fn ui_show_panel(state: &HostState, args: &Value) -> Answer {
    let id = text(args, "id")?;
    if !own_name(id) {
        return Err(ApiError::bad("a panel's id is lowercase letters, digits, - and _"));
    }
    let title = labelled(args, "title", 60)?;
    let rows = arg(args, "rows").and_then(Value::as_array).ok_or_else(|| ApiError::bad("`rows` is a list"))?;
    let (keys, rows) = read_rows(rows)?;
    {
        let mut registry = state.shared.registry();
        registry.panel =
            Some(ShownPanel { id: id.to_owned(), keys, shows: super::PluginPanel::of_rows(title, rows), filter: None });
        registry.drawn = None;
        registry.web = None;
    }
    if let Some(plugins) = state.shared.plugins.upgrade() {
        plugins.claim_panel(&state.shared);
    }
    mark(state);
    Ok(json!({ "shown": true }))
}

/// Settings rows as described (`switch` and `slider`), their keys under `prefix`, each value
/// as `kept` has it (else as it starts).
pub(crate) fn read_settings(
    rows: &[Value],
    prefix: &str,
    kept: &Map<String, Value>,
) -> Result<Vec<PluginSetting>, ApiError> {
    if rows.len() > MOST_SETTINGS {
        return Err(ApiError::bad("at most 32 settings"));
    }
    let mut out = Vec::with_capacity(rows.len());
    let mut seen = std::collections::HashSet::new();
    for row in rows {
        let short = text(row, "key")?;
        if !valid_key(short) || !seen.insert(short.to_owned()) {
            return Err(ApiError::bad("each setting has a key of its own: lowercase letters, digits and _"));
        }
        let key = format!("{prefix}.{short}");
        let label = labelled(row, "label", 40)?;
        let was = kept.get(short);
        let setting = match text(row, "type")? {
            "switch" => {
                let starts = flag(row, "value")?.unwrap_or(false);
                let on = was.and_then(Value::as_bool).unwrap_or(starts);
                PluginSetting::Switch { key, label, on }
            }
            "slider" => {
                let (least, most) = (number(row, "least")? as f32, number(row, "most")? as f32);
                let step = opt_number(row, "step")?.unwrap_or(1.0) as f32;
                if least >= most || step <= 0.0 || (most - least) / step > 100_000.0 {
                    return Err(ApiError::bad("a slider runs from `least` to `most` in steps"));
                }
                let unit = opt_text(row, "unit")?.unwrap_or_default().to_owned();
                if !shows_plainly(&unit, 8) {
                    return Err(ApiError::bad("`unit` is a few plain characters"));
                }
                let starts = opt_number(row, "value")?.map_or(least, |v| v as f32);
                let value = was.and_then(Value::as_f64).map_or(starts, |v| v as f32);
                let value = super::stepped(value, least, most, step);
                PluginSetting::Slider { key, label, least, most, step, value, unit }
            }
            "colour" => {
                let starts = opt_whole(row, "value")?.unwrap_or(0).min(0xFF_FFFF) as u32;
                let rgb = was.and_then(Value::as_u64).map_or(starts, |v| v.min(0xFF_FFFF) as u32);
                PluginSetting::Colour { key, label, rgb }
            }
            other => return Err(ApiError::bad(format!("no kind of setting `{other}`: switch, slider or colour"))),
        };
        out.push(setting);
    }
    Ok(out)
}

fn ui_settings(state: &HostState, args: &Value) -> Answer {
    let rows = arg(args, "rows").and_then(Value::as_array).ok_or_else(|| ApiError::bad("`rows` is a list"))?;
    let kept = state.shared.kept.lock().map(|mut k| {
        k.again(state.shared.store.as_deref(), &state.shared.id);
        k.settings.clone()
    });
    let kept = kept.unwrap_or_default();
    let settings = read_settings(rows, &state.shared.id, &kept)?;
    let numbers: Vec<f32> = settings.iter().map(PluginSetting::number).collect();
    state.shared.registry().settings = settings;
    // the copy behind its doors told them, as they are now (given after its doors opened, say)
    if let Some(plugins) = state.shared.plugins.upgrade() {
        for (at, number) in numbers.into_iter().enumerate() {
            plugins.engines.tell(&state.shared.id, at, number);
        }
    }
    // kept as given, for its card while it is off
    if let Ok(mut kept) = state.shared.kept.lock()
        && kept.rows != *rows
    {
        kept.rows.clone_from(rows);
        kept.write(state.shared.store.as_deref(), &state.shared.id);
    }
    mark(state);
    Ok(json!({}))
}

fn ui_look(state: &HostState, args: &Value) -> Answer {
    let colour = |name: &str| -> Result<Option<u32>, ApiError> {
        match arg(args, name) {
            None => Ok(None),
            Some(v) => v
                .as_u64()
                .filter(|&c| c <= 0xFF_FFFF)
                .map(|c| Some(c as u32))
                .ok_or_else(|| ApiError::bad(format!("`{name}` is 0xRRGGBB, or null for the app's own"))),
        }
    };
    let (accent, surround) = (colour("accent")?, colour("surround")?);
    {
        let mut registry = state.shared.registry();
        registry.look = super::PluginLook { accent, surround };
    }
    if let Some(plugins) = state.shared.plugins.upgrade() {
        plugins.bump();
    }
    mark(state);
    Ok(json!({}))
}

fn filters_register(state: &HostState, args: &Value) -> Answer {
    let id = text(args, "id")?;
    if !own_name(id) {
        return Err(ApiError::bad("a filter's id is lowercase letters, digits, - and _"));
    }
    let label = labelled(args, "label", 40)?;
    let key = format!("{}.{id}", state.shared.id);
    let rows = arg(args, "rows").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let settings = read_settings(rows, &key, &Map::new())?;
    {
        let mut registry = state.shared.registry();
        let filter = Filter { id: id.to_owned(), key: key.clone(), label, settings };
        match registry.filters.iter().position(|f| f.key == key) {
            Some(at) => {
                if let Some(was) = registry.filters.get_mut(at) {
                    *was = filter;
                }
            }
            None if registry.filters.len() >= MOST_FILTERS => {
                return Err(ApiError::refused("a plugin has at most 16 filters"));
            }
            None => registry.filters.push(filter),
        }
    }
    mark(state);
    Ok(json!({ "key": key }))
}

fn brushes_engine(state: &HostState, args: &Value) -> Answer {
    let id = text(args, "id")?;
    if !own_name(id) {
        return Err(ApiError::bad("an engine's id is lowercase letters, digits, - and _"));
    }
    let label = labelled(args, "label", 40)?;
    let accepts: Vec<String> = arg(args, "accepts")
        .and_then(Value::as_array)
        .ok_or_else(|| ApiError::bad("`accepts` is a list of file endings"))?
        .iter()
        .map(|e| e.as_str().map(|e| e.trim_start_matches('.').to_ascii_lowercase()))
        .collect::<Option<_>>()
        .ok_or_else(|| ApiError::bad("`accepts` is a list of file endings"))?;
    let plain_ending = |e: &String| !e.is_empty() && e.len() <= 12 && e.bytes().all(|b| b.is_ascii_alphanumeric());
    if accepts.is_empty() || accepts.len() > MOST_ACCEPTS || !accepts.iter().all(plain_ending) {
        return Err(ApiError::bad("`accepts` is one to eight file endings, letters and digits"));
    }
    {
        let mut registry = state.shared.registry();
        let engine = BrushEngine { id: id.to_owned(), label, accepts };
        match registry.engines.iter().position(|e| e.id == id) {
            Some(at) => {
                if let Some(was) = registry.engines.get_mut(at) {
                    *was = engine;
                }
            }
            None if registry.engines.len() >= MOST_ENGINES => {
                return Err(ApiError::refused("a plugin is at most four brush engines"));
            }
            None => registry.engines.push(engine),
        }
    }
    mark(state);
    Ok(json!({}))
}

/// The keys `args` names: `key` (as the keyboard's shortcuts name keys) and `ctrl`, `shift`,
/// `alt`.
fn combo_of(args: &Value) -> Result<KeyCombo, ApiError> {
    let key = crate::keys::key_name(text(args, "key")?);
    let named = key.chars().count() == 1 && key.chars().all(|c| c.is_ascii_alphanumeric() || ",.[]-=".contains(c));
    let special = ["delete", "space", "escape", "left", "right", "up", "down"].contains(&key.as_str());
    if !named && !special {
        return Err(ApiError::bad("`key` is a letter, a digit, , . [ ] - = or delete, space, escape, an arrow"));
    }
    Ok(KeyCombo {
        key,
        command: flag(args, "ctrl")?.unwrap_or(false),
        shift: flag(args, "shift")?.unwrap_or(false),
        alt: flag(args, "alt")?.unwrap_or(false),
    })
}

fn keys_bind(state: &HostState, args: &Value) -> Answer {
    let keys = combo_of(args)?;
    let command = text(args, "command")?;
    let command = if command.contains(':') || state.shared.app.commands.has(command) {
        command.to_owned()
    } else if own_name(command) {
        format!("{}:{command}", state.shared.id)
    } else {
        return Err(ApiError::bad("`command` names a command"));
    };
    // the app's own keys come first: keys it uses are refused
    if let Some(runs) = state.shared.app.keys.key_used(&keys) {
        return Err(ApiError::refused(format!("{} already runs {runs}", keys.text())));
    }
    {
        let mut registry = state.shared.registry();
        registry.keys.retain(|k| k.keys != keys);
        if registry.keys.len() >= MOST_KEYS {
            return Err(ApiError::refused("a plugin binds at most 256 keys"));
        }
        registry.keys.push(KeyBinding { keys: keys.clone(), command });
    }
    mark(state);
    Ok(json!({ "shows": keys.text() }))
}

/// A setting of plugin `shared` set from its card (kept under `key`): kept, and the plugin told.
/// The value it is set to; none if it isn't one of its settings.
pub(crate) fn set_setting(shared: &HostShared, key: &str, value: &Value) -> Option<Value> {
    let set = {
        let mut registry = shared.registry();
        let setting = registry.settings.iter_mut().find(|s| s.key() == key)?;
        setting.set(value)?;
        setting.value()
    };
    let short = key.rsplit('.').next().unwrap_or_default().to_owned();
    if let Ok(mut kept) = shared.kept.lock() {
        kept.settings.insert(short.clone(), set.clone());
        kept.write(shared.store.as_deref(), &shared.id);
    }
    shared.post(json!({ "type": "setting", "key": short, "value": set }));
    Some(set)
}

/// Setting `key` of plugin `id`, which isn't running, set to `value` and kept for it (read as it
/// starts): the value it took; none if it has no such setting.
pub(crate) fn set_kept_setting(
    store: Option<&Path>,
    id: &str,
    given: &[Value],
    key: &str,
    value: &Value,
) -> Option<Value> {
    let mut kept = Kept::read(store, id);
    let mut setting = kept.settings_of(id, given).into_iter().find(|s| s.key() == key)?;
    setting.set(value)?;
    let set = setting.value();
    let short = key.rsplit('.').next().unwrap_or_default().to_owned();
    kept.settings.insert(short, set.clone());
    kept.write(store, id).then_some(set)
}

/// `brushes.import` with `once`, a key of the plugin's storage: the brushes taken in unless that key
/// is there, and the key kept, in one call. A plugin that imports and then notes it in a call of its
/// own can be turned off between the two, and brings its brushes again at its next start.
fn import_once(state: &mut HostState, mut args: Value) -> Answer {
    // (one at a time: the copy of a plugin turned off may still be in here as the next one starts)
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = super::host::locked(&ONE);
    let key = text(&args, "once")?.to_owned();
    // as the file has it: another copy may have noted it since this one started. One that can't be
    // read just now may hold the note: nothing is brought in until that is known
    let kept = Kept::read(state.shared.store.as_deref(), &state.shared.id);
    if kept.unread {
        return Err(busy());
    }
    if let Some(noted) = kept.storage.get(&key).cloned() {
        super::host::locked(&state.shared.kept).storage.insert(key, noted);
        return Ok(json!({ "imported": false }));
    }
    if super::host::locked(&state.shared.kept).storage.contains_key(&key) {
        return Ok(json!({ "imported": false }));
    }
    if let Some(args) = args.as_object_mut() {
        args.remove("once");
    }
    let answer = call(state, "brushes.import", args)?;
    storage_change(state, "storage.set", &json!({ "key": key, "value": 1 }))?;
    Ok(answer)
}

fn busy() -> ApiError {
    ApiError::new("busy", "what was stored can't be read just now: try again later")
}

/// What the plugin keeps, once it is known: one whose file can't be read just now is told so, not that
/// it kept nothing.
fn storage_of(state: &HostState) -> Result<MutexGuard<'_, Kept>, ApiError> {
    let Ok(mut kept) = state.shared.kept.lock() else { return Err(ApiError::refused("storage is unavailable")) };
    if !kept.again(state.shared.store.as_deref(), &state.shared.id) {
        return Err(busy());
    }
    Ok(kept)
}

fn storage_change(state: &HostState, method: &str, args: &Value) -> Answer {
    let key = text(args, "key")?;
    if key.is_empty() || key.len() > 200 {
        return Err(ApiError::bad("`key` is 1 to 200 characters"));
    }
    let mut kept = storage_of(state)?;
    let before = kept.storage.get(key).cloned();
    if method == "storage.set" {
        kept.storage.insert(key.to_owned(), arg(args, "value").cloned().unwrap_or(Value::Null));
    } else {
        kept.storage.remove(key);
    }
    if kept.bytes().len() > MOST_KEPT {
        match before {
            Some(was) => kept.storage.insert(key.to_owned(), was),
            None => kept.storage.remove(key),
        };
        return Err(ApiError::new("too_big", "a plugin stores at most 1 MiB"));
    }
    if !kept.write(state.shared.store.as_deref(), &state.shared.id) {
        return Err(ApiError::refused("it couldn't be kept"));
    }
    Ok(json!({}))
}

/// Where `args.path` is in the plugin's own folder: never out of it.
fn data_path(state: &HostState, args: &Value) -> Result<PathBuf, ApiError> {
    let path = text(args, "path")?;
    if !safe_path(path) {
        return Err(ApiError::refused("a path is plain names, `/` between them, inside the plugin's own folder"));
    }
    let store = state.shared.store.as_deref().ok_or_else(|| ApiError::unsupported("no plugin folder"))?;
    Ok(data_folder(store, &state.shared.id).join(path))
}

fn files_list(state: &HostState, args: &Value) -> Answer {
    let store = state.shared.store.as_deref().ok_or_else(|| ApiError::unsupported("no plugin folder"))?;
    let folder = match opt_text(args, "path")? {
        Some(path) if safe_path(path) => data_folder(store, &state.shared.id).join(path),
        Some(_) => return Err(ApiError::refused("a path is plain names inside the plugin's own folder")),
        None => data_folder(store, &state.shared.id),
    };
    let mut listed = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&folder) {
        for entry in entries.flatten().take(MOST_LISTED) {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else { continue };
            // (what is being written beside a file)
            if name.starts_with('.') || name.ends_with(".saving") {
                continue;
            }
            let meta = entry.metadata().ok();
            listed.push(json!({
                "name": name,
                "folder": meta.as_ref().is_some_and(std::fs::Metadata::is_dir),
                "size": meta.map_or(0, |m| m.len()),
            }));
        }
    }
    Ok(Value::Array(listed))
}

fn http_request(state: &HostState, args: &Value) -> Answer {
    let url = text(args, "url")?;
    if !(url.starts_with("https://") || url.starts_with("http://"))
        || url.len() > craft_plugin_host::network::LONGEST_URL
    {
        return Err(ApiError::bad("`url` is an http or https address"));
    }
    let method = opt_text(args, "method")?.unwrap_or("GET").to_ascii_uppercase();
    if !matches!(method.as_str(), "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS") {
        return Err(ApiError::bad("no such method"));
    }
    let headers: Vec<(String, String)> = match arg(args, "headers") {
        None => Vec::new(),
        Some(Value::Object(headers)) => headers
            .iter()
            .map(|(name, value)| {
                value
                    .as_str()
                    .map(|v| (name.clone(), v.to_owned()))
                    .ok_or_else(|| ApiError::bad("a header's value is text"))
            })
            .collect::<Result<_, _>>()?,
        Some(_) => return Err(ApiError::bad("`headers` is an object")),
    };
    let body = match opt_text(args, "body")? {
        Some(body) => unbase64(body).ok_or_else(|| ApiError::bad("`body` is base64"))?,
        None => Vec::new(),
    };
    if body.len() > MOST_FILE {
        return Err(ApiError::new("too_big", "the body is too big"));
    }
    let (plugins, platform) = state
        .shared
        .plugins
        .upgrade()
        .and_then(|p| p.platform().map(|platform| (p, platform)))
        .ok_or_else(|| ApiError::unsupported("this app can't make requests for plugins"))?;
    // made only once the person let it, to the domains its manifest names
    let store = state.shared.store.as_deref().ok_or_else(|| ApiError::unsupported("no plugin folder"))?;
    let (name, domains) =
        plugins.network_of(&state.shared.id).ok_or_else(|| ApiError::new("not_allowed", "this plugin isn't listed"))?;
    let check = craft_plugin_host::network::check(&package::ToonStorage, store, &state.shared.id, &domains, url);
    if check == craft_plugin_host::network::Check::Asking {
        plugins.network_asked(&name);
    }
    if let Some(error) = check.error() {
        return Err(error);
    }
    drop(plugins);
    let request = state.shared.number();
    let asked = craft_plugin_host::app::Request { method, url: url.to_owned(), headers, body };
    let shared = Arc::downgrade(&state.shared);
    let spawned = std::thread::Builder::new().name("plugin request".into()).spawn(move || {
        let message = fetched(platform, &domains, request, asked);
        if let Some(shared) = shared.upgrade() {
            shared.post(message);
        }
    });
    spawned.map_err(|_| ApiError::refused("the request couldn't start"))?;
    Ok(json!({ "request": request }))
}

/// The app's platform as the shared host asks it to fetch.
struct Fetcher(Arc<dyn super::PluginPlatform>);

impl Fetcher {
    fn fetch(&self, request: craft_plugin_host::app::Request) -> craft_plugin_host::app::Response {
        let headers = request.headers.into_iter().map(|(name, value)| super::PluginHeader { name, value }).collect();
        let request = super::PluginRequest { method: request.method, url: request.url, headers, body: request.body };
        let answer = self.0.fetch(request);
        craft_plugin_host::app::Response {
            status: answer.status,
            headers: answer.headers.into_iter().map(|h| (h.name, h.value)).collect(),
            body: answer.body,
            error: answer.error,
        }
    }
}

/// The `http` message plugin request `request` comes back as: made through `platform` (which
/// follows no redirect), each redirect followed only to an address within `domains`
/// (`craft_plugin_host::network::follow`), with the address its answer came from.
pub(crate) fn fetched(
    platform: Arc<dyn super::PluginPlatform>,
    domains: &[String],
    request: u64,
    asked: craft_plugin_host::app::Request,
) -> Value {
    let platform = Fetcher(platform);
    let followed = craft_plugin_host::network::follow(domains, asked, |hop| platform.fetch(hop));
    let answer = followed.response;
    let headers: Map<String, Value> =
        answer.headers.into_iter().map(|(name, value)| (name.to_ascii_lowercase(), Value::String(value))).collect();
    let mut message = json!({
        "type": "http", "request": request, "status": answer.status, "headers": headers,
        "body": base64(&answer.body), "url": followed.url,
    });
    if let (Some(error), Some(m)) = (answer.error, message.as_object_mut()) {
        m.insert("error".into(), Value::String(error));
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_goes_there_and_back() {
        for bytes in [&b""[..], b"f", b"fo", b"foo", b"foob", b"fooba", b"foobar", &[0, 255, 128, 7]] {
            let text = base64(bytes);
            assert_eq!(unbase64(&text).unwrap(), bytes, "{text}");
        }
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(unbase64("Zm9v YmE=").unwrap(), b"fooba");
        assert!(unbase64("Zm9v*").is_none());
    }

    /// The functions the language-neutral description (`docs/tooncraft-plugin.wit`) gives through
    /// `call`, as methods: `interface.function`, in snake_case.
    fn described() -> Vec<String> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/tooncraft-plugin.wit");
        let text = std::fs::read_to_string(path).unwrap();
        let mut methods = Vec::new();
        let mut interface = String::new();
        for line in text.lines().map(str::trim) {
            if let Some(name) = line.strip_prefix("interface ").and_then(|l| l.strip_suffix(" {")) {
                interface = name.to_owned();
            } else if let Some((name, _)) = line.split_once(": func(") {
                // its own core functions, and what the plugin exports, aren't methods
                if !matches!(interface.as_str(), "pixels" | "masks" | "guest" | "log") {
                    methods.push(format!("{interface}.{}", name.trim_start_matches('%').replace('-', "_")));
                }
            }
        }
        methods
    }

    #[test]
    fn every_method_the_interface_describes_is_one_the_app_answers_and_back() {
        let methods = described();
        let project = super::super::artwork::METHODS;
        let mut answered: Vec<String> = HOST_METHODS.iter().chain(project).map(|m| (*m).to_owned()).collect();
        let mut listed = methods.clone();
        answered.sort();
        listed.sort();
        assert_eq!(listed, answered, "the WIT and the app's methods differ");
        let app = super::super::artwork::ToonApp::new(std::sync::Weak::new()).side();
        let shared =
            HostShared::new("jane.test".into(), "Test".into(), "1.0.0".into(), None, std::sync::Weak::new(), app);
        let mut state = HostState::bare(shared);
        for method in &methods {
            if let Err(e) = call(&mut state, method, Value::Null) {
                assert_ne!(e.code, "unknown_method", "{method} is described but the app doesn't answer it");
            }
        }
        assert_eq!(call(&mut state, "layers.explode", Value::Null).unwrap_err().code, "unknown_method");
    }

    #[test]
    fn own_names_are_plain() {
        assert!(own_name("add-grid") && own_name("a_1"));
        assert!(!own_name("Add") && !own_name("1a") && !own_name("a.b") && !own_name("") && !own_name(&"a".repeat(41)));
    }

    /// Another program (a virus checker, a sync client) has its file open as the plugin starts.
    #[test]
    fn what_a_plugin_stored_isnt_written_over_while_it_cant_be_read() {
        let dir = std::env::temp_dir().join(format!("tooncraft-kept-unread-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("jane.grid").join("storage.json");
        std::fs::create_dir_all(dir.join("jane.grid")).unwrap();
        let was = br#"{"settings":{"size":9.0},"storage":{"count":3,"name":"Mine"},"rows":[{"key":"size"}]}"#;
        std::fs::write(&path, was).unwrap();
        let start = || {
            let app = super::super::artwork::ToonApp::new(std::sync::Weak::new()).side();
            let (id, version) = ("jane.grid".to_owned(), "1.0.0".to_owned());
            let weak = std::sync::Weak::new();
            HostState::bare(HostShared::new(id, "Test".into(), version, Some(dir.clone()), weak, app))
        };
        let Some(shut) = crate::unreadable_tests::Shut::at(&path) else { return };
        let (mut state, mut other) = (start(), start());
        let set = json!({ "key": "count", "value": 1 });
        for (method, args) in [
            ("storage.get", json!({ "key": "count" })),
            ("storage.set", set.clone()),
            ("storage.delete", json!({ "key": "name" })),
            ("storage.keys", Value::Null),
            ("brushes.import", json!({ "once": "stock", "data": "" })),
        ] {
            assert_eq!(call(&mut state, method, args).unwrap_err().code, "busy", "{method}");
        }
        // what its card set meanwhile waits
        {
            let mut kept = state.shared.kept.lock().unwrap();
            kept.settings.insert("on".into(), json!(true));
            assert!(!kept.write(Some(&dir), "jane.grid"));
        }
        drop(shut);
        assert_eq!(std::fs::read(&path).unwrap(), was, "as it was");
        // readable again: its settings' rows start at what was kept,
        let row = json!({ "type": "slider", "key": "size", "label": "Size", "least": 0, "most": 20, "value": 4 });
        call(&mut other, "ui.settings", json!({ "rows": [row] })).unwrap();
        assert_eq!(other.shared.registry().settings[0].number(), 9.0);
        // and all of it is there, and what was set since
        std::fs::write(&path, was).unwrap();
        assert_eq!(call(&mut state, "storage.get", json!({ "key": "count" })).unwrap(), json!({ "value": 3 }));
        call(&mut state, "storage.set", set).unwrap();
        let read = Kept::read(Some(&dir), "jane.grid");
        assert_eq!(Value::Object(read.storage), json!({ "count": 1, "name": "Mine" }));
        assert_eq!(Value::Object(read.settings), json!({ "size": 9.0, "on": true }));
        assert_eq!(read.rows, [json!({ "key": "size" })]);
        assert_eq!(std::fs::read_dir(dir.join("jane.grid")).unwrap().count(), 1, "nothing put aside");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_a_plugin_stores_is_kept_whole_and_read_again() {
        let dir = std::env::temp_dir().join(format!("tooncraft-kept-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut kept = Kept::default();
        kept.storage.insert("count".into(), json!(3));
        kept.settings.insert("spacing".into(), json!(24.0));
        assert!(kept.write(Some(&dir), "jane.grid"));
        let read = Kept::read(Some(&dir), "jane.grid");
        assert_eq!(read.storage.get("count"), Some(&json!(3)));
        assert_eq!(read.settings.get("spacing"), Some(&json!(24.0)));
        let names: Vec<String> = std::fs::read_dir(dir.join("jane.grid"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, ["storage.json"]);
        // a damaged file is nothing kept, and is put aside
        std::fs::write(dir.join("jane.grid").join("storage.json"), b"{").unwrap();
        let read = Kept::read(Some(&dir), "jane.grid");
        assert!(read.storage.is_empty() && !read.unread);
        assert_eq!(std::fs::read(dir.join("jane.grid").join("storage.json.damaged")).unwrap(), b"{");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
