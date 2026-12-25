//! Everything that scrolls on the desktop (the lists, the pages, the timeline, the bars too long for
//! the window) scrolls by one way: under the wheel, or with a press (a finger's, a pen's, the
//! mouse's) dragged along it, gliding on once let go while moving. How is the core's
//! ([`ListScroll`]); here are the pointer and the presses' places. A press on a list still gliding
//! only stops it (and may drag it on): it is taken out of the input before any of the rows could see
//! it. A control in a list takes a press for itself with [`take`], a slider asks [`across`].

use std::time::Duration;

use egui::{Context, Event, PointerButton, Pos2, RawInput, Rect, Response, Ui};
use tooncraft_core::chrome::cards::SliderDrag;
use tooncraft_core::list_scroll::{CELL_HOLD, ListScroll, ScrollInput};

macro_rules! lists {
    ($($name:ident,)*) => {
        /// What scrolls, by name: a press and a glide are the one's it names. (The tests drag each.)
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum ScrollList { $($name,)* }

        #[cfg(test)]
        impl ScrollList {
            pub const ALL: &[ScrollList] = &[$(ScrollList::$name,)*];
        }
    };
}

lists! {
    AddEffects,
    BoneBindings,
    Bones,
    BrushCollections,
    BrushEditor,
    BrushEditorTabs,
    BrushPicker,
    Brushes,
    ClipLibrary,
    ConfigSheet,
    EasingKinds,
    ExportCards,
    HelpCard,
    HelpPage,
    HierarchyAll,
    HierarchyTree,
    Layers,
    Liquify,
    MarkerPicker,
    Menu,
    Palettes,
    Picker,
    PluginPanel,
    Plugins,
    Projects,
    Properties,
    SettingsCards,
    SettingsPicker,
    SettingsTabs,
    Textures,
    TimelineBar,
    TimelineFrames,
    TimelineHeader,
    TimelineRows,
    Typefaces,
}

/// The lists shown, kept by egui between frames (`ui::prepare` adds it, after the menus' guard).
#[derive(Default)]
pub struct Scrolls {
    lists: Vec<Shown>,
    /// The frames counted: a press's number is its frame's.
    frame: u64,
    /// A press under way that began on a list gliding.
    caught: Option<Caught>,
}

/// A list drawn in the last frame.
struct Shown {
    list: ScrollList,
    scroll: ListScroll,
    view: Rect,
    most: f32,
    sideways: bool,
    /// Drawn this frame: one that isn't is gone, its press and glide with it.
    drawn: bool,
    /// The last press on it: its number (two lists one press drags share it, as the timeline's
    /// frames and rows do), whether it was a finger's, and whether it lay on an open menu's card.
    press: u64,
    finger: bool,
    on_card: bool,
    /// Its scroll (for the tests).
    #[cfg(test)]
    at: f32,
}

#[derive(Clone, Copy)]
struct Caught {
    press: u64,
    /// It went down this frame; it was let go this frame.
    new: bool,
    over: bool,
    finger: bool,
}

impl Scrolls {
    /// Takes out of `events` a press on a list still gliding, and its let-go: it is the list's alone.
    fn sift(&mut self, events: &mut Vec<Event>, on_card: impl Fn(Pos2) -> bool) {
        self.caught = self.caught.filter(|c| !c.over).map(|c| Caught { new: false, ..c });
        let finger = crate::reorder::finger_in(events);
        let Self { lists, caught, .. } = self;
        events.retain(|e| match e {
            Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, .. } if caught.is_none() => {
                // (a menu's card opened over it since takes its own presses)
                let under =
                    lists.iter().find(|l| l.scroll.gliding() && l.view.contains(*pos) && l.on_card == on_card(*pos));
                *caught = under.map(|l| Caught { press: l.press, new: true, over: false, finger });
                if caught.is_none() {
                    // pressed elsewhere: nothing goes on gliding under what that opens
                    lists.iter_mut().for_each(|l| l.scroll.stop());
                }
                caught.is_none()
            }
            Event::PointerButton { button: PointerButton::Primary, pressed: false, .. } => {
                let held = caught.as_mut().filter(|c| !c.over);
                let mine = held.is_some();
                if let Some(c) = held {
                    c.over = true;
                }
                !mine
            }
            // the window losing the pointer ends whatever was held
            Event::WindowFocused(false) => {
                if let Some(c) = caught.as_mut() {
                    c.over = true;
                }
                true
            }
            _ => true,
        });
    }
}

impl egui::Plugin for Scrolls {
    fn debug_name(&self) -> &'static str {
        "lists scrolled"
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        self.frame += 1;
        self.lists.retain_mut(|l| std::mem::take(&mut l.drawn));
        self.sift(&mut input.events, |at| crate::menu_guard::card_at(ctx, at));
    }
}

/// A list's scrolling this frame: see [`list`].
#[must_use]
pub struct Scroller {
    list: ScrollList,
    view: Rect,
    most: f32,
    over: bool,
    sideways: bool,
    wheel: Option<f32>,
    held: Option<bool>,
    by_touch: bool,
}

/// `list` shown in `view`, scrolling by `most` at most. `over`: the pointer, where it is, reaches it
/// (nothing lies over it there): it takes the wheel's turns and the presses then.
pub fn list(list: ScrollList, view: Rect, most: f32, over: bool) -> Scroller {
    Scroller { list, view, most, over, sideways: false, wheel: None, held: None, by_touch: false }
}

impl Scroller {
    /// It scrolls across, not up and down.
    pub fn sideways(self) -> Self {
        Scroller { sideways: true, ..self }
    }

    /// The wheel turns it by `by` this frame, wherever it stands.
    pub fn wheel(self, by: f32) -> Self {
        Scroller { wheel: Some(by), ..self }
    }

    /// Whether the press on it scrolls it, when what is pressed has the say (a row that can be
    /// dragged); none: nothing such is pressed.
    pub fn held(self, held: Option<bool>) -> Self {
        Scroller { held, ..self }
    }

    /// Only a touch's drag scrolls it: the mouse's selects the words in it.
    pub fn by_touch(self) -> Self {
        Scroller { by_touch: true, ..self }
    }

    /// The scroll this frame, from `scroll`.
    pub fn show(self, ui: &Ui, scroll: f32) -> f32 {
        let (pressed, down, at, turned, now) = ui.input(|i| {
            let p = &i.pointer;
            (p.primary_pressed(), p.primary_down(), p.interact_pos(), i.smooth_scroll_delta, i.time)
        });
        let wheel = self.wheel.unwrap_or(match (self.over, self.sideways) {
            (false, _) => 0.0,
            (true, false) => -turned.y,
            (true, true) => -turned.x - turned.y,
        });
        let on = at.filter(|p| {
            let touched = || ui.input(|i| i.events.iter().any(touch_starts));
            pressed && self.over && self.view.contains(*p) && (!self.by_touch || touched())
        });
        let finger = on.is_some() && ui.input(|i| crate::reorder::finger_in(&i.events));
        let on_card = on.is_some_and(|p| crate::menu_guard::card_at(ui.ctx(), p));
        let input = ScrollInput {
            pressed: on.is_some(),
            down,
            at: at.map(|p| if self.sideways { (p.x, p.y) } else { (p.y, p.x) }),
            wheel,
            held: self.held,
            most: self.most,
            now,
        };
        let shown = ui.ctx().with_plugin::<Scrolls, _>(|s| {
            let k = s.lists.iter().position(|l| l.list == self.list).unwrap_or_else(|| {
                s.lists.push(Shown {
                    list: self.list,
                    scroll: ListScroll::default(),
                    view: self.view,
                    most: 0.0,
                    sideways: self.sideways,
                    drawn: true,
                    press: 0,
                    finger: false,
                    on_card: false,
                    #[cfg(test)]
                    at: scroll,
                });
                s.lists.len() - 1
            });
            let l = s.lists.get_mut(k)?;
            (l.view, l.most, l.sideways, l.drawn) = (self.view, self.most, self.sideways, true);
            let input = match s.caught.filter(|c| c.press == l.press) {
                // (what the rows say is of no press of theirs)
                Some(c) => {
                    l.finger = c.finger;
                    ScrollInput { pressed: c.new, down: !c.over, held: None, ..input }
                }
                None => {
                    if input.pressed {
                        (l.press, l.finger, l.on_card) = (s.frame, finger, on_card);
                    }
                    input
                }
            };
            let to = l.scroll.frame(scroll, input);
            #[cfg(test)]
            {
                l.at = to;
            }
            Some((to, l.scroll.gliding()))
        });
        match shown.flatten() {
            Some((to, gliding)) => {
                if gliding {
                    ui.ctx().request_repaint();
                }
                to
            }
            None => ListScroll::default().frame(scroll, ScrollInput { pressed: false, ..input }),
        }
    }
}

fn touch_starts(e: &Event) -> bool {
    matches!(e, Event::Touch { phase: egui::TouchPhase::Start, .. })
}

/// What `content` lays out (a page of words, a menu's rows) in `area`, scrolled as `list` when it is
/// longer than that: egui lays it out and draws its bar. `salt` tells one page from another, each
/// keeping its place; `from_top`, it starts again at its top.
pub fn area<R>(
    ui: &mut Ui,
    list: ScrollList,
    salt: impl std::hash::Hash + std::fmt::Debug,
    area: egui::ScrollArea,
    from_top: bool,
    content: impl FnOnce(&mut Ui) -> R,
) -> R {
    let id = ui.scope_id().with(("scrolled area", &salt));
    // where it showed, how far it went and where it stood, as last laid out
    let (view, most, at) = ui.data(|d| d.get_temp(id)).unwrap_or((Rect::NOTHING, 0.0f32, 0.0f32));
    let over = ui.is_enabled() && ui.rect_contains_pointer(view);
    let at = self::list(list, view, most, over).by_touch().show(ui, if from_top { 0.0 } else { at });
    let out = area
        .id_salt(&salt)
        .scroll_source(egui::scroll_area::ScrollSource::SCROLL_BAR)
        .vertical_scroll_offset(at)
        .show(ui, content);
    let most = (out.content_size.y - out.inner_rect.height()).max(0.0);
    ui.data_mut(|d| d.insert_temp(id, (out.inner_rect, most, out.state.clamped_offset().y)));
    out.inner
}

/// The way the press under way goes in the list it began in, up and down the list being its own
/// (none: it began in no list).
pub fn way(ctx: &Context) -> Option<SliderDrag> {
    with(ctx, |s| s.lists.iter().filter(|l| !l.sideways).find_map(|l| l.scroll.way())).flatten()
}

/// Whether the press under way may move a slider: it went across, or is in no list.
pub fn across(ctx: &Context) -> bool {
    way(ctx).is_none_or(|w| w == SliderDrag::Slider)
}

/// A control took the press under way: no list scrolls with it.
pub fn take(ctx: &Context) {
    with(ctx, |s| s.lists.iter_mut().for_each(|l| l.scroll.take()));
}

/// A cell that a drag moves is drawn (`response`, its own). A press of the mouse or a pen on it is the
/// cell's at once, a finger's only once held (as on a tablet: moved sooner, the list scrolls with
/// it). Whether the cell's drag starts now.
pub fn cell_dragged(response: &Response) -> bool {
    let ctx = &response.ctx;
    let finger = with(ctx, |s| s.lists.iter().any(Shown::finger_on)).unwrap_or(false);
    if finger {
        return finger_held(response);
    }
    if response.is_pointer_button_down_on() {
        take(ctx);
    }
    response.drag_started()
}

/// A finger has rested on a cell (`response`, its own) of a list longer than it shows as long as lifts
/// the cell: the press is the cell's from now on. Once a press.
fn finger_held(response: &Response) -> bool {
    if !response.is_pointer_button_down_on() {
        return false;
    }
    let ctx = &response.ctx;
    let still = |l: &Shown| l.finger_on() && !l.scroll.taken() && l.scroll.way() == Some(SliderDrag::Undecided);
    if !with(ctx, |s| s.lists.iter().any(still)).unwrap_or(false) {
        return false;
    }
    let Some(held) = ctx.input(|i| i.pointer.press_start_time().map(|t| i.time - t)) else { return false };
    if held < CELL_HOLD {
        ctx.request_repaint_after(Duration::from_secs_f64((CELL_HOLD - held).max(0.001)));
        return false;
    }
    take(ctx);
    true
}

impl Shown {
    fn finger_on(&self) -> bool {
        self.finger && self.most > 0.5 && self.scroll.way().is_some()
    }
}

fn with<R>(ctx: &Context, f: impl FnOnce(&mut Scrolls) -> R) -> Option<R> {
    ctx.with_plugin::<Scrolls, _>(f)
}

/// How a list shows, for the tests.
#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub view: Rect,
    pub most: f32,
    pub at: f32,
    pub sideways: bool,
    pub gliding: bool,
}

#[cfg(test)]
pub fn look(ctx: &Context, list: ScrollList) -> Option<Look> {
    let of =
        |l: &Shown| Look { view: l.view, most: l.most, at: l.at, sideways: l.sideways, gliding: l.scroll.gliding() };
    with(ctx, |s| s.lists.iter().find(|l| l.list == list && l.drawn).map(of)).flatten()
}
