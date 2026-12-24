//! A plugin's panel (`ui.show_panel`) and a filter's: rows it describes as data, which each app
//! draws as its own cards are drawn, so a plugin's panel looks like the app's.
//!
//! ```json
//! { "id": "spacing", "title": "Grid", "rows": [
//!   { "type": "slider", "key": "size", "label": "Size", "least": 1, "most": 50, "step": 1, "value": 8, "unit": " px" },
//!   { "type": "switch", "key": "dots", "label": "Dots", "on": true },
//!   { "type": "choice", "key": "shape", "label": "Shape", "options": ["Square", "Round"], "chosen": 0 },
//!   { "type": "colours", "key": "tint", "label": "Tint", "colours": [15026509, 4130810], "chosen": 1 },
//!   { "type": "text", "text": "Works on the selected layer." },
//!   { "type": "button", "key": "apply", "label": "Apply" }
//! ] }
//! ```
//!
//! Rows go by their place; a value is a slider's, a switch's (1 on, 0 off), a choice's or a
//! colour's place, or 1 for a button tapped.

use serde_json::Value;

use super::package::shows_plainly;

/// The most rows a panel may have, the most choices one row may give, and the most colours.
pub(crate) const MOST_ROWS: usize = 24;
const MOST_OPTIONS: usize = 64;
const MOST_COLOURS: usize = 12;

/// A plugin's panel as the apps show it: its title, and what it holds.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PluginPanel {
    pub title: String,
    pub body: PanelBody,
}

/// What a panel holds. Each app's panel shows whichever it is given: other kinds join this one as
/// the plugin host gains them (a page of the plugin's own, a surface it draws).
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum PanelBody {
    /// Rows the app draws as its own cards' rows.
    Rows { rows: Vec<PanelRow> },
}

impl PluginPanel {
    /// A panel of `rows` under `title`.
    pub(crate) fn of_rows(title: String, rows: Vec<PanelRow>) -> PluginPanel {
        PluginPanel { title, body: PanelBody::Rows { rows } }
    }

    /// Its rows.
    pub(crate) fn rows(&self) -> &[PanelRow] {
        let PanelBody::Rows { rows } = &self.body;
        rows
    }

    fn rows_mut(&mut self) -> &mut Vec<PanelRow> {
        let PanelBody::Rows { rows } = &mut self.body;
        rows
    }
}

/// One of its rows.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum PanelRow {
    /// Words, a line or a few.
    Text {
        text: String,
    },
    /// A slider from `least` to `most` in steps of `step`, `unit` after its value.
    Slider {
        label: String,
        least: f32,
        most: f32,
        step: f32,
        value: f32,
        unit: String,
    },
    Switch {
        label: String,
        on: bool,
    },
    /// One of `options`, the one at `chosen` picked.
    Choice {
        label: String,
        options: Vec<String>,
        chosen: u32,
    },
    /// A row tapped, its words in the accent colour.
    Button {
        label: String,
    },
    /// `colours` (0xRRGGBB) to tap, the one at `chosen` ringed if any is.
    Colours {
        label: String,
        colours: Vec<u32>,
        chosen: Option<u32>,
    },
}

/// Words that show as they are: some, not too many.
fn plain(text: &str, most: usize) -> bool {
    !text.trim().is_empty() && shows_plainly(text, most)
}

fn text_of(row: &Value, name: &str, most: usize) -> Option<String> {
    let t = row.get(name)?.as_str()?;
    plain(t, most).then(|| t.to_owned())
}

fn number_of(row: &Value, name: &str) -> Option<f32> {
    row.get(name).and_then(Value::as_f64).filter(|v| v.is_finite()).map(|v| v as f32)
}

/// One row as described, if it holds up.
pub(crate) fn read_row(row: &Value) -> Option<PanelRow> {
    let kind = row.get("type")?.as_str()?;
    Some(match kind {
        "text" => {
            // (a few lines, a picture drawn in blocks say: each line shown plainly)
            let text = row.get("text")?.as_str()?;
            let holds = plain(&text.replace('\n', " "), 400);
            PanelRow::Text { text: holds.then(|| text.to_owned())? }
        }
        "slider" => {
            let (least, most) = (number_of(row, "least")?, number_of(row, "most")?);
            let step = number_of(row, "step").unwrap_or(1.0);
            if least >= most || step <= 0.0 || (most - least) / step > 100_000.0 {
                return None;
            }
            let value = number_of(row, "value").unwrap_or(least).clamp(least, most);
            let unit = row.get("unit").and_then(Value::as_str).unwrap_or_default().to_owned();
            if !shows_plainly(&unit, 8) {
                return None;
            }
            PanelRow::Slider { label: text_of(row, "label", 40)?, least, most, step, value, unit }
        }
        "switch" => PanelRow::Switch {
            label: text_of(row, "label", 40)?,
            on: row.get("on").and_then(Value::as_bool).unwrap_or(false),
        },
        "choice" => {
            let options: Vec<String> = row
                .get("options")?
                .as_array()?
                .iter()
                .map(|o| o.as_str().filter(|o| plain(o, 40)).map(str::to_owned))
                .collect::<Option<_>>()?;
            if options.is_empty() || options.len() > MOST_OPTIONS {
                return None;
            }
            let chosen = row.get("chosen").and_then(Value::as_u64).unwrap_or(0);
            let chosen = u32::try_from(chosen).ok().filter(|&c| (c as usize) < options.len())?;
            PanelRow::Choice { label: text_of(row, "label", 40)?, options, chosen }
        }
        "button" => PanelRow::Button { label: text_of(row, "label", 40)? },
        "colours" => {
            let colours: Vec<u32> = row
                .get("colours")?
                .as_array()?
                .iter()
                .map(|c| c.as_u64().filter(|&c| c <= 0xFF_FFFF).map(|c| c as u32))
                .collect::<Option<_>>()?;
            if colours.is_empty() || colours.len() > MOST_COLOURS {
                return None;
            }
            let chosen = match row.get("chosen") {
                None | Some(Value::Null) => None,
                Some(c) => Some(u32::try_from(c.as_u64()?).ok().filter(|&c| (c as usize) < colours.len())?),
            };
            PanelRow::Colours { label: text_of(row, "label", 40)?, colours, chosen }
        }
        _ => return None,
    })
}

/// What a touch on row `row` with `value` sets it to, if it is a row that takes one: a slider's
/// value stepped and kept in its range, a switch's 0 or 1, a choice's or colour's place in range,
/// a button's 1.
pub(crate) fn touched(panel: &PluginPanel, row: usize, value: f32) -> Option<f32> {
    if !value.is_finite() {
        return None;
    }
    match panel.rows().get(row)? {
        PanelRow::Slider { least, most, step, .. } => {
            let stepped = least + ((value - least) / step).round() * step;
            Some(stepped.clamp(*least, *most))
        }
        PanelRow::Switch { .. } => Some(if value >= 0.5 { 1.0 } else { 0.0 }),
        PanelRow::Choice { options, .. } => {
            let at = value.round();
            (at >= 0.0 && (at as usize) < options.len()).then_some(at)
        }
        PanelRow::Colours { colours, .. } => {
            let at = value.round();
            (at >= 0.0 && (at as usize) < colours.len()).then_some(at)
        }
        PanelRow::Button { .. } => Some(1.0),
        PanelRow::Text { .. } => None,
    }
}

/// `panel` with row `row` showing `value`.
pub(crate) fn with_value(mut panel: PluginPanel, row: usize, value: f32) -> PluginPanel {
    if let Some(r) = panel.rows_mut().get_mut(row) {
        match r {
            PanelRow::Slider { value: v, .. } => *v = value,
            PanelRow::Switch { on, .. } => *on = value >= 0.5,
            PanelRow::Choice { chosen, .. } => *chosen = value as u32,
            PanelRow::Colours { chosen, .. } => *chosen = Some(value as u32),
            PanelRow::Button { .. } | PanelRow::Text { .. } => {}
        }
    }
    panel
}

/// A row's value as a plugin is told it.
pub(crate) fn row_value(row: &PanelRow) -> Option<Value> {
    match row {
        PanelRow::Slider { value, .. } => Some(serde_json::json!(value)),
        PanelRow::Switch { on, .. } => Some(Value::Bool(*on)),
        PanelRow::Choice { chosen, .. } => Some(serde_json::json!(chosen)),
        PanelRow::Colours { chosen, colours, .. } => {
            chosen.and_then(|c| colours.get(c as usize)).map(|c| serde_json::json!(c))
        }
        PanelRow::Button { .. } | PanelRow::Text { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn rows_hold_up_or_are_refused() {
        let slider = json!({ "type": "slider", "label": "Size", "least": 1, "most": 50, "value": 80 });
        assert_eq!(
            read_row(&slider),
            Some(PanelRow::Slider {
                label: "Size".into(),
                least: 1.0,
                most: 50.0,
                step: 1.0,
                value: 50.0,
                unit: String::new()
            })
        );
        // words may be a few lines, a label not
        let lines = json!({ "type": "text", "text": "\u{2591}\u{2588}\n\u{2588}\u{2591}" });
        assert_eq!(read_row(&lines), Some(PanelRow::Text { text: "\u{2591}\u{2588}\n\u{2588}\u{2591}".into() }));
        assert!(read_row(&json!({ "type": "text", "text": "a\u{202e}\nb" })).is_none());
        assert!(read_row(&json!({ "type": "text", "text": "\n" })).is_none());
        assert!(read_row(&json!({ "type": "button", "label": "a\nb" })).is_none());
        assert!(read_row(&json!({ "type": "slider", "label": "S", "least": 5, "most": 1 })).is_none());
        assert!(read_row(&json!({ "type": "choice", "label": "C", "options": [], "chosen": 0 })).is_none());
        assert!(read_row(&json!({ "type": "choice", "label": "C", "options": ["a"], "chosen": 3 })).is_none());
        assert!(read_row(&json!({ "type": "button", "label": "a\u{202E}b" })).is_none());
        assert!(read_row(&json!({ "type": "colours", "label": "C", "colours": [16777216] })).is_none());
        assert!(read_row(&json!({ "type": "explode" })).is_none());
        let panel = PluginPanel::of_rows("T".into(), vec![read_row(&slider).unwrap()]);
        assert_eq!(touched(&panel, 0, 7.4), Some(7.0));
        assert_eq!(touched(&panel, 0, 900.0), Some(50.0));
        assert_eq!(touched(&panel, 1, 1.0), None);
        assert_eq!(touched(&panel, 0, f32::NAN), None);
    }
}
