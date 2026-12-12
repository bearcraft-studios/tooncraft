//! A panel a plugin draws itself (`Plugins::drawn_panel`), and the card a panel of its own page
//! shows (`Plugins::web_panel`: the desktop has no web view yet). Each floats where a plugin's panel
//! of rows does, under its title and Done; the drawn one's picture is painted op by op with egui's
//! painter, in its points, and touches on it are told back to the plugin in its points.

use std::collections::HashMap;

use egui::{Color32, CornerRadius, Painter, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use tooncraft_core::plugins::{DrawnAlign, DrawnOp, DrawnPanel, DrawnPointer, DrawnRect, Plugins};

use crate::ui::{c, theme};

/// The most points a path is filled through exactly when it isn't convex (beyond: as a fan).
const MOST_CUT: usize = 1024;

/// What the drawn panel keeps between frames (in egui's memory): its images, decoded once by plugin
/// and path, and where the touch on it last was, in its points, while one is down.
#[derive(Clone, Default)]
struct Kept {
    images: HashMap<String, Option<egui::TextureHandle>>,
    touch: Option<Pos2>,
}

fn kept_id() -> egui::Id {
    egui::Id::unique("plugin drawn panel kept")
}

/// The drawn panel showing, if one does, at `at` (its top right): painted, and its touches and size
/// told to its plugin. Whether one shows.
pub fn drawn(ui: &mut Ui, plugins: &Plugins, at: Pos2, screen: Rect) -> bool {
    let ctx = ui.ctx().clone();
    let Some(drawn) = plugins.drawn_panel() else {
        ctx.data_mut(|d| d.remove::<Kept>(kept_id()));
        return false;
    };
    let mut kept: Kept = ctx.data_mut(|d| d.get_temp(kept_id())).unwrap_or_default();
    // as big as it asked, kept to the window; the plugin draws for the size it shows at
    let most = vec2(screen.width() - 44.0, screen.bottom() - at.y - 80.0);
    let size = vec2(drawn.width.min(most.x), drawn.height.min(most.y)).max(vec2(1.0, 1.0));
    plugins.drawn_panel_size(size.x, size.y);
    let width = size.x + 24.0;
    let origin = pos2(at.x - width, at.y);
    let area =
        egui::Area::new(ui.scope_id().with("plugin drawn panel"))
            .order(egui::Order::Foreground)
            .default_pos(origin)
            .movable(true);
    let mut done = false;
    area.show(&ctx, |ui| {
        frame().show(ui, |ui| {
            ui.set_width(size.x);
            done = title_bar(ui, &drawn.title);
            let (picture, touched) = ui.allocate_exact_size(size, Sense::click_and_drag());
            kept.touched(plugins, &touched, picture.min);
            let painter = ui.painter().with_clip_rect(picture);
            kept.paint(&ctx, plugins, &drawn, &painter, picture.min);
        });
    });
    if done {
        kept.cancel(plugins);
        plugins.close_panel();
    }
    ctx.data_mut(|d| d.insert_temp(kept_id(), kept));
    true
}

/// The card a panel of a plugin's own page shows on the desktop, at `at` (its top right): its title
/// and Done, and that it needs a web view. Whether one shows.
pub fn web_card(ui: &mut Ui, plugins: &Plugins, at: Pos2) -> bool {
    let Some(web) = plugins.web_panel() else { return false };
    let width = 320.0;
    let area = egui::Area::new(ui.scope_id().with("plugin web card"))
        .order(egui::Order::Foreground)
        .default_pos(pos2(at.x - width, at.y))
        .movable(true);
    let mut done = false;
    area.show(ui.ctx(), |ui| {
        frame().show(ui, |ui| {
            ui.set_width(width - 24.0);
            done = title_bar(ui, &web.title);
            let said = "This panel needs a web view, which the desktop app doesn't have yet.";
            ui.label(RichText::new(said).size(15.0).color(c(theme().settings_label)));
        });
    });
    if done {
        plugins.close_panel();
    }
    true
}

/// A floating panel's frame, as the plugins' panels of rows have.
fn frame() -> egui::Frame {
    egui::Frame::new()
        .fill(c(theme().background3))
        .stroke(Stroke::new(1.0, c(theme().popover_border)))
        .corner_radius(CornerRadius::same(13))
        .inner_margin(egui::Margin::same(12))
}

/// Its title and Done: whether Done was clicked.
fn title_bar(ui: &mut Ui, title: &str) -> bool {
    let mut done = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).font(crate::ui::bold(20.0)).color(c(theme().foreground)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let words = RichText::new("Done").size(17.0).color(c(theme().accent1));
            done = ui.add(egui::Label::new(words).sense(Sense::click())).clicked();
        });
    });
    done
}

impl Kept {
    /// A touch on its picture told, in its points: down as it starts, each move, up as it lifts.
    fn touched(&mut self, plugins: &Plugins, response: &egui::Response, origin: Pos2) {
        let at = response.interact_pointer_pos().map(|p| (p - origin).to_pos2());
        match (response.is_pointer_button_down_on(), at, self.touch) {
            (true, Some(at), None) => {
                plugins.drawn_panel_pointer(DrawnPointer::Down, at.x, at.y, None);
                self.touch = Some(at);
            }
            (true, Some(at), Some(was)) if at != was => {
                plugins.drawn_panel_pointer(DrawnPointer::Move, at.x, at.y, None);
                self.touch = Some(at);
            }
            (false, _, Some(was)) => {
                plugins.drawn_panel_pointer(DrawnPointer::Up, was.x, was.y, None);
                self.touch = None;
            }
            _ => {}
        }
    }

    /// A touch on it going elsewhere (it closed): told.
    fn cancel(&mut self, plugins: &Plugins) {
        if let Some(was) = self.touch.take() {
            plugins.drawn_panel_pointer(DrawnPointer::Cancel, was.x, was.y, None);
        }
    }

    /// Its picture painted in order from `origin`, each clip holding for the ops after it.
    fn paint(&mut self, ctx: &egui::Context, plugins: &Plugins, drawn: &DrawnPanel, whole: &Painter, origin: Pos2) {
        let at = |x: f32, y: f32| origin + vec2(x, y);
        let area = |r: &DrawnRect| Rect::from_min_size(at(r.x, r.y), vec2(r.width, r.height));
        let mut painter = whole.clone();
        for op in &drawn.ops {
            match op {
                DrawnOp::Rect { rect, radius, fill, stroke, width } => {
                    let fill = fill.map_or(Color32::TRANSPARENT, colour);
                    let stroke = stroke.map_or(Stroke::NONE, |c| Stroke::new(*width, colour(c)));
                    painter.rect(area(rect), *radius, fill, stroke, StrokeKind::Middle);
                }
                DrawnOp::Line { x1, y1, x2, y2, colour: c, width } => {
                    painter.line_segment([at(*x1, *y1), at(*x2, *y2)], Stroke::new(*width, colour(*c)));
                }
                DrawnOp::Path { points, closed, fill, stroke, width } => {
                    let points: Vec<Pos2> = points.as_chunks::<2>().0.iter().map(|[x, y]| at(*x, *y)).collect();
                    if let (Some(fill), true) = (fill, points.len() >= 3) {
                        painter.add(filled(&points, colour(*fill)));
                    }
                    if let Some(c) = stroke {
                        let stroke = Stroke::new(*width, colour(*c));
                        let shape = if *closed {
                            egui::Shape::closed_line(points, stroke)
                        } else {
                            egui::Shape::line(points, stroke)
                        };
                        painter.add(shape);
                    }
                }
                DrawnOp::Text { x, y, text, size, colour: c, align } => {
                    let galley = painter.layout_no_wrap(text.clone(), egui::FontId::proportional(*size), colour(*c));
                    // on its baseline at its point
                    let baseline = galley.rows.first().map_or(0.0, |row| {
                        row.pos.y + row.row.glyphs.first().map_or(row.row.height() * 0.8, |g| g.pos.y)
                    });
                    let shift = match align {
                        DrawnAlign::Start => 0.0,
                        DrawnAlign::Middle => galley.size().x / 2.0,
                        DrawnAlign::End => galley.size().x,
                    };
                    painter.galley(at(*x - shift, *y - baseline), galley, colour(*c));
                }
                DrawnOp::Image { asset, rect } => {
                    if let Some(texture) = self.image(ctx, plugins, &drawn.plugin, asset) {
                        let whole_texture = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                        painter.image(texture.id(), area(rect), whole_texture, Color32::WHITE);
                    }
                }
                DrawnOp::Clip { rect } => {
                    painter = match rect {
                        Some(rect) => whole.with_clip_rect(area(rect).intersect(whole.clip_rect())),
                        None => whole.clone(),
                    };
                }
            }
        }
    }

    /// Image `asset` of plugin `plugin`, decoded once and kept (none if it has none, or it doesn't
    /// decode).
    fn image(
        &mut self,
        ctx: &egui::Context,
        plugins: &Plugins,
        plugin: &str,
        asset: &str,
    ) -> Option<egui::TextureHandle> {
        let key = format!("{plugin}/{asset}");
        self.images
            .entry(key.clone())
            .or_insert_with(|| {
                let bytes = plugins.drawn_panel_image(asset.to_owned())?;
                let decoded = image::load_from_memory(&bytes).ok()?.to_rgba8();
                let size = [decoded.width() as usize, decoded.height() as usize];
                let picture = egui::ColorImage::from_rgba_unmultiplied(size, decoded.as_raw());
                Some(ctx.load_texture(format!("drawn {key}"), picture, egui::TextureOptions::LINEAR))
            })
            .clone()
    }
}

/// A drawn panel's colour, 0xRRGGBBAA.
fn colour(rgba: u32) -> Color32 {
    let [r, g, b, a] = rgba.to_be_bytes();
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// The inside of the polygon through `points` filled (as the other painters fill it, whether it is
/// convex or not): cut into triangles by their ears.
fn filled(points: &[Pos2], fill: Color32) -> egui::Shape {
    let mut mesh = egui::Mesh::default();
    for p in points {
        mesh.colored_vertex(*p, fill);
    }
    for [a, b, c] in triangles(points) {
        mesh.add_triangle(a, b, c);
    }
    egui::Shape::mesh(mesh)
}

/// Twice the signed area of triangle `a`, `b`, `c` (positive turning one way).
fn turn(a: Pos2, b: Pos2, c: Pos2) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

/// The polygon through `points` cut into triangles (indices into them): by its ears, or as a fan
/// from its first point if it has too many points or crosses itself so no ear is found.
fn triangles(points: &[Pos2]) -> Vec<[u32; 3]> {
    let n = points.len();
    let fan = || (1..n.saturating_sub(1)).map(|i| [0, i as u32, i as u32 + 1]).collect::<Vec<_>>();
    if !(3..=MOST_CUT).contains(&n) {
        return fan();
    }
    let point = |i: usize| points.get(i).copied().unwrap_or(Pos2::ZERO);
    // the way it winds, so an ear turns the same way
    let area: f32 = (0..n).map(|i| turn(Pos2::ZERO, point(i), point((i + 1) % n))).sum();
    let way = if area < 0.0 { -1.0 } else { 1.0 };
    let mut left: Vec<usize> = (0..n).collect();
    let mut cut = Vec::with_capacity(n - 2);
    while left.len() > 3 {
        let m = left.len();
        let corner = |i: usize| left.get(i % m).copied().unwrap_or(0);
        let ear = (0..m).find(|&i| {
            let (a, b, c) = (corner(i + m - 1), corner(i), corner(i + 1));
            let (pa, pb, pc) = (point(a), point(b), point(c));
            if turn(pa, pb, pc) * way <= 0.0 {
                return false;
            }
            // no other corner inside it
            !left.iter().any(|&j| {
                let pj = point(j);
                j != a
                    && j != b
                    && j != c
                    && turn(pa, pb, pj) * way >= 0.0
                    && turn(pb, pc, pj) * way >= 0.0
                    && turn(pc, pa, pj) * way >= 0.0
            })
        });
        let Some(i) = ear else { return fan() };
        cut.push([corner(i + m - 1) as u32, corner(i) as u32, corner(i + 1) as u32]);
        left.remove(i);
    }
    if let [a, b, c] = left.as_slice() {
        cut.push([*a as u32, *b as u32, *c as u32]);
    }
    cut
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area_of(points: &[Pos2], cut: &[[u32; 3]]) -> f32 {
        cut.iter()
            .map(|[a, b, c]| turn(points[*a as usize], points[*b as usize], points[*c as usize]).abs() / 2.0)
            .sum()
    }

    #[test]
    fn a_path_that_isn_t_convex_is_filled_inside_and_nowhere_else() {
        // an L: 3 by 3 less a 2 by 2 corner, area 5
        let l = [(0.0, 0.0), (3.0, 0.0), (3.0, 1.0), (1.0, 1.0), (1.0, 3.0), (0.0, 3.0)].map(|(x, y)| pos2(x, y));
        let cut = triangles(&l);
        assert_eq!(cut.len(), 4);
        assert!((area_of(&l, &cut) - 5.0).abs() < 1e-4, "{cut:?}");
        // either way round
        let mut back = l;
        back.reverse();
        assert!((area_of(&back, &triangles(&back)) - 5.0).abs() < 1e-4);
        // a convex one, and too few points
        let square = [(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)].map(|(x, y)| pos2(x, y));
        assert!((area_of(&square, &triangles(&square)) - 4.0).abs() < 1e-4);
        assert!(triangles(&square[..2]).is_empty());
        assert_eq!(colour(0x3366_99cc), Color32::from_rgba_unmultiplied(0x33, 0x66, 0x99, 0xcc));
    }
}
