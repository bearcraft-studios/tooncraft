//! Effects for the interfaces: the Effects card of the layer the Properties panel shows (`row`
//! true for the Animation Layer tab, false for the drawing layer's), the Add Effect page, the
//! selected effect's settings card, and the timeline's FX switch.

use tooncraft_engine::colour::Rgba;

use crate::Session;
use crate::editor::lock_check::Action;
use crate::editor::{EffectCard, EffectControl, EffectGroup, EffectInfo};

#[uniffi::export]
impl Session {
    /// Whether an effect of the tab shown is picked: the panel then ends with its cards.
    pub fn effect_picked(&self, row: bool) -> bool {
        self.edit(|e| e.effect_picked(row))
    }

    /// The Effects card's rows, in the order the effects run.
    pub fn effects(&self, row: bool) -> Vec<EffectInfo> {
        self.edit(|e| e.effects(row))
    }

    /// The Add Effect page's groups, each effect greyed where the layer shown can't take it.
    pub fn effect_groups(&self, row: bool) -> Vec<EffectGroup> {
        self.edit(|e| e.effect_groups(row))
    }

    /// Adds an effect of record kind `kind` (from [`Session::effect_groups`]) and selects it.
    pub fn add_effect(&self, row: bool, kind: i64) -> bool {
        let now = self.shared.now();
        self.with(|st| {
            let added = st.editor.add_effect(row, kind);
            // the first Parallax brings its guide; the first effect of any kind the effects' one
            if added {
                if kind == tooncraft_engine::effects::PARALLAX {
                    st.offer_guide(crate::quick_guides::QuickGuide::Parallax, now);
                }
                st.offer_guide(crate::quick_guides::QuickGuide::Effects, now);
            }
            added
        })
    }

    /// Selects effect `id` (its card shows below the Effects card), or none.
    pub fn select_effect(&self, id: Option<u64>) {
        self.edit(|e| e.select_effect(id));
    }

    pub fn set_effect_visible(&self, row: bool, id: u64, visible: bool) -> bool {
        self.edit(|e| e.set_effect_visible(row, id, visible))
    }

    /// Moves the effect at `from` to `to` (a row dragged in the card).
    pub fn move_effect(&self, row: bool, from: u32, to: u32) -> bool {
        self.edit(|e| e.move_effect(row, from as usize, to as usize))
    }

    pub fn delete_effect(&self, row: bool, id: u64) -> bool {
        self.edit(|e| e.delete_effect(row, id))
    }

    /// The selected effect's settings card, if it is on the layer shown.
    pub fn effect_card(&self, row: bool) -> Option<EffectCard> {
        self.edit(|e| e.effect_card(row))
    }

    /// The selected effect's settings cards, if it is on the layer shown: its one card, or a
    /// rig's (while the bone tool is in hand: a warning, the selected bone's Bone and Constraints,
    /// the row pushing the Bone Hierarchy page, Vector Skinning Mode).
    pub fn effect_cards(&self, row: bool) -> Vec<EffectCard> {
        self.edit(|e| e.effect_cards(row))
    }

    /// Text typed into a row of a settings card (a bone's name).
    pub fn set_effect_text(&self, row: bool, id: u64, control: EffectControl, text: String) -> bool {
        self.edit(|e| e.set_effect_text(row, id, control, &text))
    }

    /// A settings card's button tapped (the rig's warning: a notice says what it means).
    pub fn press_effect_button(&self, row: bool, id: u64, control: EffectControl) -> bool {
        let pressed = self.edit(|e| e.press_effect_button(row, id, control));
        // the bone card's warning: the IK feedback loop's guide tells what it means
        if pressed && control == EffectControl::BoneFeedbackLoop {
            self.edit(|e| {
                e.take_notice();
            });
            self.show_quick_guide(crate::quick_guides::QuickGuide::IkLoop);
        }
        pressed
    }

    /// A slider moved or a number typed (in the setting's own units).
    pub fn set_effect_number(&self, row: bool, id: u64, control: EffectControl, value: f32) -> bool {
        self.edit(|e| e.set_effect_number(row, id, control, value))
    }

    pub fn set_effect_flag(&self, row: bool, id: u64, control: EffectControl, on: bool) -> bool {
        self.edit(|e| e.set_effect_flag(row, id, control, on))
    }

    pub fn choose_effect_option(&self, row: bool, id: u64, control: EffectControl, index: u32) -> bool {
        self.edit(|e| e.choose_effect_option(row, id, control, index as usize))
    }

    /// A colour picked for a well (straight alpha, 0..1 each).
    pub fn set_effect_colour(
        &self,
        row: bool,
        id: u64,
        control: EffectControl,
        r: f32,
        g: f32,
        b: f32,
        a: f32,
    ) -> bool {
        self.edit(|e| e.set_effect_colour(row, id, control, Rgba::new(r, g, b, a)))
    }

    /// Opens effect `id`'s colour well: the colour picker edits its colour until
    /// [`Session::end_effect_colour`] (call it when the picker closes). False when it has none.
    pub fn edit_effect_colour(&self, row: bool, id: u64) -> bool {
        self.edit(|e| e.edit_effect_colour(row, id))
    }

    /// Opens the colour well of row `control` of a settings card (`id` the card's): an effect's,
    /// or a selected path layer's Fill or Stroke. False when it has none.
    pub fn edit_card_colour(&self, row: bool, id: u64, control: EffectControl) -> bool {
        self.edit(|e| match control {
            EffectControl::PathFill | EffectControl::PathStroke => {
                e.edit_path_colour(control == EffectControl::PathStroke)
            }
            EffectControl::PaperColour => e.edit_paper_colour(),
            EffectControl::TextColor | EffectControl::TextStrokeColor => {
                e.edit_text_colour(control == EffectControl::TextStrokeColor)
            }
            EffectControl::GuideColour
            | EffectControl::GuideColour2
            | EffectControl::GuideColour3
            | EffectControl::RulerColour => {
                crate::editor::guides::colour_slot(control).is_some_and(|slot| e.edit_guide_colour(slot))
            }
            _ => e.edit_effect_colour(row, id),
        })
    }

    /// The Properties panel's cards for a selected path layer, after its Transform card: an
    /// untitled one with Corner Radius, Path Style and Trim; none for another layer. Their rows
    /// change through the effects' calls (`set_effect_number`, `choose_effect_option`,
    /// `edit_card_colour`).
    pub fn path_cards(&self) -> Vec<EffectCard> {
        self.edit(|e| e.path_cards())
    }

    /// The Properties panel's cards for a selected text layer, after its Transform card: Font,
    /// Style, Layout and Trim; none for another layer. Their rows change through the effects'
    /// calls (`set_effect_number`, `choose_effect_option`, `edit_card_colour`).
    pub fn text_cards(&self) -> Vec<EffectCard> {
        self.edit(|e| e.text_cards())
    }

    /// The colour picker closed: it goes back to the brush's colour.
    pub fn end_effect_colour(&self) {
        self.edit(|e| e.end_effect_colour());
    }

    /// Whether the right bar's trash shows (`properties`: the Properties panel's tab while it is
    /// open, true for the row's).
    pub fn trash_shown(&self, properties: Option<bool>) -> bool {
        self.edit(|e| e.trash_shown(properties))
    }

    /// The right bar's trash: deletes the effect selected in the open Properties panel, else the
    /// selected pixels or layers (or, as Settings say, the selected rows).
    pub fn trash(&self, properties: Option<bool>) -> bool {
        self.edit(|e| !e.refuse_action(Action::Trash(properties)) && e.trash(properties))
    }

    /// Whether effects show on the canvas (the timeline's FX switch).
    /// The Effects card's actions: from the selected effect's row (a second tap) or from the
    /// card's header (`header`).
    pub fn effect_menu(&self, row: bool, header: bool) -> Vec<Vec<crate::editor::effect_menu::EffectAction>> {
        self.edit(|e| e.effect_menu(row, header))
    }

    /// Runs one of the Effects card's actions (Rename is the interface's: it edits the row's name,
    /// then `rename_effect`).
    pub fn effect_action(&self, row: bool, action: crate::editor::effect_menu::EffectAction) -> bool {
        self.edit(|e| e.effect_action(row, action))
    }

    /// Renames effect `id` of the shown layer (one undo step).
    pub fn rename_effect(&self, row: bool, id: u64, name: String) -> bool {
        self.edit(|e| e.rename_effect(row, id, &name))
    }

    pub fn effects_enabled(&self) -> bool {
        self.edit(|e| e.effects_enabled())
    }

    pub fn set_effects_enabled(&self, on: bool) {
        self.edit(|e| e.set_effects_enabled(on));
    }

    /// The FX button tapped (see `Editor::tap_effects`).
    pub fn tap_effects(&self) {
        self.edit(|e| e.tap_effects());
    }
}

/// The Add Effect page's list: from this far below the page's top (under its title and search
/// field), its groups' header rows and their effects' rows, scrolling once they don't fit.
pub const EFFECT_LIST_TOP: f32 = 148.0;
pub const EFFECT_GROUP_ROW: f32 = 30.0;
pub const EFFECT_ROW: f32 = 40.0;

/// A row of the Add Effect page's list: a group's header (no kind) or an effect.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EffectPageRow {
    /// Its top from the list's top, unscrolled, and its height.
    pub y: f32,
    pub height: f32,
    /// A group's title or an effect's name.
    pub title: String,
    /// The effect's record kind; none for a group's header.
    pub kind: Option<i64>,
    pub available: bool,
}

/// The Add Effect page's list.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EffectPage {
    pub rows: Vec<EffectPageRow>,
    /// How tall the rows are together (more than the list shows: it scrolls).
    pub content: f32,
}

/// The list of `groups` with only the effects whose names hold `search` (any case; all for an
/// empty one), a group left out when none of its effects is.
pub fn effect_page_of(groups: &[EffectGroup], search: &str) -> EffectPage {
    let wanted = search.trim().to_lowercase();
    let mut rows = Vec::new();
    let mut y = 0.0;
    for g in groups {
        let items: Vec<_> =
            g.items.iter().filter(|i| wanted.is_empty() || i.name.to_lowercase().contains(&wanted)).collect();
        if items.is_empty() {
            continue;
        }
        rows.push(EffectPageRow { y, height: EFFECT_GROUP_ROW, title: g.title.clone(), kind: None, available: true });
        y += EFFECT_GROUP_ROW;
        for i in items {
            rows.push(EffectPageRow {
                y,
                height: EFFECT_ROW,
                title: i.name.clone(),
                kind: Some(i.kind),
                available: i.available,
            });
            y += EFFECT_ROW;
        }
    }
    EffectPage { rows, content: y }
}

#[uniffi::export]
impl Session {
    /// The Add Effect page's list for the tab shown (`row`), filtered by `search`.
    pub fn effect_page(&self, row: bool, search: String) -> EffectPage {
        effect_page_of(&self.effect_groups(row), &search)
    }
}

/// [`EFFECT_LIST_TOP`], for the interfaces.
#[uniffi::export]
pub fn effect_list_top() -> f32 {
    EFFECT_LIST_TOP
}

/// Where the Add Effect page's rows put their icon and name, and the Effects card's badge (as
/// measured): from the list's left edge, the icon's middle and the name's start; the box an
/// effect's icon is drawn in (its 50-unit box) and a group header's folder's; the badge's disc and
/// the box its icon is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct EffectPageSizes {
    pub icon_x: f32,
    pub text_x: f32,
    pub icon: f32,
    pub folder: f32,
    pub badge: f32,
    pub badge_icon: f32,
}

pub const EFFECT_ICON_X: f32 = 29.75;
pub const EFFECT_TEXT_X: f32 = 60.5;
pub const EFFECT_ICON_BOX: f32 = 25.0;
pub const EFFECT_FOLDER_BOX: f32 = 24.4;
pub const EFFECT_BADGE: f32 = 22.0;
pub const EFFECT_BADGE_ICON: f32 = 16.0;

#[uniffi::export]
pub fn effect_page_sizes() -> EffectPageSizes {
    EffectPageSizes {
        icon_x: EFFECT_ICON_X,
        text_x: EFFECT_TEXT_X,
        icon: EFFECT_ICON_BOX,
        folder: EFFECT_FOLDER_BOX,
        badge: EFFECT_BADGE,
        badge_icon: EFFECT_BADGE_ICON,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::scroll_within;

    /// Every effect the page lists has its own icon; in the list's 25-point box the measured
    /// slots are a blur's 15.5 × 21 points and the adjustments' 18.5 × 15.5, about the row's middle
    /// 29.75 points in, the names from 60.5; the folder 19.5 points across.
    #[test]
    fn each_listed_effect_has_its_own_icon_placed_as_measured() {
        use crate::icons::{Icon, effect_icon, icon_ink};
        let s = Session::new();
        s.edit(|e| e.open(tooncraft_engine::project::Project::new("fx", 64, 64, 24), &Default::default()));
        let mut seen = std::collections::HashSet::new();
        for row in [false, true] {
            for g in s.effect_groups(row) {
                for i in g.items {
                    let icon = effect_icon(i.kind).unwrap_or_else(|| panic!("{} has no icon", i.name));
                    seen.insert((i.kind, icon));
                }
            }
        }
        let icons: std::collections::HashSet<Icon> = seen.iter().map(|(_, i)| *i).collect();
        assert_eq!(icons.len(), seen.len(), "two effects share an icon");
        assert_eq!(effect_icon(10), None);
        let z = effect_page_sizes();
        let points = |icon: Icon, box_: f32| {
            let ink = icon_ink(icon);
            let k = box_ / 50.0;
            ((ink[2] - ink[0]) * k, (ink[3] - ink[1]) * k, (ink[0] + ink[2]) / 2.0 * k - box_ / 2.0)
        };
        // each fills its slot across or down, keeping its proportions, about the middle
        let (w, h, off) = points(Icon::EffectAdjustments, z.icon);
        assert!(w <= 18.6 && h <= 15.6 && (w - 18.5).abs().min((h - 15.5).abs()) < 0.3, "{w} {h}");
        assert!(off.abs() < 0.2, "{off}");
        let (w, h, _) = points(Icon::EffectBlur, z.icon);
        assert!(w <= 15.6 && h <= 21.1 && (w - 15.5).abs().min((h - 21.0).abs()) < 0.3, "{w} {h}");
        let (w, h, _) = points(Icon::FolderBack, z.folder);
        assert!((w - 19.5).abs() < 0.2 && (h - 16.0).abs() < 0.7, "{w} {h}");
        assert_eq!((z.icon_x, z.text_x), (29.75, 60.5));
    }

    #[test]
    fn the_add_effect_pages_list_is_taller_than_a_phone_shows_and_scrolls_to_its_last_row() {
        let s = Session::new();
        s.edit(|e| e.open(tooncraft_engine::project::Project::new("fx", 64, 64, 24), &Default::default()));
        let page = s.effect_page(true, String::new());
        // every group's header and its effects, one under another
        let groups = s.effect_groups(true);
        let effects: usize = groups.iter().map(|g| g.items.len()).sum();
        assert_eq!(page.rows.len(), groups.len() + effects);
        assert!(page.rows.windows(2).all(|w| (w[1].y - (w[0].y + w[0].height)).abs() < 1e-4));
        let last = page.rows.last().unwrap();
        assert_eq!(page.content, last.y + last.height);
        // a phone's panel (as the tester's, 424 units of screen) shows a part of it: scrolled to its
        // end, the last effect (Spin, under Property Modifiers) comes into view whole
        let visible = 424.0 - 50.0 - EFFECT_LIST_TOP;
        assert!(page.content > visible, "{} fits in {visible}", page.content);
        let end = scroll_within(f32::MAX, page.content, visible);
        assert_eq!(end, page.content - visible);
        assert!(last.y - end >= 0.0 && last.y + last.height - end <= visible + 1e-3);
        assert_eq!(scroll_within(-30.0, page.content, visible), 0.0);
    }

    #[test]
    fn the_search_keeps_the_effects_named_so_and_their_groups_alone() {
        let groups = vec![
            EffectGroup {
                title: "A".into(),
                items: vec![
                    crate::editor::EffectChoice { kind: 1, name: "Gaussian Blur".into(), available: true },
                    crate::editor::EffectChoice { kind: 2, name: "Pixelate".into(), available: false },
                ],
            },
            EffectGroup {
                title: "B".into(),
                items: vec![crate::editor::EffectChoice { kind: 3, name: "Noise".into(), available: true }],
            },
        ];
        let page = effect_page_of(&groups, "  BLUR ");
        assert_eq!(
            page.rows.iter().map(|r| (r.title.as_str(), r.kind)).collect::<Vec<_>>(),
            [("A", None), ("Gaussian Blur", Some(1))]
        );
        assert_eq!(page.content, EFFECT_GROUP_ROW + EFFECT_ROW);
        let all = effect_page_of(&groups, "");
        assert_eq!(all.rows.len(), 5);
        assert!(!all.rows[2].available);
        assert_eq!(all.rows[3].y, EFFECT_GROUP_ROW + 2.0 * EFFECT_ROW);
        assert!(effect_page_of(&groups, "zzz").rows.is_empty());
    }
}
