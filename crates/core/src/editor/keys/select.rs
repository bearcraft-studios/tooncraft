//! Keys selected several at once in keyframe mode, the key menu, keys moved by dragging them, and
//! keys copied and pasted.
//!
//! A tap on a key goes to its frame and selects its row as a tap on the row's label does (a row
//! not selected becomes the only one selected); a key not selected becomes the only selected key,
//! while a tap on a selected key keeps the selection and opens the key menu (unless the tap
//! changed the selected rows). A tap where a row has no key lets every key go and selects the row
//! the same way, the current frame staying; when the rows stay as they were the key menu opens. A
//! tap in another timeline row's block selects that row first (a key's: showing the key's layer),
//! so the key menu never opens on it. In keyframe mode the rectangle selects the rows it spans and
//! the keys it meets in the selected row's block, in place of those selected before.
//!
//! A key held still for the hold time lifts; dragged, it (and, when it is selected, every selected
//! key: in the selected row's block) moves by as many frames as the pointer has moved it from its frame, the move kept so each
//! stays within its drawing (a row's own effects' keys and the camera's within the scene). They
//! show where they would land and land when let go, one undo step, each in place of a key on its
//! frame. Selected keys stay selected where they land unless a key was swallowed or a moved key
//! passed one that stayed (then none is). A locked or hidden row says so and nothing moves.
//!
//! The key menu acts on the selected keys' rows over the frames from the first selected key to the
//! last: Copy (a key tapped), Paste (copied keys that fit), Select Multiple | Loop (two selected
//! keys or more) | Delete (a key tapped). Copy and Delete take every key of those rows within
//! those frames, selected or not; Loop keys each row on the first and last of those frames and
//! makes the last loop back over the keys from the first. The row's menu copies every key of every
//! selected row.
//!
//! The clipboard keeps copied keys by property, their frames counted from their drawing's first.
//! Paste puts each property's into every selected row with a property of the same id and the same
//! kind of value (one property copied and one selected row of one property: into it, whatever its
//! id), each in place of a key on its frame and taking its easing, without a first-frame key. From
//! the key menu the first copied key lands on the current frame and the others keep their distance
//! from it; from the row's menu or the keyboard each lands on its own frame. One undo step.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use tooncraft_engine::easing::{EaseKind, Easing};
use tooncraft_engine::keyframes::{Key, KeyValue};

use super::{
    Editor, HomeOf, KeySpec, KeysBox, RowPick, boxes_in, channels_in, effect_values, key_all, picked_in, rows_with,
    unkeyed, value_kind, value_of, values_at,
};
use crate::editor::clipboard::Copied;
use crate::editor::groups::{LockedGroup, Refused};
use crate::editor::reorder::LayerList;

/// What the key menu offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum KeyMenuAction {
    Copy,
    Paste,
    SelectMultiple,
    Loop,
    Delete,
}

#[uniffi::export]
pub fn key_menu_action_label(action: KeyMenuAction) -> String {
    match action {
        KeyMenuAction::Copy => "Copy",
        KeyMenuAction::Paste => "Paste",
        KeyMenuAction::SelectMultiple => "Select Multiple",
        KeyMenuAction::Loop => "Loop",
        KeyMenuAction::Delete => "Delete",
    }
    .to_owned()
}

/// What the key menu acts on: the selected keys' rows (by what they are) and the scene frames from the first of them
/// to the last; `tapped`, whether it opened on a key (else on a row's empty frame: no Copy or
/// Delete).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeyMenuOn {
    rows: Vec<RowPick>,
    first: u32,
    last: u32,
    tapped: bool,
}

/// A copied property's keys: its id, the kind of value it keeps and its keys (frames from their
/// drawing's first).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CopiedKeys {
    pub id: String,
    pub kind: u8,
    pub keys: Vec<Key>,
}

/// A press on a key that a hold may lift: its row and scene frame, what a drag moves (each key's
/// row and frame as its row counts them, set at the lift), how many frames they move now, and
/// whether nothing moves (the row locked or hidden, or the keys gone from the timeline meanwhile).
/// Rows are kept by what they are: a place in the list is another drawing's row once the frame
/// changes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct KeyDrag {
    pub pick: RowPick,
    pub frame: u32,
    pub keys: Vec<(RowPick, i64)>,
    pub shift: i64,
    pub refused: bool,
}

impl KeyDrag {
    /// A press on the key of row `pick` on scene frame `frame`.
    pub(crate) fn new(pick: RowPick, frame: u32) -> KeyDrag {
        KeyDrag { pick, frame, keys: Vec::new(), shift: 0, refused: false }
    }
}

impl Editor {
    /// Property row `row` (its place) by what it is.
    pub(crate) fn key_pick_at(&self, row: usize) -> Option<RowPick> {
        self.key_specs().get(row).map(KeySpec::pick)
    }

    /// Where property row `pick` shows now.
    pub(crate) fn key_place(&self, pick: &RowPick) -> Option<usize> {
        self.key_specs().iter().position(|s| s.pick() == *pick)
    }

    /// The timeline row (its place) the block of property row `pick` is under, while it shows.
    pub(crate) fn key_block_of(&self, pick: &RowPick) -> Option<usize> {
        self.key_specs().iter().find(|s| s.pick() == *pick).map(|s| s.home.row)
    }

    /// `keys` with their rows' places now; none once a row no longer shows, or with no keys.
    pub(crate) fn key_places(&self, keys: &[(RowPick, i64)]) -> Option<Vec<(usize, i64)>> {
        let picks: Vec<RowPick> = self.key_specs().iter().map(KeySpec::pick).collect();
        let places: Option<Vec<(usize, i64)>> =
            keys.iter().map(|(p, l)| Some((picks.iter().position(|x| x == p)?, *l))).collect();
        places.filter(|k| !k.is_empty())
    }

    /// The frame (as row `row`'s keys count it) of its key on scene frame `frame`, if it has one.
    pub(crate) fn key_on(&self, row: usize, frame: u32) -> Option<i64> {
        let specs = self.key_specs();
        let spec = specs.get(row)?;
        let (keys, start) = self.keys_of(spec.keys_box())?;
        let local = i64::from(frame) - i64::from(start);
        keys.channels_of(&spec.channels).into_iter().any(|c| c.key_at(local).is_some()).then_some(local)
    }

    /// A tap on the key of row `row` on scene frame `frame`: the row's place then, when the key menu
    /// is due. In another timeline row's block the tap selects that row first, showing the key's
    /// layer (no menu).
    pub(crate) fn tap_key(&mut self, row: usize, frame: u32) -> Option<usize> {
        let local = self.key_on(row, frame)?;
        let (pick, home) = self.key_specs().get(row).map(|s| (s.pick(), s.home))?;
        let selected = self.picked_keys().contains(&(row, local));
        let drawing = self.home_drawing(home).map(|d| d.id);
        let other = self.select_home_row(home);
        self.go_to_frame(frame);
        self.keep_home_layer(home);
        // a key past its drawing's end: its frame is another drawing's (or none's), not its keys
        let row = self.key_specs().iter().position(|s| s.pick() == pick);
        let moved_off = matches!(home.of, HomeOf::Layer { .. }) && self.current_drawing_id() != drawing;
        let Some(row) = row.filter(|_| !moved_off) else {
            self.key_pick.keys.clear();
            self.key_pick.menu = None;
            self.changed();
            return None;
        };
        let rows_changed = self.take_row_tap(pick) || other;
        if !selected {
            self.set_picked_keys(BTreeSet::from([(row, local)]));
        }
        let due = selected && !rows_changed;
        self.key_pick.menu = if due { self.key_menu_on(true) } else { None };
        self.changed();
        due.then_some(row)
    }

    /// A tap on row `row` where it has no key: the row's place then, when the key menu is due (in
    /// another timeline row's block the tap selects that row first: no menu).
    pub(crate) fn tap_key_space(&mut self, row: usize) -> Option<usize> {
        let (pick, home) = self.key_specs().get(row).map(|s| (s.pick(), s.home))?;
        self.key_pick.keys.clear();
        let other = self.select_home_row(home);
        let changed = self.take_row_tap(pick.clone()) || other;
        let row = self.key_specs().iter().position(|s| s.pick() == pick).filter(|_| !changed);
        self.key_pick.menu =
            row.map(|_| KeyMenuOn { rows: Vec::new(), first: self.frame, last: self.frame, tapped: false });
        self.changed();
        row
    }

    /// What the key menu acts on for the keys selected now.
    fn key_menu_on(&self, tapped: bool) -> Option<KeyMenuOn> {
        let specs = self.key_specs();
        let mut rows = Vec::new();
        let (mut first, mut last) = (u32::MAX, 0);
        for (r, local) in self.picked_keys() {
            let Some((_, start)) = specs.get(r).and_then(|s| self.keys_of(s.keys_box())) else { continue };
            let Ok(f) = u32::try_from(local + i64::from(start)) else { continue };
            let Some(pick) = specs.get(r).map(KeySpec::pick) else { continue };
            if !rows.contains(&pick) {
                rows.push(pick);
            }
            (first, last) = (first.min(f), last.max(f));
        }
        (!rows.is_empty()).then_some(KeyMenuOn { rows, first, last, tapped })
    }

    /// What the key menu offers, in its groups (none while it isn't due).
    pub fn key_menu(&self) -> Vec<Vec<KeyMenuAction>> {
        let Some(on) = &self.key_pick.menu else { return Vec::new() };
        let mut first = Vec::new();
        if on.tapped {
            first.push(KeyMenuAction::Copy);
        }
        if self.can_paste_keys() {
            first.push(KeyMenuAction::Paste);
        }
        first.push(KeyMenuAction::SelectMultiple);
        let mut groups = vec![first];
        let rows = self.menu_places(on);
        if self.picked_keys().iter().filter(|(r, _)| rows.contains(r)).count() >= 2 {
            groups.push(vec![KeyMenuAction::Loop]);
        }
        if on.tapped {
            groups.push(vec![KeyMenuAction::Delete]);
        }
        groups
    }

    /// The places of the rows key menu `on` acts on, those that show now.
    fn menu_places(&self, on: &KeyMenuOn) -> Vec<usize> {
        let specs = self.key_specs();
        on.rows.iter().filter_map(|p| specs.iter().position(|s| s.pick() == *p)).collect()
    }

    /// Runs the key menu's action (Paste, Loop and Delete one undo step each).
    pub fn key_menu_action(&mut self, action: KeyMenuAction) -> bool {
        let Some(on) = self.key_pick.menu.take() else { return false };
        let rows = self.menu_places(&on);
        match action {
            KeyMenuAction::Copy => {
                self.copy_keys(&rows, Some((on.first, on.last)));
                true
            }
            KeyMenuAction::Paste => self.paste_keys(Some(self.frame)),
            KeyMenuAction::SelectMultiple => {
                self.arm_select_multiple();
                true
            }
            KeyMenuAction::Loop => self.loop_keys(&rows, on.first, on.last),
            KeyMenuAction::Delete => self.delete_keys_in(&rows, on.first, on.last),
        }
    }

    /// `wanted` frames of move for `keys` (rows and frames), kept so that each stays within its
    /// bounds (none when that can't be).
    pub(crate) fn key_shift(&self, keys: &[(usize, i64)], wanted: i64) -> i64 {
        let specs = self.key_specs();
        let (mut lo, mut hi) = (i64::MIN, i64::MAX);
        for (r, local) in keys {
            let Some(spec) = specs.get(*r) else { continue };
            let (a, b) = self.key_bounds(spec.home, spec.rig);
            (lo, hi) = (lo.max(a - local), hi.min(b - local));
        }
        if lo > hi { 0 } else { wanted.clamp(lo, hi) }
    }

    /// Moves `keys` (rows and frames) `shift` frames, each in every channel of its row, in place of
    /// keys where they land. One undo step. The selected keys follow, unless a key was swallowed or
    /// passed one that stayed.
    pub(crate) fn move_keys(&mut self, keys: &[(usize, i64)], shift: i64) -> bool {
        if shift == 0 || keys.is_empty() {
            return false;
        }
        let specs = self.key_specs();
        let mut frames: BTreeMap<usize, Vec<i64>> = BTreeMap::new();
        for (r, l) in keys {
            frames.entry(*r).or_default().push(*l);
        }
        let moves: Vec<(&KeySpec, Vec<i64>)> =
            frames.into_iter().filter_map(|(r, frames)| Some((specs.get(r)?, frames))).collect();
        let boxes = boxes_in(moves.iter().map(|(s, _)| s.keys_box()));
        let before = self.keys_total();
        let picked = self.picked_keys();
        let mut passed = false;
        let done = self.edit_rows_keys(&boxes, |b, kf, _| {
            let mut changed = false;
            let rows: Vec<&(&KeySpec, Vec<i64>)> = moves.iter().filter(|(s, _)| s.keys_box() == b).collect();
            let with = rows_with(rows.iter().map(|(s, _)| s.channels.as_slice()));
            for ch in &mut kf.channels {
                let its = with.get(ch.id.as_str()).into_iter().flatten().filter_map(|i| rows.get(*i));
                let frames: Vec<i64> = its.flat_map(|(_, frames)| frames).copied().collect();
                if frames.is_empty() {
                    continue;
                }
                let (taken, kept): (Vec<Key>, Vec<Key>) =
                    std::mem::take(&mut ch.keys).into_iter().partition(|k| frames.contains(&k.frame));
                for k in &taken {
                    let (a, b) = (k.frame.min(k.frame + shift), k.frame.max(k.frame + shift));
                    passed |= kept.iter().any(|x| x.frame > a && x.frame < b);
                }
                changed |= !taken.is_empty();
                let mut all: Vec<Key> =
                    kept.into_iter().filter(|x| !taken.iter().any(|t| t.frame + shift == x.frame)).collect();
                all.extend(taken.into_iter().map(|mut t| {
                    t.frame += shift;
                    t
                }));
                all.sort_by_key(|k| k.frame);
                ch.keys = all;
            }
            changed
        });
        if done {
            if passed || self.keys_total() != before {
                self.key_pick.keys.clear();
            } else {
                let taken: HashSet<&(usize, i64)> = keys.iter().collect();
                let moved: BTreeSet<(usize, i64)> =
                    picked.into_iter().map(|k| if taken.contains(&k) { (k.0, k.1 + shift) } else { k }).collect();
                self.set_picked_keys(moved);
            }
            self.keys_settled();
        }
        done
    }

    /// Why a drag of keys of a block under timeline row `index` can't start: that row locked or
    /// hidden (its alert).
    pub(crate) fn key_drag_refusal(&self, index: usize) -> Option<LockedGroup> {
        let row = self.clip()?.layers.get(index)?;
        let why = if row.locked {
            Refused::RowLocked
        } else if !row.visible {
            Refused::RowHidden
        } else {
            return None;
        };
        Some(LockedGroup { list: LayerList::Rows, id: row.id, why })
    }

    /// What a drag of the key of row `pick` on scene frame `frame` takes: every selected key when it
    /// is one of them (it first), else it alone; none when the row no longer has it.
    pub(crate) fn key_drag_items(&self, pick: &RowPick, frame: u32) -> Vec<(RowPick, i64)> {
        let Some(row) = self.key_place(pick) else { return Vec::new() };
        let Some(local) = self.key_on(row, frame) else { return Vec::new() };
        let picked = self.picked_keys();
        let mut items = vec![(row, local)];
        if picked.contains(&(row, local)) {
            items.extend(picked.into_iter().filter(|k| *k != (row, local)));
        }
        let specs = self.key_specs();
        items.into_iter().filter_map(|(r, l)| Some((specs.get(r)?.pick(), l))).collect()
    }

    /// Puts the keys of rows `rows` on the clipboard (only those within scene frames `range`, when
    /// given), by property; with none to copy the clipboard keeps what it held.
    pub(super) fn copy_keys(&mut self, rows: &[usize], range: Option<(u32, u32)>) {
        let specs = self.key_specs();
        let mut copied: Vec<CopiedKeys> = Vec::new();
        let mut had: HashSet<&str> = HashSet::new();
        for &r in rows {
            let Some(spec) = specs.get(r) else { continue };
            let Some((keys, start)) = self.keys_of(spec.keys_box()) else { continue };
            let start = i64::from(start);
            let within = |f: i64| range.is_none_or(|(a, b)| (i64::from(a) - start..=i64::from(b) - start).contains(&f));
            for ch in keys.channels_of(&spec.channels) {
                let kept: Vec<Key> = ch.keys.iter().filter(|k| within(k.frame)).cloned().collect();
                if !kept.is_empty() && had.insert(&ch.id) {
                    copied.push(CopiedKeys { id: ch.id.clone(), kind: ch.kind, keys: kept });
                }
            }
        }
        if !copied.is_empty() {
            self.put_on_clipboard(Copied::Keys(copied));
        }
    }

    /// The kinds of value properties `channels` of a container's keys keep, in their order (as a
    /// property's keys say, else as its value does).
    fn kinds_in(&self, b: KeysBox, channels: &[&str]) -> Vec<Option<u8>> {
        let mut keyed: HashMap<&str, u8> = HashMap::new();
        if let Some((keys, _)) = self.keys_of(b) {
            keyed.extend(keys.channels_of(channels).into_iter().map(|c| (c.id.as_str(), c.kind)));
        }
        let plain: Vec<&str> = channels.iter().copied().filter(|c| !keyed.contains_key(c)).collect();
        let values = if plain.is_empty() { None } else { self.first_values(b, &plain) };
        let mut values = values.unwrap_or_default().into_iter();
        channels
            .iter()
            .map(|c| match keyed.get(c) {
                Some(kind) => Some(*kind),
                None => values.next().flatten().map(|v| value_kind(&v, c)),
            })
            .collect()
    }

    /// The values of properties `channels` on the first frame a container's keys count, in their
    /// order.
    fn first_values(&self, (home, rig): KeysBox, channels: &[&str]) -> Option<Vec<Option<KeyValue>>> {
        Some(match (rig, home.of) {
            (Some(host), _) => {
                let e = self.effect_of(home, host)?;
                effect_values(&e.kind, &e.keyframes, channels, 0)
            }
            (None, HomeOf::Paper) => {
                let clip = self.clip()?;
                let value = |c: &str| super::super::paper::paper_value(&clip.paper.keyframes, c, 0, clip.background);
                channels.iter().map(|c| value(c)).collect()
            }
            (None, HomeOf::Row) => {
                let r = self.home_row(home)?;
                let opacity = if r.is_group() { r.opacity } else { 1.0 };
                channels.iter().map(|c| value_of(&r.transform, opacity, &r.keyframes, c, 0)).collect()
            }
            (None, HomeOf::Layer { .. }) => {
                let l = self.home_layer(home)?.0;
                values_at(l, &l.keyframes, channels, 0)
            }
        })
    }

    /// Where Paste puts the copied keys: each target's container and property, and which copied
    /// property goes there.
    fn key_paste_plan(&self) -> Vec<(KeysBox, String, usize)> {
        let Some(Copied::Keys(copied)) = &self.clipboard else { return Vec::new() };
        let targets: Vec<KeySpec> = self.picked_specs().into_iter().map(|(_, s)| s).collect();
        let mut of_id: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, k) in copied.iter().enumerate() {
            of_id.entry(&k.id).or_default().push(i);
        }
        let single = of_id.len() == 1 && matches!(targets.as_slice(), [t] if t.channels.len() == 1);
        let mut plan = Vec::new();
        for t in &targets {
            // the copied properties that could go into each, then those keeping its kind of value
            let mut fits: Vec<(&str, usize)> = Vec::new();
            for c in &t.channels {
                let from = if single { of_id.values().next() } else { of_id.get(c.as_str()) };
                fits.extend(from.into_iter().flatten().map(|i| (c.as_str(), *i)));
            }
            let channels: Vec<&str> = fits.iter().map(|f| f.0).collect();
            for ((c, i), kind) in fits.into_iter().zip(self.kinds_in(t.keys_box(), &channels)) {
                if kind.is_some() && kind == copied.get(i).map(|k| k.kind) {
                    plan.push((t.keys_box(), c.to_owned(), i));
                }
            }
        }
        plan
    }

    /// Whether copied keys fit a selected row (Paste is offered).
    pub(crate) fn can_paste_keys(&self) -> bool {
        !self.key_paste_plan().is_empty()
    }

    /// Paste of the copied keys into the selected rows: the first of them on scene frame `at` (the
    /// others as far from it as they were), else each on its own frame. One undo step.
    pub(crate) fn paste_keys(&mut self, at: Option<u32>) -> bool {
        let plan = self.key_paste_plan();
        let Some(Copied::Keys(copied)) = self.clipboard.clone() else { return false };
        if plan.is_empty() {
            return false;
        }
        let earliest = copied.iter().flat_map(|c| c.keys.iter().map(|k| k.frame)).min().unwrap_or(0);
        let boxes = boxes_in(plan.iter().map(|p| p.0));
        let offsets: Vec<(KeysBox, i64)> = boxes
            .iter()
            .map(|b| {
                let start = self.keys_of(*b).map_or(1, |(_, s)| i64::from(s));
                (*b, at.map_or(0, |f| i64::from(f) - start - earliest))
            })
            .collect();
        let before = self.keys_total();
        let done = self.edit_rows_keys(&boxes, |b, keys, _| {
            let off = offsets.iter().find(|(x, _)| *x == b).map_or(0, |(_, o)| *o);
            let mut changed = false;
            let mine = plan.iter().filter(|p| p.0 == b);
            let wanted = mine.filter_map(|(_, target, i)| copied.get(*i).map(|src| (target.as_str(), src.kind, src)));
            keys.channels_mut(wanted, |ch, src| {
                for k in &src.keys {
                    let f = k.frame + off;
                    if f < 0 {
                        continue;
                    }
                    let was = ch.keys.iter().find(|x| x.frame == f).cloned();
                    ch.set(f, k.value.clone(), &k.easing);
                    if let Some(x) = ch.keys.iter_mut().find(|x| x.frame == f) {
                        x.easing = k.easing.clone();
                    }
                    changed |= was.as_ref() != ch.keys.iter().find(|x| x.frame == f);
                }
            });
            changed
        });
        if done {
            if self.keys_total() != before {
                self.key_pick.keys.clear();
            }
            self.keys_settled();
        }
        done
    }

    /// The key menu's Delete: every key of rows `rows` on scene frames `first` to `last`. One undo
    /// step; the selected keys are let go.
    fn delete_keys_in(&mut self, rows: &[usize], first: u32, last: u32) -> bool {
        let specs: Vec<(usize, KeySpec)> =
            self.key_specs().into_iter().enumerate().filter(|(i, _)| rows.contains(i)).collect();
        let boxes = boxes_in(specs.iter().map(|(_, s)| s.keys_box()));
        let starts: Vec<(KeysBox, i64)> =
            boxes.iter().map(|b| (*b, self.keys_of(*b).map_or(1, |(_, s)| i64::from(s)))).collect();
        let done = self.edit_rows_keys(&boxes, |b, keys, _| {
            let start = starts.iter().find(|(x, _)| *x == b).map_or(1, |(_, s)| *s);
            let range = i64::from(first) - start..=i64::from(last) - start;
            let channels: HashSet<&str> = HashSet::from_iter(channels_in(picked_in(&specs, b)));
            let mut changed = false;
            for ch in keys.channels.iter_mut().filter(|ch| channels.contains(ch.id.as_str())) {
                let before = ch.keys.len();
                ch.keys.retain(|k| !range.contains(&k.frame));
                changed |= ch.keys.len() != before;
            }
            super::prune(keys);
            changed
        });
        if done {
            self.key_pick.keys.clear();
            self.keys_settled();
        }
        done
    }

    /// The key menu's Loop: on each of rows `rows` a key on scene frames `first` and `last` (holding
    /// the value there where there is none), the last one looping back over the keys from the first.
    /// One undo step.
    fn loop_keys(&mut self, rows: &[usize], first: u32, last: u32) -> bool {
        if last <= first {
            return false;
        }
        let specs: Vec<(usize, KeySpec)> =
            self.key_specs().into_iter().enumerate().filter(|(i, _)| rows.contains(i)).collect();
        let boxes = boxes_in(specs.iter().map(|(_, s)| s.keys_box()));
        let starts: Vec<(KeysBox, i64)> =
            boxes.iter().map(|b| (*b, self.keys_of(*b).map_or(1, |(_, s)| i64::from(s)))).collect();
        let easing = self.default_easing.clone();
        let before = self.keys_total();
        let done = self.edit_rows_keys(&boxes, |bx, keys, values_at| {
            let start = starts.iter().find(|(x, _)| *x == bx).map_or(1, |(_, s)| *s);
            let (a, b) = (i64::from(first) - start, i64::from(last) - start);
            let mut changed = false;
            // the rows' channels that have keys
            let mut channels = channels_in(picked_in(&specs, bx));
            let keyed: HashSet<String> = keys.channels_of(&channels).into_iter().map(|c| c.id.clone()).collect();
            channels.retain(|c| keyed.contains(*c));
            for f in [a, b] {
                let wanted = unkeyed(keys, &channels, f);
                let values = values_at(keys, &wanted, f);
                let new = wanted.into_iter().zip(values).filter_map(|(c, v)| Some((c, v?, None)));
                changed |= key_all(keys, f, new, &easing);
            }
            for ch in keys.channels.iter_mut().filter(|ch| keyed.contains(&ch.id)) {
                let (Some(i), Some(j)) = (ch.key_at(a), ch.key_at(b)) else { continue };
                let looped = u32::try_from(j.saturating_sub(i)).unwrap_or(1).max(1);
                if let Some(k) = ch.keys.get_mut(j) {
                    let mut lp = Easing::new(EaseKind::Loop);
                    lp.looped = looped;
                    if k.easing != lp {
                        k.easing = lp;
                        changed = true;
                    }
                }
            }
            changed
        });
        if done {
            if self.keys_total() != before {
                self.key_pick.keys.clear();
            }
            self.keys_settled();
        }
        done
    }

    /// Keyframe mode's rectangle from `lo` to `hi` (grid units, frames `fw` wide): the property
    /// rows and the headers it spans in the selected row's block become the selected ones (a header
    /// alone, as a swipe puts it) and the keys it meets there the selected keys.
    pub(crate) fn select_keys_in(
        &mut self,
        lo: tooncraft_engine::geom::Vec2,
        hi: tooncraft_engine::geom::Vec2,
        fw: f32,
    ) {
        let band = self.key_band_top_of(self.layer);
        let rows = self.key_rows();
        let mut picked_rows = BTreeSet::new();
        let mut headers = BTreeSet::new();
        let mut keys = BTreeSet::new();
        let specs = self.key_specs();
        let spans = |top: f32| hi.y >= top && lo.y < top + crate::chrome::KEY_ROW;
        for (i, row) in rows.iter().enumerate().filter(|(_, r)| r.block as usize == self.layer) {
            let Some(band) = band else { break };
            let top = band + row.line as f32 * crate::chrome::KEY_ROW;
            // the header on the line above the section's first row
            if row.header.is_some() && spans(top - crate::chrome::KEY_ROW) {
                headers.insert(i);
            }
            if !spans(top) {
                continue;
            }
            picked_rows.insert(i);
            let Some(start) = specs.get(i).and_then(|s| self.keys_of(s.keys_box())).map(|(_, s)| i64::from(s)) else {
                continue;
            };
            for &f in &row.keys {
                let x = crate::chrome::frame_x(f, fw, 0.0);
                if hi.x >= x && lo.x <= x + fw {
                    keys.insert((i, i64::from(f) - start));
                }
            }
        }
        self.set_picked_rows(picked_rows.first().copied(), picked_rows);
        self.key_pick.headers = headers.iter().filter_map(|h| specs.get(*h)).map(KeySpec::header_pick).collect();
        self.set_picked_keys(keys);
    }

    /// Where the block under timeline row `index` (the paper's: one past the last) starts in the
    /// grid (under its row), while keyframe mode is on and the row shows.
    pub(crate) fn key_band_top_of(&self, index: usize) -> Option<f32> {
        if !self.keyframe_mode {
            return None;
        }
        let (rows, paper_top, _) = self.grid_rows();
        if self.is_paper_row(index) {
            return Some(paper_top + crate::chrome::TIMELINE_ROW);
        }
        rows.iter().find(|r| r.index == index).map(|r| r.top + crate::chrome::TIMELINE_ROW)
    }

    /// The top of property row `row`'s line in the grid.
    pub(crate) fn key_row_top(&self, row: usize) -> f32 {
        let Some(r) = self.key_rows().into_iter().nth(row) else { return 0.0 };
        self.key_band_top_of(r.block as usize).unwrap_or(0.0) + r.line as f32 * crate::chrome::KEY_ROW
    }
}

#[cfg(test)]
#[path = "select_tests.rs"]
mod tests;
