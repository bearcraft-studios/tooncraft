//! The plugins on the desktop: the Settings sheet's Plugins tab (Restricted mode, Import, a card for
//! each plugin), a plugin's panel over the editor, safe mode's question, the plugins' rows in the
//! editor's menu and the commands they hand the interface. What each shows and does is the core's
//! (`tooncraft_core::plugins`); this draws it.

use std::sync::Arc;

use egui::{Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use tooncraft_core::Session;
use tooncraft_core::label_fit::SLIDER_NAME;
use tooncraft_core::plugins::{
    PanelBody, PanelRow, PluginInfo, PluginOffer, PluginPlace, PluginPlatform, PluginRequest, PluginResponse,
    PluginSetting, Plugins,
};

use crate::label_fit;
use crate::plugin_store::{self as store, Shows, StoreUi};
use crate::ui::{c, semibold, theme};

/// What the desktop does for plugins: wakes the app when one changed something (from its thread),
/// and answers their requests (not made from the desktop yet: status 0 and why).
pub struct DesktopPlatform {
    pub wake: winit::event_loop::EventLoopProxy<()>,
}

impl PluginPlatform for DesktopPlatform {
    fn wake(&self) {
        let _ = self.wake.send_event(());
    }

    fn fetch(&self, _request: PluginRequest) -> PluginResponse {
        PluginResponse {
            status: 0,
            headers: Vec::new(),
            body: Vec::new(),
            error: Some("the desktop app makes no requests for plugins yet".to_owned()),
        }
    }

    /// Kept for the interface's thread, which shows the picker as it next draws ([`frame`]).
    fn pick_file(&self, plugin: String, request: u64, accept: Vec<String>) -> bool {
        let kept = keep_file_ask(plugin, request, accept);
        self.wake();
        kept
    }

    /// (A folder control's folder is picked by the card itself: [`folder_row`].)
    fn pick_folder(&self, _key: String) -> bool {
        false
    }

    /// Kept for the interface's thread, which shows the picker as it next draws ([`frame`]).
    fn pick_plugin_folder(&self, plugin: String, request: u64) -> bool {
        let mut asks = FOLDER_ASKS.lock().unwrap_or_else(|e| e.into_inner());
        if asks.len() >= MOST_ASKS {
            return false;
        }
        asks.push((plugin, request));
        drop(asks);
        self.wake();
        true
    }
}

/// The folders plugins asked for (`files.pick_folder`), each its plugin and request, waiting for
/// the interface's thread.
static FOLDER_ASKS: std::sync::Mutex<Vec<(String, u64)>> = std::sync::Mutex::new(Vec::new());

/// The files plugins asked for (`files.pick`), each its plugin, its request and the types it takes,
/// waiting for the interface's thread.
static FILE_ASKS: std::sync::Mutex<Vec<(String, u64, Vec<String>)>> = std::sync::Mutex::new(Vec::new());

/// The most asks of either kind kept waiting: a plugin asking on and on doesn't open a picker for each.
const MOST_ASKS: usize = 8;

/// The folders plugins asked for since this was last asked, in order.
fn take_folder_asks() -> Vec<(String, u64)> {
    std::mem::take(&mut *FOLDER_ASKS.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The system's folder picker for each folder a plugin asked for, what was picked (or nothing)
/// handed back to it.
fn answer_folder_asks(plugins: &Plugins) {
    for (plugin, request) in take_folder_asks() {
        match rfd::FileDialog::new().pick_folder() {
            Some(path) => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string());
                plugins.plugin_folder_picked(plugin, request, Some(path.to_string_lossy().into_owned()), name);
            }
            None => plugins.plugin_folder_picked(plugin, request, None, String::new()),
        }
    }
}

/// A plugin's ask for a file kept for [`answer_file_asks`]; false if too many wait already.
fn keep_file_ask(plugin: String, request: u64, accept: Vec<String>) -> bool {
    let mut asks = FILE_ASKS.lock().unwrap_or_else(|e| e.into_inner());
    let room = asks.len() < MOST_ASKS;
    if room {
        asks.push((plugin, request, accept));
    }
    room
}

/// The system's file picker (`pick`, taking files of these endings; none: any) for each file a
/// plugin asked for, what was picked (or nothing) handed back to it.
fn answer_file_asks(plugins: &Plugins, pick: impl Fn(&[&str]) -> Option<std::path::PathBuf>) {
    let asks = std::mem::take(&mut *FILE_ASKS.lock().unwrap_or_else(|e| e.into_inner()));
    for (plugin, request, accept) in asks {
        let picked = pick(&endings_of(&accept)).and_then(|path| {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            match std::fs::read(&path) {
                Ok(bytes) => Some((name, bytes)),
                Err(e) => {
                    tooncraft_core::applog::log_line(
                        tooncraft_core::applog::LogLevel::Warning,
                        "plugin".into(),
                        format!("a file picked for {plugin} couldn't be read: {e}"),
                    );
                    None
                }
            }
        });
        let (name, bytes) = picked.map_or((String::new(), None), |(name, bytes)| (name, Some(bytes)));
        plugins.file_picked(plugin, request, name, bytes);
    }
}

/// The endings of the files of the MIME types `accept`; none (any file) if one isn't known here.
fn endings_of(accept: &[String]) -> Vec<&str> {
    let mut out = Vec::new();
    for mime in accept {
        match mime.as_str() {
            "image/*" => out.extend(["png", "jpg", "jpeg", "webp", "gif", "bmp"]),
            "image/jpeg" => out.extend(["jpg", "jpeg"]),
            "image/png" | "image/webp" | "image/gif" | "image/bmp" => out.extend(mime.strip_prefix("image/")),
            "application/json" => out.push("json"),
            "text/plain" => out.push("txt"),
            _ => return Vec::new(),
        }
    }
    out
}

/// The system's own file picker.
fn system_file(endings: &[&str]) -> Option<std::path::PathBuf> {
    let dialog = rfd::FileDialog::new();
    let dialog = if endings.is_empty() { dialog } else { dialog.add_filter("Files", endings) };
    dialog.pick_file()
}

/// The Plugins page's state between frames.
#[derive(Default)]
pub struct PluginsPage {
    /// A file picked, as it says it is, waiting for Import or Cancel.
    offer: Option<(Vec<u8>, PluginOffer)>,
    /// A download of the store's, as it says it is, waiting for Install or Cancel.
    store_offer: Option<PluginOffer>,
    /// An alert: a refusal, a failure.
    told: Option<(String, String)>,
    removing: Option<PluginInfo>,
    asking_off: bool,
    /// The plugin store: what it shows, and what its threads came back with.
    pub store: StoreUi,
}

/// The preset colours a plugin's colour setting steps through, a click moving to the next.
const SETTING_COLOURS: [u32; 10] =
    [0x0A84FF, 0x30D158, 0xFF9F0A, 0xFF375F, 0xBF5AF2, 0x64D2FF, 0xFFD60A, 0x8E8E93, 0xFFFFFF, 0x000000];

pub fn words(text: &str, size: f32, colour: u32) -> RichText {
    RichText::new(text).size(size).color(c(colour))
}

/// A card of the page, as Settings' cards are drawn.
pub fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(c(theme().settings_card))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(11, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

pub fn line(ui: &mut Ui) {
    let r = ui.allocate_space(vec2(ui.available_width(), 6.0)).1;
    ui.painter().line_segment(
        [pos2(r.left(), r.center().y), pos2(r.right(), r.center().y)],
        Stroke::new(2.0, c(theme().settings_separator)),
    );
}

/// A row's name, whole beside what `beside` units at its right hold, on two lines or smaller where
/// it lacks room.
fn row_name(p: &egui::Painter, r: Rect, label: &str, beside: f32) {
    let at = pos2(r.left(), r.center().y);
    let ink = c(theme().settings_label);
    label_fit::name(p, at, label, &crate::ui::medium(14.0), ink, r.width() - beside, r.height());
}

/// A row's name and, at its right, its value, both whole in the `height` there is for them.
fn name_and_value(p: &egui::Painter, r: Rect, height: f32, label: &str, value: &str, colour: u32) {
    let (name, regular) = (crate::ui::medium(14.0), FontId::proportional(14.0));
    let room = label_fit::share(p, r.width(), (label, &name), (value, &regular));
    let (left, right) = (pos2(r.left(), r.center().y), pos2(r.right(), r.center().y));
    label_fit::name(p, left, label, &name, c(theme().settings_label), room.label, height);
    label_fit::value(p, right, value, &regular, c(colour), room.value, height);
}

/// A label and a switch drawn as Settings' toggles; true when clicked.
pub fn switch_row(ui: &mut Ui, label: &str, on: bool) -> bool {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    let p = ui.painter();
    row_name(p, r, label, 51.0);
    let track = Rect::from_min_size(pos2(r.right() - 51.0, r.center().y - 15.5), vec2(51.0, 31.0));
    p.rect_filled(track, CornerRadius::same(16), c(if on { theme().accent1 } else { theme().toggle_off }));
    let x = if on { track.right() - 15.5 } else { track.left() + 15.5 };
    p.circle_filled(pos2(x, track.center().y), 13.5, Color32::WHITE);
    response.clicked()
}

/// A full-width button as Settings' buttons; true when clicked.
pub fn button_row(ui: &mut Ui, label: &str, destructive: bool) -> bool {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
    let inner = r.shrink2(vec2(0.0, 3.0));
    ui.painter().rect_filled(inner, CornerRadius::same(8), c(theme().button));
    let colour = if destructive { Color32::from_rgb(0xFF, 0x45, 0x3A) } else { c(theme().button_text) };
    let font = FontId::proportional(16.0);
    label_fit::centred(ui.painter(), inner.center(), label, &font, colour, inner.width(), inner.height());
    response.clicked()
}

/// A slider drawn as Settings' sliders: the value it is set to, as the pointer lets go.
fn slider_row(
    ui: &mut Ui,
    id: egui::Id,
    label: &str,
    (least, most, step): (f32, f32, f32),
    value: f32,
    unit: &str,
) -> Option<f32> {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::click_and_drag());
    let moving: Option<f32> = ui.data(|d| d.get_temp(id));
    let x0 = r.left() + 6.0;
    let x1 = r.right() - 6.0;
    let at = |x: f32| {
        let along = ((x - x0) / (x1 - x0).max(1.0)).clamp(0.0, 1.0);
        let to = least + along * (most - least);
        let s = if step > 0.0 { least + ((to - least) / step).round() * step } else { to };
        s.clamp(least, most)
    };
    // (pressed, it is set at once: the cards don't scroll with it)
    if response.is_pointer_button_down_on() {
        crate::scroll::take(ui.ctx());
    }
    let mut set = None;
    if let Some(pos) = response.interact_pointer_pos()
        && (response.dragged() || response.is_pointer_button_down_on())
    {
        ui.data_mut(|d| d.insert_temp(id, at(pos.x)));
    }
    if response.drag_stopped() || response.clicked() {
        set = moving.or_else(|| response.interact_pointer_pos().map(|p| at(p.x)));
        ui.data_mut(|d| d.remove::<f32>(id));
    }
    let shown = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(value);
    let whole = step >= 1.0 && step.fract() == 0.0;
    let text = if whole { format!("{}{unit}", shown.round()) } else { format!("{shown:.2}{unit}") };
    let p = ui.painter();
    let top = Rect::from_min_size(r.min, vec2(r.width(), 28.0));
    name_and_value(p, top, SLIDER_NAME, label, &text, theme().settings_label);
    let y = r.top() + 40.0;
    p.rect_filled(
        Rect::from_min_max(pos2(r.left(), y - 2.0), pos2(r.right(), y + 2.0)),
        CornerRadius::same(2),
        c(theme().settings_track),
    );
    let along = if most > least { ((shown - least) / (most - least)).clamp(0.0, 1.0) } else { 0.0 };
    let x = x0 + (x1 - x0) * along;
    p.rect_filled(
        Rect::from_min_max(pos2(r.left(), y - 2.0), pos2(x, y + 2.0)),
        CornerRadius::same(2),
        c(theme().slider_fill),
    );
    p.circle_filled(pos2(x, y), 6.0, c(theme().thumb));
    set
}

/// A colour setting: its label and well; true when clicked (it steps to the next preset colour).
fn colour_row(ui: &mut Ui, label: &str, rgb: u32) -> bool {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    let p = ui.painter();
    row_name(p, r, label, 28.0);
    p.circle_filled(pos2(r.right() - 14.0, r.center().y), 14.0, c(rgb));
    p.circle_stroke(pos2(r.right() - 14.0, r.center().y), 14.0, Stroke::new(1.0, c(theme().settings_separator)));
    response.clicked()
}

/// A folder setting: its label and the folder picked (or None); true when clicked.
fn folder_row(ui: &mut Ui, label: &str, chosen: Option<&str>) -> bool {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    let p = ui.painter();
    name_and_value(p, r, 40.0, label, chosen.unwrap_or("None"), theme().secondary_label);
    response.clicked()
}

/// A plugin's folder control `key` clicked: the system's folder picker, the folder picked given to
/// the plugin (its path, named by its last part).
fn pick_folder_for(plugins: &Plugins, key: &str) {
    let Some(path) = rfd::FileDialog::new().pick_folder() else { return };
    let label =
        path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
    plugins.folder_picked(key.to_owned(), Some(path.to_string_lossy().into_owned()), label);
}

/// The plugins here: Restricted mode, the plugins the app comes with (those removed under them, each
/// with Restore), then those from anywhere else, under the store's card and Import.
fn list_page(ui: &mut Ui, plugins: &Arc<Plugins>, st: &mut PluginsPage) {
    let list = plugins.plugins();
    let restricted = plugins.restricted();
    card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        if switch_row(ui, "Restricted Mode", restricted) {
            if restricted {
                st.asking_off = true;
            } else {
                plugins.set_restricted(true);
            }
        }
        let said = if restricted {
            "Only the plugins that come with ToonCraft run. Turn it off to use plugins from anywhere else."
        } else {
            "Plugins from anywhere else can run. They can do anything ToonCraft can do."
        };
        ui.label(words(said, 13.0, theme().secondary_label));
        line(ui);
        if button_row(ui, "Import Plugin\u{2026}", false) {
            pick_and_offer(plugins, st);
        }
    });
    store::section(ui, "Community Plugins");
    store::browse_card(ui, &mut st.store, plugins);
    for plugin in list.iter().filter(|p| !p.bundled) {
        plugin_card(ui, plugins, plugin, st);
    }
    store::section(ui, "Core Plugins");
    for plugin in list.iter().filter(|p| p.bundled) {
        plugin_card(ui, plugins, plugin, st);
    }
    let removed = plugins.removed_core();
    if removed.is_empty() {
        return;
    }
    card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let said = "Removed. Restore brings one back as it came, turned off.";
        ui.label(words(said, 13.0, theme().secondary_label));
        for gone in &removed {
            line(ui);
            if store::word_row(ui, &gone.name, "Restore", theme().accent1)
                && let Some(why) = plugins.restore_core(gone.id.clone())
            {
                st.told = Some(("Can't Restore".to_owned(), why));
            }
        }
    });
}

/// The Plugins tab's cards in `content` (the right side of the sheet painted on `sheet`), alerts
/// over `screen`.
pub fn page(ui: &mut Ui, session: &Session, st: &mut PluginsPage, sheet: egui::LayerId, content: Rect, screen: Rect) {
    let Some(plugins) = session.plugins() else { return };
    st.store.poll(ui.ctx());
    st.store.poll_pictures(ui.ctx(), &plugins);
    if let Some(said) = st.store.take_told() {
        st.told = Some(("Plugins".to_owned(), said));
    }
    if let Some(offer) = st.store.take_offer() {
        st.store_offer = Some(offer);
    }
    // each of the store's pages scrolled from its own top, and each plugin's
    let salt = match (st.store.at, &st.store.page) {
        (Shows::Plugins, _) => "plugins".to_owned(),
        (Shows::Browse, _) => "browse".to_owned(),
        (Shows::Page, page) => format!("page {}", page.as_ref().map_or("", |p| p.card.id.as_str())),
    };
    let area = egui::Area::new(ui.scope_id().with("plugins page"))
        .constrain(false)
        .order(egui::Order::Foreground)
        .fixed_pos(content.min);
    // drawn over the sheet (else under it, out of sight)
    crate::ui::keep_over(ui.ctx(), sheet, area.layer());
    let asked = st.offer.is_some() || st.store_offer.is_some() || st.removing.is_some() || st.asking_off;
    let free = !asked && st.told.is_none();
    area.show(ui.ctx(), |ui| {
        // (an area gives what is in it 400 units in height at most, or what it took the frame before: the
        // cards' room said here, whatever the window's size)
        ui.allocate_rect(content, Sense::hover());
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(content));
        let ui = &mut ui;
        ui.set_clip_rect(content);
        ui.set_width(content.width());
        if !free {
            ui.disable();
        }
        let cards = egui::ScrollArea::vertical().max_height(content.height()).auto_shrink([false, false]);
        crate::scroll::area(ui, crate::scroll::ScrollList::Plugins, salt, cards, false, |ui| {
            ui.set_width(content.width() - 8.0);
            ui.spacing_mut().item_spacing.y = 13.0;
            match st.store.at {
                Shows::Plugins => list_page(ui, &plugins, st),
                Shows::Browse => store::browse_page(ui, &mut st.store, &plugins),
                Shows::Page => {
                    if let Some(id) = store::store_page(ui, &mut st.store, &plugins) {
                        st.removing = plugins.plugins().into_iter().find(|p| p.id == id);
                    }
                }
            }
            ui.add_space(20.0);
        });
    });
    // a README's picture opened shows over the window
    st.store.pictures.over(ui.ctx());
    alerts(ui, &plugins, st, screen);
}

/// The system's file picker for a plugin file; what it says of itself, to ask about.
fn pick_and_offer(plugins: &Plugins, st: &mut PluginsPage) {
    let Some(path) = rfd::FileDialog::new()
        .add_filter("Plugins", &["craft-plugin", "tooncraft-plugin", "procraft-plugin", "zip"])
        .pick_file()
    else {
        return;
    };
    let Some(bytes) = std::fs::read(&path).ok() else {
        st.told = Some(("Can't Import".to_owned(), "The file couldn't be read.".to_owned()));
        return;
    };
    let said = plugins.inspect(bytes.clone());
    match said.refused.clone() {
        Some(why) => st.told = Some(("Can't Import".to_owned(), why)),
        None => st.offer = Some((bytes, said)),
    }
}

fn plugin_card(ui: &mut Ui, plugins: &Arc<Plugins>, plugin: &PluginInfo, st: &mut PluginsPage) {
    card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(RichText::new(&plugin.name).font(semibold(16.0)).color(c(theme().settings_label)));
        ui.label(words(&format!("Version {} \u{b7} {}", plugin.version, plugin.author), 12.0, theme().secondary_label));
        ui.label(words(&plugin.description, 14.0, theme().settings_label));
        ui.label(words(&plugin.access, 12.0, theme().secondary_label));
        if !plugin.adds.is_empty() {
            ui.label(words(&format!("Adds: {}", plugin.adds.join(", ")), 12.0, theme().secondary_label));
        }
        if let Some(problem) = &plugin.problem {
            ui.label(RichText::new(problem).size(13.0).color(Color32::from_rgb(0xFF, 0x9F, 0x0A)));
        }
        line(ui);
        if switch_row(ui, "On", plugin.on) {
            plugins.set_on(plugin.id.clone(), !plugin.on);
        }
        for setting in &plugin.settings {
            line(ui);
            match setting {
                PluginSetting::Switch { key, label, on } => {
                    if switch_row(ui, label, *on) {
                        plugins.set_switch(key.clone(), !on);
                    }
                }
                PluginSetting::Slider { key, label, least, most, step, value, unit } => {
                    let id = ui.scope_id().with(("plugin slider", key));
                    if let Some(v) = slider_row(ui, id, label, (*least, *most, *step), *value, unit) {
                        plugins.set_slider(key.clone(), v);
                    }
                }
                PluginSetting::Colour { key, label, rgb } => {
                    if colour_row(ui, label, *rgb) {
                        let at = SETTING_COLOURS.iter().position(|c| c == rgb).map_or(0, |i| i + 1);
                        plugins.set_colour(
                            key.clone(),
                            SETTING_COLOURS.get(at % SETTING_COLOURS.len()).copied().unwrap_or(0),
                        );
                    }
                }
                PluginSetting::Folder { key, label, chosen } => {
                    if folder_row(ui, label, chosen.as_deref()) {
                        pick_folder_for(plugins, key);
                    }
                    if chosen.is_some() && button_row(ui, &format!("Forget {label}"), true) {
                        plugins.forget_folder(key.clone());
                    }
                }
            }
        }
        let actions: Vec<_> = plugin.actions.iter().filter(|a| a.place == PluginPlace::Card).collect();
        if !actions.is_empty() {
            line(ui);
        }
        for action in actions {
            if button_row(ui, &action.label, false) {
                plugins.run_action(action.key.clone());
            }
        }
        line(ui);
        if button_row(ui, "Remove", true) {
            st.removing = Some(plugin.clone());
        }
    });
}

fn alerts(ui: &mut Ui, plugins: &Arc<Plugins>, st: &mut PluginsPage, screen: Rect) {
    if let Some((bytes, said)) = st.offer.clone() {
        let title = format!("Import \u{201C}{}\u{201D}?", said.name);
        if let Some(i) =
            crate::projects::top_alert(ui, screen, &title, &said.message, &[("Cancel", false), ("Import", false)])
        {
            st.offer = None;
            if i == 1
                && let Some(why) = plugins.install(bytes)
            {
                st.told = Some(("Can't Import".to_owned(), why));
            }
        }
    } else if let Some(said) = st.store_offer.clone() {
        let title = format!("Install \u{201C}{}\u{201D}?", said.name);
        if let Some(i) =
            crate::projects::top_alert(ui, screen, &title, &said.message, &[("Cancel", false), ("Install", false)])
        {
            st.store_offer = None;
            if i != 1 {
                st.store.decline(plugins);
            } else if let Some(why) = st.store.accept(plugins) {
                st.told = Some(("Can't Install".to_owned(), why));
            }
        }
    } else if let Some(plugin) = st.removing.clone() {
        let title = format!("Remove \u{201C}{}\u{201D}?", plugin.name);
        let message = "It goes, with its settings and its files.";
        if let Some(i) = crate::projects::top_alert(ui, screen, &title, message, &[("Cancel", false), ("Remove", true)])
        {
            st.removing = None;
            if i == 1 && !plugins.remove(plugin.id.clone()) {
                st.told = Some(("Can't Remove".to_owned(), "The plugin's files couldn't be removed.".to_owned()));
            } else if i == 1 {
                st.store.removed(plugins, plugin.id);
            }
        }
    } else if st.asking_off {
        let warning = plugins.full_access_warning();
        let title = "Turn Off Restricted Mode?";
        if let Some(i) =
            crate::projects::top_alert(ui, screen, title, &warning, &[("Cancel", false), ("Turn Off", true)])
        {
            st.asking_off = false;
            if i == 1 {
                plugins.set_restricted(false);
            }
        }
    } else if let Some((title, message)) = st.told.clone()
        && crate::projects::top_alert(ui, screen, &title, &message, &[("OK", false)]).is_some()
    {
        st.told = None;
    }
}

/// The rows plugins put in the editor's menu: their menu items, then their filters ("…" after).
pub fn menu_rows(session: &Session) -> Vec<String> {
    let Some(plugins) = session.plugins() else { return Vec::new() };
    let items = plugins.actions_in(PluginPlace::Menu).into_iter().map(|a| a.label);
    let filters = plugins.filters().into_iter().map(|f| format!("{}\u{2026}", f.label));
    items.chain(filters).collect()
}

/// The plugins' menu row `at` (in [`menu_rows`]'s order) picked: what it runs, run.
pub fn menu_pick(session: &Session, at: usize) {
    let Some(plugins) = session.plugins() else { return };
    let items = plugins.actions_in(PluginPlace::Menu);
    match items.get(at) {
        Some(item) => {
            plugins.run_action(item.key.clone());
        }
        None => {
            if let Some(f) = plugins.filters().get(at - items.len()) {
                plugins.open_filter(f.key.clone());
            }
        }
    }
}

/// Every frame over the editor: the commands plugins handed the interface (back to the caller, to
/// do as their keys do), a plugin's panel and safe mode's question.
pub fn frame(ui: &mut Ui, session: &Session, screen: Rect) -> Vec<tooncraft_core::Shortcut> {
    let Some(plugins) = session.plugins() else { return Vec::new() };
    panel(ui, &plugins, screen);
    // a panel a plugin draws itself, or of its own page, where its panels of rows float
    let at = Pos2::new(screen.right() - 10.0, screen.top() + tooncraft_core::chrome::TOP_BAR + 10.0);
    if !crate::plugin_drawn::drawn(ui, &plugins, at, screen) {
        crate::plugin_drawn::web_card(ui, &plugins, at);
    }
    answer_folder_asks(&plugins);
    answer_file_asks(&plugins, system_file);
    safe_mode(ui, &plugins, screen);
    plugins.take_commands()
}

/// Safe mode's question, after a start that followed a crash with plugins on.
pub fn safe_mode(ui: &mut Ui, plugins: &Plugins, screen: Rect) {
    if let Some(offer) = plugins.safe_mode_offer() {
        let buttons = [("Keep Them On", false), ("Turn Them Off", true)];
        if let Some(i) = crate::projects::top_alert(ui, screen, "Start With Plugins Off?", &offer.message, &buttons) {
            plugins.answer_safe_mode(i == 1);
        }
    }
}

/// A plugin's panel or a filter's, while one shows: a card at the right under the top bar, its title
/// and Done, then its rows, scrolling where the window is lower than they are.
fn panel(ui: &mut Ui, plugins: &Plugins, screen: Rect) {
    let Some(shown) = plugins.panel() else { return };
    let width = 340.0;
    let at = Pos2::new(screen.right() - width - 10.0, screen.top() + tooncraft_core::chrome::TOP_BAR + 10.0);
    let area = egui::Area::new(ui.scope_id().with("plugin panel")).order(egui::Order::Foreground).fixed_pos(at);
    area.show(ui.ctx(), |ui| {
        egui::Frame::new()
            .fill(c(theme().background3))
            .stroke(Stroke::new(1.0, c(theme().popover_border)))
            .corner_radius(CornerRadius::same(13))
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(width - 24.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&shown.title).font(crate::ui::bold(20.0)).color(c(theme().foreground)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let done = ui.add(egui::Label::new(words("Done", 17.0, theme().accent1)).sense(Sense::click()));
                        if done.clicked() {
                            plugins.close_panel();
                        }
                    });
                });
                // what the panel holds: rows, drawn as the app's own
                let PanelBody::Rows { rows } = &shown.body;
                let room = (screen.bottom() - 22.0 - ui.cursor().top()).max(80.0);
                let area = egui::ScrollArea::vertical().max_height(room);
                let salt = ("plugin panel", &shown.title);
                crate::scroll::area(ui, crate::scroll::ScrollList::PluginPanel, salt, area, false, |ui| {
                    card(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for (i, row) in rows.iter().enumerate() {
                            if i > 0 {
                                line(ui);
                            }
                            let touch = |value: f32| {
                                plugins.panel_touched(i as u32, value);
                            };
                            match row {
                                PanelRow::Text { text } => {
                                    ui.label(words(text, 14.0, theme().settings_label));
                                }
                                PanelRow::Slider { label, least, most, step, value, unit } => {
                                    let id = ui.scope_id().with(("panel slider", i, label));
                                    if let Some(v) = slider_row(ui, id, label, (*least, *most, *step), *value, unit) {
                                        touch(v);
                                    }
                                }
                                PanelRow::Switch { label, on } => {
                                    if switch_row(ui, label, *on) {
                                        touch(if *on { 0.0 } else { 1.0 });
                                    }
                                }
                                PanelRow::Choice { label, options, chosen } => {
                                    let (r, response) =
                                        ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
                                    let p = ui.painter();
                                    let picked = options.get(*chosen as usize).map(String::as_str).unwrap_or_default();
                                    name_and_value(p, r, 40.0, label, picked, theme().accent1);
                                    if response.clicked() && !options.is_empty() {
                                        touch(((*chosen as usize + 1) % options.len()) as f32);
                                    }
                                }
                                PanelRow::Button { label } => {
                                    if button_row(ui, label, false) {
                                        touch(1.0);
                                    }
                                }
                                PanelRow::Colours { label, colours, chosen } => {
                                    ui.horizontal(|ui| {
                                        ui.label(words(label, 14.0, theme().settings_label));
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            for (k, colour) in colours.iter().enumerate().rev() {
                                                let (r, response) =
                                                    ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
                                                if *chosen == Some(k as u32) {
                                                    ui.painter().circle_filled(r.center(), 14.0, c(theme().accent1));
                                                }
                                                ui.painter().circle_filled(r.center(), 11.0, c(*colour));
                                                if response.clicked() {
                                                    touch(k as f32);
                                                }
                                            }
                                        });
                                    });
                                }
                            }
                        }
                    });
                });
            });
    });
}

/// A row of an app menu with the plugins' rows after its own: the app's action, or the plugins'
/// row at a place in the list [`with_plugin_rows`] gave.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick<A: Copy> {
    App(A),
    Plugin(usize),
}

/// A menu's groups of rows, each a pick and its label.
pub type MenuGroups<A> = Vec<Vec<(Pick<A>, String)>>;

/// A menu row's icon: the app's own row's by `app`; a plugin's row, the Plugins icon.
pub fn pick_icon<A: Copy>(
    app: impl Fn(A) -> tooncraft_core::icons::Icon,
) -> impl Fn(Pick<A>) -> tooncraft_core::icons::Icon {
    move |pick| match pick {
        Pick::App(a) => app(a),
        Pick::Plugin(_) => tooncraft_core::icons::Icon::SettingsPlugins,
    }
}

/// The app's menu `groups` (labelled by `label`) with the rows plugins put in `place` after them, a
/// group of their own; and those rows, to run the one picked.
pub fn with_plugin_rows<A: Copy>(
    session: &Session,
    groups: Vec<Vec<A>>,
    label: impl Fn(A) -> String,
    place: PluginPlace,
) -> (MenuGroups<A>, Vec<tooncraft_core::plugins::PluginAction>) {
    let mut out: MenuGroups<A> =
        groups.into_iter().map(|g| g.into_iter().map(|a| (Pick::App(a), label(a))).collect()).collect();
    let extra = session.plugins().map(|p| p.actions_in(place)).unwrap_or_default();
    if !extra.is_empty() {
        out.push(extra.iter().enumerate().map(|(i, a)| (Pick::Plugin(i), a.label.clone())).collect());
    }
    (out, extra)
}

/// The plugins' row `at` of `extra` picked: what it runs, run.
pub fn run_pick(session: &Session, extra: &[tooncraft_core::plugins::PluginAction], at: usize) {
    if let (Some(plugins), Some(action)) = (session.plugins(), extra.get(at)) {
        plugins.run_action(action.key.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scroll_tests::{qr_brush_studio, waited};

    /// The desktop's way with files, with no window to wake.
    struct Quiet;

    impl PluginPlatform for Quiet {
        fn wake(&self) {}

        fn fetch(&self, _: PluginRequest) -> PluginResponse {
            PluginResponse { status: 0, headers: Vec::new(), body: Vec::new(), error: None }
        }

        fn pick_file(&self, plugin: String, request: u64, accept: Vec<String>) -> bool {
            keep_file_ask(plugin, request, accept)
        }

        fn pick_folder(&self, _: String) -> bool {
            false
        }

        fn pick_plugin_folder(&self, _: String, _: u64) -> bool {
            false
        }
    }

    #[test]
    fn the_file_picker_shows_the_types_a_plugin_asks_for_or_any() {
        let of = |types: &[&str]| {
            let types: Vec<String> = types.iter().map(|t| t.to_string()).collect();
            endings_of(&types).join(" ")
        };
        assert_eq!(of(&["image/png", "image/jpeg"]), "png jpg jpeg");
        assert_eq!(of(&["image/*"]), "png jpg jpeg webp gif bmp");
        assert_eq!(of(&["image/png", "application/x-odd"]), "", "any file");
        assert_eq!(of(&[]), "");
    }

    /// A picture picked for a brush's studio reaches it: the studio's Pattern row says one is
    /// attached.
    #[test]
    fn a_picture_a_plugins_studio_asks_for_is_picked_on_the_interfaces_thread_and_handed_to_it() {
        let dir = std::env::temp_dir().join(format!("tooncraft-plugin-pick-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let session = Session::new();
        let plugins = qr_brush_studio(&session, &dir);
        plugins.use_platform(Arc::new(Quiet));
        let rows = || {
            plugins.panel().map_or_else(Vec::new, |p| {
                let PanelBody::Rows { rows } = p.body;
                rows
            })
        };
        let row = |is: &dyn Fn(&PanelRow) -> bool| rows().iter().position(is);
        let page = |r: &PanelRow| matches!(r, PanelRow::Choice { label, .. } if label == "Page");
        waited("its Page row", || row(&page).is_some());
        let at = row(&page).unwrap();
        let last = match &rows()[at] {
            PanelRow::Choice { options, .. } => options.len() - 1,
            _ => 0,
        };
        plugins.panel_touched(at as u32, last as f32);
        let attach = |r: &PanelRow| matches!(r, PanelRow::Button { label } if label.starts_with("Pattern: attach"));
        let png = dir.join("bar.png");
        std::fs::write(&png, include_bytes!("../../crates/core/src/plugins/engines/ibis-older.png")).unwrap();
        // closed with nothing picked the first time, the picture the second
        for picked in [None, Some(png)] {
            waited("its Pattern row", || row(&attach).is_some());
            plugins.panel_touched(row(&attach).unwrap() as u32, 1.0);
            waited("its ask", || !FILE_ASKS.lock().unwrap().is_empty());
            let shown = std::cell::RefCell::new(Vec::new());
            answer_file_asks(&plugins, |endings| {
                shown.borrow_mut().push(endings.join(" "));
                picked.clone()
            });
            println!("the picker showed {:?}", shown.borrow());
            assert_eq!(shown.borrow().len(), 1);
            assert!(shown.borrow()[0].contains("png"), "pictures are asked for: {:?}", shown.borrow());
        }
        waited("the picture attached", || {
            row(&|r| matches!(r, PanelRow::Button { label } if label == "Pattern: a picture attached")).is_some()
        });
        plugins.stop_all();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
