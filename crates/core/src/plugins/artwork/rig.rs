//! Effects and bones as plugins reach them (`effects.list`, `effects.set`, `effects.key`,
//! `bones.list`), and what a plugin keeps in the project open (`document.data`,
//! `document.set_data`, `document.data_keys`), saved in its file and undone with it.

use serde_json::{Map, Value, json};
use tooncraft_engine::bones::pose::{Placed, Pose, wrap};
use tooncraft_engine::easing::Easing;
use tooncraft_engine::effects::{Effect, EffectKind};
use tooncraft_engine::keyframes::{FLOAT, KeyValue, Keyframes};

use super::Call;
use crate::plugins::api::{Answer, ApiError, arg, flag, number, opt_number, opt_text, text, whole};

/// The most a plugin keeps in one project: all its keys' JSON together.
const MOST_DATA: usize = 1 << 20;

/// The longest channel id `effects.key` takes.
const MOST_CHANNEL: usize = 64;

/// Its kind, as plugins name it.
fn kind_name(k: &EffectKind) -> &'static str {
    match k {
        EffectKind::GaussianBlur { .. } => "gaussian_blur",
        EffectKind::DropShadow { .. } => "drop_shadow",
        EffectKind::Pixelate { .. } => "pixelate",
        EffectKind::ChromaKey { .. } => "chroma_key",
        EffectKind::Adjustments { .. } => "adjustments",
        EffectKind::Sharpness { .. } => "sharpness",
        EffectKind::Halftone { .. } => "halftone",
        EffectKind::TurbulentDisplace(_) => "turbulent_displace",
        EffectKind::Noise { .. } => "noise",
        EffectKind::Stroke { .. } => "stroke",
        EffectKind::Spin { .. } => "spin",
        EffectKind::Parallax { .. } => "parallax",
        EffectKind::Orient => "orient",
        EffectKind::Bones(_) => "bones",
        EffectKind::Warp(_) => "warp",
        EffectKind::Mesh(_) => "mesh",
        EffectKind::Perspective(_) => "perspective",
        EffectKind::Other { .. } => "other",
    }
}

/// Its settings as the project file keeps them.
fn settings_of(k: &EffectKind) -> Map<String, Value> {
    k.keys().into_iter().filter_map(|(key, v)| Some((key.to_owned(), v?))).collect()
}

fn effect_json(e: &Effect, start: u32) -> Value {
    json!({
        "id": e.id,
        "name": e.name,
        "kind": kind_name(&e.kind),
        "visible": e.visible,
        "settings": settings_of(&e.kind),
        "keys": e.keyframes.json(),
        "start": start,
    })
}

/// The numbers its keyed channels hold at `frame` (as its keys count frames).
fn values_at(e: &Effect, frame: i64) -> Map<String, Value> {
    e.keyframes.channels.iter().filter_map(|c| Some((c.id.clone(), json!(c.float_at(frame)?)))).collect()
}

/// `effects.list { layer, frame? }`: the effects of a drawing layer or a row, first to last; with
/// `frame`, each with the `values` its keyed channels hold there.
pub(super) fn effects_list(state: &Call<'_>, args: &Value) -> Answer {
    let id = whole(args, "layer")?;
    let frame = opt_number(args, "frame")?;
    if frame.is_some_and(|f| !f.is_finite() || f.abs() > 1e9) {
        return Err(ApiError::bad("`frame` is a number"));
    }
    let found = state
        .read(|st| {
            st.editor.plugin_effects(id).map(|(list, start)| {
                let local = frame.map(|f| f.round() as i64 - i64::from(start));
                list.iter()
                    .map(|e| {
                        let mut listed = effect_json(e, start);
                        if let (Some(at), Value::Object(m)) = (local, &mut listed) {
                            m.insert("values".into(), Value::Object(values_at(e, at)));
                        }
                        listed
                    })
                    .collect()
            })
        })
        .ok_or_else(ApiError::no_document)?;
    found.map(Value::Array).ok_or_else(|| ApiError::not_found("no such layer or row"))
}

/// The layer or row `layer` and its effect `effect`, once known to be there.
fn known(state: &Call<'_>, args: &Value) -> Result<(u64, u64), ApiError> {
    let (id, effect) = (whole(args, "layer")?, whole(args, "effect")?);
    let there = state
        .read(|st| st.editor.plugin_effects(id).map(|(list, _)| list.iter().any(|e| e.id == effect)))
        .ok_or_else(ApiError::no_document)?;
    match there {
        None => Err(ApiError::not_found("no such layer or row")),
        Some(false) => Err(ApiError::not_found("no such effect")),
        Some(true) => Ok((id, effect)),
    }
}

/// `effects.set { layer, effect, settings?, keys?, visible?, name? }`: `settings` over the ones it
/// has (a key set to null taken out), `keys` in place of its keys.
pub(super) fn effects_set(state: &mut Call<'_>, args: &Value) -> Answer {
    let settings = match arg(args, "settings") {
        None | Some(Value::Null) => None,
        Some(Value::Object(m)) => Some(m.clone()),
        Some(_) => return Err(ApiError::bad("`settings` is an object")),
    };
    let keys = match arg(args, "keys") {
        None | Some(Value::Null) => None,
        Some(v @ Value::Array(_)) => Some(Keyframes::read(Some(v))),
        Some(_) => return Err(ApiError::bad("`keys` is a list")),
    };
    let visible = flag(args, "visible")?;
    let name = opt_text(args, "name")?.map(str::to_owned);
    if name.as_ref().is_some_and(|n| n.trim().is_empty() || n.chars().count() > 100) {
        return Err(ApiError::bad("`name` is 1 to 100 characters"));
    }
    let (id, effect) = known(state, args)?;
    let done = state
        .change(|st| {
            st.editor.plugin_edit_effects(id, |list| {
                let Some(e) = list.iter_mut().find(|e| e.id == effect) else { return false };
                let before = e.clone();
                if let Some(given) = &settings {
                    let mut record = settings_of(&e.kind);
                    for (k, v) in given {
                        if v.is_null() {
                            record.remove(k);
                        } else {
                            record.insert(k.clone(), v.clone());
                        }
                    }
                    e.kind = Effect::read(e.id, e.kind.file_kind(), &Value::Object(record)).kind;
                }
                if let Some(k) = &keys {
                    e.keyframes = k.clone();
                }
                if let Some(v) = visible {
                    e.visible = v;
                }
                if let Some(n) = &name {
                    e.name.clone_from(n);
                }
                *e != before
            })
        })
        .ok_or_else(ApiError::no_document)?;
    Ok(json!({ "done": done }))
}

/// `effects.key { layer, effect, channel, frame, value? }`: a number keyed on channel `channel` at
/// `frame` (as its keys count frames: `start` of `effects.list` is their 0), or the key there taken
/// out with no `value`.
pub(super) fn effects_key(state: &mut Call<'_>, args: &Value) -> Answer {
    let channel = text(args, "channel")?.to_owned();
    if channel.is_empty() || channel.len() > MOST_CHANNEL {
        return Err(ApiError::bad("`channel` is 1 to 64 characters"));
    }
    let frame = number(args, "frame")?;
    if !frame.is_finite() || frame.fract() != 0.0 || frame.abs() > 1e9 {
        return Err(ApiError::bad("`frame` is a whole number"));
    }
    let frame = frame as i64;
    let value = opt_number(args, "value")?.map(|v| v as f32);
    if value.is_some_and(|v| !v.is_finite()) {
        return Err(ApiError::bad("`value` is a number"));
    }
    let (id, effect) = known(state, args)?;
    let done = state
        .change(|st| {
            st.editor.plugin_edit_effects(id, |list| {
                let Some(e) = list.iter_mut().find(|e| e.id == effect) else { return false };
                match value {
                    Some(v) => {
                        let Some(c) = e.keyframes.channel_mut(&channel, FLOAT) else { return false };
                        if c.kind != FLOAT {
                            return false;
                        }
                        let before = c.keys.clone();
                        c.set(frame, KeyValue::Float(v), &Easing::default());
                        c.keys != before
                    }
                    None => e.keyframes.channels.iter_mut().find(|c| c.id == channel).is_some_and(|c| c.remove(frame)),
                }
            })
        })
        .ok_or_else(ApiError::no_document)?;
    Ok(json!({ "done": done }))
}

/// Bone `i`'s rotation from its parent's, as `placed` puts them (its own, for one that turns
/// without its parent).
fn local_rotation(rig: &tooncraft_engine::bones::Bones, i: usize, placed: &[Placed]) -> f32 {
    let Some(b) = rig.bones.get(i) else { return 0.0 };
    let own = placed.get(i).map_or(b.rotation, |p| p.rotation);
    let parent = b.parent_index(i).filter(|_| !b.constraints.independent_rotation).and_then(|p| placed.get(p));
    wrap(parent.map_or(own, |p| own - p.rotation))
}

/// `bones.list { layer, frame? }`: the rig on a drawing layer or a row, its bones posed at `frame`
/// (the current one if none): after their keys, limits and IK.
pub(super) fn bones_list(state: &Call<'_>, args: &Value) -> Answer {
    let id = whole(args, "layer")?;
    let frame = opt_number(args, "frame")?;
    if frame.is_some_and(|f| !f.is_finite() || f.abs() > 1e9) {
        return Err(ApiError::bad("`frame` is a number"));
    }
    let found = state
        .read(|st| {
            let e = &st.editor;
            let (list, start) = e.plugin_effects(id)?;
            let at = frame.map_or(i64::from(e.frame()), |f| f.round() as i64);
            let local = at - i64::from(start);
            let rigged = list.iter().filter(|fx| fx.visible).find_map(|fx| match &fx.kind {
                EffectKind::Bones(rig) if !rig.bones.is_empty() => Some((fx, rig)),
                _ => None,
            });
            let Some((fx, rig)) = rigged else { return Some(Err(ApiError::not_found("no bones on that layer"))) };
            let pose = Pose::at(rig, &fx.keyframes, local);
            // the bone selected on this rig in the editor (by the bone tool or the hierarchy)
            let selected = e.rig_host().filter(|h| h.effect == fx.id).and_then(|_| e.selected_bone());
            let bones: Vec<Value> = rig
                .bones
                .iter()
                .enumerate()
                .map(|(i, b)| {
                    let (rest, rotation) = (local_rotation(rig, i, &pose.rest), local_rotation(rig, i, &pose.posed));
                    let placed = pose.posed.get(i).copied();
                    let (head, tail) = placed.map_or(([0.0; 2], [0.0; 2]), |p| {
                        let t = p.tail();
                        ([p.head.x, p.head.y], [t.x, t.y])
                    });
                    json!({
                        "index": i,
                        "name": b.name,
                        "parent": b.parent_index(i),
                        "rest": rest,
                        "rotation": rotation,
                        "turn": wrap(rotation - rest),
                        "world": placed.map_or(0.0, |p| p.rotation),
                        "length": placed.map_or(b.length, |p| p.length),
                        "head": head,
                        "tail": tail,
                    })
                })
                .collect();
            Some(Ok(json!({ "effect": fx.id, "frame": local, "start": start, "bones": bones, "selected": selected })))
        })
        .ok_or_else(ApiError::no_document)?;
    found.unwrap_or_else(|| Err(ApiError::not_found("no such layer or row")))
}

/// `document.data { key }` (its value, null for none) and `document.data_keys`.
pub(super) fn data(state: &Call<'_>, method: &str, args: &Value) -> Answer {
    let plugin = state.by.id;
    if method == "document.data_keys" {
        let keys = state
            .read(|st| st.editor.plugin_data(plugin).map(|m| m.keys().cloned().collect::<Vec<_>>()).unwrap_or_default())
            .ok_or_else(ApiError::no_document)?;
        return Ok(json!(keys));
    }
    let key = text(args, "key")?;
    let value = state
        .read(|st| st.editor.plugin_data(plugin).and_then(|m| m.get(key).cloned()))
        .ok_or_else(ApiError::no_document)?;
    Ok(json!({ "value": value }))
}

/// `document.set_data { key, value? }`: kept in the project (no `value`, or null: taken out), as
/// part of the message's undo step.
pub(super) fn set_data(state: &mut Call<'_>, args: &Value) -> Answer {
    let key = text(args, "key")?.to_owned();
    if key.is_empty() || key.len() > 200 {
        return Err(ApiError::bad("`key` is 1 to 200 characters"));
    }
    let value = arg(args, "value").filter(|v| !v.is_null()).cloned();
    let plugin = state.by.id.to_owned();
    let fits = state
        .read(|st| {
            let mut kept = st.editor.plugin_data(&plugin).cloned().unwrap_or_default();
            match &value {
                Some(v) => kept.insert(key.clone(), v.clone()),
                None => kept.remove(&key),
            };
            serde_json::to_vec(&kept).is_ok_and(|b| b.len() <= MOST_DATA)
        })
        .ok_or_else(ApiError::no_document)?;
    if !fits {
        return Err(ApiError::new("too_big", "a plugin keeps at most 1 MiB in a project"));
    }
    let done = state.change(|st| st.editor.set_plugin_data(&plugin, &key, value)).ok_or_else(ApiError::no_document)?;
    Ok(json!({ "done": done }))
}
