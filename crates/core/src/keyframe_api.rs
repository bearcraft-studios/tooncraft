//! Keyframes for the interfaces: keyframe mode's property rows, picking rows and keys, Add and
//! Delete Keyframe, and the easing popover's curve with its settings and graph.

use tooncraft_engine::easing::{EaseKind, EaseMode, Easing, MOST_BACK_INTENSITY, MOST_LOOPED, MOST_STEP, PRESETS};

use crate::Session;
use crate::editor::KeyRowInfo;
use crate::editor::lock_check::Action;

/// What Migrate Legacy Keyframes' alert says.
pub const MIGRATE_MESSAGE: &str = "This layer's path keys are kept in an older form. Make them keys of each \
    of its points? Points its keyed paths add or leave out are let go, so the layer can look different \
    between its keys.";

/// How many points the easing popover's graph is drawn through.
pub const CURVE_POINTS: usize = 101;

/// The picked key's easing, as the popover shows it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EasingView {
    /// Its kind and mode, as indexes into [`easing_kinds`] and [`easing_modes`].
    pub kind: u32,
    pub mode: u32,
    pub has_mode: bool,
    pub has_intensity: bool,
    pub has_graph: bool,
    pub is_bounce: bool,
    pub is_loop: bool,
    pub is_custom: bool,
    pub intensity: f32,
    pub most_intensity: f32,
    pub bounciness: f32,
    pub first_bounce: f32,
    pub looped: u32,
    pub most_looped: u32,
    pub step: u32,
    pub most_step: u32,
    /// The custom curve's control points: x1, y1, x2, y2.
    pub controls: Vec<f32>,
    /// The curve: its value at evenly spaced times from 0 to 1.
    pub curve: Vec<f32>,
    /// The custom curve's Allow Overshoot (the app's, kept between runs): its control points may
    /// reach below 0 and above 1.
    pub overshoot: bool,
}

/// The easing popover's menu, opened by a tap on the kind already chosen in its list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum EasingAction {
    /// The curve becomes the one new keys take (offered while it isn't).
    SetAsDefault,
    /// The curve kept to paste onto other keys.
    Copy,
    /// The curve kept put on the selected keys (offered once one is kept).
    Paste,
}

/// The menu's labels.
#[uniffi::export]
pub fn easing_action_label(action: EasingAction) -> String {
    match action {
        EasingAction::SetAsDefault => "Set as Default",
        EasingAction::Copy => "Copy",
        EasingAction::Paste => "Paste",
    }
    .to_owned()
}

/// How far a custom curve's control points may reach past 0 and 1 with Allow Overshoot on.
pub const OVERSHOOT_REACH: f32 = 0.5;

/// One of the easing popover's sliders.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum EasingSetting {
    Intensity,
    Bounciness,
    FirstBounce,
    PreviousKeyframes,
    Step,
}

/// The easing kinds in the popover's list.
#[uniffi::export]
pub fn easing_kinds() -> Vec<String> {
    EaseKind::ALL.iter().map(|k| k.label().to_owned()).collect()
}

/// The easing modes in the popover's segments.
#[uniffi::export]
pub fn easing_modes() -> Vec<String> {
    EaseMode::ALL.iter().map(|m| m.label().to_owned()).collect()
}

/// The custom curve's presets.
#[uniffi::export]
pub fn easing_presets() -> Vec<String> {
    PRESETS.iter().map(|(name, _)| (*name).to_owned()).collect()
}

/// The easing popover's settings card and preview (as measured): the card from `card_x` past the
/// list (and the graph), `card_top` below the popover's top, `card_width` wide and `card_height`
/// tall for the curve shown; the preview's dot `dot` wide, its middle `dot_x` past the graph's
/// right edge, rising through the curve's values in `preview_ms`, then still for `hold_ms`.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct EasingLooks {
    pub card_x: f32,
    pub card_top: f32,
    pub card_width: f32,
    pub card_height: f32,
    pub dot: f32,
    pub dot_x: f32,
    pub preview_ms: u32,
    pub hold_ms: u32,
}

/// A settings row's height in the card, and the card's room above its first and below its last.
pub const EASING_ROW: f32 = 56.0;
const EASING_CARD_PAD: f32 = 15.0;
/// The custom curve's card (Allow Overshoot, its slider and its presets).
const EASING_CUSTOM_CARD: f32 = 246.0;

/// The card's sliders for `view`: Intensity, Bounciness and First Bounce, then Step or Previous
/// Keyframes.
fn easing_rows(view: &EasingView) -> u32 {
    u32::from(view.has_intensity) + 2 * u32::from(view.is_bounce) + 1
}

/// [`EasingLooks`] for `view`.
#[uniffi::export]
pub fn easing_looks(view: &EasingView) -> EasingLooks {
    let card_height =
        if view.is_custom { EASING_CUSTOM_CARD } else { EASING_CARD_PAD + EASING_ROW * easing_rows(view) as f32 };
    EasingLooks {
        card_x: 12.0,
        card_top: 33.5,
        card_width: 192.0,
        card_height,
        dot: 20.0,
        dot_x: 35.0,
        preview_ms: 1200,
        hold_ms: 600,
    }
}

/// The curve's value at `t` (0..1) along its drawn points, for the preview's dot.
#[uniffi::export]
pub fn easing_value_at(view: &EasingView, t: f32) -> f32 {
    let n = view.curve.len().saturating_sub(1).max(1);
    let f = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 } * n as f32;
    let i = (f as usize).min(n - 1);
    let a = view.curve.get(i).copied().unwrap_or(0.0);
    let b = view.curve.get(i + 1).copied().unwrap_or(a);
    a + (b - a) * (f - i as f32)
}

/// The preview's dot `elapsed_ms` after it started (the frames' own clock, never the system's
/// animations, which battery saver turns off): the curve's value as it rises through it in
/// `preview_ms`, then at its top for `hold_ms`, over and over.
#[uniffi::export]
pub fn easing_preview_at(view: &EasingView, elapsed_ms: u64) -> f32 {
    let looks = easing_looks(view);
    let cycle = u64::from(looks.preview_ms + looks.hold_ms).max(1);
    let t = (elapsed_ms % cycle) as f32 / looks.preview_ms.max(1) as f32;
    easing_value_at(view, t.min(1.0))
}

fn view(e: &Easing, overshoot: bool) -> EasingView {
    let index = |i: Option<usize>| u32::try_from(i.unwrap_or(0)).unwrap_or(0);
    EasingView {
        kind: index(EaseKind::ALL.iter().position(|k| *k == e.kind)),
        mode: index(EaseMode::ALL.iter().position(|m| *m == e.mode)),
        has_mode: e.kind.has_mode(),
        has_intensity: e.kind.has_intensity(),
        has_graph: e.kind.has_graph(),
        is_bounce: e.kind == EaseKind::Bounce,
        is_loop: e.kind == EaseKind::Loop,
        is_custom: e.kind == EaseKind::Custom,
        intensity: e.intensity,
        most_intensity: if e.kind == EaseKind::Back { MOST_BACK_INTENSITY } else { 1.0 },
        bounciness: e.bounciness,
        first_bounce: e.first_bounce,
        looped: e.looped,
        most_looped: MOST_LOOPED,
        step: e.step,
        most_step: MOST_STEP,
        controls: e.controls.iter().flatten().copied().collect(),
        curve: (0..CURVE_POINTS).map(|i| e.ease(i as f32 / (CURVE_POINTS - 1) as f32)).collect(),
        overshoot,
    }
}

#[uniffi::export]
impl Session {
    /// Keyframe mode's property rows for the selected layer (none on an empty frame).
    pub fn key_rows(&self) -> Vec<KeyRowInfo> {
        self.edit(|e| e.key_rows())
    }

    /// How many lines keyframe mode's rows take, their headers counted.
    pub fn key_lines(&self) -> u32 {
        self.edit(|e| e.key_lines())
    }

    /// Picks property row `row`, or none.
    pub fn pick_key_row(&self, row: Option<u32>) {
        self.edit(|e| e.pick_key_row(row.map(|r| r as usize)));
    }

    /// A tap on property row `row`: picks it; true when it was picked already (its menu opens).
    pub fn tap_key_row(&self, row: u32) -> bool {
        self.edit(|e| e.tap_key_row(row as usize))
    }

    /// A press goes down on property row `row`'s label at (`x`, `y`) (interface units): a tap or a
    /// swipe, told by its moves and its release. False when there is no such row.
    pub fn key_label_press(&self, row: u32, x: f32, y: f32) -> bool {
        self.edit(|e| e.key_label_press(row as usize, tooncraft_engine::geom::Vec2::new(x, y)))
    }

    /// The label's press moves to (`x`, `y`) at time `now` (seconds).
    pub fn key_label_move(&self, x: f32, y: f32, now: f64) {
        self.edit(|e| e.key_label_move(tooncraft_engine::geom::Vec2::new(x, y), now));
    }

    /// The label's press is let go at time `now`: a tap picks the row (its menu due when it was
    /// picked already), a swipe to the right puts it into the selected rows or takes it out.
    pub fn key_label_release(&self, now: f64) -> crate::editor::KeyLabelRelease {
        self.edit(|e| e.key_label_release(now))
    }

    /// The system took the label's press: nothing happens, a swiped label goes back.
    pub fn key_label_cancel(&self, now: f64) {
        self.edit(|e| e.key_label_cancel(now));
    }

    /// Whether a label's press is being followed (its moves and release are wanted).
    pub fn key_label_pressed(&self) -> bool {
        self.edit(|e| e.key_label_pressed())
    }

    /// The label shown moved right at time `now` by a swipe, or going back after one.
    pub fn key_label_slide(&self, now: f64) -> Option<crate::editor::KeyLabelSlide> {
        self.edit(|e| e.key_label_slide(now))
    }

    /// A tap on the header over property row `row`: it and the rows under it selected; true when
    /// it was selected already (its menu opens).
    pub fn tap_key_header(&self, row: u32) -> bool {
        self.edit(|e| e.tap_key_header(row as usize))
    }

    /// A press goes down on the header over property row `row` at (`x`, `y`): a tap or a swipe,
    /// told by the label's moves and release as a row's press is. False when the row has no header.
    pub fn key_header_press(&self, row: u32, x: f32, y: f32) -> bool {
        self.edit(|e| e.key_header_press(row as usize, tooncraft_engine::geom::Vec2::new(x, y)))
    }

    /// The "×" of property row `row`: the row hidden (until Show All Properties).
    pub fn hide_key_row(&self, row: u32) -> bool {
        self.edit(|e| e.hide_key_row(row as usize))
    }

    /// Show All Properties: every property row hidden under the selected row shown again.
    pub fn show_all_key_rows(&self) -> bool {
        self.edit(|e| e.show_all_key_rows())
    }

    /// The curves button: true when the easing popover opens; else, with a row selected, the alert
    /// saying no keyframe is selected comes up ([`Session::curves_alert`]).
    pub fn open_curves(&self) -> bool {
        self.edit(|e| e.open_curves())
    }

    /// The curves button's alert while it is up: its title (one button, OK).
    pub fn curves_alert(&self) -> Option<String> {
        self.edit(|e| e.curves_alert().map(str::to_owned))
    }

    /// The curves button's alert's OK.
    pub fn dismiss_curves_alert(&self) {
        self.edit(|e| e.dismiss_curves_alert());
    }

    /// Migrate Legacy Keyframes' alert while it is up: its title, message ([`MIGRATE_MESSAGE`]) and
    /// the button going ahead (beside Cancel).
    pub fn migrate_prompt(&self) -> Option<crate::brush_api::Confirm> {
        self.edit(|e| {
            e.migrate_prompt().then(|| crate::brush_api::Confirm {
                title: "Migrate Legacy Keyframes".to_owned(),
                message: MIGRATE_MESSAGE.to_owned(),
                confirm: "Migrate".to_owned(),
            })
        })
    }

    /// The alert's answer: migrate (one undo step) or leave the keys as they are.
    pub fn answer_migrate_prompt(&self, go: bool) -> bool {
        self.edit(|e| e.answer_migrate_prompt(go))
    }

    /// What the picked property row's menu offers, in its groups.
    pub fn key_row_menu(&self) -> Vec<Vec<crate::editor::KeyRowAction>> {
        self.edit(|e| e.key_row_menu())
    }

    /// Runs the picked property row's menu action.
    pub fn key_row_action(&self, action: crate::editor::KeyRowAction) -> bool {
        self.edit(|e| e.key_row_action(action))
    }

    /// Selects the key of row `row` on frame `frame` alone.
    pub fn pick_key(&self, row: u32, frame: u32) -> bool {
        self.edit(|e| e.pick_key(row as usize, frame))
    }

    /// What the key menu offers (after a tap on a selected key, or on a selected row's empty
    /// frame), in its groups.
    pub fn key_menu(&self) -> Vec<Vec<crate::editor::KeyMenuAction>> {
        self.edit(|e| e.key_menu())
    }

    /// Runs the key menu's action.
    pub fn key_menu_action(&self, action: crate::editor::KeyMenuAction) -> bool {
        self.edit(|e| e.key_menu_action(action))
    }

    /// Whether a property row is selected: the curves button, Add Keyframe and Delete Keyframe
    /// show.
    pub fn key_picked(&self) -> bool {
        self.edit(|e| e.key_picked())
    }

    pub fn add_keyframe(&self) -> bool {
        self.edit(|e| !e.refuse_action(Action::EditKeys) && e.add_keyframe())
    }

    pub fn delete_keyframe(&self) -> bool {
        self.edit(|e| !e.refuse_action(Action::EditKeys) && e.delete_keyframe())
    }

    /// Moves the selected keys together, the first of them to frame `to`.
    pub fn move_picked_key(&self, to: u32) -> bool {
        self.edit(|e| e.move_picked_key(to))
    }

    /// The selected keys' easing (the first's), for the popover.
    pub fn easing(&self) -> Option<EasingView> {
        self.with(|st| {
            let overshoot = st.prefs.on(crate::settings::Pref::EasingOvershoot);
            st.editor.picked_easing().map(|e| view(&e, overshoot))
        })
    }

    /// The custom curve's Allow Overshoot switched (kept between runs).
    pub fn set_easing_overshoot(&self, on: bool) {
        self.with(|st| st.set_pref(crate::settings::Pref::EasingOvershoot, f64::from(u8::from(on))));
    }

    /// The menu a tap on the kind already chosen opens: Set as Default (while the curve isn't the
    /// one new keys take), Copy, and Paste once a curve is kept.
    pub fn easing_menu(&self) -> Vec<EasingAction> {
        self.with(|st| {
            let Some(e) = st.editor.picked_easing() else { return Vec::new() };
            let mut out = Vec::new();
            if e != *st.editor.default_easing() {
                out.push(EasingAction::SetAsDefault);
            }
            out.push(EasingAction::Copy);
            if st.copied_easing.is_some() {
                out.push(EasingAction::Paste);
            }
            out
        })
    }

    /// Runs one of the menu's actions: the default kept between runs; Paste one undo step.
    pub fn easing_action(&self, action: EasingAction) -> bool {
        self.with(|st| {
            let Some(e) = st.editor.picked_easing() else { return false };
            match action {
                EasingAction::SetAsDefault => {
                    st.editor.set_default_easing(e);
                    crate::settings_api::keep_settings(st);
                    true
                }
                EasingAction::Copy => {
                    st.copied_easing = Some(e);
                    true
                }
                EasingAction::Paste => match st.copied_easing.clone() {
                    Some(c) if c != e => {
                        st.editor.paste_easing(c);
                        true
                    }
                    _ => false,
                },
            }
        })
    }

    /// The picked key takes easing kind `index` with its defaults (the mode kept where the new
    /// kind has one).
    pub fn set_easing_kind(&self, index: u32) {
        self.edit(|e| {
            let Some(&kind) = EaseKind::ALL.get(index as usize) else { return };
            let Some(was) = e.picked_easing() else { return };
            if was.kind == kind {
                return;
            }
            let mut next = Easing::new(kind);
            if kind.has_mode() {
                next.mode = was.mode;
            }
            next.step = was.step;
            e.set_picked_easing(next);
        });
    }

    /// The picked key's easing mode, by index into [`easing_modes`].
    pub fn set_easing_mode(&self, index: u32) {
        self.edit(|e| {
            let (Some(&mode), Some(mut next)) = (EaseMode::ALL.get(index as usize), e.picked_easing()) else { return };
            next.mode = mode;
            e.set_picked_easing(next);
        });
    }

    /// One of the popover's sliders moved to `value` (counts are rounded).
    pub fn set_easing_setting(&self, setting: EasingSetting, value: f32) {
        self.edit(|e| {
            let Some(mut next) = e.picked_easing() else { return };
            if !value.is_finite() {
                return;
            }
            let count = |most: u32| (value.round().max(1.0) as u32).min(most);
            match setting {
                EasingSetting::Intensity => {
                    let most = if next.kind == EaseKind::Back { MOST_BACK_INTENSITY } else { 1.0 };
                    next.intensity = value.clamp(0.0, most);
                }
                EasingSetting::Bounciness => next.bounciness = value.clamp(0.0, 1.0),
                EasingSetting::FirstBounce => next.first_bounce = value.clamp(0.0, 1.0),
                EasingSetting::PreviousKeyframes => next.looped = count(MOST_LOOPED),
                EasingSetting::Step => next.step = count(MOST_STEP),
            }
            e.set_picked_easing(next);
        });
    }

    /// Text typed into a setting's value on the card (a tap on the value types into it, as on
    /// every inspector slider): a percentage for the intensity and the bounces (its sign
    /// optional), a count for the step and the previous keyframes, held within the setting's
    /// range. False, and nothing changed, when it holds no number or no key's curve is picked.
    pub fn type_easing_setting(&self, setting: EasingSetting, text: String) -> bool {
        let Some(v) = crate::chrome::slider::typed_number(&text) else { return false };
        let value = match setting {
            EasingSetting::Intensity | EasingSetting::Bounciness | EasingSetting::FirstBounce => v / 100.0,
            EasingSetting::PreviousKeyframes | EasingSetting::Step => v,
        };
        if self.edit(|e| e.picked_easing()).is_none() {
            return false;
        }
        self.set_easing_setting(setting, value);
        true
    }

    /// The custom curve's control points (x kept within 0..1; y within 0..1 unless `overshoot`,
    /// then [`OVERSHOOT_REACH`] past them).
    pub fn set_easing_controls(&self, x1: f32, y1: f32, x2: f32, y2: f32, overshoot: bool) {
        self.edit(|e| {
            let Some(mut next) = e.picked_easing() else { return };
            let (lo, hi) = if overshoot { (-OVERSHOOT_REACH, 1.0 + OVERSHOOT_REACH) } else { (0.0, 1.0) };
            let x = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
            let y = |v: f32| if v.is_finite() { v.clamp(lo, hi) } else { 0.0 };
            next.controls = [[x(x1), y(y1)], [x(x2), y(y2)]];
            e.set_picked_easing(next);
        });
    }

    /// The custom curve takes preset `index`'s control points.
    pub fn set_easing_preset(&self, index: u32) {
        self.edit(|e| {
            let (Some((_, controls)), Some(mut next)) = (PRESETS.get(index as usize), e.picked_easing()) else {
                return;
            };
            next.controls = *controls;
            e.set_picked_easing(next);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As measured: Linear's card holds only Step, 71 points tall and 192 wide, 33.5 below the
    /// popover's top; the dot, 20 wide, 35 past the graph, rises from its foot to its top.
    #[test]
    fn the_settings_card_is_as_tall_as_its_rows_and_the_dot_follows_the_curve() {
        let linear = view(&Easing::new(EaseKind::Linear), false);
        let l = easing_looks(&linear);
        assert_eq!((l.card_x, l.card_top, l.card_width, l.card_height), (12.0, 33.5, 192.0, 71.0));
        assert_eq!((l.dot, l.dot_x), (20.0, 35.0));
        let back = view(&Easing::new(EaseKind::Back), false);
        assert_eq!(easing_looks(&back).card_height, 15.0 + 2.0 * 56.0);
        let bounce = view(&Easing::new(EaseKind::Bounce), false);
        assert_eq!(easing_looks(&bounce).card_height, 15.0 + 3.0 * 56.0);
        assert_eq!(easing_looks(&view(&Easing::new(EaseKind::Custom), false)).card_height, 246.0);
        assert_eq!(easing_value_at(&linear, 0.0), 0.0);
        assert!((easing_value_at(&linear, 0.25) - 0.25).abs() < 1e-3);
        assert!((easing_value_at(&linear, 1.0) - 1.0).abs() < 1e-4);
        assert_eq!(easing_value_at(&linear, f32::NAN), 0.0);
    }

    /// The preview's dot rises through the curve in 1.2 s by the frames' clock, rests at its top
    /// for 0.6 s and starts again: it moves whatever the system's animations are set to (#78).
    #[test]
    fn the_preview_dot_rises_by_the_frames_clock_then_rests_and_starts_again() {
        let linear = view(&Easing::new(EaseKind::Linear), false);
        let at = |ms: u64| easing_preview_at(&linear, ms);
        assert_eq!(at(0), 0.0);
        assert!((at(300) - 0.25).abs() < 1e-3, "{}", at(300));
        assert!((at(600) - 0.5).abs() < 1e-3, "{}", at(600));
        assert!((at(1200) - 1.0).abs() < 1e-4);
        assert!((at(1500) - 1.0).abs() < 1e-4);
        assert_eq!(at(1800), 0.0);
        assert!((at(1800 + 600) - 0.5).abs() < 1e-3);
        assert!((at(100 * 1800 + 900) - 0.75).abs() < 1e-3);
        // every frame of a 60 Hz run in between: the dot climbs, never jumps to its top
        let steps: Vec<f32> = (0..=72).map(|f| at(f * 1000 / 60)).collect();
        assert!(steps.windows(2).all(|w| w[1] >= w[0] && w[1] - w[0] < 0.02), "{steps:?}");
        let back = view(&Easing::new(EaseKind::Back), false);
        assert_eq!(easing_preview_at(&back, 700), easing_value_at(&back, 700.0 / 1200.0));
    }

    #[test]
    fn the_popovers_lists_and_view_come_from_the_curve() {
        assert_eq!(easing_kinds().len(), 14);
        assert_eq!(easing_kinds()[13], "Custom");
        assert_eq!(easing_modes(), ["Ease In", "Ease In Out", "Ease Out"]);
        assert_eq!(easing_presets().len(), 4);
        let v = view(&Easing::new(EaseKind::Back), false);
        assert_eq!((v.kind, v.mode, v.most_intensity), (10, 1, MOST_BACK_INTENSITY));
        assert_eq!(v.curve.len(), CURVE_POINTS);
        assert!(v.curve.iter().any(|y| *y < 0.0));
        let l = view(&Easing::new(EaseKind::Loop), false);
        assert!(l.is_loop && !l.has_graph && !l.has_mode);
    }

    fn kind_index(k: EaseKind) -> u32 {
        EaseKind::ALL.iter().position(|x| *x == k).unwrap_or(0) as u32
    }

    #[test]
    fn a_value_typed_on_the_card_sets_its_setting_in_its_units_within_its_range() {
        let s = Session::new();
        // no key's curve picked: nothing to type into
        assert!(!s.type_easing_setting(EasingSetting::Bounciness, "40%".into()));
        s.with(|st| {
            let e = &mut st.editor;
            assert!(e.add_drawing());
            for _ in 0..5 {
                e.extend_drawing();
            }
            e.pick_key_row(Some(3));
            e.go_to_frame(5);
            assert!(e.add_keyframe());
        });
        s.set_easing_kind(kind_index(EaseKind::Bounce));
        // percentages with or without their sign, counts as they are
        assert!(s.type_easing_setting(EasingSetting::Bounciness, "40%".into()));
        assert!(s.type_easing_setting(EasingSetting::FirstBounce, " 35 ".into()));
        assert!(s.type_easing_setting(EasingSetting::Step, "3".into()));
        let v = s.easing().expect("a key's curve");
        assert!((v.bounciness - 0.4).abs() < 1e-6 && (v.first_bounce - 0.35).abs() < 1e-6, "{v:?}");
        assert_eq!(v.step, 3);
        // held within the range; no number changes nothing
        assert!(s.type_easing_setting(EasingSetting::Bounciness, "250".into()));
        assert_eq!(s.easing().map(|v| v.bounciness), Some(1.0));
        assert!(!s.type_easing_setting(EasingSetting::Bounciness, "abc".into()));
        assert!(!s.type_easing_setting(EasingSetting::Step, "".into()));
        assert_eq!(s.easing().map(|v| (v.bounciness, v.step)), Some((1.0, 3)));
        // Back's intensity reaches past 100 %
        s.set_easing_kind(kind_index(EaseKind::Back));
        assert!(s.type_easing_setting(EasingSetting::Intensity, "150,5 %".into()));
        let want = 1.505f32.min(MOST_BACK_INTENSITY);
        assert!(s.easing().is_some_and(|v| (v.intensity - want).abs() < 1e-5));
    }

    #[test]
    fn the_easing_menu_sets_the_default_copies_and_pastes_and_overshoot_is_kept() {
        use EasingAction::{Copy, Paste, SetAsDefault};
        let s = Session::new();
        s.with(|st| {
            let e = &mut st.editor;
            assert!(e.add_drawing());
            for _ in 0..5 {
                e.extend_drawing();
            }
            e.pick_key_row(Some(3));
            e.go_to_frame(5);
            assert!(e.add_keyframe());
        });
        // a linear key: the default already
        assert_eq!(s.easing().map(|v| v.kind), Some(kind_index(EaseKind::Linear)));
        assert_eq!(s.easing_menu(), vec![Copy]);
        s.set_easing_kind(kind_index(EaseKind::Quadratic));
        assert_eq!(s.easing_menu(), vec![SetAsDefault, Copy]);
        assert!(s.easing_action(Copy));
        assert_eq!(s.easing_menu(), vec![SetAsDefault, Copy, Paste]);
        assert!(s.easing_action(SetAsDefault));
        assert_eq!(s.easing_menu(), vec![Copy, Paste]);
        // new keys take the default
        s.with(|st| {
            st.editor.go_to_frame(3);
            assert!(st.editor.add_keyframe());
        });
        assert_eq!(s.easing().map(|v| v.kind), Some(kind_index(EaseKind::Quadratic)));
        // Paste puts the kept curve on the key (one undo step)
        s.set_easing_kind(kind_index(EaseKind::Bounce));
        assert!(s.easing_action(Paste));
        assert_eq!(s.easing().map(|v| v.kind), Some(kind_index(EaseKind::Quadratic)));
        s.undo();
        assert_eq!(s.easing().map(|v| v.kind), Some(kind_index(EaseKind::Bounce)));
        assert!(!s.easing_action(Paste) || s.easing().map(|v| v.kind) == Some(kind_index(EaseKind::Quadratic)));
        // the default is kept between runs
        let kept = crate::settings::AppSettings {
            default_easing: Some(Easing::new(EaseKind::Quadratic)),
            ..Default::default()
        };
        let back = crate::settings::AppSettings::from_json(&kept.to_json());
        assert_eq!(back.default_easing.map(|e| e.kind), Some(EaseKind::Quadratic));
        assert_eq!(crate::settings::AppSettings::from_json(&Default::default()).default_easing, None);
        // Allow Overshoot: off at first; on, a custom curve's points reach past 0 and 1
        s.set_easing_kind(kind_index(EaseKind::Custom));
        assert_eq!(s.easing().map(|v| v.overshoot), Some(false));
        s.set_easing_controls(0.2, -0.4, 0.8, 1.4, false);
        assert_eq!(s.easing().map(|v| v.controls), Some(vec![0.2, 0.0, 0.8, 1.0]));
        s.set_easing_overshoot(true);
        assert_eq!(s.easing().map(|v| v.overshoot), Some(true));
        s.set_easing_controls(0.2, -0.4, 0.8, 1.9, true);
        assert_eq!(s.easing().map(|v| v.controls), Some(vec![0.2, -0.4, 0.8, 1.0 + OVERSHOOT_REACH]));
        assert_eq!(easing_action_label(SetAsDefault), "Set as Default");
    }
}
