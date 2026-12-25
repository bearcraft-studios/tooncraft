//! The rows keyframe mode's timeline shows for an effect: its keyable settings in the app's order,
//! those that go together (a shadow's offset, each point of a warp, a mesh or a perspective) as
//! groups standing for every channel under them, which open into their rows on request.

use serde_json::json;

use super::{EffectKind, mesh, perspective, warp};
use crate::colour::Rgba;
use crate::distort::WARP_SIDE;
use crate::keyframes::KeyValue;

/// A row of an effect's in keyframe mode: a channel, or a group of rows.
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineEntry {
    /// The channel's id, or the group's (`os`, `c`, `c,1,2` …).
    pub id: String,
    pub label: String,
    /// A group's rows, in order (none for a channel).
    pub children: Vec<TimelineEntry>,
}

impl TimelineEntry {
    pub fn leaf(id: impl Into<String>, label: impl Into<String>) -> TimelineEntry {
        TimelineEntry { id: id.into(), label: label.into(), children: Vec::new() }
    }

    pub fn group(id: impl Into<String>, label: impl Into<String>, children: Vec<TimelineEntry>) -> TimelineEntry {
        TimelineEntry { id: id.into(), label: label.into(), children }
    }

    /// Every channel the row stands for: its own, or each one under it.
    pub fn channels(&self) -> Vec<String> {
        if self.children.is_empty() {
            return vec![self.id.clone()];
        }
        self.children.iter().flat_map(TimelineEntry::channels).collect()
    }

    /// Whether it opens into its rows: a group of two rows or more (a group of fewer shows as one
    /// plain row).
    pub fn opens(&self) -> bool {
        self.children.len() >= 2
    }

    /// The group `id` names, at any depth under it (or itself).
    pub fn find(&self, id: &str) -> Option<&TimelineEntry> {
        if self.id == id {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(id))
    }
}

/// A point's group `id` named `label`, opening into its X and Y rows (channels `x`, `y`).
fn point(id: String, label: String, x: String, y: String) -> TimelineEntry {
    let leaves = vec![TimelineEntry::leaf(x, format!("{label} X")), TimelineEntry::leaf(y, format!("{label} Y"))];
    TimelineEntry::group(id, label, leaves)
}

/// The names of a perspective's corners, in its offsets' order.
pub const CORNER_NAMES: [&str; 4] = ["Top Left", "Top Right", "Bottom Left", "Bottom Right"];

/// The label of the row standing for all of a warp's, mesh's or perspective's points.
pub const CONTROL_POINTS: &str = "Control Points";

fn rgb_json(c: Rgba) -> serde_json::Value {
    json!({"r": c.r, "g": c.g, "b": c.b})
}

impl EffectKind {
    /// The rows keyframe mode shows for it, top to bottom. None for Parallax and Orient Along
    /// Motion Path (nothing of theirs is keyed), nor for Bones (the bone tool's selected bone's,
    /// which the editor lists).
    pub fn timeline(&self) -> Vec<TimelineEntry> {
        let leaves = |list: &[(&str, &str)]| list.iter().map(|(id, l)| TimelineEntry::leaf(*id, *l)).collect();
        let points = |list: Vec<TimelineEntry>| vec![TimelineEntry::group("c", CONTROL_POINTS, list)];
        match self {
            EffectKind::GaussianBlur { .. } => leaves(&[("ra", "Blur Radius")]),
            EffectKind::DropShadow { .. } => {
                let mut rows: Vec<TimelineEntry> = leaves(&[("ra", "Blur Radius"), ("co", "Color"), ("op", "Opacity")]);
                rows.push(TimelineEntry::group("os", "Offset", leaves(&[("os.x", "Offset X"), ("os.y", "Offset Y")])));
                rows
            }
            EffectKind::Pixelate { .. } => leaves(&[("cs", "Pixel Size")]),
            EffectKind::ChromaKey { .. } => leaves(&[("co", "Key Color"), ("t", "Threshold"), ("f", "Feathering")]),
            EffectKind::Adjustments { .. } => {
                leaves(&[("h", "Hue"), ("sa", "Saturation"), ("b", "Brightness"), ("c", "Contrast")])
            }
            EffectKind::Sharpness { .. } => leaves(&[("sh", "Sharpness")]),
            EffectKind::Halftone { .. } => leaves(&[("cs", "Size"), ("ro", "Rotation"), ("bl", "Bleed")]),
            EffectKind::TurbulentDisplace(_) => {
                let mut rows: Vec<TimelineEntry> = leaves(&[("i", "Intensity"), ("s", "Size")]);
                rows.push(TimelineEntry::group("o", "Offset", leaves(&[("o.x", "Offset X"), ("o.y", "Offset Y")])));
                rows
            }
            EffectKind::Stroke { .. } => leaves(&[("sw", "Width"), ("co", "Color")]),
            EffectKind::Noise { .. } => leaves(&[("min", "Min Value"), ("max", "Max Value")]),
            EffectKind::Spin { .. } => leaves(&[("sp", "Speed")]),
            // across, then down; labelled from 1, across first
            EffectKind::Warp(_) => points(
                (0..WARP_SIDE * WARP_SIDE)
                    .map(|k| {
                        let (i, j) = (k % WARP_SIDE, k / WARP_SIDE);
                        let label = format!("Control {}, {}", i + 1, j + 1);
                        point(format!("c,{i},{j}"), label, warp::channel(true, i, j), warp::channel(false, i, j))
                    })
                    .collect(),
            ),
            // labelled from 0
            EffectKind::Mesh(m) => points(
                (0..m.points.len())
                    .map(|n| {
                        point(format!("c,{n}"), format!("Control {n}"), mesh::channel(true, n), mesh::channel(false, n))
                    })
                    .collect(),
            ),
            EffectKind::Perspective(_) => points(
                CORNER_NAMES
                    .iter()
                    .enumerate()
                    .map(|(n, name)| {
                        let (x, y) = (perspective::channel(true, n), perspective::channel(false, n));
                        point(format!("c,{n}"), format!("Control {name}"), x, y)
                    })
                    .collect(),
            ),
            EffectKind::Parallax { .. } | EffectKind::Orient | EffectKind::Bones(_) | EffectKind::Other { .. } => {
                Vec::new()
            }
        }
    }

    /// The value of channel `id` in these settings (a colour as its keys hold it, the pixel size
    /// whole); none for a channel it doesn't have.
    pub fn channel_value(&self, id: &str) -> Option<KeyValue> {
        let f = |v: f32| Some(KeyValue::Float(v));
        match (self, id) {
            (EffectKind::GaussianBlur { radius, .. } | EffectKind::DropShadow { radius, .. }, "ra") => f(*radius),
            (EffectKind::DropShadow { colour, .. } | EffectKind::ChromaKey { colour, .. }, "co") => {
                Some(KeyValue::Other(rgb_json(*colour)))
            }
            (EffectKind::Stroke { colour, .. }, "co") => Some(KeyValue::Other(super::rgba_json(*colour))),
            (EffectKind::DropShadow { opacity, .. }, "op") => f(*opacity),
            (EffectKind::DropShadow { offset, .. }, "os.x") => f(offset.x),
            (EffectKind::DropShadow { offset, .. }, "os.y") => f(offset.y),
            (EffectKind::Pixelate { cell_size, .. }, "cs") => Some(KeyValue::Int(*cell_size)),
            (EffectKind::ChromaKey { threshold, .. }, "t") => f(*threshold),
            (EffectKind::ChromaKey { feathering, .. }, "f") => f(*feathering),
            (EffectKind::Adjustments { hue, .. }, "h") => f(*hue),
            (EffectKind::Adjustments { saturation, .. }, "sa") => f(*saturation),
            (EffectKind::Adjustments { brightness, .. }, "b") => f(*brightness),
            (EffectKind::Adjustments { contrast, .. }, "c") => f(*contrast),
            (EffectKind::Sharpness { amount }, "sh") => f(*amount),
            (EffectKind::Halftone { size, .. }, "cs") => f(*size),
            (EffectKind::Halftone { rotation, .. }, "ro") => f(*rotation),
            (EffectKind::Halftone { bleed, .. }, "bl") => f(*bleed),
            (EffectKind::TurbulentDisplace(t), "i") => f(t.intensity),
            (EffectKind::TurbulentDisplace(t), "s") => f(t.size),
            (EffectKind::TurbulentDisplace(t), "o.x") => f(t.offset.x),
            (EffectKind::TurbulentDisplace(t), "o.y") => f(t.offset.y),
            (EffectKind::Noise { min, .. }, "min") => f(*min),
            (EffectKind::Noise { max, .. }, "max") => f(*max),
            (EffectKind::Stroke { width, .. }, "sw") => f(*width),
            (EffectKind::Spin { speed, .. }, "sp") => f(*speed),
            // a mesh's points where they show (its keys put in), not where they rest
            (EffectKind::Mesh(m), _) => {
                let (x, i) = mesh::channel_point(id)?;
                m.shown_points().get(i).and_then(|p| f(if x { p.x } else { p.y }))
            }
            _ => self.point_value(id).map(KeyValue::Float),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::{
        ADJUSTMENTS, CHROMA_KEY, DROP_SHADOW, GAUSSIAN_BLUR, HALFTONE, MESH, NOISE, ORIENT, PARALLAX, PERSPECTIVE,
        PIXELATE, SHARPNESS, SPIN, STROKE, WARP,
    };
    use crate::geom::Vec2;

    fn labels(kind: i64) -> Vec<String> {
        EffectKind::new(kind).timeline().into_iter().map(|e| e.label).collect()
    }

    #[test]
    fn each_effect_lists_its_keyable_settings_in_order() {
        assert_eq!(labels(GAUSSIAN_BLUR), ["Blur Radius"]);
        assert_eq!(labels(DROP_SHADOW), ["Blur Radius", "Color", "Opacity", "Offset"]);
        assert_eq!(labels(PIXELATE), ["Pixel Size"]);
        assert_eq!(labels(CHROMA_KEY), ["Key Color", "Threshold", "Feathering"]);
        assert_eq!(labels(ADJUSTMENTS), ["Hue", "Saturation", "Brightness", "Contrast"]);
        assert_eq!(labels(SHARPNESS), ["Sharpness"]);
        assert_eq!(labels(HALFTONE), ["Size", "Rotation", "Bleed"]);
        assert_eq!(labels(STROKE), ["Width", "Color"]);
        assert_eq!(labels(NOISE), ["Min Value", "Max Value"]);
        assert_eq!(labels(SPIN), ["Speed"]);
        assert!(labels(PARALLAX).is_empty() && labels(ORIENT).is_empty());
        // every channel the file keys is on a row, and nothing else
        for kind in
            [GAUSSIAN_BLUR, DROP_SHADOW, PIXELATE, CHROMA_KEY, ADJUSTMENTS, SHARPNESS, HALFTONE, STROKE, NOISE, SPIN]
        {
            let k = EffectKind::new(kind);
            let rows: Vec<String> = k.timeline().iter().flat_map(TimelineEntry::channels).collect();
            let file: Vec<&str> = k.channels().iter().map(|(id, _)| *id).collect();
            assert_eq!(rows, file, "{kind}");
        }
        // the shadow's offset is a group of two rows
        let shadow = EffectKind::new(DROP_SHADOW).timeline();
        let offset = &shadow[3];
        assert!(offset.opens());
        assert_eq!(offset.channels(), ["os.x", "os.y"]);
        assert_eq!(offset.children.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["Offset X", "Offset Y"]);
    }

    #[test]
    fn points_are_groups_under_control_points_opening_into_x_and_y() {
        let warp = EffectKind::new(WARP).timeline();
        assert_eq!(warp.len(), 1);
        assert_eq!(warp[0].label, CONTROL_POINTS);
        assert_eq!(warp[0].children.len(), 16);
        assert_eq!(warp[0].channels().len(), 32);
        // across first, from 1: the second point across on the third line down
        let p = &warp[0].children[2 * 4 + 1];
        assert_eq!((p.id.as_str(), p.label.as_str()), ("c,1,2", "Control 2, 3"));
        assert_eq!(p.children[1].label, "Control 2, 3 Y");
        assert_eq!(p.channels(), ["cx,1,2", "cy,1,2"]);
        let persp = EffectKind::new(PERSPECTIVE).timeline();
        let names: Vec<&str> = persp[0].children.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(names, ["Control Top Left", "Control Top Right", "Control Bottom Left", "Control Bottom Right"]);
        assert_eq!(persp[0].find("c,3").map(TimelineEntry::channels), Some(vec!["cx,3".into(), "cy,3".into()]));
        // a mesh's points from 0; one point doesn't open
        let mut m = crate::effects::mesh::Mesh { points: vec![Vec2::ZERO], ..Default::default() };
        let one = EffectKind::Mesh(m.clone()).timeline();
        assert!(!one[0].opens());
        assert_eq!(one[0].channels(), ["cx,0", "cy,0"]);
        m.points.push(Vec2::new(1.0, 1.0));
        // a point's value where it shows: its keys' (here none: where it rests)
        assert_eq!(EffectKind::Mesh(m.clone()).channel_value("cy,1"), Some(KeyValue::Float(1.0)));
        m.shown = vec![Vec2::ZERO, Vec2::new(1.0, 4.0)];
        assert_eq!(EffectKind::Mesh(m.clone()).channel_value("cy,1"), Some(KeyValue::Float(4.0)));
        let two = EffectKind::Mesh(m).timeline();
        assert!(two[0].opens());
        assert_eq!(two[0].children[1].label, "Control 1");
        let _ = MESH;
    }

    #[test]
    fn a_channels_value_is_what_its_setting_holds() {
        let shadow = EffectKind::new(DROP_SHADOW);
        assert_eq!(shadow.channel_value("os.y"), Some(KeyValue::Float(20.0)));
        assert_eq!(shadow.channel_value("co"), Some(KeyValue::Other(json!({"r": 0.0, "g": 0.0, "b": 0.0}))));
        assert_eq!(EffectKind::new(PIXELATE).channel_value("cs"), Some(KeyValue::Int(20)));
        assert_eq!(EffectKind::new(HALFTONE).channel_value("cs"), Some(KeyValue::Float(10.0)));
        assert_eq!(EffectKind::new(GAUSSIAN_BLUR).channel_value("os.x"), None);
    }
}
