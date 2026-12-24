//! The plugin store on the desktop's Plugins page (`docs/plugins.md`), as on the Android app: Browse
//! (a search, the order, Installed Only, a card for each plugin, Install from URL) and a plugin's
//! page (what it is, Install, Update, its switch, Remove, what it can do, its README), over the
//! core's [`PluginRegistry`]. The calls that wait for the network are made on threads of their own.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Ui, pos2, vec2};
use tooncraft_core::plugins::registry::{
    PluginRegistry, PluginUpdate, ReadmeBlock, RegistryCard, RegistryList, RegistryNetwork, RegistryOffer,
    RegistryPage, RegistrySort, registry_sort_names,
};
use tooncraft_core::plugins::{PluginOffer, Plugins};

use crate::icons::Icon;
use crate::plugins_ui::{button_row, card, line, switch_row, words};
use crate::store_pictures::{self, At, Pictures, Size};
use crate::ui::{c, medium, semibold, theme};

/// What the Plugins page shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shows {
    /// The plugins here.
    #[default]
    Plugins,
    Browse,
    /// A plugin's page in the store.
    Page,
}

/// What a thread of the store's came back with.
enum Done {
    List(RegistryList),
    Page(String, Option<Box<RegistryPage>>),
    Offer(RegistryOffer),
    Checked(String, RegistryList),
    Updates(u32, Vec<PluginUpdate>),
}

/// The plugin store's state on the desktop: the core's store (made the first time it is needed),
/// what Browse and a plugin's page show, and what the threads came back with.
#[derive(Default)]
pub struct StoreUi {
    registry: Option<Arc<PluginRegistry>>,
    /// Where the store keeps its files (beside the plugins unless set), and what it reaches the
    /// network through (the system's `curl` unless set): tests and the sample pictures set both.
    pub folder: Option<PathBuf>,
    pub network: Option<Arc<dyn RegistryNetwork>>,
    /// What shows: the plugins here, Browse, or a plugin's page.
    pub at: Shows,
    pub list: Option<RegistryList>,
    pub query: String,
    pub page: Option<RegistryPage>,
    /// The list is being read again.
    pub reading: bool,
    /// A download is under way.
    pub fetching: bool,
    /// Install from URL's field is open, and what is typed in it.
    pub asking_url: bool,
    pub url: String,
    pub updates: u32,
    /// Those of them whose plugin the list doesn't show: a row each on the Plugins page.
    pub unlisted: Vec<PluginUpdate>,
    pub choosing_sort: bool,
    /// The plugin whose link was copied from its page, which then says so.
    pub copied: Option<String>,
    /// The pictures on the cards and on the page open.
    pub pictures: Pictures,
    /// The updates known have been counted, once the Plugins page first showed.
    counted: bool,
    /// The jobs on threads of their own not yet back.
    pending: usize,
    done: Arc<Mutex<Vec<Done>>>,
    offered: Option<PluginOffer>,
    told: Option<String>,
}

fn lock<T>(held: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    held.lock().unwrap_or_else(|e| e.into_inner())
}

impl StoreUi {
    fn registry(&mut self, plugins: &Arc<Plugins>) -> Arc<PluginRegistry> {
        if let Some(registry) = &self.registry {
            return Arc::clone(registry);
        }
        let folder = self.folder.clone().unwrap_or_else(crate::plugin_store_folder);
        let network = match &self.network {
            Some(given) => Arc::clone(given),
            None => Arc::new(crate::store_net::CurlNetwork { work: folder.join("work") }),
        };
        let registry = PluginRegistry::new(Arc::clone(plugins), folder.to_string_lossy().into_owned(), network);
        self.registry = Some(Arc::clone(&registry));
        registry
    }

    /// `job` run on a thread of its own, taken in by [`StoreUi::poll`] once it is done.
    fn spawn(&mut self, plugins: &Arc<Plugins>, job: impl FnOnce(&PluginRegistry) -> Done + Send + 'static) {
        let registry = self.registry(plugins);
        let done = Arc::clone(&self.done);
        self.pending += 1;
        std::thread::spawn(move || {
            let came = job(&registry);
            lock(&done).push(came);
        });
    }

    /// The pictures on what shows: what came taken in, the next one asked for.
    pub fn poll_pictures(&mut self, ctx: &egui::Context, plugins: &Arc<Plugins>) {
        let registry = self.registry(plugins);
        self.pictures.poll(ctx, || registry);
    }

    fn shown(&mut self, list: RegistryList) {
        self.query.clone_from(&list.query);
        self.updates = list.updates;
        self.unlisted.clone_from(&list.unlisted_updates);
        self.list = Some(list);
    }

    /// What the threads came back with, taken in; the window drawn again soon while one is out.
    pub fn poll(&mut self, ctx: &egui::Context) {
        let came = std::mem::take(&mut *lock(&self.done));
        self.pending = self.pending.saturating_sub(came.len());
        if self.pending > 0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        for done in came {
            match done {
                Done::List(list) => {
                    self.reading = false;
                    self.shown(list);
                }
                Done::Page(id, page) => {
                    if self.page.as_ref().is_some_and(|p| p.card.id == id) {
                        self.page = page.map(|p| *p).or(self.page.take());
                    }
                }
                Done::Offer(offer) => {
                    self.fetching = false;
                    match offer.offer.refused {
                        Some(why) => self.told = Some(why),
                        None => self.offered = Some(offer.offer),
                    }
                }
                Done::Checked(said, list) => {
                    self.reading = false;
                    self.shown(list);
                    self.told = Some(said);
                }
                Done::Updates(n, unlisted) => (self.updates, self.unlisted) = (n, unlisted),
            }
        }
    }

    /// Waits for the threads out (ten seconds at most), what they came back with taken in: for a
    /// picture or a test, never the app's window.
    pub fn settle(&mut self) {
        for _ in 0..2000 {
            if lock(&self.done).len() >= self.pending {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.poll(&egui::Context::default());
    }

    /// Browse opened: the list kept at once, then read again if it's over an hour old.
    pub fn open(&mut self, plugins: &Arc<Plugins>) {
        self.at = Shows::Browse;
        self.pictures.ask_again();
        let list = self.registry(plugins).list();
        self.shown(list);
        self.refresh(plugins, false);
    }

    pub fn refresh(&mut self, plugins: &Arc<Plugins>, force: bool) {
        if !self.reading {
            self.reading = true;
            self.spawn(plugins, move |r| Done::List(r.refresh(force)));
        }
    }

    /// Check for Updates: the list and the installed plugins' releases read again, and how many
    /// updates there are told.
    pub fn check_updates(&mut self, plugins: &Arc<Plugins>) {
        if !self.reading {
            self.reading = true;
            self.spawn(plugins, |r| {
                let said = r.check_updates();
                Done::Checked(said, r.list())
            });
        }
    }

    /// The updates known, counted on a thread of its own, the first time the Plugins page shows
    /// (a test's page without a folder of its own reads none, rather than the app's).
    fn count_updates(&mut self, plugins: &Arc<Plugins>) {
        if std::mem::replace(&mut self.counted, true) || (cfg!(test) && self.folder.is_none()) {
            return;
        }
        self.spawn(plugins, |r| Done::Updates(r.updates_known(), r.unlisted_updates()));
    }

    fn search(&mut self, plugins: &Arc<Plugins>) {
        let query = self.query.clone();
        let list = self.registry(plugins).search(query);
        self.shown(list);
    }

    fn sort_by(&mut self, plugins: &Arc<Plugins>, sort: RegistrySort) {
        let list = self.registry(plugins).sort_by(sort);
        self.shown(list);
    }

    fn show_installed_only(&mut self, plugins: &Arc<Plugins>, only: bool) {
        let list = self.registry(plugins).show_installed_only(only);
        self.shown(list);
    }

    /// Plugin `id`'s page: what is kept at once, then its release and README read again.
    pub fn open_page(&mut self, plugins: &Arc<Plugins>, id: String) {
        self.at = Shows::Page;
        self.pictures.leave_page();
        self.copied = None;
        self.page = self.registry(plugins).page(id.clone());
        self.spawn(plugins, move |r| {
            let page = r.load_page(id.clone()).map(Box::new);
            Done::Page(id, page)
        });
    }

    /// A listed plugin's newest release downloaded, to be asked about before it is installed.
    fn install(&mut self, plugins: &Arc<Plugins>, id: String) {
        if !self.fetching {
            self.fetching = true;
            self.spawn(plugins, move |r| Done::Offer(r.offer(id)));
        }
    }

    /// An installed plugin's newest release downloaded from where it came from, to be asked about.
    fn update(&mut self, plugins: &Arc<Plugins>, id: String) {
        if !self.fetching {
            self.fetching = true;
            self.spawn(plugins, move |r| Done::Offer(r.offer_update(id)));
        }
    }

    /// What Install from URL was given, downloaded, to be asked about before it is installed.
    fn install_url(&mut self, plugins: &Arc<Plugins>) {
        if !self.fetching && !self.url.trim().is_empty() {
            self.fetching = true;
            let url = self.url.clone();
            self.spawn(plugins, move |r| Done::Offer(r.offer_url(url)));
        }
    }

    /// A download to ask about, once.
    pub fn take_offer(&mut self) -> Option<PluginOffer> {
        self.offered.take()
    }

    /// What to tell (why a download can't come in, what Check for Updates found), once.
    pub fn take_told(&mut self) -> Option<String> {
        self.told.take()
    }

    /// The download asked about accepted: installed (off, unless an update of one on). Why it
    /// couldn't be, if it couldn't.
    pub fn accept(&mut self, plugins: &Arc<Plugins>) -> Option<String> {
        let said = self.registry(plugins).install();
        if said.is_none() {
            self.asking_url = false;
        }
        self.changed(plugins);
        said
    }

    pub fn decline(&mut self, plugins: &Arc<Plugins>) {
        self.registry(plugins).decline();
    }

    /// Plugin `id` removed: the store forgets where it came from.
    pub fn removed(&mut self, plugins: &Arc<Plugins>, id: String) {
        // (a page opened without the store leaves it unread)
        if self.registry.is_none() && cfg!(test) && self.folder.is_none() {
            return;
        }
        self.registry(plugins).forget(id);
        self.changed(plugins);
    }

    /// A plugin installed, turned on or off or removed: Browse and the page read again.
    fn changed(&mut self, plugins: &Arc<Plugins>) {
        if self.registry.is_none() {
            return;
        }
        let registry = self.registry(plugins);
        if self.list.is_some() {
            self.shown(registry.list());
        } else if self.updates > 0 {
            self.counted = false;
            self.count_updates(plugins);
        }
        if let Some(id) = self.page.as_ref().map(|p| p.card.id.clone()) {
            self.page = registry.page(id).or(self.page.take());
        }
    }
}

/// A store of made-up plugins, for the pictures `--snapshot` draws and the tests.
pub mod sample {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use tooncraft_core::plugins::registry::RegistryNetwork;
    use tooncraft_core::plugins::{PluginHeader, PluginRequest, PluginResponse};

    const RAW: &str = "https://raw.githubusercontent.com";
    pub const GRID: &str = "sample.grid-tools";

    /// A network of fixed answers by address: one it doesn't know answers 404.
    #[derive(Default)]
    pub struct Net {
        answers: Mutex<HashMap<String, PluginResponse>>,
    }

    impl Net {
        pub fn answer(&self, url: &str, status: u16, headers: &[(&str, &str)], body: &[u8]) {
            let headers =
                headers.iter().map(|(n, v)| PluginHeader { name: (*n).to_owned(), value: (*v).to_owned() }).collect();
            let answer = PluginResponse { status, headers, body: body.to_vec(), error: None };
            self.answers.lock().unwrap_or_else(|e| e.into_inner()).insert(url.to_owned(), answer);
        }

        /// Grid Tools' newest release: `version`, its file of `size` bytes.
        pub fn release(&self, version: &str, size: usize) {
            let file = format!("https://github.com/sample/grid-tools/releases/download/{version}/grid.craft-plugin");
            let release = format!(
                r#"{{"tag_name": "{version}", "published_at": "2026-12-01T10:00:00Z",
                "body": "- Guides snap to the canvas' middle\n- The panel remembers its spacing",
                "assets": [{{"name": "grid.craft-plugin", "browser_download_url": "{file}", "size": {size}}}]}}"#
            );
            let tag = format!("\"{version} {size}\"");
            let latest = "https://api.github.com/repos/sample/grid-tools/releases/latest";
            self.answer(latest, 200, &[("ETag", &tag)], release.as_bytes());
        }
    }

    impl RegistryNetwork for Net {
        fn fetch(&self, request: PluginRequest) -> PluginResponse {
            let answers = self.answers.lock().unwrap_or_else(|e| e.into_inner());
            answers.get(&request.url).cloned().unwrap_or(PluginResponse {
                status: 404,
                headers: Vec::new(),
                body: Vec::new(),
                error: None,
            })
        }
    }

    /// A made-up picture as a plugin's page shows one: a scene with a few strokes, 1600 by 1000.
    pub fn shot(tint: [u8; 3]) -> Vec<u8> {
        let mut picture = image::RgbImage::from_pixel(1600, 1000, image::Rgb([44, 44, 46]));
        for (x, y, pixel) in picture.enumerate_pixels_mut() {
            let (fx, fy) = (f64::from(x), f64::from(y));
            if (160..1440).contains(&x) && (120..880).contains(&y) {
                let wave = 500.0 + 200.0 * (fx / 160.0).sin();
                let near = (fy - wave).abs() < 46.0 || (fy - wave * 0.6).abs() < 18.0;
                *pixel = image::Rgb(if near { tint } else { [250, 250, 248] });
            }
        }
        let mut out = std::io::Cursor::new(Vec::new());
        picture.write_to(&mut out, image::ImageFormat::Png).unwrap_or_default();
        out.into_inner()
    }

    /// Five made-up plugins, the first with a release, a README and a picture, one kept in a folder
    /// of the list's repository.
    pub fn network() -> Net {
        let net = Net::default();
        let list = format!("{RAW}/bearcraft-studios/tooncraft-plugins/main");
        net.answer(
            &format!("{list}/plugins.json"),
            200,
            &[],
            br#"{"schema": 1, "plugins": [
            {"id": "sample.grid-tools", "name": "Grid Tools", "author": "Sample Author", "repo": "sample/grid-tools",
             "description": "Adds grid layers to a scene, and a panel to set their spacing, their colour and what snaps to them.",
             "apps": ["tooncraft"], "tags": ["layers", "guides"], "picture": "screenshots/1.png"},
            {"id": "sample.walk-cycles", "name": "Walk Cycles", "author": "Another Author", "repo": "sample/walk-cycles",
             "description": "Ready-made walks and runs for a rig of your own.", "apps": ["tooncraft"]},
            {"id": "sample.lip-sync", "name": "Lip Sync", "author": "Sample Author", "repo": "sample/lip-sync",
             "description": "Picks a mouth for each sound of a voice track, as keys you can change.", "apps": ["tooncraft"]},
            {"id": "sample.other-app", "name": "For Another App", "author": "Sample Author", "repo": "sample/other-app",
             "description": "Doesn't run here.", "apps": ["procraft"]}],
            "folders": [{"id": "sample.sketch-aids", "name": "Sketch Aids", "author": "Bearcraft Studios",
             "description": "Rulers and guides to draw along, kept in the list's own repository.", "folder": "sketch-aids",
             "apps": ["tooncraft"], "picture": "screenshots/1.png"}]}"#,
        );
        net.answer(
            &format!("{list}/stats.json"),
            200,
            &[],
            br#"{"schema": 1, "plugins": {
            "sample.grid-tools": {"downloads": 4321, "latest": "1.2.0", "updated": "2026-12-01T10:00:00Z"},
            "sample.walk-cycles": {"downloads": 987, "latest": "0.4.1", "updated": "2026-11-12T10:00:00Z"},
            "sample.lip-sync": {"downloads": 56, "latest": "2.0.0", "updated": "2026-12-18T10:00:00Z"},
            "sample.sketch-aids": {"downloads": 9120, "latest": "1.1.0", "updated": "2026-12-18T10:00:00Z"}}}"#,
        );
        net.answer(
            &format!("{RAW}/sample/grid-tools/HEAD/README.md"),
            200,
            &[],
            b"# Grid Tools\n\nGrids that sit in the scene like any other layer, so they **show, hide and lock** with it.\n\n\
              ## How to use it\n\n1. Turn it on, and open the editor's menu.\n2. Pick *Add Grid*.\n3. Set its spacing on the \
              panel.\n\n![The grid panel](screenshots/1.png)\n\n> Grids never show in an exported video.\n\n```\nspacing = 64\nsnap = true\n```\n",
        );
        net.answer(&format!("{RAW}/sample/grid-tools/HEAD/screenshots/1.png"), 200, &[], &shot([10, 132, 255]));
        let folder = format!("{RAW}/bearcraft-studios/tooncraft-plugins/HEAD/plugins/sketch-aids");
        net.answer(&format!("{folder}/screenshots/1.png"), 200, &[], &shot([60, 190, 120]));
        net.answer(
            &format!("{folder}/README.md"),
            200,
            &[],
            b"# Sketch Aids\n\nRulers and guides.\n\n![Guides](screenshots/1.png)\n",
        );
        net.release("1.2.0", 1);
        net
    }
}

/// A line of words on a plugin's page; with an address, blue and opening it in the system's browser.
fn link_line(ui: &mut Ui, said: &str, url: Option<&str>) {
    let Some(url) = url else {
        ui.label(words(said, 13.0, theme().secondary_label));
        return;
    };
    let link = egui::Label::new(words(said, 13.0, theme().accent1)).sense(Sense::click());
    if ui.add(link).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        crate::help_pages::open_url(url);
    }
}

/// The room a page's head takes.
const HEAD: f32 = 44.0;
/// Words about what needs looking at.
const ORANGE: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x0A);

/// Words in a font of their own.
fn lettered(ui: &mut Ui, text: &str, font: FontId, colour: u32) {
    ui.label(RichText::new(text).font(font).color(c(colour)));
}

/// A section's heading on the Plugins page.
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(4.0);
    lettered(ui, title, semibold(17.0), theme().settings_label);
}

/// A page's head: the way back, and a word at the right that does something. Whether the way back
/// and the word were clicked.
fn head(ui: &mut Ui, back: &str, action: Option<&str>) -> (bool, bool) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD), Sense::hover());
    let p = ui.painter().clone();
    let mid = r.center().y;
    let icon = Rect::from_center_size(pos2(r.left() + 12.0, mid), vec2(40.0, 40.0));
    crate::icons::draw_on(&p, icon, Icon::Back, c(theme().secondary_label), c(theme().background3));
    let font = FontId::proportional(17.0);
    let at = pos2(r.left() + 27.0, mid);
    let said = p.text(at, Align2::LEFT_CENTER, back, font.clone(), c(theme().secondary_label));
    let room = Rect::from_min_max(r.min, pos2(said.right() + 12.0, r.bottom()));
    let went = ui.interact(room, ui.scope_id().with("store back"), Sense::click()).clicked();
    let acted = action.is_some_and(|word| {
        let said = p.text(pos2(r.right(), mid), Align2::RIGHT_CENTER, word, font, c(theme().accent1));
        let room = Rect::from_min_max(pos2(said.left() - 12.0, r.top()), r.max);
        ui.interact(room, ui.scope_id().with("store action"), Sense::click()).clicked()
    });
    (went, acted)
}

/// A row with a label and a word at its right, clicked as one; whether it was.
pub fn word_row(ui: &mut Ui, label: &str, word: &str, colour: u32) -> bool {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    let p = ui.painter();
    let mid = r.center().y;
    let said = p.text(pos2(r.right(), mid), Align2::RIGHT_CENTER, word, FontId::proportional(14.0), c(colour));
    // (a plugin's name may be long: cut short before the word)
    let ink = c(theme().settings_label);
    let mut job = egui::text::LayoutJob::simple_singleline(label.to_owned(), medium(14.0), ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width((said.left() - r.left() - 12.0).max(40.0));
    let label = p.layout_job(job);
    p.galley(pos2(r.left(), mid - label.size().y / 2.0), label, ink);
    response.clicked()
}

/// A small download mark (an arrow into a tray), our own, its top left at `at`.
fn download_mark(painter: &egui::Painter, at: Pos2, ink: Color32) {
    let stroke = egui::Stroke::new(1.4, ink);
    let x = at.x + 6.5;
    painter.line_segment([pos2(x, at.y + 1.0), pos2(x, at.y + 8.6)], stroke);
    painter.line_segment([pos2(x - 3.4, at.y + 5.2), pos2(x, at.y + 8.6)], stroke);
    painter.line_segment([pos2(x + 3.4, at.y + 5.2), pos2(x, at.y + 8.6)], stroke);
    painter.line_segment([pos2(at.x + 1.3, at.y + 12.0), pos2(at.x + 11.7, at.y + 12.0)], stroke);
}

/// A plugin's name (cut short before it runs out of the card), Installed or Update in a pill beside it.
fn name_line(ui: &mut Ui, listed: &RegistryCard, size: f32) {
    let p = ui.painter().clone();
    let pill = listed.badge.as_deref().map(|badge| {
        let ink = if listed.update { Color32::WHITE } else { c(theme().accent1) };
        p.layout_no_wrap(badge.to_owned(), semibold(11.0), ink)
    });
    let taken = pill.as_ref().map_or(0.0, |g| g.size().x + 22.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), size + 6.0), Sense::hover());
    let ink = c(theme().settings_label);
    let mut job = egui::text::LayoutJob::simple_singleline(listed.name.clone(), semibold(size), ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width((r.width() - taken).max(40.0));
    let name = p.layout_job(job);
    let right = r.left() + name.size().x;
    p.galley(pos2(r.left(), r.center().y - name.size().y / 2.0), name, ink);
    if let Some(said) = pill {
        let room = vec2(said.size().x + 14.0, 18.0);
        let at = Rect::from_min_size(pos2(right + 8.0, r.center().y - room.y / 2.0), room);
        p.rect_filled(at, CornerRadius::same(9), c(if listed.update { theme().accent1 } else { theme().button }));
        p.galley(at.center() - said.size() / 2.0, said, Color32::WHITE);
    }
}

/// A plugin's downloads, and when it was last updated, on one line.
fn downloads_line(ui: &mut Ui, count: &str, updated: Option<&str>) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
    let quiet = c(theme().secondary_label);
    download_mark(ui.painter(), pos2(r.left(), r.center().y - 6.5), quiet);
    let said = updated.map_or_else(|| count.to_owned(), |u| format!("{count} \u{b7} {u}"));
    let at = pos2(r.left() + 17.0, r.center().y);
    ui.painter().text(at, Align2::LEFT_CENTER, said, FontId::proportional(12.0), quiet);
}

/// The room a card gives its picture, at its right.
const CARD_PICTURE: egui::Vec2 = vec2(112.0, 70.0);

/// Behind code, and where a picture is on its way.
fn code_fill() -> Color32 {
    c(theme().settings_separator)
}

/// A plugin's card in Browse: its name (and Installed or Update), by whom, its downloads, when it
/// was updated and what it does, and its picture at the right if it has one. Whether it was clicked.
fn store_card(ui: &mut Ui, listed: &RegistryCard, pictures: &mut Pictures) -> bool {
    let picture = listed.picture.as_deref().filter(|p| !pictures.missing(p, Size::Card));
    let drawn = ui.scope(|ui| {
        // (the words on it are the card's to click)
        ui.style_mut().interaction.selectable_labels = false;
        card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            let (top, width) = (ui.cursor().min, ui.available_width());
            let head = ui.scope(|ui| {
                if picture.is_some() {
                    ui.set_max_width(width - CARD_PICTURE.x - 12.0);
                }
                ui.spacing_mut().item_spacing.y = 3.0;
                name_line(ui, listed, 16.0);
                ui.label(words(&listed.author_line, 12.0, theme().secondary_label));
                downloads_line(ui, &listed.downloads_count, listed.updated_text.as_deref());
            });
            if let Some(address) = picture {
                let place = Rect::from_min_size(pos2(top.x + width - CARD_PICTURE.x, top.y), CARD_PICTURE);
                ui.painter().rect_filled(place, CornerRadius::same(10), code_fill());
                // (asked for once the card is in sight)
                if ui.is_rect_visible(place)
                    && let At::Here(picture) = pictures.at(ui.ctx(), address, Size::Card)
                {
                    store_pictures::draw_filling(ui, &picture, place);
                }
                let short = CARD_PICTURE.y - head.response.rect.height();
                if short > 0.0 {
                    ui.add_space(short);
                }
            }
            let (font, ink) = (FontId::proportional(14.0), c(theme().settings_label));
            let mut said = egui::text::LayoutJob::simple(listed.description.clone(), font, ink, ui.available_width());
            said.wrap.max_rows = 3;
            ui.label(said);
        });
    });
    let id = ui.scope_id().with(("store card", &listed.id));
    ui.interact(drawn.response.rect, id, Sense::click()).clicked()
}

/// The tallest a README's picture shows on its page.
const TALLEST_PICTURE: f32 = 420.0;

/// A README's picture, no wider than the page or than it is, and its caption under it; clicked, it
/// shows over the window. One that can't be had isn't there.
fn readme_picture(ui: &mut Ui, caption: &str, address: &str, pictures: &mut Pictures) {
    let width = ui.available_width();
    let picture = match pictures.at(ui.ctx(), address, Size::Page) {
        At::Missing => return,
        At::Coming => None,
        At::Here(picture) => Some(picture),
    };
    let size = match &picture {
        Some(picture) => store_pictures::fitted(picture.size_vec2(), vec2(width, TALLEST_PICTURE)),
        None => vec2(width, width / 1.6),
    };
    let (area, _) = ui.allocate_exact_size(vec2(width, size.y), Sense::hover());
    let place = Rect::from_min_size(area.min, size);
    match &picture {
        Some(picture) => {
            store_pictures::draw_whole(ui, picture, place);
            let shown = ui.interact(place, ui.scope_id().with(("picture", address)), Sense::click());
            if shown.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                pictures.open(address);
            }
        }
        None => {
            ui.painter().rect_filled(place, CornerRadius::same(10), code_fill());
        }
    }
    if !caption.is_empty() {
        ui.label(words(caption, 12.0, theme().secondary_label));
    }
}

/// A README's blocks, as the page shows them, with its pictures.
fn readme(ui: &mut Ui, blocks: &[ReadmeBlock], pictures: &mut Pictures) {
    let ink = theme().settings_label;
    ui.spacing_mut().item_spacing.y = 8.0;
    for block in blocks {
        match block {
            ReadmeBlock::Heading { level, text } => {
                ui.add_space(4.0);
                let size = match level {
                    1 => 20.0,
                    2 => 17.0,
                    _ => 15.0,
                };
                lettered(ui, text, semibold(size), ink);
            }
            ReadmeBlock::Paragraph { text } => {
                ui.label(words(text, 14.0, ink));
            }
            ReadmeBlock::Item { depth, number, text } => {
                let mark = number.map_or_else(|| "\u{2022}".to_owned(), |n| format!("{n}."));
                let indent = f32::from(*depth) * 16.0 + 22.0;
                let font = FontId::proportional(14.0);
                let width = (ui.available_width() - indent).max(40.0);
                let said = ui.painter().layout(text.clone(), font.clone(), c(ink), width);
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), said.size().y), Sense::hover());
                ui.painter().text(pos2(r.left() + indent - 18.0, r.top()), Align2::LEFT_TOP, mark, font, c(ink));
                ui.painter().galley(pos2(r.left() + indent, r.top()), said, c(ink));
            }
            ReadmeBlock::Quote { text } => {
                let quiet = c(theme().secondary_label);
                let width = (ui.available_width() - 13.0).max(40.0);
                let said = ui.painter().layout(text.clone(), FontId::proportional(14.0), quiet, width);
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), said.size().y), Sense::hover());
                ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(3.0, r.height())), 0, quiet);
                ui.painter().galley(pos2(r.left() + 13.0, r.top()), said, quiet);
            }
            ReadmeBlock::Code { text } => {
                let width = (ui.available_width() - 20.0).max(40.0);
                let said = ui.painter().layout(text.clone(), FontId::monospace(12.5), c(ink), width);
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), said.size().y + 16.0), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(8), c(theme().settings_card));
                ui.painter().galley(r.min + vec2(10.0, 8.0), said, c(ink));
            }
            ReadmeBlock::Rule => line(ui),
            ReadmeBlock::Picture { caption, address } => readme_picture(ui, caption, address, pictures),
        }
    }
}

/// The Plugins page's card into the store: Browse Plugins with the updates known, a row for each of
/// them whose plugin the list doesn't show, and Check for Updates.
pub fn browse_card(ui: &mut Ui, st: &mut StoreUi, plugins: &Arc<Plugins>) {
    st.count_updates(plugins);
    card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let known = match st.updates {
            0 => "\u{203A}".to_owned(),
            1 => "1 update  \u{203A}".to_owned(),
            n => format!("{n} updates  \u{203A}"),
        };
        let colour = if st.updates > 0 { theme().accent1 } else { theme().secondary_label };
        if word_row(ui, "Browse Plugins", &known, colour) {
            st.open(plugins);
        }
        // one the list doesn't show has no page there: updated from its row here
        for u in st.unlisted.clone() {
            line(ui);
            let word = if st.fetching { "Downloading\u{2026}".to_owned() } else { format!("Update {}", u.versions) };
            if word_row(ui, &u.name, &word, theme().accent1) {
                st.update(plugins, u.id);
            }
        }
        line(ui);
        if button_row(ui, if st.reading { "Checking\u{2026}" } else { "Check for Updates" }, false) {
            st.check_updates(plugins);
        }
    });
}

/// Browse: the search, the order and Installed Only, how many show, a card for each plugin (clicked:
/// its page), and Install from URL at the foot.
pub fn browse_page(ui: &mut Ui, st: &mut StoreUi, plugins: &Arc<Plugins>) {
    let (back, refresh) = head(ui, "Plugins", Some(if st.reading { "Reading\u{2026}" } else { "Refresh" }));
    if back {
        st.at = Shows::Plugins;
        return;
    }
    if refresh {
        st.refresh(plugins, true);
    }
    search_field(ui, st, plugins);
    let Some(list) = st.list.clone() else { return };
    card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let orders = [RegistrySort::Downloads, RegistrySort::Updated, RegistrySort::Listed, RegistrySort::Name];
        let names = registry_sort_names();
        let of_now = orders.iter().zip(&names).find(|(by, _)| **by == list.sort).map_or("", |(_, n)| n.as_str());
        if word_row(ui, "Sort By", of_now, theme().secondary_label) {
            st.choosing_sort = !st.choosing_sort;
        }
        if st.choosing_sort {
            for (by, name) in orders.into_iter().zip(&names) {
                line(ui);
                let tick = if by == list.sort { "Chosen" } else { "" };
                if word_row(ui, &format!("    {name}"), tick, theme().accent1) {
                    st.choosing_sort = false;
                    st.sort_by(plugins, by);
                }
            }
        }
        line(ui);
        if switch_row(ui, "Installed Only", list.installed_only) {
            st.show_installed_only(plugins, !list.installed_only);
        }
    });
    if let Some(note) = &list.note {
        ui.label(RichText::new(note).size(13.0).color(ORANGE));
    }
    if list.cards.is_empty() {
        let said = if st.reading { "Reading the plugin list\u{2026}" } else { &list.empty };
        ui.label(words(said, 14.0, theme().secondary_label));
    } else {
        ui.label(words(&list.summary, 12.0, theme().secondary_label));
    }
    for listed in &list.cards {
        if store_card(ui, listed, &mut st.pictures) {
            st.open_page(plugins, listed.id.clone());
        }
    }
    url_card(ui, st, plugins);
}

/// Browse's search field, as the projects screen's.
fn search_field(ui: &mut Ui, st: &mut StoreUi, plugins: &Arc<Plugins>) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
    let painter = ui.painter().clone();
    painter.rect_filled(r, CornerRadius::same(10), c(theme().settings_card));
    let glass = Rect::from_center_size(pos2(r.left() + 18.0, r.center().y), vec2(50.0, 50.0));
    crate::icons::draw_on(&painter, glass, Icon::Search, c(theme().secondary_label), c(theme().settings_card));
    // (room for the mark that clears it, once there are words)
    let room = if st.query.is_empty() { 0.0 } else { 26.0 };
    let field = Rect::from_min_max(pos2(r.left() + 36.0, r.top()), pos2(r.right() - 10.0 - room, r.bottom()));
    let edit = ui.put(
        field,
        egui::TextEdit::singleline(&mut st.query)
            .hint_text("Search Plugins")
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::symmetric(0, 8))
            .font(FontId::proportional(15.0))
            .text_color(c(theme().text))
            .align(Align2::LEFT_CENTER),
    );
    if edit.changed() {
        st.search(plugins);
    }
    // once there are words, a mark at the right clears them
    if !st.query.is_empty() {
        let at = pos2(r.right() - 20.0, r.center().y);
        clear_mark(&painter, at);
        let tap = Rect::from_center_size(at, vec2(36.0, 36.0));
        if ui.interact(tap, ui.scope_id().with("store search clear"), Sense::click()).clicked() {
            st.query.clear();
            st.search(plugins);
        }
    }
}

/// The mark that clears Browse's search: a round mark with a cross cut out of it, our own.
fn clear_mark(painter: &egui::Painter, at: Pos2) {
    painter.circle_filled(at, 8.5, c(theme().secondary_label));
    let (d, cut) = (3.4, egui::Stroke::new(1.6, c(theme().settings_card)));
    painter.line_segment([at + vec2(-d, -d), at + vec2(d, d)], cut);
    painter.line_segment([at + vec2(d, -d), at + vec2(-d, d)], cut);
}

/// Install from URL: a button, and once clicked the field for the address, Install and Cancel.
fn url_card(ui: &mut Ui, st: &mut StoreUi, plugins: &Arc<Plugins>) {
    card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        if !st.asking_url {
            if button_row(ui, "Install from URL\u{2026}", false) {
                st.asking_url = true;
                st.url.clear();
            }
            return;
        }
        ui.label(words(
            "A plugin's GitHub repository (owner/name, or its address), or the address of a plugin file.",
            13.0,
            theme().secondary_label,
        ));
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
        let inner = r.shrink2(vec2(0.0, 2.0));
        ui.painter().rect_filled(inner, CornerRadius::same(8), c(theme().background3));
        let edit = ui.put(
            inner.shrink2(vec2(10.0, 0.0)),
            egui::TextEdit::singleline(&mut st.url)
                .hint_text("owner/name")
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::symmetric(0, 9))
                .font(FontId::proportional(14.0))
                .text_color(c(theme().text))
                .align(Align2::LEFT_CENTER),
        );
        let entered = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if button_row(ui, if st.fetching { "Downloading\u{2026}" } else { "Install" }, false) || entered {
            st.install_url(plugins);
        }
        if button_row(ui, "Cancel", false) {
            st.asking_url = false;
        }
    });
}

/// A plugin's page: what it is, Install or Update, its switch and Remove while it's installed (the
/// id to ask about, if Remove was clicked), what it can do, its release's notes and its README.
pub fn store_page(ui: &mut Ui, st: &mut StoreUi, plugins: &Arc<Plugins>) -> Option<String> {
    let (back, _) = head(ui, "Browse", None);
    let page = match st.page.clone() {
        Some(page) if !back => page,
        _ => {
            st.at = Shows::Browse;
            st.page = None;
            st.pictures.leave_page();
            return None;
        }
    };
    let listed = &page.card;
    let mut removing = None;
    card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        name_line(ui, listed, 19.0);
        // (By opens its author's page once it's installed; Last update, its releases)
        link_line(ui, &listed.author_line, page.author_url.as_deref());
        downloads_line(ui, &listed.downloads_text, None);
        if let Some(said) = &page.version_line {
            ui.label(words(said, 13.0, theme().secondary_label));
        }
        if let Some(said) = &page.updated_line {
            link_line(ui, said, page.updated_url.as_deref());
        }
        link_line(ui, &page.repo_line, Some(&page.repo_url));
        ui.add_space(4.0);
        ui.label(words(&listed.description, 14.0, theme().settings_label));
        for said in [&page.restricted_note, &page.note].into_iter().flatten() {
            ui.label(RichText::new(said).size(13.0).color(ORANGE));
        }
        line(ui);
        let getting = |label| if st.fetching { "Downloading\u{2026}" } else { label };
        match page.on {
            None => {
                if button_row(ui, getting("Install"), false) {
                    st.install(plugins, listed.id.clone());
                }
            }
            Some(on) => {
                if listed.update && button_row(ui, getting("Update"), false) {
                    st.update(plugins, listed.id.clone());
                }
                if switch_row(ui, "On", on) {
                    plugins.set_on(listed.id.clone(), !on);
                    st.changed(plugins);
                }
                if button_row(ui, "Remove", true) {
                    removing = Some(listed.id.clone());
                }
            }
        }
        // the address Install from URL takes, to pass on; where to support its author
        let copied = st.copied.as_deref() == Some(listed.id.as_str());
        if button_row(ui, if copied { "Link copied" } else { "Copy link" }, false) {
            ui.ctx().copy_text(page.repo_url.clone());
            st.copied = Some(listed.id.clone());
        }
        if let Some(url) = &page.funding_url
            && button_row(ui, "Support the author", false)
        {
            crate::help_pages::open_url(url);
        }
    });
    if let Some(can) = &page.can_do {
        card(ui, |ui| {
            lettered(ui, "What It Can Do", semibold(14.0), theme().settings_label);
            ui.label(words(can, 13.0, theme().secondary_label));
        });
    }
    if !page.notes.is_empty() {
        card(ui, |ui| {
            lettered(ui, "What\u{2019}s New", semibold(14.0), theme().settings_label);
            readme(ui, &page.notes, &mut st.pictures);
        });
    }
    if let Some(none) = &page.no_readme {
        ui.label(words(none, 13.0, theme().secondary_label));
    }
    ui.scope(|ui| readme(ui, &page.readme, &mut st.pictures));
    removing
}
