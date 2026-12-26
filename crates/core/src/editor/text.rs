//! Text layers in the editor: the text tool's tap putting a new one in, and the Properties panel's
//! cards for a text layer (Font, Style, Layout, Trim), keyed in keyframe mode.

use crate::editor::Step;
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::keyframes::{KeyValue, Keyframes};
use tooncraft_engine::project::{DrawingLayer, Id, Project};
use tooncraft_engine::text::{self, TextAlign, TextArt, fonts};

use super::Editor;
use super::effects::{EffectCard, EffectControl, EffectRowKind, Format, Well, colour, row, slider};
use super::keys::OpacityKeying;

/// The Text Alignment list, in its order.
const ALIGNMENTS: [&str; 3] = ["Left", "Center", "Right"];

/// The Font Size slider's ends, pixels.
pub const FONT_SIZES: (f32, f32) = (1.0, 512.0);

/// Whether `control` is one of a text layer's cards'.
pub fn is_text_control(control: EffectControl) -> bool {
    use EffectControl as C;
    matches!(
        control,
        C::TextTypeface
            | C::TextStyle
            | C::TextFontSize
            | C::TextColor
            | C::TextStrokeColor
            | C::TextStrokeWidth
            | C::TextAlignment
            | C::TextLineSpacing
            | C::TextLetterSpacing
            | C::TextEndTrim
    )
}

/// The channel a text card's slider or well keys, its range, and the name its undo step merges by.
fn channel_of(control: EffectControl) -> Option<(&'static str, (f32, f32), &'static str)> {
    use EffectControl as C;
    Some(match control {
        C::TextFontSize => (text::FONT_SIZE, FONT_SIZES, "font size change"),
        C::TextStrokeWidth => (text::STROKE_WIDTH, (0.0, 1.0), "stroke width change"),
        C::TextLineSpacing => (text::LINE_SPACING, (0.0, 2.0), "line spacing change"),
        C::TextLetterSpacing => (text::LETTER_SPACING, (-0.2, 1.0), "letter spacing change"),
        C::TextEndTrim => (text::END_TRIM, (0.0, 1.0), "trim"),
        _ => return None,
    })
}

/// A colour as a key holds it.
fn colour_value(c: Rgba) -> KeyValue {
    let c = c.clamped();
    KeyValue::Other(serde_json::json!({"r": c.r, "g": c.g, "b": c.b, "a": c.a}))
}

/// Sets `art`'s own value of `channel` (its plain value, where it has no keys).
fn set_plain(art: &mut TextArt, channel: &str, value: &KeyValue) {
    let float = || if let KeyValue::Float(v) = value { Some(*v) } else { None };
    let colour = || -> Option<Rgba> {
        let KeyValue::Other(v) = value else { return None };
        let part = |k: &str| v.get(k).and_then(serde_json::Value::as_f64).map(|x| x as f32);
        Some(Rgba::new(part("r")?, part("g")?, part("b")?, part("a").unwrap_or(1.0)))
    };
    match channel {
        text::FONT_SIZE => art.size = float().unwrap_or(art.size),
        text::STROKE_WIDTH => art.stroke_width = float().unwrap_or(art.stroke_width),
        text::LINE_SPACING => art.line_spacing = float().unwrap_or(art.line_spacing),
        text::LETTER_SPACING => art.letter_spacing = float().unwrap_or(art.letter_spacing),
        text::END_TRIM => art.end_trim = float().unwrap_or(art.end_trim),
        text::COLOUR => art.colour = colour().unwrap_or(art.colour),
        text::STROKE_COLOUR => art.stroke_colour = colour().unwrap_or(art.stroke_colour),
        _ => {}
    }
}

/// Keys `channel` of text layer `l` at the current frame with `value` where it has keys or
/// keyframe mode adds them (the first key also on frame 0 when asked, holding its own value), else
/// sets its own value; its picture drawn again. Whether it changed.
fn set_value(keying: &OpacityKeying, l: &mut DrawingLayer, channel: &str, value: KeyValue) -> bool {
    let Some(art) = l.text.as_mut() else { return false };
    let before = (art.clone(), l.keyframes.clone());
    if l.keyframes.channel(channel).is_some() || keying.adds() {
        let base = keying.first_key().then(|| art.value_at(&Keyframes::default(), channel, 0)).flatten();
        keying.key_at(&mut l.keyframes, channel, value, base);
    } else {
        set_plain(art, channel, &value);
    }
    let changed = l.text.as_ref().is_some_and(|a| *a != before.0) || l.keyframes != before.1;
    if changed {
        l.redraw();
    }
    changed
}

/// The typeface a font name shows: "System Font" for the interface font's names, the family of a
/// face we have (built in, imported or the system's), else the name up to its first hyphen (a
/// PostScript name's family part).
pub fn typeface_of(font: &str) -> String {
    if fonts::system_style(font).is_some() {
        return fonts::SYSTEM_FONT.to_owned();
    }
    if let Some(f) = fonts::find(font) {
        return f.family.clone();
    }
    font.split('-').next().unwrap_or(font).to_owned()
}

/// The style a font name shows: the interface font's label, the style of a face we have, else the
/// part of the name after its first hyphen ("Regular" without one).
pub fn style_of(font: &str) -> String {
    if let Some(i) = fonts::system_style(font) {
        return fonts::SYSTEM_STYLES.get(i).copied().unwrap_or("Regular").to_owned();
    }
    if let Some(f) = fonts::find(font) {
        return f.style.clone();
    }
    font.split_once('-').map_or("Regular", |(_, s)| s).to_owned()
}

/// The Typeface list for a layer naming `font`: the family of every face we have (built in,
/// imported, the system's) and "System Font", with the layer's own typeface where it is another;
/// sorted by their characters' codes.
pub fn typefaces(font: &str) -> Vec<String> {
    let mut list = fonts::families();
    for extra in [fonts::SYSTEM_FONT.to_owned(), typeface_of(font)] {
        if let Err(at) = list.binary_search(&extra) {
            list.insert(at, extra);
        }
    }
    list
}

/// The faces of family `typeface`, lightest first, each weight's upright one before its italic.
fn faces_of(typeface: &str) -> Vec<&'static fonts::FaceEntry> {
    let mut family = fonts::family_faces(typeface);
    family.sort_by_key(|f| (f.weight, f.italic));
    family
}

/// The Style list for a layer naming `font`, with the font name each style picks: the interface
/// font's 18; each face of a family we have (lightest first); else the name's own style alone.
pub fn styles(font: &str) -> Vec<(String, String)> {
    let typeface = typeface_of(font);
    if typeface == fonts::SYSTEM_FONT {
        return fonts::SYSTEM_STYLES.iter().map(|s| ((*s).to_owned(), format!("{} {s}", fonts::SYSTEM_FONT))).collect();
    }
    let ours: Vec<(String, String)> =
        faces_of(&typeface).into_iter().map(|f| (f.style.clone(), f.postscript.clone())).collect();
    if ours.is_empty() { vec![(style_of(font), font.to_owned())] } else { ours }
}

/// The face standing for family `typeface`: its upright face nearest the regular weight (else its
/// first); none for a family we don't have.
fn family_face(typeface: &str) -> Option<&'static fonts::FaceEntry> {
    let family = faces_of(typeface);
    let upright = family.iter().filter(|f| !f.italic).min_by_key(|f| (i32::from(f.weight) - 400).abs());
    upright.or_else(|| family.first()).copied()
}

/// The font name picking typeface `typeface` gives: the interface font's Regular for "System
/// Font", the family's upright face nearest the regular weight (else its first) for a family we
/// have; none for another.
fn font_for_typeface(typeface: &str) -> Option<String> {
    if typeface == fonts::SYSTEM_FONT {
        return Some(format!("{} Regular", fonts::SYSTEM_FONT));
    }
    family_face(typeface).map(|f| f.postscript.clone())
}

/// The face a Typeface row's name is drawn in: the interface font's for "System Font", the
/// family's own face, else (a family we don't have) the interface font's.
pub fn typeface_face(typeface: &str) -> Option<&'static fonts::FaceEntry> {
    let interface = || fonts::built_in().first();
    if typeface == fonts::SYSTEM_FONT {
        return interface();
    }
    family_face(typeface).or_else(interface)
}

/// A new text layer's font size: this share of the canvas's shorter side, at most
/// [`NEW_SIZE_MOST`].
pub const NEW_SIZE_SHARE: f32 = 0.12;
pub const NEW_SIZE_MOST: f32 = 100.0;

impl Editor {
    /// The text tool's tap at screen point `at`: a new text layer "Layer N" right above the
    /// selected layer, beside it (a selected group is not entered), empty, black, in the default
    /// font at [`NEW_SIZE_SHARE`] of the canvas's shorter side (at most [`NEW_SIZE_MOST`]), its box's
    /// top left (its origin and pivot) at the tap; selected. An empty frame gets a drawing first;
    /// a locked or hidden row or a group of rows takes none. One undo step. Whether it was put in.
    pub(super) fn add_text_layer(&mut self, at: Vec2) -> bool {
        let Some(on_canvas) = self.view.screen_to_canvas(at) else { return false };
        let Some(row) = self.clip().and_then(|c| c.layers.get(self.layer)) else { return false };
        if row.locked || !row.visible || !row.holds_drawings() {
            return false;
        }
        let (w, h) = self.canvas_size();
        let size = (NEW_SIZE_SHARE * w.min(h) as f32).clamp(text::layout::SMALLEST_SIZE, NEW_SIZE_MOST);
        self.step(Step::NewTextLayer, |e| {
            if e.current_drawing_index().is_none() {
                // made as Add Drawing makes one on an empty frame
                let drawing = e.project.new_drawing(e.frame, e.drawing_length.max(1));
                if !e.add_on_row(e.layer, drawing) {
                    return false;
                }
                e.drawing_layer = 0;
            }
            let Some(names) = e.current_drawing().map(|d| d.layers.iter().map(|l| l.name.clone()).collect::<Vec<_>>())
            else {
                return false;
            };
            let name = Project::free_name("Layer", names.iter().map(String::as_str));
            let mut layer = e.project.new_text_layer(&name, TextArt { size, ..TextArt::default() });
            let chosen = e.drawing_layer;
            let Some(d) = e.current_drawing_mut() else { return false };
            let k = chosen.min(d.layers.len().saturating_sub(1));
            layer.depth = d.layers.get(k).map_or(0, |t| t.depth);
            let k = k.min(d.layers.len());
            d.layers.insert(k, layer);
            d.settle_groups();
            e.drawing_layer = k;
            // the tap in the space the layer sits in (its groups' undone)
            let place = e.drawing_layer_world(k).and_then(|m| m.inverse()).map_or(on_canvas, |b| b.apply(on_canvas));
            if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(k)) {
                l.transform.position = place;
            }
            e.clear_secondary_in_step();
            true
        })
    }
}

impl Editor {
    /// The selected drawing layer's index when it is a text layer.
    pub(super) fn text_index(&self) -> Option<usize> {
        let i = self.selected_drawing_layer();
        self.current_drawing()?.layers.get(i)?.is_text().then_some(i)
    }

    /// The Properties panel's cards for a selected text layer, after its Transform card: Font
    /// (Typeface, Style, Font Size), Style (Color, Stroke Color, Stroke Width), Layout (Text
    /// Alignment, Line Spacing, Letter Spacing) and Trim (End Trim), their values at the current
    /// frame. None for another layer.
    pub fn text_cards(&self) -> Vec<EffectCard> {
        let Some(l) = self.text_index().and_then(|i| self.current_drawing()?.layers.get(i)) else { return Vec::new() };
        let Some(art) = l.text.as_ref() else { return Vec::new() };
        let s = art.style_at(&l.keyframes, self.local_frame().unwrap_or(0));
        let choice = |control, label: &str, options: Vec<String>, chosen: usize| {
            row(control, label, EffectRowKind::Choice { options, chosen: chosen as u32 })
        };
        let typefaces = typefaces(&art.font);
        let typeface = typeface_of(&art.font);
        let chosen_face = typefaces.iter().position(|t| *t == typeface).unwrap_or(0);
        let styles = styles(&art.font);
        let chosen_style = styles.iter().position(|(_, f)| *f == art.font).unwrap_or(0);
        let align = match art.align {
            TextAlign::Left => 0,
            TextAlign::Center => 1,
            TextAlign::Right => 2,
        };
        use EffectControl as C;
        let id = l.id;
        vec![
            EffectCard {
                id,
                title: "Font".to_owned(),
                rows: vec![
                    choice(C::TextTypeface, "Typeface", typefaces, chosen_face),
                    choice(C::TextStyle, "Style", styles.into_iter().map(|(label, _)| label).collect(), chosen_style),
                    slider(C::TextFontSize, "Font Size", s.size, FONT_SIZES, Format::Px(1)),
                ],
            },
            EffectCard {
                id,
                title: "Style".to_owned(),
                rows: vec![
                    colour(C::TextColor, "Color", s.colour, true),
                    colour(C::TextStrokeColor, "Stroke Color", s.stroke_colour, true),
                    slider(C::TextStrokeWidth, "Stroke Width", s.stroke_width, (0.0, 1.0), Format::Percent(0)),
                ],
            },
            EffectCard {
                id,
                title: "Layout".to_owned(),
                rows: vec![
                    choice(C::TextAlignment, "Text Alignment", ALIGNMENTS.map(str::to_owned).to_vec(), align),
                    slider(C::TextLineSpacing, "Line Spacing", s.line_spacing, (0.0, 2.0), Format::Percent(0)),
                    slider(C::TextLetterSpacing, "Letter Spacing", s.letter_spacing, (-0.2, 1.0), Format::Percent(0)),
                ],
            },
            EffectCard {
                id,
                title: "Trim".to_owned(),
                rows: vec![slider(C::TextEndTrim, "End Trim", s.end_trim, (0.0, 1.0), Format::Percent(0))],
            },
        ]
    }

    /// A text card's slider moved to `value` (one undo step while it moves), kept within the
    /// slider's ends: keyed at the current frame where that property has keys or keyframe mode
    /// adds them, else its own value.
    pub(super) fn set_text_number(&mut self, control: EffectControl, value: f32) -> bool {
        let Some(i) = self.text_index() else { return false };
        let Some(id) = self.current_drawing().and_then(|d| d.layers.get(i)).map(|l| l.id) else { return false };
        let Some((channel, (low, high), merge)) = channel_of(control) else { return false };
        if !value.is_finite() {
            return false;
        }
        let v = value.clamp(low, high);
        let keying = self.opacity_keying();
        self.step_merging(Step::TextStyle, (merge, id), |e| {
            let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(i)) else { return false };
            set_value(&keying, l, channel, KeyValue::Float(v))
        })
    }

    /// A text card's list picked: Typeface (the family's regular face; "System Font" its
    /// Regular), Style (that face) or Text Alignment, none keyed; a new typeface or style puts the
    /// pivot back on the box's middle. One undo step.
    pub(super) fn choose_text_option(&mut self, control: EffectControl, index: usize) -> bool {
        let Some(i) = self.text_index() else { return false };
        let Some(font) = self.current_drawing().and_then(|d| d.layers.get(i)?.text.as_ref()).map(|a| a.font.clone())
        else {
            return false;
        };
        let new_font = match control {
            EffectControl::TextTypeface => typefaces(&font).get(index).and_then(|t| font_for_typeface(t)),
            EffectControl::TextStyle => styles(&font).into_iter().nth(index).map(|(_, f)| f),
            _ => None,
        };
        self.edit_drawing_layer(Step::TextStyle, i, |l| {
            let Some(art) = l.text.as_mut() else { return false };
            let before = art.clone();
            match (control, index) {
                (EffectControl::TextAlignment, 0) => art.align = TextAlign::Left,
                (EffectControl::TextAlignment, 1) => art.align = TextAlign::Center,
                (EffectControl::TextAlignment, 2) => art.align = TextAlign::Right,
                (EffectControl::TextTypeface | EffectControl::TextStyle, _) => match &new_font {
                    Some(f) => art.font = f.clone(),
                    None => return false,
                },
                _ => return false,
            }
            let changed = *art != before;
            if changed {
                let refit = before.font != art.font;
                l.redraw();
                if refit {
                    l.settle_pivot();
                }
            }
            changed
        })
    }

    /// Opens the selected text layer's Color (or `stroke`: Stroke Color) well: the colour picker
    /// shows and changes it until [`Editor::end_effect_colour`]. False when no text layer is
    /// selected.
    pub fn edit_text_colour(&mut self, stroke: bool) -> bool {
        let Some(id) = self.text_index().and_then(|i| self.current_drawing()?.layers.get(i)).map(|l| l.id) else {
            return false;
        };
        let brush_hue = self.colour_target.map_or(self.hue, |(_, h)| h);
        self.colour_target = Some((Well::Text { id, stroke }, brush_hue));
        if let Some(c) = self.text_colour(id, stroke) {
            let (h, s, _) = c.to_hsv();
            if s > 0.0 {
                self.hue = h;
            }
        }
        self.changed();
        true
    }

    /// The colour a text layer's well shows at the current frame (`stroke`: its stroke's).
    pub(super) fn text_colour(&self, id: Id, stroke: bool) -> Option<Rgba> {
        let l = self.current_drawing()?.layers.iter().find(|l| l.id == id)?;
        let s = l.text.as_ref()?.style_at(&l.keyframes, self.local_frame().unwrap_or(0));
        Some(if stroke { s.stroke_colour } else { s.colour })
    }

    /// Sets a text layer's colour or stroke colour (straight alpha, kept as it was; a clear one
    /// made opaque, so what is picked shows; `exact`: `c` as it is, alpha and all), keyed as its
    /// sliders are. Changes in a row make one undo step.
    pub(super) fn set_text_colour(&mut self, id: Id, stroke: bool, c: Rgba, exact: bool) -> bool {
        let Some(i) = self.current_drawing().and_then(|d| d.layers.iter().position(|l| l.id == id)) else {
            return false;
        };
        let was = self.text_colour(id, stroke).map_or(0.0, |w| w.a);
        let value =
            colour_value(if exact { c.clamped() } else { c.clamped().with_alpha(if was > 0.0 { was } else { 1.0 }) });
        let keying = self.opacity_keying();
        let (channel, merge) =
            if stroke { (text::STROKE_COLOUR, "stroke color change") } else { (text::COLOUR, "fill color change") };
        self.step_merging(Step::TextColour, (merge, id), |e| {
            let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(i)) else { return false };
            set_value(&keying, l, channel, value)
        })
    }
}

impl Editor {
    /// The Typeface list of the selected text layer (see [`typefaces`]) and its typeface's place
    /// in it; none when no text layer is selected.
    pub fn typeface_list(&self) -> Option<(Vec<String>, Option<usize>)> {
        let font = self.current_drawing()?.layers.get(self.text_index()?)?.text.as_ref()?.font.clone();
        let list = typefaces(&font);
        let typeface = typeface_of(&font);
        let chosen = list.iter().position(|t| *t == typeface);
        Some((list, chosen))
    }

    /// Typeface `index` of the list picked for the selected text layer (its family's regular face;
    /// "System Font" its Regular); one undo step. Whether it changed.
    pub fn choose_typeface(&mut self, index: usize) -> bool {
        self.choose_text_option(EffectControl::TextTypeface, index)
    }

    /// Draws every text layer of the project again: the faces their fonts name may have come
    /// (fonts imported, or the system's read).
    pub fn redraw_texts(&mut self) {
        let p = &mut self.project;
        let mut any = false;
        for clip in p.scenes.iter_mut().chain(p.symbols.iter_mut().map(|s| &mut *s.clip)) {
            for row in &mut clip.layers {
                for d in &mut row.drawings {
                    for l in d.layers.iter_mut().filter(|l| l.is_text()) {
                        l.redraw();
                        any = true;
                    }
                }
            }
        }
        if any {
            self.changed();
        }
    }
}

#[cfg(test)]
mod tests {
    use tooncraft_engine::colour::Rgba;
    use tooncraft_engine::geom::Vec2;
    use tooncraft_engine::project::DrawingLayer;
    use tooncraft_engine::project::Project;
    use tooncraft_engine::text::{self, TextAlign, TextArt};

    use super::typefaces;
    use crate::editor::effects::{EffectControl, EffectRowKind};
    use crate::editor::{Editor, Tool, Viewport};

    fn layer(e: &Editor) -> &DrawingLayer {
        &e.current_drawing().unwrap().layers[0]
    }

    fn art(e: &Editor) -> &TextArt {
        layer(e).text.as_ref().unwrap()
    }

    /// A project of 200 × 100 whose drawing holds a pixel layer under a text layer "Title" (black
    /// "Hi" 40 px at (20, 20)).
    fn editor() -> Editor {
        let mut p = Project::new("t", 200, 100, 24);
        let mut title = p.new_text_layer("Title", TextArt { text: "Hi".into(), size: 40.0, ..TextArt::default() });
        title.transform.position = Vec2::new(20.0, 20.0);
        if let Some(d) = p.scenes[0].layers[0].drawings.first_mut() {
            d.layers.insert(0, title);
        }
        let mut e = Editor::new(p);
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        e.drawing_layer = 0;
        e
    }

    fn drag(e: &mut Editor, pts: &[(f32, f32)]) -> bool {
        let v = e.view().to_screen();
        let mut it = pts.iter().map(|&(x, y)| v.apply(Vec2::new(x, y)));
        let Some(first) = it.next() else { return false };
        if !e.stroke_begin(first, 1.0) {
            return false;
        }
        for p in it {
            e.stroke_to(p, 1.0);
        }
        e.stroke_end();
        true
    }

    /// The keyboard over the box typed into: the canvas pans up just enough that the box ends 25
    /// above it (never past the top bar) and stays there when the keyboard goes or the typing
    /// ends; a keyboard short of the box moves nothing.
    #[test]
    fn typing_lifts_the_canvas_above_the_keyboard_and_lets_it_down_after() {
        let mut e = editor();
        e.set_viewport(Viewport { width: 300.0, height: 400.0, density: 1.0, insets: [0.0, 50.0, 0.0, 0.0] });
        e.tap_tool(Tool::Text);
        e.begin_text_edit(0, 0);
        let bottom = |e: &Editor| e.text_gizmo(false).unwrap().frame.iter().map(|p| p.y).fold(f32::MIN, f32::max);
        let top = |e: &Editor| e.text_gizmo(false).unwrap().frame.iter().map(|p| p.y).fold(f32::MAX, f32::min);
        let before = e.view().to_screen();
        let same = |e: &Editor| {
            let m = e.view().to_screen();
            [m.a - before.a, m.b - before.b, m.c - before.c, m.d - before.d, m.e - before.e, m.f - before.f]
                .iter()
                .all(|v| v.abs() < 1e-3)
        };
        e.set_keyboard_cover(10.0);
        assert!(same(&e));
        e.set_keyboard_cover(200.0);
        assert!((bottom(&e) - (400.0 - 200.0 - 25.0)).abs() < 0.01, "{}", bottom(&e));
        // asked again: nothing more to do
        let lifted = e.view();
        e.set_keyboard_cover(200.0);
        assert_eq!(e.view(), lifted);
        // a taller keyboard: up to the top bar, no further
        e.set_keyboard_cover(300.0);
        assert!((top(&e) - 50.0).abs() < 0.01, "{}", top(&e));
        // the keyboard gone: it stays panned, no longer the fitted view
        let lifted = e.view();
        e.set_keyboard_cover(0.0);
        assert_eq!(e.view(), lifted);
        assert!(!same(&e));
        e.set_viewport(Viewport { width: 300.0, height: 401.0, density: 1.0, insets: [0.0, 50.0, 0.0, 0.0] });
        assert_eq!(e.view(), lifted);
    }

    #[test]
    fn a_text_layer_shows_as_one_in_the_layers_panel() {
        let e = editor();
        let rows = e.drawing_layers();
        let t = &rows[0];
        assert!(t.text && !t.vector && !t.path && !t.symbol && !t.group);
        assert_eq!(t.kind_label, "Text Layer");
        assert!(!rows[1].text);
        // its badge is the letter, the pixel layer's under it the grid of pixels
        assert_eq!((t.badge, rows[1].badge), (crate::icons::Icon::Text, crate::icons::Icon::BadgePixel));
        // its picture is its text, drawn where its transform puts it
        let l = &e.current_drawing().unwrap().layers[0];
        assert!(!l.pixels.is_clear() && l.is_text() && !l.is_pixel());
    }

    #[test]
    fn a_brush_on_a_text_layer_paints_a_new_layer_above_it() {
        let mut e = editor();
        e.tap_tool(Tool::Brush);
        assert!(drag(&mut e, &[(30.0, 80.0), (90.0, 80.0)]));
        let d = e.current_drawing().unwrap();
        assert_eq!(d.layers.len(), 3);
        assert!(d.layers[0].is_pixel() && !d.layers[0].pixels.is_clear());
        assert!(d.layers[1].is_text());
        assert_eq!(d.layers[1].text.as_ref().unwrap().text, "Hi");
        // the eraser, the smudge and the fill leave it alone
        let mut e = editor();
        let before = e.current_drawing().unwrap().clone();
        for tool in [Tool::Eraser, Tool::Smudge, Tool::Fill] {
            e.tap_tool(tool);
            drag(&mut e, &[(25.0, 40.0), (60.0, 45.0)]);
            assert_eq!(e.current_drawing().unwrap(), &before, "{tool:?}");
        }
    }

    #[test]
    fn clear_empties_the_text_and_rasterize_keeps_its_picture() {
        let mut e = editor();
        assert!(e.can_rasterize_layer(0));
        let shown = e.current_drawing().unwrap().layers[0].pixels.clone();
        assert!(e.rasterize_layer(0));
        let l = &e.current_drawing().unwrap().layers[0];
        assert!(l.is_pixel() && l.name == "Title");
        let painted = l.pixels.painted_bounds();
        assert!(!painted.is_empty() && painted.x0 >= 20 && painted.y0 >= 20, "{painted:?}");
        assert_eq!(shown.painted_bounds().width(), painted.width());
        assert!(e.undo());
        // Clear takes the text away, one undo step
        assert!(e.clear_drawing_layer(0));
        let l = &e.current_drawing().unwrap().layers[0];
        assert!(l.is_text() && l.text.as_ref().unwrap().is_empty() && l.pixels.is_clear());
        assert!(!e.clear_drawing_layer(0), "nothing left to clear");
        assert!(e.undo());
        assert_eq!(e.current_drawing().unwrap().layers[0].text.as_ref().unwrap().text, "Hi");
        // the colour picker's colour isn't the text's: still black
        let colour = e.current_drawing().unwrap().layers[0].text.as_ref().unwrap().colour;
        assert_eq!(colour, Rgba::BLACK);
    }

    #[test]
    fn a_tap_with_the_text_tool_puts_in_a_new_text_layer_there() {
        let mut e = editor();
        e.select_drawing_layer(1);
        e.tap_tool(Tool::Text);
        let v = e.view().to_screen();
        assert!(e.stroke_begin(v.apply(Vec2::new(150.0, 70.0)), 1.0));
        e.stroke_end();
        let d = e.current_drawing().unwrap();
        let names: Vec<&str> = d.layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["Title", "Layer 2", "Layer 1"]);
        assert_eq!(e.selected_drawing_layer(), 1);
        let l = &d.layers[1];
        let t = l.text.as_ref().unwrap();
        // empty, black, the default font, 0.12 of the canvas's shorter side (100): 12 px
        assert_eq!((t.text.as_str(), t.colour, t.font.as_str(), t.size), ("", Rgba::BLACK, "Helvetica", 12.0));
        // its box's top left at the tap, the pivot there too
        assert!(l.transform.position.distance(Vec2::new(150.0, 70.0)) < 1e-3, "{:?}", l.transform.position);
        assert_eq!(l.transform.pivot, Some(Vec2::ZERO));
        // one undo step
        assert!(e.undo());
        assert_eq!(e.current_drawing().unwrap().layers.len(), 2);
        // a drag is no tap
        assert!(drag(&mut e, &[(150.0, 70.0), (190.0, 90.0)]));
        assert_eq!(e.current_drawing().unwrap().layers.len(), 2);
        // a big canvas: at most 100 px
        let mut big = Editor::new(Project::new("t", 2000, 1000, 24));
        big.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        big.tap_tool(Tool::Text);
        let at = big.view().to_screen().apply(Vec2::new(500.0, 500.0));
        assert!(big.stroke_begin(at, 1.0));
        big.stroke_end();
        let l = &big.current_drawing().unwrap().layers[0];
        assert_eq!((l.name.as_str(), l.text.as_ref().unwrap().size), ("Layer 2", 100.0));
    }

    #[test]
    fn a_text_layer_has_its_font_style_layout_and_trim_cards() {
        let e = editor();
        let cards = e.text_cards();
        let titles: Vec<&str> = cards.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["Font", "Style", "Layout", "Trim"]);
        let labels: Vec<Vec<&str>> = cards.iter().map(|c| c.rows.iter().map(|r| r.label.as_str()).collect()).collect();
        assert_eq!(
            labels,
            [
                vec!["Typeface", "Style", "Font Size"],
                vec!["Color", "Stroke Color", "Stroke Width"],
                vec!["Text Alignment", "Line Spacing", "Letter Spacing"],
                vec!["End Trim"],
            ]
        );
        // the default font: a typeface we don't have, shown by its name among ours, sorted
        let EffectRowKind::Choice { options, chosen } = &cards[0].rows[0].kind else { panic!() };
        assert_eq!(
            (options.as_slice(), *chosen),
            (&["Helvetica".to_owned(), "Inter".into(), "System Font".into()][..], 0)
        );
        let EffectRowKind::Choice { options, .. } = &cards[0].rows[1].kind else { panic!() };
        assert_eq!(options, &["Regular"]);
        let slider = |card: usize, row: usize| match &cards[card].rows[row].kind {
            EffectRowKind::Slider { value, min, max, text, .. } => (*value, *min, *max, text.clone()),
            _ => panic!(),
        };
        assert_eq!(slider(0, 2), (40.0, 1.0, 512.0, "40px".to_owned()));
        assert_eq!(slider(1, 2), (0.0, 0.0, 1.0, "0%".to_owned()));
        assert_eq!(slider(2, 1), (1.0, 0.0, 2.0, "100%".to_owned()));
        assert_eq!(slider(2, 2), (0.0, -0.2, 1.0, "0%".to_owned()));
        assert_eq!(slider(3, 0), (1.0, 0.0, 1.0, "100%".to_owned()));
        let EffectRowKind::Choice { options, chosen } = &cards[2].rows[0].kind else { panic!() };
        assert_eq!((options.len(), *chosen), (3, 0));
        // another layer has none
        let mut e = editor();
        e.select_drawing_layer(1);
        assert!(e.text_cards().is_empty());
    }

    #[test]
    fn the_cards_sliders_set_or_key_the_text_and_stay_in_range() {
        let mut e = editor();
        let width = |e: &Editor| art(e).laid.width;
        let before = width(&e);
        assert!(e.set_effect_number(false, 0, EffectControl::TextFontSize, 80.0));
        assert_eq!(art(&e).size, 80.0);
        assert!(width(&e) > before * 1.9);
        // past the slider's end it stops there; changes in a row are one undo step
        assert!(e.set_effect_number(false, 0, EffectControl::TextFontSize, 9000.0));
        assert_eq!(art(&e).size, 512.0);
        assert!(e.undo());
        assert_eq!(art(&e).size, 40.0);
        assert!(e.set_effect_number(false, 0, EffectControl::TextLetterSpacing, -1.0));
        assert_eq!(art(&e).letter_spacing, -0.2);
        assert!(e.set_effect_number(false, 0, EffectControl::TextStrokeWidth, 0.1));
        assert!(e.set_effect_number(false, 0, EffectControl::TextEndTrim, 0.5));
        assert_eq!((art(&e).stroke_width, art(&e).end_trim), (0.1, 0.5));
        // in keyframe mode it keys the size at the frame
        e.set_keyframe_mode(true);
        assert!(e.set_effect_number(false, 0, EffectControl::TextLineSpacing, 1.5));
        let l = layer(&e);
        assert!(l.keyframes.channel(text::LINE_SPACING).is_some_and(|c| !c.keys.is_empty()));
        assert_eq!(art(&e).line_spacing, 1.0, "its own value stays");
    }

    #[test]
    fn typeface_style_and_alignment_are_picked_from_their_lists() {
        let mut e = editor();
        let pivot_before = layer(&e).transform.pivot;
        // System Font: its Regular, then its Bold from the 18 styles
        let i = typefaces(&art(&e).font).iter().position(|t| t == "System Font").unwrap();
        assert!(e.choose_effect_option(false, 0, EffectControl::TextTypeface, i));
        assert_eq!(art(&e).font, "System Font Regular");
        let EffectRowKind::Choice { options, chosen } = &e.text_cards()[0].rows[1].kind else { panic!() };
        assert_eq!((options.len(), *chosen, options[12].as_str()), (18, 0, "Bold"));
        assert!(e.choose_effect_option(false, 0, EffectControl::TextStyle, 12));
        assert_eq!(art(&e).font, "System Font Bold");
        // the pivot goes back on the box's middle, nothing moving on the canvas
        let l = layer(&e);
        let centre = art(&e).centre();
        assert_ne!(l.transform.pivot, pivot_before);
        assert_eq!(l.transform.pivot, Some(centre));
        // Inter: its regular face, and its styles
        let i = typefaces(&art(&e).font).iter().position(|t| t == "Inter").unwrap();
        assert!(e.choose_effect_option(false, 0, EffectControl::TextTypeface, i));
        assert_eq!(art(&e).font, "Inter-Regular");
        let EffectRowKind::Choice { options, .. } = &e.text_cards()[0].rows[1].kind else { panic!() };
        assert_eq!(options, &["Regular", "Medium", "SemiBold", "Bold"]);
        assert!(e.choose_effect_option(false, 0, EffectControl::TextAlignment, 2));
        assert_eq!(art(&e).align, TextAlign::Right);
        assert!(!e.choose_effect_option(false, 0, EffectControl::TextAlignment, 2), "already right");
        assert!(e.undo());
        assert_eq!(art(&e).align, TextAlign::Left);
    }

    #[test]
    fn the_colour_wells_take_the_picker_s_colour() {
        let mut e = editor();
        assert!(e.edit_text_colour(false));
        e.set_colour(Rgba::new(1.0, 0.0, 0.0, 1.0));
        assert_eq!(art(&e).colour, Rgba::new(1.0, 0.0, 0.0, 1.0));
        assert_eq!(e.colour(), Rgba::new(1.0, 0.0, 0.0, 1.0));
        e.end_effect_colour();
        // the stroke's: picked once clear, it is made opaque to show
        if let Some(t) = e.current_drawing_mut().and_then(|d| d.layers[0].text.as_mut()) {
            t.stroke_colour = Rgba::TRANSPARENT;
        }
        assert!(e.edit_text_colour(true));
        e.set_colour(Rgba::new(0.0, 0.0, 1.0, 1.0));
        assert_eq!(art(&e).stroke_colour, Rgba::new(0.0, 0.0, 1.0, 1.0));
        e.end_effect_colour();
        // the brush's colour is as it was
        assert_ne!(e.colour(), Rgba::new(0.0, 0.0, 1.0, 1.0));
    }

    #[test]
    fn keyframe_mode_shows_the_text_s_own_rows() {
        let mut e = editor();
        e.set_keyframe_mode(true);
        let labels: Vec<String> = e.key_rows().into_iter().map(|r| r.label).collect();
        assert_eq!(
            labels,
            [
                "Position",
                "Rotation",
                "Scale",
                "Opacity",
                "Font Size",
                "Line Spacing",
                "Letter Spacing",
                "Color",
                "Stroke Color",
                "Stroke Width",
                "Trim"
            ]
        );
        // Add Keyframe on Color keys the colour as a colour
        e.pick_key_row(Some(7));
        assert!(e.add_keyframe());
        let c = layer(&e).keyframes.channel(text::COLOUR).cloned().unwrap();
        assert_eq!((c.kind, c.keys.len()), (tooncraft_engine::keyframes::RGBA, 1));
        e.pick_key_row(Some(10));
        assert!(e.add_keyframe());
        assert!(layer(&e).keyframes.channel(text::END_TRIM).is_some());
    }
}
