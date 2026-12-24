//! How a row's name (a setting's, a plugin's, a segment's) is drawn where its room is short, a
//! phone's narrow cards say: whole, by the first of a list of ways that holds it. The interfaces
//! only measure the text; the ways and their order are here, the same on each.

/// The least a name shrinks to.
pub const LEAST_LABEL: f32 = 10.0;
/// Lines of a name on more than one, to its size: 16 apart at 14.
pub const LABEL_LEADING: f32 = 16.0 / 14.0;
/// What a name that had to give way keeps clear of what comes after it (a switch, a value), and a
/// segment's label of its segment's ends, both together.
pub const LABEL_GAP: f32 = 8.0;
pub const SEGMENT_GAP: f32 = 4.0;
/// The height a name has in a row of Settings, the export page or a plugin's page: a plain row's,
/// over a slider's track, over a segmented control; and in a card's slider row.
pub const ROW_NAME: f32 = 47.0;
pub const SLIDER_NAME: f32 = 32.0;
pub const SEGMENTS_NAME: f32 = 33.0;
/// The most of a row's room a value takes while its name lacks some.
const VALUE_SHARE: f32 = 0.6;

/// One way to draw a name: at `size`, on at most `lines` lines `line_height` apart (0: one line, as
/// high as the font has it), in its room less `gap`, broken between words only.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct LabelFit {
    pub size: f32,
    pub lines: u32,
    pub line_height: f32,
    pub gap: f32,
}

/// The ways to draw a name of `size` in a row `height` tall, the best first: on one line at its
/// size (as where there is room), on two, then the same half a unit smaller each time down to
/// [`LEAST_LABEL`], and there on as many lines as the row holds. The first that holds the whole name
/// is taken; when none does, the last, ended with an ellipsis.
#[uniffi::export]
pub fn row_label_fits(size: f32, height: f32) -> Vec<LabelFit> {
    fits(size, height, LABEL_GAP)
}

/// [`row_label_fits`] for a segment's label, `height` the inside of the control.
#[uniffi::export]
pub fn segment_label_fits(size: f32, height: f32) -> Vec<LabelFit> {
    fits(size, height, SEGMENT_GAP)
}

fn fits(size: f32, height: f32, gap: f32) -> Vec<LabelFit> {
    let mut out = vec![LabelFit { size, lines: 1, line_height: 0.0, gap: 0.0 }];
    // (a hair more than the height: a box measured in whole pixels may be a little short)
    let holds = |size: f32, lines: u32| lines as f32 * size * LABEL_LEADING <= height + 0.3;
    let mut s = size;
    loop {
        if s < size {
            out.push(LabelFit { size: s, lines: 1, line_height: 0.0, gap });
        }
        if holds(s, 2) {
            out.push(LabelFit { size: s, lines: 2, line_height: s * LABEL_LEADING, gap });
        }
        // (a size that is no text's ends here too)
        if !(LEAST_LABEL..200.0).contains(&s) || s == LEAST_LABEL {
            break;
        }
        s = (s - 0.5).max(LEAST_LABEL);
    }
    let mut lines = 3;
    while holds(s, lines) && lines <= 6 {
        out.push(LabelFit { size: s, lines, line_height: s * LABEL_LEADING, gap });
        lines += 1;
    }
    out
}

/// The heights names have, for the interfaces ([`ROW_NAME`], [`SLIDER_NAME`], [`SEGMENTS_NAME`]).
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct NameHeights {
    pub row: f32,
    pub slider: f32,
    pub segments: f32,
}

#[uniffi::export]
pub fn name_heights() -> NameHeights {
    NameHeights { row: ROW_NAME, slider: SLIDER_NAME, segments: SEGMENTS_NAME }
}

/// The parts of `text` a line can't be broken in: its words (between ideographs it can).
#[uniffi::export]
pub fn unbroken_parts(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || c >= '\u{2E80}').filter(|w| !w.is_empty()).map(str::to_owned).collect()
}

/// The room a row gives its name and its value.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct RowRoom {
    pub label: f32,
    pub value: f32,
}

/// How a row `inner` wide shares its room between a name `label` wide and a value `value` wide (as
/// they are on one line each): the value has all it needs where both fit, and otherwise what the
/// name leaves, or a good half of the row if that is more; the name has the rest.
#[uniffi::export]
pub fn row_room(inner: f32, label: f32, value: f32) -> RowRoom {
    let inner = inner.max(0.0);
    let value =
        if label + value <= inner { value } else { value.min((inner - label - LABEL_GAP).max(inner * VALUE_SHARE)) };
    RowRoom { label: (inner - value).max(0.0), value }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_drawn_as_it_was_first_then_on_two_lines_then_smaller_down_to_ten() {
        let ways = row_label_fits(14.0, 47.0);
        assert_eq!(ways[0], LabelFit { size: 14.0, lines: 1, line_height: 0.0, gap: 0.0 });
        assert_eq!(ways[1], LabelFit { size: 14.0, lines: 2, line_height: 16.0, gap: LABEL_GAP });
        assert_eq!((ways[2].size, ways[2].lines), (13.5, 1));
        // the least size, on as many lines as the row holds, comes last
        let last = ways.last().unwrap();
        assert_eq!((last.size, last.lines), (LEAST_LABEL, 4));
        for (a, b) in ways.iter().zip(&ways[1..]) {
            assert!(b.size < a.size || (b.size == a.size && b.lines == a.lines + 1), "{a:?} then {b:?}");
        }
        for (size, height) in [(14.0, 47.0), (14.0, 32.0), (13.3, 28.0), (16.0, 44.0), (16.1, 47.0)] {
            for f in row_label_fits(size, height).iter().chain(&segment_label_fits(size, height)) {
                assert!(f.size >= LEAST_LABEL && f.lines as f32 * f.line_height <= height + 0.3, "{f:?} in {height}");
            }
        }
        // two lines at 14 in the 32 a slider's name has; a segment holds two only once it shrank
        assert_eq!(row_label_fits(14.0, 32.0)[1].lines, 2);
        let segment = segment_label_fits(13.3, 28.0);
        assert!(segment.iter().any(|f| f.lines == 2) && segment[1].lines == 1);
    }

    #[test]
    fn odd_sizes_and_heights_still_give_a_way() {
        for v in [f32::NAN, 0.0, -5.0, 8.0, 1e9, f32::INFINITY] {
            assert!(!row_label_fits(14.0, v).is_empty());
            if v < 1e6 || v.is_nan() {
                assert!(!row_label_fits(v, 47.0).is_empty());
            }
        }
        // smaller than the least already: as it is
        assert!(row_label_fits(8.0, 47.0).iter().all(|f| f.size == 8.0));
    }

    #[test]
    fn a_name_breaks_between_words_and_ideographs_only() {
        assert_eq!(unbroken_parts("Long Press (With  Pencil)"), ["Long", "Press", "(With", "Pencil)"]);
        assert_eq!(unbroken_parts("\u{8A2D}\u{5B9A} FPS\u{8868}\u{793A}"), ["FPS"]);
    }

    #[test]
    fn a_value_gives_way_to_its_name_only_where_both_dont_fit() {
        assert_eq!(row_room(300.0, 180.0, 100.0), RowRoom { label: 200.0, value: 100.0 });
        assert_eq!(row_room(300.0, 200.0, 100.0), RowRoom { label: 200.0, value: 100.0 });
        // a short value stays whole beside a long name
        assert_eq!(row_room(300.0, 290.0, 30.0), RowRoom { label: 270.0, value: 30.0 });
        // a long one leaves a short name whole, and a long name its share
        assert_eq!(row_room(300.0, 60.0, 280.0), RowRoom { label: 68.0, value: 232.0 });
        assert_eq!(row_room(300.0, 290.0, 280.0), RowRoom { label: 120.0, value: 180.0 });
    }
}
