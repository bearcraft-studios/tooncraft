//! ToonCraft's side of the plugin host ([`super::caps`]): the project open as plugins reach it,
//! mapped onto scenes, rows, drawings and drawing layers, and the app's commands by name. Each
//! method that changes the project begins the message's step ([`ToonApp::change`]): what one
//! message changes is one step undo takes back.

use std::cell::Cell;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::project::{AnimationLayer, DrawingLayer};

use super::Plugins;
use super::api::{
    Answer, ApiError, MOST_FILE, base64, flag, labelled, number, opt_number, opt_text, opt_whole, plain, text,
    unbase64, whole,
};
use super::caps::{AppCommands, AppKeys, AppSide, Area, ArtworkAccess, FilterTargets, PluginRef, Step};
use super::commands::{self, AppCommand, CommandRefused};
use super::engines::{BRUSH_KEY, Binding};
use super::host::HostShared;
use crate::keys::KeyCombo;

mod layer_keys;
mod rig;
#[cfg(test)]
mod tests;

/// The longest a plugin's change waits for a stroke being drawn to end, before it goes ahead.
const MOST_PEN_WAIT: Duration = Duration::from_secs(120);

thread_local! {
    /// The open of a project (see [`crate::State::opens`]) that the message this thread's plugin is
    /// at works on: the one open at its first look at it.
    // (const already: clippy asks for it all the same where the target's thread locals aren't
    // native, Android's)
    #[allow(clippy::missing_const_for_thread_local)]
    static WORKS_ON: Cell<Option<u64>> = const { Cell::new(None) };
}

/// Whether the project open is the one the message under way works on. One opened since is not: the
/// rows and layers the plugin names by their ids are the other's.
fn same_project(st: &crate::State) -> bool {
    WORKS_ON.with(|on| {
        let opened = on.get().unwrap_or(st.opens);
        on.set(Some(opened));
        opened == st.opens
    })
}

/// The methods on the project ToonCraft answers.
pub(crate) const METHODS: &[&str] = &[
    "document.info",
    "rows.list",
    "rows.add",
    "rows.select",
    "rows.delete",
    "rows.set",
    "drawings.list",
    "drawings.add",
    "layers.list",
    "layers.add",
    "layers.select",
    "layers.delete",
    "layers.duplicate",
    "layers.set",
    "selection.get",
    "selection.set_rect",
    "selection.clear",
    "selection.invert",
    "brush.get",
    "brush.set",
    "colour.get",
    "colour.set",
    "tool.get",
    "tool.set",
    "brushes.import",
    "brush.data",
    "brush.set_data",
    "view.get",
    "view.set",
    "effects.list",
    "effects.set",
    "effects.key",
    "bones.list",
    "document.data",
    "document.set_data",
    "document.data_keys",
    "document.join_step",
    "layers.keys",
    "layers.set_keys",
    "layers.key",
    "vector.points",
    "vector.set",
];

/// ToonCraft's side: the session plugins work on.
pub(crate) struct ToonApp {
    session: Mutex<Weak<crate::Shared>>,
    plugins: Weak<Plugins>,
}

impl ToonApp {
    pub(crate) fn new(plugins: Weak<Plugins>) -> Arc<ToonApp> {
        Arc::new(ToonApp { session: Mutex::new(Weak::new()), plugins })
    }

    /// Its capabilities, as a plugin's host is handed them.
    pub(crate) fn side(self: &Arc<Self>) -> AppSide {
        AppSide {
            artwork: Arc::clone(self) as Arc<dyn ArtworkAccess>,
            commands: Arc::clone(self) as Arc<dyn AppCommands>,
            values: crate::app_values::VALUES,
            keys: Arc::clone(self) as Arc<dyn AppKeys>,
            filters: Arc::clone(self) as Arc<dyn FilterTargets>,
        }
    }

    /// Session `shared` the one plugins work on from now.
    pub(crate) fn take_session(&self, shared: &Arc<crate::Shared>) {
        *super::lock(&self.session) = Arc::downgrade(shared);
    }

    pub(crate) fn session(&self) -> Option<Arc<crate::Shared>> {
        super::lock(&self.session).upgrade()
    }

    /// The current tool and the id of the brush it holds.
    pub(crate) fn brush_in_hand(&self) -> Option<(crate::editor::Tool, String)> {
        self.read(|st| (st.editor.tool(), st.editor.brush().id.clone()))
    }

    /// Plugin `by`'s host, if it runs.
    fn host_of(&self, by: PluginRef<'_>) -> Option<Arc<HostShared>> {
        self.plugins.upgrade()?.host(by.id)
    }

    /// Whether plugin `by` is asked to stop.
    fn stopping(&self, by: PluginRef<'_>) -> bool {
        self.host_of(by).is_some_and(|h| h.stopping())
    }

    /// Something the interface shows changed by plugin `by`: it is woken once its message is done.
    fn mark(&self, by: PluginRef<'_>) {
        if let Some(host) = self.host_of(by) {
            host.mark_dirty();
        }
    }

    /// The plugins told the project as it is now, so their own change sets off no event.
    fn seen(&self, st: &crate::State) {
        if let Some(plugins) = self.plugins.upgrade() {
            plugins.seen(st);
        }
    }

    /// `f` run on the project open, as a change by plugin `by`: one step with the rest of the
    /// message's (`step`). A stroke being drawn ends as the pen lifts, never cut short by a plugin:
    /// each change waits for the pen (and that wait isn't counted against its time), and the pen is
    /// looked at under the same hold of the session as the change. None with no project open (or
    /// another than the message began on), or while rows are still being rasterized.
    fn change<T>(&self, by: PluginRef<'_>, step: &mut Step, f: impl FnOnce(&mut crate::State) -> T) -> Option<T> {
        let session = self.session()?;
        let started = Instant::now();
        loop {
            {
                let mut st = session.state.lock();
                if !same_project(&st) {
                    return None;
                }
                let waited_out = started.elapsed() >= MOST_PEN_WAIT || self.stopping(by);
                // (rows being rasterized: waited for as the pen is, and never changed under it)
                let rasterizing = st.editor.rasterizing();
                if rasterizing && (waited_out || step.begun) {
                    step.waited += started.elapsed();
                    return None;
                }
                if !rasterizing && (!st.editor.stroking() || waited_out) {
                    step.waited += started.elapsed();
                    // (on with the message's step, or a new one after one of the person's)
                    st.editor.begin_plugin_step();
                    step.begun = true;
                    return Some(f(&mut st));
                }
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    /// `f` run on the session's state by plugin `by` for what is no undo step (the colour, the
    /// tool, the brush's size): no wait for the pen. None with no project open.
    fn touch<T>(&self, by: PluginRef<'_>, f: impl FnOnce(&mut crate::State) -> T) -> Option<T> {
        let session = self.session()?;
        let mut st = session.state.lock();
        if !same_project(&st) {
            return None;
        }
        let out = f(&mut st);
        // its own change sets off no event
        self.seen(&st);
        drop(st);
        session.wake.notify_all();
        self.mark(by);
        Some(out)
    }

    /// `f` run on the project open, to read it. None with no project open.
    fn read<T>(&self, f: impl FnOnce(&crate::State) -> T) -> Option<T> {
        let session = self.session()?;
        let st = session.state.lock();
        Some(f(&st))
    }

    /// The app's own method `name` (`app.canvas.<name>`, generated) called by plugin `by` on the
    /// project open: what it changes one step with the rest of the message's, begun (the pen
    /// waited for) before it runs. None if there is no such method.
    pub(crate) fn call_canvas(
        &self,
        by: PluginRef<'_>,
        step: &mut Step,
        name: &str,
        args: &Value,
    ) -> Option<Result<Value, ApiError>> {
        if !super::app_api::has_canvas(name) {
            return None;
        }
        let Some(session) = self.session() else { return Some(Err(ApiError::no_document())) };
        if self.change(by, step, |_| ()).is_none() {
            return Some(Err(ApiError::no_document()));
        }
        let answered = super::app_api::call_canvas(&crate::Session::over(Arc::clone(&session)), name, args)?;
        session.wake.notify_all();
        self.mark(by);
        Some(answered.map_err(ApiError::bad))
    }
}

/// A method being answered: for whom, and the step its changes go into.
struct Call<'a> {
    app: &'a ToonApp,
    by: PluginRef<'a>,
    step: &'a mut Step,
}

impl Call<'_> {
    fn change<T>(&mut self, f: impl FnOnce(&mut crate::State) -> T) -> Option<T> {
        self.app.change(self.by, self.step, f)
    }

    fn touch<T>(&mut self, f: impl FnOnce(&mut crate::State) -> T) -> Option<T> {
        self.app.touch(self.by, f)
    }

    fn read<T>(&self, f: impl FnOnce(&crate::State) -> T) -> Option<T> {
        self.app.read(|st| same_project(st).then(|| f(st))).flatten()
    }
}

/// Something the interface shows changed: it is woken once the message is done.
fn mark(state: &Call<'_>) {
    state.app.mark(state.by);
}

impl ArtworkAccess for ToonApp {
    fn methods(&self) -> &'static [&'static str] {
        METHODS
    }

    fn call(&self, by: PluginRef<'_>, step: &mut Step, method: &str, args: &Value) -> Answer {
        let state = &mut Call { app: self, by, step };
        match method {
            "document.info" => document_info(state),
            "effects.list" => rig::effects_list(state, args),
            "effects.set" => rig::effects_set(state, args),
            "effects.key" => rig::effects_key(state, args),
            "bones.list" => rig::bones_list(state, args),
            "document.data" | "document.data_keys" => rig::data(state, method, args),
            "document.set_data" => rig::set_data(state, args),
            "layers.keys" => layer_keys::keys_list(state, args),
            "layers.set_keys" => layer_keys::set_keys(state, args),
            "layers.key" => layer_keys::key(state, args),
            "vector.points" => layer_keys::points(state, args),
            "vector.set" => layer_keys::set_points(state, args),
            "document.join_step" => {
                let joins = state.change(|st| st.editor.join_plugin_step()).ok_or_else(ApiError::no_document)?;
                Ok(json!({ "joins": joins }))
            }
            "rows.list" => rows_list(state),
            "rows.add" => rows_add(state, args),
            "rows.select" => with_row(state, args, |e, i, _| {
                e.select_layer(i);
                true
            }),
            "rows.delete" => with_row(state, args, |e, i, _| e.delete_layer(i)),
            "rows.set" => rows_set(state, args),
            "drawings.list" => drawings_list(state, args),
            "drawings.add" => {
                let added = state.change(|st| st.editor.add_drawing()).ok_or_else(ApiError::no_document)?;
                if !added {
                    return Err(ApiError::refused("a drawing can't go on the selected row"));
                }
                let id = state.read(|st| st.editor.current_drawing().map(|d| d.id)).flatten();
                Ok(json!({ "id": id }))
            }
            "layers.list" => layers_list(state, args),
            "layers.add" => layers_add(state, args),
            "layers.select" => {
                let id = whole(args, "id")?;
                let done = state.change(|st| st.editor.plugin_select_layer(id)).ok_or_else(ApiError::no_document)?;
                if done { Ok(json!({})) } else { Err(ApiError::not_found("no such layer")) }
            }
            "layers.delete" => with_current_layer(state, args, |e, i| e.delete_drawing_layer(i)),
            "layers.duplicate" => {
                with_current_layer(state, args, |e, i| e.duplicate_drawing_layer(i))?;
                let id = state
                    .read(|st| {
                        st.editor
                            .current_drawing()
                            .and_then(|d| d.layers.get(st.editor.selected_drawing_layer()))
                            .map(|l| l.id)
                    })
                    .flatten();
                Ok(json!({ "id": id }))
            }
            "layers.set" => layers_set(state, args),
            "selection.get" => {
                let bounds = state.read(|st| st.editor.plugin_selection_bounds()).ok_or_else(ApiError::no_document)?;
                Ok(json!({ "active": bounds.is_some(), "bounds": bounds }))
            }
            "selection.set_rect" => {
                let (x, y, w, h) = (number(args, "x")?, number(args, "y")?, number(args, "w")?, number(args, "h")?);
                if w <= 0.0 || h <= 0.0 {
                    return Err(ApiError::bad("a rectangle has a width and a height"));
                }
                let ellipse = flag(args, "ellipse")?.unwrap_or(false);
                let rect = [x as f32, y as f32, (x + w) as f32, (y + h) as f32];
                state.change(|st| st.editor.plugin_select(rect, ellipse)).ok_or_else(ApiError::no_document)?;
                Ok(json!({}))
            }
            "selection.clear" => {
                state.change(|st| st.editor.plugin_select_none()).ok_or_else(ApiError::no_document)?;
                Ok(json!({}))
            }
            "selection.invert" => {
                state.change(|st| st.editor.plugin_select_invert()).ok_or_else(ApiError::no_document)?;
                Ok(json!({}))
            }
            "brush.get" => {
                let got = state.read(|st| {
                    let e = &st.editor;
                    json!({ "size": e.brush_size_px(), "strength": e.brush_strength(), "tool": commands::tool_label(e.tool()) })
                });
                got.ok_or_else(ApiError::no_document)
            }
            "brush.set" => {
                let (size, strength) = (opt_number(args, "size")?, opt_number(args, "strength")?);
                state
                    .touch(|st| {
                        if let Some(size) = size {
                            st.editor.set_brush_size_px(size.clamp(1.0, 10_000.0) as f32);
                        }
                        if let Some(strength) = strength {
                            st.editor.set_brush_strength(strength.clamp(0.0, 1.0) as f32);
                        }
                    })
                    .ok_or_else(ApiError::no_document)?;
                Ok(json!({}))
            }
            "colour.get" => {
                let rgb = state.read(|st| st.editor.colour().rgb_hex()).ok_or_else(ApiError::no_document)?;
                Ok(json!({ "rgb": rgb }))
            }
            "colour.set" => {
                let rgb = whole(args, "rgb")
                    .ok()
                    .filter(|&rgb| rgb <= 0xFF_FFFF)
                    .ok_or_else(|| ApiError::bad("`rgb` is 0xRRGGBB"))?;
                state
                    .touch(|st| st.editor.set_colour(Rgba::from_rgb_hex(rgb as u32)))
                    .ok_or_else(ApiError::no_document)?;
                Ok(json!({}))
            }
            "tool.get" => {
                let tool = state.read(|st| commands::tool_label(st.editor.tool())).ok_or_else(ApiError::no_document)?;
                Ok(json!({ "tool": tool }))
            }
            "tool.set" => {
                let name = text(args, "tool")?;
                let tool = commands::tool_named(name).ok_or_else(|| ApiError::bad(format!("no tool `{name}`")))?;
                let picked = state.touch(|st| st.editor.pick_tool(tool)).ok_or_else(ApiError::no_document)?;
                Ok(json!({ "done": picked }))
            }
            "brushes.import" => brushes_import(state, args),
            "brush.data" => {
                let (_, binding) = own_brush(state)?;
                let plugins = self.plugins.upgrade().ok_or_else(|| ApiError::refused("the app is closing"))?;
                let data = plugins
                    .engines
                    .data_of(&binding.data)
                    .ok_or_else(|| ApiError::not_found("the brush's data isn't kept any more"))?;
                Ok(json!({ "data": base64(&data) }))
            }
            "brush.set_data" => {
                let data = unbase64(text(args, "data")?).ok_or_else(|| ApiError::bad("`data` is base64"))?;
                if data.len() > MOST_FILE {
                    return Err(ApiError::new("too_big", "the brush's data is too big"));
                }
                let (id, binding) = own_brush(state)?;
                let plugins = self.plugins.upgrade().ok_or_else(|| ApiError::refused("the app is closing"))?;
                // kept, and how it looks made now (on the plugin's thread, the session not held)
                let sha = plugins.engines.keep_data(&data);
                plugins.engines.make_look_now(&binding.key, &data);
                let changed = Binding { key: binding.key, data: sha };
                let set = state
                    .touch(|st| {
                        let set = st.editor.set_brush_extra(&id, BRUSH_KEY, Some(changed.to_json(data.len())));
                        crate::brush_api::keep_library(st);
                        set
                    })
                    .ok_or_else(ApiError::no_document)?;
                if set { Ok(json!({})) } else { Err(ApiError::not_found("the brush isn't in the library any more")) }
            }
            "view.get" => {
                let turn = state.read(|st| st.editor.view().rotation()).ok_or_else(ApiError::no_document)?;
                Ok(json!({ "turn": turn }))
            }
            "view.set" => {
                let turn = opt_number(args, "turn")?;
                if turn.is_some_and(|t| !t.is_finite()) {
                    return Err(ApiError::bad("`turn` is radians"));
                }
                state
                    .touch(|st| {
                        if let Some(turn) = turn {
                            let e = &mut st.editor;
                            let vp = e.viewport();
                            let middle = tooncraft_engine::geom::Vec2::new(vp.width / 2.0, vp.height / 2.0);
                            let by = turn as f32 - e.view().rotation();
                            e.gesture(middle, tooncraft_engine::geom::Vec2::ZERO, 1.0, by);
                        }
                    })
                    .ok_or_else(ApiError::no_document)?;
                Ok(json!({}))
            }
            _ => Err(ApiError::unknown_method(method)),
        }
    }

    fn read_pixels(&self, layer: u64, a: Area) -> Option<Vec<u8>> {
        self.read(|st| st.editor.plugin_read_pixels(layer, a.x, a.y, a.w, a.h)).flatten()
    }

    fn can_write(&self, layer: u64) -> bool {
        self.read(|st| st.editor.plugin_can_write(layer)).unwrap_or(false)
    }

    fn write_pixels(&self, by: PluginRef<'_>, step: &mut Step, layer: u64, a: Area, rgba: &[u8]) -> bool {
        self.change(by, step, |st| st.editor.plugin_write_pixels(layer, a.x, a.y, a.w, a.h, rgba)).unwrap_or(false)
    }

    fn read_mask(&self, a: Area) -> Option<Vec<u8>> {
        self.read(|st| st.editor.plugin_read_mask(a.x, a.y, a.w, a.h)).flatten()
    }

    fn write_mask(&self, by: PluginRef<'_>, step: &mut Step, a: Area, mask: &[u8]) -> bool {
        self.change(by, step, |st| st.editor.plugin_write_mask(a.x, a.y, a.w, a.h, mask)).unwrap_or(false)
    }

    fn context(&self) -> Value {
        self.read(context_of).unwrap_or(Value::Null)
    }

    fn notice(&self, words: &str) {
        if let Some(session) = self.session() {
            session.state.lock().editor.plugin_notice(words.to_owned());
            session.wake.notify_all();
        }
    }

    fn end_step(&self, by: PluginRef<'_>, step: &mut Step) {
        WORKS_ON.set(None);
        if !std::mem::take(&mut step.begun) {
            return;
        }
        let Some(session) = self.session() else { return };
        let mut st = session.state.lock();
        st.editor.end_plugin_step(by.id);
        // its own change sets off no event
        self.seen(&st);
        drop(st);
        session.wake.notify_all();
        self.mark(by);
    }
}

impl FilterTargets for ToonApp {
    fn filter_layers(&self, whole_frame: bool) -> Vec<u64> {
        self.read(|st| st.editor.plugin_filter_layers(whole_frame)).unwrap_or_default()
    }
}

impl AppCommands for ToonApp {
    fn list(&self) -> Vec<craft_plugin_host::app::CommandInfo> {
        let all = commands::app_commands().into_iter();
        all.map(|c| craft_plugin_host::app::CommandInfo { name: c.name, label: c.label, group: c.group, args: c.args })
            .collect()
    }

    fn has(&self, name: &str) -> bool {
        commands::is_app_command(name)
    }

    /// Done now when the core does it (by a plugin, one step with the rest of its message), queued
    /// for the interface when only it can.
    fn run(&self, by: Option<(PluginRef<'_>, &mut Step)>, name: &str, args: &Value) -> Answer {
        let command = commands::resolve(name, args).map_err(|why| match why {
            CommandRefused::Unknown => ApiError::not_found(format!("no command `{name}`")),
            CommandRefused::BadArguments => ApiError::bad(format!("`{name}` was given arguments it can't take")),
        })?;
        if let AppCommand::Shortcut(s) = command
            && commands::interface_only(s)
        {
            let plugins = self.plugins.upgrade().ok_or_else(|| ApiError::refused("the app is closing"))?;
            plugins.queue_command(s);
            match by {
                Some((by, _)) => self.mark(by),
                None => plugins.wake(),
            }
            return Ok(json!({ "queued": true }));
        }
        let session = self.session().ok_or_else(ApiError::no_document)?;
        let now = session.now();
        let done = match by {
            Some((by, step)) => {
                let done =
                    self.change(by, step, |st| commands::run(st, command, now)).ok_or_else(ApiError::no_document)?;
                self.mark(by);
                done
            }
            None => {
                let done = commands::run(&mut session.state.lock(), command, now);
                session.wake.notify_all();
                done
            }
        };
        Ok(json!({ "done": done }))
    }
}

impl AppKeys for ToonApp {
    fn key_used(&self, keys: &KeyCombo) -> Option<String> {
        let runs = self.read(|st| st.keymap.shortcut(keys)).flatten()?;
        Some(crate::keys::label(runs).to_owned())
    }
}

fn document_info(state: &Call<'_>) -> Answer {
    let info = state.read(|st| {
        let e = &st.editor;
        let (width, height) = e.canvas_size();
        let clip = e.clip();
        json!({
            "open": true,
            "width": width,
            "height": height,
            "fps": clip.map_or(24, |c| c.fps),
            "frame": e.frame(),
            "frames": clip.map_or(1, |c| c.length()),
            "scene": e.scene_index(),
            "scenes": e.project.scenes.len(),
            "revision": e.revision(),
        })
    });
    Ok(info.unwrap_or_else(|| json!({ "open": false })))
}

fn row_kind(r: &AnimationLayer) -> &'static str {
    if r.is_group() {
        "group"
    } else if r.is_camera() {
        "camera"
    } else if r.sound {
        "sound"
    } else if r.is_video() {
        "video"
    } else if !r.holds_drawings() {
        "transform"
    } else {
        "animation"
    }
}

fn layer_kind(l: &DrawingLayer) -> &'static str {
    if l.is_group() {
        "group"
    } else if l.is_symbol() {
        "symbol"
    } else if l.is_path() {
        "path"
    } else if l.is_text() {
        "text"
    } else if l.is_vector() {
        "vector"
    } else if l.is_pixel() {
        "pixel"
    } else {
        "other"
    }
}

fn rows_list(state: &Call<'_>) -> Answer {
    let rows = state.read(|st| {
        let e = &st.editor;
        let Some(clip) = e.clip() else { return Vec::new() };
        clip.layers
            .iter()
            .enumerate()
            .map(|(i, r)| {
                json!({
                    "id": r.id, "name": r.name, "kind": row_kind(r), "visible": r.visible, "locked": r.locked,
                    "opacity": r.opacity, "alpha_lock": r.alpha_lock, "onion_skin": r.onion_skin,
                    "depth": r.depth, "current": i == e.selected_layer(), "drawings": r.drawings.len(),
                })
            })
            .collect::<Vec<_>>()
    });
    rows.map(Value::Array).ok_or_else(ApiError::no_document)
}

fn new_name(args: &Value) -> Result<Option<String>, ApiError> {
    match opt_text(args, "name")? {
        Some(name) if plain(name, 200) => Ok(Some(name.trim().to_owned())),
        Some(_) => Err(ApiError::bad("`name` isn't plain words")),
        None => Ok(None),
    }
}

fn rows_add(state: &mut Call<'_>, args: &Value) -> Answer {
    let name = new_name(args)?;
    let id = state
        .change(|st| {
            let e = &mut st.editor;
            if !e.add_layer() {
                return None;
            }
            let at = e.selected_layer();
            if let Some(name) = &name {
                e.rename_layer(at, name);
            }
            e.clip().and_then(|c| c.layers.get(at)).map(|r| r.id)
        })
        .ok_or_else(ApiError::no_document)?;
    id.map(|id| json!({ "id": id })).ok_or_else(|| ApiError::refused("a row can't be added here"))
}

/// `change` made to row `args.id` (the editor, its place, its id): whether it did.
fn with_row(
    state: &mut Call<'_>,
    args: &Value,
    change: impl FnOnce(&mut crate::editor::Editor, usize, u64) -> bool,
) -> Answer {
    let id = whole(args, "id")?;
    let found = state.read(|st| st.editor.row_index(id)).ok_or_else(ApiError::no_document)?;
    if found.is_none() {
        return Err(ApiError::not_found("no such row"));
    }
    let done = state
        .change(|st| st.editor.row_index(id).is_some_and(|i| change(&mut st.editor, i, id)))
        .ok_or_else(ApiError::no_document)?;
    Ok(json!({ "done": done }))
}

fn rows_set(state: &mut Call<'_>, args: &Value) -> Answer {
    let id = whole(args, "id")?;
    let name = new_name(args)?;
    let opacity = opt_number(args, "opacity")?.map(|o| o.clamp(0.0, 1.0) as f32);
    let (visible, locked, onion, alpha) =
        (flag(args, "visible")?, flag(args, "locked")?, flag(args, "onion_skin")?, flag(args, "alpha_lock")?);
    let done = state
        .change(|st| {
            st.editor.plugin_edit_row(id, |r| {
                let before = r.clone();
                if let Some(name) = &name {
                    r.name.clone_from(name);
                }
                if let Some(o) = opacity {
                    r.opacity = o;
                }
                if let Some(v) = visible {
                    r.visible = v;
                }
                if let Some(v) = locked {
                    r.locked = v;
                }
                if let Some(v) = onion {
                    r.onion_skin = v;
                }
                if let Some(v) = alpha {
                    r.alpha_lock = v;
                }
                *r != before
            })
        })
        .ok_or_else(ApiError::no_document)?;
    let known = state.read(|st| st.editor.row_index(id).is_some()).unwrap_or(false);
    if !known {
        return Err(ApiError::not_found("no such row"));
    }
    Ok(json!({ "done": done }))
}

fn drawings_list(state: &Call<'_>, args: &Value) -> Answer {
    let row = opt_whole(args, "row")?;
    let listed = state.read(|st| {
        let e = &st.editor;
        let clip = e.clip()?;
        let index = match row {
            Some(id) => e.row_index(id)?,
            None => e.selected_layer(),
        };
        let r = clip.layers.get(index)?;
        Some(
            r.drawings
                .iter()
                .map(|d| json!({ "id": d.id, "start": d.start, "length": d.length.max(1), "layers": d.layers.len() }))
                .collect::<Vec<_>>(),
        )
    });
    match listed {
        None => Err(ApiError::no_document()),
        Some(None) => Err(ApiError::not_found("no such row")),
        Some(Some(list)) => Ok(Value::Array(list)),
    }
}

fn layers_list(state: &Call<'_>, args: &Value) -> Answer {
    let (row, frame) = (opt_whole(args, "row")?, opt_whole(args, "frame")?);
    let listed = state.read(|st| {
        let e = &st.editor;
        let clip = e.clip()?;
        let index = match row {
            Some(id) => e.row_index(id)?,
            None => e.selected_layer(),
        };
        let r = clip.layers.get(index)?;
        let at = frame.map_or(e.frame(), |f| u32::try_from(f).unwrap_or(u32::MAX));
        let current = index == e.selected_layer() && at == e.frame();
        let chosen = e.selected_drawing_layer();
        let Some(d) = r.drawings.iter().find(|d| d.covers(at)) else { return Some(Vec::new()) };
        Some(
            d.layers
                .iter()
                .enumerate()
                .map(|(i, l)| {
                    json!({
                        "id": l.id, "name": l.name, "kind": layer_kind(l), "visible": l.visible,
                        "locked": l.locked, "opacity": l.opacity, "alpha_lock": l.alpha_lock,
                        "depth": l.depth, "current": current && i == chosen, "row": r.id, "drawing": d.id,
                        "width": l.pixels.width(), "height": l.pixels.height(),
                    })
                })
                .collect::<Vec<_>>(),
        )
    });
    match listed {
        None => Err(ApiError::no_document()),
        Some(None) => Err(ApiError::not_found("no such row")),
        Some(Some(list)) => Ok(Value::Array(list)),
    }
}

fn layers_add(state: &mut Call<'_>, args: &Value) -> Answer {
    let name = new_name(args)?;
    let id = state
        .change(|st| {
            let e = &mut st.editor;
            if !e.add_drawing_layer() {
                return None;
            }
            let at = e.selected_drawing_layer();
            if let Some(name) = &name {
                e.rename_drawing_layer(at, name);
            }
            e.current_drawing().and_then(|d| d.layers.get(at)).map(|l| l.id)
        })
        .ok_or_else(ApiError::no_document)?;
    id.map(|id| json!({ "id": id }))
        .ok_or_else(|| ApiError::refused("the selected row takes no layer: it is locked or holds no drawings"))
}

/// `change` made to layer `args.id` of the current drawing, by its place there.
fn with_current_layer(
    state: &mut Call<'_>,
    args: &Value,
    change: impl FnOnce(&mut crate::editor::Editor, usize) -> bool,
) -> Answer {
    let id = whole(args, "id")?;
    let place = state
        .read(|st| st.editor.current_drawing().and_then(|d| d.layers.iter().position(|l| l.id == id)))
        .ok_or_else(ApiError::no_document)?;
    if place.is_none() {
        let anywhere = state.read(|st| st.editor.find_drawing_layer(id).is_some()).unwrap_or(false);
        return Err(if anywhere {
            ApiError::refused("only the current drawing's layers can be deleted or duplicated: select it first")
        } else {
            ApiError::not_found("no such layer")
        });
    }
    let done = state
        .change(|st| {
            let place = st.editor.current_drawing().and_then(|d| d.layers.iter().position(|l| l.id == id));
            place.is_some_and(|i| change(&mut st.editor, i))
        })
        .ok_or_else(ApiError::no_document)?;
    Ok(json!({ "done": done }))
}

fn layers_set(state: &mut Call<'_>, args: &Value) -> Answer {
    let id = whole(args, "id")?;
    let name = new_name(args)?;
    let opacity = opt_number(args, "opacity")?.map(|o| o.clamp(0.0, 1.0) as f32);
    let (visible, locked, alpha) = (flag(args, "visible")?, flag(args, "locked")?, flag(args, "alpha_lock")?);
    let known = state.read(|st| st.editor.find_drawing_layer(id).is_some()).ok_or_else(ApiError::no_document)?;
    if !known {
        return Err(ApiError::not_found("no such layer"));
    }
    let done = state
        .change(|st| {
            st.editor.plugin_edit_layer(id, |l| {
                let before = (l.name.clone(), l.opacity, l.visible, l.locked, l.alpha_lock);
                if let Some(name) = &name {
                    l.name.clone_from(name);
                }
                if let Some(o) = opacity {
                    l.opacity = o;
                }
                if let Some(v) = visible {
                    l.visible = v;
                }
                if let Some(v) = locked {
                    l.locked = v;
                }
                if let Some(v) = alpha {
                    l.alpha_lock = v;
                }
                (l.name.clone(), l.opacity, l.visible, l.locked, l.alpha_lock) != before
            })
        })
        .ok_or_else(ApiError::no_document)?;
    Ok(json!({ "done": done }))
}

/// What a command is handed of the project: the row, the drawing and its layer selected, and the frame.
pub(crate) fn context_of(st: &crate::State) -> Value {
    let e = &st.editor;
    let row = e.clip().and_then(|c| c.layers.get(e.selected_layer())).map(|r| r.id);
    let drawing = e.current_drawing().map(|d| d.id);
    let layer = e.current_drawing().and_then(|d| d.layers.get(e.selected_drawing_layer())).map(|l| l.id);
    json!({ "row": row, "drawing": drawing, "layer": layer, "frame": e.frame() })
}

/// The brush a plugin's studio works on: the current tool's (the brush editor's while it is open),
/// if the plugin's own brush engine made it: its id and its binding to the engine.
fn own_brush(state: &Call<'_>) -> Result<(String, Binding), ApiError> {
    let found = state.read(|st| {
        let brush = st.editor.brush();
        Binding::of(brush).map(|b| (brush.id.clone(), b))
    });
    let found = found.ok_or_else(ApiError::no_document)?;
    found
        .filter(|(_, b)| b.plugin() == state.by.id)
        .ok_or_else(|| ApiError::not_found("the brush isn't one of this plugin's brush engines' brushes"))
}

fn brushes_import(state: &mut Call<'_>, args: &Value) -> Answer {
    let name = labelled(args, "name", 100)?;
    let data = unbase64(text(args, "data")?).ok_or_else(|| ApiError::bad("`data` is base64"))?;
    if data.len() > MOST_FILE {
        return Err(ApiError::new("too_big", "the brush file is too big"));
    }
    let session = state.app.session().ok_or_else(ApiError::no_document)?;
    crate::brush_api::import_brushes_into(&session, data, &name).map_err(|e| match e {
        crate::BrushImportError::OldFormat => ApiError::refused("that brush file is of a format too old to read"),
        _ => ApiError::refused("no brushes could be read from that file"),
    })?;
    mark(state);
    Ok(json!({ "imported": true }))
}
