//! Sound on the desktop's interface: the Add Audio alert and its imports, the Audio Recording
//! sheet, sound rows' cells (their waveforms) and the Properties panel's Audio card, and keeping
//! the speakers and the microphone running while they are needed. What any of it means is the
//! core's.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use egui::{Align2, Color32, FontId, Rect, Sense, Ui, pos2, vec2};
use tooncraft_core::chrome::cards as k;
use tooncraft_core::{ImportFor, RecordingStage, Session, SoundAddItem, chrome};

use crate::ui::{UiState, c, theme};

/// The microphone's samples as they come: 16-bit little-endian, their rate and channels.
type MicSamples = (Vec<u8>, u32, u16);

/// How long after an output couldn't be started the next try is (one may be plugged in, or back
/// after the PC slept).
const OUTPUT_AGAIN: Duration = Duration::from_secs(2);

/// The sound parts of the interface's state.
#[derive(Default)]
pub struct SoundUi {
    output: Option<crate::sound::Output>,
    /// The microphone, its samples coming to the interface's thread.
    input: Option<(crate::sound::Input, mpsc::Receiver<MicSamples>)>,
    /// When an output that couldn't be started, or stopped, is tried again; how often it was.
    output_again: Option<Instant>,
    output_tries: u32,
    /// No sound device is to be opened (the snapshot); no microphone.
    no_output: bool,
    no_microphone: bool,
    /// The Add Audio alert is open.
    pub add_alert: bool,
}

impl SoundUi {
    /// Opens no sound device (the snapshot).
    pub fn quiet(&mut self) {
        self.no_output = true;
        self.no_microphone = true;
    }

    /// The speakers started while they are `wanted`, by `start`: again a while after they couldn't
    /// be, or stopped (their device gone, another chosen).
    fn keep_output(
        &mut self,
        wanted: bool,
        now: Instant,
        start: impl FnOnce() -> Result<crate::sound::Output, String>,
    ) {
        if self.output.as_ref().is_some_and(crate::sound::Output::is_lost) {
            log::warn!("the sound output was lost: started again");
            self.output = None;
        }
        if self.output.is_some() || self.no_output || !wanted || self.output_again.is_some_and(|at| now < at) {
            return;
        }
        match start() {
            Ok(o) => {
                if self.output_tries > 0 {
                    log::info!("sound output: started at try {}", self.output_tries + 1);
                }
                (self.output, self.output_again, self.output_tries) = (Some(o), None, 0);
            }
            Err(e) => {
                if self.output_tries == 0 {
                    log::warn!("no sound output: {e} (tried again every {} s)", OUTPUT_AGAIN.as_secs());
                }
                self.output_tries = self.output_tries.saturating_add(1);
                self.output_again = Some(now + OUTPUT_AGAIN);
            }
        }
    }
}

/// Each frame: the speakers while the scene has sound, the microphone while recording, the alert
/// and the sheet.
pub fn frame(ui: &mut Ui, session: &Session, state: &mut UiState, screen: Rect) {
    let st = &mut state.sound;
    st.keep_output(session.has_sound(), Instant::now(), || crate::sound::Output::start(session.sound_out()));
    if st.add_alert {
        let items = tooncraft_core::sound_add_menu();
        let mut buttons: Vec<(String, bool)> =
            items.iter().map(|i| (tooncraft_core::sound_add_label(*i), false)).collect();
        buttons.push(("Cancel".to_owned(), false));
        let refs: Vec<(&str, bool)> = buttons.iter().map(|(t, d)| (t.as_str(), *d)).collect();
        if let Some(i) = crate::projects::top_alert(ui, screen, &tooncraft_core::sound_add_title(), "", &refs) {
            st.add_alert = false;
            match items.get(i) {
                Some(SoundAddItem::Record) => session.recording_open(),
                Some(SoundAddItem::ImportFiles) => import(session, false),
                Some(SoundAddItem::ImportPhotos) => import(session, true),
                None => {}
            }
        }
    }
    recording_sheet(ui, session, state, screen);
}

/// Import from Files (sounds and movies) or from Photos (movies: their sound), taken in under the
/// progress sheet (see `media::frame`, which tells what couldn't be).
fn import(session: &Session, movies_only: bool) {
    let endings =
        if movies_only { tooncraft_core::video_import_endings() } else { tooncraft_core::sound_import_endings() };
    let label = if movies_only { "Movies" } else { "Sounds and movies" };
    let Some(path) = rfd::FileDialog::new().add_filter(label, &endings).pick_file() else { return };
    session.start_import(ImportFor::Audio, vec![crate::media::import_path(&path)]);
}

/// The Audio Recording sheet, while open: the title, the name, the two meters and the red button.
fn recording_sheet(ui: &mut Ui, session: &Session, state: &mut UiState, screen: Rect) {
    let st = &mut state.sound;
    let Some(view) = session.recording_view() else {
        st.input = None;
        return;
    };
    // the microphone: asked for as the sheet opens (the system asks the user where it must)
    if view.stage == RecordingStage::WaitingForPermission && !st.no_microphone {
        let (tx, rx) = mpsc::channel();
        match crate::sound::Input::start(tx) {
            Ok(i) => {
                st.input = Some((i, rx));
                session.recording_permission(true);
            }
            Err(e) => {
                log::warn!("no microphone: {e}");
                session.recording_permission(false);
            }
        }
    }
    if let Some((_, rx)) = &st.input {
        for (bytes, rate, channels) in rx.try_iter() {
            session.recording_push(bytes, rate, channels);
        }
    }
    if view.stage == RecordingStage::Denied {
        let text = tooncraft_core::recording_denied_text();
        let (title, message) = (text.first().cloned().unwrap_or_default(), text.get(1).cloned().unwrap_or_default());
        if crate::projects::top_alert(ui, screen, &title, &message, &[("OK", false)]).is_some() {
            session.recording_close();
        }
        return;
    }
    let z = tooncraft_core::recording_sizes();
    let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("recording sheet"));
    let p = ui.ctx().layer_painter(layer);
    p.rect_filled(screen, 0, crate::ui::shade(theme().dim));
    let sheet =
        Rect::from_center_size(screen.center(), vec2(tooncraft_core::recording_sheet_width(screen.width()), z.height));
    let area = egui::Area::new(ui.scope_id().with("recording sink"))
        .constrain(false)
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min);
    let outside = area.show(ui.ctx(), |ui| ui.allocate_rect(screen, Sense::click())).inner;
    // a tap beside the sheet puts it away (what was recorded goes)
    if outside.clicked() && outside.interact_pointer_pos().is_some_and(|at| !sheet.contains(at)) {
        session.recording_close();
        return;
    }
    p.rect_filled(sheet, z.corner, c(theme().background3));
    p.text(
        pos2(sheet.left() + z.title_inset, sheet.top() + z.title_top + z.title_height / 2.0),
        Align2::LEFT_CENTER,
        tooncraft_core::recording_title(),
        FontId::proportional(z.title_size),
        c(theme().foreground),
    );
    let inner = Rect::from_min_max(
        pos2(sheet.left() + z.stack_side, sheet.top() + z.stack_top),
        pos2(sheet.right() - z.stack_side, sheet.bottom() - z.stack_bottom),
    );
    // the name, the meters and the button, spaced evenly down the stack
    let used = z.name_height + z.meters_height + z.button;
    let gap = ((inner.height() - used) / 2.0).max(0.0);
    let name = Rect::from_min_size(inner.min, vec2(inner.width(), z.name_height));
    let meters = Rect::from_min_size(pos2(inner.left(), name.bottom() + gap), vec2(inner.width(), z.meters_height));
    let button = Rect::from_center_size(
        pos2(inner.center().x, meters.bottom() + gap + z.button / 2.0),
        vec2(z.button, z.button),
    );
    let area = egui::Area::new(ui.scope_id().with("recording sheet ui"))
        .constrain(false)
        .order(egui::Order::Foreground)
        .fixed_pos(sheet.min);
    crate::ui::keep_over(ui.ctx(), layer, area.layer());
    area.show(ui.ctx(), |ui| {
        // the sheet is this area's: a press on it keeps the area over the sink (else the sink
        // comes to the top and takes the red button's next tap)
        ui.allocate_rect(sheet, Sense::hover());
        if view.name_editable {
            let mut text = view.name.clone();
            let edit = egui::TextEdit::singleline(&mut text)
                .align(egui::Align2::CENTER_CENTER)
                .font(FontId::proportional(z.name_size))
                .frame(egui::Frame::NONE);
            let edit = ui.put(name, edit);
            crate::ui::open_all_chosen(ui, &edit, &text);
            if edit.changed() {
                session.set_recording_name(text);
            }
        } else {
            p.text(
                name.center(),
                Align2::CENTER_CENTER,
                &view.name,
                FontId::proportional(z.name_size),
                c(theme().foreground),
            );
        }
        meter(&p, Rect::from_min_size(meters.min, vec2(meters.width(), z.meter_height)), view.left);
        meter(&p, Rect::from_min_max(pos2(meters.left(), meters.bottom() - z.meter_height), meters.max), view.right);
        let fill = Color32::from_rgba_unmultiplied(0xF4, 0x67, 0x67, if view.button_enabled { 255 } else { 90 });
        p.circle_filled(button.center(), z.button / 2.0, fill);
        let icon = if view.recording { crate::icons::Icon::Stop } else { crate::icons::Icon::Microphone };
        crate::icons::draw_on(&p, button.shrink(5.0), icon, Color32::WHITE, fill);
        if view.button_enabled && ui.interact(button, ui.scope_id().with("record button"), Sense::click()).clicked() {
            if view.recording {
                session.recording_stop();
            } else {
                session.recording_start();
            }
        }
    });
}

/// A level meter: 64 cells, each a bar half its width, lit up to `lit`, the rest faint.
fn meter(p: &egui::Painter, r: Rect, lit: u32) {
    let n = 64u32;
    let w = r.width() / n as f32;
    for i in 0..n {
        let rgb = tooncraft_core::meter_colour(i);
        let alpha = if i < lit { 255 } else { 51 };
        let colour = Color32::from_rgba_unmultiplied((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, alpha);
        let bar =
            Rect::from_center_size(pos2(r.left() + w * (i as f32 + 0.5), r.center().y), vec2(w / 2.0, r.height()));
        p.rect_filled(bar, w * 0.25, colour);
    }
}

/// A sound row's cell from `at`, `width` wide: the cell's colour and the waveform's bars (one a
/// point) over its height less 2-point margins.
pub fn sound_cell(session: &Session, p: &egui::Painter, id: u64, at: egui::Pos2, width: f32, cull: Rect) {
    let whole = Rect::from_min_size(at, vec2(width, chrome::TIMELINE_ROW));
    if whole.right() < cull.left() || whole.left() > cull.right() {
        return;
    }
    p.rect_filled(whole, chrome::CELL_RADIUS, c(theme().sound_cell));
    // (the bars on the screen alone: a long sound's cell is many screens wide)
    let columns = width.max(1.0) as u32;
    let first = (cull.left() - whole.left()).floor().max(0.0) as u32;
    let shown = cull.width().max(0.0).ceil() as u32 + 2;
    let bars = session.cell_wave_part(id, columns, first, shown);
    let tall = whole.height() - 4.0;
    let colour = c(theme().sound_wave);
    for (k, h) in bars.iter().enumerate() {
        let x = whole.left() + (first as usize + k) as f32;
        if x < cull.left() || x > cull.right() || *h <= 0.0 {
            continue;
        }
        let bar = Rect::from_center_size(pos2(x + 0.5, whole.center().y), vec2(1.0, (h * tall).max(1.0)));
        p.rect_filled(bar, 0, colour);
    }
}

/// The Properties panel's Audio card from `top`: Volume (−30 "Muted" … +10 dB) and Offset (frames).
/// Its bottom.
pub fn card(ui: &mut Ui, session: &Session, left: f32, top: f32, w: f32) -> Option<f32> {
    let card = session.sound_card()?;
    let r = Rect::from_min_size(pos2(left, top), vec2(w, k::card_height(k::SLIDER_ROW * 2.0)));
    let p = ui.painter().clone();
    crate::properties::card(&p, r, "Audio");
    let span = card.volume_max - card.volume_min;
    let volume = Rect::from_min_size(pos2(r.left(), r.top() + k::CARD_HEADER), vec2(w, k::SLIDER_ROW));
    let at = ((card.volume - card.volume_min) / span, 0.0);
    let id = ui.scope_id().with("sound volume");
    let unit = tooncraft_core::chrome::slider::ValueUnit::Decibels;
    let written =
        crate::properties::Written { text: &card.volume_label, unit, min: card.volume_min, max: card.volume_max };
    if let Some(v) = crate::properties::slider_row(ui, volume, "Volume", written, at, id) {
        session.set_sound_volume(card.volume_min + v * span);
    }
    let offset = Rect::from_min_size(pos2(r.left(), volume.bottom()), vec2(w, k::SLIDER_ROW));
    let most = card.offset_max.max(1) as f32;
    let id = ui.scope_id().with("sound offset");
    if let Some(v) = crate::properties::slider_row(
        ui,
        offset,
        "Offset",
        crate::properties::Written {
            text: &card.offset.to_string(),
            unit: tooncraft_core::chrome::slider::ValueUnit::Plain,
            min: 0.0,
            max: most,
        },
        (card.offset as f32 / most, 0.0),
        id,
    ) {
        session.set_sound_offset(v * most);
    }
    Some(r.bottom())
}

#[cfg(test)]
mod output_tests {
    use super::*;

    /// No speakers as a scene with sound opens (or as the PC wakes): tried once, the app stayed
    /// silent until it was started again. Tried again a while later, not on every frame.
    #[test]
    fn speakers_that_couldnt_start_are_tried_again() {
        let mut ui = SoundUi::default();
        let (began, mut tries) = (Instant::now(), 0);
        for ms in (0..5_000).step_by(16) {
            ui.keep_output(true, began + Duration::from_millis(ms), || {
                tries += 1;
                Err("no device".to_owned())
            });
        }
        assert_eq!(tries, 3, "at 0, 2 and 4 seconds");
        // none is opened while nothing has sound, nor for the snapshot
        ui.keep_output(false, began + Duration::from_secs(60), || panic!("no sound wanted"));
        ui.quiet();
        ui.keep_output(true, began + Duration::from_secs(60), || panic!("quiet"));
    }
}
