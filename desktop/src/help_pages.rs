//! The Help card's pages over the screen (the projects screen's and the editor's): Leave a Review's
//! question first, then a row's page as a sheet with its title, Close, its words scrolling and its
//! link's button (the address opened in the system's browser). The words and the sheet's place are
//! the core's (`help`).

use egui::{Align2, Color32, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use tooncraft_core::help;

use crate::ui::{c, looks, medium, semibold};

/// What shows over the screen from the Help card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HelpPages {
    /// The page shown: its row's place in the Help card.
    pub page: Option<u32>,
    /// Leave a Review's question is up.
    pub asking: bool,
}

impl HelpPages {
    /// The Help card's row `row` was tapped: its page, or (`ask`) the question first.
    pub fn open(&mut self, row: u32, ask: bool) {
        if ask {
            self.asking = true;
        } else {
            self.page = Some(row);
        }
    }
}

/// The places of the rows the question leads to: Report an Issue's and Leave a Review's.
const REPORT_ROW: u32 = 2;
const REVIEW_ROW: u32 = 3;

/// Draws what shows from the Help card at `screen` and takes its taps.
pub fn show(ui: &mut Ui, screen: Rect, st: &mut HelpPages) {
    if st.asking {
        let q = help::review_question();
        let buttons = [(q.report.as_str(), false), (q.review.as_str(), false), (q.cancel.as_str(), false)];
        if let Some(i) = crate::projects::top_alert(ui, screen, &q.title, &q.message, &buttons) {
            st.asking = false;
            st.page = match i {
                0 => Some(REPORT_ROW),
                1 => Some(REVIEW_ROW),
                _ => None,
            };
        }
        return;
    }
    let Some(page) = st.page.and_then(help::help_page) else {
        st.page = None;
        return;
    };
    match sheet(ui, screen, &page) {
        Some(Tap::Close) => st.page = None,
        Some(Tap::Link(url)) => open_url(&url),
        None => {}
    }
}

enum Tap {
    Close,
    Link(String),
}

/// The page's sheet: the screen dimmed, the sheet where the core puts it, its bar (the title in
/// the middle, Close at the right, a line under them), its words scrolling under the bar, the link's
/// button after them. The dim and the sheet's look take the screen's presses; Close and the words
/// are over them.
fn sheet(ui: &mut Ui, screen: Rect, page: &help::HelpPage) -> Option<Tap> {
    let k = looks();
    let f = help::help_page_frame(screen.width(), screen.height());
    let card = Rect::from_min_size(screen.min + vec2(f.x, f.y), vec2(f.width, f.height));
    let id = ui.scope_id().with("help page");
    let bar = Rect::from_min_size(card.min, vec2(card.width(), help::PAGE_BAR));
    let close = Rect::from_min_size(
        pos2(bar.right() - help::PAGE_CLOSE_WIDTH, bar.top()),
        vec2(help::PAGE_CLOSE_WIDTH, help::PAGE_BAR),
    );
    egui::Area::new(id.with("look")).constrain(false).order(egui::Order::Foreground).fixed_pos(screen.min).show(
        ui.ctx(),
        |ui| {
            ui.allocate_rect(screen, Sense::click());
            let p = ui.painter();
            p.rect_filled(screen, 0, Color32::from_black_alpha((k.dim * 255.0) as u8));
            p.rect_filled(card, help::PAGE_RADIUS, c(k.help_fill));
            p.rect_stroke(card, help::PAGE_RADIUS, Stroke::new(1.0, c(k.help_border)), StrokeKind::Inside);
            p.text(bar.center(), Align2::CENTER_CENTER, &page.title, semibold(help::PAGE_TITLE_SIZE), c(k.help_row));
            p.text(
                pos2(close.right() - help::PAGE_INSET, close.center().y),
                Align2::RIGHT_CENTER,
                help::CLOSE,
                medium(help::PAGE_TITLE_SIZE),
                c(k.help_row),
            );
            p.line_segment(
                [pos2(card.left(), bar.bottom()), pos2(card.right(), bar.bottom())],
                Stroke::new(1.0, c(k.help_border)),
            );
        },
    );
    let mut tap = None;
    let closed = egui::Area::new(id.with("close"))
        .constrain(false)
        .order(egui::Order::Tooltip)
        .fixed_pos(close.min)
        .show(ui.ctx(), |ui| ui.allocate_rect(close, Sense::click()).clicked())
        .inner;
    if closed {
        tap = Some(Tap::Close);
    }
    // the words, scrolling between the bar and the sheet's bottom
    let body = Rect::from_min_max(
        pos2(card.left() + help::PAGE_INSET, bar.bottom() + 1.0),
        pos2(card.right() - help::PAGE_INSET, card.bottom() - 1.0),
    );
    egui::Area::new(id.with("words")).constrain(false).order(egui::Order::Tooltip).fixed_pos(body.min).show(
        ui.ctx(),
        |ui| {
            // (the area spans the words' box alone, for their presses; the bar's Close is beside it)
            ui.allocate_rect(body, Sense::hover());
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(body));
            let ui = &mut ui;
            let area = egui::ScrollArea::vertical().max_height(body.height());
            let salt = ("help page", &page.title);
            crate::scroll::area(ui, crate::scroll::ScrollList::HelpPage, salt, area, false, |ui| {
                ui.set_width(body.width());
                ui.add_space(help::PAGE_INSET);
                ui.spacing_mut().item_spacing.y = help::PAGE_GAP;
                let words = |t: &str| egui::RichText::new(t).font(medium(help::PAGE_TEXT_SIZE)).color(c(k.help_row));
                for para in &page.paragraphs {
                    match para.strip_prefix("- ") {
                        // a list item: its bullet, its words hanging beside it
                        Some(rest) => {
                            ui.horizontal_top(|ui| {
                                ui.add_space(help::PAGE_INDENT);
                                ui.label(words("•"));
                                ui.add(egui::Label::new(words(rest)).wrap());
                            });
                        }
                        None => {
                            ui.add(egui::Label::new(words(para)).wrap());
                        }
                    }
                }
                if let Some(link) = &page.link {
                    ui.add_space(help::PAGE_LINK_GAP - help::PAGE_GAP);
                    let w = ui.available_width();
                    let (r, response) = ui.allocate_exact_size(vec2(w, help::PAGE_LINK_HEIGHT), Sense::click());
                    ui.painter().rect_filled(r, help::PAGE_LINK_RADIUS, c(theme_accent()));
                    let font = medium(help::PAGE_TEXT_SIZE);
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, &link.label, font, Color32::WHITE);
                    if response.clicked() {
                        tap = Some(Tap::Link(link.url.clone()));
                    }
                }
                ui.add_space(help::PAGE_INSET);
            });
        },
    );
    tap
}

fn theme_accent() -> u32 {
    crate::ui::theme().accent1
}

/// Opens `url` in the system's browser.
pub fn open_url(url: &str) {
    let mut c = if cfg!(windows) {
        let mut c = std::process::Command::new("explorer");
        c.arg(url);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg(url);
        c
    } else {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(url);
        c
    };
    if let Err(e) = c.spawn() {
        log::warn!("opening a Help page's link: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_leads_to_the_report_and_review_pages() {
        let rows = tooncraft_core::projects::HELP_ROWS;
        assert_eq!(rows.get(REPORT_ROW as usize), Some(&"Report an Issue"));
        assert_eq!(rows.get(REVIEW_ROW as usize), Some(&"Leave a Review"));
        let mut st = HelpPages::default();
        st.open(3, true);
        assert!(st.asking && st.page.is_none());
        st = HelpPages::default();
        st.open(6, false);
        assert_eq!((st.page, st.asking), (Some(6), false));
    }
}
