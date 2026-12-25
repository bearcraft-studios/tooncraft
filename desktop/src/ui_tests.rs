//! The interface run without a window: every popover, sheet and page drawn in windows as small as
//! the app allows (and smaller) and at the usual sizes, none panicking as it places itself; and
//! taps and strokes fed as the system gives them.

use tooncraft_core::{ProjectLibrary, Session};

use crate::ui::{self, Popover, UiState};

thread_local! {
    /// The frames' clock: egui wants it to go forward.
    static CLOCK: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

fn tick() -> f64 {
    CLOCK.with(|c| {
        c.set(c.get() + 0.1);
        c.get()
    })
}

const POPOVERS: [Popover; 30] = [
    Popover::Menu,
    Popover::Fps,
    Popover::Onion,
    Popover::Loop,
    Popover::Colour,
    Popover::RowMenu,
    Popover::KeyRowMenu,
    Popover::KeyMenu,
    Popover::AddRowMenu,
    Popover::DrawingMenu,
    Popover::Scenes,
    Popover::Brushes,
    Popover::Settings,
    Popover::Library,
    Popover::Easing,
    Popover::ScalingMode,
    Popover::ResizingFilter,
    Popover::SelectionMode,
    Popover::SelectionMore,
    Popover::SoftEdge,
    Popover::AddShape,
    Popover::PathMode,
    Popover::Liquify,
    Popover::AddMesh,
    Popover::Hierarchy,
    Popover::CellMenu,
    Popover::CursorMenu,
    Popover::MarkerInfo,
    Popover::TimelineHeight,
    Popover::Help,
];

/// The window's least size (`main.rs`), smaller (a small display scaled up, the window maximised
/// on it), a small laptop's and the window's first size.
const SCREENS: [(f32, f32); 4] = [(640.0, 480.0), (480.0, 360.0), (1024.0, 600.0), (1440.0, 900.0)];

fn frames(ctx: &egui::Context, (w, h): (f32, f32), n: usize, mut run: impl FnMut(&mut egui::Ui)) {
    for _ in 0..n {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))),
            time: Some(tick()),
            ..Default::default()
        };
        ctx.run_ui(raw, |ui| run(ui)).textures_delta.clear();
    }
}

fn context() -> egui::Context {
    let ctx = egui::Context::default();
    ui::prepare(&ctx);
    ctx
}

#[test]
fn every_popover_keeps_on_a_small_screen_without_panicking() {
    let ctx = context();
    for screen in SCREENS {
        for (i, pop) in POPOVERS.iter().enumerate() {
            let session = Session::new();
            session.set_timeline_expanded(i % 2 == 0);
            let mut state = UiState::default();
            state.layers_open = i % 3 == 0;
            state.properties_open = i % 4 == 0;
            match pop {
                Popover::Settings => state.settings.open(session.settings_tab(), false),
                Popover::Library => state.clip_library.open(&session),
                Popover::Brushes => session.open_brush_library(),
                _ => {}
            }
            state.popover = Some(*pop);
            state.popover_anchor = egui::pos2(screen.0 - 20.0, 30.0);
            state.menu_anchor = egui::pos2(20.0, screen.1 - 20.0);
            frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
        }
    }
}

#[test]
fn every_page_and_menu_keeps_on_a_small_screen_without_panicking() {
    let ctx = context();
    for screen in SCREENS {
        for page in 0..11 {
            let session = Session::new();
            session.set_timeline_expanded(true);
            let mut state = UiState::default();
            state.layers_open = true;
            state.properties_open = true;
            match page {
                0 => state.effects_page = true,
                1 => state.blend_page = true,
                2 => state.loop_page = true,
                3 => state.typeface_page = true,
                4 => state.bone_hierarchy_page = true,
                5 => state.bone_bindings_page = true,
                6 => state.export.open(&session),
                7 => state.add_menu = Some(screen.1 / 2.0),
                8 => state.layer_menu = Some((0, screen.1 / 2.0)),
                9 => {
                    // a stroke's Alignment list pushed (a page for a settings card's row)
                    session.add_effect(false, 128);
                    let id = session.effect_card(false).map_or(0, |c| c.id);
                    state.choice_page = Some((false, id, tooncraft_core::editor::EffectControl::Alignment));
                }
                _ => state.fullscreen = true,
            }
            frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
        }
    }
}

#[test]
fn the_projects_screen_and_new_project_sheet_keep_on_a_small_screen_without_panicking() {
    let dir = std::env::temp_dir().join(format!("tooncraft-fit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let library = ProjectLibrary::new(dir.to_string_lossy().into_owned());
    let ctx = context();
    for screen in SCREENS {
        for sheet in [false, true] {
            let mut st = crate::projects::ProjectsUi::default();
            if sheet {
                st.sheet = Some(crate::projects::Sheet::new(library.recent_configs()));
            }
            frames(&ctx, screen, 3, |ui| {
                crate::projects::show(ui, &library, &mut st);
            });
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Frames at 1440 × 900 with `events` fed one frame each.
fn feed(ctx: &egui::Context, events: Vec<egui::Event>, run: impl FnMut(&mut egui::Ui)) {
    feed_at(ctx, (1440.0, 900.0), events, run);
}

/// Frames on a `w` × `h` screen with `events` fed one frame each.
fn feed_at(ctx: &egui::Context, (w, h): (f32, f32), events: Vec<egui::Event>, mut run: impl FnMut(&mut egui::Ui)) {
    for e in events {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))),
            time: Some(tick()),
            events: vec![e],
            ..Default::default()
        };
        ctx.run_ui(raw, |ui| run(ui)).textures_delta.clear();
    }
}

fn click_at(p: egui::Pos2) -> Vec<egui::Event> {
    let b = |pressed| egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    vec![egui::Event::PointerMoved(p), b(true), b(false), egui::Event::PointerMoved(p)]
}

#[test]
fn the_view_popover_takes_a_click_on_its_rows() {
    let dir = std::env::temp_dir().join(format!("tooncraft-view-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let library = ProjectLibrary::new(dir.to_string_lossy().into_owned());
    let ctx = context();
    let mut st = crate::projects::ProjectsUi::default();
    let none = |ctx: &egui::Context, st: &mut crate::projects::ProjectsUi| {
        frames(ctx, (1440.0, 900.0), 3, |ui| {
            crate::projects::show(ui, &library, st);
        })
    };
    none(&ctx, &mut st);
    // the view button, then List (the second row) and Name (the first sort)
    feed(&ctx, click_at(egui::pos2(1268.0, 24.0)), |ui| {
        crate::projects::show(ui, &library, &mut st);
    });
    assert_eq!(st.popover, Some(crate::projects::Pop::View));
    // a tap on the card between its rows (the "Sort by" heading) first: the rows still take taps
    feed(&ctx, click_at(egui::pos2(1236.0, 176.0)), |ui| {
        crate::projects::show(ui, &library, &mut st);
    });
    assert_eq!(st.popover, Some(crate::projects::Pop::View));
    feed(&ctx, click_at(egui::pos2(1236.0, 132.0)), |ui| {
        crate::projects::show(ui, &library, &mut st);
    });
    assert_eq!(library.view().view, tooncraft_core::ViewMode::List);
    feed(&ctx, click_at(egui::pos2(1244.0, 212.0)), |ui| {
        crate::projects::show(ui, &library, &mut st);
    });
    assert_eq!(library.view().sort, tooncraft_core::SortOrder::Name);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The middle of the Help card's Share Log row on a `w` × `h` screen (the card in its middle).
fn share_log_row(w: f32, h: f32) -> egui::Pos2 {
    use tooncraft_core::projects as pj;
    let rows = pj::help_rows();
    let at = rows.iter().position(|r| r.action == pj::HelpAction::ShareLog).unwrap();
    let top = h / 2.0 - pj::help_card_height() / 2.0 + pj::HELP_HEADER + 1.0;
    egui::pos2(w / 2.0, top + at as f32 * (pj::HELP_ROW + 1.0) + pj::HELP_ROW / 2.0)
}

#[test]
fn in_a_short_window_the_help_card_keeps_inside_and_its_rows_scroll_to_share_log() {
    use tooncraft_core::projects as pj;
    // a phone on its side or a small window: 480 tall, the card 460, its rows scrolling 150
    let dir = std::env::temp_dir().join(format!("tooncraft-help-short-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let library = ProjectLibrary::new(dir.to_string_lossy().into_owned());
    let ctx = context();
    let screen = (640.0, 480.0);
    let mut st = crate::projects::ProjectsUi::default();
    st.popover = Some(crate::projects::Pop::Help);
    frames(&ctx, screen, 3, |ui| {
        crate::projects::show(ui, &library, &mut st);
    });
    let f = pj::help_card_frame(480.0);
    assert_eq!((f.top, f.height, f.scroll_most), (10.0, 460.0, 150.0));
    // Share Log lies under the card's bottom until the rows are scrolled: a tap there closes the card
    let list_top = f.top + pj::HELP_HEADER + 1.0;
    let share = |scroll: f32| egui::pos2(320.0, list_top + 8.0 * (pj::HELP_ROW + 1.0) + pj::HELP_ROW / 2.0 - scroll);
    assert!(share(0.0).y > f.top + f.height);
    // the wheel over the rows scrolls them to the end (and no further)
    let wheel = |dy: f32| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, dy),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    };
    let at = egui::pos2(320.0, 300.0);
    let mut events = vec![egui::Event::PointerMoved(at), wheel(-2000.0)];
    events.extend((0..60).map(|_| egui::Event::PointerMoved(at)));
    feed_at(&ctx, screen, events, |ui| {
        crate::projects::show(ui, &library, &mut st);
    });
    assert_eq!(st.popover, Some(crate::projects::Pop::Help));
    feed_at(&ctx, screen, click_at(share(150.0)), |ui| {
        crate::projects::show(ui, &library, &mut st);
    });
    assert_eq!((st.popover, st.share_log), (None, true));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_projects_help_card_asks_for_the_log_on_share_log_and_closes_on_a_tap_outside() {
    let dir = std::env::temp_dir().join(format!("tooncraft-help-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let library = ProjectLibrary::new(dir.to_string_lossy().into_owned());
    let ctx = context();
    let mut st = crate::projects::ProjectsUi::default();
    frames(&ctx, (1440.0, 900.0), 3, |ui| {
        crate::projects::show(ui, &library, &mut st);
    });
    // the header's Help opens the card
    let help = tooncraft_core::projects::header_positions(1440.0)[0] + 10.0;
    feed(&ctx, click_at(egui::pos2(help, 24.0)), |ui| {
        crate::projects::show(ui, &library, &mut st);
    });
    assert_eq!(st.popover, Some(crate::projects::Pop::Help));
    // Imprint (the row above): the card closes and its page shows; the page's Close takes it away
    feed(&ctx, click_at(share_log_row(1440.0, 900.0) - egui::vec2(0.0, 59.0)), |ui| {
        crate::projects::show(ui, &library, &mut st);
    });
    assert_eq!((st.popover, st.share_log, st.help.page), (None, false, Some(7)));
    frames(&ctx, (1440.0, 900.0), 2, |ui| {
        crate::projects::show(ui, &library, &mut st);
    });
    let f = tooncraft_core::help::help_page_frame(1440.0, 900.0);
    let close = egui::pos2(f.x + f.width - 30.0, f.y + tooncraft_core::help::PAGE_BAR / 2.0);
    feed(&ctx, click_at(close), |ui| {
        crate::projects::show(ui, &library, &mut st);
    });
    assert_eq!(st.help.page, None);
    // Leave a Review (the fourth row): its question first
    st.popover = Some(crate::projects::Pop::Help);
    feed(&ctx, click_at(share_log_row(1440.0, 900.0) - egui::vec2(0.0, 5.0 * 59.0)), |ui| {
        crate::projects::show(ui, &library, &mut st);
    });
    assert!(st.help.asking && st.popover.is_none());
    st.help = Default::default();
    // Share Log: the card closes and the app is asked to save the log
    st.popover = Some(crate::projects::Pop::Help);
    feed(&ctx, click_at(share_log_row(1440.0, 900.0)), |ui| {
        crate::projects::show(ui, &library, &mut st);
    });
    assert_eq!((st.popover, st.share_log), (None, true));
    // open again, a tap outside closes it without asking
    st.share_log = false;
    st.popover = Some(crate::projects::Pop::Help);
    feed(&ctx, click_at(egui::pos2(100.0, 450.0)), |ui| {
        crate::projects::show(ui, &library, &mut st);
    });
    assert_eq!((st.popover, st.share_log), (None, false));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_editor_menus_help_shows_the_help_card_whose_share_log_asks_for_the_log() {
    let ctx = context();
    // wide (the menu under Actions) and not (under the burger)
    for screen in [(1440.0, 900.0), (700.0, 700.0)] {
        let session = Session::new();
        let mut state = UiState::default();
        frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
        state.popover = Some(Popover::Menu);
        frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
        // the menu's Help row, where the core lays it
        let wide = screen.0 > tooncraft_core::chrome::WIDE_SCREEN;
        let rows = tooncraft_core::chrome::editor_menu(wide);
        let tip = state.menu_anchor;
        let b = tooncraft_core::chrome::editor_menu_card(tip.x, tip.y, screen.0, wide);
        let mut y = b.y + tooncraft_core::chrome::MENU_PAD;
        let mut at = None;
        for (i, row) in rows.iter().enumerate() {
            if i > 0 && rows.get(i - 1).is_some_and(|r| r.group != row.group) {
                y += 2.0 * tooncraft_core::chrome::MENU_GAP + 1.0;
            }
            if row.label == "Help" {
                at = Some(egui::pos2(b.x + b.width / 2.0, y + tooncraft_core::chrome::MENU_ROW / 2.0));
            }
            y += tooncraft_core::chrome::MENU_ROW;
        }
        feed_at(&ctx, screen, click_at(at.unwrap()), |ui| ui::editor(ui, &session, &mut state));
        assert_eq!(state.popover, Some(Popover::Help), "{screen:?}");
        frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
        assert_eq!(state.popover, Some(Popover::Help), "{screen:?}: it stays");
        feed_at(&ctx, screen, click_at(share_log_row(screen.0, screen.1)), |ui| ui::editor(ui, &session, &mut state));
        assert_eq!((state.popover, state.share_log), (None, true), "{screen:?}");
    }
}

#[test]
fn the_recording_sheets_button_starts_and_stops_a_recording() {
    let session = Session::new();
    session.recording_open();
    // the microphone answered already (none is opened in a test)
    session.recording_permission(true);
    let mut state = UiState::default();
    let ctx = context();
    let z = tooncraft_core::recording_sizes();
    let sheet = egui::Rect::from_center_size(egui::pos2(720.0, 450.0), egui::vec2(z.width, z.height));
    let (top, bottom) = (sheet.top() + z.stack_top, sheet.bottom() - z.stack_bottom);
    let gap = ((bottom - top - z.name_height - z.meters_height - z.button) / 2.0).max(0.0);
    let button = egui::pos2(720.0, top + z.name_height + gap + z.meters_height + gap + z.button / 2.0);
    frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
    feed(&ctx, click_at(button), |ui| ui::editor(ui, &session, &mut state));
    assert!(session.recording_view().is_some_and(|v| v.recording), "started");
    for _ in 0..10 {
        session.recording_push(vec![0x10; 4410 * 4], 44_100, 2);
        frames(&ctx, (1440.0, 900.0), 1, |ui| ui::editor(ui, &session, &mut state));
    }
    feed(&ctx, click_at(button), |ui| ui::editor(ui, &session, &mut state));
    assert!(session.recording_view().is_none(), "stopped");
}

#[test]
fn a_mouse_stroke_ends_when_its_release_is_lost_or_the_window_loses_the_keyboard() {
    let ctx = context();
    for focus in [false, true] {
        let session = Session::new();
        let mut state = UiState::default();
        frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
        let at = |x: f32| egui::pos2(x, 400.0);
        let press = egui::Event::PointerButton {
            pos: at(600.0),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        };
        let stroke = vec![egui::Event::PointerMoved(at(600.0)), press, egui::Event::PointerMoved(at(650.0))];
        feed(&ctx, stroke, |ui| ui::editor(ui, &session, &mut state));
        assert!(!session.tool_state().can_undo, "the stroke goes on");
        if focus {
            feed(&ctx, vec![egui::Event::WindowFocused(false)], |ui| ui::editor(ui, &session, &mut state));
        } else {
            // the system let the button go out of the window: egui saw the pointer leave, no release
            state.mouse_releases = 1;
            feed(&ctx, vec![egui::Event::PointerGone], |ui| ui::editor(ui, &session, &mut state));
        }
        assert!(session.tool_state().can_undo, "the stroke ended (focus lost: {focus})");
        // the mouse moved over the canvas afterwards, no button held: nothing drawn
        let before = session.revision();
        let hover = vec![egui::Event::PointerMoved(at(700.0)), egui::Event::PointerMoved(at(800.0))];
        feed(&ctx, hover, |ui| ui::editor(ui, &session, &mut state));
        assert_eq!(session.revision(), before, "focus lost: {focus}");
    }
}

#[test]
fn the_wheel_over_an_open_panel_leaves_the_canvas_where_it_is() {
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    state.properties_open = true;
    frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
    let wheel = |at: egui::Pos2| {
        vec![
            egui::Event::PointerMoved(at),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -360.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    };
    // the panel is at the right, beside the right bar
    let before = session.revision();
    feed(&ctx, wheel(egui::pos2(1250.0, 300.0)), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(session.revision(), before, "over the panel");
    feed(&ctx, wheel(egui::pos2(500.0, 300.0)), |ui| ui::editor(ui, &session, &mut state));
    assert_ne!(session.revision(), before, "over the canvas");
}

#[test]
fn the_properties_cards_scroll_under_the_wheel_when_they_dont_fit() {
    let ctx = context();
    let session = Session::new();
    // a blur, a shadow and a stroke (none picked): with Blending and Transform, more than a short
    // window's panel shows above the timeline
    for kind in [100, 101, 128] {
        session.add_effect(false, kind);
    }
    session.select_effect(None);
    let mut state = UiState::default();
    state.properties_open = true;
    let screen = (1440.0, 600.0);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    // the quick guide adding an effect brings, put away (it covers the panel)
    for _ in 0..8 {
        if session.quick_guide(screen.0, screen.1).is_none() {
            break;
        }
        session.quick_guide_skip();
    }
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    assert!(session.quick_guide(screen.0, screen.1).is_none());
    let content = state.properties_content;
    assert!(content > 450.0, "{content}");
    assert_eq!(state.properties_scroll, 0.0);
    let wheel = |at: egui::Pos2, dy: f32| {
        vec![
            egui::Event::PointerMoved(at),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, dy),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    };
    // down over the panel: the cards go up, no further than the last one's bottom
    let before = session.revision();
    feed_at(&ctx, screen, wheel(egui::pos2(1250.0, 220.0), -2000.0), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 20, |ui| ui::editor(ui, &session, &mut state));
    let most = state.properties_scroll;
    assert!(most > 0.0 && most < content - 100.0, "{most} of {content}");
    assert_eq!(session.revision(), before, "the canvas stays");
    // the same content laid out again (it doesn't grow as it scrolls)
    assert!((state.properties_content - content).abs() < 1.0);
    // up again: back to the top
    feed_at(&ctx, screen, wheel(egui::pos2(1250.0, 220.0), 4000.0), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 20, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.properties_scroll, 0.0);
    // a tall window shows them all: nothing to scroll
    frames(&ctx, (1440.0, 2000.0), 3, |ui| ui::editor(ui, &session, &mut state));
    feed_at(&ctx, (1440.0, 2000.0), wheel(egui::pos2(1250.0, 220.0), -2000.0), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    frames(&ctx, (1440.0, 2000.0), 20, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.properties_scroll, 0.0);
}

#[test]
fn the_export_and_settings_pages_take_taps_after_one_on_their_ground() {
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    state.export.open(&session);
    frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
    // the page's title bar, then the GIF tab
    feed(&ctx, click_at(egui::pos2(400.0, 44.0)), |ui| ui::editor(ui, &session, &mut state));
    feed(&ctx, click_at(egui::pos2(94.0, 154.0)), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(session.export_page(false).tab, tooncraft_core::ExportTab::Gif);
    let session = Session::new();
    let mut state = UiState::default();
    state.settings.open(session.settings_tab(), false);
    state.popover = Some(Popover::Settings);
    frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
    // the card's title, then the Tools tab (a wide screen's card, 700 × 680 in the middle: from
    // (370, 110), where the sheet's were from (0, 54))
    feed(&ctx, click_at(egui::pos2(430.0, 144.0)), |ui| ui::editor(ui, &session, &mut state));
    feed(&ctx, click_at(egui::pos2(470.0, 250.0)), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(session.settings_tab(), tooncraft_core::SettingsTab::Tools);
}

#[test]
fn an_alerts_buttons_take_taps_after_one_on_its_card() {
    let ctx = context();
    // short labels sit side by side: the card's last row, the destructive one on the right
    let l = tooncraft_core::alert::alert_layout(1440.0, 900.0, 1, 1, vec![40.0, 40.0]);
    let card = &l.card;
    let mid = |b: &tooncraft_core::alert::Bounds| egui::pos2(b.x + b.width / 2.0, b.y + b.height / 2.0);
    let delete = l.buttons.get(1).map(mid).unwrap();
    for top in [false, true] {
        let run = |ctx: &egui::Context, events: Vec<egui::Event>| {
            let mut picked = None;
            feed(ctx, events, |ui| {
                let screen = ui.max_rect();
                let buttons = [("No", false), ("Yes", true)];
                let got = if top {
                    crate::projects::top_alert(ui, screen, "Gone", "It goes.", &buttons)
                } else {
                    crate::projects::alert(ui, screen, "Gone", "It goes.", &buttons)
                };
                picked = picked.or(got);
            });
            picked
        };
        run(&ctx, vec![egui::Event::PointerGone, egui::Event::PointerGone]);
        // the card's title first, then the second button
        assert_eq!(run(&ctx, click_at(egui::pos2(card.x + card.width / 2.0, card.y + 20.0))), None);
        let picked = run(&ctx, click_at(delete));
        assert_eq!(picked, Some(1), "over everything: {top}");
    }
}

#[test]
fn the_editor_menu_takes_a_tap_on_settings_on_any_screen() {
    let ctx = context();
    for (screen, expanded) in [((1440.0, 900.0), false), ((652.0, 442.0), false), ((652.0, 442.0), true)] {
        let session = Session::new();
        session.set_timeline_expanded(expanded);
        let mut state = UiState::default();
        frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
        state.popover = Some(Popover::Menu);
        frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
        // the card's rows from the core: Settings's middle
        let wide = screen.0 > tooncraft_core::chrome::WIDE_SCREEN;
        let rows = tooncraft_core::chrome::editor_menu(wide);
        let tip = state.menu_anchor;
        let b = tooncraft_core::chrome::editor_menu_card(tip.x, tip.y, screen.0, wide);
        let mut y = b.y + tooncraft_core::chrome::MENU_PAD;
        let mut at = None;
        for (i, row) in rows.iter().enumerate() {
            if i > 0 && rows.get(i - 1).is_some_and(|r| r.group != row.group) {
                y += 2.0 * tooncraft_core::chrome::MENU_GAP + 1.0;
            }
            if row.label == "Settings" {
                at = Some(egui::pos2(b.x + b.width / 2.0, y + tooncraft_core::chrome::MENU_ROW / 2.0));
            }
            y += tooncraft_core::chrome::MENU_ROW;
        }
        let p = at.unwrap();
        feed_at(&ctx, screen, click_at(p), |ui| ui::editor(ui, &session, &mut state));
        assert_eq!(state.popover, Some(Popover::Settings), "{screen:?}, timeline open: {expanded}");
    }
}

#[test]
fn taps_on_a_quick_guide_or_an_alert_over_the_canvas_leave_the_drawing_alone() {
    let ctx = context();
    for alert in [false, true] {
        let session = Session::new();
        let mut state = UiState::default();
        if alert {
            state.sound.add_alert = true;
        } else {
            // the editor's first showing brings its quick guide
            session.editor_shown();
        }
        frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
        // the guide's card in the middle of the screen, or the alert's title (its buttons, below,
        // would open a file picker): both over the canvas
        let card = tooncraft_core::alert::alert_layout(1440.0, 900.0, 1, 0, vec![200.0; 4]).card;
        let at = if alert { egui::pos2(card.x + card.width / 2.0, card.y + 20.0) } else { egui::pos2(720.0, 440.0) };
        feed(&ctx, click_at(at), |ui| ui::editor(ui, &session, &mut state));
        assert!(!alert || state.sound.add_alert, "the alert stays up");
        assert!(!session.tool_state().can_undo, "nothing painted under the {}", if alert { "alert" } else { "guide" });
    }
}

#[test]
fn a_settings_list_row_pushes_its_page_where_a_pick_takes_at_once() {
    use tooncraft_core::chrome::cards as k;
    use tooncraft_core::editor::EffectControl;
    let ctx = context();
    let session = Session::new();
    // a stroke (picked): its card under the Effects card, Width then Alignment
    session.add_effect(false, 128);
    let id = session.effect_card(false).unwrap().id;
    let mut state = UiState::default();
    let panel =
        egui::Rect::from_min_size(egui::pos2(1000.0, 60.0), egui::vec2(tooncraft_core::chrome::PANEL_WIDTH, 800.0));
    let show = |ui: &mut egui::Ui, state: &mut UiState| crate::properties::show(ui, &session, state, panel);
    frames(&ctx, (1440.0, 900.0), 3, |ui| show(ui, &mut state));
    let effects = k::first_card_top(panel.top() + 82.0) + k::effects_card_height(1);
    let row = k::next_card_top(effects) + k::CARD_HEADER + k::SLIDER_ROW + k::CARD_ROW / 2.0;
    feed(&ctx, click_at(egui::pos2(panel.center().x, row)), |ui| show(ui, &mut state));
    assert_eq!(state.choice_page, Some((false, id, EffectControl::Alignment)));
    frames(&ctx, (1440.0, 900.0), 2, |ui| show(ui, &mut state));
    // the page: back, the heading, Outside / Center / Inside; Inside picked, the page staying
    let s = tooncraft_core::brush_sizes();
    let item = |i: f32| panel.top() + s.editor_header + 40.5 + (s.picker_row + 1.0) * i + s.picker_row / 2.0;
    feed(&ctx, click_at(egui::pos2(panel.center().x, item(2.0))), |ui| show(ui, &mut state));
    assert_eq!(session.choice_picker(false, id, EffectControl::Alignment).unwrap().label, "Inside");
    assert!(state.choice_page.is_some(), "the page stays after a pick");
    feed(&ctx, click_at(egui::pos2(panel.center().x, item(1.0))), |ui| show(ui, &mut state));
    assert_eq!(session.choice_picker(false, id, EffectControl::Alignment).unwrap().label, "Center");
    // back to the panel, the row showing the pick
    feed(&ctx, click_at(egui::pos2(panel.left() + 40.0, panel.top() + s.editor_header / 2.0)), |ui| {
        show(ui, &mut state)
    });
    assert_eq!(state.choice_page, None);
    // the page goes back by itself when its row goes (the effect deleted under it)
    state.choice_page = Some((false, id, EffectControl::Alignment));
    session.delete_effect(false, id);
    frames(&ctx, (1440.0, 900.0), 2, |ui| show(ui, &mut state));
    assert_eq!(state.choice_page, None);
}

#[test]
fn the_size_slider_shows_its_preview_while_held_and_keeps_it_after_a_tap_on_its_knob() {
    use tooncraft_core::chrome::slider::bar_slider_knob_x;
    let ctx = context();
    let session = Session::new();
    session.tap_tool(tooncraft_core::editor::Tool::Brush);
    let mut state = UiState::default();
    frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
    // the two sliders where the wide bar lays them; the knob's middle on the bar's
    let bar = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440.0, tooncraft_core::chrome::TOP_BAR));
    let (size, strength) = ui::option_rects(bar, tooncraft_core::editor::Tool::Brush);
    let (size_left, strength_left, width) = (size.left(), strength.left(), size.width());
    let before = session.tool_state();
    let knob = egui::pos2(size_left + bar_slider_knob_x(width, before.size), 25.0);
    // a quick still press on the knob: the preview opens and stays, the size as it was
    feed(&ctx, click_at(knob), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, Some(ui::Popover::SliderPreview));
    assert!(state.slider_preview.as_ref().is_some_and(|p| p.kept && !p.strength));
    assert_eq!(session.tool_state().size, before.size);
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, Some(ui::Popover::SliderPreview));
    // a click beside it (on the other slider) only closes it, the strength as it was
    let knob = egui::pos2(strength_left + bar_slider_knob_x(width, before.strength), 25.0);
    feed(&ctx, click_at(knob - egui::vec2(30.0, 0.0)), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, None);
    assert_eq!(session.tool_state().strength, before.strength);
    // a drag on the Strength knob: its preview while held, gone when let go, the strength moved
    let to = egui::pos2((knob.x - 60.0).max(strength_left + 20.0), 25.0);
    let press = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let held = vec![egui::Event::PointerMoved(knob), press(knob, true), egui::Event::PointerMoved(to)];
    feed(&ctx, held, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, Some(ui::Popover::SliderPreview));
    assert!(state.slider_preview.as_ref().is_some_and(|p| !p.kept && p.strength));
    feed(&ctx, vec![egui::Event::PointerMoved(to), press(to, false)], |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, None);
    assert!(session.tool_state().strength < before.strength);
    // the smudge's Strength shows none
    session.tap_tool(tooncraft_core::editor::Tool::Smudge);
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    let t = session.tool_state();
    let knob = egui::pos2(strength_left + bar_slider_knob_x(width, t.strength), 25.0);
    feed(&ctx, vec![egui::Event::PointerMoved(knob), press(knob, true)], |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, None);
    feed(&ctx, vec![press(knob, false)], |ui| ui::editor(ui, &session, &mut state));
}

#[test]
fn the_colour_popover_turns_a_path_layer_to_a_gradient_and_its_slider_puts_stops_in() {
    use tooncraft_core::editor::gradients::ColourKind;
    let ctx = context();
    let session = Session::new();
    // a hexagon's path layer, the transform tool in hand: the colour button is bound to its fill
    session.add_shape(tooncraft_core::ShapePreset::Hexagon);
    let mut state = UiState::default();
    frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
    // the popover left of the colour button (1415, 75): its card from (966, 59.5), 400 wide
    state.popover = Some(ui::Popover::Colour);
    state.popover_anchor = egui::pos2(1415.0, 75.0);
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(session.colour_fill().map(|f| f.kind), Some(ColourKind::Solid));
    assert!(session.gradient_gizmo().is_none());
    // Linear, the middle of the three buttons at the top right
    feed(&ctx, click_at(egui::pos2(1301.0, 89.5)), |ui| ui::editor(ui, &session, &mut state));
    let fill = session.colour_fill().unwrap();
    assert_eq!((fill.kind, fill.stops.len()), (ColourKind::Linear, 2));
    assert_eq!(state.popover, Some(ui::Popover::Colour));
    // the canvas gizmo shows while the popover is open
    assert_eq!(session.gradient_gizmo().map(|g| g.handles.len()), Some(2));
    // a tap on the slider's track half way: a stop put in, selected
    feed(&ctx, click_at(egui::pos2(966.0 + 200.0, 59.5 + 64.5 + 13.0)), |ui| ui::editor(ui, &session, &mut state));
    let fill = session.colour_fill().unwrap();
    assert_eq!((fill.stops.len(), fill.selected), (3, 1));
    assert!((fill.stops[1].at - 0.5).abs() < 0.01, "{}", fill.stops[1].at);
    // closed: the gizmo goes
    state.popover = None;
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    assert!(session.gradient_gizmo().is_none());
}

/// The gradient's handles drag on the canvas while the colour popover is open at its own size: a
/// press on one was taken as a press beside the card, which closed the popover (cospaws, discord).
#[test]
fn the_gradient_handles_drag_while_the_colour_popover_is_open() {
    use tooncraft_core::editor::gradients::ColourKind;
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    // the view laid out first, so that the hexagon lies in the middle of it
    frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
    session.add_shape(tooncraft_core::ShapePreset::Hexagon);
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    state.popover = Some(ui::Popover::Colour);
    state.popover_anchor = egui::pos2(1415.0, 75.0);
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    feed(&ctx, click_at(egui::pos2(1301.0, 89.5)), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(session.colour_fill().map(|f| f.kind), Some(ColourKind::Linear));
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    for end in [true, false] {
        let g = session.gradient_gizmo().expect("the gizmo shows");
        let from = if end { egui::pos2(g.x1, g.y1) } else { egui::pos2(g.x0, g.y0) };
        assert!(from.x < 966.0 && from.x > 0.0 && from.y > 0.0, "the handle lies beside the card: {from:?}");
        let to = from + egui::vec2(-60.0, 40.0);
        feed(&ctx, drag_events(from, to), |ui| ui::editor(ui, &session, &mut state));
        assert_eq!(state.popover, Some(ui::Popover::Colour), "the popover stayed open");
        let g = session.gradient_gizmo().expect("the gizmo still shows");
        let now = if end { egui::pos2(g.x1, g.y1) } else { egui::pos2(g.x0, g.y0) };
        assert!((now - to).length() < 2.0, "the handle followed the drag to {to:?}: {now:?}");
    }
}

#[test]
fn with_the_path_tool_on_a_path_layer_the_colour_button_offers_its_gradients() {
    use tooncraft_core::editor::gradients::ColourKind;
    let ctx = context();
    let session = Session::new();
    // a hexagon's path layer selected, the path tool in hand
    session.add_shape(tooncraft_core::ShapePreset::Hexagon);
    session.tap_tool(tooncraft_core::editor::Tool::Path);
    let mut state = UiState::default();
    frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
    // the colour button opens the popover (its card from (966, 59.5), 400 wide) on the path's fill
    let button = state.colour_anchor;
    feed(&ctx, click_at(button), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, Some(Popover::Colour));
    frames(&ctx, (1440.0, 900.0), 1, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(session.colour_fill().map(|f| f.kind), Some(ColourKind::Solid));
    // Radial, the last of the three buttons at the top right: the gizmo shows on the canvas
    feed(&ctx, click_at(egui::pos2(1341.0, 89.5)), |ui| ui::editor(ui, &session, &mut state));
    let fill = session.colour_fill().unwrap();
    assert_eq!((fill.kind, fill.stops.len()), (ColourKind::Radial, 2));
    assert_eq!(state.popover, Some(Popover::Colour));
    assert_eq!(session.gradient_gizmo().map(|g| g.handles.len()), Some(2));
    // the gradient tool stands in meanwhile: no tool shown chosen, no path points
    frames(&ctx, (1440.0, 900.0), 1, |ui| ui::editor(ui, &session, &mut state));
    assert!(session.tool_state().resting && session.path_gizmo().is_none());
}

#[test]
fn the_colour_popover_dragged_by_its_top_floats_as_a_panel_and_the_canvas_round_it_draws() {
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
    // the colour button (its middle) opens the popover: its card from (966, 59.5), 400 wide
    let button = state.colour_anchor;
    feed(&ctx, click_at(button), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, Some(Popover::Colour));
    frames(&ctx, (1440.0, 900.0), 1, |ui| ui::editor(ui, &session, &mut state));
    // a drag from low on the card (its Classic square) moves the colour, not the card
    feed(&ctx, drag_events(egui::pos2(1166.0, 200.0), egui::pos2(1100.0, 260.0)), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    assert!(!session.colour_panel_floating());
    assert_eq!(state.popover, Some(Popover::Colour));
    // dragged by the grabber (200 across, 9 down) to (700, 300): it floats, 300 × 400, its corner
    // moved as far as the press
    feed(&ctx, drag_events(egui::pos2(1166.0, 68.5), egui::pos2(700.0, 300.0)), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    assert!(session.colour_panel_floating());
    assert_eq!(state.popover, None);
    let card = egui::Rect::from_min_size(egui::pos2(500.0, 291.0), egui::vec2(300.0, 400.0));
    assert_eq!(state.colour_panel, Some(card));
    // the picker stays open (the gradient gizmo and the recent colours count it so)
    let before = session.colour_state().recent.len();
    // a stroke on the canvas beside it draws, and the panel stays
    assert!(!session.tool_state().can_undo);
    feed(&ctx, drag_events(egui::pos2(200.0, 300.0), egui::pos2(320.0, 420.0)), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    assert!(session.tool_state().can_undo, "the canvas beside the panel took the stroke");
    assert!(session.colour_panel_floating());
    // a stroke across the panel's blank part (between the hue bar and the tabs) draws nothing
    let revision = session.revision();
    feed(&ctx, drag_events(egui::pos2(560.0, 631.0), egui::pos2(760.0, 640.0)), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    assert_eq!(session.revision(), revision, "nothing painted under the panel");
    // dragged again by its grabber (150 across): it moves, kept on the screen
    feed(&ctx, drag_events(egui::pos2(650.0, 300.0), egui::pos2(1600.0, 1000.0)), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    frames(&ctx, (1440.0, 900.0), 1, |ui| ui::editor(ui, &session, &mut state));
    let f = session.colour_panel_frame(1440.0, 900.0).unwrap();
    assert_eq!((f.left, f.top), (1440.0 - 310.0, 900.0 - 410.0));
    // the Values tab (the third of five tabs of 60): the switch shows Hue first, then Red
    let card = state.colour_panel.unwrap();
    feed(&ctx, click_at(card.left_bottom() + egui::vec2(150.0, -25.0)), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(session.colour_picker().tab, tooncraft_core::ColourTab::Values);
    let z = tooncraft_core::colours::colour_sizes_for(true);
    let rgb = card.min + egui::vec2(z.left + z.width * 0.75, z.selector_top + z.selector_height / 2.0);
    feed(&ctx, click_at(rgb), |ui| ui::editor(ui, &session, &mut state));
    assert!(session.colour_picker().values_rgb);
    assert_eq!(session.colour_values_shown()[0].label, "Red");
    // the colour button closes it (the colour joins the recent ones as the picker closes)
    feed(&ctx, click_at(button), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    assert!(!session.colour_panel_floating());
    assert_eq!((state.popover, state.colour_panel), (None, None));
    assert!(session.colour_state().recent.len() >= before);
    // opened again it is a popover; floated once more, its close button closes it
    feed(&ctx, click_at(button), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, Some(Popover::Colour));
    feed(&ctx, drag_events(egui::pos2(1166.0, 68.5), egui::pos2(700.0, 300.0)), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    let card = state.colour_panel.unwrap();
    feed(&ctx, click_at(card.min + egui::vec2(z.close_left + 10.0, z.close_top + 10.0)), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    assert!(!session.colour_panel_floating());
    assert_eq!((state.popover, state.colour_panel), (None, None));
}

#[test]
fn a_recent_gradient_is_drawn_and_a_tap_on_it_puts_it_back_on_the_path_layer() {
    use tooncraft_core::editor::gradients::ColourKind;
    let ctx = context();
    let session = Session::new();
    session.add_shape(tooncraft_core::ShapePreset::Hexagon);
    session.set_colour(0xE5_43_2B);
    assert!(session.set_colour_kind(ColourKind::Linear));
    // the picker closed on the gradient: a recent one, as its stops
    session.colour_picker_closed();
    assert_eq!(session.colour_state().recent_stops[0].len(), 2);
    assert!(session.set_colour_kind(ColourKind::Solid));
    let mut state = UiState::default();
    state.popover = Some(ui::Popover::Colour);
    state.popover_anchor = egui::pos2(1415.0, 75.0);
    frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
    // the first recent cell (the card from (966, 59.5); the strip 10 in, 464.5 down)
    feed(&ctx, click_at(egui::pos2(966.0 + 10.0 + 19.0, 59.5 + 464.5 + 18.0)), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    let fill = session.colour_fill().unwrap();
    assert_eq!((fill.kind, fill.stops.len()), (ColourKind::Linear, 2));
    assert_eq!(fill.stops[0].colour, 0xE5432B);
}

/// A press of the mouse at `a` dragged to `b` in steps, let go.
fn drag_events(a: egui::Pos2, b: egui::Pos2) -> Vec<egui::Event> {
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let mut out = vec![egui::Event::PointerMoved(a), button(a, true)];
    out.extend((1..=6).map(|k| egui::Event::PointerMoved(a + (b - a) * (k as f32 / 6.0))));
    out.extend([button(b, false), egui::Event::PointerMoved(b)]);
    out
}

/// A session holding a hexagon's path layer in the middle of the view, the selection tool in hand
/// (rectangles), and where a point `u` of the hexagon's 100 across and `v` down lies on the screen
/// (its box spans 6.7 to 93.3 across; points at its top, bottom and the four corners at its sides).
fn hexagon_for_selection(
    ctx: &egui::Context,
    state: &mut UiState,
) -> (std::sync::Arc<Session>, impl Fn(f32, f32) -> egui::Pos2 + use<>) {
    let session = Session::new();
    frames(ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, state));
    session.add_shape(tooncraft_core::ShapePreset::Hexagon);
    frames(ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, state));
    let g = session.transform_gizmo().unwrap();
    let (c0, c2) = (g.corners[0], g.corners[2]);
    let at = move |u: f32, v: f32| {
        let (w, h) = (c2.x - c0.x, c2.y - c0.y);
        egui::pos2(c0.x + (u - 6.699) / 86.603 * w, c0.y + v / 100.0 * h)
    };
    session.tap_tool(tooncraft_core::Tool::Selection);
    session.set_selection_mode(tooncraft_core::SelectionMode::Rectangle);
    (session, at)
}

/// The transform tool's box round what the selection holds of the hexagon, across (screen).
fn selected_span(ctx: &egui::Context, session: &std::sync::Arc<Session>, state: &mut UiState) -> (f32, f32) {
    session.tap_tool(tooncraft_core::Tool::Pointer);
    frames(ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, session, state));
    let g = session.transform_gizmo().unwrap();
    (g.corners[0].x, g.corners[2].x)
}

#[test]
fn a_rectangle_selection_drawn_by_mouse_events_holds_the_strip_under_it() {
    // one event a frame, the frames a tenth of a second apart on egui's clock (as a slow drag)
    let ctx = context();
    let mut state = UiState::default();
    let (session, at) = hexagon_for_selection(&ctx, &mut state);
    feed(&ctx, drag_events(at(20.0, -20.0), at(40.0, 120.0)), |ui| ui::editor(ui, &session, &mut state));
    assert!(session.has_selection());
    let (l, r) = selected_span(&ctx, &session, &mut state);
    assert!((l - at(20.0, 0.0).x).abs() < 0.5, "{l} {}", at(20.0, 0.0).x);
    assert!((r - at(40.0, 0.0).x).abs() < 0.5, "{r} {}", at(40.0, 0.0).x);
}

#[test]
fn a_fast_drag_whose_events_come_in_one_frame_keeps_each_ones_time() {
    // the whole drag handed over in one frame, its events 20 ms apart as the system gave them: each
    // is the core's at its own time (one time for all would keep only the first move, the
    // selection tool taking one point a 1/60 s)
    let ctx = context();
    let mut state = UiState::default();
    let (session, at) = hexagon_for_selection(&ctx, &mut state);
    let events = drag_events(at(20.0, -20.0), at(40.0, 120.0));
    let start = std::time::Instant::now();
    let step = std::time::Duration::from_millis(20);
    for (k, e) in events.iter().enumerate() {
        state.pointer_came(e, start + step * k as u32);
    }
    state.frame_begins(start + step * events.len() as u32);
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440.0, 900.0))),
        time: Some(tick()),
        events,
        ..Default::default()
    };
    ctx.run_ui(raw, |ui| ui::editor(ui, &session, &mut state)).textures_delta.clear();
    state.frame_ends();
    assert!(session.has_selection());
    let (l, r) = selected_span(&ctx, &session, &mut state);
    assert!((l - at(20.0, 0.0).x).abs() < 0.5, "{l} {}", at(20.0, 0.0).x);
    assert!((r - at(40.0, 0.0).x).abs() < 0.5, "{r} {}", at(40.0, 0.0).x);
}

/// `events` fed one a frame, the frames a fiftieth of a second apart (a quick tap).
fn feed_quick(ctx: &egui::Context, events: Vec<egui::Event>, mut run: impl FnMut(&mut egui::Ui)) {
    for e in events {
        let time = CLOCK.with(|c| {
            c.set(c.get() + 0.02);
            c.get()
        });
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440.0, 900.0))),
            time: Some(time),
            events: vec![e],
            ..Default::default()
        };
        ctx.run_ui(raw, |ui| run(ui)).textures_delta.clear();
    }
}

#[test]
fn the_timeline_header_held_and_dragged_sets_the_timelines_height_and_its_menu_sets_it_back() {
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    session.set_timeline_expanded(true);
    for _ in 0..7 {
        session.add_layer();
    }
    frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
    let height = |s: &Session| {
        let tl = s.timeline();
        tooncraft_core::chrome::timeline_height_dragged(
            tl.rows.len() as u32 + 1,
            0,
            false,
            true,
            tl.dragged_height,
            900.0,
        )
    };
    // nine rows past the 200 the rows' area shows
    assert_eq!(height(&session), 324.0);
    let top = 900.0 - 324.0;
    // held a moment and dragged 100 up: on the play button (the header's middle) the timeline
    // stays (a button's press is the button's); beside the buttons (right of next) its top edge
    // follows
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let held_drag = |x: f32| {
        let (from, up) = (egui::pos2(x, top + 25.0), egui::pos2(x, top - 75.0));
        vec![
            egui::Event::PointerMoved(from),
            button(from, true),
            egui::Event::PointerMoved(from),
            egui::Event::PointerMoved(from),
            egui::Event::PointerMoved(egui::pos2(x, top - 25.0)),
            egui::Event::PointerMoved(up),
            button(up, false),
            egui::Event::PointerMoved(up),
        ]
    };
    feed(&ctx, held_drag(720.0), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(session.timeline().dragged_height, None);
    feed(&ctx, held_drag(110.0), |ui| ui::editor(ui, &session, &mut state));
    assert!(!session.timeline().playing);
    assert_eq!(session.timeline().dragged_height, Some(424.0));
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(height(&session), 424.0);
    // a quick tap beside the buttons (right of next): the header's menu, its one item puts the
    // height back
    let top = 900.0 - 424.0;
    let free = egui::pos2(110.0, top + 25.0);
    feed_quick(&ctx, click_at(free), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, Some(Popover::TimelineHeight));
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    // the card above the tap (14 under it), its one 38-high row 7.5 into it
    let row = egui::pos2(160.0, top + 25.0 - 14.0 - 53.0 + 7.5 + 19.0);
    feed(&ctx, click_at(row), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!((session.timeline().dragged_height, state.popover), (None, None));
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(height(&session), 324.0);
    // without a dragged height a tap there opens nothing; a play tap still plays
    let top = 900.0 - 324.0;
    let free = egui::pos2(110.0, top + 25.0);
    feed_quick(&ctx, click_at(free), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, None);
    let play = egui::pos2(720.0, top + 25.0);
    feed_quick(&ctx, click_at(play), |ui| ui::editor(ui, &session, &mut state));
    assert!(session.timeline().playing);
}

#[test]
fn a_filled_shape_cut_along_a_selection_strip_moves_its_middle_into_a_copy_above() {
    use tooncraft_core::Tool;
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
    // a hexagon's path layer in the middle of the view (its points at its top, bottom and the four
    // corners at its sides)
    session.add_shape(tooncraft_core::ShapePreset::Hexagon);
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    let g = session.transform_gizmo().unwrap();
    let (c0, c2) = (g.corners[0], g.corners[2]);
    // the hexagon's box spans 6.7 to 93.3 of its 100 across: a point at `u` of the 100 and `v` down
    let at = |u: f32, v: f32| {
        let (w, h) = (c2.x - c0.x, c2.y - c0.y);
        egui::pos2(c0.x + (u - 6.699) / 86.603 * w, c0.y + v / 100.0 * h)
    };
    // a strip from 20 to 40 across, taller than the shape: no point inside it (drawn by the
    // selection tool with the mouse as the system hands it over)
    session.tap_tool(Tool::Selection);
    session.set_selection_mode(tooncraft_core::SelectionMode::Rectangle);
    let mouse = |phase, p: egui::Pos2, time: f64| tooncraft_core::PointerEvent {
        id: 0,
        phase,
        kind: tooncraft_core::PointerKind::Mouse,
        x: p.x,
        y: p.y,
        pressure: 1.0,
        radius: 0.0,
        tilt: 0.0,
        orientation: 0.0,
        time,
    };
    let (a, b) = (at(20.0, -20.0), at(40.0, 120.0));
    session.pointer(mouse(tooncraft_core::Phase::Down, a, 1.0));
    for k in 1..=6 {
        session.pointer(mouse(tooncraft_core::Phase::Move, a + (b - a) * (k as f32 / 6.0), 1.0 + 0.05 * f64::from(k)));
    }
    session.pointer(mouse(tooncraft_core::Phase::Up, b, 1.4));
    assert!(session.has_selection());
    session.tap_tool(Tool::Pointer);
    let layers = session.drawing_layers().len();
    // the box hugs the strip's part of the shape: 20 to 40 across
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    let g = session.transform_gizmo().unwrap();
    assert!((g.corners[0].x - at(20.0, 0.0).x).abs() < 0.5, "{:?} {:?}", g.corners[0], at(20.0, 0.0));
    assert!((g.corners[2].x - at(40.0, 0.0).x).abs() < 0.5);
    // dragged down by the mouse: a copy right above holds the moved strip, one undo step
    feed(&ctx, drag_events(at(30.0, 50.0), at(30.0, 50.0) + egui::vec2(0.0, 60.0)), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    let after = session.drawing_layers();
    assert_eq!(after.len(), layers + 1);
    assert_eq!(after[0].name, after[1].name);
    // Warp is picked with no question and shows its sixteen points on the moved strip
    assert!(session.set_scaling_mode(tooncraft_core::ScalingMode::Warp));
    assert!(session.scaling_prompt().is_none());
    assert_eq!(session.transform_gizmo().map(|g| g.warp_points.len()), Some(16));
    assert!(session.set_scaling_mode(tooncraft_core::ScalingMode::Uniform));
    assert!(session.undo());
    assert_eq!(session.drawing_layers().len(), layers);
}

#[test]
fn a_damaged_cell_opens_its_popover_whose_restore_opens_the_newest_backup() {
    let dir = std::env::temp_dir().join(format!("tooncraft-damaged-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let projects = dir.join("projects");
    std::fs::create_dir_all(&projects).unwrap();
    std::fs::write(projects.join(".library"), br#"{"v": 1, "demoHidden": true}"#).unwrap();
    let library = ProjectLibrary::new(projects.to_string_lossy().into_owned());
    let config = tooncraft_core::library::ProjectConfig {
        name: "Walk".into(),
        width: 32,
        height: 16,
        fps: 12,
        keyframing: false,
    };
    let file = std::path::PathBuf::from(library.create(config).unwrap());
    let good = std::fs::read(&file).unwrap();
    // the project's UUID: its archive's top folder, named by its first entry
    let len = usize::from(u16::from_le_bytes([good[26], good[27]]));
    let name = std::str::from_utf8(&good[30..30 + len]).unwrap();
    let uuid = name.split('/').next().unwrap().to_owned();
    let backups = dir.join("Backup").join(format!("Walk ({uuid})"));
    std::fs::create_dir_all(&backups).unwrap();
    std::fs::write(backups.join("Backup 1.tsproj"), &good).unwrap();
    std::fs::write(&file, &good[..300]).unwrap();
    let ctx = context();
    let mut st = crate::projects::ProjectsUi::default();
    let screen = (1440.0, 900.0);
    let mut opened = None;
    let mut show = |ctx: &egui::Context, st: &mut crate::projects::ProjectsUi, events: Vec<egui::Event>| {
        feed_at(ctx, screen, events, |ui| {
            if let Some(path) = crate::projects::show(ui, &library, st) {
                opened = Some(path);
            }
        });
    };
    show(&ctx, &mut st, vec![egui::Event::PointerGone]);
    // the first cell's picture: its card in the screen's middle
    let g = tooncraft_core::projects::grid_layout(screen.0);
    let picture = tooncraft_core::alert::Bounds {
        x: tooncraft_core::projects::INSET,
        y: tooncraft_core::projects::GRID_TOP,
        width: g.cell_width,
        height: g.thumb_height,
    };
    show(&ctx, &mut st, click_at(egui::pos2(picture.x + picture.width / 2.0, picture.y + picture.height / 2.0)));
    assert_eq!(st.popover, Some(crate::projects::Pop::Damaged));
    let place = tooncraft_core::library::damaged_popover_place(screen.0, screen.1);
    assert_eq!(place.card.x + place.card.width / 2.0, screen.0 / 2.0);
    let restore = egui::pos2(
        place.card.x + place.card.width / 2.0,
        place.card.y + tooncraft_core::projects::HELP_HEADER + 1.0 + tooncraft_core::projects::HELP_ROW / 2.0,
    );
    show(&ctx, &mut st, click_at(restore));
    assert_eq!(opened.as_deref().map(std::path::PathBuf::from), Some(file.clone()));
    assert_eq!(std::fs::read(&file).unwrap(), good);
    assert_eq!(st.popover, None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_tap_on_the_papers_row_selects_it_and_its_cards_change_the_paper() {
    use tooncraft_core::chrome::{self, cards as k};
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    session.set_timeline_expanded(true);
    state.properties_open = true;
    state.labels = false;
    let screen = (1440.0, 900.0);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let tl = session.timeline();
    let h = chrome::timeline_height_dragged(tl.rows.len() as u32 + 1, 0, false, true, None, screen.1);
    let rows_top = screen.1 - h + chrome::TIMELINE_HEADER + chrome::markers::ruler_height(false);
    // the paper's header (under the rows), away from its eye
    let paper = egui::pos2(60.0, rows_top + tl.rows.len() as f32 * chrome::TIMELINE_ROW + 25.0);
    feed(&ctx, click_at(paper), |ui| ui::editor(ui, &session, &mut state));
    assert!(session.paper_selected() && session.timeline().paper_selected);
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    // the Properties panel: no tabs, the Effects card, the Color card, then the switches' card
    // (each untitled: 8 above its rows, 4 under)
    let panel =
        crate::layers::panel_rect(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(screen.0, screen.1)), h, 0.0);
    let (left, w) = (panel.left() + 7.0, chrome::PANEL_WIDTH - 14.0);
    let effects = k::first_card_top_untabbed(panel.top() + 50.0);
    let first = k::next_card_top(effects + k::effects_card_height(0));
    let second = k::next_card_top(first + 8.0 + k::CARD_ROW + 4.0);
    let switch = egui::pos2(left + w - k::ROW_PAD - k::SWITCH_WIDTH / 2.0, second + 8.0 + k::ROW_MIDDLE);
    feed(&ctx, click_at(switch), |ui| ui::editor(ui, &session, &mut state));
    let on = |s: &Session| {
        s.paper_cards().get(1).map(|c| {
            c.rows
                .iter()
                .map(|r| matches!(r.kind, tooncraft_core::editor::EffectRowKind::Toggle { on: true }))
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(on(&session), Some(vec![true, false]));
    // the Color well opens the colour picker on the paper's colour
    let well = egui::pos2(left + w - k::ROW_PAD - 15.0, first + 8.0 + k::ROW_MIDDLE);
    feed(&ctx, click_at(well), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, Some(Popover::Colour));
    // the picker closed, the Effects card's "+" opens the Add Effect page
    state.popover = None;
    session.colour_picker_closed();
    let plus = egui::pos2(left + w - k::CARD_ADD_RIGHT, effects + k::CARD_HEADER / 2.0);
    feed(&ctx, click_at(plus), |ui| ui::editor(ui, &session, &mut state));
    assert!(state.effects_page);
    state.effects_page = false;
    // a second tap on the paper's header: its row menu
    feed(&ctx, click_at(paper), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, Some(Popover::RowMenu));
    assert_eq!(state.menu_row, session.timeline().paper_index as usize);
    state.popover = None;
    // a row's header selects that row again
    let row = egui::pos2(60.0, rows_top + 25.0);
    feed(&ctx, click_at(row), |ui| ui::editor(ui, &session, &mut state));
    assert!(!session.paper_selected());
}

#[test]
fn a_pen_hovering_over_the_canvas_shows_the_brush_outline_until_it_touches_or_goes() {
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    session.tap_tool(tooncraft_core::Tool::Brush);
    session.settings_toggle(tooncraft_core::SettingsControl::Pref { pref: tooncraft_core::Pref::HoverPreview }, true);
    frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
    let at = egui::pos2(720.0, 450.0);
    // the system's hovering pen: a touch moving that never started, no pressure
    let hover = |pos: egui::Pos2| egui::Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(9),
        phase: egui::TouchPhase::Move,
        pos,
        force: None,
    };
    feed(&ctx, vec![hover(at)], |ui| ui::editor(ui, &session, &mut state));
    let c = session.brush_cursor().expect("an outline while the pen hovers");
    assert!((c.x - 720.0).abs() < 1.0 && (c.y - 450.0).abs() < 1.0, "{} {}", c.x, c.y);
    assert_eq!(c.opacity, 1.0, "no height from the system: full");
    // the pointer gone from the window: the hover ends
    feed(&ctx, vec![egui::Event::PointerGone], |ui| ui::editor(ui, &session, &mut state));
    assert!(session.brush_cursor().is_none());
    // hovering again, then not heard of for over a second
    feed(&ctx, vec![hover(at)], |ui| ui::editor(ui, &session, &mut state));
    assert!(session.brush_cursor().is_some());
    frames(&ctx, (1440.0, 900.0), 12, |ui| ui::editor(ui, &session, &mut state));
    assert!(session.brush_cursor().is_none());
    // the pen touching ends it too; a mouse moving is no pen
    feed(&ctx, vec![hover(at)], |ui| ui::editor(ui, &session, &mut state));
    let touch = |phase| egui::Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(9),
        phase,
        pos: at,
        force: Some(0.5),
    };
    feed(&ctx, vec![touch(egui::TouchPhase::Start)], |ui| ui::editor(ui, &session, &mut state));
    feed(&ctx, vec![touch(egui::TouchPhase::End)], |ui| ui::editor(ui, &session, &mut state));
    assert!(session.brush_cursor().is_none());
    feed(&ctx, vec![egui::Event::PointerMoved(at)], |ui| ui::editor(ui, &session, &mut state));
    assert!(session.brush_cursor().is_none());
}

/// A tablet's pen moving the mouse pointer (a Mac's, #121; WinTab's) hovers as one the system gives
/// as a pen does: the brush outline follows it, until it touches or leaves its tablet.
#[test]
fn a_tablets_pen_moving_the_mouse_shows_the_brush_outline_until_it_touches_or_leaves() {
    use crate::pen::mac::{Event, MacPen, Middle, Said, apply};
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    session.tap_tool(tooncraft_core::Tool::Brush);
    session.settings_toggle(tooncraft_core::SettingsControl::Pref { pref: tooncraft_core::Pref::HoverPreview }, true);
    frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
    let mut pen = MacPen::NEW;
    let mut says = |at: f64, said: Said| apply(pen.event(Event { at, middle: Middle::Other, said }, || false), None);
    let point = |pressure| Said::Point { pressure, tilt: (0.0, 0.0), side: false };
    let moved = |x: f32| egui::Event::PointerMoved(egui::pos2(x, 450.0));
    says(1.0, point(0.0));
    feed(&ctx, vec![moved(720.0)], |ui| ui::editor(ui, &session, &mut state));
    let c = session.brush_cursor().expect("an outline while the pen hovers");
    assert!((c.x - 720.0).abs() < 1.0 && (c.y - 450.0).abs() < 1.0, "{} {}", c.x, c.y);
    // it leaves its tablet: gone at the next frame, though nothing moved
    says(1.1, Said::Left);
    frames(&ctx, (1440.0, 900.0), 1, |ui| ui::editor(ui, &session, &mut state));
    assert!(session.brush_cursor().is_none());
    // touching ends the hover, and lifted without moving it shows none
    says(2.0, point(0.0));
    feed(&ctx, vec![moved(730.0)], |ui| ui::editor(ui, &session, &mut state));
    assert!(session.brush_cursor().is_some());
    let button = |pressed| egui::Event::PointerButton {
        pos: egui::pos2(730.0, 450.0),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    says(2.1, point(0.5));
    feed(&ctx, vec![button(true)], |ui| ui::editor(ui, &session, &mut state));
    says(2.2, point(0.0));
    feed(&ctx, vec![button(false)], |ui| ui::editor(ui, &session, &mut state));
    assert!(session.brush_cursor().is_none());
    // the mouse moving is no pen
    says(3.0, Said::Nothing);
    feed(&ctx, vec![moved(740.0)], |ui| ui::editor(ui, &session, &mut state));
    assert!(session.brush_cursor().is_none());
}

/// The brush editor's scratch pad takes a pen's pressure (every stroke on it pressed fully): a light
/// stroke lays less than a mouse's, a tablet's pen moving the mouse (a Mac's, #121) as well as one
/// the system gives as a touch.
#[test]
fn the_brush_editors_scratch_pad_takes_a_pens_pressure() {
    use crate::pen::mac::{Moves, apply};
    let y = 500.0;
    let ink = |pen: Option<f32>, touch: Option<f32>| {
        let ctx = context();
        let session = Session::new();
        let mut state = UiState::default();
        assert!(session.open_brush_editor());
        frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
        apply(Moves::Mouse, None);
        if let Some(pressure) = pen {
            let pen = crate::pen::MousePen { pressure, eraser: false };
            apply(Moves::Pen { pen, lean: None, flags: 0 }, None);
        }
        let button = |x: f32, pressed| egui::Event::PointerButton {
            pos: egui::pos2(x, y),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut events = vec![egui::Event::PointerMoved(egui::pos2(900.0, y)), button(900.0, true)];
        events.extend((1..20).map(|k| egui::Event::PointerMoved(egui::pos2(900.0 + 15.0 * k as f32, y))));
        events.push(button(1185.0, false));
        for e in events {
            // a touch's events come before the pointer's egui makes of them, in the same frame
            let touched = touch.map(|force| egui::Event::Touch {
                device_id: egui::TouchDeviceId(1),
                id: egui::TouchId(9),
                phase: egui::TouchPhase::Move,
                pos: egui::pos2(900.0, y),
                force: Some(force),
            });
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440.0, 900.0))),
                time: Some(tick()),
                events: touched.into_iter().chain([e]).collect(),
                ..Default::default()
            };
            ctx.run_ui(raw, |ui| ui::editor(ui, &session, &mut state)).textures_delta.clear();
        }
        apply(Moves::Mouse, None);
        let picture = session.scratch_picture().expect("the pad's picture");
        picture.pixels.as_chunks::<4>().0.iter().map(|p| u64::from(p[3])).sum::<u64>()
    };
    let mouse = ink(None, None);
    assert!(mouse > 0, "the mouse drew");
    for (name, light, full) in [
        ("moving the mouse", ink(Some(0.2), None), ink(Some(1.0), None)),
        ("as a touch", ink(None, Some(0.2)), ink(None, Some(1.0))),
    ] {
        assert_eq!(full, mouse, "{name}: pressing fully");
        assert!(light > 0 && light * 10 < mouse * 8, "{name}: {light} of {mouse}");
    }
}

#[test]
fn remove_partial_vector_overlaps_asks_then_works_under_its_sheet_and_tells_when_done() {
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    state.settings.open(tooncraft_core::SettingsTab::Info, false);
    state.popover = Some(Popover::Settings);
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    let button =
        tooncraft_core::SettingsControl::Button { button: tooncraft_core::SettingsButton::RemoveVectorOverlaps };
    let outcome = session.settings_button(button);
    frames(&ctx, (1440.0, 900.0), 1, |ui| state.settings.outcome(ui, outcome.clone()));
    assert_eq!(state.settings.showing(), (true, false, None));
    // the alert's right button (Yes), found down the right half of its card
    for y in (300..700).step_by(6) {
        feed(&ctx, click_at(egui::pos2(794.0, y as f32)), |ui| ui::editor(ui, &session, &mut state));
        if !state.settings.showing().0 {
            break;
        }
    }
    assert!(!state.settings.showing().0, "Yes was found");
    // the sheet shows, the work runs once it has, and the notice says it is done
    frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.settings.showing().2.as_deref(), Some("Removed Partial Vector Overlaps"));
}

/// A key pressed with `modifiers` and let go (a key never let go would make its next press a
/// repeat).
fn key_tap(key: egui::Key, modifiers: egui::Modifiers) -> Vec<egui::Event> {
    let e = |pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
    vec![e(true), e(false)]
}

#[test]
fn the_panel_keys_escape_and_delete_act_and_recorded_keys_another_shortcut_has_are_refused() {
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    let alt = egui::Modifiers::ALT;
    let none = egui::Modifiers::NONE;
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    // the Layers panel, Properties and the colour picker by their keys; Escape closes the popover
    feed(&ctx, [key_tap(egui::Key::D, alt), key_tap(egui::Key::P, alt)].concat(), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    assert!(state.layers_open && state.properties_open);
    feed(&ctx, key_tap(egui::Key::C, alt), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, Some(Popover::Colour));
    feed(&ctx, key_tap(egui::Key::Escape, none), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, None);
    feed(&ctx, key_tap(egui::Key::D, alt), |ui| ui::editor(ui, &session, &mut state));
    assert!(!state.layers_open);
    // the timeline's key folds or unfolds it
    let open = session.timeline().expanded;
    feed(&ctx, key_tap(egui::Key::T, alt), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(session.timeline().expanded, !open);
    // the delete key does what the trash does: the drawing's only layer, empty, leaves nothing to
    // take (the trash hidden), and the drawing stays
    let cells = |s: &Session| -> Vec<Vec<u64>> {
        s.timeline().rows.iter().map(|r| r.cells.iter().map(|c| c.id).collect()).collect()
    };
    let before = cells(&session);
    assert!(before.iter().any(|r| !r.is_empty()), "a drawing on the timeline");
    assert!(!session.trash_shown(None));
    feed(&ctx, key_tap(egui::Key::Backspace, none), |ui| ui::editor(ui, &session, &mut state));
    assert!(!session.trash_shown(None));
    assert_eq!(cells(&session), before, "the drawing kept");
    // over Settings, keys another shortcut has are refused with an alert
    state.settings.open(tooncraft_core::SettingsTab::Keyboard, false);
    state.popover = Some(Popover::Settings);
    session.settings_record_keys(tooncraft_core::Shortcut::AddAnimationLayer);
    feed(&ctx, key_tap(egui::Key::Z, egui::Modifiers::COMMAND), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.settings.alert_title(), Some("Duplicate Shortcut"));
    assert_eq!(session.settings_recording(), None);
}

#[test]
fn a_scene_swiped_left_in_the_scenes_popover_is_renamed_in_place_or_deleted() {
    let ctx = context();
    let session = Session::new();
    session.add_scene();
    let mut state = UiState::default();
    state.popover = Some(Popover::Scenes);
    // the card centred on the screen: 320 wide from x 560, its list of two 50 tall rows from y 431
    state.popover_anchor = egui::pos2(720.0, 800.0);
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let swipe_first = || {
        let (from, to) = (egui::pos2(840.0, 453.0), egui::pos2(660.0, 453.0));
        vec![
            egui::Event::PointerMoved(from),
            button(from, true),
            egui::Event::PointerMoved(egui::pos2(800.0, 453.0)),
            egui::Event::PointerMoved(egui::pos2(740.0, 453.0)),
            egui::Event::PointerMoved(to),
            button(to, false),
        ]
    };
    feed(&ctx, swipe_first(), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
    let out = session.swipe_views(ctx.input(|i| i.time)).into_iter().next();
    let titles = out.map(|v| v.buttons.into_iter().map(|b| b.title).collect::<Vec<_>>());
    assert_eq!(titles, Some(vec!["Rename".to_owned(), "Duplicate".to_owned(), "Delete".to_owned()]));
    // Rename: the scene's name edited in place
    feed(&ctx, click_at(egui::pos2(705.0, 453.0)), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.renaming_scene, Some((0, "Scene 1".to_owned())));
    state.renaming_scene = None;
    // Delete: the scene goes
    frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
    feed(&ctx, swipe_first(), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
    feed(&ctx, click_at(egui::pos2(875.0, 453.0)), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(session.scenes().names, vec!["Scene 2".to_owned()]);
}

#[test]
fn the_librarys_export_button_opens_the_export_page_on_the_clip_checked() {
    use tooncraft_core::projects as pj;
    let ctx = context();
    let session = Session::with_canvas(200, 100, 24);
    // a clip of 80 × 60 made (and opened, as the form does), then the scene again
    let config =
        tooncraft_core::ProjectConfig { name: "Rock".into(), width: 80, height: 60, fps: 12, keyframing: false };
    assert!(session.create_animation_clip(config));
    assert!(session.leave_symbol());
    let mut state = UiState::default();
    state.clip_library.open(&session);
    state.popover = Some(Popover::Library);
    let id = session.clip_library().items[0].id;
    session.library_long_press(id);
    // where the select bar's Export sits, laid out as the bar lays it
    let mut widths = Vec::new();
    let view = session.clip_library();
    let shown: Vec<_> = view.actions.iter().filter(|a| a.shown).collect();
    frames(&ctx, (1440.0, 900.0), 3, |ui| {
        widths = shown
            .iter()
            .map(|a| {
                let label = tooncraft_core::clip_action_label(a.action);
                let font = egui::FontId::proportional(pj::SELECT_TEXT_SIZE);
                ui.painter().layout_no_wrap(label, font, egui::Color32::WHITE).size().x
            })
            .collect();
        ui::editor(ui, &session, &mut state);
    });
    let i = shown.iter().position(|a| a.action == tooncraft_core::ClipAction::Export).unwrap();
    assert!(shown[i].enabled);
    let x = pj::select_bar_layout(1440.0, widths.clone())[i] + widths[i] / 2.0;
    feed(&ctx, click_at(egui::pos2(x, 900.0 - pj::SELECT_BAR / 2.0)), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    // the Library gone, the Export page on the clip: its name and size
    assert!(state.popover.is_none() && state.export.open);
    let page = session.export_page(false);
    let rows: Vec<_> = page.cards.iter().flat_map(|c| &c.rows).collect();
    let name = rows.iter().find_map(|r| match &r.kind {
        tooncraft_core::ExportRowKind::Name { text } => Some(text.clone()),
        _ => None,
    });
    assert_eq!(name.as_deref(), Some("Rock"));
    assert_eq!(session.export_aspect(), 80.0 / 60.0);
}

#[test]
fn on_a_short_window_the_quick_guides_card_stays_on_it_and_its_buttons_take_clicks() {
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    session.show_quick_guide(tooncraft_core::QuickGuide::Editor);
    // a phone's landscape height, and the window's least size
    for screen in [(800.0, 360.0), (640.0, 480.0)] {
        frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
        let v = session.quick_guide(screen.0, screen.1).expect("the editor's guide");
        let margin = tooncraft_core::quick_guides::CARD_MARGIN;
        assert!(v.card.y >= margin - 0.01 && v.card.y + v.card.height <= screen.1 - margin + 0.01, "{screen:?}");
        assert!(v.card.x >= margin - 0.01 && v.card.x + v.card.width <= screen.0 - margin + 0.01, "{screen:?}");
        let middle = |b: &tooncraft_core::alert::Bounds| egui::pos2(b.x + b.width / 2.0, b.y + b.height / 2.0);
        // Next: the second page; the first dot: back to the first
        feed_at(&ctx, screen, click_at(middle(&v.next)), |ui| ui::editor(ui, &session, &mut state));
        assert_eq!(session.quick_guide(screen.0, screen.1).map(|v| v.page), Some(1), "{screen:?}");
        let dot = v.dots.first().expect("its dots");
        feed_at(&ctx, screen, click_at(middle(dot)), |ui| ui::editor(ui, &session, &mut state));
        assert_eq!(session.quick_guide(screen.0, screen.1).map(|v| v.page), Some(0), "{screen:?}");
    }
    // Skip: the card goes
    let screen = (800.0, 360.0);
    let skip = session.quick_guide(screen.0, screen.1).and_then(|v| v.skip).expect("its Skip");
    let at = egui::pos2(skip.x + skip.width / 2.0, skip.y + skip.height / 2.0);
    feed_at(&ctx, screen, click_at(at), |ui| ui::editor(ui, &session, &mut state));
    assert!(session.quick_guide(screen.0, screen.1).is_none());
}

#[test]
fn with_all_layers_each_rows_labels_sit_under_it_and_a_tap_in_another_block_selects_that_row() {
    use tooncraft_core::chrome::{self, KEY_ROW, TIMELINE_ROW};
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    state.labels = false;
    session.set_timeline_expanded(true);
    // a second row over the first, every row's properties shown in keyframe mode
    session.add_layer();
    let pref = tooncraft_core::SettingsControl::Pref { pref: tooncraft_core::Pref::KeyframesFor };
    session.settings_segment(pref, 1);
    session.set_keyframe_mode(true);
    let screen = (1440.0, 900.0);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let tl = session.timeline();
    assert!(tl.rows[0].selected && !tl.rows[1].selected);
    assert_eq!((tl.rows[0].key_lines, tl.rows[1].key_lines, tl.paper_key_lines), (4, 4, 1));
    // the rows scrolled so the lower row is at the area's top: its block's first label under it
    let lower_top = TIMELINE_ROW + tl.rows[0].key_lines as f32 * KEY_ROW;
    state.timeline_vscroll = lower_top;
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    let lines: u32 = tl.rows.iter().map(|r| r.key_lines).sum::<u32>() + tl.paper_key_lines;
    let h = chrome::timeline_height_dragged(tl.rows.len() as u32 + 1, lines, false, true, None, screen.1);
    let rows_top = screen.1 - h + chrome::TIMELINE_HEADER + chrome::markers::ruler_height(false);
    let keys = session.key_rows();
    let position = keys.iter().position(|r| r.block == tl.rows[1].index && r.label == "Position").unwrap();
    assert_eq!(keys[position].line, 0);
    let label = egui::pos2(100.0, rows_top + TIMELINE_ROW + KEY_ROW / 2.0);
    feed_at(&ctx, screen, click_at(label), |ui| ui::editor(ui, &session, &mut state));
    // that row selected, and its Position alone among the property rows
    let tl = session.timeline();
    assert!(tl.rows[1].selected && !tl.rows[0].selected);
    let keys = session.key_rows();
    let selected: Vec<usize> = keys.iter().enumerate().filter(|(_, r)| r.selected).map(|(i, _)| i).collect();
    let position = keys.iter().position(|r| r.block == tl.rows[1].index && r.label == "Position").unwrap();
    assert_eq!(selected, [position]);
}

#[test]
fn a_click_beside_the_quick_guides_card_closes_it_on_its_last_page_only() {
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    session.show_quick_guide(tooncraft_core::QuickGuide::Effects);
    let screen = (1440.0, 900.0);
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    // beside the card on its first page: it stays, on its page
    let beside = egui::pos2(60.0, 450.0);
    feed_at(&ctx, screen, click_at(beside), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(session.quick_guide(screen.0, screen.1).map(|v| v.page), Some(0));
    // on its last page a click on the card itself leaves it; beside it, it goes
    session.quick_guide_next();
    frames(&ctx, screen, 1, |ui| ui::editor(ui, &session, &mut state));
    let v = session.quick_guide(screen.0, screen.1).expect("its last page");
    let on_card = egui::pos2(v.picture.x + v.picture.width / 2.0, v.picture.y + v.picture.height / 2.0);
    feed_at(&ctx, screen, click_at(on_card), |ui| ui::editor(ui, &session, &mut state));
    assert!(session.quick_guide(screen.0, screen.1).is_some());
    feed_at(&ctx, screen, click_at(beside), |ui| ui::editor(ui, &session, &mut state));
    assert!(session.quick_guide(screen.0, screen.1).is_none());
    assert!(!session.tool_state().can_undo, "nothing painted under the card");
}

#[test]
fn the_interface_is_drawn_at_the_cores_size_and_only_its_own_keys_change_it() {
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    let window = (1920.0, 1080.0);
    let monitor = (2560.0, 1440.0);
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    // a 1920 × 1080 window on a 2560 × 1440 monitor at 100 %: Automatic draws the interface at
    // 1.3 (the monitor's, whatever the window); filling a 1920 × 1080 monitor, as measured
    let s = ui::follow_interface_size(&ctx, &session, window, window, 1.0);
    assert!(near(s.factor, 1.0) && s.automatic);
    let s = ui::follow_interface_size(&ctx, &session, (1000.0, 700.0), monitor, 1.0);
    assert!(near(s.factor, 1.3) && s.automatic);
    let s = ui::follow_interface_size(&ctx, &session, window, monitor, 1.0);
    assert!(near(s.factor, 1.3) && s.automatic);
    let screen = (s.width, s.height);
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert!(near(ctx.pixels_per_point(), 1.3));
    // the screen in points (egui keeps it to whole pixels)
    let width = |ctx: &egui::Context| ctx.content_rect().width() * ctx.pixels_per_point();
    assert!((width(&ctx) - 1920.0).abs() < 1.5, "{}", width(&ctx));
    // ctrl and = zoom the canvas, not the interface (egui's own zoom keys are off)
    let before = session.view_map();
    feed_at(&ctx, screen, key_tap(egui::Key::Equals, egui::Modifiers::COMMAND), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    assert_ne!(session.view_map(), before);
    assert!(near(ctx.zoom_factor(), 1.3));
    assert_eq!(session.interface_size_index(), 0);
    // ctrl, shift and = (a plus): one size up from 130 %, 150 %
    let up = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
    feed_at(&ctx, screen, key_tap(egui::Key::Plus, up), |ui| ui::editor(ui, &session, &mut state));
    let s = ui::follow_interface_size(&ctx, &session, window, monitor, 1.0);
    assert!(near(s.factor, 1.5) && !s.automatic);
    let screen = (s.width, s.height);
    frames(&ctx, screen, 1, |ui| ui::editor(ui, &session, &mut state));
    assert!(near(ctx.pixels_per_point(), 1.5) && (width(&ctx) - 1920.0).abs() < 1.5, "{}", width(&ctx));
    // over the monitor's own 150 %: on top of it
    let s = ui::follow_interface_size(&ctx, &session, (2880.0, 1620.0), (3840.0, 2160.0), 1.5);
    assert!(near(s.factor, 1.5) && near(s.density, 2.25));
    // ctrl, shift and 0: Automatic again
    feed_at(&ctx, screen, key_tap(egui::Key::Num0, up), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(session.interface_size_index(), 0);
    // on the projects screen ctrl and - size the interface too (no canvas to zoom there)
    let s = ui::follow_interface_size(&ctx, &session, window, monitor, 1.0);
    feed_at(&ctx, (s.width, s.height), key_tap(egui::Key::Minus, egui::Modifiers::COMMAND), |ui| {
        ui::projects_keys(ui, &session)
    });
    assert!(near(ui::follow_interface_size(&ctx, &session, window, monitor, 1.0).factor, 1.25));
}

#[test]
fn every_popover_lays_itself_out_at_each_interface_size_without_panicking() {
    let ctx = context();
    for size in [1u32, 5, 8] {
        for window in [(640.0, 480.0), (1440.0, 900.0), (2560.0, 1440.0)] {
            let session = Session::new();
            session.settings_choose(
                tooncraft_core::SettingsControl::Pref { pref: tooncraft_core::Pref::InterfaceSize },
                size,
            );
            let s = ui::follow_interface_size(&ctx, &session, window, window, 1.0);
            assert!(s.width >= 640.0 - 1e-3 && s.height >= 480.0 - 1e-3, "{size} {window:?}");
            for pop in POPOVERS {
                let mut state = UiState::default();
                state.popover = Some(pop);
                frames(&ctx, (s.width, s.height), 2, |ui| ui::editor(ui, &session, &mut state));
            }
        }
    }
    ctx.options_mut(|o| o.zoom_factor = 1.0);
}

/// The text one frame on a `w` × `h` screen draws, with where each piece sits.
fn texts_drawn(
    ctx: &egui::Context,
    (w, h): (f32, f32),
    mut run: impl FnMut(&mut egui::Ui),
) -> Vec<(String, egui::Rect)> {
    fn walk(shape: &egui::Shape, found: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Text(t) => found.push((t.galley.text().to_owned(), t.visual_bounding_rect())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, found)),
            _ => {}
        }
    }
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))),
        time: Some(tick()),
        ..Default::default()
    };
    let out = ctx.run_ui(raw, |ui| run(ui));
    let mut found = Vec::new();
    for c in &out.shapes {
        walk(&c.shape, &mut found);
    }
    found
}

#[test]
fn the_rulers_numbers_never_run_into_each_other_however_narrow_the_frames() {
    use tooncraft_core::chrome;
    let ctx = context();
    let session = Session::new();
    session.set_timeline_expanded(true);
    let mut state = UiState::default();
    let screen = (1440.0, 900.0);
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    let tl = session.timeline();
    let h = chrome::timeline_height_dragged(tl.rows.len() as u32 + 1, 0, false, true, None, screen.1);
    let top = screen.1 - h + chrome::TIMELINE_HEADER;
    let ruler = egui::Rect::from_min_max(
        egui::pos2(chrome::LAYER_COLUMN, top),
        egui::pos2(screen.0, top + chrome::markers::ruler_height(false)),
    );
    // from the usual width to the narrowest a pinch gives (the tester's ruler was a smear of digits)
    for fw in [80.0, 20.0, 19.0, 12.0, 5.0, 2.0, 1.0, 0.5, 0.05, chrome::MIN_FRAME_WIDTH] {
        session.set_timeline_frame_width(fw);
        frames(&ctx, screen, 1, |ui| ui::editor(ui, &session, &mut state));
        let mut numbers: Vec<(String, egui::Rect)> =
            texts_drawn(&ctx, screen, |ui| ui::editor(ui, &session, &mut state))
                .into_iter()
                .filter(|(_, r)| ruler.contains(r.center()))
                .collect();
        assert!(!numbers.is_empty(), "{fw}: no numbers");
        assert!(numbers.len() <= 1 + (ruler.width() / 10.0) as usize, "{fw}: {} numbers", numbers.len());
        numbers.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
        for w in numbers.windows(2) {
            assert!(w[0].1.right() <= w[1].1.left() + 0.5, "{fw}: {:?} runs into {:?}", w[0], w[1]);
        }
        if fw >= chrome::DISCRETE_FRAME_WIDTH {
            // every frame numbered: 1, 2, 3 …
            assert_eq!(numbers.get(1).map(|n| n.0.as_str()), Some("2"), "{fw}");
        } else if fw >= 1.0 {
            // whole seconds: 25 after 1 at 24 fps
            assert!(numbers.iter().any(|n| n.0 == "25" || n.0 == "49"), "{fw}: {numbers:?}");
        }
    }
}

#[test]
fn the_add_effect_pages_list_scrolls_to_its_last_effect_on_a_short_window() {
    let ctx = context();
    let session = Session::new();
    session.add_drawing();
    session.set_timeline_expanded(false);
    let mut state = UiState::default();
    state.properties_open = true;
    state.properties_tab = 1;
    state.effects_page = true;
    // a short window (as a phone's 424 units): the list under the search field doesn't fit
    let screen = (1024.0, 424.0);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let h = tooncraft_core::chrome::timeline_height_dragged(2, 0, false, false, None, screen.1);
    let panel =
        crate::layers::panel_rect(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(screen.0, screen.1)), h, 0.0);
    let page = session.effect_page(true, String::new());
    let list_top = panel.top() + tooncraft_core::effect_list_top();
    let visible = panel.bottom() - list_top;
    assert!(page.content > visible + 100.0, "{} in {visible}", page.content);
    let last = page.rows.iter().rev().find(|r| r.kind.is_some() && r.available).unwrap().clone();
    assert!(list_top + last.y > panel.bottom(), "the last effect starts out of sight");
    // the wheel over the list takes it to its end (egui spreads a wheel's turn over a few frames)
    let middle = egui::pos2(panel.center().x, list_top + visible / 2.0);
    let wheel = egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -4000.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    };
    feed_at(&ctx, screen, vec![egui::Event::PointerMoved(middle), wheel], |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 40, |ui| ui::editor(ui, &session, &mut state));
    assert!(
        (state.effect_scroll - (page.content - visible)).abs() < 0.5,
        "{} of {}",
        state.effect_scroll,
        page.content - visible
    );
    // the last effect in sight now, and a click on it adds it
    let y = list_top + last.y - state.effect_scroll + last.height / 2.0;
    assert!(y < panel.bottom());
    feed_at(&ctx, screen, click_at(egui::pos2(panel.center().x, y)), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(session.effects(true).iter().map(|e| e.kind).collect::<Vec<_>>(), [last.kind.unwrap()]);
    assert!(!state.effects_page);
}

fn face_folder() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("tooncraft-markers-ui-{}", std::process::id()))
}

/// A project file whose one row shows a symbol of four mouths (a block each, the one `changed`
/// painted red), a marker on each, written where `name` says.
pub(crate) fn face_file(name: &str, changed: Option<u32>) -> std::path::PathBuf {
    use tooncraft_engine::markers::FrameMarker;
    let mut p = tooncraft_engine::project::Project::new("Face", 320, 180, 24);
    p.scenes[0].layers[0].drawings[0].length = 24;
    let mut clip = p.scenes[0].clone();
    p.symbol_from_drawing(&mut clip, (320, 180), 0, 0).unwrap();
    p.scenes[0] = clip;
    let mouths: Vec<_> = (0..4u32)
        .map(|k| {
            let mut d = p.new_drawing(k + 1, 1);
            let colour = if changed == Some(k) { [255, 0, 0, 255] } else { [0, 0, 0, 255] };
            let (w, h) = (80 + 20 * k, 20 + 5 * k);
            d.layers[0].pixels.paste(160 - w as i32 / 2, 100, w, h, &colour.repeat((w * h) as usize));
            d
        })
        .collect();
    p.symbols[0].clip.layers[0].drawings = mouths;
    p.symbols[0].clip.markers =
        (1..=4).map(|f| FrameMarker { comment: format!("m{f}"), ..FrameMarker::at(f) }).collect();
    let bytes = tooncraft_engine::projfile::write(&p, &tooncraft_engine::projfile::EditState::default(), 0).unwrap();
    let dir = face_folder();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn the_marker_pickers_pictures_stay_while_the_scene_plays_and_come_again_when_its_symbol_changes() {
    let session = Session::new();
    session.open_project(face_file("Face.tsproj", None).to_string_lossy().into_owned()).unwrap();
    assert!(session.symbol_card().is_some_and(|s| s.markers));
    let ctx = context();
    let mut state = UiState::default();
    state.properties_open = true;
    state.markers.picker_page = true;
    let screen = (1440.0, 900.0);
    // (the pictures are made away from the interface's thread: frames until they came)
    let until = |state: &mut UiState, done: &dyn Fn(&UiState) -> bool| {
        let started = std::time::Instant::now();
        while !done(state) && started.elapsed() < std::time::Duration::from_secs(30) {
            frames(&ctx, screen, 1, |ui| ui::editor(ui, &session, &mut *state));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    until(&mut state, &|st| st.markers.picture_textures().len() == 4);
    let first = state.markers.picture_textures();
    assert_eq!(first.len(), 4, "a picture for each marker");
    // each frame of the scene played and gone to (the scene's revision moving on each), then a pick
    // keying the symbol layer's Time: the same pictures throughout
    let revision = session.revision();
    for f in (1..=24).chain([5, 1]) {
        session.go_to_frame(f);
        frames(&ctx, screen, 1, |ui| ui::editor(ui, &session, &mut state));
    }
    assert!(session.pick_marker(2));
    frames(&ctx, screen, 1, |ui| ui::editor(ui, &session, &mut state));
    assert_ne!(session.revision(), revision);
    assert_eq!(state.markers.picture_textures(), first, "no picture made again");
    // the symbol's mouths changed: each made again
    session.open_project(face_file("Face 2.tsproj", Some(1)).to_string_lossy().into_owned()).unwrap();
    until(&mut state, &|st| st.markers.picture_textures().iter().all(|(m, t)| first.get(m) != Some(t)));
    let again = state.markers.picture_textures();
    assert_eq!(again.len(), 4);
    assert!(again.iter().all(|(m, t)| first.get(m) != Some(t)), "{first:?} then {again:?}");
    let _ = std::fs::remove_dir_all(face_folder());
}

/// A 1920 × 1080 project file of `rows` rows, each a drawing every two frames over 48 frames (a
/// third of the canvas painted on each), written where `name` says.
fn busy_file(name: &str, rows: usize) -> std::path::PathBuf {
    let (w, h) = (1920, 1080);
    let mut p = tooncraft_engine::project::Project::new("Busy", w, h, 24);
    let mut part = tooncraft_engine::raster::Raster::new(w, h);
    part.paste(640, 180, 640, 720, &[60, 30, 20, 255].repeat(640 * 720));
    p.scenes[0].layers = (0..rows)
        .map(|i| {
            let mut row = p.new_animation_layer(&format!("Part {i}"));
            row.drawings = (0..24u32)
                .map(|k| {
                    let mut d = p.new_drawing(2 * k + 1, 2);
                    d.layers[0].pixels = part.clone();
                    d
                })
                .collect();
            row
        })
        .collect();
    let bytes = tooncraft_engine::projfile::write(&p, &tooncraft_engine::projfile::EditState::default(), 0).unwrap();
    let dir = std::env::temp_dir().join(format!("tooncraft-busy-ui-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

/// Each frame of a busy scene gone to in turn (as playback and scrubbing step), the editor drawn
/// with its timeline open: what a frame costs the interface. The timeline asked for every
/// drawing's version and whether it is clear (each drawing's tiles looked at, pixel by pixel)
/// on every frame: 2.89 ms a frame on the PC; 0.15 ms now.
#[test]
fn a_played_frame_draws_the_editor_and_its_timeline_in_time() {
    let path = busy_file("Busy.tsproj", 12);
    let session = Session::new();
    session.open_project(path.to_string_lossy().into_owned()).unwrap();
    session.set_timeline_expanded(true);
    // (the pictures the open unpacks ahead on worker threads unpacked first: the interface alone timed)
    while tooncraft_engine::unpack::unpacking() {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let ctx = context();
    let mut state = UiState::default();
    let screen = (1440.0, 900.0);
    // the cells' pictures made first
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let mut took = std::time::Duration::ZERO;
    for f in 1..=48 {
        session.go_to_frame(f);
        let started = std::time::Instant::now();
        frames(&ctx, screen, 1, |ui| ui::editor(ui, &session, &mut state));
        took += started.elapsed();
    }
    let per_frame = took.as_secs_f64() * 1000.0 / 48.0;
    println!("12 rows of 24 drawings at 1920 × 1080, the timeline open: the editor drawn in {per_frame:.2} ms a frame");
    assert!(per_frame < 1.5, "{per_frame:.2} ms a frame");
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn a_pens_tap_that_slides_a_little_or_is_slow_still_taps_the_layers_panels_add_button() {
    use crate::pen::guard::{TapHold, TapNotes, hold_pointer};
    use tooncraft_core::chrome;
    let ctx = context();
    let (w, h) = (1440.0, 900.0);
    // slid 10 points in a moment; slid 9.5 and held a second and a half; slid 40: no tap
    for (slide, steps, taps) in
        [(egui::vec2(0.0, 10.0), 2, true), (egui::vec2(3.0, -9.0), 15, true), (egui::vec2(0.0, 40.0), 4, false)]
    {
        let session = Session::new();
        let mut state = UiState::default();
        state.layers_open = true;
        frames(&ctx, (w, h), 3, |ui| ui::editor(ui, &session, &mut state));
        let sides = tooncraft_core::appearance::editor_sides(w, false);
        let add = egui::pos2(
            sides.panel_x + chrome::PANEL_ADD_X + chrome::BUTTON / 2.0,
            chrome::TOP_BAR + chrome::BUTTON / 2.0,
        );
        let (mut hold, mut notes) = (TapHold::default(), TapNotes::default());
        let touch = |phase, pos| egui::Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: egui::TouchId(7),
            phase,
            pos,
            force: Some(0.4),
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        // as egui-winit makes them of a pen's touch: the touch, then the pointer it moves and presses
        let mut frames_of: Vec<Vec<egui::Event>> =
            vec![vec![touch(egui::TouchPhase::Start, add), egui::Event::PointerMoved(add), button(add, true)]];
        for k in 1..=steps {
            let at = add + slide * (k as f32 / steps as f32);
            frames_of.push(vec![touch(egui::TouchPhase::Move, at), egui::Event::PointerMoved(at)]);
        }
        let end = add + slide;
        frames_of.push(vec![touch(egui::TouchPhase::End, end), button(end, false), egui::Event::PointerGone]);
        for (k, mut events) in frames_of.into_iter().enumerate() {
            hold_pointer(&mut hold, &mut notes, &mut events, k as f64 * 0.1);
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))),
                time: Some(tick()),
                events,
                ..Default::default()
            };
            ctx.run_ui(raw, |ui| ui::editor(ui, &session, &mut state)).textures_delta.clear();
        }
        assert_eq!(state.add_menu.is_some(), taps, "slid {slide:?} over {steps} frames");
    }
}

#[test]
fn the_ruler_dragged_takes_the_playhead_along_frame_by_frame_without_scrolling() {
    use tooncraft_core::chrome;
    let ctx = context();
    let session = Session::new();
    session.set_timeline_expanded(true);
    let mut state = UiState::default();
    let screen = (1440.0, 900.0);
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    let tl = session.timeline();
    let h = chrome::timeline_height_dragged(tl.rows.len() as u32 + 1, 0, false, true, None, screen.1);
    let mid = screen.1 - h + chrome::TIMELINE_HEADER + chrome::markers::ruler_height(false) * 0.75;
    let fw = tl.frame_width;
    let x_of = |frame: u32| chrome::LAYER_COLUMN + chrome::frame_x(frame, fw, 0.0) + fw / 2.0;
    // pressed on frame 3 and dragged to frame 9 in steps: the playhead follows to 9, each frame on
    // the way shown, and the timeline doesn't scroll
    let mut seen = Vec::new();
    for e in drag_events(egui::pos2(x_of(3), mid), egui::pos2(x_of(9), mid)) {
        feed_at(&ctx, screen, vec![e], |ui| ui::editor(ui, &session, &mut state));
        seen.push(session.timeline().frame);
    }
    assert_eq!(session.timeline().frame, 9, "{seen:?}");
    assert!(seen.iter().filter(|&&f| f > 3 && f < 9).count() >= 3, "frames on the way: {seen:?}");
    assert_eq!(state.timeline_scroll, 0.0);
    // a tap still goes to its frame
    feed_at(&ctx, screen, click_at(egui::pos2(x_of(5), mid)), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(session.timeline().frame, 5);
}

#[test]
fn left_handed_the_layers_panels_add_menu_opens_under_its_button_on_the_screen_and_takes_a_click() {
    use tooncraft_core::chrome;
    let ctx = context();
    for (w, h) in [(1440.0, 900.0), (640.0, 480.0)] {
        let session = Session::new();
        session.settings_toggle(tooncraft_core::SettingsControl::Pref { pref: tooncraft_core::Pref::LeftHanded }, true);
        let mut state = UiState::default();
        state.layers_open = true;
        frames(&ctx, (w, h), 3, |ui| ui::editor(ui, &session, &mut state));
        // the panel's "+" (its header's button) opens the menu at the button's middle
        let sides = tooncraft_core::appearance::editor_sides(w, true);
        let add = egui::pos2(
            sides.panel_x + chrome::PANEL_ADD_X + chrome::BUTTON / 2.0,
            chrome::TOP_BAR + chrome::BUTTON / 2.0,
        );
        feed_at(&ctx, (w, h), click_at(add), |ui| ui::editor(ui, &session, &mut state));
        assert!(state.add_menu.is_some(), "the + opens its menu");
        // where the core lays it: under the "+" (no room above it), its arrow pointing up at it, on
        // the screen (it opened left of the panel, off the screen)
        let source = tooncraft_core::alert::Bounds { x: add.x - 25.0, y: add.y - 25.0, width: 50.0, height: 50.0 };
        let height = 2.0 * chrome::MENU_PAD + 2.0 * chrome::MENU_ROW;
        let m = chrome::panel_menu(chrome::PanelMenuKind::Add, source, height, w, h, true);
        assert!(m.arrow == chrome::ArrowPoints::Up && m.card.x >= 0.0 && m.card.right() <= w, "{m:?}");
        // its second row, Group, takes a click
        let group = egui::pos2(m.card.x + 80.0, m.card.y + chrome::MENU_PAD + 1.5 * chrome::MENU_ROW);
        let before = session.drawing_layers().len();
        feed_at(&ctx, (w, h), click_at(group), |ui| ui::editor(ui, &session, &mut state));
        assert_eq!(state.add_menu, None, "{w} × {h}");
        let layers = session.drawing_layers();
        assert!(layers.len() > before && layers.iter().any(|l| l.group), "{w} × {h}: a group added");
    }
}

/// The shapes a frame of `run` paints on a `w` × `h` screen, in the order painted.
fn painted(
    ctx: &egui::Context,
    (w, h): (f32, f32),
    mut run: impl FnMut(&mut egui::Ui),
) -> Vec<egui::epaint::ClippedShape> {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))),
        time: Some(tick()),
        ..Default::default()
    };
    let mut out = ctx.run_ui(raw, |ui| run(ui));
    // (the textures the frame made: none to hand on here)
    out.textures_delta.clear();
    out.shapes
}

/// The filled rectangles of `shapes` (nested ones too) in `colour`.
fn rects_in(shapes: &[egui::epaint::ClippedShape], colour: egui::Color32) -> Vec<(usize, egui::Rect)> {
    fn walk(s: &egui::Shape, colour: egui::Color32, i: usize, out: &mut Vec<(usize, egui::Rect)>) {
        match s {
            egui::Shape::Rect(r) if r.fill == colour => out.push((i, r.rect)),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, colour, i, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for (i, s) in shapes.iter().enumerate() {
        walk(&s.shape, colour, i, &mut out);
    }
    out
}

/// The texts of `shapes` (nested ones too), each with the part of it its clip lets show (none: left
/// out).
pub(crate) fn texts_shown(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, egui::Rect)> {
    fn walk(s: &egui::Shape, clip: egui::Rect, out: &mut Vec<(String, egui::Rect)>) {
        match s {
            egui::Shape::Text(t) => {
                let shown = t.visual_bounding_rect().intersect(clip);
                if shown.is_positive() {
                    out.push((t.galley.text().to_owned(), shown));
                }
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for s in shapes {
        walk(&s.shape, s.clip_rect, &mut out);
    }
    out
}

/// The wheel over the brushes of a long collection scrolls them: each cell is a layer of its own
/// over the library's, and a turn over one was taken for a turn over something else.
#[test]
fn the_wheel_over_a_brush_cell_scrolls_the_brushes_column() {
    let screen = (1024.0, 600.0);
    let ctx = context();
    let session = Session::new();
    session.open_brush_library();
    let legacy = session.brush_library().collections.len() as u32 - 1;
    session.show_brush_collection(legacy);
    let names: Vec<String> = session.brush_library().brushes.iter().map(|b| b.name.clone()).collect();
    assert!(names.len() > 20, "{names:?}");
    let mut state = UiState::default();
    state.popover = Some(Popover::Brushes);
    state.popover_anchor = egui::pos2(25.0, 200.0);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let place = |state: &mut UiState, name: &str| {
        let shapes = painted(&ctx, screen, |ui| ui::editor(ui, &session, state));
        // (in the brushes' column: a collection may share a brush's name)
        let cells = tooncraft_core::chrome::SIDE_BAR + 24.0 + tooncraft_core::brush_sizes().brush_cell_x;
        texts_shown(&shapes).into_iter().find(|(t, r)| t == name && r.left() >= cells).map(|(_, r)| r)
    };
    let second = place(&mut state, &names[1]).expect("the second brush in sight");
    assert!(place(&mut state, &names[names.len() - 1]).is_none(), "the last out of sight");
    feed_at(&ctx, screen, wheel_at(second.center(), -9000.0), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 40, |ui| ui::editor(ui, &session, &mut state));
    assert!(place(&mut state, &names[names.len() - 1]).is_some(), "scrolled to the last");
}

/// The brush library and the Layers panel open with their pictures' places empty and draw again as
/// the core makes them: no frame waits for one (opening the library drew every preview in sight
/// first), and a layer painted on shows the picture it had until its new one is there.
#[test]
fn the_brush_library_and_the_layers_panel_open_before_their_pictures_are_made() {
    use tooncraft_core::pictures::{PanelPictures, PictureKey};
    let screen = (1440.0, 900.0);
    let ctx = context();
    ctx.set_pixels_per_point(2.5);
    let session = Session::new();
    let mut state = UiState::default();
    session.open_brush_library();
    frames(&ctx, screen, 4, |ui| ui::editor(ui, &session, &mut state));
    let view = session.brush_library();
    let sizes = tooncraft_core::brush_sizes();
    let (w, h) = ((sizes.brush_cell_width * 2.5).round() as u32, (sizes.brush_cell_height * 2.5).round() as u32);
    // (each drawn once first, so that neither way reads their shapes from the app's files)
    for _ in 0..2 {
        (0..view.brushes.len()).for_each(|i| drop(session.brush_preview(view.shown, i as u32, w, h)));
    }
    let pending = |panel| session.panel_pictures_pending(panel);
    state.popover = Some(Popover::Brushes);
    state.popover_anchor = egui::pos2(25.0, 200.0);
    let started = std::time::Instant::now();
    frames(&ctx, screen, 1, |ui| ui::editor(ui, &session, &mut state));
    let opened = started.elapsed();
    assert_eq!(state.brushes.previews.len(), 0, "their places empty");
    let started = std::time::Instant::now();
    while pending(PanelPictures::Brushes) && started.elapsed().as_secs() < 30 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        frames(&ctx, screen, 1, |ui| ui::editor(ui, &session, &mut state));
    }
    let shown = state.brushes.previews.len();
    assert!(shown > 3 && shown <= view.brushes.len(), "{shown} of {} previews came", view.brushes.len());
    let started = std::time::Instant::now();
    (0..shown).for_each(|i| drop(session.brush_preview(view.shown, i as u32, w, h)));
    let drawn = started.elapsed();
    println!("the library's first frame took {opened:?}; its {shown} previews in sight take {drawn:?} to draw");
    assert!(opened < drawn, "{opened:?} {drawn:?}");
    // the Layers panel: three layers, then one painted on
    state.popover = None;
    session.add_drawing_layer();
    session.add_drawing_layer();
    state.layers_open = true;
    frames(&ctx, screen, 1, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.layer_thumbs.len(), 0);
    let started = std::time::Instant::now();
    while pending(PanelPictures::Layers) && started.elapsed().as_secs() < 30 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        frames(&ctx, screen, 1, |ui| ui::editor(ui, &session, &mut state));
    }
    let layers = session.drawing_layers();
    assert_eq!(state.layer_thumbs.len(), layers.len());
    let key = PictureKey::Layer { layer: layers[0].id, width: 100, height: 100 };
    assert!(state.layer_thumbs.picture(layers[0].id, key, layers[0].version + 1).is_some(), "the one it had");
}

/// More brush collections than fit the Brushes popover (#105): they ran on past its bottom, behind
/// Edit Brush and over the timeline below. They keep between its header and Edit Brush in every
/// window, the one shown in sight, and the wheel or a drag takes them from end to end, each taking
/// a click where it shows.
#[test]
fn many_brush_collections_keep_inside_the_brushes_popover_and_scroll() {
    let s = tooncraft_core::brush_sizes();
    for screen in SCREENS {
        let ctx = context();
        let session = Session::new();
        for k in 1..=30 {
            let c = session.new_collection();
            session.rename_collection(c, format!("Set {k}."));
        }
        let names: Vec<String> = session.brush_library().collections.iter().map(|c| c.name.clone()).collect();
        let (first, last, end) = (&names[0], &names[names.len() - 1], names.len() as u32 - 1);
        let mut state = UiState::default();
        session.open_brush_library();
        session.show_brush_collection(end);
        state.popover = Some(Popover::Brushes);
        state.popover_anchor = egui::pos2(25.0, 200.0);
        frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
        // the collections' column, and the names in sight left of the brushes
        let look = |state: &mut UiState| {
            let shapes = painted(&ctx, screen, |ui| ui::editor(ui, &session, state));
            let card = rects_in(&shapes, ui::c(ui::theme().background3))
                .into_iter()
                .map(|(_, r)| r)
                .find(|r| (r.width() - s.library_width).abs() < 0.5)
                .unwrap_or_else(|| panic!("{screen:?}: the library's card"));
            let column = egui::Rect::from_min_max(
                egui::pos2(card.left() + 1.0, card.top() + s.library_header + 1.0),
                egui::pos2(
                    card.left() + 1.0 + s.collection_width,
                    card.bottom() - s.edit_button_inset - s.edit_button_height - 7.0,
                ),
            );
            let named = card.left() + s.collection_name_x - 2.0..card.left() + s.brush_cell_x;
            let shown: Vec<_> = texts_shown(&shapes)
                .into_iter()
                .filter(|(t, r)| names.contains(t) && named.contains(&r.left()))
                .collect();
            assert!(!shown.is_empty(), "{screen:?}: some in sight");
            for (name, r) in &shown {
                assert!(
                    column.expand(0.01).contains_rect(*r),
                    "{screen:?}: {name} at {r:?} past the column {column:?}"
                );
            }
            (column, shown)
        };
        let place =
            |shown: &[(String, egui::Rect)], name: &String| shown.iter().find(|(t, _)| t == name).map(|(_, r)| *r);
        let (column, shown) = look(&mut state);
        assert!(place(&shown, last).is_some(), "{screen:?}: the one shown in sight: {shown:?}");
        assert!(place(&shown, first).is_none(), "{screen:?}: they don't all fit");
        // the wheel over them to the top, then to the end (egui spreads a turn over a few frames)
        let wheel = |state: &mut UiState, y: f32| {
            feed_at(&ctx, screen, wheel_at(column.center(), y), |ui| ui::editor(ui, &session, state));
            frames(&ctx, screen, 40, |ui| ui::editor(ui, &session, state));
        };
        wheel(&mut state, 4000.0);
        let (_, shown) = look(&mut state);
        let top = place(&shown, first).unwrap_or_else(|| panic!("{screen:?}: scrolled to the top: {shown:?}"));
        assert!(place(&shown, last).is_none(), "{screen:?}: scrolled to the top");
        feed_at(&ctx, screen, click_at(top.center()), |ui| ui::editor(ui, &session, &mut state));
        assert_eq!(session.brush_library().shown, 0, "{screen:?}: the first takes its click");
        wheel(&mut state, -4000.0);
        let (_, shown) = look(&mut state);
        let foot = place(&shown, last).unwrap_or_else(|| panic!("{screen:?}: scrolled to the end: {shown:?}"));
        feed_at(&ctx, screen, click_at(foot.center()), |ui| ui::editor(ui, &session, &mut state));
        assert_eq!(session.brush_library().shown, end, "{screen:?}: the last takes its click");
        // a drag on them scrolls them too, and chooses none
        let from = egui::pos2(column.left() + 60.0, column.top() + 10.0);
        feed_at(&ctx, screen, drag_events(from, from + egui::vec2(0.0, 60.0)), |ui| {
            ui::editor(ui, &session, &mut state)
        });
        frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
        let (_, shown) = look(&mut state);
        let after = place(&shown, last).map_or(f32::INFINITY, |r| r.center().y);
        assert!(after > foot.center().y + 8.0, "{screen:?}: dragged down from {foot:?} to {after}");
        assert_eq!(session.brush_library().shown, end, "{screen:?}: a drag chooses none");
        assert_eq!(state.popover, Some(Popover::Brushes), "{screen:?}");
    }
}

#[test]
fn a_selected_sound_rows_cell_shows_its_waveform_inside_the_selections_outline() {
    let ctx = context();
    let session = Session::new();
    session.set_timeline_expanded(true);
    // a second of sound, on a new sound row (selected), its cell from the current frame
    let samples: Vec<u8> =
        (0..44_100).flat_map(|i| (((i as f32 * 0.05).sin() * 20_000.0) as i16).to_le_bytes()).collect();
    let decoded = tooncraft_core::SoundSamples { rate: 44_100, channels: 1, samples };
    assert!(session.import_sound("Beat.wav".into(), Vec::new(), Some(decoded)));
    let mut state = UiState::default();
    frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
    let shapes = painted(&ctx, (1440.0, 900.0), |ui| ui::editor(ui, &session, &mut state));
    // the sound cell's ground (the row's), then the selection's outline in it (the accent, as the
    // waveform's bars are: told apart by their width), then bars inside it painted after it: the
    // waveform shows over the selection, not a drawing's empty picture
    let ground = rects_in(&shapes, ui::c(ui::theme().sound_cell));
    let cell = ground.iter().map(|(_, r)| *r).max_by(|a, b| a.width().total_cmp(&b.width())).expect("the sound cell");
    let accent = rects_in(&shapes, ui::c(ui::theme().sound_wave));
    let (at, sel) = accent
        .iter()
        .filter(|(_, r)| r.width() > 40.0 && r.center().y > cell.top() && r.center().y < cell.bottom())
        .max_by(|a, b| a.1.width().total_cmp(&b.1.width()))
        .copied()
        .expect("the selected cell's outline");
    let over = accent.iter().filter(|(i, r)| *i > at && r.width() <= 1.5 && sel.contains(r.center())).count();
    assert!(over > 10, "{over} of the waveform's bars over the selection's outline at {sel:?}");
}

/// Where row `i`'s header in the timeline's layer column is, `x` across it, on a 1440 × 900 screen.
fn row_header(session: &Session, x: f32, i: usize) -> egui::Pos2 {
    use tooncraft_core::chrome;
    let tl = session.timeline();
    let markers = !tl.markers.is_empty();
    let h =
        chrome::timeline_height_dragged(tl.rows.len() as u32 + 1, 0, markers, tl.expanded, tl.dragged_height, 900.0);
    let top = 900.0 - h + chrome::TIMELINE_HEADER + chrome::markers::ruler_height(markers);
    egui::pos2(x, top + (i as f32 + 0.5) * chrome::TIMELINE_ROW)
}

/// Where layer `i`'s row in the Layers panel is, `x` across it, on a 1440 × 900 screen.
fn layer_row(x: f32, i: usize) -> egui::Pos2 {
    use tooncraft_core::chrome;
    let left = tooncraft_core::appearance::editor_sides(1440.0, false).panel_x;
    egui::pos2(left + x, chrome::TOP_BAR + chrome::PANEL_HEADER + (i as f32 + 0.5) * chrome::PANEL_ROW)
}

/// A press at `from` slid left to `to` and let go, as a swipe.
fn swipe_events(from: egui::Pos2, to: egui::Pos2) -> Vec<egui::Event> {
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let mut out = vec![egui::Event::PointerMoved(from), button(from, true)];
    out.extend((1..=4).map(|k| egui::Event::PointerMoved(from + (to - from) * (k as f32 / 4.0))));
    out.push(button(to, false));
    out
}

#[test]
fn a_name_typed_in_place_is_kept_by_enter_or_a_click_away_and_left_as_it_was_by_escape() {
    let ctx = context();
    let session = Session::new();
    session.set_timeline_expanded(true);
    let mut state = UiState::default();
    let screen = (1440.0, 900.0);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let index = session.timeline().rows[0].index as usize;
    let name = |s: &Session| s.timeline().rows[0].name.clone();
    let typing = |ctx: &egui::Context| ctx.memory(|m| m.focused().is_some());
    let enter = || key_tap(egui::Key::Enter, egui::Modifiers::NONE);
    let escape = || key_tap(egui::Key::Escape, egui::Modifiers::NONE);
    let text = |t: &str| vec![egui::Event::Text(t.into())];
    // the row's name typed in place: Enter keeps it and the field lets the keyboard go
    state.renaming_row = Some((index, String::new()));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert!(typing(&ctx));
    feed(&ctx, [text("Walk"), enter()].concat(), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!((name(&session).as_str(), state.renaming_row.is_none(), typing(&ctx)), ("Walk", true, false));
    // Escape: the field goes, the name as it was, the popover open beside it left alone
    state.popover = Some(Popover::Onion);
    state.renaming_row = Some((index, String::new()));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    feed(&ctx, [text("Run"), escape()].concat(), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!((name(&session).as_str(), state.renaming_row.is_none(), typing(&ctx)), ("Walk", true, false));
    assert_eq!(state.popover, Some(Popover::Onion));
    state.popover = None;
    // a click away keeps it
    state.renaming_row = Some((index, String::new()));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    feed(&ctx, text("Jump"), |ui| ui::editor(ui, &session, &mut state));
    feed(&ctx, click_at(egui::pos2(700.0, 25.0)), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!((name(&session).as_str(), state.renaming_row.is_none(), typing(&ctx)), ("Jump", true, false));
    // a Layers panel layer's name, and a Transform field, the same way
    state.layers_open = true;
    state.properties_open = true;
    let layer = session.drawing_layers()[0].index as usize;
    state.renaming = Some((layer, String::new()));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    feed(&ctx, [text("Ink"), enter()].concat(), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!((session.drawing_layers()[0].name.as_str(), state.renaming.is_none()), ("Ink", true));
    let x = |s: &Session| s.transform_values().map(|v| v.texts[0].clone());
    let before = x(&session);
    assert!(before.is_some());
    state.transform_edit = Some((tooncraft_core::TransformField::X, String::new()));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    feed(&ctx, [text("12"), escape()].concat(), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!((x(&session), state.transform_edit.is_none(), typing(&ctx)), (before.clone(), true, false));
    state.transform_edit = Some((tooncraft_core::TransformField::X, String::new()));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    feed(&ctx, [text("12"), enter()].concat(), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert!(state.transform_edit.is_none());
    assert_ne!(x(&session), before);
    assert!(x(&session).is_some_and(|t| t.starts_with("12")), "{:?}", x(&session));
}

#[test]
fn delete_on_a_swiped_row_deletes_it_and_a_click_beside_its_actions_only_sends_it_back() {
    let ctx = context();
    let session = Session::new();
    session.set_timeline_expanded(true);
    session.add_layer();
    let mut state = UiState::default();
    let screen = (1440.0, 900.0);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let out = |ctx: &egui::Context, list| {
        session.swipe_views(ctx.input(|i| i.time)).into_iter().filter(|v| v.list == list).count()
    };
    let rows = tooncraft_core::LayerList::Rows;
    // the top row swiped left: Duplicate and Delete out, over its eye
    let n = session.timeline().rows.len();
    // (from beside its eye, which is a button of its own)
    let swipe = swipe_events(row_header(&session, 150.0, 0), row_header(&session, 5.0, 0));
    feed(&ctx, swipe.clone(), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(out(&ctx, rows), 1);
    // a click on the row before its eye: the actions go back, nothing else (no menu, no row gone)
    feed(&ctx, click_at(row_header(&session, 40.0, 0)), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 4, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!((out(&ctx, rows), state.popover, session.timeline().rows.len()), (0, None, n));
    // swiped again, Delete (where the eye was): the row goes
    feed(&ctx, swipe, |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    feed(&ctx, click_at(row_header(&session, 185.0, 0)), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 4, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(session.timeline().rows.len(), n - 1);
    // a Layers panel layer swiped left: Lock, Duplicate, Delete; Delete over its eye takes it away
    session.add_drawing_layer();
    state.layers_open = true;
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let layers = session.drawing_layers().len();
    assert_eq!(layers, 2);
    feed(&ctx, swipe_events(layer_row(230.0, 0), layer_row(30.0, 0)), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(out(&ctx, tooncraft_core::LayerList::DrawingLayers), 1);
    feed(&ctx, click_at(layer_row(265.0, 0)), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 4, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(session.drawing_layers().len(), layers - 1);
}

/// A mouse's press at `from` on a 1440 × 900 screen, held still `hold` frames (a tenth of a second
/// each), then moved to `to` in six steps and let go there.
fn mouse_row_drag(
    ctx: &egui::Context,
    session: &std::sync::Arc<Session>,
    state: &mut UiState,
    (from, to): (egui::Pos2, egui::Pos2),
    hold: usize,
) {
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    feed(ctx, vec![egui::Event::PointerMoved(from), button(from, true)], |ui| ui::editor(ui, session, state));
    frames(ctx, (1440.0, 900.0), hold, |ui| ui::editor(ui, session, state));
    let mut events: Vec<egui::Event> =
        (1..=6).map(|k| egui::Event::PointerMoved(from + (to - from) * (k as f32 / 6.0))).collect();
    events.push(button(to, false));
    feed(ctx, events, |ui| ui::editor(ui, session, state));
    frames(ctx, (1440.0, 900.0), 6, |ui| ui::editor(ui, session, state));
}

/// A finger's drag from `a` to `b` on a touch screen, as egui-winit hands it over: each frame the
/// touch, then the pointer it moves and presses.
fn finger_drag(a: egui::Pos2, b: egui::Pos2) -> Vec<Vec<egui::Event>> {
    let touch = |phase, pos| egui::Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(4747),
        phase,
        pos,
        force: None,
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let mut out = vec![vec![touch(egui::TouchPhase::Start, a), egui::Event::PointerMoved(a), button(a, true)]];
    for k in 1..=6 {
        let at = a + (b - a) * (k as f32 / 6.0);
        out.push(vec![touch(egui::TouchPhase::Move, at), egui::Event::PointerMoved(at)]);
    }
    out.push(vec![touch(egui::TouchPhase::End, b), button(b, false), egui::Event::PointerGone]);
    out
}

#[test]
fn a_timeline_row_dragged_by_the_mouse_moves_among_the_rows_at_once_or_after_the_hold() {
    // a mouse's press moved up or down only scrolled the rows (or did nothing): the row only went
    // with the hold first, a tablet's way
    let ctx = context();
    let session = Session::new();
    session.set_timeline_expanded(true);
    for _ in 0..3 {
        session.add_layer();
    }
    let mut state = UiState::default();
    frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
    let ids = |s: &Session| s.timeline().rows.iter().map(|r| r.id).collect::<Vec<_>>();
    let b = ids(&session);
    assert_eq!(b.len(), 4);
    let quarter = egui::vec2(0.0, tooncraft_core::chrome::TIMELINE_ROW / 4.0);
    // the last row pressed and moved at once over the first's top half: it goes first
    let to = row_header(&session, 60.0, 0) - quarter;
    mouse_row_drag(&ctx, &session, &mut state, (row_header(&session, 60.0, 3), to), 0);
    assert_eq!(ids(&session), [b[3], b[0], b[1], b[2]]);
    assert_eq!((state.popover, state.list_press, state.timeline_vscroll), (None, None, 0.0));
    // held still past the lift first, then over the last's bottom half: it goes back last
    let to = row_header(&session, 60.0, 3) + quarter;
    mouse_row_drag(&ctx, &session, &mut state, (row_header(&session, 60.0, 0), to), 7);
    assert_eq!(ids(&session), b);
    assert_eq!((state.popover, state.list_press), (None, None));
    // (held near the bottom of the rows' part on the screen, they scrolled on: a row at most, the
    // paper's row coming into view)
    let vs = state.timeline_vscroll;
    assert!((0.0..=tooncraft_core::chrome::TIMELINE_ROW).contains(&vs), "{vs}");
    // a click is still a tap: on another row (where it shows now) it picks it
    feed(&ctx, click_at(row_header(&session, 60.0, 2) - egui::vec2(0.0, vs)), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    assert!(session.timeline().rows[2].selected);
}

#[test]
fn a_click_beside_an_open_menu_only_closes_it_even_on_the_spot_that_opened_it() {
    let ctx = context();
    let session = Session::new();
    session.set_timeline_expanded(true);
    session.add_layer();
    let mut state = UiState::default();
    let screen = (1440.0, 900.0);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let selected = |s: &Session| s.timeline().rows.iter().position(|r| r.selected);
    assert_eq!(selected(&session), Some(0));
    // the selected row's header opens its menu; a second click there closes it, for good
    let at = row_header(&session, 60.0, 0);
    feed(&ctx, click_at(at), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, Some(Popover::RowMenu));
    feed(&ctx, click_at(at), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, None);
    // open again, a click on another row closes it and reaches nothing: that row stays unpicked
    feed(&ctx, click_at(at), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, Some(Popover::RowMenu));
    feed(&ctx, click_at(row_header(&session, 60.0, 1)), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!((state.popover, selected(&session)), (None, Some(0)));
    // the next click goes through as any
    feed(&ctx, click_at(row_header(&session, 60.0, 1)), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(selected(&session), Some(1));
    // the Layers panel's layer menu: a second click on its layer closes it
    state.layers_open = true;
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let row = layer_row(120.0, 0);
    feed(&ctx, click_at(row), |ui| ui::editor(ui, &session, &mut state));
    if state.layer_menu.is_none() {
        // (the click picked the layer first)
        feed(&ctx, click_at(row), |ui| ui::editor(ui, &session, &mut state));
    }
    assert!(state.layer_menu.is_some());
    feed(&ctx, click_at(row), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert!(state.layer_menu.is_none());
    // open as another drawing comes in: closed, as it isn't of the layer now in its place
    feed(&ctx, click_at(row), |ui| ui::editor(ui, &session, &mut state));
    assert!(state.layer_menu.is_some());
    session.add_drawing();
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert!(state.layer_menu.is_none());
}

/// The text drawn in `shapes` (nested ones too), with its place in the order and where it lies.
fn texts_in(shapes: &[egui::epaint::ClippedShape]) -> Vec<(usize, String, egui::Rect)> {
    fn walk(s: &egui::Shape, i: usize, out: &mut Vec<(usize, String, egui::Rect)>) {
        match s {
            egui::Shape::Text(t) => out.push((i, t.galley.text().to_owned(), t.visual_bounding_rect())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, i, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for (i, s) in shapes.iter().enumerate() {
        walk(&s.shape, i, &mut out);
    }
    out
}

#[test]
fn settings_backup_now_tells_how_it_went_on_its_card_over_the_sheet() {
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    state.settings.open(tooncraft_core::SettingsTab::General, false);
    state.popover = Some(Popover::Settings);
    let screen = (1440.0, 900.0);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let button = tooncraft_core::SettingsControl::Button { button: tooncraft_core::SettingsButton::BackupNow };
    let mut outcome = Some(session.settings_button(button));
    frames(&ctx, screen, 1, |ui| {
        if let Some(o) = outcome.take() {
            state.settings.outcome(ui, o);
        }
        ui::editor(ui, &session, &mut state)
    });
    // the "Backing Up" sheet shows first; the work runs once it is on the screen
    assert!(state.settings.showing().1, "the sheet while it works");
    for _ in 0..4 {
        if !state.settings.showing().1 {
            break;
        }
        frames(&ctx, screen, 1, |ui| ui::editor(ui, &session, &mut state));
    }
    assert_eq!(state.settings.showing().2.as_deref(), Some(tooncraft_core::backup::NOT_BACKED_UP));
    let shapes = painted(&ctx, screen, |ui| ui::editor(ui, &session, &mut state));
    // the card (the alerts' fill), the title on it, both over the sheet
    let card = rects_in(&shapes, ui::c(ui::looks().alert_fill));
    let (at, card) = card.into_iter().max_by_key(|(i, _)| *i).expect("the notice's card");
    let title = texts_in(&shapes).into_iter().find(|(_, t, _)| t.as_str() == tooncraft_core::backup::NOT_BACKED_UP);
    let (text_at, _, text) = title.expect("the notice's title");
    assert!(card.contains_rect(text), "{text:?} on {card:?}");
    assert!(text_at >= at);
    let sheet = rects_in(&shapes, ui::c(ui::theme().background3));
    assert!(!sheet.is_empty() && sheet.iter().all(|(i, _)| *i < at), "the card over the sheet");
}

/// The filled rectangles of `shapes` painted after shape `at` that cover `rect` (hide it).
fn covered_after(shapes: &[egui::epaint::ClippedShape], at: usize, rect: egui::Rect) -> Vec<egui::Rect> {
    fn walk(s: &egui::Shape, rect: egui::Rect, out: &mut Vec<egui::Rect>) {
        match s {
            egui::Shape::Rect(r) if r.fill.a() > 0 && r.rect.contains_rect(rect) => out.push(r.rect),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, rect, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for s in shapes.iter().skip(at + 1) {
        walk(&s.shape, rect, &mut out);
    }
    out
}

#[test]
fn what_is_typed_on_a_sheet_shows_over_it() {
    // fields drawn in areas of their own over sheets painted without one: the recording's name,
    // the library's search and the textures sheet's search
    let ctx = context();
    let screen = (1440.0, 900.0);
    let words = "Field words";
    let seen = |ctx: &egui::Context, session: &std::sync::Arc<Session>, state: &mut UiState, what: &str| {
        frames(ctx, screen, 3, |ui| ui::editor(ui, session, state));
        let shapes = painted(ctx, screen, |ui| ui::editor(ui, session, state));
        let (at, _, rect) = texts_in(&shapes)
            .into_iter()
            .find(|(_, t, _)| t.as_str() == words)
            .unwrap_or_else(|| panic!("{what}: {words} not drawn"));
        let over = covered_after(&shapes, at, rect);
        assert!(over.is_empty(), "{what}: {words} at {rect:?} under {over:?}");
    };
    let session = Session::new();
    session.recording_open();
    session.recording_permission(true);
    session.set_recording_name(words.to_owned());
    seen(&ctx, &session, &mut UiState::default(), "the recording's name");
    let session = Session::new();
    let mut state = UiState::default();
    state.clip_library.open(&session);
    state.popover = Some(Popover::Library);
    session.set_library_search(words.to_owned());
    seen(&ctx, &session, &mut state, "the library's search");
    let session = Session::new();
    assert!(session.open_brush_editor());
    session.open_textures(Some(tooncraft_core::TextureKind::Shape));
    session.set_texture_search(words.to_owned());
    seen(&ctx, &session, &mut UiState::default(), "the textures' search");
}

/// The middle of the editor menu's row `label`, the menu open from `state`'s anchor on `screen`.
fn editor_menu_row(state: &UiState, screen: (f32, f32), label: &str) -> egui::Pos2 {
    use tooncraft_core::chrome;
    let wide = screen.0 > chrome::WIDE_SCREEN;
    let rows = chrome::editor_menu(wide);
    let b = chrome::editor_menu_card(state.menu_anchor.x, state.menu_anchor.y, screen.0, wide);
    let mut y = b.y + chrome::MENU_PAD;
    for (i, row) in rows.iter().enumerate() {
        if i > 0 && rows.get(i - 1).is_some_and(|r| r.group != row.group) {
            y += 2.0 * chrome::MENU_GAP + 1.0;
        }
        if row.label == label {
            return egui::pos2(b.x + b.width / 2.0, y + chrome::MENU_ROW / 2.0);
        }
        y += chrome::MENU_ROW;
    }
    panic!("no {label} row in the editor menu");
}

#[test]
fn the_plugins_page_shows_over_the_settings_sheet_once_its_tab_is_clicked() {
    use tooncraft_core::SettingsTab;
    // the plugins as the app has them (the testers' Settings → Plugins was blank: the page's
    // cards drawn under the sheet)
    let dir = std::env::temp_dir().join(format!("tooncraft-plugins-page-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ctx = context();
    let session = Session::new();
    session.use_plugins(tooncraft_core::plugins::Plugins::new(dir.join("plugins").to_string_lossy().into_owned()));
    let screen = (1917.0, 1197.0);
    let mut state = UiState::default();
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    // the page's words on the screen: drawn after the sheet (over it), inside it and its clip
    let check = |ctx: &egui::Context, state: &mut UiState, when: &str| {
        let shapes = painted(ctx, screen, |ui| ui::editor(ui, &session, state));
        let place = tooncraft_core::settings_sheet_place(screen.0, screen.1);
        let frame = egui::Rect::from_min_size(egui::pos2(place.x, place.y), egui::vec2(place.width, place.height));
        let sheet = rects_in(&shapes, ui::c(ui::theme().background3));
        let (sheet_at, _) =
            sheet.into_iter().find(|(_, r)| r.contains_rect(frame.shrink(1.0))).expect("the sheet's own fill");
        let texts = texts_in(&shapes);
        let mut first = egui::Rect::NOTHING;
        for words in ["Restricted Mode", "Import Plugin\u{2026}"] {
            let (at, _, rect) = texts
                .iter()
                .find(|(_, t, _)| t.as_str() == words)
                .unwrap_or_else(|| panic!("{when}: {words} not drawn"));
            assert!(*at > sheet_at, "{when}: {words} drawn under the sheet ({at} before {sheet_at})");
            assert!(frame.contains_rect(*rect), "{when}: {words} at {rect:?} outside the sheet {frame:?}");
            let clip = shapes.get(*at).map(|s| s.clip_rect).unwrap_or(egui::Rect::NOTHING);
            assert!(clip.contains_rect(*rect), "{when}: {words} at {rect:?} clipped by {clip:?}");
            let over = covered_after(&shapes, *at, *rect);
            assert!(over.is_empty(), "{when}: {words} at {rect:?} under {over:?}");
            if first == egui::Rect::NOTHING {
                first = *rect;
            }
        }
        first
    };
    // Settings from the editor's menu, then its Plugins tab, both by a click
    state.popover = Some(Popover::Menu);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    feed_at(&ctx, screen, click_at(editor_menu_row(&state, screen, "Settings")), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    assert_eq!(state.popover, Some(Popover::Settings));
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let place = tooncraft_core::settings_sheet_place(screen.0, screen.1);
    let tabs = tooncraft_core::settings_tabs();
    let i = tabs.iter().position(|t| t.tab == SettingsTab::Plugins).expect("the Plugins tab") as f32;
    let tab = egui::pos2(place.x + 100.0, place.y + 65.0 + i * 50.0 + 25.0);
    feed_at(&ctx, screen, click_at(tab), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(session.settings_tab(), SettingsTab::Plugins);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let restricted = check(&ctx, &mut state, "the tab clicked");
    // a click on the sheet's title, then one on the page's own words: still over the sheet
    feed_at(&ctx, screen, click_at(egui::pos2(place.x + 60.0, place.y + 32.0)), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    check(&ctx, &mut state, "the title clicked");
    // (the words under Restricted Mode's switch: nothing they open)
    feed_at(&ctx, screen, click_at(restricted.center() + egui::vec2(0.0, 30.0)), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    check(&ctx, &mut state, "the page clicked");
    // closed and opened again on the same tab (by code, as the app keeps the last tab)
    state.popover = None;
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    state.settings.open(SettingsTab::Plugins, false);
    state.popover = Some(Popover::Settings);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    check(&ctx, &mut state, "opened again");
    if let Some(plugins) = session.plugins() {
        plugins.stop_all();
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_properties_cards_scroll_when_dragged_up_or_down_and_their_controls_keep_their_values() {
    let ctx = context();
    let session = Session::new();
    for kind in [100, 101, 128] {
        session.add_effect(false, kind);
    }
    session.select_effect(None);
    let mut state = UiState::default();
    state.properties_open = true;
    let screen = (1440.0, 600.0);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    for _ in 0..8 {
        if session.quick_guide(screen.0, screen.1).is_none() {
            break;
        }
        session.quick_guide_skip();
    }
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let track = |ctx: &egui::Context, state: &mut UiState| {
        let shapes = painted(ctx, screen, |ui| ui::editor(ui, &session, state));
        rects_in(&shapes, ui::c(ui::theme().card_track))
            .into_iter()
            .map(|(_, r)| r)
            .find(|r| r.left() > 1000.0 && r.top() > 60.0)
    };
    let opacity = |s: &Session| s.drawing_layer_opacity().unwrap_or(-1.0);
    let before = opacity(&session);
    assert_eq!(before, 1.0);
    // dragged up from the Opacity track, away from its knob (at the right end), in six steps of 7:
    // once the way is told (14 from the press), the cards follow the pointer up, the opacity
    // stays
    let t = track(&ctx, &mut state).expect("the opacity slider");
    let from = egui::pos2(t.left() + 30.0, t.center().y);
    feed_at(&ctx, screen, drag_events(from, from - egui::vec2(0.0, 42.0)), |ui| ui::editor(ui, &session, &mut state));
    let scrolled = state.properties_scroll;
    assert!((scrolled - 35.0).abs() < 1.0, "{scrolled}");
    assert_eq!(opacity(&session), before);
    // across from the same place: the knob jumps to the pointer and follows it
    let t = track(&ctx, &mut state).expect("the opacity slider");
    let from = egui::pos2(t.left() + 30.0, t.center().y);
    feed_at(&ctx, screen, drag_events(from, from + egui::vec2(60.0, 4.0)), |ui| ui::editor(ui, &session, &mut state));
    let moved = opacity(&session);
    assert!(moved < 0.5, "{moved}");
    assert_eq!(state.properties_scroll, scrolled);
    // a tap away from the knob: it jumps there
    let t = track(&ctx, &mut state).expect("the opacity slider");
    feed_at(&ctx, screen, click_at(egui::pos2(t.right() - 20.0, t.center().y)), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    assert!(opacity(&session) > 0.85, "{}", opacity(&session));
    // scrolled to the end (the Transform card in view), then dragged down 30 from one of its fields
    // (steps of 5, told at 10): the cards scroll back 25, the field isn't typed into
    let wheel = |at: egui::Pos2| {
        vec![
            egui::Event::PointerMoved(at),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -2000.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    };
    feed_at(&ctx, screen, wheel(egui::pos2(1250.0, 220.0)), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 20, |ui| ui::editor(ui, &session, &mut state));
    let most = state.properties_scroll;
    assert!(most > scrolled, "{most}");
    let shapes = painted(&ctx, screen, |ui| ui::editor(ui, &session, &mut state));
    let fill = ui::c(ui::theme().field);
    let field = shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Rect(r) if r.fill == fill && s.clip_rect.contains_rect(r.rect) && r.rect.left() > 1000.0 => {
                Some(r.rect)
            }
            _ => None,
        })
        .next()
        .expect("a Transform field in view");
    let from = field.center();
    feed_at(&ctx, screen, drag_events(from, from + egui::vec2(0.0, 30.0)), |ui| ui::editor(ui, &session, &mut state));
    assert!((state.properties_scroll - (most - 25.0)).abs() < 1.0, "{} from {most}", state.properties_scroll);
    assert!(state.transform_edit.is_none());
}

/// With the mouse alone, or a key: a click on the dimmed editor beside or above the sheet closes
/// it, as do Escape and the header pulled down (the Library had no way out but the last and Escape,
/// neither of them told).
#[test]
fn the_settings_and_library_sheets_close_by_a_click_beside_them_escape_and_pulled_down() {
    let ctx = context();
    let screen = (1440.0, 900.0);
    let top = tooncraft_core::library_sizes().sheet_top;
    let open = |session: &std::sync::Arc<Session>, library: bool| {
        let mut state = UiState::default();
        if library {
            state.clip_library.open(session);
            state.popover = Some(Popover::Library);
        } else {
            state.settings.open(session.settings_tab(), false);
            state.popover = Some(Popover::Settings);
        }
        frames(&ctx, screen, 3, |ui| ui::editor(ui, session, &mut state));
        state
    };
    let escape = || key_tap(egui::Key::Escape, egui::Modifiers::NONE);
    for library in [false, true] {
        let session = Session::new();
        // a wide screen's Settings is a card in the middle (from (370, 110)), the Library a sheet
        // across the window under a band of the dimmed editor
        let beside = if library { egui::pos2(700.0, top / 2.0) } else { egui::pos2(200.0, 450.0) };
        for events in [click_at(beside), escape()] {
            let mut state = open(&session, library);
            feed(&ctx, events, |ui| ui::editor(ui, &session, &mut state));
            frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
            assert_eq!(state.popover, None, "library: {library}");
        }
    }
    let session = Session::new();
    // a press on the sheet let go above it, and a click on the sheet itself, leave it open
    let mut state = open(&session, true);
    let (on, above) = (egui::pos2(700.0, 500.0), egui::pos2(700.0, top / 2.0));
    for events in [drag_events(on, above), click_at(on)] {
        feed(&ctx, events, |ui| ui::editor(ui, &session, &mut state));
        frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
        assert_eq!(state.popover, Some(Popover::Library));
    }
    // its "+" menu open: a click above shuts that first, then the sheet
    state.clip_library.show_add_menu();
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    feed(&ctx, click_at(above), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, Some(Popover::Library));
    feed(&ctx, click_at(above), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, None);
    // its header pulled down far enough: it closes
    let mut state = open(&session, true);
    let head = egui::pos2(100.0, top + 20.0);
    feed(&ctx, drag_events(head, head + egui::vec2(0.0, 200.0)), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, None);
}

#[test]
fn the_layers_panels_rows_scroll_under_the_wheel_and_a_drag_and_a_tap_then_picks_the_row_under_it() {
    let ctx = context();
    let session = Session::new();
    for _ in 0..19 {
        session.add_drawing_layer();
    }
    let mut state = UiState::default();
    state.layers_open = true;
    let screen = (1440.0, 900.0);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let layers = session.drawing_layers();
    assert_eq!(layers.len(), 20);
    assert_eq!(state.layers_scroll, 0.0);
    let wheel = |at: egui::Pos2, dy: f32| {
        vec![
            egui::Event::PointerMoved(at),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, dy),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    };
    // the wheel down over the rows: they go up, no further than the last row's bottom
    let over = layer_row(120.0, 3);
    feed(&ctx, wheel(over, -5000.0), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 20, |ui| ui::editor(ui, &session, &mut state));
    let most = state.layers_scroll;
    assert!(most > 100.0 && most <= 20.0 * tooncraft_core::chrome::PANEL_ROW, "{most}");
    feed(&ctx, wheel(over, 5000.0), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 20, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.layers_scroll, 0.0);
    // a finger's press moved up before the hold lifts its row: the rows follow it up, nothing
    // moves (a mouse's drags the row)
    let names = |s: &Session| s.drawing_layers().into_iter().map(|l| l.name).collect::<Vec<_>>();
    let order = names(&session);
    for events in finger_drag(over, over - egui::vec2(0.0, 120.0)) {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440.0, 900.0))),
            time: Some(tick()),
            events,
            ..Default::default()
        };
        ctx.run_ui(raw, |ui| ui::editor(ui, &session, &mut state)).textures_delta.clear();
    }
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    let scrolled = state.layers_scroll;
    assert!(scrolled > 60.0 && scrolled <= 120.0, "{scrolled}");
    assert_eq!(names(&session), order);
    // a tap then picks the row under the pointer, the scroll counted
    let at = layer_row(120.0, 2);
    let k = ((2.5 * tooncraft_core::chrome::PANEL_ROW + scrolled) / tooncraft_core::chrome::PANEL_ROW) as usize;
    feed(&ctx, click_at(at), |ui| ui::editor(ui, &session, &mut state));
    let picked: Vec<usize> =
        session.drawing_layers().iter().enumerate().filter(|(_, l)| l.selected).map(|(i, _)| i).collect();
    assert_eq!(picked, [k]);
}

#[test]
fn the_timeline_rows_scrolled_keep_their_eyes_inside_the_rows() {
    let ctx = context();
    let session = Session::new();
    session.set_timeline_expanded(true);
    for _ in 0..11 {
        session.add_layer();
    }
    let mut state = UiState::default();
    let screen = (1440.0, 900.0);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    // the rows' top (unscrolled), then scrolled half a row: the top row half under the ruler
    let rows_top = row_header(&session, 0.0, 0).y - tooncraft_core::chrome::TIMELINE_ROW / 2.0;
    state.timeline_vscroll = tooncraft_core::chrome::TIMELINE_ROW / 2.0;
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.timeline_vscroll, tooncraft_core::chrome::TIMELINE_ROW / 2.0);
    // over the layer column, the band above the rows: nothing small (an eye) shows there
    let band = egui::Rect::from_min_max(egui::pos2(150.0, rows_top - 30.0), egui::pos2(219.0, rows_top));
    let shapes = painted(&ctx, screen, |ui| ui::editor(ui, &session, &mut state));
    for s in &shapes {
        let r = s.shape.visual_bounding_rect();
        if r.width() <= 40.0 && r.height() <= 40.0 && r.intersects(band) {
            let shown = r.intersect(s.clip_rect).intersect(band);
            assert!(shown.width() <= 0.0 || shown.height() <= 0.0, "{r:?} shows in {band:?} (clip {:?})", s.clip_rect);
        }
    }
    // and a click there leaves the half-hidden row's eye alone
    let visible = |s: &Session| s.timeline().rows[0].visible;
    let before = visible(&session);
    let eye = egui::pos2(tooncraft_core::chrome::ROW_EYE_X + 19.0, rows_top - 8.0);
    feed(&ctx, click_at(eye), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(visible(&session), before);
}

#[test]
fn a_markers_to_typed_and_entered_is_kept_and_set_marker_then_spans_to_it() {
    let ctx = context();
    let session = Session::new();
    session.set_timeline_expanded(true);
    let mut state = UiState::default();
    let screen = (1440.0, 900.0);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    // Set Marker on frame 1, its info open
    let index = session.cursor_action(tooncraft_core::editor::markers::CursorAction::Marker).expect("a marker");
    crate::markers::open_info(&mut state, index, true);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, Some(Popover::MarkerInfo));
    let span = |s: &Session| s.timeline().markers.first().map(|m| (m.start, m.end));
    assert_eq!(span(&session), Some((1, 1)));
    // To typed and Enter: kept, the field gone, the marker spanning frames 1 to 5
    state.markers.field = Some((false, String::new()));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    let typed = [vec![egui::Event::Text("5".into())], key_tap(egui::Key::Enter, egui::Modifiers::NONE)].concat();
    feed(&ctx, typed, |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(span(&session), Some((1, 5)));
    assert!(state.markers.field.is_none());
    assert_eq!(state.popover, Some(Popover::MarkerInfo));
}

#[test]
fn the_loops_band_shows_over_the_rulers_numbers_while_the_loop_is_on() {
    use tooncraft_core::chrome;
    use tooncraft_core::editor::markers::CursorAction;
    let ctx = context();
    let session = Session::new();
    session.set_timeline_expanded(true);
    let mut state = UiState::default();
    let screen = (1440.0, 900.0);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    // the ruler's top, over the rows (the loop button in the header above it is lit in the same
    // colour)
    let ruler_top = row_header(&session, 0.0, 0).y - chrome::TIMELINE_ROW / 2.0 - chrome::markers::ruler_height(false);
    let band = |ctx: &egui::Context, state: &mut UiState| {
        let shapes = painted(ctx, screen, |ui| ui::editor(ui, &session, state));
        rects_in(&shapes, ui::c(ui::theme().loop_highlight))
            .into_iter()
            .map(|(_, r)| r)
            .filter(|r| r.left() >= chrome::LAYER_COLUMN - 1.0 && (r.top() - ruler_top).abs() < 1.0)
            .collect::<Vec<_>>()
    };
    // off: no band over the cells
    assert!(band(&ctx, &mut state).is_empty());
    // Start Loop on frame 2, End Loop on frame 4: the loop on, the band from frame 2's left to frame
    // 4's right over the numbers, the ruler's height
    session.go_to_frame(2);
    session.cursor_action(CursorAction::Start);
    session.go_to_frame(4);
    session.cursor_action(CursorAction::End);
    let tl = session.timeline();
    assert!(tl.looping && tl.loop_first == 2 && tl.loop_last == 4);
    let found = band(&ctx, &mut state);
    let fw = tl.frame_width;
    let left = chrome::LAYER_COLUMN + chrome::frame_x(2, fw, 0.0);
    let r = found.first().copied().expect("the loop's band");
    assert!((r.left() - left).abs() < 0.5 && (r.width() - 3.0 * fw).abs() < 0.5, "{r:?} from {left}");
    assert!((r.height() - chrome::markers::ruler_height(false)).abs() < 0.5, "{r:?}");
    // the loop off: gone
    session.set_looping(false);
    assert!(band(&ctx, &mut state).is_empty());
}

#[test]
fn a_drag_from_just_past_the_chosen_drawings_end_retimes_it() {
    use tooncraft_core::chrome;
    let ctx = context();
    let session = Session::new();
    session.set_timeline_expanded(true);
    let mut state = UiState::default();
    let screen = (1440.0, 900.0);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let tl = session.timeline();
    let cell = tl.rows[0].cells.iter().find(|c| c.selected).cloned().expect("the chosen drawing");
    let length = cell.length;
    // 4 past the cell's end (the outline ends 2 past it): the end's grip takes it, and a drag one
    // frame to the right makes the drawing a frame longer, not the frames scroll
    let fw = tl.frame_width;
    let end = chrome::LAYER_COLUMN + chrome::frame_x(cell.start, fw, 0.0) + chrome::cell_width(cell.length, fw);
    let from = egui::pos2(end + 4.0, row_header(&session, 0.0, 0).y);
    feed(&ctx, drag_events(from, from + egui::vec2(fw, 0.0)), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    let after = session.timeline().rows[0].cells.iter().find(|c| c.id == cell.id).map(|c| c.length);
    assert_eq!(after, Some(length + 1));
    assert_eq!(state.timeline_scroll, 0.0);
}

/// The brush library, Liquify and Add Shape open beside the tool bar: right of it, or left of it
/// left-handed (the bar at the screen's right), wholly on the screen, and take a click there.
#[test]
fn left_handed_the_tools_popovers_open_left_of_the_tool_bar_on_the_screen_and_take_a_click() {
    use tooncraft_core::chrome;
    let ctx = context();
    for (w, h) in [(1440.0, 900.0), (1024.0, 768.0)] {
        for left_handed in [false, true] {
            let session = Session::new();
            session.add_drawing();
            let pref = tooncraft_core::SettingsControl::Pref { pref: tooncraft_core::Pref::LeftHanded };
            session.settings_toggle(pref, left_handed);
            let mut state = UiState::default();
            frames(&ctx, (w, h), 3, |ui| ui::editor(ui, &session, &mut state));
            let sides = tooncraft_core::appearance::editor_sides(w, left_handed);
            let tool = |i: f32| egui::pos2(sides.tools_x + chrome::SIDE_BAR / 2.0, chrome::TOP_BAR + (i + 0.5) * 50.0);
            let card_of = |state: &mut UiState, width: f32| {
                let shapes = painted(&ctx, (w, h), |ui| ui::editor(ui, &session, state));
                rects_in(&shapes, ui::c(ui::theme().background3))
                    .into_iter()
                    .map(|(_, r)| r)
                    .find(|r| (r.width() - width).abs() < 0.5)
                    .unwrap_or_else(|| panic!("a card {width} wide"))
            };
            let check = |card: egui::Rect, what: &str| {
                let at = format!("{what}: {card:?} on {w} wide, left-handed {left_handed}");
                assert!(card.left() >= 0.0 && card.right() <= w, "{at}");
                if left_handed {
                    assert_eq!(card.right(), sides.tools_x - 24.0, "{at}: left of the bar");
                } else {
                    assert_eq!(card.left(), chrome::SIDE_BAR + 24.0, "{at}: right of the bar");
                }
            };
            // the brush tool tapped twice (from the pointer): the library; a click on its second collection
            // shows it
            feed_at(&ctx, (w, h), [click_at(tool(0.0)), click_at(tool(2.0)), click_at(tool(2.0))].concat(), |ui| {
                ui::editor(ui, &session, &mut state)
            });
            assert_eq!(state.popover, Some(Popover::Brushes), "{w} {left_handed}");
            let s = tooncraft_core::brush_sizes();
            let card = card_of(&mut state, s.library_width);
            check(card, "library");
            let row = egui::pos2(card.left() + 60.0, card.top() + s.library_header + 1.0 + 1.5 * s.collection_row);
            let shown = session.brush_library().shown;
            feed_at(&ctx, (w, h), click_at(row), |ui| ui::editor(ui, &session, &mut state));
            assert_ne!(session.brush_library().shown, shown, "{w} {left_handed}: the row took the click");
            // the path tool tapped twice: Add Shape; a click on its first preset adds a path layer
            feed_at(&ctx, (w, h), [click_at(tool(0.0)), click_at(tool(8.0)), click_at(tool(8.0))].concat(), |ui| {
                ui::editor(ui, &session, &mut state)
            });
            assert_eq!(state.popover, Some(Popover::AddShape), "{w} {left_handed}");
            let l = tooncraft_core::shape_popover_looks();
            let card = card_of(&mut state, l.width);
            check(card, "add shape");
            let before = session.drawing_layers().len();
            let preset = egui::pos2(card.left() + l.cell / 2.0, card.top() + l.grid_top + l.cell / 2.0);
            feed_at(&ctx, (w, h), click_at(preset), |ui| ui::editor(ui, &session, &mut state));
            assert_eq!(session.drawing_layers().len(), before + 1, "{w} {left_handed}: a shape added");
            // the smudge tool with Liquify on, tapped again: Liquify's popover; a mode row takes a click
            session.undo();
            feed_at(&ctx, (w, h), click_at(tool(4.0)), |ui| ui::editor(ui, &session, &mut state));
            assert!(session.toggle_liquify());
            feed_at(&ctx, (w, h), click_at(tool(4.0)), |ui| ui::editor(ui, &session, &mut state));
            assert_eq!(state.popover, Some(Popover::Liquify), "{w} {left_handed}");
            let looks = tooncraft_core::liquify_looks();
            let card = card_of(&mut state, looks.width);
            check(card, "liquify");
            let mode = egui::pos2(card.center().x, card.top() + looks.bar + 1.5 * looks.mode_row);
            feed_at(&ctx, (w, h), click_at(mode), |ui| ui::editor(ui, &session, &mut state));
            let chosen = session.liquify_modes().into_iter().find(|m| m.chosen).map(|m| m.mode);
            assert_eq!(chosen, Some(1), "{w} {left_handed}: the second mode picked");
        }
    }
}

/// The mesh's bar: its add button opens Add Mesh's popover beside it and closes it again, another
/// mode closes it, Generate Mesh takes a click and lays a mesh, and the fourth button brings the
/// smudge with the top bar's Size and Strength sliders.
#[test]
fn the_mesh_bar_opens_generate_mesh_and_its_smudge_shows_the_sliders() {
    use tooncraft_core::chrome;
    let ctx = context();
    for (w, h) in [(1440.0, 900.0), (1024.0, 768.0)] {
        for left_handed in [false, true] {
            let at = format!("{w} wide, left-handed {left_handed}");
            let session = Session::new();
            session.add_drawing();
            let pref = tooncraft_core::SettingsControl::Pref { pref: tooncraft_core::Pref::LeftHanded };
            session.settings_toggle(pref, left_handed);
            let mut state = UiState::default();
            frames(&ctx, (w, h), 3, |ui| ui::editor(ui, &session, &mut state));
            // a stroke across the page, to lay a mesh over
            let page = session.canvas_size();
            let map = session.view_map();
            for (k, phase) in [tooncraft_core::Phase::Down, tooncraft_core::Phase::Move, tooncraft_core::Phase::Up]
                .into_iter()
                .enumerate()
            {
                let (x, y) = (page.width as f32 * (0.3 + 0.2 * k as f32), page.height as f32 * 0.5);
                session.pointer(tooncraft_core::PointerEvent {
                    id: 1,
                    phase,
                    kind: tooncraft_core::PointerKind::Pen,
                    x: map[0] * x + map[2] * y + map[4],
                    y: map[1] * x + map[3] * y + map[5],
                    pressure: 1.0,
                    radius: 0.0,
                    tilt: 0.0,
                    orientation: 0.0,
                    time: 0.02 * k as f64,
                });
            }
            session.add_effect(false, 123);
            // the quick guide adding an effect brings, put away (it covers the bar)
            for _ in 0..8 {
                session.quick_guide_skip();
            }
            let sides = tooncraft_core::appearance::editor_sides(w, left_handed);
            let button =
                |i: f32| egui::pos2(sides.tools_x + chrome::SIDE_BAR / 2.0, chrome::TOP_BAR + (i + 0.5) * 50.0);
            let click = |state: &mut UiState, p: egui::Pos2| {
                feed_at(&ctx, (w, h), click_at(p), |ui| ui::editor(ui, &session, state));
            };
            click(&mut state, button(1.0));
            assert_eq!(state.popover, Some(Popover::AddMesh), "{at}");
            let l = session.mesh_popover_looks();
            let shapes = painted(&ctx, (w, h), |ui| ui::editor(ui, &session, &mut state));
            let card = rects_in(&shapes, ui::c(ui::theme().background3))
                .into_iter()
                .map(|(_, r)| r)
                .find(|r| (r.width() - l.width).abs() < 0.5)
                .unwrap_or_else(|| panic!("{at}: no card"));
            assert!((card.height() - l.height).abs() < 0.5, "{at}: {card:?}");
            assert!(card.left() >= 0.0 && card.right() <= w && card.top() >= chrome::TOP_BAR, "{at}: {card:?}");
            let beside = if left_handed { sides.tools_x - 24.0 - card.right() } else { card.left() - 74.0 };
            assert!(beside.abs() < 0.01, "{at}: {card:?} beside the bar");
            // Generate Mesh, the last row of the card
            assert!(session.mesh_gizmo().is_none_or(|g| g.points.is_empty()));
            click(&mut state, egui::pos2(card.center().x, card.top() + 50.0 + 63.0 + 25.0));
            let laid = session.mesh_gizmo().map_or(0, |g| g.points.len());
            assert!(laid > 10, "{at}: {laid} points laid");
            assert_eq!(state.popover, Some(Popover::AddMesh), "{at}: open for another spacing");
            // the add button again closes it, and opens it; a click beside it closes it, and the next
            // picks another mode
            click(&mut state, button(1.0));
            assert_eq!(state.popover, None, "{at}");
            click(&mut state, button(1.0));
            assert_eq!(state.popover, Some(Popover::AddMesh), "{at}");
            click(&mut state, button(2.0));
            assert_eq!(state.popover, None, "{at}");
            click(&mut state, button(2.0));
            assert_eq!(state.popover, None, "{at}");
            assert!(session.mesh_bar().is_some_and(|b| b.cut) && !session.tool_state().sliders, "{at}");
            // the smudge, and its size slider
            click(&mut state, button(4.0));
            assert!(session.mesh_bar().is_some_and(|b| b.smudge) && session.tool_state().sliders, "{at}");
            let bar = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, chrome::TOP_BAR));
            let (size, _) = ui::option_rects(bar, tooncraft_core::Tool::Mesh);
            let before = session.tool_state().size;
            click(&mut state, egui::pos2(size.left() + size.width() * 0.8, size.center().y));
            let after = session.tool_state().size;
            assert!(after > 0.6 && after > before, "{at}: {before} to {after}");
        }
    }
}

#[test]
fn left_handed_the_colour_button_opens_the_colour_popover_on_the_screen_right_of_it() {
    use tooncraft_core::chrome;
    let ctx = context();
    for (w, h) in [(1440.0, 900.0), (1024.0, 600.0)] {
        for left_handed in [false, true] {
            let session = Session::new();
            let pref = tooncraft_core::SettingsControl::Pref { pref: tooncraft_core::Pref::LeftHanded };
            session.settings_toggle(pref, left_handed);
            let mut state = UiState::default();
            frames(&ctx, (w, h), 3, |ui| ui::editor(ui, &session, &mut state));
            // the colour button, first in the other bar (at the right, or the left left-handed)
            let sides = tooncraft_core::appearance::editor_sides(w, left_handed);
            let button = egui::pos2(sides.other_x + chrome::SIDE_BAR / 2.0, chrome::TOP_BAR + chrome::BUTTON / 2.0);
            feed_at(&ctx, (w, h), click_at(button), |ui| ui::editor(ui, &session, &mut state));
            assert_eq!(state.popover, Some(Popover::Colour), "{w} × {h}, left-handed {left_handed}");
            // its card (the popover's ground, 400 wide) wholly on the screen, beside the button
            let shapes = painted(&ctx, (w, h), |ui| ui::editor(ui, &session, &mut state));
            let card = rects_in(&shapes, ui::c(ui::theme().background3))
                .into_iter()
                .map(|(_, r)| r)
                .find(|r| (r.width() - tooncraft_core::colours::POPOVER_WIDTH).abs() < 0.5)
                .expect("the colour popover's card");
            assert!(card.left() >= 0.0 && card.right() <= w, "{card:?} on {w} wide, left-handed {left_handed}");
            if left_handed {
                assert!(card.left() > button.x, "{card:?} right of the button at {button:?}");
            } else {
                assert!(card.right() < button.x, "{card:?} left of the button at {button:?}");
            }
        }
    }
}

/// The wheel turned `dy` points with the pointer at `at`.
fn wheel_at(at: egui::Pos2, dy: f32) -> Vec<egui::Event> {
    vec![
        egui::Event::PointerMoved(at),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, dy),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        },
    ]
}

/// Frames on a `w` × `h` screen with `events` fed one a frame, a sixtieth of a second apart (a
/// phone's touch screen at 60 Hz).
fn feed_60(ctx: &egui::Context, (w, h): (f32, f32), events: Vec<egui::Event>, mut run: impl FnMut(&mut egui::Ui)) {
    for e in events {
        let time = CLOCK.with(|c| {
            c.set(c.get() + 1.0 / 60.0);
            c.get()
        });
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))),
            time: Some(time),
            events: vec![e],
            ..Default::default()
        };
        ctx.run_ui(raw, |ui| run(ui)).textures_delta.clear();
    }
}

/// Where Settings' row `label` is on `tab`'s page with the cards scrolled `scroll`, on a screen
/// whose cards start at `content_top` (the sheet's top and the cards' gap above them).
fn settings_row(
    session: &Session,
    tab: tooncraft_core::SettingsTab,
    label: &str,
    content_top: f32,
    scroll: f32,
) -> Option<egui::Rect> {
    let page = session.settings_page(tab);
    let gap = tooncraft_core::settings_sizes().card_gap;
    let mut y = content_top - scroll;
    for card in &page.cards {
        let mut ry = y;
        for group in &card.groups {
            ry += group.top;
            for row in &group.rows {
                if row.label == label {
                    return Some(egui::Rect::from_min_max(egui::pos2(221.0, ry), egui::pos2(600.0, ry + row.height)));
                }
                ry += row.height;
            }
        }
        y += card.height + gap;
    }
    None
}

#[test]
fn the_settings_sheet_scrolls_its_cards_tabs_and_lists_to_their_ends_at_every_size_and_scale() {
    use tooncraft_core::{Pref, SettingsControl, SettingsTab};
    let ctx = context();
    let interface = SettingsControl::Pref { pref: Pref::InterfaceSize };
    // the sheet's top (54; a wide screen's card's), the cards 11 under it, the tabs 65 under it,
    // 50 a tab and 10 after the last; a pushed list's way back 44 and 44 a row (43 and a line)
    let mut checked = 0;
    // 100 %, 150 % and 200 % in the window's least size, a small laptop's, its first size and a
    // large monitor's (an oversized interface leaves as little as 640 × 480 points)
    for size in [3u32, 6, 8] {
        for window in [(640.0, 480.0), (1024.0, 600.0), (1440.0, 900.0), (2560.0, 1440.0)] {
            let session = Session::new();
            session.settings_choose(interface, size);
            let s = ui::follow_interface_size(&ctx, &session, window, window, 1.0);
            let screen = (s.width, s.height);
            let label = format!("{size} {window:?} at {screen:?}");
            let place = tooncraft_core::settings_sheet_place(screen.0, screen.1);
            let (cards_top, tabs_top, bottom) = (place.y + 11.0, place.y + 65.0, place.y + place.height);
            let inside = |fx: f32, fy: f32| egui::pos2(place.x + place.width * fx, place.y + place.height * fy);
            let mut state = UiState::default();
            let open = |state: &mut UiState, tab: SettingsTab| {
                state.settings.open(tab, false);
                state.popover = Some(Popover::Settings);
            };
            // every tab's cards: the wheel takes them to their end (the last card's bottom 20 above
            // the screen's) and back; a drag up scrolls them as far as the finger goes
            for tab in SettingsTab::ALL {
                open(&mut state, tab);
                frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
                let most = (session.settings_page(tab).height + 20.0 - (bottom - cards_top)).max(0.0);
                let over = inside(0.7, 0.6);
                feed_at(&ctx, screen, wheel_at(over, -100_000.0), |ui| ui::editor(ui, &session, &mut state));
                frames(&ctx, screen, 30, |ui| ui::editor(ui, &session, &mut state));
                let (cards, _, _) = state.settings.scrolled();
                assert!((cards - most).abs() < 0.5, "{label} {tab:?}: {cards} of {most}");
                feed_at(&ctx, screen, wheel_at(over, 100_000.0), |ui| ui::editor(ui, &session, &mut state));
                frames(&ctx, screen, 30, |ui| ui::editor(ui, &session, &mut state));
                assert_eq!(state.settings.scrolled().0, 0.0, "{label} {tab:?}");
                feed_at(&ctx, screen, drag_events(over, over - egui::vec2(0.0, 120.0)), |ui| {
                    ui::editor(ui, &session, &mut state)
                });
                let (cards, _, _) = state.settings.scrolled();
                assert!((cards - most.min(120.0)).abs() < 0.5, "{label} {tab:?}: dragged {cards} of {most}");
                assert_eq!(state.popover, Some(Popover::Settings), "{label} {tab:?}");
                if most > 0.0 {
                    checked += 1;
                }
            }
            // the tabs' column, shorter than its tabs on a short screen: the wheel takes it to the
            // last tab, which then takes a click
            open(&mut state, SettingsTab::General);
            frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
            let count = tooncraft_core::settings_tabs().len() as f32;
            let tabs_most = (count * 50.0 + 10.0 - (bottom - tabs_top)).max(0.0);
            feed_at(&ctx, screen, wheel_at(egui::pos2(place.x + 100.0, bottom - 30.0), -10_000.0), |ui| {
                ui::editor(ui, &session, &mut state)
            });
            frames(&ctx, screen, 30, |ui| ui::editor(ui, &session, &mut state));
            let (_, tabs, _) = state.settings.scrolled();
            assert!((tabs - tabs_most).abs() < 0.5, "{label}: tabs {tabs} of {tabs_most}");
            let last = egui::pos2(place.x + 100.0, tabs_top + (count - 1.0) * 50.0 + 25.0 - tabs);
            assert!(last.y < bottom, "{label}: {last:?}");
            feed_at(&ctx, screen, click_at(last), |ui| ui::editor(ui, &session, &mut state));
            frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
            assert_eq!(session.settings_tab(), SettingsTab::Plugins, "{label}");
            // the Interface Size list (its nine sizes): scrolled to its last, which takes a click
            open(&mut state, SettingsTab::Appearance);
            state.settings.show_choices(interface);
            frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
            let list_most = (44.0 + 9.0 * 44.0 + 10.0 - (bottom - cards_top)).max(0.0);
            let over = inside(0.7, 0.6);
            feed_at(&ctx, screen, wheel_at(over, -10_000.0), |ui| ui::editor(ui, &session, &mut state));
            frames(&ctx, screen, 30, |ui| ui::editor(ui, &session, &mut state));
            let (_, _, list) = state.settings.scrolled();
            assert!((list - list_most).abs() < 0.5, "{label}: list {list} of {list_most}");
            let last = egui::pos2(over.x, cards_top - list + 44.0 + 8.0 * 44.0 + 21.5);
            assert!(last.y < bottom, "{label}: {last:?}");
            feed_at(&ctx, screen, click_at(last), |ui| ui::editor(ui, &session, &mut state));
            frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
            assert_eq!(session.interface_size_index(), 8, "{label}");
            // the cards at their top pulled down: the sheet follows and, let go 80 down, closes (a
            // wide screen's card: a click beside it closes it)
            open(&mut state, SettingsTab::General);
            frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
            if place.card {
                feed_at(&ctx, screen, click_at(egui::pos2(place.x / 2.0, screen.1 / 2.0)), |ui| {
                    ui::editor(ui, &session, &mut state)
                });
                frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
                assert_eq!(state.popover, None, "{label}: a click beside the card");
                open(&mut state, SettingsTab::General);
                frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
                feed_at(&ctx, screen, key_tap(egui::Key::Escape, egui::Modifiers::NONE), |ui| {
                    ui::editor(ui, &session, &mut state)
                });
                assert_eq!(state.popover, None, "{label}: Escape");
                continue;
            }
            let over = egui::pos2(over.x, cards_top + 40.0);
            feed_at(&ctx, screen, drag_events(over, over + egui::vec2(0.0, 60.0)), |ui| {
                ui::editor(ui, &session, &mut state)
            });
            frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
            assert_eq!(state.popover, Some(Popover::Settings), "{label}: 60 down stays");
            feed_at(&ctx, screen, drag_events(over, over + egui::vec2(0.0, 120.0)), |ui| {
                ui::editor(ui, &session, &mut state)
            });
            frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
            assert_eq!(state.popover, None, "{label}: 120 down closes");
            // and Escape closes it
            open(&mut state, SettingsTab::General);
            frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
            feed_at(&ctx, screen, key_tap(egui::Key::Escape, egui::Modifiers::NONE), |ui| {
                ui::editor(ui, &session, &mut state)
            });
            assert_eq!(state.popover, None, "{label}: Escape");
        }
    }
    ctx.options_mut(|o| o.zoom_factor = 1.0);
    // most sizes have tabs longer than the screen (8d0c3cf's wheel and drags scrolled none of them)
    assert!(checked > 40, "{checked}");
}

#[test]
fn a_settings_slider_pressed_and_dragged_up_or_down_scrolls_the_cards_and_across_moves_it() {
    use tooncraft_core::{SettingsKind, SettingsTab};
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    let screen = (640.0, 480.0);
    state.settings.open(SettingsTab::Tools, false);
    state.popover = Some(Popover::Settings);
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    let position = |session: &Session| {
        let page = session.settings_page(SettingsTab::Tools);
        let rows = page.cards.iter().flat_map(|c| c.groups.iter()).flat_map(|g| g.rows.iter());
        rows.filter(|r| r.label == "Minimum Smoothing")
            .find_map(|r| match r.kind {
                SettingsKind::Slider { position, .. } => Some(position),
                _ => None,
            })
            .unwrap()
    };
    let before = position(&session);
    // the row brought up to 150 under the screen's top by the wheel (60 more left to scroll)
    let row = settings_row(&session, SettingsTab::Tools, "Minimum Smoothing", 65.0, 0.0).unwrap();
    let most = session.settings_page(SettingsTab::Tools).height + 20.0 - (screen.1 - 65.0);
    let want = (row.top() - 150.0).clamp(0.0, most - 60.0);
    feed_at(&ctx, screen, wheel_at(egui::pos2(400.0, 300.0), -want), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 30, |ui| ui::editor(ui, &session, &mut state));
    let scrolled = state.settings.scrolled().0;
    assert!((scrolled - want).abs() < 0.5, "{scrolled} of {want}");
    let row = settings_row(&session, SettingsTab::Tools, "Minimum Smoothing", 65.0, scrolled).unwrap();
    assert!(row.top() > 65.0 && row.bottom() < screen.1, "{row:?}");
    // up: the cards scroll as far, the slider stays
    let on = egui::pos2(400.0, row.top() + 43.5);
    feed_at(&ctx, screen, drag_events(on, on - egui::vec2(0.0, 60.0)), |ui| ui::editor(ui, &session, &mut state));
    let (dragged, _, _) = state.settings.scrolled();
    assert!((dragged - scrolled - 60.0).abs() < 0.5, "{dragged} from {scrolled}");
    assert_eq!(position(&session), before);
    // across: it follows the finger
    let row =
        settings_row(&session, SettingsTab::Tools, "Minimum Smoothing", 65.0, state.settings.scrolled().0).unwrap();
    let on = egui::pos2(300.0, row.top() + 43.5);
    feed_at(&ctx, screen, drag_events(on, on + egui::vec2(150.0, 0.0)), |ui| ui::editor(ui, &session, &mut state));
    assert!(position(&session) > before + 0.2, "{} from {before}", position(&session));
}

#[test]
fn the_export_pages_cards_scroll_under_the_wheel() {
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    let screen = (640.0, 480.0);
    state.export.open(&session);
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    // over the cards' column (left of the preview), down: they go up (8d0c3cf's stayed at 0)
    feed_at(&ctx, screen, wheel_at(egui::pos2(150.0, 300.0), -100_000.0), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 30, |ui| ui::editor(ui, &session, &mut state));
    assert!(state.export.scrolled() > 50.0, "{}", state.export.scrolled());
}

#[test]
fn a_grip_dragged_as_the_testers_phone_did_retimes_with_the_finger_until_it_lifts() {
    use tooncraft_core::chrome;
    // the recording (8d0c3cf, a phone 1604 × 720 pixels at 1.26 a unit, 60 Hz): a drawing on
    // frames 1-3, its end grip pressed 7 inside its end and dragged out to frame 7, back to frame 3
    // and out again, let go over frame 4; 8d0c3cf's Android timeline lengthened it once (3 to 4)
    let ctx = context();
    let session = Session::new();
    session.set_timeline_expanded(true);
    let screen = (1604.0 / 1.26, 720.0 / 1.26);
    let mut state = UiState::default();
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    session.extend_drawing();
    session.extend_drawing();
    session.go_to_frame(1);
    let tl = session.timeline();
    let length = |s: &Session| s.timeline().rows[0].cells.iter().find(|c| c.start == 1).map_or(0, |c| c.length);
    assert_eq!(length(&session), 3);
    let markers = !tl.markers.is_empty();
    let h =
        chrome::timeline_height_dragged(tl.rows.len() as u32 + 1, 0, markers, tl.expanded, tl.dragged_height, screen.1);
    let y = screen.1 - h + chrome::TIMELINE_HEADER + chrome::markers::ruler_height(markers) + 37.0;
    // the recording is 1070 pixels across for the screen's 1604, 30 a second (played at 60)
    let track: [f32; 52] = [
        381.0, 381.0, 381.0, 380.0, 384.0, 414.0, 457.0, 468.0, 480.0, 484.0, 484.0, 476.0, 458.0, 430.0, 405.0, 385.0,
        381.0, 376.0, 368.0, 370.0, 400.0, 417.0, 467.0, 476.0, 500.0, 506.0, 517.0, 525.0, 529.0, 531.0, 533.0, 540.0,
        547.0, 559.0, 589.0, 607.0, 600.0, 588.0, 553.0, 523.0, 498.0, 472.0, 447.0, 429.0, 424.0, 420.0, 420.0, 420.0,
        420.0, 420.0, 420.0, 420.0,
    ];
    let at = |v: f32| egui::pos2(v * (1604.0 / 1070.0) / 1.26, y);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let first = at(track[0]);
    feed_60(&ctx, screen, vec![egui::Event::PointerMoved(first), button(first, true)], |ui| {
        ui::editor(ui, &session, &mut state)
    });
    let mut seen: Vec<u32> = Vec::new();
    for pair in track.windows(2) {
        for v in [(pair[0] + pair[1]) / 2.0, pair[1]] {
            feed_60(&ctx, screen, vec![egui::Event::PointerMoved(at(v))], |ui| ui::editor(ui, &session, &mut state));
            let n = length(&session);
            if seen.last() != Some(&n) {
                seen.push(n);
            }
        }
    }
    let last = at(track[track.len() - 1]);
    feed_60(&ctx, screen, vec![button(last, false)], |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(seen, vec![3, 4, 3, 2, 3, 4, 5, 6, 5, 4, 3]);
    assert_eq!(state.timeline_scroll, 0.0);
    assert_eq!(length(&session), 3);
}

#[test]
fn a_drawing_held_at_the_timelines_right_side_scrolls_to_the_end_and_stays_responsive() {
    use tooncraft_core::chrome;
    // the tester's freeze: a drawing lifted, dragged to the far right and held there scrolled the
    // timeline on and on, faster and faster, until it went blank and stopped answering. Held 12 s at
    // 60 frames a second: the frames stop at the content's end, every frame drawn quickly
    let ctx = context();
    let session = Session::new();
    session.set_timeline_expanded(true);
    let screen = (1604.0 / 1.26, 720.0 / 1.26);
    let mut state = UiState::default();
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    session.go_to_frame(1);
    let tl = session.timeline();
    let markers = !tl.markers.is_empty();
    let h =
        chrome::timeline_height_dragged(tl.rows.len() as u32 + 1, 0, markers, tl.expanded, tl.dragged_height, screen.1);
    let y = screen.1 - h + chrome::TIMELINE_HEADER + chrome::markers::ruler_height(markers) + 25.0;
    let on_drawing = egui::pos2(chrome::LAYER_COLUMN + chrome::frame_x(1, tl.frame_width, 0.0) + 20.0, y);
    let edge = egui::pos2(screen.0 - 10.0, y);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let run = |state: &mut UiState, events: Vec<egui::Event>| {
        feed_60(&ctx, screen, events, |ui| ui::editor(ui, &session, state))
    };
    run(&mut state, vec![egui::Event::PointerMoved(on_drawing), button(on_drawing, true)]);
    // held still past the hold: it lifts; then to the right side
    run(&mut state, (0..40).map(|_| egui::Event::PointerMoved(on_drawing)).collect());
    let steps: Vec<egui::Event> =
        (1..=20).map(|i| egui::Event::PointerMoved(on_drawing + (edge - on_drawing) * (i as f32 / 20.0))).collect();
    run(&mut state, steps);
    let most = session.timeline_scroll_most(tl.frame_width, screen.0 - chrome::LAYER_COLUMN);
    assert!(most > 0.0 && most < 100_000.0, "{most}");
    let mut slowest = 0.0f64;
    let (mut scrolls, mut drawn) = (Vec::new(), Vec::new());
    for _ in 0..720 {
        let started = std::time::Instant::now();
        let time = CLOCK.with(|c| {
            c.set(c.get() + 1.0 / 60.0);
            c.get()
        });
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(screen.0, screen.1))),
            time: Some(time),
            events: vec![egui::Event::PointerMoved(edge)],
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| ui::editor(ui, &session, &mut state));
        out.textures_delta.clear();
        slowest = slowest.max(started.elapsed().as_secs_f64());
        scrolls.push(state.timeline_scroll);
        drawn.push(out.shapes.len());
    }
    // (the frames' width as laid out can differ from the window's by a hundredth)
    assert!(scrolls.iter().all(|s| s.is_finite() && *s <= most + 0.05), "{:?}", scrolls.last());
    // it got there and stayed: the last 2 s all at the end
    assert!(scrolls[600..].iter().all(|s| (s - most).abs() < 0.05), "{:?} of {most}", scrolls.last());
    assert!(slowest < 1.0, "a frame took {slowest} s");
    // what each frame draws stays about as much the whole hold (it never piles up), and the same
    // every frame once it rests at the end
    let first = drawn[0].max(1);
    assert!(drawn.iter().all(|n| *n <= 2 * first), "{first} then up to {:?}", drawn.iter().max());
    assert!(drawn[600..].iter().all(|n| *n == drawn[600]), "{:?}", &drawn[600..610]);
    // nothing changed while held; let go, it lands inside the content
    assert_eq!(session.timeline().length, tl.length);
    run(&mut state, vec![button(edge, false)]);
    let landed = session.timeline().rows[0].cells.iter().map(|c| c.start).max().unwrap_or(0);
    assert!(landed > 1 && landed <= tl.length + 40 + 20, "{landed}");
    // scrolled with the wheel far past the end: still the end
    run(
        &mut state,
        vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(-1e9, 0.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
        }],
    );
    run(&mut state, (0..10).map(|_| egui::Event::PointerMoved(egui::pos2(screen.0 / 2.0, y))).collect());
    assert!(
        state.timeline_scroll.is_finite()
            && state.timeline_scroll
                <= session.timeline_scroll_most(tl.frame_width, screen.0 - chrome::LAYER_COLUMN) + 0.05
    );
}

#[test]
fn the_timeline_keeps_the_current_frame_in_view_as_it_steps_and_jumps() {
    use tooncraft_core::chrome;
    // the tester's report: Next Frame and the end button took the playhead out of the frames' view
    let ctx = context();
    let session = Session::new();
    session.set_timeline_expanded(true);
    let screen = (1024.0, 768.0);
    let mut state = UiState::default();
    // a drawing 120 frames long
    for _ in 0..119 {
        session.extend_drawing();
    }
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let width = screen.0 - chrome::LAYER_COLUMN;
    let shows = |state: &UiState| {
        let tl = session.timeline();
        let b = chrome::current_frame_box(
            chrome::frame_x(tl.frame, tl.frame_width, state.timeline_scroll),
            tl.frame_width,
            0.0,
        );
        b.x + b.width > 0.0 && b.x < width
    };
    let (mut pages, mut last) = (0, state.timeline_scroll);
    for _ in 0..60 {
        session.next_frame();
        frames(&ctx, screen, 1, |ui| ui::editor(ui, &session, &mut state));
        assert!(shows(&state), "frame {} out of view at {}", session.timeline().frame, state.timeline_scroll);
        if state.timeline_scroll != last {
            pages += 1;
            last = state.timeline_scroll;
        }
    }
    assert_eq!(session.timeline().frame, 61);
    // paged a screenful at a time (about ten frames of 80 in 939), never a frame at a time
    assert!((4..=6).contains(&pages), "{pages}");
    // the end button, then the start button
    session.fast_forward();
    frames(&ctx, screen, 1, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(session.timeline().frame, 120);
    assert!(shows(&state), "{}", state.timeline_scroll);
    session.fast_reverse();
    frames(&ctx, screen, 1, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!((session.timeline().frame, state.timeline_scroll), (1, 0.0));
    // scrolled away by hand, the playhead out of view: the frames stay where they were put
    state.timeline_scroll = 3000.0;
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.timeline_scroll, 3000.0);
}

#[test]
fn the_wheel_over_the_easing_popover_scrolls_its_list_never_the_timeline_behind_it() {
    use tooncraft_core::chrome;
    // the tester's report: wheeling through the easing curves scrolled the timeline behind them too
    let ctx = context();
    let session = Session::new();
    session.set_timeline_expanded(true);
    let screen = (1440.0, 900.0);
    let mut state = UiState::default();
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    // a stroke held 31 frames with two opacity keys, the second picked (as the easing snapshot)
    feed_60(&ctx, screen, drag_events(egui::pos2(500.0, 200.0), egui::pos2(800.0, 260.0)), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    for _ in 0..30 {
        session.extend_drawing();
    }
    session.set_keyframe_mode(true);
    session.pick_key_row(Some(3));
    session.go_to_frame(2);
    session.add_keyframe();
    session.go_to_frame(5);
    session.add_keyframe();
    assert!(session.pick_key(3, 5), "the key picked");
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let wheel = |at: egui::Pos2| {
        vec![
            egui::Event::PointerMoved(at),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -240.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    };
    let settle = |ctx: &egui::Context, state: &mut UiState, at: egui::Pos2| {
        feed_60(ctx, screen, (0..20).map(|_| egui::Event::PointerMoved(at)).collect(), |ui| {
            ui::editor(ui, &session, state)
        });
    };
    // the card: above the curves button at the timeline's bottom, 718 wide (a curve with a graph)
    let anchor = egui::pos2(chrome::CURVES_X + 22.0, screen.1 - chrome::TIMELINE_BOTTOM);
    let top = anchor.y - 14.0 - 321.0;
    let over_list = egui::pos2(10.0 + 14.0 + 60.0, top + 52.0 + 120.0);
    let over_graph = egui::pos2(10.0 + 148.0 + 150.0, top + 120.0);
    // the timeline's frames reach under the graph (the cells start right of the layer column)
    assert!(over_graph.x > chrome::LAYER_COLUMN);
    // first, with no popover: the wheel over the same spot scrolls the timeline (so the test sees it)
    let before = (state.timeline_scroll, state.timeline_vscroll);
    feed_60(&ctx, screen, wheel(over_graph), |ui| ui::editor(ui, &session, &mut state));
    settle(&ctx, &mut state, over_graph);
    assert_ne!((state.timeline_scroll, state.timeline_vscroll), before, "the wheel reaches the timeline");
    state.timeline_scroll = 0.0;
    state.timeline_vscroll = 0.0;
    // the popover open over it
    session.set_easing_kind(1);
    state.popover = Some(Popover::Easing);
    state.popover_anchor = anchor;
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, Some(Popover::Easing), "the popover shows the picked key's curve");
    for at in [over_list, over_graph] {
        feed_60(&ctx, screen, wheel(at), |ui| ui::editor(ui, &session, &mut state));
        settle(&ctx, &mut state, at);
        assert_eq!((state.timeline_scroll, state.timeline_vscroll), (0.0, 0.0), "{at:?}");
        assert_eq!(state.popover, Some(Popover::Easing));
    }
    // nor does a drag or a tap on the card's blank parts (its title's row, its bottom edge) reach
    // the timeline's frames, header or the canvas under it
    let tl = session.timeline();
    let layers = session.drawing_layers();
    for (a, b) in [
        (egui::pos2(260.0, top + 26.0), egui::pos2(520.0, top + 30.0)),
        (egui::pos2(10.0 + 148.0 + 20.0, top + 318.0), egui::pos2(10.0 + 148.0 + 300.0, top + 318.0)),
    ] {
        feed_60(&ctx, screen, drag_events(a, b), |ui| ui::editor(ui, &session, &mut state));
        feed_60(&ctx, screen, click_at(a), |ui| ui::editor(ui, &session, &mut state));
        settle(&ctx, &mut state, b);
        assert_eq!(state.popover, Some(Popover::Easing), "{a:?}");
        assert_eq!((state.timeline_scroll, state.timeline_vscroll, state.header_scroll), (0.0, 0.0, 0.0), "{a:?}");
        assert_eq!(session.timeline(), tl, "{a:?}");
        assert_eq!(session.drawing_layers(), layers, "{a:?}");
    }
}

#[test]
fn a_kind_picked_on_the_easing_popover_over_the_timelines_rows_keeps_the_popover_open() {
    use tooncraft_core::chrome;
    // the tester's report: picking a curve over the selected row opened the row's menu instead
    let ctx = context();
    let session = Session::new();
    session.set_timeline_expanded(true);
    let screen = (1440.0, 900.0);
    let mut state = UiState::default();
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    feed_60(&ctx, screen, drag_events(egui::pos2(500.0, 200.0), egui::pos2(800.0, 260.0)), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    for _ in 0..30 {
        session.extend_drawing();
    }
    session.set_keyframe_mode(true);
    session.pick_key_row(Some(3));
    session.go_to_frame(2);
    session.add_keyframe();
    session.go_to_frame(5);
    session.add_keyframe();
    assert!(session.pick_key(3, 5), "the key picked");
    session.set_easing_kind(1);
    state.popover = Some(Popover::Easing);
    state.popover_anchor = egui::pos2(chrome::CURVES_X + 22.0, screen.1 - chrome::TIMELINE_BOTTOM);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let top = state.popover_anchor.y - 14.0 - 321.0;
    // every kind in view, each over the layer column (the selected row's header among them)
    let rows = session.timeline().rows.len();
    for i in [2_u32, 3, 4, 5, 6, 7, 0] {
        let at = egui::pos2(10.0 + 14.0 + 60.0, top + 52.0 + 15.0 + i as f32 * 30.0);
        assert!(at.x < chrome::LAYER_COLUMN);
        feed_60(&ctx, screen, click_at(at), |ui| ui::editor(ui, &session, &mut state));
        frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
        assert_eq!(state.popover, Some(Popover::Easing), "kind {i}");
        assert_eq!(session.easing().map(|v| v.kind), Some(i));
        assert_eq!(session.timeline().rows.len(), rows);
    }
}

#[test]
fn a_press_on_the_easing_popovers_graph_or_card_over_the_timelines_rows_never_selects_a_layer() {
    use tooncraft_core::chrome;
    // the tester's report (#43): pressing a key's graph selected the layer under it instead
    let ctx = context();
    let session = Session::new();
    session.set_timeline_expanded(true);
    let screen = (1440.0, 900.0);
    let mut state = UiState::default();
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    feed_60(&ctx, screen, drag_events(egui::pos2(500.0, 200.0), egui::pos2(800.0, 260.0)), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    for _ in 0..30 {
        session.extend_drawing();
    }
    session.set_keyframe_mode(true);
    session.pick_key_row(Some(3));
    session.go_to_frame(2);
    session.add_keyframe();
    session.go_to_frame(5);
    session.add_keyframe();
    assert!(session.pick_key(3, 5), "the key picked");
    session.set_easing_kind(1);
    state.popover = Some(Popover::Easing);
    state.popover_anchor = egui::pos2(chrome::CURVES_X + 22.0, screen.1 - chrome::TIMELINE_BOTTOM);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    // the card, 718 wide (a curve with a graph) centred on the curves button, 321 tall above it
    let top = state.popover_anchor.y - 14.0 - 321.0;
    let left = state.popover_anchor.x - 718.0 / 2.0;
    let graph = egui::Rect::from_min_size(egui::pos2(left + 148.0 + 63.0, top + 34.0), egui::vec2(212.0, 212.0));
    let tl = session.timeline();
    let layers = session.drawing_layers();
    let mut spots = vec![
        // the graph: its middle, its corners, beside its curve
        graph.center(),
        graph.min + egui::vec2(6.0, 6.0),
        graph.max - egui::vec2(6.0, 6.0),
        egui::pos2(graph.left() + 20.0, graph.bottom() - 30.0),
        egui::pos2(graph.right() - 20.0, graph.top() + 30.0),
    ];
    // and the card's blank parts over the layer column: its title's row, its left edge, between
    // the kinds and the graph, under the kinds
    spots.extend([
        egui::pos2(left + 40.0, top + 20.0),
        egui::pos2(left + 5.0, top + 160.0),
        egui::pos2(left + 175.0, top + 80.0),
        egui::pos2(left + 175.0, top + 240.0),
        egui::pos2(left + 60.0, top + 316.0),
    ]);
    for at in spots {
        feed_60(&ctx, screen, click_at(at), |ui| ui::editor(ui, &session, &mut state));
        frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
        assert_eq!(state.popover, Some(Popover::Easing), "{at:?}");
        assert_eq!(session.easing().map(|v| v.kind), Some(1), "{at:?}");
        assert_eq!(session.timeline(), tl, "the selected layer stays: {at:?}");
        assert_eq!(session.drawing_layers(), layers, "{at:?}");
    }
    // nor does a drag across the graph
    feed_60(&ctx, screen, drag_events(graph.center(), graph.center() + egui::vec2(60.0, -40.0)), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, Some(Popover::Easing));
    assert_eq!(session.timeline(), tl);
}

/// The text of the brush editor's row `control`, and a point on its value (written at the row's
/// right, over its slider's touches).
fn editor_slider(session: &Session, width: f32, control: tooncraft_core::Control) -> Option<(String, egui::Pos2)> {
    let s = tooncraft_core::brush_sizes();
    let l = tooncraft_core::brush_editor_layout(width, 900.0);
    let mut y = l.settings_top + s.content_top;
    for card in session.brush_editor_cards() {
        let mut ry = y + s.card_pad + if card.title.is_some() { s.card_title } else { 0.0 };
        for row in &card.rows {
            if row.control == control
                && let tooncraft_core::RowKind::Slider { text, .. } = &row.kind
            {
                return Some((text.clone(), egui::pos2(l.card_x + l.card_width - s.card_inset - 20.0, ry + 22.0)));
            }
            ry += row.height;
        }
        y += card.height + s.card_gap;
    }
    None
}

#[test]
fn a_brush_editor_sliders_value_types_all_chosen_and_enter_keeps_it_in_its_units() {
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    let screen = (1440.0, 900.0);
    assert!(session.open_brush_editor());
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let spacing = tooncraft_core::Control::Number { index: 0 };
    let (before, at) = editor_slider(&session, screen.0, spacing).expect("the spacing row");
    let typing = |ctx: &egui::Context| ctx.memory(|m| m.focused().is_some());
    let enter = || key_tap(egui::Key::Enter, egui::Modifiers::NONE);
    let text = |t: &str| vec![egui::Event::Text(t.into())];
    // a tap on the value opens it for typing and leaves the slider where it was
    feed_60(&ctx, screen, click_at(at), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert!(typing(&ctx), "the value took the keyboard");
    assert_eq!(editor_slider(&session, screen.0, spacing).map(|v| v.0), Some(before.clone()));
    // all of it chosen: what is typed replaces it, read in its units (a percentage)
    feed(&ctx, [text("30"), enter()].concat(), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(editor_slider(&session, screen.0, spacing).map(|v| v.0).as_deref(), Some("30%"), "was {before}");
    assert!(!typing(&ctx));
    // Escape leaves it
    feed_60(&ctx, screen, click_at(at), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    feed(&ctx, [text("80"), key_tap(egui::Key::Escape, egui::Modifiers::NONE)].concat(), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(editor_slider(&session, screen.0, spacing).map(|v| v.0).as_deref(), Some("30%"));
    // a press on the track still sets the slider
    feed_60(&ctx, screen, click_at(at + egui::vec2(-200.0, 21.5)), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert_ne!(editor_slider(&session, screen.0, spacing).map(|v| v.0).as_deref(), Some("30%"));
    session.close_brush_editor(false);
}

#[test]
fn an_inspector_sliders_value_types_all_chosen_and_enter_keeps_it_in_its_units() {
    use tooncraft_core::chrome::cards::{SLIDER_TRACK_MIDDLE, SLIDER_VALUE_MIDDLE};
    let ctx = context();
    let session = Session::new();
    for kind in [100, 101, 128] {
        session.add_effect(false, kind);
    }
    session.select_effect(None);
    let mut state = UiState::default();
    state.properties_open = true;
    let screen = (1440.0, 600.0);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    for _ in 0..8 {
        if session.quick_guide(screen.0, screen.1).is_none() {
            break;
        }
        session.quick_guide_skip();
    }
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let shapes = painted(&ctx, screen, |ui| ui::editor(ui, &session, &mut state));
    let track = rects_in(&shapes, ui::c(ui::theme().card_track))
        .into_iter()
        .map(|(_, r)| r)
        .find(|r| r.left() > 1000.0 && r.top() > 60.0)
        .expect("the opacity slider");
    let opacity = |s: &Session| s.drawing_layer_opacity().unwrap_or(-1.0);
    assert_eq!(opacity(&session), 1.0);
    let typing = |ctx: &egui::Context| ctx.memory(|m| m.focused().is_some());
    let enter = || key_tap(egui::Key::Enter, egui::Modifiers::NONE);
    let text = |t: &str| vec![egui::Event::Text(t.into())];
    // its value ("100%") written at the track's right end, above it
    let at = egui::pos2(track.right() - 15.0, track.center().y - (SLIDER_TRACK_MIDDLE - SLIDER_VALUE_MIDDLE));
    feed_60(&ctx, screen, click_at(at), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert!(typing(&ctx), "the value took the keyboard");
    assert_eq!(opacity(&session), 1.0, "the press left the slider alone");
    // all of it chosen: what is typed replaces it (it once went on after it: "100%30")
    feed(&ctx, [text("30"), enter()].concat(), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert!((opacity(&session) - 0.3).abs() < 1e-3, "{}", opacity(&session));
    assert!(!typing(&ctx));
    // and again, the second time it opens
    feed_60(&ctx, screen, click_at(at), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    feed(&ctx, [text("55"), enter()].concat(), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert!((opacity(&session) - 0.55).abs() < 1e-3, "{}", opacity(&session));
}

#[test]
fn an_easing_cards_value_types_all_chosen_and_enter_keeps_it_in_its_units() {
    use tooncraft_core::chrome;
    let ctx = context();
    let session = Session::new();
    session.set_timeline_expanded(true);
    let screen = (1440.0, 900.0);
    let mut state = UiState::default();
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    feed_60(&ctx, screen, drag_events(egui::pos2(500.0, 200.0), egui::pos2(800.0, 260.0)), |ui| {
        ui::editor(ui, &session, &mut state)
    });
    for _ in 0..30 {
        session.extend_drawing();
    }
    session.set_keyframe_mode(true);
    session.pick_key_row(Some(3));
    session.go_to_frame(2);
    session.add_keyframe();
    session.go_to_frame(5);
    session.add_keyframe();
    assert!(session.pick_key(3, 5), "the key picked");
    let bounce = tooncraft_core::easing_kinds().iter().position(|k| k == "Bounce").expect("Bounce") as u32;
    session.set_easing_kind(bounce);
    state.popover = Some(Popover::Easing);
    state.popover_anchor = egui::pos2(chrome::CURVES_X + 22.0, screen.1 - chrome::TIMELINE_BOTTOM);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    // the card (as the popover lays it out) and its Bounciness row's value
    let view = session.easing().expect("a key's curve");
    let looks = tooncraft_core::easing_looks(&view);
    let width = 148.0 + if view.has_graph { 335.0 } else { 0.0 } + 235.0;
    let left = (state.popover_anchor.x - width / 2.0).clamp(10.0, (screen.0 - 10.0 - width).max(10.0));
    let top = state.popover_anchor.y - 321.0 - 14.0;
    let card_left = left + width - 235.0 + looks.card_x;
    let row = top + looks.card_top + 14.0 + if view.has_intensity { 56.0 } else { 0.0 };
    let at = egui::pos2(card_left + looks.card_width - 13.5 - 20.0, row + 8.0);
    let before = view.bounciness;
    let typing = |ctx: &egui::Context| ctx.memory(|m| m.focused().is_some());
    feed_60(&ctx, screen, click_at(at), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert!(typing(&ctx), "the value took the keyboard");
    assert_eq!(session.easing().map(|v| v.bounciness), Some(before), "the press left the slider alone");
    let typed = [vec![egui::Event::Text("40".into())], key_tap(egui::Key::Enter, egui::Modifiers::NONE)].concat();
    feed(&ctx, typed, |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    let v = session.easing().expect("a key's curve");
    assert!((v.bounciness - 0.4).abs() < 1e-6, "{} (was {before})", v.bounciness);
    assert_eq!(state.popover, Some(Popover::Easing));
    assert!(!typing(&ctx));
}

#[test]
fn a_press_on_a_card_over_a_docked_list_reaches_none_of_its_rows_however_much_of_it_the_card_covers() {
    use tooncraft_core::LayerList;
    // a list on no card (the docked layers panel's) under a card over its middle: the card's
    // presses are its own (the list once took them as if the card were its own)
    let ctx = context();
    let session = Session::new();
    // the current drawing's own layers (the Layers panel's), three more than it began with
    for _ in 0..3 {
        session.add_drawing_layer();
    }
    let n = session.drawing_layers().len();
    assert!(n >= 3, "{n}");
    let screen = (1440.0, 900.0);
    let mut state = UiState::default();
    let origin = egui::pos2(1140.0, 100.0);
    let area = crate::reorder::ListArea {
        list: LayerList::DrawingLayers,
        origin,
        width: 300.0,
        visible: 50.0 * n as f32,
        scrolled: 0.0,
    };
    let rows: Vec<Option<egui::Rect>> = (0..n)
        .map(|i| Some(egui::Rect::from_min_size(origin + egui::vec2(0.0, 50.0 * i as f32), egui::vec2(300.0, 50.0))))
        .collect();
    let card = egui::Rect::from_min_max(egui::pos2(900.0, 80.0), egui::pos2(1430.0, 120.0 + 50.0 * n as f32));
    let at = origin + egui::vec2(150.0, 25.0);
    let mut tap = |card: Option<egui::Rect>| {
        let mut tapped = Vec::new();
        let mut events = vec![egui::Event::PointerMoved(at)];
        events.extend(click_at(at));
        feed_60(&ctx, screen, events, |ui| {
            if let Some(card) = card {
                crate::menu_guard::beside(ui, card);
            }
            tapped.extend(area.input(ui, &session, &mut state, &rows, &[]));
        });
        frames(&ctx, screen, 2, |_| {});
        tapped
    };
    // with no card, the tap reaches the row (so the test sees it)
    assert_eq!(tap(None), vec![0]);
    // the card over the list's middle and the row: the row never hears the press
    assert!(card.contains(origin + egui::vec2(150.0, 25.0 * n as f32)) && card.contains(at));
    assert_eq!(tap(Some(card)), Vec::<usize>::new());
}

#[test]
fn the_new_project_sheet_fits_short_and_narrow_windows_scrolling_its_rows_to_reach_every_preset_and_create() {
    use tooncraft_core::projects as pj;
    let dir = std::env::temp_dir().join(format!("tooncraft-sheet-fit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let library = ProjectLibrary::new(dir.to_string_lossy().into_owned());
    let ctx = context();
    // a desktop window 480 tall, the tester's phone in landscape (1273 x 571), a window too narrow
    // for the card (filled), and the window's first size (as measured: nothing scrolls)
    for (n, screen) in [(640.0, 480.0), (1273.0, 571.0), (420.0, 700.0), (1440.0, 900.0)].into_iter().enumerate() {
        let (w, h) = screen;
        let f = pj::sheet_frame(w, h, 0.0);
        let mut st = crate::projects::ProjectsUi::default();
        st.sheet = Some(crate::projects::Sheet::new(library.recent_configs()));
        let show = |ctx: &egui::Context, st: &mut crate::projects::ProjectsUi, events: Vec<egui::Event>| {
            feed_at(ctx, screen, events, |ui| {
                crate::projects::show(ui, &library, st);
            });
        };
        show(&ctx, &mut st, vec![egui::Event::PointerMoved(egui::pos2(1.0, 1.0)); 3]);
        let scroll = |st: &crate::projects::ProjectsUi| st.sheet.as_ref().map_or(-1.0, |s| s.scroll);
        let (x0, inner) = (f.left + pj::SHEET_PAD, f.inner);
        let create = egui::pos2(x0 + inner - 40.0, f.top + f.buttons_top + pj::BUTTON_HEIGHT / 2.0);
        // Create lies on the screen, above its bottom
        assert!(create.y + pj::BUTTON_HEIGHT / 2.0 <= h, "{screen:?}: Create at {create:?}");
        let middle = egui::pos2(f.left + f.width / 2.0, f.top + 100.0);
        // the wheel scrolls the rows to their end and back, kept within
        show(&ctx, &mut st, wheel_at(middle, -900.0));
        show(&ctx, &mut st, vec![egui::Event::PointerMoved(middle); 30]);
        assert_eq!(scroll(&st), f.scroll_most, "{screen:?}");
        show(&ctx, &mut st, wheel_at(middle, 900.0));
        show(&ctx, &mut st, vec![egui::Event::PointerMoved(middle); 30]);
        assert_eq!(scroll(&st), 0.0, "{screen:?}");
        if f.scroll_most > 0.0 {
            // a press on the rows dragged up 60 scrolls them 60 (the first 10 deciding the way)
            let from = egui::pos2(f.left + f.width / 2.0, f.top + pj::WORKFLOW_MID);
            show(&ctx, &mut st, drag_events(from, from - egui::vec2(0.0, 60.0)));
            assert!((scroll(&st) - 60.0f32.min(f.scroll_most)).abs() < 0.01, "{screen:?}: {}", scroll(&st));
            show(&ctx, &mut st, drag_events(from, from + egui::vec2(0.0, 200.0)));
            assert_eq!(scroll(&st), 0.0);
            // one begun on the FPS slider going up or down scrolls too, the rate kept; across, it
            // moves the rate; a tap sets it there
            let track_y = f.top + pj::FPS_TRACK_Y;
            let on_slider = egui::pos2(x0 + inner * 0.25, track_y);
            show(&ctx, &mut st, drag_events(on_slider, on_slider - egui::vec2(0.0, 40.0)));
            let sheet = st.sheet.as_ref().unwrap();
            // (the second step of six tells the way, and the rows follow from the first)
            assert_eq!((sheet.fps, (sheet.scroll - (40.0f32 / 1.2).min(f.scroll_most)).abs() < 0.01), (24, true));
            show(&ctx, &mut st, drag_events(from, from + egui::vec2(0.0, 200.0)));
            show(&ctx, &mut st, drag_events(on_slider, egui::pos2(x0 + inner, track_y + 3.0)));
            assert_eq!((st.sheet.as_ref().unwrap().fps, scroll(&st)), (60, 0.0));
            show(&ctx, &mut st, click_at(egui::pos2(x0 + 0.5, track_y)));
            assert_eq!(st.sheet.as_ref().unwrap().fps, 1);
        }
        // scrolled to the end: the last preset (2048 x 2048) takes a click, then Create makes it
        show(&ctx, &mut st, wheel_at(middle, -900.0));
        show(&ctx, &mut st, vec![egui::Event::PointerMoved(middle); 30]);
        let last = egui::pos2(
            x0 + pj::CHIP_TEXT_X + 5.0,
            f.top + pj::CHIPS_TOP + 3.0 * pj::CHIP_PITCH + pj::CHIP_HEIGHT / 2.0 - f.scroll_most,
        );
        assert!(last.y < f.top + f.rows_bottom, "{screen:?}: the last chip at {last:?} under the backing");
        show(&ctx, &mut st, click_at(last));
        assert_eq!(st.sheet.as_ref().map(|s| (s.width.as_str(), s.height.as_str())), Some(("2048", "2048")));
        let before = library.view().items.len();
        show(&ctx, &mut st, click_at(create));
        assert!(st.sheet.is_none(), "{screen:?}: Create closed the sheet");
        assert_eq!(library.view().items.len(), before + 1, "{screen:?}: a project made ({n})");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// On a short window the row menu opens right of the row's header and stays on the window, so its
/// first item, Rename, takes a click at once (it ran off the window's top, opened above the row).
/// Taller than the window, it fits it and its rows scroll, so its last items take clicks too (they
/// ran past the window's bottom), and it opens at its top again each time.
#[test]
fn on_a_short_window_the_row_menu_opens_beside_its_row_and_rename_takes_a_click() {
    use tooncraft_core::RowAction;
    use tooncraft_core::chrome;
    let ctx = context();
    let session = Session::new();
    session.set_timeline_expanded(true);
    let mut state = UiState::default();
    let screen = (900.0, 570.0);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let tl = session.timeline();
    let h = chrome::timeline_height_dragged(tl.rows.len() as u32 + 1, 0, false, true, None, screen.1);
    let rows_top = screen.1 - h + chrome::TIMELINE_HEADER + chrome::markers::ruler_height(false);
    // the selected row's header: a click opens its menu
    let header = egui::pos2(60.0, rows_top + 25.0);
    let open = |state: &mut UiState| {
        feed_at(&ctx, screen, click_at(header), |ui| ui::editor(ui, &session, state));
        assert_eq!(state.popover, Some(Popover::RowMenu));
        frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, state));
    };
    open(&mut state);
    // where the core lays it: right of the header, wholly on the window within its margins
    let groups = session.row_menu(state.menu_row as u32);
    let rows: usize = groups.iter().map(Vec::len).sum();
    let height = 16.0 + rows as f32 * 38.0 + groups.len().saturating_sub(1) as f32 * 9.0;
    let source = tooncraft_core::alert::Bounds { x: 0.0, y: rows_top, width: chrome::LAYER_COLUMN, height: 50.0 };
    let m = chrome::timeline_menu(chrome::TimelineMenuKind::Row, source, 230.0, height, screen.0, screen.1);
    assert!(m.card.x >= chrome::LAYER_COLUMN && m.card.y >= chrome::POPOVER_MARGIN, "{m:?}");
    assert!(m.card.bottom() <= screen.1 - chrome::POPOVER_MARGIN, "{m:?}");
    assert_eq!(m.arrow, chrome::ArrowPoints::Left);
    // the menu is taller than this window: the rows scroll by what the card can't show
    let hidden = height - m.card.height;
    assert!(hidden > 0.0, "{height} against {m:?}");
    let first: Vec<RowAction> = groups.first().cloned().unwrap_or_default();
    assert_eq!(first.get(..2), Some(&[RowAction::Rename, RowAction::Lock][..]));
    // scrolled to their end: the second row, Lock, is where it was less what scrolled, and takes a
    // click (the menu closes and the row is locked)
    let middle = egui::pos2(m.card.x + 100.0, m.card.y + m.card.height / 2.0);
    feed_at(&ctx, screen, wheel_at(middle, -900.0), |ui| ui::editor(ui, &session, &mut state));
    feed_at(&ctx, screen, vec![egui::Event::PointerMoved(middle); 30], |ui| ui::editor(ui, &session, &mut state));
    let lock = egui::pos2(m.card.x + 100.0, m.card.y + 8.0 + 38.0 + 19.0 - hidden);
    assert!(lock.y > m.card.y, "{lock:?} {m:?}");
    feed_at(&ctx, screen, click_at(lock), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, None);
    let row = session.timeline().rows.into_iter().find(|r| r.index as usize == state.menu_row);
    assert!(row.is_some_and(|r| r.locked), "the scrolled menu's Lock took the click");
    assert!(state.renaming_row.is_none());
    // opened again: at its top, its first row, Rename, takes a click and renaming the row starts
    open(&mut state);
    let rename = egui::pos2(m.card.x + 100.0, m.card.y + 8.0 + 19.0);
    feed_at(&ctx, screen, click_at(rename), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, None);
    assert!(state.renaming_row.is_some(), "Rename took the click");
}

/// The fill tool's More, clicked with a mouse on a wide screen: Settings opens on its Tools tab as
/// the card in the middle and stays open (the click that opened it, on the button beside the card,
/// was taken for a tap beside it and closed it at once); a click beside the card then closes it.
#[test]
fn the_fill_tools_more_opens_settings_and_it_stays_until_a_click_beside_it() {
    let ctx = context();
    let session = Session::new();
    session.tap_tool(tooncraft_core::editor::Tool::Fill);
    let mut state = UiState::default();
    let screen = (1440.0, 900.0);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    // More sits where the bar lays the second slider
    let bar = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(screen.0, tooncraft_core::chrome::TOP_BAR));
    let (_, more) = ui::option_rects(bar, tooncraft_core::editor::Tool::Fill);
    feed(&ctx, click_at(more.center()), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, Some(Popover::Settings), "Settings stays open after the click that opened it");
    let place = tooncraft_core::settings_sheet_place(screen.0, screen.1);
    assert!(place.card, "a wide screen's Settings is the card in the middle");
    // a click on the card leaves it; one beside it closes it
    feed(&ctx, click_at(egui::pos2(place.x + 20.0, place.y + 20.0)), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, Some(Popover::Settings));
    feed(&ctx, click_at(egui::pos2(place.x - 60.0, place.y + 200.0)), |ui| ui::editor(ui, &session, &mut state));
    frames(&ctx, screen, 2, |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(state.popover, None);
}

/// Pen drags on the canvas, each from its first point to its second (screen units) in four steps.
/// A pen line from one point to another, in screen points.
pub(crate) type PenLine = ((f32, f32), (f32, f32));

pub(crate) fn pen_lines(session: &Session, lines: &[PenLine]) {
    use tooncraft_core::{Phase, PointerEvent, PointerKind};
    for &((x0, y0), (x1, y1)) in lines {
        for k in 0..=4 {
            let t = k as f32 / 4.0;
            let phase = match k {
                0 => Phase::Down,
                4 => Phase::Up,
                _ => Phase::Move,
            };
            session.pointer(PointerEvent {
                id: 1,
                phase,
                kind: PointerKind::Pen,
                x: x0 + (x1 - x0) * t,
                y: y0 + (y1 - y0) * t,
                pressure: 1.0,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time: 0.0,
            });
        }
    }
}

/// The wheel turned over `at` on a `screen`, then frames for egui to spread the turn over.
fn wheel_down(ctx: &egui::Context, screen: (f32, f32), at: egui::Pos2, mut run: impl FnMut(&mut egui::Ui)) {
    let wheel = egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -4000.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    };
    feed_at(ctx, screen, vec![egui::Event::PointerMoved(at), wheel], &mut run);
    frames(ctx, screen, 40, run);
}

#[test]
fn the_bone_hierarchy_pages_bones_scroll_to_the_last_on_a_short_window() {
    let ctx = context();
    let session = Session::new();
    session.add_drawing();
    session.set_timeline_expanded(false);
    let mut state = UiState::default();
    let screen = (1024.0, 424.0);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    // a rig on the drawing's layer with sixteen bones, each its own
    session.add_effect(false, 122);
    let lines: Vec<_> = (0..16)
        .map(|i| {
            let (x, y) = (150.0 + (i % 4) as f32 * 90.0, 110.0 + (i / 4) as f32 * 50.0);
            ((x, y), (x + 50.0, y))
        })
        .collect();
    pen_lines(&session, &lines);
    assert_eq!(session.bone_hierarchy().len(), 16);
    // the first bone picked (the one drawn last is picked as it is drawn)
    session.select_hierarchy_bone(session.bone_hierarchy()[0].bone);
    assert_eq!(session.bone_hierarchy().iter().position(|r| r.selected), Some(0));
    // the quick guide the rig brings, put away (it covers the panel)
    for _ in 0..8 {
        if session.quick_guide(screen.0, screen.1).is_none() {
            break;
        }
        session.quick_guide_skip();
    }
    state.properties_open = true;
    state.bone_hierarchy_page = true;
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    assert!(session.quick_guide(screen.0, screen.1).is_none());
    let h = tooncraft_core::chrome::timeline_height_dragged(2, 0, false, false, None, screen.1);
    let panel =
        crate::layers::panel_rect(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(screen.0, screen.1)), h, 0.0);
    let row = tooncraft_core::chrome::PANEL_ROW;
    let list_top = panel.top() + tooncraft_core::brush_sizes().editor_header;
    let visible = panel.bottom() - list_top;
    let content = 16.0 * row;
    assert!(content > visible + row, "{content} in {visible}");
    assert!(list_top + 15.0 * row > panel.bottom(), "the last bone starts out of sight");
    // the wheel over the bones takes them to their end, where a tap on the last selects it
    let middle = egui::pos2(panel.center().x, list_top + visible / 2.0);
    wheel_down(&ctx, screen, middle, |ui| ui::editor(ui, &session, &mut state));
    let y = list_top + 15.0 * row - (content - visible) + row / 2.0;
    feed_at(&ctx, screen, click_at(egui::pos2(panel.center().x, y)), |ui| ui::editor(ui, &session, &mut state));
    let rows = session.bone_hierarchy();
    assert_eq!(rows.iter().position(|r| r.selected), Some(15), "{rows:?}");
}

#[test]
fn the_bone_bindings_pages_layers_scroll_to_the_last_on_a_short_window() {
    let ctx = context();
    let session = Session::new();
    session.add_drawing();
    for _ in 0..11 {
        session.add_drawing_layer();
    }
    session.set_timeline_expanded(false);
    let mut state = UiState::default();
    let screen = (1024.0, 424.0);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    // a rig on the row, its one bone selected: the row and its twelve layers on the page
    session.add_effect(true, 122);
    pen_lines(&session, &[((200.0, 150.0), (320.0, 150.0))]);
    session.open_bone_bindings();
    let page = session.bone_bindings_page().unwrap();
    assert!(page.bone.is_some());
    let n = page.rows.len();
    assert_eq!(n, 13);
    // the quick guide the rig brings, put away (it covers the panel)
    for _ in 0..8 {
        if session.quick_guide(screen.0, screen.1).is_none() {
            break;
        }
        session.quick_guide_skip();
    }
    state.properties_open = true;
    state.bone_bindings_page = true;
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    assert!(session.quick_guide(screen.0, screen.1).is_none());
    let h = tooncraft_core::chrome::timeline_height_dragged(2, 0, false, false, None, screen.1);
    let panel =
        crate::layers::panel_rect(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(screen.0, screen.1)), h, 0.0);
    let row = tooncraft_core::chrome::PANEL_ROW;
    let list_top = panel.top() + tooncraft_core::brush_sizes().editor_header + 16.0 + 20.0 + 12.0 + 24.0 + 16.0;
    let visible = panel.bottom() - list_top;
    let content = n as f32 * row;
    assert!(content > visible + row, "{content} in {visible}");
    let last = n as f32 - 1.0;
    assert!(list_top + last * row > panel.bottom(), "the last layer starts out of sight");
    // the wheel over the layers takes them to their end, where a tap on the last binds it
    let middle = egui::pos2(panel.center().x, list_top + visible / 2.0);
    wheel_down(&ctx, screen, middle, |ui| ui::editor(ui, &session, &mut state));
    let y = list_top + last * row - (content - visible) + row / 2.0;
    feed_at(&ctx, screen, click_at(egui::pos2(panel.center().x, y)), |ui| ui::editor(ui, &session, &mut state));
    let rows = session.bone_bindings_page().unwrap().rows;
    let bound: Vec<usize> = (0..n).filter(|&i| rows[i].state == tooncraft_core::editor::BindingState::Bound).collect();
    assert_eq!(bound, [n - 1], "{rows:?}");
}

/// The keys Settings › Keyboard shows for `shortcut`.
fn shortcut_keys(session: &Session, shortcut: tooncraft_core::Shortcut) -> Option<String> {
    let page = session.settings_page(tooncraft_core::SettingsTab::Keyboard);
    let control = tooncraft_core::SettingsControl::Shortcut { shortcut };
    let row = page.cards.iter().flat_map(|c| &c.groups).flat_map(|g| &g.rows).find(|r| r.control == control);
    match row.map(|r| &r.kind) {
        Some(tooncraft_core::SettingsKind::Keys { text, .. }) => text.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_clipboard_keys_and_other_combos_can_be_recorded_and_text_fields_still_get_their_events() {
    use tooncraft_core::Shortcut;
    let cmd = egui::Modifiers::COMMAND;
    let none = egui::Modifiers::NONE;
    // the window's events: Ctrl+C, Ctrl+V and Ctrl+X stay key presses, each followed by its
    // clipboard event; Ctrl+Shift+C is no clipboard key
    let mut events = [
        key_tap(egui::Key::C, cmd),
        key_tap(egui::Key::V, cmd),
        key_tap(egui::Key::X, cmd),
        key_tap(egui::Key::C, cmd | egui::Modifiers::SHIFT),
    ]
    .concat();
    ui::clipboard_events(&mut events, || Some("a\r\nb".into()));
    let presses = events.iter().filter(|e| matches!(e, egui::Event::Key { pressed: true, .. })).count();
    assert_eq!((presses, events.len()), (4, 11));
    assert_eq!(events[1], egui::Event::Copy);
    assert_eq!(events[4], egui::Event::Paste("a\nb".into()));
    assert_eq!(events[7], egui::Event::Cut);
    // the clipboard holding no text: Ctrl+V is still a key press
    let mut events = key_tap(egui::Key::V, cmd);
    ui::clipboard_events(&mut events, || None);
    assert_eq!(events, key_tap(egui::Key::V, cmd));
    // Settings › Keyboard: Copy given K, then Ctrl+C again, as the window gives it
    let window = |taps: Vec<egui::Event>| {
        let mut e = taps;
        ui::clipboard_events(&mut e, || Some("text".into()));
        e
    };
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    state.settings.open(tooncraft_core::SettingsTab::Keyboard, false);
    state.popover = Some(Popover::Settings);
    session.settings_record_keys(Shortcut::Copy);
    feed(&ctx, window(key_tap(egui::Key::K, none)), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(shortcut_keys(&session, Shortcut::Copy).as_deref(), Some("K"));
    session.settings_record_keys(Shortcut::Copy);
    feed(&ctx, window(key_tap(egui::Key::C, cmd)), |ui| ui::editor(ui, &session, &mut state));
    let shown = |key: &str, shift, alt| tooncraft_core::KeyCombo { key: key.into(), command: true, shift, alt }.text();
    assert_eq!(shortcut_keys(&session, Shortcut::Copy), Some(shown("c", false, false)));
    assert_eq!(session.settings_recording(), None);
    // combos of the command key, shift and alt (option): Ctrl+Alt+Shift+K
    session.settings_record_keys(Shortcut::AddAnimationLayer);
    let all = egui::Modifiers { alt: true, shift: true, ..cmd };
    // (each modifier comes as a key of its own first: none is taken for the key)
    for (key, held) in [
        (egui::Key::ControlLeft, cmd),
        (egui::Key::AltLeft, egui::Modifiers { alt: true, ..cmd }),
        (egui::Key::ShiftLeft, all),
    ] {
        feed(&ctx, window(key_tap(key, held)), |ui| ui::editor(ui, &session, &mut state));
        assert_eq!(session.settings_recording(), Some(Shortcut::AddAnimationLayer), "{key:?}");
    }
    feed(&ctx, window(key_tap(egui::Key::K, all)), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(shortcut_keys(&session, Shortcut::AddAnimationLayer), Some(shown("k", true, true)));
    // a Mac's Control (no command key) is no shortcut's: the row keeps waiting
    session.settings_record_keys(Shortcut::AddDrawingLayer);
    let control = egui::Modifiers { ctrl: true, ..none };
    feed(&ctx, window(key_tap(egui::Key::K, control)), |ui| ui::editor(ui, &session, &mut state));
    assert_eq!(session.settings_recording(), Some(Shortcut::AddDrawingLayer));
    session.settings_stop_recording();
    assert_eq!(shortcut_keys(&session, Shortcut::AddDrawingLayer), None);
}

#[test]
fn while_cropping_the_colour_picker_key_opens_nothing() {
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    frames(&ctx, (1440.0, 900.0), 2, |ui| ui::editor(ui, &session, &mut state));
    let crop = tooncraft_core::SettingsControl::Button { button: tooncraft_core::SettingsButton::Crop };
    session.settings_button(crop);
    assert!(session.cropping());
    let tool = session.tool_state().tool;
    feed(
        &ctx,
        [key_tap(egui::Key::C, egui::Modifiers::ALT), key_tap(egui::Key::I, egui::Modifiers::NONE)].concat(),
        |ui| ui::editor(ui, &session, &mut state),
    );
    assert_eq!(state.popover, None);
    assert!(session.cropping());
    assert_eq!(session.tool_state().tool, tool);
}

fn space(pressed: bool, repeat: bool) -> egui::Event {
    egui::Event::Key { key: egui::Key::Space, physical_key: None, pressed, repeat, modifiers: egui::Modifiers::NONE }
}

/// The view's move on the screen (pixels) from map `a` to map `b`.
fn view_moved(a: &[f32], b: &[f32]) -> (f32, f32) {
    (b[4] - a[4], b[5] - a[5])
}

#[test]
fn space_tapped_plays_or_pauses_and_held_it_waits_for_its_release_whatever_the_repeats() {
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
    feed(&ctx, vec![space(true, false)], |ui| ui::editor(ui, &session, &mut state));
    assert!(!session.is_playing(), "nothing at the press");
    assert!(state.space.held());
    feed(&ctx, vec![space(false, false)], |ui| ui::editor(ui, &session, &mut state));
    assert!(session.is_playing(), "a tap plays");
    feed(&ctx, vec![space(true, false), space(false, false)], |ui| ui::editor(ui, &session, &mut state));
    assert!(!session.is_playing(), "a tap pauses");
    // held a while, the system repeating it: no toggling meanwhile, then it plays on its release
    let mut held = vec![space(true, false)];
    held.extend((0..12).map(|_| space(true, true)));
    feed(&ctx, held, |ui| ui::editor(ui, &session, &mut state));
    assert!(!session.is_playing(), "repeats never toggle");
    feed(&ctx, vec![space(false, false)], |ui| ui::editor(ui, &session, &mut state));
    assert!(session.is_playing(), "a hold with no press plays when let go");
    // (repeats whose press went elsewhere: egui marks a press of a key it doesn't hold down as a
    // first press whatever the event says, so that case is the core's
    // `repeats_never_run_anything_nor_start_a_hold`)
}

#[test]
fn space_held_with_a_mouse_or_pen_drag_pans_the_canvas_without_drawing_or_playing() {
    let ctx = context();
    for pen in [false, true] {
        let session = Session::new();
        let mut state = UiState::default();
        frames(&ctx, (1440.0, 900.0), 3, |ui| ui::editor(ui, &session, &mut state));
        let ppp = ctx.pixels_per_point();
        let at = |x: f32, y: f32| egui::pos2(x, y);
        let button = |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        // a tablet's pen through Windows Ink: a touch with its pressure
        let touch = |pos: egui::Pos2, phase: egui::TouchPhase| egui::Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: egui::TouchId(5),
            phase,
            pos,
            force: Some(0.5),
        };
        let drag = |a: egui::Pos2, b: egui::Pos2, c: egui::Pos2| {
            if pen {
                use egui::TouchPhase::{End, Move, Start};
                vec![touch(a, Start), touch(b, Move), touch(c, Move), touch(c, End)]
            } else {
                use egui::Event::PointerMoved;
                vec![PointerMoved(a), button(a, true), PointerMoved(b), PointerMoved(c), button(c, false)]
            }
        };
        let before = session.view_map();
        feed(&ctx, vec![space(true, false)], |ui| ui::editor(ui, &session, &mut state));
        feed(&ctx, drag(at(600.0, 400.0), at(650.0, 420.0), at(700.0, 440.0)), |ui| {
            ui::editor(ui, &session, &mut state)
        });
        let (dx, dy) = view_moved(&before, &session.view_map());
        assert!((dx - 100.0 * ppp).abs() < 0.5 && (dy - 40.0 * ppp).abs() < 0.5, "pen {pen}: {dx} {dy}");
        assert!(!session.tool_state().can_undo, "pen {pen}: nothing drawn");
        feed(&ctx, vec![space(false, false)], |ui| ui::editor(ui, &session, &mut state));
        assert!(!session.is_playing(), "pen {pen}: the release after a pan runs nothing");
        // Space let go mid-drag: the pan goes on until the pointer lifts
        let before = session.view_map();
        let d = drag(at(600.0, 400.0), at(620.0, 400.0), at(640.0, 400.0));
        feed(&ctx, vec![space(true, false)], |ui| ui::editor(ui, &session, &mut state));
        feed(&ctx, d[..2].to_vec(), |ui| ui::editor(ui, &session, &mut state));
        feed(&ctx, vec![space(false, false)], |ui| ui::editor(ui, &session, &mut state));
        feed(&ctx, d[2..].to_vec(), |ui| ui::editor(ui, &session, &mut state));
        let (dx, _) = view_moved(&before, &session.view_map());
        assert!((dx - 40.0 * ppp).abs() < 0.5, "pen {pen}: {dx}");
        assert!(!session.is_playing() && !session.tool_state().can_undo, "pen {pen}");
        // with Space up, the same drag draws and the view stays
        let before = session.view_map();
        feed(&ctx, drag(at(600.0, 400.0), at(650.0, 420.0), at(700.0, 440.0)), |ui| {
            ui::editor(ui, &session, &mut state)
        });
        assert_eq!(session.view_map(), before, "pen {pen}");
        assert!(session.tool_state().can_undo, "pen {pen}: a stroke");
    }
}

#[test]
fn a_field_with_the_keyboard_keeps_space_as_typing() {
    let ctx = context();
    let session = Session::new();
    let mut state = UiState::default();
    let mut text = String::new();
    let field = egui::Id::unique("a field");
    let mut first = true;
    let mut run = |ui: &mut egui::Ui, state: &mut UiState, text: &mut String| {
        ui::editor(ui, &session, state);
        egui::Area::new(egui::Id::unique("over")).fixed_pos(egui::pos2(600.0, 400.0)).show(ui.ctx(), |ui| {
            let r = ui.add(egui::TextEdit::singleline(text).id(field));
            if std::mem::take(&mut first) {
                r.request_focus();
            }
        });
    };
    frames(&ctx, (1440.0, 900.0), 3, |ui| run(ui, &mut state, &mut text));
    let typed = vec![space(true, false), egui::Event::Text(" ".into()), space(true, true), space(false, false)];
    let before = session.view_map();
    feed(&ctx, typed, |ui| run(ui, &mut state, &mut text));
    assert_eq!(text, " ", "typed");
    assert!(!session.is_playing() && !state.space.held(), "not a shortcut");
    assert_eq!(session.view_map(), before);
}

/// A one-line field opens with all of it chosen, tapped or opened by code, wherever the tap lands,
/// so what is typed replaces it (a tap left of a right-aligned name put the caret in front of it:
/// "ArmB1"; a field opened by code had its caret after the text: "100%30"); once open, a tap puts
/// the caret where it lands.
#[test]
fn a_one_line_field_opens_all_chosen_tapped_or_opened_by_code() {
    let ctx = context();
    let screen = (400.0, 200.0);
    let field = egui::Rect::from_min_size(egui::pos2(40.0, 40.0), egui::vec2(240.0, 24.0));
    let text = |t: &str| vec![egui::Event::Text(t.into())];
    // tapped: a field always there, as the New Project sheet's, its text at its right
    let tapped = |ui: &mut egui::Ui, name: &mut String| {
        let edit = ui.put(
            field,
            egui::TextEdit::singleline(&mut *name).id(egui::Id::unique("tapped")).align(egui::Align2::RIGHT_CENTER),
        );
        ui::open_all_chosen(ui, &edit, name);
    };
    let mut name = String::from("B1");
    frames(&ctx, screen, 2, |ui| tapped(ui, &mut name));
    feed_at(&ctx, screen, click_at(egui::pos2(60.0, 52.0)), |ui| tapped(ui, &mut name));
    frames(&ctx, screen, 2, |ui| tapped(ui, &mut name));
    assert!(ctx.memory(|m| m.has_focus(egui::Id::unique("tapped"))), "the field took the keyboard");
    feed_at(&ctx, screen, text("Arm"), |ui| tapped(ui, &mut name));
    assert_eq!(name, "Arm");
    // once open, a tap puts the caret where it lands (here after the text)
    feed_at(&ctx, screen, click_at(egui::pos2(278.0, 52.0)), |ui| tapped(ui, &mut name));
    frames(&ctx, screen, 2, |ui| tapped(ui, &mut name));
    feed_at(&ctx, screen, text("s"), |ui| tapped(ui, &mut name));
    assert_eq!(name, "Arms");
    // opened by code, as a typed value or a rename is (typing takes the keyboard), every time
    for (was, typed) in [("100%", "30"), ("30%", "45")] {
        let mut value = was.to_string();
        let mut done = ui::Typed::Going;
        let mut by_code = |ui: &mut egui::Ui| {
            if done == ui::Typed::Going {
                let edit = ui.put(field, egui::TextEdit::singleline(&mut value).id(egui::Id::unique("by code")));
                done = ui::typing(ui, &edit, &value);
            }
        };
        frames(&ctx, screen, 3, &mut by_code);
        feed_at(&ctx, screen, [text(typed), key_tap(egui::Key::Enter, egui::Modifiers::NONE)].concat(), &mut by_code);
        assert_eq!((value.as_str(), done), (typed, ui::Typed::Kept));
    }
}

#[test]
fn the_hierarchy_popovers_long_names_end_inside_their_rows() {
    use tooncraft_core::{HierarchyDrop, RowAddItem, hierarchy_sizes};
    let ctx = context();
    let session = Session::new();
    // (the popover's button is on the timeline's bar)
    session.set_timeline_expanded(true);
    // two rows under long names (a picture imported under its file's name), one in the tree
    let long = "Untitled6_20261210131402_and_more_after_it";
    let longer = format!("{long}_in_the_tree");
    session.rename_layer(0, long.to_owned());
    assert!(session.row_add(RowAddItem::Layer));
    session.rename_layer(0, longer.clone());
    let lists = session.hierarchy_lists();
    let id = lists.all.iter().find(|r| r.name == longer).map(|r| r.id).unwrap();
    assert!(session.hierarchy_drop(id, HierarchyDrop::Root));
    let mut state = UiState::default();
    state.popover = Some(Popover::Hierarchy);
    let screen = (1440.0, 900.0);
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let texts = texts_drawn(&ctx, screen, |ui| ui::editor(ui, &session, &mut state));
    let z = hierarchy_sizes();
    // the card's left, from its "All Layers" label
    let label = texts.iter().find(|(t, _)| t == "All Layers").map(|(_, r)| *r).expect("the popover shows");
    let card = label.left() - z.title_left;
    let in_card = |name: &str| {
        texts.iter().find(|(t, r)| t == name && r.left() > card - 2.0 && r.left() < card + z.width).map(|(_, r)| *r)
    };
    let first = in_card(long).expect("the first list's row shows");
    let tree = in_card(&longer).expect("the tree's row shows");
    // each ends (in an ellipsis) 14 before its list's right edge, as wide as the room it has
    assert!(first.right() <= card + z.all_width - 14.0 + 1.5, "{first:?} past {}", card + z.all_width - 14.0);
    assert!(tree.right() <= card + z.width - 14.0 + 1.5, "{tree:?} past {}", card + z.width - 14.0);
    assert!(tree.left() > card + z.all_width + z.tree_name_x - 2.0 && first.left() > card + z.name_inset - 2.0);
    assert!(
        first.width() > 0.8 * (z.all_width - 28.0)
            && tree.width() > 0.8 * (z.width - z.all_width - 14.0 - z.tree_name_x)
    );
}

#[test]
fn a_row_dragged_in_the_hierarchy_popover_makes_room_where_it_lands() {
    use tooncraft_core::{HierarchyDrop, RowAddItem, hierarchy_sizes};
    let ctx = context();
    let session = Session::new();
    session.set_timeline_expanded(true);
    // "Transform" in the tree, "Layer 1" beside it in the first list
    assert!(session.row_add(RowAddItem::TransformLayer));
    let t = session.hierarchy_lists().all.iter().find(|r| r.name == "Transform").map(|r| r.id).unwrap();
    assert!(session.hierarchy_drop(t, HierarchyDrop::Root));
    let mut state = UiState::default();
    state.popover = Some(Popover::Hierarchy);
    let screen = (1440.0, 900.0);
    let mut run = |ui: &mut egui::Ui| ui::editor(ui, &session, &mut state);
    frames(&ctx, screen, 3, &mut run);
    let z = hierarchy_sizes();
    // the card's top left, from its "All Layers" label
    let texts = texts_drawn(&ctx, screen, &mut run);
    let label = texts.iter().find(|(t, _)| t == "All Layers").map(|(_, r)| *r).expect("the popover shows");
    let card = egui::pos2(label.left() - z.title_left, label.center().y - z.labels_top - z.label_height / 2.0);
    let tree_x = card.x + (z.all_width + z.width) / 2.0;
    let lists_top = card.y + z.lists_top;
    let at = |x: f32, y: f32| egui::pos2(x, y);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let middle_of = |texts: &[(String, egui::Rect)], name: &str| {
        texts.iter().find(|(t, r)| t == name && r.left() > card.x + z.all_width).map(|(_, r)| r.center().y)
    };
    // "Layer 1" held (0.3 s) and dragged onto the tree's first row's upper edge: the row there
    // slides down a row to make room above it
    let from = at(card.x + z.all_width / 2.0, lists_top + z.row / 2.0);
    let to = at(tree_x, lists_top + 3.0);
    feed_at(&ctx, screen, vec![egui::Event::PointerMoved(from), button(from, true)], &mut run);
    frames(&ctx, screen, 3, &mut run);
    let mid = from + (to - from) / 2.0;
    feed_at(&ctx, screen, vec![egui::Event::PointerMoved(mid), egui::Event::PointerMoved(to)], &mut run);
    feed_at(&ctx, screen, vec![egui::Event::PointerMoved(to)], &mut run);
    frames(&ctx, screen, 6, &mut run);
    let texts = texts_drawn(&ctx, screen, &mut run);
    let shown = middle_of(&texts, "Transform").expect("the tree's row shows");
    assert!((shown - (lists_top + z.row * 1.5)).abs() < 6.0, "Transform at {shown}, not a row down");
    // let go: it lands there, above it
    feed_at(&ctx, screen, vec![button(to, false)], &mut run);
    frames(&ctx, screen, 6, &mut run);
    let tree = |s: &Session| s.hierarchy_lists().tree.iter().map(|r| (r.name.clone(), r.depth)).collect::<Vec<_>>();
    assert_eq!(tree(&session), [("Layer 1".to_owned(), 0), ("Transform".to_owned(), 0)]);
    // "Layer 1" held in the tree: its place closes, "Transform" sliding up into it; dragged onto
    // that row's middle it goes in under it
    let from = at(tree_x, lists_top + z.row / 2.0);
    feed_at(&ctx, screen, vec![egui::Event::PointerMoved(from), button(from, true)], &mut run);
    frames(&ctx, screen, 3, &mut run);
    let over = at(tree_x, lists_top + z.row * 0.8);
    feed_at(&ctx, screen, vec![egui::Event::PointerMoved(over)], &mut run);
    feed_at(&ctx, screen, vec![egui::Event::PointerMoved(over)], &mut run);
    frames(&ctx, screen, 6, &mut run);
    let texts = texts_drawn(&ctx, screen, &mut run);
    let shown = middle_of(&texts, "Transform").expect("the tree's row shows");
    assert!((shown - (lists_top + z.row / 2.0)).abs() < 6.0, "Transform at {shown}, not in the closed place");
    feed_at(&ctx, screen, vec![button(over, false)], &mut run);
    frames(&ctx, screen, 2, &mut run);
    assert_eq!(tree(&session), [("Transform".to_owned(), 0), ("Layer 1".to_owned(), 1)]);
}

/// In the Transform Hierarchy popover a row dragged straight away, not held still first, goes
/// along: by the mouse whichever way, by a finger when it is pulled sideways into the tree; a
/// finger's press moved up or down only scrolls the list.
#[test]
fn a_row_pulled_into_the_hierarchys_tree_goes_along_without_being_held_first() {
    use tooncraft_core::hierarchy_sizes;
    // what the tree holds after "Layer 1" was dragged at once by the mouse or a finger from the first
    // list to (`x`, `y`) points from the lists' top left
    let dragged = |finger: bool, x: f32, y: f32| {
        let ctx = context();
        let session = Session::new();
        session.set_timeline_expanded(true);
        let mut state = UiState::default();
        state.popover = Some(Popover::Hierarchy);
        let screen = (1440.0, 900.0);
        let mut run = |ui: &mut egui::Ui| ui::editor(ui, &session, &mut state);
        frames(&ctx, screen, 3, &mut run);
        let z = hierarchy_sizes();
        let texts = texts_drawn(&ctx, screen, &mut run);
        let label = texts.iter().find(|(t, _)| t == "All Layers").map(|(_, r)| *r).expect("the popover shows");
        let card = egui::pos2(label.left() - z.title_left, label.center().y - z.labels_top - z.label_height / 2.0);
        let from = card + egui::vec2(z.all_width / 2.0, z.lists_top + z.row / 2.0);
        let to = card + egui::vec2(x, z.lists_top + y);
        if finger {
            // (a touch and the pointer it moves come in one frame)
            for events in finger_drag(from, to) {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen.into())),
                    time: Some(tick()),
                    events,
                    ..Default::default()
                };
                ctx.run_ui(raw, |ui| run(ui)).textures_delta.clear();
            }
        } else {
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            feed_at(&ctx, screen, vec![egui::Event::PointerMoved(from), button(from, true)], &mut run);
            feed_at(&ctx, screen, vec![egui::Event::PointerMoved(from + (to - from) / 2.0)], &mut run);
            feed_at(&ctx, screen, vec![egui::Event::PointerMoved(to)], &mut run);
            feed_at(&ctx, screen, vec![button(to, false)], &mut run);
        }
        frames(&ctx, screen, 2, &mut run);
        session.hierarchy_lists().tree.iter().map(|r| r.name.clone()).collect::<Vec<_>>()
    };
    let z = hierarchy_sizes();
    let tree_x = (z.all_width + z.width) / 2.0;
    assert_eq!(dragged(false, tree_x, 40.0), ["Layer 1"], "by the mouse");
    assert_eq!(dragged(true, tree_x, 40.0), ["Layer 1"], "by a finger, sideways");
    assert!(dragged(true, z.all_width / 2.0, 150.0).is_empty(), "by a finger, down its own list");
}

/// Settings › Plugins in a window of its own, over a store of made-up plugins.
struct PluginsStage {
    ctx: egui::Context,
    session: std::sync::Arc<Session>,
    state: UiState,
    plugins: std::sync::Arc<tooncraft_core::plugins::Plugins>,
    net: std::sync::Arc<crate::plugin_store::sample::Net>,
    folder: std::path::PathBuf,
}

impl PluginsStage {
    const SCREEN: (f32, f32) = (1917.0, 1400.0);

    fn new(name: &str) -> PluginsStage {
        let folder = std::env::temp_dir().join(format!("tooncraft-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let kept = folder.join("plugins").to_string_lossy().into_owned();
        let plugins = tooncraft_core::plugins::Plugins::new(kept);
        let session = Session::new();
        session.use_plugins(std::sync::Arc::clone(&plugins));
        session.set_settings_tab(tooncraft_core::SettingsTab::Plugins);
        let net = std::sync::Arc::new(crate::plugin_store::sample::network());
        let mut state = UiState::default();
        state.settings.open(tooncraft_core::SettingsTab::Plugins, false);
        state.popover = Some(Popover::Settings);
        state.settings.plugins.store.folder = Some(folder.join("plugin-store"));
        state.settings.plugins.store.network = Some(net.clone());
        let mut stage = PluginsStage { ctx: context(), session, state, plugins, net, folder };
        stage.settled();
        stage
    }

    fn frames(&mut self) {
        let (session, state) = (&self.session, &mut self.state);
        frames(&self.ctx, Self::SCREEN, 3, |ui| ui::editor(ui, session, state));
    }

    /// Frames until the store's threads are back and drawn, and every picture it asked for.
    fn settled(&mut self) {
        self.frames();
        self.state.settings.plugins.store.settle();
        let started = std::time::Instant::now();
        loop {
            self.frames();
            if self.state.settings.plugins.store.pictures.settled() {
                break;
            }
            assert!(started.elapsed().as_secs() < 60, "its pictures never came");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.frames();
    }

    /// Words typed into the field that has the keys.
    fn typed(&mut self, text: &str) {
        let (session, state) = (&self.session, &mut self.state);
        feed_at(&self.ctx, Self::SCREEN, vec![egui::Event::Text(text.into())], |ui| ui::editor(ui, session, state));
        self.settled();
    }

    /// Clicks `dy` above the middle of the last drawn words `what`, then waits.
    fn click_above(&mut self, what: &str, dy: f32) {
        let words = self.words();
        let Some((_, at)) = words.iter().rev().find(|(t, _)| t == what) else {
            panic!("{what} isn't on the screen: {:?}", words.iter().map(|(t, _)| t).collect::<Vec<_>>());
        };
        let at = at.center() - egui::vec2(0.0, dy);
        let (session, state) = (&self.session, &mut self.state);
        feed_at(&self.ctx, Self::SCREEN, click_at(at), |ui| ui::editor(ui, session, state));
        self.settled();
    }

    /// The words on the screen that can be seen, each with where.
    fn words(&mut self) -> Vec<(String, egui::Rect)> {
        let (session, state) = (&self.session, &mut self.state);
        let shapes = painted(&self.ctx, Self::SCREEN, |ui| ui::editor(ui, session, state));
        let seen = |at: usize, r: egui::Rect| shapes.get(at).is_some_and(|s| s.clip_rect.intersects(r));
        texts_in(&shapes).into_iter().filter(|(at, _, r)| seen(*at, *r)).map(|(_, t, r)| (t, r)).collect()
    }

    fn shows(&mut self, what: &str) -> bool {
        self.words().iter().any(|(t, _)| t.contains(what))
    }

    /// Clicks the last drawn words `what` (an alert's are drawn after the page's), then waits.
    fn click(&mut self, what: &str) {
        let words = self.words();
        let Some((_, at)) = words.iter().rev().find(|(t, _)| t == what) else {
            panic!("{what} isn't on the screen: {:?}", words.iter().map(|(t, _)| t).collect::<Vec<_>>());
        };
        let (session, state) = (&self.session, &mut self.state);
        feed_at(&self.ctx, Self::SCREEN, click_at(at.center()), |ui| ui::editor(ui, session, state));
        self.settled();
    }

    fn kept(&self, id: &str) -> Option<tooncraft_core::plugins::PluginInfo> {
        self.plugins.plugins().into_iter().find(|p| p.id == id)
    }

    /// Grid Tools' file at `version`, served with its release: a plugin that comes with the app, under
    /// the made-up one's id.
    fn serve(&self, version: &str) {
        self.serve_with(version, false);
    }

    /// [`PluginsStage::serve`], its manifest naming where to support its author if `funded`.
    fn serve_with(&self, version: &str, funded: bool) {
        let file = Self::file(crate::plugin_store::sample::GRID, version, funded);
        self.net.release(version, file.len());
        let at = format!("https://github.com/sample/grid-tools/releases/download/{version}/grid.craft-plugin");
        self.net.answer(&at, 200, &[], &file);
    }

    /// A plugin that comes with the app, as Grid Tools of `id` at `version`.
    fn file(id: &str, version: &str, funded: bool) -> Vec<u8> {
        use tooncraft_engine::projfile::{ZipReader, ZipWriter};
        let own = include_bytes!("../../crates/core/bundled-plugins/interface-look.craft-plugin");
        let zip = ZipReader::new(own).unwrap();
        let manifest = String::from_utf8(zip.read("manifest.json").unwrap()).unwrap();
        let manifest = manifest
            .replace("io.github.artcraftandroid.interface-look", id)
            .replace("Interface Look", "Grid Tools")
            .replace("\"1.0.0\"", &format!("\"{version}\""));
        let manifest = match funded {
            true => manifest.replacen('{', "{\"fundingUrl\": \"https://example.com/support\", ", 1),
            false => manifest,
        };
        let mut file = ZipWriter::new(0);
        file.file("manifest.json", manifest.as_bytes());
        file.file("plugin.wasm", &zip.read("plugin.wasm").unwrap());
        file.finish()
    }
}

impl Drop for PluginsStage {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn browse_lists_the_store_s_plugins_and_a_click_on_one_shows_its_page() {
    let mut s = PluginsStage::new("browse");
    assert!(s.shows("Community Plugins") && s.shows("Core Plugins"));
    s.click("Browse Plugins");
    assert!(s.shows("Grid Tools") && s.shows("Walk Cycles") && s.shows("Lip Sync"));
    assert!(s.shows("4,321") && s.shows("By Sample Author") && s.shows("Showing 4 plugins"));
    // one for another app isn't listed, and the plugins here aren't under it
    assert!(!s.shows("For Another App") && !s.shows("Restricted Mode"));
    // the order, by a click: the first by name is above the rest
    s.click("Sort By");
    s.click("    Name");
    let order: Vec<String> = s
        .words()
        .into_iter()
        .map(|(t, _)| t)
        .filter(|t| ["Grid Tools", "Lip Sync", "Walk Cycles"].contains(&t.as_str()))
        .collect();
    assert_eq!(order, ["Grid Tools", "Lip Sync", "Walk Cycles"]);
    // its page: the release's notes, the README, and Install as it isn't here
    s.click("Grid Tools");
    assert!(s.shows("Version 1.2.0") && s.shows("github.com/sample/grid-tools"));
    assert!(s.shows("How to use it") && s.shows("Guides snap to the canvas' middle") && s.shows("Install"));
    assert!(!s.shows("Remove") && !s.shows("Walk Cycles"));
    // and back, a page at a time
    s.click("Browse");
    assert!(s.shows("Walk Cycles"));
    s.click("Plugins");
    s.click("Plugins");
    assert!(s.shows("Restricted Mode") && !s.shows("Walk Cycles"));
}

#[test]
fn a_plugin_from_the_store_is_asked_about_kept_off_updated_and_removed() {
    let id = crate::plugin_store::sample::GRID;
    let mut s = PluginsStage::new("install");
    s.serve("1.2.0");
    s.click("Browse Plugins");
    s.click("Grid Tools");
    s.click("Install");
    // asked about first, nothing kept; Cancel keeps nothing
    assert!(s.shows("Install \u{201C}Grid Tools\u{201D}?") && s.shows("From github.com/sample/grid-tools."));
    assert!(s.kept(id).is_none());
    s.click("Cancel");
    assert!(s.kept(id).is_none());
    s.click("Install");
    s.click("Install");
    let kept = s.kept(id).unwrap();
    assert!(!kept.on && !kept.bundled && kept.version == "1.2.0", "{kept:?}");
    // its page says so, and that Restricted mode holds it
    assert!(s.shows("Installed") && s.shows("What It Can Do") && s.shows("Restricted mode is on"));
    // a newer release: known by Refresh, installed by Update
    s.serve("1.3.0");
    s.click("Browse");
    s.click("Refresh");
    assert!(s.shows("Update"));
    s.click("Grid Tools");
    s.click("Update");
    s.click("Install");
    assert_eq!(s.kept(id).unwrap().version, "1.3.0");
    // removed, once asked
    s.click("Remove");
    assert!(s.kept(id).is_some());
    s.click("Remove");
    assert!(s.kept(id).is_none());
    assert!(s.shows("Install") && !s.shows("What It Can Do"));
}

#[test]
fn a_plugin_that_comes_with_the_app_is_removed_and_restored_on_the_page() {
    let mut s = PluginsStage::new("restore");
    let all = s.plugins.plugins();
    assert!(all.len() > 5 && all.iter().all(|p| p.bundled));
    assert!(!s.shows("Restore"));
    for p in &all {
        assert!(s.plugins.remove(p.id.clone()));
    }
    s.frames();
    assert!(s.shows(&all[0].name) && s.plugins.plugins().is_empty());
    s.click("Restore");
    // (the last drawn: the last of them)
    let back = s.plugins.plugins();
    assert_eq!(back.len(), 1);
    assert!(back[0].bundled && !back[0].on, "{:?}", back[0]);
    assert_eq!(s.plugins.removed_core().len(), all.len() - 1);
}

#[test]
fn a_slider_dragged_twice_is_undone_drag_by_drag() {
    let ctx = context();
    let session = Session::new();
    let screen = (1440.0, 600.0);
    let mut state = UiState::default();
    state.properties_open = true;
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    for _ in 0..8 {
        if session.quick_guide(screen.0, screen.1).is_none() {
            break;
        }
        session.quick_guide_skip();
    }
    frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
    let shapes = painted(&ctx, screen, |ui| ui::editor(ui, &session, &mut state));
    let track = rects_in(&shapes, ui::c(ui::theme().card_track))
        .into_iter()
        .map(|(_, r)| r)
        .find(|r| r.left() > 1000.0 && r.top() > 60.0)
        .expect("the opacity slider");
    let at = |t: f32| egui::pos2(track.left() + track.width() * t, track.center().y);
    let opacity = || session.drawing_layer_opacity().unwrap_or(-1.0);
    feed_at(&ctx, screen, drag_events(at(0.8), at(0.6)), |ui| ui::editor(ui, &session, &mut state));
    let first = opacity();
    feed_at(&ctx, screen, drag_events(at(0.2), at(0.4)), |ui| ui::editor(ui, &session, &mut state));
    let second = opacity();
    assert!(first < 0.95 && (first - second).abs() > 0.05, "{first} then {second}");
    assert!(session.undo());
    assert_eq!(opacity(), first);
    assert!(session.undo());
    assert_eq!(opacity(), 1.0);
}

#[test]
fn browse_s_search_clears_with_a_tap_on_the_mark_at_its_right() {
    let mut s = PluginsStage::new("search-clear");
    s.click("Browse Plugins");
    // no words, no mark: a tap at its place does nothing
    s.click("Search Plugins");
    s.typed("grid");
    assert!(s.shows("Grid Tools") && !s.shows("Walk Cycles"));
    assert_eq!(s.state.settings.plugins.store.query, "grid");
    // the mark is at the field's right end: the card edge of the order's word, less the card's inset and the mark's
    let words = s.words();
    let word = words.iter().rev().find(|(t, _)| t == "Most downloaded").expect("the order").1;
    let row = words.iter().rev().find(|(t, _)| t == "grid").expect("what was typed").1;
    let at = egui::pos2(word.right() - 9.0, row.center().y);
    let (session, state) = (&s.session, &mut s.state);
    feed_at(&s.ctx, PluginsStage::SCREEN, click_at(at), |ui| ui::editor(ui, session, state));
    s.settled();
    assert_eq!(s.state.settings.plugins.store.query, "");
    assert!(s.shows("Walk Cycles") && s.shows("Search Plugins"));
}

#[test]
fn a_plugin_kept_in_the_list_s_folders_shows_in_browse_and_its_pictures_on_its_page() {
    let mut s = PluginsStage::new("folders");
    s.click("Browse Plugins");
    assert!(s.shows("Sketch Aids") && s.shows("Showing 4 plugins"));
    // no card has a picture, whatever the list says of one
    assert_eq!(s.state.settings.plugins.store.pictures.have(), 0);
    s.click("Sketch Aids");
    assert!(s.shows("Rulers and guides.") && s.shows("github.com/bearcraft-studios/tooncraft-plugins"));
    // its README's picture, under its words; a tap shows it over the window, a tap more closes it
    assert_eq!(s.state.settings.plugins.store.pictures.have(), 1);
    assert!(!s.state.settings.plugins.store.pictures.is_open());
    s.click_above("Rulers and guides.", -80.0);
    assert!(s.state.settings.plugins.store.pictures.is_open());
    s.click_above("Rulers and guides.", -80.0);
    assert!(!s.state.settings.plugins.store.pictures.is_open());
    // leaving the page lets its pictures go
    s.click("Browse");
    assert_eq!(s.state.settings.plugins.store.pictures.have(), 0);
    // a plugin's own repository's: its README's picture too
    s.click("Grid Tools");
    // (it is under the fold: read, as the page asks for its pictures once it opens)
    assert!(s.state.settings.plugins.store.pictures.have() >= 1);
}

#[test]
fn an_update_of_a_plugin_the_list_doesn_t_show_is_taken_from_its_row() {
    let mut s = PluginsStage::new("unlisted");
    // Grid Tools as Sam keeps it, under an id the list hasn't
    let id = "sam.grid";
    let serve = |s: &PluginsStage, version: &str| {
        let file = PluginsStage::file(id, version, false);
        let at = format!("https://github.com/sam/grid/releases/download/{version}/grid.craft-plugin");
        let release = format!(
            r#"{{"tag_name": "{version}", "published_at": "2026-12-01T10:00:00Z", "body": "",
            "assets": [{{"name": "grid.craft-plugin", "browser_download_url": "{at}", "size": {}}}]}}"#,
            file.len()
        );
        let tag = format!("\"{version}\"");
        let latest = "https://api.github.com/repos/sam/grid/releases/latest";
        s.net.answer(latest, 200, &[("ETag", &tag)], release.as_bytes());
        s.net.answer(&at, 200, &[], &file);
    };
    serve(&s, "1.2.0");
    s.click("Browse Plugins");
    // (nothing found: Install from URL, at the foot, comes into sight)
    s.click("Search Plugins");
    s.typed("zzz");
    s.state.settings.plugins.store.asking_url = true;
    s.state.settings.plugins.store.url = "sam/grid".to_owned();
    s.frames();
    s.click("Install");
    s.click("Install");
    assert!(s.kept(id).is_some());
    serve(&s, "1.3.0");
    // (a release read in this second is taken as it was read)
    std::thread::sleep(std::time::Duration::from_millis(1100));
    s.click("Refresh");
    // (the words at the page's head: the tab's own are drawn before them)
    s.click("Plugins");
    assert!(s.shows("1 update") && s.shows("Update 1.2.0 to 1.3.0"));
    s.click("Update 1.2.0 to 1.3.0");
    // (an alert's message is drawn line by line)
    assert!(s.shows("From github.com/sam/grid"));
    s.click("Install");
    assert_eq!(s.kept(id).unwrap().version, "1.3.0");
    assert!(!s.shows("1 update") && !s.shows("Update 1.2.0"));
}

#[test]
fn a_page_copies_its_link_and_offers_to_support_its_author_once_installed() {
    let id = crate::plugin_store::sample::GRID;
    let mut s = PluginsStage::new("links");
    s.serve_with("1.2.0", true);
    s.click("Browse Plugins");
    s.click("Grid Tools");
    // not installed: its manifest isn't known, so nowhere to support
    assert!(s.shows("Copy link") && !s.shows("Support the author"));
    s.click("Copy link");
    assert!(s.shows("Link copied") && !s.shows("Copy link"));
    s.click("Install");
    s.click("Install");
    assert!(s.kept(id).is_some());
    assert!(s.shows("Support the author") && s.shows("Link copied"));
    // another plugin's page doesn't say it was copied
    s.click("Browse");
    s.click("Walk Cycles");
    assert!(s.shows("Copy link") && !s.shows("Link copied") && !s.shows("Support the author"));
}

/// What Settings' page `tab` draws of its rows in a window `width` × 4000 (every row in sight).
fn drawn_settings(
    ctx: &egui::Context,
    tab: tooncraft_core::SettingsTab,
    width: f32,
) -> Vec<crate::label_fit::drawn::Drawn> {
    let session = Session::new();
    let mut state = UiState::default();
    state.settings.open(tab, false);
    state.popover = Some(Popover::Settings);
    frames(ctx, (width, 4000.0), 3, |ui| ui::editor(ui, &session, &mut state));
    crate::label_fit::drawn::take();
    frames(ctx, (width, 4000.0), 1, |ui| ui::editor(ui, &session, &mut state));
    crate::label_fit::drawn::take()
}

#[test]
fn every_settings_name_and_segment_is_drawn_whole_on_phones_in_english_and_with_longer_words() {
    use crate::label_fit::drawn;
    use tooncraft_core::interface_size::{DeviceKind, interface_scale_for};
    use tooncraft_core::{SettingsKind, SettingsTab};
    let ctx = context();
    // phones 360 and 411 dp wide and a small tablet, in interface units at the size they are given,
    // and 600 units themselves
    let shown = |dp: f32, kind| interface_scale_for(dp * 3.0, dp * 6.5, 3.0, kind, None).width;
    let widths =
        [shown(360.0, DeviceKind::Phone), shown(411.0, DeviceKind::Phone), shown(600.0, DeviceKind::Tablet), 600.0];
    for longer in [false, true] {
        drawn::longer(longer);
        for tab in SettingsTab::ALL.iter().copied().filter(|t| !matches!(t, SettingsTab::Plugins)) {
            let page = Session::new().settings_page(tab);
            let rows: Vec<_> = page.cards.iter().flat_map(|c| &c.groups).flat_map(|g| &g.rows).collect();
            for width in widths {
                let all = drawn_settings(&ctx, tab, width);
                for row in &rows {
                    let mut names = vec![row.label.clone()];
                    match &row.kind {
                        // (a button's words are drawn as they are where they fit)
                        SettingsKind::Button { .. } => continue,
                        SettingsKind::Segments { labels, .. } => names.extend(labels.iter().cloned()),
                        _ => {}
                    }
                    for name in names {
                        let said = drawn::said(&name);
                        let found: Vec<_> = all.iter().filter(|d| d.text == *said).collect();
                        assert!(!found.is_empty(), "{tab:?} at {width}: {said} isn't drawn");
                        for d in found {
                            assert!(d.whole && d.rect.width() <= d.room + 0.5, "{tab:?} at {width}: {d:?}");
                        }
                    }
                }
            }
            // narrower than the app ever is: a name may end in an ellipsis, but keeps to its room
            for width in [360.0, 411.0] {
                for d in drawn_settings(&ctx, tab, width) {
                    let within = d.rect.width() <= d.room.max(1.0) + 0.5 && d.rect.height() <= 48.0;
                    assert!(within, "{tab:?} at {width}: {d:?}");
                }
            }
        }
    }
    drawn::longer(false);
}

/// Work found beside a project that isn't in it (here changes to another file) is told over the editor,
/// once, and a tap on OK is all it takes.
#[test]
fn work_set_aside_is_told_once_over_the_editor() {
    use tooncraft_engine::projfile::{self, EditState};
    let dir = std::env::temp_dir().join(format!("tooncraft-told-aside-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Rigs.tsproj");
    let project = tooncraft_engine::project::Project::new("Rigs", 64, 64, 24);
    std::fs::write(&path, projfile::write(&project, &EditState::default(), 0).unwrap()).unwrap();
    std::fs::write(projfile::changes::beside(&path), b"to another file").unwrap();
    let session = Session::new();
    session.open_project(path.to_string_lossy().into_owned()).unwrap();

    let ctx = context();
    let mut state = UiState::default();
    let (w, h) = (1440.0, 900.0);
    frames(&ctx, (w, h), 2, |ui| ui::editor(ui, &session, &mut state));
    let told = state.kept_aside.clone().unwrap();
    assert!(told.message.contains("Rigs.tsproj.changes.aside") && told.recover.is_none(), "{told:?}");
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    // (OK, found by where a tap answers it)
    let mut y = h - 10.0;
    while state.kept_aside.is_some() && y > 0.0 {
        let at = egui::pos2(w / 2.0, y);
        for e in [egui::Event::PointerMoved(at), button(at, true), button(at, false)] {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))),
                time: Some(tick()),
                events: vec![e],
                ..Default::default()
            };
            ctx.run_ui(raw, |ui| ui::editor(ui, &session, &mut state)).textures_delta.clear();
        }
        y -= 12.0;
    }
    assert!(y > 0.0, "OK answers a tap");
    frames(&ctx, (w, h), 3, |ui| ui::editor(ui, &session, &mut state));
    assert!(state.kept_aside.is_none(), "told once");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every part of the brush editor on narrow windows and phones: each button's label on its button
/// and each on the screen, the pad drawn on by a stroke across it, every tab reached by scrolling
/// the rail, and a list and the textures sheet with nothing past the right side.
#[test]
fn the_brush_editor_on_a_narrow_or_short_window_draws_on_its_pad_and_reaches_every_tab() {
    // (an upright phone 360 × 800 dp and 360 × 640, one on its side, the window's least size)
    for screen in [(500.0, 1111.0), (500.0, 889.0), (889.0, 500.0), (640.0, 480.0)] {
        let ctx = context();
        let session = Session::new();
        let mut state = UiState::default();
        assert!(session.open_brush_editor());
        frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
        let l = tooncraft_core::brush_editor_layout(screen.0, screen.1);
        let ink = |s: &Session| {
            let picture = s.scratch_picture().expect("the pad's picture");
            picture.pixels.as_chunks::<4>().0.iter().map(|p| u64::from(p[3])).sum::<u64>()
        };
        assert_eq!(ink(&session), 0);
        // a stroke from one side of the pad to the other
        let mid = l.pad_y + l.pad_height / 2.0;
        let (a, b) = (egui::pos2(l.pad_x + 30.0, mid), egui::pos2(l.pad_x + l.pad_width - 30.0, mid));
        feed_60(&ctx, screen, drag_events(a, b), |ui| ui::editor(ui, &session, &mut state));
        assert!(ink(&session) > 0, "{screen:?}: the pad drew");
        // Clear, under its own label
        let clear = egui::pos2(l.clear_x + l.button_width / 2.0, 25.0);
        let texts = texts_drawn(&ctx, screen, |ui| ui::editor(ui, &session, &mut state));
        let label = texts.iter().find(|t| t.0 == "Clear").expect("Clear").1;
        assert!(label.contains(clear) && label.width() < l.button_width, "{screen:?}: {label:?}");
        let (size, strength) = {
            let t = session.tool_state();
            (t.size, t.strength)
        };
        feed_60(&ctx, screen, click_at(clear), |ui| ui::editor(ui, &session, &mut state));
        assert_eq!(ink(&session), 0, "{screen:?}: cleared");
        let t = session.tool_state();
        assert_eq!((t.size, t.strength), (size, strength), "{screen:?}: no slider under Clear");
        // the wheel over the rail brings its last tab up, and a click there picks it
        assert_eq!(session.brush_editor().unwrap().tab, tooncraft_core::EditorTab::Stroke);
        let rail = egui::pos2(l.tab_rail / 2.0, (l.settings_top + screen.1) / 2.0);
        for _ in 0..12 {
            feed_60(&ctx, screen, wheel_at(rail, -200.0), |ui| ui::editor(ui, &session, &mut state));
        }
        frames(&ctx, screen, 6, |ui| ui::editor(ui, &session, &mut state));
        let shapes = painted(&ctx, screen, |ui| ui::editor(ui, &session, &mut state));
        let shown = texts_shown(&shapes);
        let last = shown.iter().find(|t| t.0 == "General").unwrap_or_else(|| panic!("{screen:?}: no General")).1;
        assert!(last.bottom() <= screen.1 && last.top() >= l.settings_top, "{screen:?}: {last:?}");
        feed_60(&ctx, screen, click_at(last.center()), |ui| ui::editor(ui, &session, &mut state));
        assert_eq!(session.brush_editor().unwrap().tab, tooncraft_core::EditorTab::General, "{screen:?}");
        // the textures sheet: nothing past its right side
        session.open_textures(Some(tooncraft_core::TextureKind::Shape));
        frames(&ctx, screen, 3, |ui| ui::editor(ui, &session, &mut state));
        let shapes = painted(&ctx, screen, |ui| ui::editor(ui, &session, &mut state));
        let found = texts_drawn(&ctx, screen, |ui| ui::editor(ui, &session, &mut state));
        let first = session.textures(tooncraft_core::TextureKind::Shape).into_iter().take(3).map(|t| t.name);
        for name in first.chain(["Select".to_owned()]) {
            let at = found.iter().rfind(|t| t.0 == name).unwrap_or_else(|| panic!("{screen:?}: no {name}")).1;
            assert!(at.right() <= screen.0, "{screen:?}: {name} {at:?}");
        }
        for (_, r) in rects_in(&shapes, ui::c(ui::theme().search)) {
            assert!(r.right() <= screen.0, "{screen:?}: the search {r:?}");
        }
    }
}
